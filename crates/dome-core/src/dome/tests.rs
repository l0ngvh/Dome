mod fullscreen;

use futures::{FutureExt, Stream, StreamExt};
use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll};
use tokio::time::Instant;

use crate::action::{Action, FocusTarget};
use crate::geometry::ReservedArea;
use crate::test_harness::{
    CoreObservation, EffectSubmission, KeymapChange, TestCore, TestEffects as HarnessEffects,
};
use crate::tests::fixtures::configuration::config_source;
use crate::tests::fixtures::test_dome::TestMetadata;
use crate::{
    CompositorCommand, CoreHandle, Dome, FractionalLength, Logical, MonitorHandle, PixelRect,
    ReportedMonitor, UnitKind, WindowHandle,
};

fn shared_core<U: UnitKind>(source: &str, effects: Rc<RefCell<HarnessEffects>>) -> TestCore<U> {
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), config_source(source));
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    futures::executor::block_on(TestCore::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor("primary", 0)],
        MonitorHandle::new(0),
        effects,
    ))
    .unwrap()
}

fn received<S: Stream + Unpin>(subscription: &mut S) -> Option<S::Item> {
    subscription
        .next()
        .now_or_never()
        .or_else(|| subscription.next().now_or_never())
        .expect("the subscription should hold a publication or have ended")
}

fn monitor<U: UnitKind>(name: &str, id: isize) -> ReportedMonitor<U> {
    let rectangle = PixelRect::new(0, 0, 100, 80);
    ReportedMonitor {
        handle: MonitorHandle::new(id),
        device_name: name.into(),
        bounds: rectangle.to_dimension(),
        work_area: rectangle,
        scale: Some(1.0),
        cg_display_id: None,
        gdi_device: None,
    }
}

fn insert<U: UnitKind>(handle: &CoreHandle<U>, id: isize, title: &str) -> WindowHandle {
    let window = WindowHandle::new(id);
    handle.insert_window(
        window,
        Box::new(TestMetadata {
            title: Some(title.into()),
            process: None,
        }),
        PixelRect::new(0, 0, 100, 80),
        false,
    );
    window
}

#[test]
fn ready_batch_runs_spawning_operations_inside_the_core_local_set() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    assert!(core.run_ready_batch(now).unwrap().is_some());

    handle.apply_monitors(vec![monitor("primary", 0)], MonitorHandle::new(0));
    assert!(core.run_ready_batch(now).unwrap().is_some());
}

#[test]
fn binding_mutation_requests_a_batch_before_the_binding_finishes() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    let mut core = shared_core::<Logical>(
        "return { keymaps = { main = { x = function(actions)
            actions.toggle_float()
            actions.execute('held'):await()
        end } } }",
        effects.clone(),
    );
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();
    let window = insert(&handle, 1, "window");
    core.run_ready_batch(now).unwrap().unwrap();
    let _held = effects.borrow_mut().hold_execute();

    handle.run_binding("main".to_owned(), "x".parse().unwrap());
    let dispatch = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        dispatch.state.windows[&window].display_mode,
        crate::DisplayMode::Tiling
    );

    let mutation = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        mutation.state.windows[&window].display_mode,
        crate::DisplayMode::Float
    );
    assert!(core.run_ready_batch(now).unwrap().is_none());
}

#[test]
fn completed_reload_requests_a_batch_but_failed_reload_does_not() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    let mut core = shared_core::<Logical>("return {}", effects.clone());
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();

    effects.borrow_mut().files.insert(
        "config.lua".into(),
        config_source("return { border_size = 7 }"),
    );
    handle.reload();
    core.run_ready_batch(now).unwrap().unwrap();
    let installed = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        installed.state.monitors[0].border_thickness,
        crate::Length::new(7)
    );

    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), "error('broken')".into());
    handle.reload();
    core.run_ready_batch(now).unwrap().unwrap();
    assert!(core.run_ready_batch(now).unwrap().is_none());
}

#[test]
fn stale_reload_completion_does_not_request_a_batch() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), config_source("return {}"));
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    let (mut dome, _handle) = futures::executor::block_on(Dome::<Logical>::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor("primary", 0)],
        MonitorHandle::new(0),
        HarnessEffects::platform_operations(effects),
        Box::new(Rc::new(RefCell::new(
            crate::test_harness::RecordingKeymap::<Logical>::default(),
        ))),
    ))
    .unwrap();
    let now = Instant::now();
    dome.run_ready_batch(now).unwrap().unwrap();

    let hub = Rc::downgrade(&dome.state);
    let requester = dome.state.borrow().publication_requester();
    let source = config_source(
        "return { reserved_area = function()
            coroutine.yield()
            return { top = 7 }
        end }",
    );
    let mut pending_reload = Box::pin(super::reload(
        hub,
        requester,
        "config.lua".into(),
        Box::pin(async move { Ok(source) }),
    ));
    let mut context = Context::from_waker(futures::task::noop_waker_ref());
    assert!(matches!(
        pending_reload.as_mut().poll(&mut context),
        Poll::Pending
    ));

    dome.state.borrow_mut().apply_monitors(
        vec![monitor("primary", 0), monitor("added", 1)],
        MonitorHandle::new(0),
        now,
    );
    assert!(matches!(
        pending_reload.as_mut().poll(&mut context),
        Poll::Ready(Ok(()))
    ));
    assert!(dome.run_ready_batch(now).unwrap().is_none());
}

#[test]
fn completed_layout_apply_requests_a_batch_but_failed_apply_does_not() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    let mut core = shared_core::<Logical>("return {}", effects.clone());
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();
    let window = insert(&handle, 1, "window");
    core.run_ready_batch(now).unwrap().unwrap();

    effects.borrow_mut().files.insert(
        "layout.lua".into(),
        "return { primary = { ['0'] = { layout = 'partition_tree', float = { { title = 'window' } } } } }".into(),
    );
    handle.handle_action(Action::ApplyLayout);
    core.run_ready_batch(now).unwrap().unwrap();
    let applied = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        applied.state.windows[&window].display_mode,
        crate::DisplayMode::Float
    );

    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {".into());
    handle.handle_action(Action::ApplyLayout);
    core.run_ready_batch(now).unwrap().unwrap();
    assert!(core.run_ready_batch(now).unwrap().is_none());
}

