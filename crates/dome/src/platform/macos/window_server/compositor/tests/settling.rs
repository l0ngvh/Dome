use std::time::{Duration, Instant};

use dome_core::{DomeUpdate, PixelRect};

use super::correction::{consume_presentations, inventory, settled, tiled_consumer};
use super::{AREA, INITIAL, PROCESS_ID, observed_window};
use crate::platform::macos::window_server::WindowNotification;
use crate::platform::native_control::{PendingPlacement, PlacementObservation};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

#[tokio::test(flavor = "current_thread")]
async fn settling_releases_movement_block_before_read_completes() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for with_inventory in [false, true] {
                let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
                tokio::time::sleep(Duration::from_millis(210)).await;
                consumer.compositor.notification(
                    WindowNotification::MovementStarted { pid: PROCESS_ID },
                    Instant::now(),
                );
                let mut hidden = consumer.compositor.logical.clone().unwrap();
                hidden.selected_window = None;
                for workspace in &mut hidden.workspaces {
                    workspace.layout.clear();
                    workspace.selected_window = None;
                }
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state: hidden,
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                let mut scene = OverlayScene::new();
                consume_presentations(&mut consumer, &mut scene);
                assert_eq!(
                    scene.native_appearance(&id).unwrap().representation,
                    NativeRepresentation::Hidden
                );
                assert_eq!(windows.frame(id), AREA);
                assert!(!windows.minimized(id));
                if with_inventory {
                    consumer.compositor.reconcile(
                        WindowNotification::AppWindows(inventory(observed_window(id, AREA))),
                        Instant::now(),
                    );
                    consumer.compositor.clock();
                    assert_eq!(windows.frame(id), AREA);
                    assert!(consumer.compositor.controls[&id].movement_blocks_placement);
                }
                consumer.compositor.notification(
                    WindowNotification::MovementStopped { pid: PROCESS_ID },
                    Instant::now(),
                );
                consumer.compositor.clock();
                assert_eq!(windows.frame(id), PixelRect::new(1199, 799, 1200, 780));
                assert!(!windows.minimized(id));
                consumer.stop_core().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn newer_movement_started_reblocks_after_settling() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            for notification in [
                WindowNotification::MovementStarted { pid: PROCESS_ID },
                WindowNotification::MovementStopped { pid: PROCESS_ID },
                WindowNotification::MovementStarted { pid: PROCESS_ID },
            ] {
                consumer
                    .compositor
                    .notification(notification, Instant::now());
            }
            windows.move_externally(id, INITIAL);
            consumer
                .compositor
                .reconcile(settled(id, INITIAL), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), INITIAL);
            assert!(consumer.compositor.controls[&id].movement_blocks_placement);
            assert_eq!(consumer.compositor.controls[&id].pending_placement, None);
            consumer.compositor.notification(
                WindowNotification::MovementStopped { pid: PROCESS_ID },
                Instant::now(),
            );
            consumer
                .compositor
                .reconcile(settled(id, INITIAL), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), AREA);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn mode_change_does_not_release_movement_block() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            consumer.compositor.notification(
                WindowNotification::MovementStarted { pid: PROCESS_ID },
                Instant::now(),
            );
            windows.move_externally(id, INITIAL);
            let visible = consumer.compositor.logical.clone().unwrap();
            let mut hidden = visible.clone();
            hidden.selected_window = None;
            for workspace in &mut hidden.workspaces {
                workspace.layout.clear();
                workspace.selected_window = None;
            }
            for state in [hidden, visible] {
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state,
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                assert_eq!(windows.frame(id), INITIAL);
                assert!(consumer.compositor.controls[&id].movement_blocks_placement);
            }
            consumer.compositor.notification(
                WindowNotification::MovementStopped { pid: PROCESS_ID },
                Instant::now(),
            );
            consumer.compositor.clock();
            assert_eq!(windows.frame(id), AREA);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn budget_gates_remain_effective_after_settling() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            {
                let control = consumer.compositor.controls.get_mut(&id).unwrap();
                for _ in 0..5 {
                    control.evaluate_correction(PlacementObservation::Visible(INITIAL), true);
                    assert_eq!(
                        control.pending_placement,
                        Some(PendingPlacement::Correction)
                    );
                    control.record_placement_attempt(Instant::now());
                }
                control.evaluate_correction(PlacementObservation::Visible(INITIAL), true);
                assert_eq!(control.pending_placement, None);
            }
            tokio::time::sleep(Duration::from_millis(210)).await;
            consumer.compositor.notification(
                WindowNotification::MovementStarted { pid: PROCESS_ID },
                Instant::now(),
            );
            consumer.compositor.notification(
                WindowNotification::MovementStopped { pid: PROCESS_ID },
                Instant::now(),
            );
            windows.move_externally(id, INITIAL);
            consumer
                .compositor
                .reconcile(settled(id, INITIAL), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), INITIAL);
            assert_eq!(consumer.compositor.controls[&id].pending_placement, None);
            consumer.stop_core().await;
        })
        .await;
}
