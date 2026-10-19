use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    DisplayMode, DomeUpdate, FractionalLength, Logical, ManagedWindow, MonitorHandle, PixelRect,
    PublishedState, WindowHandle, WorkspaceEntry,
};
use futures::StreamExt;

use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, configured_core, native_window_server,
    observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::{MonitorObservation, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::window_server::reconcile::WindowChange;
use crate::platform::macos::window_server::{
    AppObservation, NativeWindowServer, SimulatedWindowServer, WindowNotification,
};

const MASTER: &str = "return { layout = 'master', border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }";

fn monitor(id: u32, area: PixelRect<Logical>, primary: bool) -> MonitorObservation {
    MonitorObservation {
        display_id: id,
        name: if id == 10 { "Primary" } else { "Secondary" }.into(),
        x: area.x().value() as f64,
        y: 0.0,
        width: area.width().value() as f64,
        height: 800.0,
        top_inset: area.y().value() as f64,
        bottom_inset: (800 - area.bottom().value()) as f64,
        is_primary: primary,
        backing_scale: 2.0,
    }
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: Some("Primary".into()),
        },
    }
}

async fn frame(
    windows: &SimulatedWindowServer,
    id: WindowHandle,
    expected: impl Fn(PixelRect<Logical>) -> bool,
) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while !expected(windows.frame(id)) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "native learning placement for {id:?}: frame={:?}, last_placement={:?}, minimized={}",
            windows.frame(id),
            windows.last_placement(id),
            windows.minimized(id)
        )
    });
}

async fn publication(
    coordination: &mut CoreCompositor,
    expected: impl Fn(&PublishedState<Logical>) -> bool,
) -> PublishedState<Logical> {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let state = coordination
                .publications
                .next()
                .await
                .expect("Core publication")
                .state;
            if expected(&state) {
                return state;
            }
        }
    })
    .await
    .expect("constraint learning publication")
}

async fn round_trip(
    coordination: &mut CoreCompositor,
    windows: &SimulatedWindowServer,
    id: WindowHandle,
    expected_width: u32,
) {
    coordination.core_handle.handle_action(workspace("other"));
    frame(windows, id, |rectangle| rectangle.x().value() >= 1199).await;
    publication(coordination, |state| {
        state
            .workspaces
            .iter()
            .any(|workspace| workspace.id == state.focused_workspace && workspace.name == "other")
    })
    .await;
    coordination.core_handle.handle_action(workspace("0"));
    let state = publication(coordination, |state| {
        state
            .workspaces
            .iter()
            .any(|workspace| workspace.id == state.focused_workspace && workspace.name == "0")
    })
    .await;
    let intended = state
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.layout)
        .find_map(|(window, entry)| match entry {
            WorkspaceEntry::Tiling { rectangle, .. } if *window == id => Some(*rectangle),
            _ => None,
        })
        .expect("restored tiled window");
    frame(windows, id, |rectangle| {
        rectangle
            == PixelRect::new(
                intended.x().value(),
                intended.y().value(),
                expected_width,
                intended.height().value(),
            )
    })
    .await;
    assert!(!windows.minimized(id));
}

async fn observe_clamp(
    coordination: &mut CoreCompositor,
    server: &NativeWindowServer,
    windows: &SimulatedWindowServer,
    id: WindowHandle,
    radius: f64,
) {
    tokio::time::sleep(Duration::from_millis(210)).await;
    let mut observation = observed_window(id, windows.frame(id));
    observation.corner_radius = Some(FractionalLength::new(radius));
    let now = Instant::now();
    server
        .state
        .borrow()
        .notifications
        .send(WindowNotification::PostMovementGeometryObserved {
            app: AppObservation::new(
                PROCESS_ID,
                vec![observation.clone()],
                [(id, observation)].into_iter().collect(),
                [id].into_iter().collect(),
                now,
            ),
        })
        .unwrap();
    publication(coordination, |state| state.workspaces.iter().flat_map(|workspace| &workspace.layout).any(|(window, entry)| {
        *window == id && matches!(entry, WorkspaceEntry::Tiling { corner_radius, .. } if *corner_radius == FractionalLength::new(radius))
    })).await;
}