#[test]
fn completed_reserved_area_evaluation_requests_the_next_batch() {
    let mut core = shared_core::<Logical>(
        "return { reserved_area = function(monitor)
            if monitor.name == 'added' then return { top = 3 } end
        end }",
        Rc::default(),
    );
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();

    handle.apply_monitors(
        vec![monitor("primary", 0), monitor("added", 1)],
        MonitorHandle::new(0),
    );
    let topology = core.run_ready_batch(now).unwrap().unwrap();
    let added = topology
        .state
        .monitors
        .iter()
        .find(|monitor| monitor.handle == MonitorHandle::new(1))
        .unwrap();
    assert_eq!(added.work_area, PixelRect::new(0, 0, 100, 80));

    let reserved_area = core.run_ready_batch(now).unwrap().unwrap();
    let added = reserved_area
        .state
        .monitors
        .iter()
        .find(|monitor| monitor.handle == MonitorHandle::new(1))
        .unwrap();
    assert_eq!(added.work_area, PixelRect::new(0, 3, 100, 77));
}

#[test]
fn stale_reserved_area_completion_does_not_request_an_extra_batch() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), config_source("return {}"));
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    let (mut dome, _handle) = futures::executor::block_on(Dome::<Logical>::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor("primary", 0)],
        MonitorHandle::new(0),
        HarnessEffects::platform_operations(effects),
        Box::new(Rc::new(RefCell::new(
            crate::test_harness::RecordingKeymap::<Logical>::default(),
        ))),
    ))
    .unwrap();
    let now = Instant::now();
    dome.run_ready_batch(now).unwrap().unwrap();

    dome.state.borrow_mut().apply_monitors(
        vec![monitor("primary", 0), monitor("stale", 1)],
        MonitorHandle::new(0),
        now,
    );
    let hub = Rc::downgrade(&dome.state);
    let requester = dome.state.borrow().publication_requester();
    let (complete_evaluation, evaluation) = futures::channel::oneshot::channel();
    let mut pending_application = Box::pin(super::apply_reserved_areas(
        hub,
        requester,
        Box::pin(async move { evaluation.await.unwrap() }),
    ));
    let mut context = Context::from_waker(futures::task::noop_waker_ref());
    assert!(matches!(
        pending_application.as_mut().poll(&mut context),
        Poll::Pending
    ));

    dome.state.borrow_mut().apply_monitors(
        vec![monitor("primary", 0), monitor("current", 2)],
        MonitorHandle::new(0),
        now,
    );
    complete_evaluation
        .send(vec![
            ("primary".into(), ReservedArea::ZERO),
            ("stale".into(), ReservedArea::ZERO),
        ])
        .unwrap();
    assert!(matches!(
        pending_application.as_mut().poll(&mut context),
        Poll::Ready(())
    ));
    assert!(dome.run_ready_batch(now).unwrap().is_none());
}

#[test]
fn dropping_the_only_core_handle_finishes_the_owner_and_closes_its_subscription() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), config_source("return {}"));
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    let (mut dome, handle) = futures::executor::block_on(Dome::<Logical>::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor("primary", 0)],
        MonitorHandle::new(0),
        HarnessEffects::platform_operations(effects),
        Box::new(Rc::new(RefCell::new(
            crate::test_harness::RecordingKeymap::<Logical>::default(),
        ))),
    ))
    .unwrap();
    let mut subscription = Box::pin(dome.subscribe());
    let local_set = tokio::task::LocalSet::new();
    let _local_guard = local_set.enter();
    let mut owner = Box::pin(dome.run());

    let mut context = Context::from_waker(futures::task::noop_waker_ref());
    assert!(matches!(owner.as_mut().poll(&mut context), Poll::Pending));
    assert!(received(&mut subscription).is_some());

    drop(handle);
    assert!(matches!(owner.as_mut().poll(&mut context), Poll::Ready(())));
    assert!(received(&mut subscription).is_none());
}

#[test]
fn binding_query_observes_earlier_mutation_after_eager_effects_and_publication() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    let mut core = shared_core::<Logical>(
        "return { keymaps = { main = { x = function(actions)
            actions.toggle_float()
            actions.mode('resize')
            actions.execute('query live state')
        end } } }",
        effects.clone(),
    );
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();
    let window = insert(&handle, 1, "window");
    handle.set_focus(window);
    core.run_ready_batch(now).unwrap().unwrap();

    let query_handle = handle.clone();
    let record_reply = core.query_reply_recorder();
    effects.borrow_mut().on_execute = Some(Box::new(move || {
        let query = query_handle.published_state();
        let record_reply = record_reply.clone();
        tokio::task::spawn_local(async move {
            record_reply(query.await.expect("query should receive live Core state"));
        });
    }));

    handle.run_binding("main".to_owned(), "x".parse().unwrap());
    let binding_batch = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        binding_batch.state.windows[&window].display_mode,
        crate::DisplayMode::Tiling
    );

    let mutation_batch = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        mutation_batch.state.windows[&window].display_mode,
        crate::DisplayMode::Float
    );
    assert_eq!(effects.borrow().executed(), ["query live state"]);
    assert_eq!(core.keymaps().borrow().switched(), ["resize"]);

    assert!(core.run_ready_batch(now).unwrap().is_none());
    let observations = core.observations();
    let relevant = observations
        .iter()
        .filter_map(|observation| match observation {
            CoreObservation::KeymapChanged(KeymapChange::ModeSwitched(name))
                if name == "resize" =>
            {
                Some("keymap")
            }
            CoreObservation::EffectSubmitted(EffectSubmission::Execute(command))
                if command == "query live state" =>
            {
                Some("execute")
            }
            CoreObservation::Published(update)
                if update.state.windows.get(&window).is_some_and(|published| {
                    published.display_mode == crate::DisplayMode::Float
                }) =>
            {
                Some("published")
            }
            CoreObservation::QueryReplied(state) => {
                assert_eq!(
                    state.windows[&window].display_mode,
                    crate::DisplayMode::Float
                );
                Some("reply")
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(relevant, ["keymap", "execute", "published", "reply"]);
}

#[test]
fn dropping_a_query_reply_does_not_stop_core() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();

    drop(handle.published_state());
    let update = core.run_ready_batch(now).unwrap().unwrap();
    assert!(update.state.windows.is_empty());
    assert!(core.run_ready_batch(now).unwrap().is_none());
}

#[test]
fn queries_fail_when_queued_after_stop_or_submitted_after_completion() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();

    handle.request_stop();
    let queued_after_stop = handle.published_state();
    let stop_result = core.run_ready_batch(now);
    assert!(stop_result.is_err());
    assert_eq!(
        stop_result.err().unwrap().to_string(),
        "Dome Core has stopped"
    );
    let queued_after_stop = futures::executor::block_on(queued_after_stop);
    assert!(queued_after_stop.is_err());
    assert_eq!(
        queued_after_stop.err().unwrap().to_string(),
        "Dome Core has stopped"
    );

    let submitted_after_completion = futures::executor::block_on(handle.published_state());
    assert!(submitted_after_completion.is_err());
    assert_eq!(
        submitted_after_completion.err().unwrap().to_string(),
        "Dome Core has stopped"
    );
}

