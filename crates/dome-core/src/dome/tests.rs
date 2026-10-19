mod fullscreen;

use futures::StreamExt;
use std::cell::RefCell;
use std::rc::Rc;

use crate::action::Action;
use crate::tests::fixtures::configuration::config_source;
use crate::tests::fixtures::effects::TestEffects;
use crate::tests::fixtures::keymap::RecordingKeymap;
use crate::tests::fixtures::owner::TestOwner;
use crate::tests::fixtures::test_dome::TestMetadata;
use crate::{
    CompositorCommand, CoreHandle, Dome, FractionalLength, Logical, MonitorHandle, PixelRect,
    ReportedMonitor, UnitKind, WindowHandle,
};

const PUBLICATION_PERIOD: std::time::Duration =
    std::time::Duration::from_nanos(1_000_000_000 / 120);

async fn boot<U: UnitKind>(
    source: &str,
    effects: Rc<RefCell<TestEffects>>,
) -> (Dome<U>, CoreHandle<U>) {
    let source = config_source(source);
    effects
        .borrow_mut()
        .file_sources
        .push_back(Box::pin(async move { Ok(source) }));
    effects
        .borrow_mut()
        .file_sources
        .push_back(Box::pin(async { Ok("return {}".into()) }));
    Dome::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor("primary", 0)],
        MonitorHandle::new(0),
        TestEffects::platform_operations(effects),
        Box::new(Rc::new(RefCell::new(RecordingKeymap::default()))),
    )
    .await
    .unwrap()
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
        FractionalLength::ZERO,
        false,
    );
    window
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn mixed_native_actions_and_completions_follow_enqueue_order() {
    let (core, handle) = boot::<Logical>("return {}", Rc::default()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;

    let first = insert(&handle, 1, "first");
    handle.set_focus(first);
    let first_closed = handle.handle_action_with_completion(Action::Close);
    handle.window_destroyed(first);
    handle.handle_action(Action::Close);
    let second = insert(&handle, 2, "second");
    handle.set_focus(second);
    let second_closed = handle.handle_action_with_completion(Action::Close);
    running.poll_pending().await;
    first_closed.await.unwrap();
    second_closed.await.unwrap();

    for update in running.publications().await {
        assert!(!update.state.windows.contains_key(&first));
        assert_eq!(update.state.selected_window, Some(second));
        assert_eq!(
            update.commands,
            [
                CompositorCommand::Close(first),
                CompositorCommand::Close(second)
            ]
        );
    }
    running.stop().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn queued_stop_dispatches_earlier_operations_and_drops_later_completions() {
    let effects = Rc::new(RefCell::new(TestEffects::default()));
    let (core, handle) = boot::<Logical>("return {}", effects.clone()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;
    let before = handle.handle_action_with_completion(Action::Exit);
    handle.request_stop();
    let after = handle.handle_action_with_completion(Action::Exit);
    running.finish().await;
    before.await.unwrap();
    assert!(effects.borrow().exited);
    assert_eq!(after.await.unwrap_err().to_string(), "application stopped");
    for output in &mut running.outputs {
        assert!(output.next().await.is_none());
    }
    assert_eq!(
        handle.save_layout().await.unwrap_err().to_string(),
        "application stopped"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn publication_precedes_busy_input_and_clears_commands_once() {
    let (core, handle) = boot::<Logical>("return {}", Rc::default()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;
    let window = insert(&handle, 1, "before backlog");
    handle.set_focus(window);
    let close = handle.handle_action_with_completion(Action::Close);
    running.poll_pending().await;
    close.await.unwrap();

    tokio::time::sleep(PUBLICATION_PERIOD).await;
    for index in 0..32 {
        handle.set_window_title(window, format!("backlog {index}"));
    }
    for update in running.publications().await {
        assert_eq!(
            update.state.windows[&window].metadata.title(),
            Some("before backlog")
        );
        assert_eq!(update.commands, [CompositorCommand::Close(window)]);
    }
    for output in &mut running.outputs {
        assert!(futures::poll!(output.next()).is_pending());
    }

    for update in running.publications().await {
        assert_eq!(
            update.state.windows[&window].metadata.title(),
            Some("backlog 31")
        );
        assert!(update.commands.is_empty());
    }
    for output in &mut running.outputs {
        assert!(futures::poll!(output.next()).is_pending());
    }
    running.stop().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn pending_external_requests_do_not_block_input_or_each_others_completion() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let effects = Rc::new(RefCell::new(TestEffects::default()));
            let (core, handle) = boot::<Logical>("return {}", effects.clone()).await;
            let (launch_sender, launch_receiver) = tokio::sync::oneshot::channel();
            effects
                .borrow_mut()
                .launch_completions
                .push_back(Box::pin(async move { launch_receiver.await.unwrap() }));
            let (save_sender, save_receiver) = tokio::sync::oneshot::channel();
            effects
                .borrow_mut()
                .layout_save_completions
                .push_back(Box::pin(async move { save_receiver.await.unwrap() }));
            let (read_sender, read_receiver) = tokio::sync::oneshot::channel();
            effects
                .borrow_mut()
                .file_sources
                .push_back(Box::pin(async move { read_receiver.await.unwrap() }));
            let mut running = TestOwner::new(core, handle.clone());
            running.publications().await;
            let mut launch = Box::pin(handle.handle_action_with_completion(Action::Execute {
                command: "pending launch".into(),
            }));
            let mut save = Box::pin(handle.save_layout());
            let mut apply = Box::pin(handle.apply_layout());
            let window = insert(&handle, 1, "while pending");
            handle.set_focus(window);
            let close = handle.handle_action_with_completion(Action::Close);
            running.poll_pending().await;
            close.await.unwrap();

            assert!(futures::poll!(launch.as_mut()).is_pending());
            assert!(futures::poll!(save.as_mut()).is_pending());
            assert!(futures::poll!(apply.as_mut()).is_pending());
            assert_eq!(effects.borrow().launched, ["pending launch"]);
            assert_eq!(effects.borrow().layout_saves.len(), 1);
            assert_eq!(
                effects.borrow().file_reads,
                ["config.lua", "layout.lua", "layout.lua"]
            );

            for update in running.publications().await {
                assert_eq!(update.commands, [CompositorCommand::Close(window)]);
                assert!(update.state.windows.contains_key(&window));
            }
            assert!(futures::poll!(launch.as_mut()).is_pending());
            assert!(futures::poll!(save.as_mut()).is_pending());
            assert!(futures::poll!(apply.as_mut()).is_pending());

            read_sender.send(Ok("return {}".into())).unwrap();
            apply.await.unwrap();
            assert!(futures::poll!(launch.as_mut()).is_pending());
            assert!(futures::poll!(save.as_mut()).is_pending());
            launch_sender.send(Ok(())).unwrap();
            launch.await.unwrap();
            assert!(futures::poll!(save.as_mut()).is_pending());
            save_sender.send(Ok(())).unwrap();
            save.await.unwrap();
            running.stop().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn reload_and_binding_run_locally_without_retaining_the_core_borrow() {
    tokio::task::LocalSet::new().run_until(async {
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        let (core, handle) = boot::<Logical>("return {}", effects.clone()).await;
        effects.borrow_mut().file_sources.push_back(Box::pin(async {
            Ok(config_source("return { border_size = 7, keymaps = { main = { x = function(a) a.close() end } } }"))
        }));
        let mut running = TestOwner::new(core, handle.clone());
        running.publications().await;
        handle.reload();
        let window = insert(&handle, 1, "during reload");
        handle.set_focus(window);
        let completed = handle.handle_action_with_completion(Action::Grow);
        running.poll_pending().await;
        completed.await.unwrap();
        let [update, _, _] = running.publications().await;
        assert_eq!(update.state.monitors[0].border_thickness, crate::Length::new(7));
        assert_eq!(effects.borrow().file_reads, ["config.lua", "layout.lua", "config.lua"]);

        handle.run_binding("main".into(), "x".parse().unwrap());
        running.poll_pending().await;
        for update in running.publications().await {
            assert_eq!(update.commands, [CompositorCommand::Close(window)]);
        }
        running.stop().await;
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn monitor_operation_recomputes_reserved_area_for_new_monitor_names() {
    tokio::task::LocalSet::new().run_until(async {
        let (core, handle) = boot::<Logical>(
            "return { reserved_area = function(monitor) if monitor.name == 'added' then return { top = 3 } end end }",
            Rc::default(),
        ).await;
        let mut running = TestOwner::new(core, handle.clone());
        running.publications().await;
        handle.apply_monitors(vec![monitor("primary", 0), monitor("added", 1)], MonitorHandle::new(0));
        running.poll_pending().await;
        let [update, _, _] = running.publications().await;
        let added = update.state.monitors.iter().find(|monitor| monitor.handle == MonitorHandle::new(1)).unwrap();
        assert_eq!(added.work_area, PixelRect::new(0, 3, 100, 77));
        running.stop().await;
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn focus_restores_minimized_membership_before_adoption() {
    let (core, handle) = boot::<Logical>("return {}", Rc::default()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;
    let window = insert(&handle, 1, "restored");
    handle.window_minimized(window);
    handle.window_focused(window, true);
    running.poll_pending().await;
    for update in running.publications().await {
        assert!(!update.state.windows[&window].minimized);
        assert_eq!(update.state.selected_window, Some(window));
    }
    running.stop().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn physical_movement_restores_before_fullscreen_and_constraints() {
    let (core, handle) = boot::<crate::Physical>("return {}", Rc::default()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;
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
    running.poll_pending().await;
    let [update, _, _] = running.publications().await;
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
    running.poll_pending().await;
    let [update, _, _] = running.publications().await;
    assert_eq!(
        update.state.windows[&window].display_mode,
        crate::DisplayMode::Tiling
    );
    running.stop().await;
}

#[tokio::test(flavor = "current_thread")]
async fn delayed_focus_is_suppressed_until_dispatch_time_reaches_guard_expiry() {
    use crate::core_handle::FocusTrace;

    let (core, handle) = boot::<Logical>("return {}", Rc::default()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;
    let window = insert(&handle, 731, "focused");
    handle.window_focused(window, false);
    running.poll_pending().await;
    let trace = FocusTrace {
        origin: "synthetic_delayed_callback",
        process_id: Some(42),
        started_at: std::time::Instant::now() - std::time::Duration::from_secs(2),
    };
    handle.handle_action(Action::Focus {
        target: crate::action::FocusTarget::Workspace {
            name: "empty".into(),
            monitor: None,
        },
    });
    handle.window_focused_with_trace(window, false, trace);
    running.poll_pending().await;
    assert_eq!(running.publications().await[0].state.selected_window, None);
    tokio::time::sleep(std::time::Duration::from_millis(510)).await;
    running.publications().await;
    handle.window_focused_with_trace(window, false, trace);
    running.poll_pending().await;
    assert_eq!(
        running.publications().await[0].state.selected_window,
        Some(window)
    );

    running.stop().await;
}

struct Startup {
    core: Dome<Logical>,
    handle: CoreHandle<Logical>,
    effects: Rc<RefCell<TestEffects>>,
    keymaps: Rc<RefCell<RecordingKeymap>>,
}

impl Startup {
    async fn new(source: anyhow::Result<String>, layout: anyhow::Result<String>) -> Self {
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async move { source }));
        effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async move { layout }));
        let keymaps = Rc::new(RefCell::new(RecordingKeymap::default()));
        let (core, handle) = Dome::new(
            "chosen-config.lua".into(),
            "chosen-layout.lua".into(),
            vec![monitor("primary", 0)],
            MonitorHandle::new(0),
            TestEffects::platform_operations(effects.clone()),
            Box::new(keymaps.clone()),
        )
        .await
        .unwrap();
        Self {
            core,
            handle,
            effects,
            keymaps,
        }
    }
}

fn settings(effects: &RefCell<TestEffects>) -> (Vec<String>, Vec<bool>) {
    use crate::tests::fixtures::effects::ConfigurationEffect;
    let effects = effects.borrow();
    let levels = effects
        .configuration_effects
        .iter()
        .filter_map(|effect| match effect {
            ConfigurationEffect::SetLogLevel(level) => Some(level.as_str().to_owned()),
            _ => None,
        })
        .collect();
    let login = effects
        .configuration_effects
        .iter()
        .filter_map(|effect| match effect {
            ConfigurationEffect::SyncLoginItem(enabled) => Some(*enabled),
            _ => None,
        })
        .collect();
    (levels, login)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn missing_broken_non_table_and_log_conversion_failures_install_bundled_defaults() {
    let bundled = Startup::new(Ok("return dome.defaults()".into()), Ok("return {}".into())).await;
    let expected_settings = settings(&bundled.effects);
    let expected_keymaps = bundled.keymaps.borrow().bound.clone();
    let mut bundled_running = TestOwner::new(bundled.core, bundled.handle);
    let [expected, _, _] = bundled_running.publications().await;
    bundled_running.stop().await;
    let mut sources = vec![Err(
        std::io::Error::from(std::io::ErrorKind::NotFound).into()
    )];
    sources.extend([
        "return { border_size = 7, start_at_login = true",
        "return 42",
        "local config = { border_size = 7 }",
        "dome.log_info(setmetatable({}, { __tostring = function() error('cannot stringify') end })) return { border_size = 7 }",
        "dome.log_warn(setmetatable({}, { __tostring = function() error({}) end })) return { border_size = 7 }",
    ].into_iter().map(|source| Ok(source.to_owned())));
    for source in sources {
        let startup = Startup::new(source, Ok("return {}".into())).await;
        assert_eq!(settings(&startup.effects), expected_settings);
        assert_eq!(startup.keymaps.borrow().bound, expected_keymaps);
        assert_eq!(startup.keymaps.borrow().publications, 1);
        assert_eq!(
            startup.effects.borrow().file_reads,
            ["chosen-config.lua", "chosen-layout.lua"]
        );
        let mut running = TestOwner::new(startup.core, startup.handle);
        let [actual, _, _] = running.publications().await;
        assert_eq!(actual.state.monitors, expected.state.monitors);
        assert_eq!(
            actual.state.appearance.theme,
            expected.state.appearance.theme
        );
        assert_eq!(actual.state.appearance.font, expected.state.appearance.font);
        assert!(actual.commands.is_empty());
        running.stop().await;
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn initialized_settings_keymaps_layout_and_binding_are_ready_before_run() {
    tokio::task::LocalSet::new().run_until(async {
        let startup = Startup::new(
            Ok("return { border_size = 7, log_level = 'error', start_at_login = true, keymaps = { main = { z = function(a) a.exit() end } } }".into()),
            Ok("return { primary = { saved = { layout = 'scrolling', column_width = '30%' } } }".into()),
        ).await;
        assert_eq!(settings(&startup.effects), (vec!["error".to_owned()], vec![true]));
        assert!(startup.keymaps.borrow().bound["main"].contains(&"z".parse().unwrap()));
        assert!(!startup.effects.borrow().exited);
        let mut running = TestOwner::new(startup.core, startup.handle.clone());
        let [initial, _, _] = running.publications().await;
        assert_eq!(initial.state.monitors[0].border_thickness, crate::Length::new(7));
        let save = startup.handle.save_layout();
        running.poll_pending().await;
        save.await.unwrap();
        {
            let effects = startup.effects.borrow();
            let (path, saved) = &effects.layout_saves[0];
            assert_eq!(path, "chosen-layout.lua");
            assert_eq!(
                saved.workspace("primary", "saved").unwrap().tiling,
                crate::PreferredTiling::Scrolling(crate::PreferredScrolling {
                    column_width: Some(crate::SizeConstraint::Percent(30.0)),
                    ..Default::default()
                })
            );
        }
        startup.handle.run_binding("main".into(), "z".parse().unwrap());
        running.poll_pending().await;
        running.publications().await;
        assert!(startup.effects.borrow().exited);
        running.stop().await;
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn invalid_initial_layout_falls_back_without_discarding_valid_config() {
    for layout in [
        Err(std::io::Error::from(std::io::ErrorKind::NotFound).into()),
        Ok("return {".into()),
    ] {
        let startup = Startup::new(Ok("return { border_size = 9 }".into()), layout).await;
        let mut running = TestOwner::new(startup.core, startup.handle);
        let [initial, _, _] = running.publications().await;
        assert_eq!(
            initial.state.monitors[0].border_thickness,
            crate::Length::new(9)
        );
        assert!(!initial.state.workspaces.is_empty());
        running.stop().await;
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn fallback_preserves_paths_for_reload_apply_and_save() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let startup = Startup::new(Ok("return {".into()), Ok("return {}".into())).await;
            let mut running = TestOwner::new(startup.core, startup.handle.clone());
            running.publications().await;
            let save = startup.handle.save_layout();
            running.poll_pending().await;
            save.await.unwrap();
            startup
                .effects
                .borrow_mut()
                .file_sources
                .push_back(Box::pin(async { Ok("return {}".into()) }));
            let apply = startup.handle.apply_layout();
            running.poll_pending().await;
            apply.await.unwrap();
            startup
                .effects
                .borrow_mut()
                .file_sources
                .push_back(Box::pin(async {
                    Ok(
                        "return { border_size = 19, log_level = 'warn', start_at_login = true }"
                            .into(),
                    )
                }));
            startup.handle.reload();
            running.poll_pending().await;
            let [reloaded, _, _] = running.publications().await;
            assert_eq!(
                reloaded.state.monitors[0].border_thickness,
                crate::Length::new(19)
            );
            assert_eq!(
                startup.effects.borrow().layout_saves[0].0,
                "chosen-layout.lua"
            );
            assert_eq!(
                startup.effects.borrow().file_reads,
                [
                    "chosen-config.lua",
                    "chosen-layout.lua",
                    "chosen-layout.lua",
                    "chosen-config.lua",
                ]
            );
            assert_eq!(
                settings(&startup.effects).0.last().map(String::as_str),
                Some("warn")
            );
            assert_eq!(settings(&startup.effects).1.last(), Some(&true));
            running.stop().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn subscriptions_receive_independent_state_and_commands() {
    let (core, handle) = boot::<Logical>("return {}", Rc::default()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;
    let window = insert(&handle, 1, "a");
    handle.set_focus(window);
    handle.handle_action(Action::Close);
    running.poll_pending().await;
    let [mut compositor, desktop_shell, ipc] = running.publications().await;
    for update in [&compositor, &desktop_shell, &ipc] {
        assert_eq!(
            update.state.windows[&window].display_mode,
            crate::DisplayMode::Tiling
        );
        assert_eq!(update.state.windows[&window].metadata.title(), Some("a"));
        assert_eq!(update.commands, [CompositorCommand::Close(window)]);
    }
    compositor.state.windows.remove(&window);
    compositor.commands.clear();
    assert!(desktop_shell.state.windows.contains_key(&window));
    assert_eq!(ipc.commands, [CompositorCommand::Close(window)]);
    for update in running.publications().await {
        assert!(update.state.windows.contains_key(&window));
        assert!(update.commands.is_empty());
    }
    running.stop().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn every_subscription_is_required_and_disconnection_stops_the_owner() {
    for disconnected in 0..3 {
        let (core, handle) = boot::<Logical>("return {}", Rc::default()).await;
        let mut running = TestOwner::new(core, handle.clone());
        running.publications().await;
        running.outputs[disconnected] = Box::pin(futures::stream::empty());
        running.finish().await;
        assert_eq!(
            handle.save_layout().await.unwrap_err().to_string(),
            "application stopped"
        );
        for output in &mut running.outputs {
            while output.next().await.is_some() {}
        }
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn execute_submits_eagerly_and_lua_awaits_one_result_without_blocking_input() {
    tokio::task::LocalSet::new().run_until(async {
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        let (core, handle) = boot::<Logical>(
            "return { keymaps = { main = { x = function(a) local task = a.execute('waiting') a.mode('submitted') local output = task:await() assert(output.stdout == 'done') a.close() end } } }",
            effects.clone(),
        ).await;
        let mut running = TestOwner::new(core, handle.clone());
        running.publications().await;
        let window = insert(&handle, 1, "before");
        handle.set_focus(window);
        let (release, completion) = futures::channel::oneshot::channel();
        effects.borrow_mut().completions.push_back(completion);
        handle.run_binding("main".into(), "x".parse().unwrap());
        running.poll_pending().await;
        running.publications().await;
        assert_eq!(effects.borrow().executed, ["waiting"]);
        handle.set_window_title(window, "while waiting".into());
        running.poll_pending().await;
        let [pending, _, _] = running.publications().await;
        assert_eq!(pending.state.windows[&window].metadata.title(), Some("while waiting"));
        assert!(pending.commands.is_empty());
        release.send(Ok(std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: b"done".to_vec(),
            stderr: Vec::new(),
        })).unwrap();
        for update in running.publications().await {
            assert_eq!(update.commands, [CompositorCommand::Close(window)]);
        }
        handle.handle_action(Action::Execute { command: "unawaited".into() });
        running.poll_pending().await;
        assert_eq!(effects.borrow().executed, ["waiting", "unawaited"]);
        running.stop().await;
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn subscriptions_bound_each_ready_batch_to_its_initial_queue_length() {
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

    let (mut core, handle) = boot::<Logical>("return {}", Rc::default()).await;
    let mut updates = core.subscribe();
    let mut running = TestOwner::new(core, handle);
    running.publications().await;
    running.publications().await;
    let wake_count = Arc::new(WakeCount(AtomicUsize::new(0)));
    let waker = futures::task::waker(wake_count.clone());
    let mut context = Context::from_waker(&waker);
    assert!(matches!(
        Pin::new(&mut updates).poll_next(&mut context),
        Poll::Ready(Some(_))
    ));
    running.publications().await;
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
    running.stop().await;
    assert!(updates.next().await.is_none());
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
    let (mut logical, _) = boot::<Logical>("return {}", Rc::default()).await;
    let (mut physical, _) = boot::<crate::Physical>("return {}", Rc::default()).await;
    assert_stream(logical.subscribe());
    assert_stream(physical.subscribe());
}

#[tokio::test(flavor = "current_thread")]
async fn invalid_initial_topology_fails_before_keymaps_and_settings_are_published() {
    let effects = Rc::new(RefCell::new(TestEffects::default()));
    effects
        .borrow_mut()
        .file_sources
        .push_back(Box::pin(async { Ok("return {}".into()) }));
    effects
        .borrow_mut()
        .file_sources
        .push_back(Box::pin(async { Ok("return {}".into()) }));
    let keymaps = Rc::new(RefCell::new(RecordingKeymap::default()));
    let result = Dome::<Logical>::new(
        "config.lua".into(),
        "layout.lua".into(),
        Vec::new(),
        MonitorHandle::new(0),
        TestEffects::platform_operations(effects.clone()),
        Box::new(keymaps.clone()),
    )
    .await;
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("a monitor batch must not be empty")
    );
    assert_eq!(keymaps.borrow().publications, 0);
    assert!(effects.borrow().configuration_effects.is_empty());
}
