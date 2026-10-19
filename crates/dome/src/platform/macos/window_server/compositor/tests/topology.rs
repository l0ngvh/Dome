use std::rc::Rc;
use std::time::Duration;

use dome_core::publication::Attachment;
use dome_core::{
    Dome, Logical, MonitorHandle, PixelRect, PlatformOperations, PublishedState, WindowHandle,
};
use futures::StreamExt;

use super::{AREA, INITIAL, NoKeymaps, PROCESS_ID, native_window_server, observed_window};
use crate::action::{Action, FocusTarget, MoveTarget};
use crate::platform::macos::appkit::{MonitorObservation, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::dome::{process_monitor_read, select_primary};
use crate::platform::macos::overlays::scene::workspaces_from_published;
use crate::platform::macos::window_server::SimulatedWindowServer;

fn monitor(id: u32, name: &str, area: PixelRect<Logical>, primary: bool) -> MonitorObservation {
    MonitorObservation {
        display_id: id,
        name: name.into(),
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

fn focus(name: &str, monitor: Option<&str>) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: monitor.map(Into::into),
        },
    }
}

fn operations(source: &str) -> PlatformOperations {
    let source = source.to_owned();
    PlatformOperations {
        read_file: Box::new(move |path| {
            let result = if path == "topology.lua" {
                Ok(source.clone())
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound).into())
            };
            Box::pin(async move { result })
        }),
        save_layout: Box::new(|_, _| panic!("unexpected save")),
        execute: Box::new(|_, _| panic!("unexpected execute")),
        launch_completion: Box::new(|_, _| panic!("unexpected launch")),
        set_log_level: Box::new(|_| {}),
        sync_login_item: Box::new(|_| {}),
        exit: Box::new(|| panic!("unexpected exit")),
    }
}

async fn topology_core(
    monitors: Vec<MonitorObservation>,
    operations: PlatformOperations,
) -> (Dome<Logical>, dome_core::CoreHandle<Logical>) {
    let monitors = process_monitor_read(Ok(monitors)).unwrap();
    let primary = select_primary(&monitors);
    Dome::new(
        "topology.lua".into(),
        "unused.json".into(),
        monitors.iter().map(Into::into).collect(),
        primary,
        operations,
        Box::new(NoKeymaps),
    )
    .await
    .unwrap()
}

async fn placement(
    coordination: &mut CoreCompositor,
    windows: &SimulatedWindowServer,
    expected: impl Fn(&PublishedState<Logical>, PixelRect<Logical>) -> bool,
) -> PublishedState<Logical> {
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut latest = None;
        loop {
            tokio::select! {
                update = coordination.publications.next() => latest = Some(update.expect("Core publications").state),
                command = coordination.presentations.recv() => { command.expect("native presentations"); },
                () = tokio::time::sleep(Duration::from_millis(5)) => {},
            }
            if let Some(state) = &latest
                && expected(state, windows.frame(WindowHandle::new(41)))
            {
                return latest.unwrap();
            }
        }
    }).await.expect("topology publication and native placement")
}

