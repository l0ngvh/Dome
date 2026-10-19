use std::time::Duration;

use dome_core::PixelRect;

use super::correction::{settled, tiled_harness};
use super::{AREA, INITIAL, PROCESS_ID};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::window_server::WindowNotification;

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn settling_releases_movement_block_before_read_completes() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for with_inventory in [false, true] {
                let (mut harness, id) = tiled_harness().await;
                harness.core.advance(Duration::from_millis(210)).await;
                harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
                harness.handle().handle_action(workspace("hidden"));
                harness.step().await;
                assert_eq!(harness.windows.frame(id), AREA);
                assert!(!harness.windows.minimized(id));

                if with_inventory {
                    harness.notification(settled(id, AREA));
                    assert_eq!(harness.windows.frame(id), AREA);
                }
                harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
                harness.compositor.clock();
                assert_eq!(
                    harness.windows.frame(id),
                    PixelRect::new(1199, 799, 1200, 780)
                );
                assert!(!harness.windows.minimized(id));
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn newer_movement_started_reblocks_after_settling() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.core.advance(Duration::from_millis(210)).await;
            for notification in [
                WindowNotification::MovementStarted { pid: PROCESS_ID },
                WindowNotification::MovementStopped { pid: PROCESS_ID },
                WindowNotification::MovementStarted { pid: PROCESS_ID },
            ] {
                harness.notification(notification);
            }
            harness.windows.move_externally(id, INITIAL);
            harness.notification(settled(id, INITIAL));
            harness.clock();
            assert_eq!(harness.windows.frame(id), INITIAL);

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.notification(settled(id, INITIAL));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn settling_does_not_reopen_exhausted_correction_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let mismatch = PixelRect::new(10, 40, 1100, 700);
            harness.windows.accept_placement(id, false);
            harness.windows.move_externally(id, mismatch);
            for _ in 0..6 {
                harness.core.advance(Duration::from_millis(210)).await;
                harness.notification(settled(id, mismatch));
                harness.clock();
                harness.step().await;
            }
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.windows.accept_placement(id, true);
            harness.core.advance(Duration::from_millis(210)).await;
            harness.notification(settled(id, mismatch));
            harness.clock();
            assert_eq!(harness.windows.frame(id), mismatch);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn workspace_round_trip_does_not_release_movement_block() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.core.advance(Duration::from_millis(210)).await;
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.windows.move_externally(id, INITIAL);

            harness.handle().handle_action(workspace("hidden"));
            harness.step().await;
            harness.handle().handle_action(workspace("0"));
            harness.step().await;
            assert_eq!(harness.windows.frame(id), INITIAL);

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.compositor.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown().await;
        })
        .await;
}
