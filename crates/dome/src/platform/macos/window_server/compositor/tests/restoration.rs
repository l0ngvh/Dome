use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    DisplayMode, DomeUpdate, FractionalCoordinate, FractionalLength, Logical, ManagedWindow,
    MonitorHandle, PixelRect, WindowHandle, WorkspaceEntry,
};
use futures::{StreamExt, future::LocalBoxFuture};
use objc2_core_graphics::CGWindowID;

use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, configured_core, native_window_server,
    observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget, MoveTarget};
use crate::platform::macos::appkit::SimulatedNativeServices;
use crate::platform::macos::dome::compositor::{run_compositor, tests::CoreCompositor};
use crate::platform::macos::window_server::window_operations::WindowOperations;
use crate::platform::macos::window_server::{
    NativeWindowServer, SimulatedWindowServer, WindowNotification,
};
use crate::platform::startup::{OwnerStop, OwnerThreads};

const CENTERED: PixelRect<Logical> = PixelRect::new(450, 310, 300, 200);
const LIMIT: Duration = Duration::from_secs(5);
const CONFIG: &str = "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }";

async fn restoration_consumer(
    windows: &SimulatedWindowServer,
    observations: &[(WindowHandle, PixelRect<Logical>)],
    operations: Rc<dyn WindowOperations>,
) -> (
    CompositorConsumer,
    Rc<NativeWindowServer>,
    tokio::sync::mpsc::UnboundedReceiver<WindowNotification>,
) {
    let (server, mut notifications) = native_window_server(windows, SimulatedNativeServices::new());
    let mut consumer = CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    let mut state = consumer.initial_state.clone();
    let workspace = state
        .workspaces
        .iter_mut()
        .find(|workspace| workspace.id == state.focused_workspace)
        .unwrap();
    for &(id, rectangle) in observations {
        let observation = observed_window(id, rectangle);
        server.acquire_window(observation.clone(), operations.clone());
        consumer
            .compositor
            .notification(notifications.recv().await.unwrap(), Instant::now());
        workspace.members.push(id);
        workspace.layout.push((
            id,
            WorkspaceEntry::Tiling {
                rectangle: AREA,
                visible_rectangle: AREA,
                is_highlighted: false,
                spawn_direction: None,
                corner_radius: FractionalLength::ZERO,
            },
        ));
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
    }
    consumer
        .updates
        .unbounded_send(DomeUpdate {
            state,
            commands: vec![],
        })
        .unwrap();
    consumer.compositor.clock();
    for &(id, _) in observations {
        assert_eq!(windows.frame(id), AREA);
    }
    (consumer, server, notifications)
}