#[test]
fn ready_batches_publish_the_initial_prefix_and_defer_work_enqueued_during_dispatch() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    let mut core = shared_core::<Logical>("return {}", effects.clone());
    let handle = core.handle();
    let now = Instant::now();

    let initial = core.run_ready_batch(now).unwrap().unwrap();
    assert!(initial.state.windows.is_empty());

    let window = insert(&handle, 1, "before launch");
    handle.handle_action(Action::Execute {
        command: "enqueue later work".to_owned(),
    });
    let enqueue = handle.clone();
    effects.borrow_mut().on_launch = Some(Box::new(move || {
        enqueue.set_window_title(window, "from launch".to_owned());
    }));

    let ready_prefix = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        ready_prefix.state.windows[&window].metadata.title(),
        Some("before launch")
    );
    assert_eq!(effects.borrow().launched(), ["enqueue later work"]);

    let later = core.run_ready_batch(now).unwrap().unwrap();
    assert_eq!(
        later.state.windows[&window].metadata.title(),
        Some("from launch")
    );
    assert!(core.run_ready_batch(now).unwrap().is_none());
}

#[test]
fn unchanged_ready_batches_still_publish_and_do_not_repeat_commands() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    let initial = core.run_ready_batch(now).unwrap().unwrap();

    handle.set_focus(WindowHandle::new(404));
    let first_unchanged = core.run_ready_batch(now).unwrap().unwrap();
    handle.set_focus(WindowHandle::new(404));
    let second_unchanged = core.run_ready_batch(now).unwrap().unwrap();

    for update in [&initial, &first_unchanged, &second_unchanged] {
        assert!(update.state.windows.is_empty());
        assert_eq!(update.state.selected_window, None);
        assert!(update.commands.is_empty());
    }

    let window = insert(&handle, 1, "close once");
    handle.set_focus(window);
    handle.handle_action(Action::Close);
    let command_batch = core.run_ready_batch(now).unwrap().unwrap();
    assert!(command_batch.state.windows.contains_key(&window));
    assert_eq!(command_batch.commands, [CompositorCommand::Close(window)]);

    handle.set_focus(WindowHandle::new(404));
    let following_batch = core.run_ready_batch(now).unwrap().unwrap();
    assert!(following_batch.state.windows.contains_key(&window));
    assert!(following_batch.commands.is_empty());
}

#[test]
fn command_batch_keeps_complete_state_and_command_order_without_repeating_commands() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    core.run_ready_batch(now).unwrap().unwrap();

    let minimized = insert(&handle, 1, "minimized");
    handle.set_focus(minimized);
    handle.window_minimized(minimized);
    let selected = insert(&handle, 2, "selected");
    handle.set_focus(selected);
    core.run_ready_batch(now).unwrap().unwrap();

    handle.handle_action(Action::UnminimizeWindow { id: minimized });
    handle.handle_action(Action::Close);
    let command_batch = core.run_ready_batch(now).unwrap().unwrap();
    assert!(command_batch.state.windows[&minimized].minimized);
    assert_eq!(command_batch.state.selected_window, Some(selected));
    assert_eq!(
        command_batch.commands,
        [
            CompositorCommand::Restore(minimized),
            CompositorCommand::Close(selected)
        ]
    );

    handle.set_focus(WindowHandle::new(404));
    let following_batch = core.run_ready_batch(now).unwrap().unwrap();
    assert!(following_batch.commands.is_empty());
}

#[test]
fn mixed_native_reports_and_actions_follow_enqueue_order() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    core.step(now);

    let first = insert(&handle, 1, "first");
    handle.set_focus(first);
    handle.handle_action(Action::Close);
    handle.window_destroyed(first);
    handle.handle_action(Action::Close);
    let second = insert(&handle, 2, "second");
    handle.set_focus(second);
    handle.handle_action(Action::Close);
    let update = core.step(now);

    assert!(!update.state.windows.contains_key(&first));
    assert_eq!(update.state.selected_window, Some(second));
    assert_eq!(
        update.commands,
        [
            CompositorCommand::Close(first),
            CompositorCommand::Close(second)
        ]
    );
    core.stop(now);
}

#[test]
fn queued_stop_dispatches_earlier_operations_and_drops_later_operations() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    let mut core = shared_core::<Logical>("return {}", effects.clone());
    let mut output = core.subscribe();
    let handle = core.handle();
    let now = Instant::now();
    core.step(now);
    received(&mut output).unwrap();

    handle.handle_action(Action::Exit);
    handle.request_stop();
    handle.handle_action(Action::Execute {
        command: "after stop".to_owned(),
    });
    assert!(core.try_step(now).is_none());
    assert!(effects.borrow().exited);
    assert!(effects.borrow().launched().is_empty());
    assert!(received(&mut output).is_none());
}

