use std::cell::RefCell;
use std::rc::Rc;

use dome_core::{DisplayMode, Logical, PixelRect, WindowHandle};
use futures::future::LocalBoxFuture;
use objc2_core_graphics::CGWindowID;

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget, MoveTarget};
use crate::platform::macos::window_server::SimulatedWindowServer;
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::window_operations::WindowOperations;

const CENTERED: PixelRect<Logical> = PixelRect::new(450, 310, 300, 200);
const CONFIG: &str = "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }";

async fn admit(
    harness: &mut CompositorHarness,
    id: WindowHandle,
    operations: Rc<dyn WindowOperations>,
) {
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    acquire_observed_window(
        &harness.server,
        observed_window(id, harness.windows.frame(id)),
        operations,
    );
    harness.deliver_notifications();
    harness.step();
    assert!(harness.latest.windows.contains_key(&id));
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_restores_admitted_windows_centered_in_system_work_area() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [WindowHandle::new(41), WindowHandle::new(42)];
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness =
                CompositorHarness::start(CONFIG, vec![primary_monitor()], windows.clone()).await;
            for id in ids {
                admit(&mut harness, id, Rc::new(windows.clone())).await;
            }
            assert!(ids.iter().all(|id| windows.frame(*id) != INITIAL));

            harness.shutdown();
            assert_eq!(ids.map(|id| windows.frame(id)), [CENTERED; 2]);
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn managed_to_unmanaged_release_restores_a_parked_native_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness =
                CompositorHarness::start(CONFIG, vec![primary_monitor()], windows.clone()).await;
            admit(&mut harness, id, Rc::new(windows.clone())).await;
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".into(),
                    monitor: None,
                },
            });
            harness.step();
            let parked = windows.frame(id);
            assert_eq!(parked.x().value(), AREA.right().value() - 1);

            let mut unmanaged = harness.latest.clone();
            unmanaged.windows.remove(&id);
            harness.compositor.receive_update(
                dome_core::DomeUpdate {
                    state: unmanaged.clone(),
                    commands: Vec::new(),
                },
                harness.now(),
            );
            harness.latest = unmanaged;

            assert!(!harness.latest.windows.contains_key(&id));
            assert_eq!(windows.frame(id), CENTERED);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_skips_logically_minimized_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [WindowHandle::new(41), WindowHandle::new(42)];
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness =
                CompositorHarness::start(CONFIG, vec![primary_monitor()], windows.clone()).await;
            for id in ids {
                admit(&mut harness, id, Rc::new(windows.clone())).await;
            }
            let placed = windows.frame(ids[0]);
            harness.handle().window_minimized(ids[0]);
            harness.step();
            assert!(harness.latest.windows[&ids[0]].minimized);

            harness.shutdown();
            assert_eq!(windows.frame(ids[0]), placed);
            assert_eq!(windows.frame(ids[1]), CENTERED);
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_skips_window_without_core_membership() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let rejected = WindowHandle::new(41);
            let accepted = WindowHandle::new(42);
            let windows =
                SimulatedWindowServer::new(&[(rejected, INITIAL), (accepted, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                vec![primary_monitor()],
                windows.clone(),
            )
            .await;
            harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            let mut observation = observed_window(rejected, INITIAL);
            observation.is_root = Some(false);
            acquire_observed_window(&harness.server, observation, Rc::new(windows.clone()));
            harness.deliver_notifications();
            harness.step();
            admit(&mut harness, accepted, Rc::new(windows.clone())).await;
            assert!(!harness.latest.windows.contains_key(&rejected));
            assert_eq!(windows.frame(rejected), INITIAL);

            harness.shutdown();
            assert_eq!(windows.frame(rejected), INITIAL);
            assert_eq!(windows.frame(accepted), CENTERED);
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_skips_window_without_native_access() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness =
                CompositorHarness::start(CONFIG, vec![primary_monitor()], windows.clone()).await;
            admit(&mut harness, id, Rc::new(windows.clone())).await;
            let _ = harness.server.forget_window(id);

            harness.shutdown();
            assert_eq!(windows.frame(id), AREA);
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
        x: dome_core::FractionalCoordinate<Logical>,
        y: dome_core::FractionalCoordinate<Logical>,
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
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let operations = Rc::new(RefuseFirstRestoration {
                windows: windows.clone(),
                attempts: RefCell::new(Vec::new()),
            });
            let mut harness =
                CompositorHarness::start(CONFIG, vec![primary_monitor()], windows.clone()).await;
            for id in ids {
                admit(&mut harness, id, operations.clone()).await;
            }

            let frames_before_shutdown = ids.map(|id| windows.frame(id));
            harness.shutdown();
            let attempts = operations.attempts.borrow();
            assert_eq!(attempts.len(), 2);
            assert_ne!(attempts[0], attempts[1]);
            let refused_index = ids.iter().position(|id| *id == attempts[0]).unwrap();
            assert_eq!(
                windows.frame(attempts[0]),
                frames_before_shutdown[refused_index]
            );
            assert_eq!(windows.frame(attempts[1]), CENTERED);
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_prefers_published_workspace_monitor_for_restoration() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [WindowHandle::new(41), WindowHandle::new(42)];
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut secondary = primary_monitor();
            secondary.handle = dome_core::MonitorHandle::new(20);
            secondary.device_name = "Secondary".into();
            secondary.work_area = PixelRect::new(1200, 20, 800, 600);
            secondary.bounds = PixelRect::new(1200, 0, 800, 620).to_dimension();
            secondary.cg_display_id = Some(20);
            let mut harness = CompositorHarness::start(
                CONFIG,
                vec![primary_monitor(), secondary],
                windows.clone(),
            )
            .await;
            for id in ids {
                admit(&mut harness, id, Rc::new(windows.clone())).await;
            }
            harness.advance(std::time::Duration::from_millis(500));
            harness.handle().window_focused_with_trace(
                ids[1],
                false,
                dome_core::core_handle::FocusTrace::new("test_focus", None),
            );
            harness.step();
            harness.handle().handle_action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "0".into(),
                    monitor: Some("Secondary".into()),
                },
            });
            harness.step();
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".into(),
                    monitor: Some("Secondary".into()),
                },
            });
            harness.step();
            assert_eq!(windows.frame(ids[0]), AREA);
            assert_eq!(windows.frame(ids[1]), PixelRect::new(1200, 20, 800, 600));

            harness.shutdown();
            assert_eq!(windows.frame(ids[0]), CENTERED);
            assert_eq!(windows.frame(ids[1]), PixelRect::new(1450, 220, 300, 200));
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
            let mut harness =
                CompositorHarness::start(CONFIG, vec![primary_monitor()], windows.clone()).await;
            admit(&mut harness, id, Rc::new(windows.clone())).await;
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(DisplayMode::Tiling)
            );

            harness.shutdown();
            assert_eq!(windows.frame(id), PixelRect::new(0, 20, 2000, 1500));
        })
        .await;
}