async fn width_probe(
    coordination: &mut CoreCompositor,
    server: &NativeWindowServer,
    windows: &SimulatedWindowServer,
    expected: u32,
) {
    let id = WindowHandle::new(41);
    windows.move_externally(id, INITIAL);
    windows.maximum_width(id, Some(400));
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
    frame(windows, id, |rectangle| {
        rectangle.x().value() == 0 && rectangle.width().value() == 400
    })
    .await;
    assert_eq!(windows.last_placement(id), Some(AREA));
    observe_clamp(coordination, server, windows, id, 7.0).await;
    windows.maximum_width(id, None);
    round_trip(coordination, windows, id, expected).await;
    server
        .state
        .borrow()
        .notifications
        .send(WindowNotification::WindowRemoved(id))
        .unwrap();
    publication(coordination, |state| !state.windows.contains_key(&id)).await;
    server.forget_window(id).unwrap();
}

async fn advance_learning_time(duration: Duration) {
    tokio::time::pause();
    tokio::time::advance(duration).await;
    tokio::time::resume();
    tokio::time::sleep(Duration::from_millis(30)).await;
}

#[tokio::test(flavor = "current_thread")]
async fn identical_and_primary_flag_only_reads_pause_learning_until_completion() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[(WindowHandle::new(41), INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core(MASTER, vec![primary_monitor()]).await;
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            width_probe(&mut coordination, &server, &windows, 400).await;
            for primary in [true, false] {
                coordination
                    .display_reads
                    .send(Ok(vec![monitor(10, AREA, primary)]))
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(30)).await;
                width_probe(&mut coordination, &server, &windows, 1200).await;
                advance_learning_time(Duration::from_secs(11)).await;
                width_probe(&mut coordination, &server, &windows, 400).await;
            }
            coordination.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn read_success_replaces_deadline_without_changing_geometry() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[(WindowHandle::new(41), INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core(MASTER, vec![primary_monitor()]).await;
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            coordination
                .display_reads
                .send(Ok(vec![monitor(10, AREA, true)]))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            advance_learning_time(Duration::from_secs(9)).await;
            coordination
                .display_reads
                .send(Ok(vec![monitor(10, AREA, true)]))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            advance_learning_time(Duration::from_secs(1)).await;
            width_probe(&mut coordination, &server, &windows, 1200).await;
            advance_learning_time(Duration::from_secs(10)).await;
            width_probe(&mut coordination, &server, &windows, 400).await;
            coordination.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn read_empty_or_failed_neither_restarts_nor_begins_learning_pause() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[(WindowHandle::new(41), INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core(MASTER, vec![primary_monitor()]).await;
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            coordination
                .display_reads
                .send(Ok(vec![monitor(10, AREA, true)]))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            advance_learning_time(Duration::from_secs(9)).await;
            coordination.display_reads.send(Ok(vec![])).unwrap();
            coordination
                .display_reads
                .send(Err(anyhow::anyhow!("enumeration failed")))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
            width_probe(&mut coordination, &server, &windows, 1200).await;
            advance_learning_time(Duration::from_secs(1)).await;
            for result in [Ok(vec![]), Err(anyhow::anyhow!("enumeration failed"))] {
                coordination.display_reads.send(result).unwrap();
                tokio::time::sleep(Duration::from_millis(30)).await;
                width_probe(&mut coordination, &server, &windows, 400).await;
            }
            coordination.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn crossing_uses_full_bounds_above_system_area_and_no_overlap_learns_constraints() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for (initial, expected) in [
                (PixelRect::new(1300, 10, 300, 40), 1200),
                (PixelRect::new(3000, 10, 300, 40), 400),
            ] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, initial)]);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let mut primary = primary_monitor();
                primary.work_area = PixelRect::new(0, 100, 1200, 700);
                let mut secondary = primary.clone();
                secondary.handle = MonitorHandle::new(20);
                secondary.device_name = "Secondary".into();
                secondary.cg_display_id = Some(20);
                secondary.bounds = PixelRect::new(1200, 0, 1200, 800).to_dimension();
                secondary.work_area = PixelRect::new(1200, 100, 1200, 700);
                let (core, handle) = configured_core(MASTER, vec![primary, secondary]).await;
                let mut coordination =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 2);
                windows.maximum_width(id, Some(400));
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, initial), Rc::new(windows.clone()));
                frame(&windows, id, |rectangle| {
                    rectangle.x().value() == 0 && rectangle.width().value() == 400
                })
                .await;
                observe_clamp(&mut coordination, &server, &windows, id, 7.0).await;
                windows.maximum_width(id, None);
                round_trip(&mut coordination, &windows, id, expected).await;
                coordination.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn learned_maximum_width_changes_master_layout_after_external_clamp_is_removed() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for evidence in ["fresh", "settling", "cross_monitor"] {
                let id = WindowHandle::new(41);
                let initial = if evidence == "cross_monitor" {
                    PixelRect::new(1300, 90, 300, 200)
                } else {
                    INITIAL
                };
                let windows = SimulatedWindowServer::new(&[(id, initial)]);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core(MASTER, vec![primary_monitor()]).await;
                let mut coordination =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                if evidence != "fresh" {
                    coordination
                        .display_reads
                        .send(Ok(vec![
                            monitor(10, AREA, true),
                            monitor(20, PixelRect::new(1200, 20, 1200, 780), false),
                        ]))
                        .unwrap();
                    publication(&mut coordination, |state| state.monitors.len() == 2).await;
                    if evidence == "cross_monitor" {
                        advance_learning_time(Duration::from_secs(11)).await;
                    }
                }
                windows.maximum_width(id, Some(400));
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, initial), Rc::new(windows.clone()));
                frame(&windows, id, |rectangle| {
                    rectangle.x().value() == 0 && rectangle.width().value() == 400
                })
                .await;
                assert_eq!(windows.last_placement(id), Some(AREA));
                observe_clamp(&mut coordination, &server, &windows, id, 7.0).await;
                windows.maximum_width(id, None);
                round_trip(
                    &mut coordination,
                    &windows,
                    id,
                    if evidence == "fresh" { 400 } else { 1200 },
                )
                .await;
                coordination.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn reserved_margins_affect_layout_but_not_native_parking_geometry() {
    tokio::task::LocalSet::new().run_until(async {
        let id = WindowHandle::new(41);
        let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
        let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
        let (core, handle) = configured_core("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 }, reserved_area = function() return { top = 100, bottom = 50 } end }", vec![primary_monitor()]).await;
        let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
        server.state.borrow_mut().apps.insert(PROCESS_ID, true);
        server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
        let effective = PixelRect::new(0, 120, 1200, 630);
        frame(&windows, id, |rectangle| rectangle == effective).await;
        observe_clamp(&mut coordination, &server, &windows, id, 7.0).await;
        coordination.core_handle.handle_action(workspace("other"));
        frame(&windows, id, |rectangle| rectangle == PixelRect::new(1199, 799, 1200, 630)).await;
        assert!(!windows.minimized(id));
        coordination.core_handle.handle_action(workspace("0"));
        frame(&windows, id, |rectangle| rectangle == effective).await;
        windows.move_externally(id, AREA);
        observe_clamp(&mut coordination, &server, &windows, id, 8.0).await;
        coordination.core_handle.handle_action(workspace("other"));
        frame(&windows, id, |rectangle| rectangle.x().value() == 1199).await;
        assert!(!windows.minimized(id));
        coordination.core_handle.handle_action(workspace("0"));
        frame(&windows, id, |rectangle| rectangle.x().value() == 0).await;
        assert!(!windows.minimized(id));
        coordination.shutdown().await;
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn monitor_change_clears_learned_limits_and_permits_relearning() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core(MASTER, vec![primary_monitor()]).await;
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            windows.maximum_width(id, Some(400));
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            frame(&windows, id, |rectangle| {
                rectangle.x().value() == 0 && rectangle.width().value() == 400
            })
            .await;
            observe_clamp(&mut coordination, &server, &windows, id, 7.0).await;
            windows.maximum_width(id, None);
            round_trip(&mut coordination, &windows, id, 400).await;
            let changed = PixelRect::new(0, 20, 1200, 760);
            coordination
                .display_reads
                .send(Ok(vec![monitor(10, changed, true)]))
                .unwrap();
            publication(&mut coordination, |state| {
                state.monitors[0].work_area == changed
            })
            .await;
            advance_learning_time(Duration::from_secs(11)).await;
            round_trip(&mut coordination, &windows, id, 1200).await;
            windows.maximum_width(id, Some(600));
            round_trip(&mut coordination, &windows, id, 600).await;
            observe_clamp(&mut coordination, &server, &windows, id, 8.0).await;
            windows.maximum_width(id, None);
            round_trip(&mut coordination, &windows, id, 600).await;
            coordination.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn evaluate_reserved_area_with_lua_yield_does_not_delay_constraint_learning_pause() {
    tokio::task::LocalSet::new()
        .run_until(async {
            use dome_core::{Dome, PlatformOperations};
            use std::cell::RefCell;
            use std::os::unix::process::ExitStatusExt;
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let (started, started_receiver) = tokio::sync::oneshot::channel();
            let (release, released) = tokio::sync::oneshot::channel();
            let command = RefCell::new(Some((started, released)));
            let (waiting, waiting_receiver) = tokio::sync::oneshot::channel();
            let waiting = RefCell::new(Some(waiting));
            let source = r#"
            local held = false
            local released = false
            local waiting = false
            return {
                layout = 'master', border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 },
                reserved_area = function()
                    if held then
                        waiting = true
                        while not released do coroutine.yield() end
                        return { top = 40 }
                    end
                    return nil
                end,
                keymaps = { main = { h = function(actions)
                    held = true
                    actions.execute('release-learning'):await()
                    released = true
                end, s = function(actions)
                    assert(waiting and not released)
                    actions.execute('confirm-waiting'):await()
                end } },
            }
        "#;
            let (core, handle) = Dome::new(
                "learning.lua".into(),
                "unused.json".into(),
                vec![primary_monitor()],
                MonitorHandle::new(10),
                PlatformOperations {
                    read_file: Box::new(move |path| {
                        Box::pin(async move {
                            if path == "learning.lua" {
                                Ok(source.into())
                            } else {
                                Err(std::io::Error::from(std::io::ErrorKind::NotFound).into())
                            }
                        })
                    }),
                    save_layout: Box::new(|_, _| panic!("unexpected save")),
                    execute: Box::new(move |name, _| {
                        if name == "confirm-waiting" {
                            waiting.borrow_mut().take().unwrap().send(()).unwrap();
                            return Box::pin(async { Ok(std::process::Output { status: std::process::ExitStatus::from_raw(0), stdout: vec![], stderr: vec![] }) });
                        }
                        assert_eq!(name, "release-learning");
                        let (started, released) = command.borrow_mut().take().unwrap();
                        started.send(()).unwrap();
                        Box::pin(async move {
                            released.await.unwrap();
                            Ok(std::process::Output {
                                status: std::process::ExitStatus::from_raw(0),
                                stdout: vec![],
                                stderr: vec![],
                            })
                        })
                    }),
                    launch_completion: Box::new(|_, _| panic!("unexpected launch")),
                    set_log_level: Box::new(|_| {}),
                    sync_login_item: Box::new(|_| {}),
                    exit: Box::new(|| panic!("unexpected exit")),
                },
                Box::new(super::NoKeymaps),
            )
            .await
            .unwrap();
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            tokio::time::timeout(Duration::from_secs(1), async {
                coordination
                    .core_handle
                    .run_binding("main".into(), "h".parse().unwrap());
                started_receiver.await.unwrap();
                coordination
                    .display_reads
                    .send(Ok(vec![monitor(10, AREA, true)]))
                    .unwrap();
                windows.maximum_width(id, Some(400));
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                let state =
                    publication(&mut coordination, |state| state.windows.contains_key(&id)).await;
                assert_eq!(state.monitors[0].work_area, AREA);
                frame(&windows, id, |rectangle| {
                    rectangle.x().value() == 0 && rectangle.width().value() == 400
                })
                .await;
                observe_clamp(&mut coordination, &server, &windows, id, 7.0).await;
                coordination.core_handle.run_binding("main".into(), "s".parse().unwrap());
                tokio::time::timeout(Duration::from_secs(1), waiting_receiver).await.unwrap().unwrap();
                release.send(()).unwrap();
                let expected = PixelRect::new(0, 60, 1200, 740);
                publication(&mut coordination, |state| {
                    state.monitors[0].work_area == expected
                })
                .await;
                windows.maximum_width(id, None);
                round_trip(&mut coordination, &windows, id, 1200).await;
                assert_eq!(windows.frame(id), expected);
            })
            .await
            .expect("pending Lua must not defer learning suppression to the ten-second deadline");
            coordination.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn initial_multiple_displays_reject_learning_until_initial_pause_is_finished() {
    tokio::task::LocalSet::new()
        .run_until(async {
            use crate::platform::macos::EventSender;
            use crate::platform::macos::appkit::tests::desktop_shell_channel;
            use crate::platform::macos::dome::compositor::run_compositor;
            use crate::platform::macos::window_server::{Compositor, ObservationInput};
            use crate::platform::native_control::NativeMinimization;
            use crate::platform::startup::OwnerStop;

            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, mut notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let mut secondary = primary_monitor();
            secondary.handle = MonitorHandle::new(20);
            secondary.device_name = "Secondary".into();
            secondary.cg_display_id = Some(20);
            secondary.bounds = PixelRect::new(1200, 0, 1200, 800).to_dimension();
            secondary.work_area = PixelRect::new(1200, 20, 1200, 780);
            let (mut core, handle) =
                configured_core(MASTER, vec![primary_monitor(), secondary]).await;
            let mut publications = core.subscribe().boxed();
            let updates = core.subscribe().boxed();
            let (presentation_handle, _presentations) = desktop_shell_channel();
            let (_display_reads, display_events) = EventSender::channel();
            let mut compositor = Compositor::new(
                server.clone(),
                updates,
                handle.clone(),
                display_events,
                presentation_handle,
                2,
            );
            let core_task = tokio::task::spawn_local(core.run());

            windows.maximum_width(id, Some(400));
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            let acquired = tokio::time::timeout(Duration::from_secs(2), notifications.recv())
                .await
                .unwrap()
                .unwrap();
            compositor.notification(acquired, Instant::now());
            tokio::time::timeout(Duration::from_secs(2), async {
                while let Some(update) = publications.next().await {
                    if update.state.workspaces.iter().flat_map(|workspace| &workspace.layout).any(
                        |(window, entry)| *window == id
                            && matches!(entry, WorkspaceEntry::Tiling { rectangle, .. } if *rectangle == AREA),
                    ) {
                        return;
                    }
                }
                panic!("Core stopped before publishing the initial tiled window");
            })
            .await
            .expect("initial Core layout");
            compositor.clock();
            assert_eq!(windows.frame(id).width().value(), 400);
            assert_eq!(windows.last_placement(id), Some(AREA));
            advance_learning_time(Duration::from_secs(11)).await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            compositor.clock();
            let now = Instant::now();
            let observed = windows.frame(id);
            let observation = observed_window(id, observed);
            let inventory = WindowNotification::AppWindows(AppObservation::new(
                PROCESS_ID,
                vec![observation.clone()],
                [(id, observation)].into_iter().collect(),
                [id].into_iter().collect(),
                now,
            ));
            assert!(matches!(
                compositor.accept_observation(
                    &inventory, id, NativeMinimization::NonMinimized, Some(observed), now, now,
                ),
                Some(ObservationInput::AcceptedVisible { rectangle, constraint: None })
                    if rectangle == observed
            ));
            windows.maximum_width(id, None);
            compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id).width().value(), 1200);

            windows.maximum_width(id, Some(400));
            windows.move_externally(id, PixelRect::new(0, 20, 400, 780));
            let (stop, requested) = tokio::sync::watch::channel(false);
            let (started, running) = tokio::sync::oneshot::channel();
            let compositor_task = tokio::task::spawn_local(async move {
                run_compositor(
                    &mut compositor,
                    &mut notifications,
                    async { Ok(()) },
                    async {
                        started.send(()).unwrap();
                        Ok(())
                    },
                    OwnerStop { requested },
                )
                .await
            });
            tokio::time::timeout(Duration::from_secs(2), running)
                .await
                .unwrap()
                .unwrap();
            tokio::time::sleep(Duration::from_millis(210)).await;
            let mut observation = observed_window(id, windows.frame(id));
            observation.corner_radius = Some(FractionalLength::new(7.0));
            let now = Instant::now();
            server.state.borrow().notifications.send(
                WindowNotification::PostMovementGeometryObserved {
                    app: AppObservation::new(
                        PROCESS_ID,
                        vec![observation.clone()],
                        [(id, observation)].into_iter().collect(),
                        [id].into_iter().collect(),
                        now,
                    ),
                },
            ).unwrap();
            let learned_rectangle = tokio::time::timeout(Duration::from_secs(2), async {
                while let Some(update) = publications.next().await {
                    if let Some(rectangle) = update.state.workspaces.iter().flat_map(|workspace| &workspace.layout).find_map(
                        |(window, entry)| match entry {
                            WorkspaceEntry::Tiling { rectangle, corner_radius, .. }
                                if *window == id && rectangle.width().value() == 400
                                    && *corner_radius == FractionalLength::new(7.0) => Some(*rectangle),
                            _ => None,
                        },
                    ) {
                        return rectangle;
                    }
                }
                panic!("Core stopped before publishing the learned width");
            })
            .await
            .expect("Core layout after initial learning pause completion");
            windows.maximum_width(id, None);
            handle.handle_action(workspace("other"));
            frame(&windows, id, |rectangle| rectangle.x().value() >= 1199).await;
            handle.handle_action(workspace("0"));
            frame(&windows, id, |rectangle| rectangle == learned_rectangle).await;
            assert!(!windows.minimized(id));

            stop.send_replace(true);
            compositor_task.await.unwrap().unwrap();
            handle.request_stop();
            core_task.await.unwrap();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppression_expiry_inventory_learns_constraint_for_tiled_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core(MASTER, vec![primary_monitor()]).await;
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);

            windows.move_externally(id, INITIAL);
            windows.maximum_width(id, Some(400));
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            frame(&windows, id, |rectangle| {
                rectangle.x().value() == 0 && rectangle.width().value() == 400
            })
            .await;
            assert_eq!(windows.last_placement(id), Some(AREA));

            tokio::time::sleep(Duration::from_millis(210)).await;
            let observation = observed_window(id, windows.frame(id));
            let now = Instant::now();
            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![observation.clone()],
                    [(id, observation)].into_iter().collect(),
                    [id].into_iter().collect(),
                    now,
                )))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;

            windows.maximum_width(id, None);
            round_trip(&mut coordination, &windows, id, 400).await;

            server
                .state
                .borrow()
                .notifications
                .send(WindowNotification::WindowRemoved(id))
                .unwrap();
            publication(&mut coordination, |state| !state.windows.contains_key(&id)).await;
            server.forget_window(id).unwrap();
            coordination.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn second_eligible_observation_after_consumed_opportunity_produces_no_constraint() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, mut notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let mut consumer =
                CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            let observation = observed_window(id, INITIAL);
            server.acquire_window(observation.clone(), Rc::new(windows.clone()));
            consumer
                .compositor
                .notification(notifications.try_recv().unwrap(), Instant::now());
            consumer.compositor.notification(
                WindowNotification::Focus {
                    id,
                    minimized: false,
                    trace: dome_core::core_handle::FocusTrace::new("one_shot_test", None),
                },
                Instant::now(),
            );

            let mut state = consumer.initial_state.clone();
            let workspace = state
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.id == state.focused_workspace)
                .unwrap();
            workspace.members = vec![id];
            workspace.selected_window = Some(id);
            workspace.layout = vec![(
                id,
                WorkspaceEntry::Tiling {
                    rectangle: AREA,
                    visible_rectangle: AREA,
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::ZERO,
                },
            )];
            state.windows.insert(
                id,
                ManagedWindow {
                    metadata: Box::new(observation.metadata),
                    workspace: Some(workspace.id),
                    display_mode: DisplayMode::Tiling,
                    minimized: false,
                    urgent: false,
                },
            );
            state.selected_window = Some(id);
            windows.maximum_width(id, Some(400));
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            assert_eq!(windows.frame(id).width().value(), 400);

            tokio::time::sleep(Duration::from_millis(210)).await;

            // First AppWindows observation consumes the opportunity and produces a constraint.
            let clamped_frame = windows.frame(id);
            let first_observation = observed_window(id, clamped_frame);
            let now = Instant::now();
            let first_changes = consumer.compositor.reconcile(
                WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![first_observation.clone()],
                    [(id, first_observation)].into_iter().collect(),
                    [id].into_iter().collect(),
                    now,
                )),
                now,
            );
            assert!(
                first_changes
                    .iter()
                    .any(|change| matches!(change, WindowChange::Constraint { .. })),
                "first eligible observation should produce a constraint"
            );

            // Second identical observation finds the opportunity consumed.
            tokio::time::sleep(Duration::from_millis(10)).await;
            let now = Instant::now();
            let second_observation = observed_window(id, clamped_frame);
            let second_changes = consumer.compositor.reconcile(
                WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![second_observation.clone()],
                    [(id, second_observation)].into_iter().collect(),
                    [id].into_iter().collect(),
                    now,
                )),
                now,
            );
            assert!(
                !second_changes
                    .iter()
                    .any(|change| matches!(change, WindowChange::Constraint { .. })),
                "second observation after consumption should not produce a constraint"
            );

            consumer.stop_core().await;
        })
        .await;
}