#[test]
fn publication_includes_queued_input_and_clears_commands_once() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    core.step(now);
    let window = insert(&handle, 1, "before backlog");
    handle.set_focus(window);
    handle.handle_action(Action::Close);
    let update = core.step(now);
    assert_eq!(
        update.state.windows[&window].metadata.title(),
        Some("before backlog")
    );
    assert_eq!(update.commands, [CompositorCommand::Close(window)]);

    for index in 0..32 {
        handle.set_window_title(window, format!("backlog {index}"));
    }
    let update = core.step(now);
    assert_eq!(
        update.state.windows[&window].metadata.title(),
        Some("backlog 31")
    );
    assert!(update.commands.is_empty());
    core.stop(now);
}

#[test]
fn monitor_operation_recomputes_reserved_area_for_new_monitor_names() {
    use crate::tests::fixtures::TestDome;

    let mut dome = TestDome::<Logical>::new(
        "return { reserved_area = function(monitor) if monitor.name == 'added' then return { top = 3 } end end }",
    );
    dome.apply_reported_monitors(
        vec![monitor("primary", 0), monitor("added", 1)],
        MonitorHandle::new(0),
    );
    let state = dome.published_state();
    let added = state
        .monitors
        .iter()
        .find(|monitor| monitor.handle == MonitorHandle::new(1))
        .unwrap();
    assert_eq!(added.work_area, PixelRect::new(0, 3, 100, 77));
}

#[test]
fn focus_restores_minimized_membership_before_adoption() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    core.step(now);
    let window = insert(&handle, 1, "restored");
    handle.window_minimized(window);
    handle.window_focused(window, true);
    let update = core.step(now);
    assert!(!update.state.windows[&window].minimized);
    assert_eq!(update.state.selected_window, Some(window));
    core.stop(now);
}

#[test]
fn physical_movement_restores_before_fullscreen_and_constraints() {
    let mut core = shared_core::<crate::Physical>("return {}", Rc::default());
    let handle = core.handle();
    let now = Instant::now();
    core.step(now);
    let window = insert(&handle, 1, "moved");
    handle.window_minimized(window);
    handle.window_moved(
        window,
        true,
        Some(true),
        Some(crate::LimitObservation {
            max_width: crate::LimitUpdate::Set(FractionalLength::new(50.0)),
            ..Default::default()
        }),
    );
    let update = core.step(now);
    assert!(!update.state.windows[&window].minimized);
    assert_eq!(
        update.state.windows[&window].display_mode,
        crate::DisplayMode::Fullscreen
    );
    let Some(rectangle) = update
        .state
        .monitors
        .iter()
        .find_map(|monitor| match &monitor.layout {
            crate::MonitorLayout::Fullscreen {
                window: covering,
                rectangle,
                ..
            } if *covering == window => Some(rectangle),
            _ => None,
        })
    else {
        panic!("restored window must be fullscreen");
    };
    assert!(rectangle.width() < crate::Length::new(100));

    handle.window_moved(window, false, Some(false), None);
    let update = core.step(now);
    assert_eq!(
        update.state.windows[&window].display_mode,
        crate::DisplayMode::Tiling
    );
    core.stop(now);
}

#[test]
fn delayed_focus_is_suppressed_until_dispatch_time_reaches_guard_expiry() {
    use crate::tests::fixtures::{TestDome, window};

    fn selected_after(offset: std::time::Duration) -> Option<WindowHandle> {
        let mut dome = TestDome::new("return {}");
        let window = dome.open_focused(window("focused"));
        dome.advance_time(std::time::Duration::from_millis(500));
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "empty".into(),
                monitor: None,
            },
        });
        let guarded_at = dome.now();
        dome.focus_at(window, guarded_at + offset);
        dome.published_state().selected_window
    }

    assert_eq!(selected_after(std::time::Duration::from_millis(499)), None);
    assert!(selected_after(std::time::Duration::from_millis(500)).is_some());
}

#[test]
fn initialization_fallback_layout_and_binding_use_the_same_hub() {
    use crate::tests::fixtures::TestDome;

    let mut dome = TestDome::with_layout(
        "return { border_size = 7, log_level = 'error', start_at_login = true, keymaps = { main = { z = function(a) a.exit() end } } }",
        "return { primary = { saved = { layout = 'scrolling', column_width = '30%' } } }",
    );
    let initial = dome.published_state();
    assert_eq!(initial.monitors[0].border_thickness, crate::Length::new(7));
    assert_eq!(dome.published_keymaps(), ["main z"]);
    assert!(matches!(
        dome.effects().borrow().configuration_effects.as_slice(),
        [
            crate::test_harness::ConfigurationEffect::SetLogLevel(crate::config::LogLevel::Error),
            crate::test_harness::ConfigurationEffect::SyncLoginItem(true),
        ]
    ));
    let rendered = dome.save_layout();
    assert!(!rendered.is_empty());
    dome.press("main", "z");
    dome.publish(dome.now());
    assert!(dome.effects().borrow().exited);

    let mut invalid_layout = TestDome::with_layout("return { border_size = 9 }", "return {");
    assert_eq!(
        invalid_layout.published_state().monitors[0].border_thickness,
        crate::Length::new(9)
    );
    assert!(!invalid_layout.published_state().workspaces.is_empty());
}

