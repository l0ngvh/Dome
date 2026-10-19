mod fullscreen;

use futures::StreamExt;
use std::cell::RefCell;
use std::rc::Rc;

use crate::action::{Action, FocusTarget};
use crate::test_harness::{TestEffects as HarnessEffects, TestOwner as HarnessOwner};
use crate::tests::fixtures::configuration::config_source;
use crate::tests::fixtures::test_dome::TestMetadata;
use crate::{
    CompositorCommand, CoreHandle, FractionalLength, Logical, MonitorHandle, PixelRect,
    ReportedMonitor, UnitKind, WindowHandle,
};

async fn shared_owner<U: UnitKind>(
    source: &str,
    effects: Rc<RefCell<HarnessEffects>>,
) -> HarnessOwner<U> {
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), config_source(source));
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    HarnessOwner::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor("primary", 0)],
        MonitorHandle::new(0),
        effects,
    )
    .await
    .unwrap()
}

const PUBLICATION_PERIOD: std::time::Duration =
    std::time::Duration::from_nanos(1_000_000_000 / 120);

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
        FractionalLength::ZERO,
        false,
    );
    window
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn mixed_native_actions_and_completions_follow_enqueue_order() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut owner = shared_owner::<Logical>("return {}", Rc::default()).await;
            let handle = owner.handle();
            owner.start().await;

            let first = insert(&handle, 1, "first");
            handle.set_focus(first);
            let first_closed = handle.handle_action_with_completion(Action::Close);
            handle.window_destroyed(first);
            handle.handle_action(Action::Close);
            let second = insert(&handle, 2, "second");
            handle.set_focus(second);
            let second_closed = handle.handle_action_with_completion(Action::Close);
            let update = owner.step().await.pop().unwrap();
            first_closed.await.unwrap();
            second_closed.await.unwrap();

            assert!(!update.state.windows.contains_key(&first));
            assert_eq!(update.state.selected_window, Some(second));
            assert_eq!(
                update.commands,
                [
                    CompositorCommand::Close(first),
                    CompositorCommand::Close(second)
                ]
            );
            owner.stop().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn queued_stop_dispatches_earlier_operations_and_drops_later_completions() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let effects = Rc::new(RefCell::new(HarnessEffects::default()));
            effects
                .borrow_mut()
                .files
                .insert("config.lua".into(), config_source("return {}"));
            effects
                .borrow_mut()
                .files
                .insert("layout.lua".into(), "return {}".into());
            let mut owner = HarnessOwner::<Logical>::new(
                "config.lua".into(),
                "layout.lua".into(),
                vec![monitor("primary", 0)],
                MonitorHandle::new(0),
                effects.clone(),
            )
            .await
            .unwrap();
            let mut output = owner.subscribe();
            let handle = owner.handle();
            owner.start().await;
            output.next().await.unwrap();

            let before = handle.handle_action_with_completion(Action::Exit);
            handle.request_stop();
            let after = handle.handle_action_with_completion(Action::Exit);
            owner.finish().await;
            before.await.unwrap();
            assert!(effects.borrow().exited);
            assert_eq!(after.await.unwrap_err().to_string(), "application stopped");
            assert!(output.next().await.is_none());
            assert_eq!(
                handle.save_layout().await.unwrap_err().to_string(),
                "application stopped"
            );
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn publication_precedes_busy_input_and_clears_commands_once() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut owner = shared_owner::<Logical>("return {}", Rc::default()).await;
            let handle = owner.handle();
            owner.start().await;
            let window = insert(&handle, 1, "before backlog");
            handle.set_focus(window);
            let close = handle.handle_action_with_completion(Action::Close);
            let update = owner.step().await.pop().unwrap();
            close.await.unwrap();
            assert_eq!(
                update.state.windows[&window].metadata.title(),
                Some("before backlog")
            );
            assert_eq!(update.commands, [CompositorCommand::Close(window)]);

            owner
                .advance(PUBLICATION_PERIOD + std::time::Duration::from_nanos(1))
                .await;
            for index in 0..32 {
                handle.set_window_title(window, format!("backlog {index}"));
            }
            let updates = owner.step().await;
            assert_eq!(
                updates[0].state.windows[&window].metadata.title(),
                Some("before backlog")
            );
            let update = updates.last().unwrap();
            assert_eq!(
                update.state.windows[&window].metadata.title(),
                Some("backlog 31")
            );
            assert!(updates.iter().all(|update| update.commands.is_empty()));
            owner.stop().await;
        })
        .await;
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

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn focus_restores_minimized_membership_before_adoption() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut owner = shared_owner::<Logical>("return {}", Rc::default()).await;
            let handle = owner.handle();
            owner.start().await;
            let window = insert(&handle, 1, "restored");
            handle.window_minimized(window);
            handle.window_focused(window, true);
            let update = owner.step().await.pop().unwrap();
            assert!(!update.state.windows[&window].minimized);
            assert_eq!(update.state.selected_window, Some(window));
            owner.stop().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn physical_movement_restores_before_fullscreen_and_constraints() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut owner = shared_owner::<crate::Physical>("return {}", Rc::default()).await;
            let handle = owner.handle();
            owner.start().await;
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
            let update = owner.step().await.pop().unwrap();
            assert!(!update.state.windows[&window].minimized);
            assert_eq!(
                update.state.windows[&window].display_mode,
                crate::DisplayMode::Fullscreen
            );
            let (_, entry) = update
                .state
                .workspaces
                .iter()
                .flat_map(|workspace| &workspace.layout)
                .find(|(handle, _)| *handle == window)
                .unwrap();
            let crate::WorkspaceEntry::Fullscreen { rectangle, .. } = entry else {
                panic!("restored window must be fullscreen");
            };
            assert!(rectangle.width() < crate::Length::new(100));

            handle.window_moved(window, false, Some(false), None);
            let update = owner.step().await.pop().unwrap();
            assert_eq!(
                update.state.windows[&window].display_mode,
                crate::DisplayMode::Tiling
            );
            owner.stop().await;
        })
        .await;
}