#[test]
fn startup_waits_for_sources_and_propagates_installation_failure() {
    for fail in [false, true] {
        let mut owners = OwnerThreads::new();
        let ready = owners.readiness("compositor");
        let stop = OwnerStop {
            requested: owners.stop.subscribe(),
        };
        let (release, installation) = tokio::sync::oneshot::channel();
        let (entered, entry) = std::sync::mpsc::channel();
        owners
            .spawn("compositor", move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(tokio::task::LocalSet::new().run_until(async move {
                    let windows = SimulatedWindowServer::new(&[]);
                    let (server, mut notifications) =
                        native_window_server(&windows, SimulatedNativeServices::new());
                    let mut consumer =
                        CompositorConsumer::new(server, vec![primary_monitor()]).await;
                    let result = run_compositor(
                        &mut consumer.compositor,
                        &mut notifications,
                        async move {
                            entered.send(()).unwrap();
                            installation.await?;
                            anyhow::ensure!(!fail, "required source failed");
                            Ok(())
                        },
                        ready.wait_for_run(),
                        stop,
                    )
                    .await;
                    consumer.stop_core().await;
                    result
                }))
            })
            .unwrap();
        let (reported, report) = std::sync::mpsc::channel();
        let (finish, finishing) = std::sync::mpsc::channel();
        let coordinator = std::thread::spawn(move || {
            let result = owners.wait_ready();
            reported.send(result.is_ok()).unwrap();
            finishing.recv().unwrap();
            owners.request_stop();
            owners.join()
        });
        entry.recv_timeout(LIMIT).unwrap();
        assert!(matches!(
            report.recv_timeout(Duration::from_millis(30)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        release.send(()).unwrap();
        assert_eq!(report.recv_timeout(LIMIT).unwrap(), !fail);
        finish.send(()).unwrap();
        let result = coordinator.join().unwrap();
        if fail {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("required source failed")
            );
        } else {
            result.unwrap();
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn owner_stop_restores_windows_after_sources_start() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(LIMIT, async {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (mut consumer, _server, mut notifications) =
                    restoration_consumer(&windows, &[(id, INITIAL)], Rc::new(windows.clone()))
                        .await;
                let (stop, requested) = tokio::sync::watch::channel(false);
                let (started, processing) = tokio::sync::oneshot::channel();
                let stopping = tokio::task::spawn_local(async move {
                    processing.await.unwrap();
                    stop.send_replace(true);
                });
                run_compositor(
                    &mut consumer.compositor,
                    &mut notifications,
                    async { Ok(()) },
                    async move {
                        started.send(()).unwrap();
                        Ok(())
                    },
                    OwnerStop { requested },
                )
                .await
                .unwrap();
                stopping.await.unwrap();
                assert_eq!(windows.frame(id), CENTERED);
                consumer.stop_core().await;
            })
            .await
            .expect("active compositor stop timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn owner_stop_cancels_source_start_before_restoring() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(LIMIT, async {
                for already_stopped in [false, true] {
                    let id = WindowHandle::new(41);
                    let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                    let (mut consumer, _server, mut notifications) =
                        restoration_consumer(&windows, &[(id, INITIAL)], Rc::new(windows.clone()))
                            .await;
                    let (stop, requested) = tokio::sync::watch::channel(already_stopped);
                    let (installed, installation) = tokio::sync::oneshot::channel::<()>();
                    let (entered, entry) = tokio::sync::oneshot::channel();
                    let stopping = tokio::task::spawn_local(async move {
                        if !already_stopped {
                            entry.await.unwrap();
                        }
                        stop.send_replace(true);
                    });
                    run_compositor(
                        &mut consumer.compositor,
                        &mut notifications,
                        async move {
                            entered.send(()).unwrap();
                            installation.await?;
                            Ok(())
                        },
                        async { Ok(()) },
                        OwnerStop { requested },
                    )
                    .await
                    .unwrap();
                    stopping.await.unwrap();
                    assert!(
                        installed.is_closed(),
                        "pending source installation was not cancelled"
                    );
                    assert_eq!(windows.frame(id), CENTERED);
                    consumer.stop_core().await;
                }
            })
            .await
            .expect("source installation prevented stop");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn source_start_failure_restores_windows_before_returning_error() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(LIMIT, async {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (mut consumer, _server, mut notifications) =
                    restoration_consumer(&windows, &[(id, INITIAL)], Rc::new(windows.clone()))
                        .await;
                let (_stop, requested) = tokio::sync::watch::channel(false);
                let error = run_compositor(
                    &mut consumer.compositor,
                    &mut notifications,
                    async { Err(anyhow::anyhow!("source installation failed")) },
                    async { Ok(()) },
                    OwnerStop { requested },
                )
                .await
                .unwrap_err();
                assert_eq!(error.to_string(), "source installation failed");
                assert_eq!(windows.frame(id), CENTERED);
                consumer.stop_core().await;
            })
            .await
            .unwrap();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_restores_admitted_windows_centered_in_system_work_area() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [WindowHandle::new(41), WindowHandle::new(42)];
            let observations = ids.map(|id| (id, INITIAL));
            let windows = SimulatedWindowServer::new(&observations);
            let (mut consumer, _server, _notifications) =
                restoration_consumer(&windows, &observations, Rc::new(windows.clone())).await;
            consumer.compositor.shutdown();
            assert_eq!(ids.map(|id| windows.frame(id)), [CENTERED; 2]);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_skips_logically_minimized_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(LIMIT, async {
                let ids = [WindowHandle::new(41), WindowHandle::new(42)];
                let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core(CONFIG, vec![primary_monitor()]).await;
                let mut coordination =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                for id in ids {
                    server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                }
                let mut state = coordination.publications.next().await.unwrap().state;
                loop {
                    if ids
                        .iter()
                        .all(|id| state.windows.contains_key(id) && windows.frame(*id) != INITIAL)
                    {
                        break;
                    }
                    tokio::select! {
                        update = coordination.publications.next() => state = update.unwrap().state,
                        _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                }
                let placed = windows.frame(ids[0]);
                coordination.core_handle.window_minimized(ids[0]);
                loop {
                    let update = coordination.publications.next().await.unwrap();
                    if update
                        .state
                        .windows
                        .get(&ids[0])
                        .is_some_and(|window| window.minimized)
                    {
                        break;
                    }
                }
                while windows.frame(ids[1]) != AREA {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                coordination.shutdown().await;
                assert_eq!(windows.frame(ids[0]), placed);
                assert_eq!(windows.frame(ids[1]), CENTERED);
            })
            .await
            .expect("minimization and restoration timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_skips_window_without_core_membership() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(LIMIT, async {
            let rejected = WindowHandle::new(41);
            let accepted = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(rejected, INITIAL), (accepted, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core("return { ignore = {{ app = 'Rejected', bundle_id = 'test.rejected' }}, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }", vec![primary_monitor()]).await;
            let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            let mut observation = observed_window(rejected, INITIAL);
            observation.metadata.app_name = Some("Rejected".into());
            observation.metadata.bundle_id = Some("test.rejected".into());
            server.acquire_window(observation, Rc::new(windows.clone()));
            server.acquire_window(observed_window(accepted, INITIAL), Rc::new(windows.clone()));
            loop {
                let update = coordination.publications.next().await.unwrap();
                if update.state.windows.contains_key(&accepted) {
                    assert!(!update.state.windows.contains_key(&rejected));
                    break;
                }
            }
            while windows.frame(accepted) != AREA { tokio::time::sleep(Duration::from_millis(5)).await; }
            assert_eq!(windows.frame(rejected), INITIAL);
            coordination.shutdown().await;
            assert_eq!(windows.frame(rejected), INITIAL);
            assert_eq!(windows.frame(accepted), CENTERED);
        }).await.expect("ignore policy and restoration timed out");
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_skips_window_without_native_access() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (mut consumer, server, _notifications) =
                restoration_consumer(&windows, &[(id, INITIAL)], Rc::new(windows.clone())).await;
            let _ = server.forget_window(id);
            consumer.compositor.shutdown();
            assert_eq!(windows.frame(id), AREA);
            consumer.stop_core().await;
        })
        .await;
}

struct RefuseFirstRestoration {
    windows: SimulatedWindowServer,
    attempts: RefCell<Vec<WindowHandle>>,
}

impl WindowOperations for RefuseFirstRestoration {
    fn close(&self, id: CGWindowID) -> anyhow::Result<()> {
        WindowOperations::close(&self.windows, id)
    }
    fn focus_window(
        &self,
        id: CGWindowID,
        trace: dome_core::core_handle::FocusTrace,
    ) -> anyhow::Result<()> {
        WindowOperations::focus_window(&self.windows, id, trace)
    }
    fn minimize(&self, id: CGWindowID) -> anyhow::Result<()> {
        WindowOperations::minimize(&self.windows, id)
    }
    fn unminimize(&self, id: CGWindowID) -> anyhow::Result<()> {
        WindowOperations::unminimize(&self.windows, id)
    }
    fn forget_window(&self, id: CGWindowID) -> anyhow::Result<()> {
        WindowOperations::forget_window(&self.windows, id)
    }
    fn set_frame(&self, id: CGWindowID, rectangle: PixelRect<Logical>) -> anyhow::Result<()> {
        WindowOperations::set_frame(&self.windows, id, rectangle)
    }
    fn hide_at(
        &self,
        id: CGWindowID,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> anyhow::Result<()> {
        WindowOperations::hide_at(&self.windows, id, x, y)
    }
    fn restore_frame(&self, id: CGWindowID, rectangle: PixelRect<Logical>) -> anyhow::Result<()> {
        let mut attempts = self.attempts.borrow_mut();
        attempts.push(WindowHandle::new(id as isize));
        anyhow::ensure!(attempts.len() != 1, "first restoration refused");
        WindowOperations::restore_frame(&self.windows, id, rectangle)
    }
    fn read_title(
        &self,
        id: CGWindowID,
    ) -> LocalBoxFuture<'static, anyhow::Result<Option<String>>> {
        WindowOperations::read_title(&self.windows, id)
    }
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_continues_after_first_restoration_failure_regardless_of_iteration_order() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [WindowHandle::new(41), WindowHandle::new(42)];
            let observations = ids.map(|id| (id, INITIAL));
            let windows = SimulatedWindowServer::new(&observations);
            let operations = Rc::new(RefuseFirstRestoration {
                windows: windows.clone(),
                attempts: RefCell::new(Vec::new()),
            });
            let (mut consumer, _server, _notifications) =
                restoration_consumer(&windows, &observations, operations.clone()).await;
            consumer.compositor.shutdown();
            let attempts = operations.attempts.borrow().clone();
            assert_eq!(attempts.len(), 2);
            assert_ne!(attempts[0], attempts[1]);
            assert_eq!(windows.frame(attempts[0]), AREA);
            assert_eq!(windows.frame(attempts[1]), CENTERED);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_prefers_published_workspace_monitor_for_restoration() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(LIMIT, async {
                let ids = [WindowHandle::new(41), WindowHandle::new(42)];
                let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let mut secondary = primary_monitor();
                secondary.handle = MonitorHandle::new(20);
                secondary.device_name = "Secondary".into();
                secondary.work_area = PixelRect::new(1200, 20, 800, 600);
                secondary.bounds = PixelRect::new(1200, 0, 800, 620).to_dimension();
                secondary.cg_display_id = Some(20);
                let (core, handle) =
                    configured_core(CONFIG, vec![primary_monitor(), secondary]).await;
                let mut coordination =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 2);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                for id in ids {
                    server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                }
                loop {
                    let update = coordination.publications.next().await.unwrap();
                    if ids.iter().all(|id| update.state.windows.contains_key(id)) {
                        break;
                    }
                }
                coordination.core_handle.window_focused(ids[1], false);
                coordination
                    .core_handle
                    .handle_action_with_completion(Action::Move {
                        target: MoveTarget::Workspace {
                            name: "0".into(),
                            monitor: Some("Secondary".into()),
                        },
                    })
                    .await
                    .unwrap();
                coordination
                    .core_handle
                    .handle_action_with_completion(Action::Focus {
                        target: FocusTarget::Workspace {
                            name: "0".into(),
                            monitor: Some("Secondary".into()),
                        },
                    })
                    .await
                    .unwrap();
                let mut state = coordination.publications.next().await.unwrap().state;
                loop {
                    let on_secondary = state
                        .windows
                        .get(&ids[1])
                        .and_then(|window| window.workspace)
                        .is_some_and(|workspace| {
                            state.workspaces.iter().any(|entry| {
                                entry.id == workspace && entry.monitor == MonitorHandle::new(20)
                            })
                        });
                    if on_secondary
                        && windows.frame(ids[0]) == AREA
                        && windows.frame(ids[1]) == PixelRect::new(1200, 20, 800, 600)
                    {
                        break;
                    }
                    tokio::select! {
                        update = coordination.publications.next() => state = update.unwrap().state,
                        _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                }
                coordination.shutdown().await;
                assert_eq!(windows.frame(ids[0]), CENTERED);
                assert_eq!(windows.frame(ids[1]), PixelRect::new(1450, 220, 300, 200));
            })
            .await
            .expect("published monitor assignment and restoration timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_restores_oversized_window_at_monitor_origin() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let oversized = PixelRect::new(50, 50, 2000, 1500);
            let windows = SimulatedWindowServer::new(&[(id, oversized)]);
            let (mut consumer, _server, _notifications) =
                restoration_consumer(&windows, &[(id, oversized)], Rc::new(windows.clone())).await;
            consumer.compositor.shutdown();
            assert_eq!(windows.frame(id), PixelRect::new(0, 20, 2000, 1500));
            consumer.stop_core().await;
        })
        .await;
}