#[test]
fn broken_initial_configuration_uses_bundled_defaults_and_keeps_paths_usable() {
    use crate::test_harness::ConfigurationEffect;
    use crate::tests::fixtures::{TestDome, window};

    for source in [
        "return {",
        "return 42",
        "local config = { border_size = 7 }",
    ] {
        let mut dome = TestDome::with_layout(source, "return {}");
        assert_eq!(
            dome.published_state().monitors[0].border_thickness,
            crate::Length::new(4)
        );

        assert!(dome.reload(
            "return { keymaps = {
                main = { x = function(a)
                    a.execute('retained')
                    a.mode('resize')
                end },
                resize = { z = function() end },
            } }",
        ));
        assert!(!dome.reload("error('broken candidate')"));

        let window = dome.open_focused(window("window"));
        dome.publish(dome.now());
        assert!(dome.save_layout().contains("return"));
        assert_eq!(
            dome.effects()
                .borrow()
                .saved_layout_paths
                .last()
                .map(String::as_str),
            Some("layout.lua")
        );

        dome.apply_layout(
            "return { primary = { ['0'] = { layout = 'partition_tree', float = { { title = 'window' } } } } }",
        );
        assert_eq!(
            dome.effects()
                .borrow()
                .file_reads
                .last()
                .map(String::as_str),
            Some("layout.lua")
        );
        assert_eq!(
            dome.published_state().windows[&window].display_mode,
            crate::DisplayMode::Float
        );

        dome.press("main", "x");
        dome.publish(dome.now());
        assert_eq!(dome.effects().borrow().executed(), ["retained"]);
        assert_eq!(dome.switched_modes(), ["resize"]);
        assert_eq!(dome.published_keymaps(), ["main x", "resize z"]);

        let before = dome.effects().borrow().configuration_effects.len();
        assert!(
            dome.reload("return { border_size = 19, log_level = 'warn', start_at_login = true }")
        );
        assert_eq!(
            dome.published_state().monitors[0].border_thickness,
            crate::Length::new(19)
        );
        assert!(matches!(
            &dome.effects().borrow().configuration_effects[before..],
            [
                ConfigurationEffect::SetLogLevel(crate::config::LogLevel::Warn),
                ConfigurationEffect::SyncLoginItem(true),
            ]
        ));
    }
}

#[test]
fn missing_initial_configuration_uses_bundled_defaults() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    let mut core = futures::executor::block_on(TestCore::<Logical>::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor("primary", 0)],
        MonitorHandle::new(0),
        effects.clone(),
    ))
    .unwrap();
    let now = Instant::now();
    let initial = core.step(now);
    assert_eq!(
        initial.state.monitors[0].border_thickness,
        crate::Length::new(4)
    );
    assert!(!core.keymaps().borrow().published().is_empty());
    core.stop(now);
}

#[test]
fn subscriptions_receive_independent_state_and_commands() {
    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let mut desktop_shell = core.subscribe();
    let mut ipc = core.subscribe();
    let handle = core.handle();
    let now = Instant::now();
    core.step(now);
    received(&mut desktop_shell).unwrap();
    received(&mut ipc).unwrap();
    let window = insert(&handle, 1, "a");
    handle.set_focus(window);
    handle.handle_action(Action::Close);
    let mut compositor = core.step(now);
    let desktop_shell_update = received(&mut desktop_shell).unwrap();
    let ipc_update = received(&mut ipc).unwrap();
    for update in [&compositor, &desktop_shell_update, &ipc_update] {
        assert_eq!(
            update.state.windows[&window].display_mode,
            crate::DisplayMode::Tiling
        );
        assert_eq!(update.state.windows[&window].metadata.title(), Some("a"));
        assert_eq!(update.commands, [CompositorCommand::Close(window)]);
    }
    compositor.state.windows.remove(&window);
    compositor.commands.clear();
    assert!(desktop_shell_update.state.windows.contains_key(&window));
    assert_eq!(ipc_update.commands, [CompositorCommand::Close(window)]);
    let update = core.step(now);
    assert!(update.state.windows.contains_key(&window));
    assert!(update.commands.is_empty());
    assert!(received(&mut desktop_shell).unwrap().commands.is_empty());
    assert!(received(&mut ipc).unwrap().commands.is_empty());
    core.stop(now);
}

#[test]
fn every_subscription_is_required_and_disconnection_stops_core() {
    for disconnected in 0..2 {
        let mut core = shared_core::<Logical>("return {}", Rc::default());
        let mut desktop_shell = Some(core.subscribe());
        let mut ipc = Some(core.subscribe());
        let _handle = core.handle();
        let now = Instant::now();
        core.step(now);
        received(desktop_shell.as_mut().unwrap()).unwrap();
        received(ipc.as_mut().unwrap()).unwrap();

        match disconnected {
            0 => drop(desktop_shell.take()),
            1 => drop(ipc.take()),
            _ => unreachable!(),
        }

        assert!(core.try_step(now).is_none());
        for mut output in [desktop_shell, ipc].into_iter().flatten() {
            while received(&mut output).is_some() {}
        }
    }
}

#[test]
fn discarded_save_captures_immediate_action_between_later_actions() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(actions)
            actions.toggle_float()
            actions.save_layout()
            actions.toggle_float()
        end } } }",
    );
    let window = dome.open_focused(window("window"));
    dome.publish(dome.now());
    let release = dome.effects().borrow_mut().hold_save();

    dome.press("main", "x");
    let update = dome.publish(dome.now());

    assert_eq!(
        update.state.windows[&window].display_mode,
        crate::DisplayMode::Tiling
    );
    let effects = dome.effects().borrow();
    assert_eq!(effects.saved_layout_paths, ["layout.lua"]);
    assert!(effects.saved_layouts[0].contains("float ="));
    assert!(!effects.saved_layouts[0].contains("tree = { title = \"window\" }"));
    drop(effects);
    let _ = release.send(Ok(()));
    dome.advance_time(std::time::Duration::from_millis(1));
}

#[test]
fn awaited_save_waits_for_success_and_propagates_failure() {
    use crate::tests::fixtures::{TestDome, window};

    for save_succeeds in [true, false] {
        let mut dome = TestDome::new(
            "return { keymaps = { main = { x = function(actions)
                local ok, err = pcall(function() actions.save_layout():await() end)
                if ok then
                    actions.close()
                else
                    actions.execute('caught: ' .. tostring(err))
                end
            end } } }",
        );
        let window = dome.open_focused(window("window"));
        dome.publish(dome.now());
        let release = dome.effects().borrow_mut().hold_save();

        dome.press("main", "x");
        let pending = dome.publish(dome.now());
        assert!(pending.state.windows.contains_key(&window));
        assert!(pending.commands.is_empty());
        assert!(dome.effects().borrow().executed().is_empty());

        let result = if save_succeeds {
            Ok(())
        } else {
            Err(anyhow::anyhow!("save failed"))
        };
        release.send(result).unwrap();
        dome.advance_time(std::time::Duration::from_millis(1));
        let completed = dome.publish(dome.now());
        assert!(completed.state.windows.contains_key(&window));
        if save_succeeds {
            assert_eq!(completed.commands, [CompositorCommand::Close(window)]);
            assert!(dome.effects().borrow().executed().is_empty());
        } else {
            assert!(completed.commands.is_empty());
            let executed = dome.effects().borrow().executed();
            assert_eq!(executed.len(), 1);
            assert!(executed[0].contains("save failed"), "{executed:?}");
        }
    }
}

