use std::rc::Rc;
use std::time::Duration;

use dome_core::{DisplayMode, FractionalLength, PixelRect, WindowHandle};
use tokio::time::Instant;

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, WindowNotification, WindowObservation,
};
use crate::platform::native_control::{PendingPlacement, PlacementObservation, PlacementTarget};

pub(super) fn inventory(window: WindowObservation) -> AppObservation {
    let id = window.id;
    AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(id, window)].into(),
        [id].into(),
        Instant::now(),
    )
}

pub(super) fn settled(
    id: WindowHandle,
    rectangle: PixelRect<dome_core::Logical>,
) -> WindowNotification {
    WindowNotification::PostMovementGeometryObserved {
        app: inventory(observed_window(id, rectangle)),
    }
}

pub(super) async fn tiled_harness() -> (CompositorHarness, WindowHandle) {
    let id = WindowHandle::new(41);
    let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
    let mut harness = CompositorHarness::start(
        "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
        vec![primary_monitor()],
        windows,
    )
    .await;
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    harness.server.acquire_window(
        observed_window(id, INITIAL),
        Rc::new(harness.windows.clone()),
    );
    harness.deliver_notifications();
    harness.step().await;
    assert_eq!(harness.windows.frame(id), AREA);
    (harness, id)
}

#[test]
fn new_visible_destination_resets_budget() {
    let mut control = super::super::WindowControl::new(PROCESS_ID, INITIAL, FractionalLength::ZERO);
    control.set_placement_target(Some(PlacementTarget::Visible {
        rectangle: AREA,
        mode: DisplayMode::Tiling,
    }));
    control.record_placement_attempt(Instant::now());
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
    control.set_placement_target(Some(PlacementTarget::Visible {
        rectangle: PixelRect::new(20, 30, 700, 500),
        mode: DisplayMode::Tiling,
    }));
    assert_eq!(
        control.pending_placement,
        Some(PendingPlacement::Destination)
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn matching_evidence_cancels_correction() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.move_externally(id, INITIAL);
            harness.notification(settled(id, INITIAL));
            harness.windows.move_externally(id, AREA);
            harness.notification(settled(id, AREA));
            harness.windows.take_submissions();
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            assert!(harness.windows.take_submissions().is_empty());
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn submission_suppresses_immediate_observations() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let mismatch = PixelRect::new(10, 40, 1200, 780);
            harness.windows.move_externally(id, mismatch);
            harness.notification(settled(id, mismatch));
            harness.clock();
            assert_eq!(harness.windows.frame(id), mismatch);
            harness.core.advance(Duration::from_millis(210)).await;
            harness.notification(settled(id, mismatch));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn correction_budget_and_rejected_submission_routes() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for (accepted, ineffective, corrected) in
                [(true, 4, true), (true, 5, false), (false, 6, true)]
            {
                let (mut harness, id) = tiled_harness().await;
                let mismatch = PixelRect::new(10, 40, 1200, 780);
                harness.windows.move_externally(id, mismatch);
                if accepted {
                    harness.windows.accept_placement(id, false);
                } else {
                    harness.windows.accept_commands(id, false);
                }
                for _ in 0..ineffective {
                    harness.core.advance(Duration::from_millis(210)).await;
                    harness.notification(settled(id, mismatch));
                    harness.clock();
                    assert_eq!(harness.windows.frame(id), mismatch);
                    harness.step().await;
                }
                if accepted {
                    harness.windows.accept_placement(id, true);
                } else {
                    harness.windows.accept_commands(id, true);
                }
                harness.core.advance(Duration::from_millis(210)).await;
                harness.notification(settled(id, mismatch));
                harness.clock();
                assert_eq!(
                    harness.windows.frame(id),
                    if corrected { AREA } else { mismatch }
                );
                harness.step().await;
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn exhaustion_preserves_published_tiling_mode_and_allocation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let destination = harness
                .latest
                .workspaces
                .iter()
                .find_map(|workspace| {
                    workspace.layout.iter().find_map(|(window, entry)| match entry {
                        dome_core::WorkspaceEntry::Tiling { rectangle, .. } if *window == id => {
                            Some(*rectangle)
                        }
                        _ => None,
                    })
                })
                .unwrap();
            let mismatch = PixelRect::new(10, 40, 1200, 780);
            harness.windows.accept_placement(id, false);
            harness.windows.move_externally(id, mismatch);
            for _ in 0..6 {
                harness.core.advance(Duration::from_millis(210)).await;
                harness.notification(settled(id, mismatch));
                harness.clock();
                harness.step().await;
            }
            assert_eq!(harness.windows.frame(id), mismatch);
            assert_eq!(harness.latest.windows[&id].display_mode, DisplayMode::Tiling);
            assert!(harness.latest.workspaces.iter().any(|workspace| {
                workspace.layout.iter().any(|(window, entry)| {
                    *window == id
                        && matches!(entry, dome_core::WorkspaceEntry::Tiling { rectangle, .. } if *rectangle == destination)
                })
            }));
            harness.shutdown().await;
        })
        .await;
}
