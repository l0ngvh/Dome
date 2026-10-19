use dome_core::{DisplayMode, Logical, PixelRect, WindowHandle};

use super::{AREA, CompositorHarness, INITIAL, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget, MoveTarget};
use crate::platform::macos::window_server::SimulatedWindowServer;
use crate::platform::macos::window_server::acquire_observed_window;

const CENTERED: PixelRect<Logical> = PixelRect::new(450, 310, 300, 200);
const CONFIG: &str = "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }";

async fn admit(harness: &mut CompositorHarness, id: WindowHandle) {
    let observation = observed_window(id, harness.windows.frame(id));
    acquire_observed_window(&harness.server, &harness.windows, observation);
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
                admit(&mut harness, id).await;
            }
            assert!(ids.iter().all(|id| windows.frame(*id) != INITIAL));

            harness.shutdown();
            assert_eq!(ids.map(|id| windows.frame(id)), [CENTERED; 2]);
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
                admit(&mut harness, id).await;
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
                "return { ignore = {{ app = 'Rejected', bundle_id = 'test.rejected' }}, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                vec![primary_monitor()],
                windows.clone(),
            )
            .await;
            let mut observation = observed_window(rejected, INITIAL);
            observation.metadata.app_name = Some("Rejected".into());
            observation.metadata.bundle_id = Some("test.rejected".into());
            acquire_observed_window(&harness.server, &windows, observation);
            harness.deliver_notifications();
            harness.step();
            admit(&mut harness, accepted).await;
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
            admit(&mut harness, id).await;
            let _ = harness.server.forget_window(id);

            harness.shutdown();
            assert_eq!(windows.frame(id), AREA);
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_continues_after_first_restoration_failure_regardless_of_iteration_order() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [WindowHandle::new(41), WindowHandle::new(42)];
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness =
                CompositorHarness::start(CONFIG, vec![primary_monitor()], windows.clone()).await;
            for id in ids {
                admit(&mut harness, id).await;
            }

            let frames_before_shutdown = ids.map(|id| windows.frame(id));
            windows.refuse_next_restoration();
            harness.shutdown();
            let frames = ids.map(|id| windows.frame(id));
            let refused = frames
                .iter()
                .position(|frame| *frame != CENTERED)
                .expect("one restoration was refused");
            assert_eq!(frames[refused], frames_before_shutdown[refused]);
            assert_eq!(frames[1 - refused], CENTERED);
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
                admit(&mut harness, id).await;
            }
            harness.advance(std::time::Duration::from_millis(500));
            harness.handle().window_focused(ids[1], false);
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
            admit(&mut harness, id).await;
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Tiling
            );

            harness.shutdown();
            assert_eq!(windows.frame(id), PixelRect::new(0, 20, 2000, 1500));
        })
        .await;
}