#[test]
fn discarded_apply_starts_reading_and_applies_after_release() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(actions) actions.apply_layout() end } } }",
    );
    let window = dome.open_focused(window("window"));
    dome.publish(dome.now());
    let release = dome.effects().borrow_mut().hold_read();

    dome.press("main", "x");
    let pending = dome.publish(dome.now());
    assert_eq!(
        dome.effects()
            .borrow()
            .file_reads
            .last()
            .map(String::as_str),
        Some("layout.lua")
    );
    assert_eq!(
        pending.state.windows[&window].display_mode,
        crate::DisplayMode::Tiling
    );

    release
        .send(Ok(
            "return { primary = { ['0'] = { layout = 'partition_tree', float = { { title = 'window' } } } } }"
                .into(),
        ))
        .unwrap();
    dome.advance_time(std::time::Duration::from_millis(1));
    assert_eq!(
        dome.published_state().windows[&window].display_mode,
        crate::DisplayMode::Float
    );
}

#[test]
fn awaited_apply_delays_later_focus_until_the_layout_is_applied() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(actions)
            actions.apply_layout():await()
            actions.focus_right()
        end } } }",
    );
    let left = dome.open_focused(window("left"));
    let right = dome.open_focused(window("right"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_eq!(dome.publish(dome.now()).state.selected_window, Some(left));
    let release = dome.effects().borrow_mut().hold_read();

    dome.press("main", "x");
    let pending = dome.publish(dome.now());
    assert_eq!(pending.state.selected_window, Some(left));
    assert_eq!(
        pending.state.windows[&right].display_mode,
        crate::DisplayMode::Tiling
    );

    release
        .send(Ok(
            "return { primary = { ['0'] = { layout = 'partition_tree', tree = { { title = 'left' }, { title = 'right' } } } } }"
                .into(),
        ))
        .unwrap();
    dome.advance_time(std::time::Duration::from_millis(1));
    let completed = dome.published_state();
    assert_eq!(completed.selected_window, Some(right));
    assert_eq!(
        completed.windows[&right].display_mode,
        crate::DisplayMode::Tiling
    );
}

#[test]
fn failed_apply_preserves_the_arrangement_and_reports_the_source_error() {
    use crate::tests::fixtures::{TestDome, window};

    for (failure, expected_error) in [
        (Err(anyhow::anyhow!("read failed")), "read failed"),
        (Ok("return {".to_owned()), "layout.lua"),
    ] {
        let mut dome = TestDome::new(
            "return { keymaps = { main = { x = function(actions)
                local ok, err = pcall(function() actions.apply_layout():await() end)
                if ok then
                    actions.close()
                else
                    actions.execute('caught: ' .. tostring(err))
                end
            end } } }",
        );
        let window = dome.open_focused(window("window"));
        let before = dome.publish(dome.now()).state;
        let before_layout = before.monitors[0].layout.clone();
        let release = dome.effects().borrow_mut().hold_read();

        dome.press("main", "x");
        let pending = dome.publish(dome.now());
        assert_eq!(pending.state.monitors[0].layout, before_layout);
        assert!(pending.commands.is_empty());
        assert!(dome.effects().borrow().executed().is_empty());

        release.send(failure).unwrap();
        dome.advance_time(std::time::Duration::from_millis(1));
        let completed = dome.publish(dome.now());
        assert_eq!(completed.state.monitors[0].layout, before_layout);
        assert!(completed.state.windows.contains_key(&window));
        assert!(completed.commands.is_empty());
        let executed = dome.effects().borrow().executed();
        assert_eq!(executed.len(), 1);
        assert!(executed[0].contains(expected_error), "{executed:?}");
    }
}

#[test]
fn ipc_apply_reads_the_configured_path_and_publishes_the_layout() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new("return {}");
    let window = dome.open_focused(window("window"));
    dome.publish(dome.now());
    let release = dome.effects().borrow_mut().hold_read();

    dome.run_action(Action::ApplyLayout);
    let pending = dome.publish(dome.now());
    assert_eq!(
        dome.effects()
            .borrow()
            .file_reads
            .last()
            .map(String::as_str),
        Some("layout.lua")
    );
    assert_eq!(
        pending.state.windows[&window].display_mode,
        crate::DisplayMode::Tiling
    );

    release
        .send(Ok(
            "return { primary = { ['0'] = { layout = 'partition_tree', fullscreen = { { title = 'window' } } } } }"
                .into(),
        ))
        .unwrap();
    dome.advance_time(std::time::Duration::from_millis(1));
    assert_eq!(
        dome.published_state().windows[&window].display_mode,
        crate::DisplayMode::Fullscreen
    );
}

#[test]
fn awaiting_binding_yields_to_input_and_resumes_after_completion() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(a) \
            local result = a.execute('held'):await() \
            assert(result.stdout == 'done') \
            a.close() \
        end } } }",
    );
    let a = dome.open_focused(window("A"));
    let _b = dome.open_focused(window("B"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(a));

    let release = dome.hold_execute();
    dome.press("main", "x");
    dome.set_title(a, "changed");
    let pending = dome.publish(dome.now());
    assert_eq!(pending.state.windows[&a].metadata.title(), Some("changed"),);
    assert!(
        !pending
            .commands
            .iter()
            .any(|c| matches!(c, CompositorCommand::Close(_))),
        "no Close while the binding is awaiting execute",
    );
    assert!(dome.reload("return { keymaps = {} }"));

    release
        .send(Ok(std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: b"done".to_vec(),
            stderr: Vec::new(),
        }))
        .unwrap();
    dome.advance_time(std::time::Duration::from_millis(1));
    let completed = dome.publish(dome.now());
    assert!(
        completed.commands.contains(&CompositorCommand::Close(a)),
        "Close(A) after execute completes and binding resumes",
    );
    assert_eq!(dome.effects().borrow().executed(), ["held"]);
}