#[test]
fn delayed_focus_is_suppressed_until_dispatch_time_reaches_guard_expiry() {
    use crate::tests::fixtures::{TestDome, window};

    fn selected_after(offset: std::time::Duration) -> Option<WindowHandle> {
        let mut dome = TestDome::new("return {}");
        let window = dome.open_focused(window("focused"));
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
fn initialization_fallback_layout_and_binding_use_the_shared_owner() {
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
    use crate::tests::fixtures::TestDome;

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
        assert!(dome.save_layout().contains("return"));
        dome.apply_layout("return {}");
        assert!(
            dome.reload("return { border_size = 19, log_level = 'warn', start_at_login = true }")
        );
        assert_eq!(
            dome.published_state().monitors[0].border_thickness,
            crate::Length::new(19)
        );
        assert_eq!(
            dome.effects().borrow().file_reads,
            ["config.lua", "layout.lua", "layout.lua", "config.lua"]
        );
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn missing_initial_configuration_uses_bundled_defaults() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let effects = Rc::new(RefCell::new(HarnessEffects::default()));
            effects
                .borrow_mut()
                .files
                .insert("layout.lua".into(), "return {}".into());
            let mut owner = HarnessOwner::<Logical>::new(
                "config.lua".into(),
                "layout.lua".into(),
                vec![monitor("primary", 0)],
                MonitorHandle::new(0),
                effects.clone(),
            )
            .await
            .unwrap();
            let initial = owner.start().await;
            assert_eq!(
                initial.state.monitors[0].border_thickness,
                crate::Length::new(4)
            );
            assert!(!owner.keymaps().borrow().published().is_empty());
            assert_eq!(effects.borrow().file_reads, ["config.lua", "layout.lua"]);
            owner.stop().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn subscriptions_receive_independent_state_and_commands() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut owner = shared_owner::<Logical>("return {}", Rc::default()).await;
            let mut desktop_shell = owner.subscribe();
            let mut ipc = owner.subscribe();
            let handle = owner.handle();
            owner.start().await;
            desktop_shell.next().await.unwrap();
            ipc.next().await.unwrap();
            let window = insert(&handle, 1, "a");
            handle.set_focus(window);
            handle.handle_action(Action::Close);
            let mut compositor = owner.step().await.pop().unwrap();
            let desktop_shell_update = desktop_shell.next().await.unwrap();
            let ipc_update = ipc.next().await.unwrap();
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
            let update = owner.step().await.pop().unwrap();
            assert!(update.state.windows.contains_key(&window));
            assert!(update.commands.is_empty());
            assert!(desktop_shell.next().await.unwrap().commands.is_empty());
            assert!(ipc.next().await.unwrap().commands.is_empty());
            owner.stop().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn every_subscription_is_required_and_disconnection_stops_the_owner() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for disconnected in 0..3 {
                let mut owner = shared_owner::<Logical>("return {}", Rc::default()).await;
                let mut desktop_shell = Some(owner.subscribe());
                let mut ipc = Some(owner.subscribe());
                let handle = owner.handle();
                owner.start().await;
                desktop_shell.as_mut().unwrap().next().await.unwrap();
                ipc.as_mut().unwrap().next().await.unwrap();

                match disconnected {
                    0 => owner.disconnect_observer(),
                    1 => drop(desktop_shell.take()),
                    2 => drop(ipc.take()),
                    _ => unreachable!(),
                }

                owner.finish().await;
                assert_eq!(
                    handle.save_layout().await.unwrap_err().to_string(),
                    "application stopped"
                );
                if let Some(output) = desktop_shell {
                    let _remaining_updates: Vec<_> = output.collect().await;
                }
                if let Some(output) = ipc {
                    let _remaining_updates: Vec<_> = output.collect().await;
                }
            }
        })
        .await;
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
    assert_eq!(dome.effects().borrow().executed, ["held"]);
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
    // B is selected. No focus-adoption guard is active.
    dome.publish(dome.now());

    let _held_execute = dome.hold_execute();
    let handle = dome.handle();
    dome.effects().borrow_mut().on_execute = Some(Box::new(move || {
        handle.window_focused(a, false);
        handle.handle_action(Action::Close);
    }));

    dome.press("main", "x");
    let result = dome.publish(dome.now());
    // The binding's a.close() closes B (the focused window at binding time).
    assert!(
        result.commands.contains(&CompositorCommand::Close(b)),
        "Close(B) from binding's a.close() while B is focused",
    );
    // After the binding completes, the callback's queued focus(A) changes
    // selection to A, then HandleAction(Close) closes A.
    assert!(
        result.commands.contains(&CompositorCommand::Close(a)),
        "Close(A) from callback's focus(A) then Action::Close",
    );
    assert!(
        dome.effects().borrow().exited,
        "exit despite held execute, proving the binding ran to completion",
    );
    assert_eq!(dome.effects().borrow().executed, ["held"]);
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
    let keymaps = dome.published_keymaps();
    assert!(!dome.reload("value = 'candidate'\nerror('broken')"));
    assert_eq!(dome.published_keymaps(), keymaps);
    dome.press("main", "x");
    dome.publish(dome.now());
    assert_eq!(dome.effects().borrow().executed, ["installed"]);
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
    assert!(dome.effects().borrow().executed.is_empty());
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
    assert_eq!(dome.effects().borrow().executed, ["closed"]);
    assert_eq!(result.state.selected_window, Some(first));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn subscriptions_bound_each_ready_batch_to_its_initial_queue_length() {
    tokio::task::LocalSet::new()
        .run_until(async {
            use futures::Stream;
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

            let mut owner = shared_owner::<Logical>("return {}", Rc::default()).await;
            let mut updates = owner.subscribe();
            owner.start().await;
            owner.step().await;
            let wake_count = Arc::new(WakeCount(AtomicUsize::new(0)));
            let waker = futures::task::waker(wake_count.clone());
            let mut context = Context::from_waker(&waker);
            assert!(matches!(
                Pin::new(&mut updates).poll_next(&mut context),
                Poll::Ready(Some(_))
            ));
            owner.step().await;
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
            owner.stop().await;
            assert!(updates.next().await.is_none());
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn handles_and_owned_streams_can_move_to_platform_threads() {
    fn assert_send<T: Send>() {}
    fn assert_stream<U>(
        _: impl futures::Stream<Item = crate::DomeUpdate<U>> + Send + Unpin + 'static,
    ) {
    }
    assert_send::<CoreHandle<Logical>>();
    assert_send::<CoreHandle<crate::Physical>>();
    let mut logical = shared_owner::<Logical>("return {}", Rc::default()).await;
    let mut physical = shared_owner::<crate::Physical>("return {}", Rc::default()).await;
    assert_stream(logical.subscribe());
    assert_stream(physical.subscribe());
}

#[tokio::test(flavor = "current_thread")]
async fn invalid_initial_topology_fails_before_settings_are_applied() {
    let effects = Rc::new(RefCell::new(HarnessEffects::default()));
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), "return {}".into());
    effects
        .borrow_mut()
        .files
        .insert("layout.lua".into(), "return {}".into());
    let result = HarnessOwner::<Logical>::new(
        "config.lua".into(),
        "layout.lua".into(),
        Vec::new(),
        MonitorHandle::new(0),
        effects.clone(),
    )
    .await;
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

    // Old binding is gone and the new binding runs after the completed reload.
    dome.press("main", "x");
    dome.press("main", "y");
    dome.publish(dome.now());
    // Platform configuration effects include initial installation and reload.
    let effects = dome.effects().borrow();
    assert_eq!(effects.executed, ["new"]);
    assert_eq!(effects.execute_environments[0]["DOME_TEST"], "new");
    assert_eq!(
        effects.file_reads,
        ["config.lua", "layout.lua", "config.lua"]
    );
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
    dome.launch_completion("launch").unwrap();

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
    dome.launch_completion("launch").unwrap();

    let effects = dome.effects().borrow();
    assert_eq!(effects.executed, ["cmd", "cmd"]);
    assert_eq!(effects.launched, ["launch", "launch"]);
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