#[tokio::test(flavor = "current_thread")]
async fn initial_topology_places_windows_on_both_native_monitors() {
    tokio::task::LocalSet::new().run_until(async {
        let id = WindowHandle::new(41);
        let second = PixelRect::new(1200, 20, 900, 780);
        let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
        let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
        let (core, handle) = topology_core(vec![monitor(20, "same", second, true), monitor(10, "same", AREA, false)], operations("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 }, reserved_area = function(monitor) return { top = if monitor.name == 'same #1' then 10 else 30 } end }")).await;
        let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 2);
        server.state.borrow_mut().apps.insert(PROCESS_ID, true);
        server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
        let state = placement(&mut coordination, &windows, |state, frame| state.focused_monitor == MonitorHandle::new(20) && frame == PixelRect::new(1200, 50, 900, 750)).await;
        assert_eq!(state.monitors.len(), 2);
        coordination.core_handle.window_focused(id, false);
        coordination.core_handle.handle_action(Action::Move { target: MoveTarget::Workspace { name: "0".into(), monitor: Some("same #1".into()) } });
        coordination.core_handle.handle_action(focus("0", Some("same #1")));
        let state = placement(&mut coordination, &windows, |state, frame| state.focused_monitor == MonitorHandle::new(10) && frame == PixelRect::new(0, 30, 1200, 770)).await;
        assert_eq!(state.monitors.len(), 2);
        assert_eq!(state.monitors.iter().map(|monitor| monitor.unique_name.as_str()).collect::<Vec<_>>(), ["same #1", "same #2"]);
        coordination.shutdown().await;
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn topology_rename_remove_and_reintroduce_updates_queries_and_external_geometry() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let second = PixelRect::new(1200, 20, 900, 780);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = topology_core(
                vec![monitor(10, "Primary", AREA, true)],
                operations("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }"),
            )
            .await;
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            placement(&mut coordination, &windows, |_, frame| frame == AREA).await;
            coordination
                .display_reads
                .send(Ok(vec![
                    monitor(10, "Primary", AREA, true),
                    monitor(20, "Secondary", second, false),
                ]))
                .unwrap();
            placement(&mut coordination, &windows, |state, _| {
                state.monitors.len() == 2
            })
            .await;
            coordination.core_handle.window_focused(id, false);
            coordination.core_handle.handle_action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "work".into(),
                    monitor: Some("Secondary".into()),
                },
            });
            coordination
                .core_handle
                .handle_action(focus("work", Some("Secondary")));
            placement(&mut coordination, &windows, |_, frame| frame == second).await;
            coordination
                .display_reads
                .send(Ok(vec![
                    monitor(10, "Primary", AREA, true),
                    monitor(20, "Renamed", second, false),
                ]))
                .unwrap();
            let state = placement(&mut coordination, &windows, |state, frame| {
                frame == second
                    && state.monitors.iter().any(|monitor| {
                        monitor.device_name == "Renamed" && monitor.cg_display_id == Some(20)
                    })
            })
            .await;
            assert!(
                workspaces_from_published(&state)
                    .iter()
                    .any(|row| row.name == "work"
                        && row.monitor == "Renamed"
                        && row.cg_display_id == Some(20))
            );
            coordination
                .display_reads
                .send(Ok(vec![monitor(10, "Primary", AREA, true)]))
                .unwrap();
            let state = placement(&mut coordination, &windows, |state, frame| {
                state.monitors.len() == 1
                    && frame.x().value() == 1199
                    && state.workspaces.iter().any(|workspace| {
                        workspace.name == "work"
                            && workspace.attachment
                                == Attachment::Parked {
                                    origin: "Renamed".into(),
                                }
                    })
            })
            .await;
            let parked = state
                .workspaces
                .iter()
                .find(|workspace| workspace.name == "work")
                .unwrap();
            assert_eq!(parked.monitor, MonitorHandle::new(10));
            assert!(parked.members.contains(&id));
            assert!(
                state
                    .monitors
                    .iter()
                    .all(|monitor| monitor.active_workspace != parked.id)
            );
            coordination
                .display_reads
                .send(Ok(vec![
                    monitor(10, "Primary", AREA, true),
                    monitor(30, "Renamed", second, false),
                ]))
                .unwrap();
            let state = placement(&mut coordination, &windows, |state, frame| {
                frame == second
                    && state.workspaces.iter().any(|workspace| {
                        workspace.name == "work"
                            && workspace.attachment == Attachment::Attached
                            && workspace.monitor == MonitorHandle::new(30)
                    })
            })
            .await;
            let attached = state
                .workspaces
                .iter()
                .find(|workspace| workspace.name == "work")
                .unwrap();
            assert!(attached.members.contains(&id));
            assert!(
                state
                    .monitors
                    .iter()
                    .any(|monitor| monitor.handle == attached.monitor
                        && monitor.cg_display_id == Some(30)
                        && monitor.active_workspace == attached.id)
            );
            coordination.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn pending_reserved_area_keeps_new_topology_usable_until_lua_finishes() {
    tokio::task::LocalSet::new()
        .run_until(async {
            use std::cell::RefCell;
            use std::os::unix::process::ExitStatusExt;
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let mut operations = operations(
                r#"
            local held = false
            local released = false
            local waiting = false
            return {
                border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 },
                reserved_area = function(monitor)
                    if held then
                        waiting = true
                        while not released do coroutine.yield() end
                        return { top = 40 }
                    end
                    return nil
                end,
                keymaps = { main = { h = function(actions)
                    held = true
                    actions.execute('release-reserved-area'):await()
                    released = true
                end, s = function(actions)
                    assert(waiting and not released)
                    actions.execute('confirm-waiting'):await()
                end } },
            }
        "#,
            );
            let (started, started_receiver) = tokio::sync::oneshot::channel();
            let (release, released) = tokio::sync::oneshot::channel();
            let command = RefCell::new(Some((started, released)));
            let (waiting, waiting_receiver) = tokio::sync::oneshot::channel();
            let waiting = RefCell::new(Some(waiting));
            operations.execute = Box::new(move |name, _| {
                if name == "confirm-waiting" {
                    waiting.borrow_mut().take().unwrap().send(()).unwrap();
                    return Box::pin(async { Ok(std::process::Output { status: std::process::ExitStatus::from_raw(0), stdout: vec![], stderr: vec![] }) });
                }
                assert_eq!(name, "release-reserved-area");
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
            });
            let (core, handle) =
                topology_core(vec![monitor(10, "Primary", AREA, true)], operations).await;
            let mut coordination =
                CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            placement(&mut coordination, &windows, |_, frame| frame == AREA).await;
            coordination
                .core_handle
                .run_binding("main".into(), "h".parse().unwrap());
            tokio::time::timeout(Duration::from_secs(1), started_receiver)
                .await
                .unwrap()
                .unwrap();
            let resized = PixelRect::new(0, 20, 1000, 700);
            coordination
                .display_reads
                .send(Ok(vec![monitor(10, "Renamed", resized, true)]))
                .unwrap();
            placement(&mut coordination, &windows, |state, frame| {
                frame == resized
                    && state.monitors[0].device_name == "Renamed"
                    && state.monitors[0].work_area == resized
            })
            .await;
            coordination.core_handle.run_binding("main".into(), "s".parse().unwrap());
            tokio::time::timeout(Duration::from_secs(1), waiting_receiver).await.unwrap().unwrap();
            release.send(()).unwrap();
            let expected = PixelRect::new(0, 60, 1000, 660);
            placement(&mut coordination, &windows, |state, frame| {
                frame == expected && state.monitors[0].work_area == expected
            })
            .await;
            coordination.shutdown().await;
        })
        .await;
}