#[test]
fn bindings_preserve_modes_edited_defaults_captures_and_retained_actions() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "local retained
        local config = dome.defaults()
        config.terminal = 'captured'
        config.keymaps.main.x = function(a) a.execute('main') end
        config.keymaps.main[Meta + 'x'] = function(a) a.execute('added') end
        config.keymaps.main[Alt + 'h'] = function(a) a.execute('replaced') end
        config.keymaps.main[Alt + 'l'] = nil
        config.keymaps.main.c = function(a) a.execute(config.terminal) end
        config.keymaps.main.s = function(a) retained = a end
        config.keymaps.main.r = function() retained.execute('retained') end
        config.keymaps.resize = { x = function(a) a.execute('resize') end }
        return config",
    );
    let left = dome.open_focused(window("left"));
    dome.open_focused(window("right"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_eq!(dome.publish(dome.now()).state.selected_window, Some(left));

    dome.press("main", "alt+l");
    assert_eq!(dome.publish(dome.now()).state.selected_window, Some(left));

    dome.press("main", "alt+h");
    dome.press("main", "x");
    dome.press("resize", "x");
    dome.press("main", "meta+x");
    dome.press("main", "c");
    dome.press("main", "s");
    dome.press("main", "r");
    dome.publish(dome.now());

    assert_eq!(
        dome.effects().borrow().executed(),
        [
            "replaced", "main", "resize", "added", "captured", "retained"
        ]
    );
}

#[test]
fn close_exit_and_mode_publish_through_core() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = {
            main = { x = function(a)
                a.close()
                a.mode('resize')
                a.exit()
            end },
            resize = { z = function() end },
        } }",
    );
    let window = dome.open_focused(window("window"));
    dome.press("main", "x");
    let update = dome.publish(dome.now());

    assert_eq!(update.commands, [CompositorCommand::Close(window)]);
    assert_eq!(dome.switched_modes(), ["resize"]);
    assert_eq!(dome.published_keymaps(), ["main x", "resize z"]);
    assert!(dome.effects().borrow().exited);
}

const META_LUA: &str = include_str!("../../../../resources/dome.meta.lua");

#[test]
fn installed_action_names_match_the_luals_stub() {
    use std::collections::BTreeSet;

    use crate::tests::fixtures::{TestDome, window};

    let expected = META_LUA
        .lines()
        .skip_while(|line| *line != "---@class Actions")
        .skip(1)
        .take_while(|line| line.starts_with("---@field "))
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(",");
    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(actions)
            local names = {}
            for name in pairs(actions) do table.insert(names, name) end
            table.sort(names)
            actions.execute(table.concat(names, ','))
        end } } }",
    );
    dome.open_focused(window("window"));
    dome.press("main", "x");
    dome.publish(dome.now());

    assert_eq!(dome.effects().borrow().executed(), [expected]);
}

#[test]
fn sequential_binding_completes_without_yielding_at_execute() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(a) \
            a.execute('held') \
            a.close() \
            a.exit() \
        end } } }",
    );
    let a = dome.open_focused(window("A"));
    let b = dome.open_focused(window("B"));
    // The focus-adoption guard expires during this wait, so B stays selected
    // with no guard active when the binding runs.
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.publish(dome.now());

    let _held_execute = dome.hold_execute();
    let handle = dome.handle();
    dome.effects().borrow_mut().on_execute = Some(Box::new(move || {
        handle.window_focused(a, false);
        handle.handle_action(Action::Close);
    }));

    dome.press("main", "x");
    let result = dome.publish(dome.now());
    // A binding acts on the window that had focus when the key was pressed, even after
    // the callback moves focus to A.
    assert!(
        result.commands.contains(&CompositorCommand::Close(b)),
        "Close(B) from binding's a.close() while B is focused",
    );
    assert!(
        result.commands.contains(&CompositorCommand::Close(a)),
        "Close(A) from callback's focus(A) then Action::Close",
    );
    assert!(
        dome.effects().borrow().exited,
        "exit despite held execute, proving the binding ran to completion",
    );
    assert_eq!(dome.effects().borrow().executed(), ["held"]);
}

#[test]
fn broken_reload_does_not_change_installed_globals_or_keymaps() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "value = 'installed'\nreturn { keymaps = { main = { \
            x = function(a) a.execute(value) end \
        } } }",
    );
    let _w = dome.open_focused(window("w"));
    assert!(dome.published_state().animation_enabled);
    assert!(dome.reload(
        "value = 'candidate'\nreturn { animation_enabled = false, keymaps = { main = { x = function(a) a.execute(value) end } } }"
    ));
    assert!(!dome.published_state().animation_enabled);
    assert!(!dome.reload("value = 'broken'\nerror('broken')"));
    assert!(!dome.published_state().animation_enabled);
    dome.press("main", "x");
    dome.publish(dome.now());
    assert_eq!(dome.effects().borrow().executed(), ["candidate"]);
}

#[test]
fn mutation_before_lua_error_remains_applied() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(a) \
            a.focus_left() error('after mutation') \
        end } } }",
    );
    let first = dome.open_focused(window("first"));
    let _second = dome.open_focused(window("second"));
    dome.press("main", "x");
    let result = dome.publish(dome.now());
    assert_eq!(result.state.selected_window, Some(first));
}

#[test]
fn missing_binding_is_successful_without_effects() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new("return { keymaps = {} }");
    let first = dome.open_focused(window("first"));
    let _second = dome.open_focused(window("second"));
    dome.press("missing", "x");
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let result = dome.publish(dome.now());
    assert!(dome.effects().borrow().executed().is_empty());
    assert_eq!(result.state.selected_window, Some(first));
}

#[test]
fn closed_execute_completion_is_catchable_and_consumes_task() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return { keymaps = { main = { x = function(a) \
            local task = a.execute('closed') \
            local ok = pcall(function() task:await() end) \
            assert(not ok) \
            local again, message = pcall(function() task:await() end) \
            assert(not again and string.find(tostring(message), 'task already awaited')) \
            a.focus_left() \
        end } } }",
    );
    let first = dome.open_focused(window("first"));
    let _second = dome.open_focused(window("second"));
    drop(dome.hold_execute());
    dome.press("main", "x");
    let result = dome.publish(dome.now());
    assert_eq!(dome.effects().borrow().executed(), ["closed"]);
    assert_eq!(result.state.selected_window, Some(first));
}

#[test]
fn subscriptions_bound_each_ready_batch_to_its_initial_queue_length() {
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::task::{Context, Poll};

    struct WakeCount(AtomicUsize);
    impl futures::task::ArcWake for WakeCount {
        fn wake_by_ref(wake: &Arc<Self>) {
            wake.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let mut core = shared_core::<Logical>("return {}", Rc::default());
    let mut updates = core.subscribe();
    let now = Instant::now();
    core.step(now);
    core.step(now);
    let wake_count = Arc::new(WakeCount(AtomicUsize::new(0)));
    let waker = futures::task::waker(wake_count.clone());
    let mut context = Context::from_waker(&waker);
    assert!(matches!(
        Pin::new(&mut updates).poll_next(&mut context),
        Poll::Ready(Some(_))
    ));
    core.step(now);
    assert!(matches!(
        Pin::new(&mut updates).poll_next(&mut context),
        Poll::Ready(Some(_))
    ));
    let wakes_before = wake_count.0.load(Ordering::SeqCst);
    assert!(Pin::new(&mut updates).poll_next(&mut context).is_pending());
    assert!(wake_count.0.load(Ordering::SeqCst) > wakes_before);
    assert!(matches!(
        Pin::new(&mut updates).poll_next(&mut context),
        Poll::Ready(Some(_))
    ));
    core.stop(now);
    assert!(received(&mut updates).is_none());
}

#[test]
fn handles_and_owned_streams_can_move_to_platform_threads() {
    fn assert_send<T: Send>() {}
    fn assert_stream<U>(
        _: impl futures::Stream<Item = crate::DomeUpdate<U>> + Send + Unpin + 'static,
    ) {
    }
    assert_send::<CoreHandle<Logical>>();
    assert_send::<CoreHandle<crate::Physical>>();
    let mut logical = shared_core::<Logical>("return {}", Rc::default());
    let mut physical = shared_core::<crate::Physical>("return {}", Rc::default());
    assert_stream(logical.subscribe());
    assert_stream(physical.subscribe());
}

#[test]
fn invalid_initial_topology_fails_before_settings_are_applied() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), "return {}".into());
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    let result = futures::executor::block_on(TestCore::<Logical>::new(
        "config.lua".into(),
        "layout.lua".into(),
        Vec::new(),
        MonitorHandle::new(0),
        effects.clone(),
    ));
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("a monitor batch must not be empty")
    );
    assert!(effects.borrow().configuration_effects.is_empty());
}

#[test]
fn completed_reload_installs_appearance_margins_settings_environment_and_bindings() {
    use crate::test_harness::ConfigurationEffect;
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return {
            env = { DOME_TEST = 'old' },
            reserved_area = function() return { top = 2 } end,
            keymaps = { main = { x = function(a) a.execute('old') end } },
        }",
    );
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));

    assert!(dome.reload(
        "return {
            border_size = 3, log_level = 'debug', start_at_login = true,
            theme = 'latte', env = { DOME_TEST = 'new' },
            reserved_area = function() return { top = 9 } end,
            keymaps = { main = { y = function(a) a.execute('new') end } },
        }",
    ));

    let state = dome.published_state();
    assert_eq!(state.appearance.theme, crate::theme::Flavor::Latte);
    assert_eq!(state.monitors[0].work_area, PixelRect::new(0, 9, 100, 11));
    assert_eq!(state.monitors[0].border_thickness, crate::Length::new(3));
    assert_eq!(dome.published_keymaps(), ["main y"]);

    // Only the config that the reload replaced binds `x`, so the `x` press
    // must leave `executed` unchanged.
    dome.press("main", "x");
    dome.press("main", "y");
    dome.publish(dome.now());
    let effects = dome.effects().borrow();
    assert_eq!(effects.executed(), ["new"]);
    assert_eq!(effects.execute_environments[0]["DOME_TEST"], "new");
    let reload_effects: Vec<_> = effects
        .configuration_effects
        .iter()
        .skip_while(|e| {
            !matches!(
                e,
                ConfigurationEffect::SetLogLevel(crate::config::LogLevel::Debug)
            )
        })
        .collect();
    assert!(
        matches!(
            reload_effects.as_slice(),
            [
                ConfigurationEffect::SetLogLevel(crate::config::LogLevel::Debug),
                ConfigurationEffect::SyncLoginItem(true),
            ]
        ),
        "expected reload effects SetLogLevel(Debug), SyncLoginItem(true); got {reload_effects:?}",
    );
}

#[test]
fn environment_across_reload_uses_the_committed_value_at_each_invocation() {
    use crate::tests::fixtures::{TestDome, window};

    let mut dome = TestDome::new(
        "return {
            env = { DOME_TEST = 'old' },
            keymaps = { main = {
                x = function(a) a.execute('cmd') end,
            } },
        }",
    );
    dome.open_focused(window("w0"));

    dome.press("main", "x");
    dome.publish(dome.now());
    dome.run_action(Action::Execute {
        command: "launch".to_owned(),
    });
    dome.publish(dome.now());

    assert!(dome.reload(
        "return {
            env = { DOME_TEST = 'new' },
            keymaps = { main = {
                x = function(a) a.execute('cmd') end,
            } },
        }",
    ));

    dome.press("main", "x");
    dome.publish(dome.now());
    dome.run_action(Action::Execute {
        command: "launch".to_owned(),
    });
    dome.publish(dome.now());

    let effects = dome.effects().borrow();
    assert_eq!(effects.executed(), ["cmd", "cmd"]);
    assert_eq!(effects.launched(), ["launch", "launch"]);
    assert_eq!(
        effects
            .execute_environments
            .iter()
            .map(|environment| environment["DOME_TEST"].as_str())
            .collect::<Vec<_>>(),
        ["old", "new"]
    );
    assert_eq!(
        effects
            .launch_environments
            .iter()
            .map(|environment| environment["DOME_TEST"].as_str())
            .collect::<Vec<_>>(),
        ["old", "new"]
    );
}
