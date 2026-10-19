use std::time::Duration;

use dome_core::{DisplayMode, FractionalLength, PixelRect, WindowHandle};
use tokio::time::Instant;

use super::{
    AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor, tiled_windows,
};
use crate::platform::macos::overlays::scene::NativeRepresentation;
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, WindowNotification, WindowObservation,
};
use crate::platform::placement::{PendingPlacement, PlacementObservation, PlacementTarget};

pub(super) fn inventory(window: WindowObservation, read_started_at: Instant) -> AppObservation {
    let id = window.id;
    AppObservation {
        pid: PROCESS_ID,
        listed: vec![window.clone()],
        requested: [(id, window)].into(),
        requested_ids: [id].into(),
        read_started_at,
    }
}

pub(super) fn settled(
    id: WindowHandle,
    rectangle: PixelRect<dome_core::Logical>,
    read_started_at: Instant,
) -> WindowNotification {
    WindowNotification::PostMovementGeometryObserved {
        app: inventory(observed_window(id, rectangle), read_started_at),
    }
}

pub(super) async fn tiled_harness() -> (CompositorHarness, WindowHandle) {
    tiled_harness_with_animation(false).await
}

pub(super) async fn tiled_harness_with_animation(
    animation_enabled: bool,
) -> (CompositorHarness, WindowHandle) {
    tiled_harness_with_monitors_and_animation(vec![primary_monitor()], animation_enabled).await
}

pub(super) async fn tiled_harness_with_monitors_and_animation(
    monitors: Vec<dome_core::ReportedMonitor<dome_core::Logical>>,
    animation_enabled: bool,
) -> (CompositorHarness, WindowHandle) {
    let id = WindowHandle::new(41);
    let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
    let mut harness = CompositorHarness::start_with_animation(
        "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
        monitors,
        windows,
        animation_enabled,
    )
    .await;
    acquire_observed_window(
        &harness.server,
        &harness.windows,
        observed_window(id, INITIAL),
    );
    harness.deliver_notifications();
    harness.step();
    if animation_enabled {
        assert_eq!(harness.windows.frame(id), INITIAL);
    } else {
        assert_eq!(harness.windows.frame(id), AREA);
    }
    (harness, id)
}

#[test]
fn new_visible_destination_resets_budget() {
    let mut control = super::super::WindowControl::new(PROCESS_ID, INITIAL, FractionalLength::ZERO);
    control.set_placement_target(Some(PlacementTarget::Visible {
        rectangle: AREA,
        mode: DisplayMode::Tiling,
    }));
    let now = Instant::now();
    control.record_placement_attempt(now);
    for _ in 0..5 {
        control.evaluate_correction(PlacementObservation::Visible(INITIAL), true);
        assert_eq!(
            control.pending_placement,
            Some(PendingPlacement::Correction)
        );
        control.record_placement_attempt(now);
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

#[tokio::test(flavor = "current_thread")]
async fn mirror_correction_uses_raw_native_evidence() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.advance(Duration::from_millis(210));
            let control = harness.compositor.controls.get_mut(&id).unwrap();
            control.presentation = NativeRepresentation::Mirror {
                rectangle: AREA,
                source: INITIAL,
                source_size: INITIAL.size(),
                scale: 1.0,
                floating: false,
            };
            control.pending_placement = None;
            harness.windows.take_submissions();

            let parked = PixelRect::new(
                -10_000,
                -10_000,
                INITIAL.width().value(),
                INITIAL.height().value(),
            );
            harness.windows.move_externally(id, parked);
            harness.notification(settled(id, parked, harness.now()));
            assert_ne!(
                harness.compositor.controls[&id].pending_placement,
                Some(PendingPlacement::Correction),
                "raw hidden mirror evidence must not schedule a correction"
            );
            harness
                .compositor
                .controls
                .get_mut(&id)
                .unwrap()
                .pending_placement = None;
            harness.clock();
            harness.latest = harness.core.step(harness.now()).state;
            assert!(!harness.latest.windows[&id].minimized);
            let hidden_submissions = harness.windows.take_submissions();
            assert!(
                hidden_submissions.is_empty(),
                "hidden mirror evidence submitted {hidden_submissions:?}"
            );

            harness.shutdown();

            let (mut harness, id) = tiled_harness().await;
            harness.advance(Duration::from_millis(210));
            let control = harness.compositor.controls.get_mut(&id).unwrap();
            control.presentation = NativeRepresentation::Mirror {
                rectangle: AREA,
                source: INITIAL,
                source_size: INITIAL.size(),
                scale: 1.0,
                floating: false,
            };
            control.pending_placement = None;
            let mut minimized = observed_window(id, AREA);
            minimized.minimized = Some(true);
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: inventory(minimized, harness.now()),
            });
            harness.latest = harness.core.step(harness.now()).state;
            assert!(
                harness.latest.windows[&id].minimized,
                "raw native minimization must reach Core even for a mirror"
            );
            harness.shutdown();
        })
        .await;
}

#[test]
fn fourth_submitted_hide_switches_to_minimization() {
    let mut control = super::super::WindowControl::new(PROCESS_ID, INITIAL, FractionalLength::ZERO);
    control.set_placement_target(Some(PlacementTarget::Hidden { rectangle: INITIAL }));
    let now = Instant::now();

    for expected_attempts in 1..=3 {
        control.record_placement_attempt(now);
        assert_eq!(control.hide_attempts, expected_attempts);
        assert!(!control.hide_by_minimizing);
    }

    control.record_placement_attempt(now);
    assert_eq!(control.hide_attempts, 4);
    assert!(control.hide_by_minimizing);
}

#[tokio::test(flavor = "current_thread")]
async fn matching_evidence_cancels_correction() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.advance(Duration::from_millis(210));
            harness.windows.move_externally(id, INITIAL);
            harness.notification(settled(id, INITIAL, harness.now()));
            harness.windows.move_externally(id, AREA);
            harness.notification(settled(id, AREA, harness.now()));
            harness.windows.take_submissions();
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            assert!(harness.windows.take_submissions().is_empty());
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn submission_suppresses_immediate_observations() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let mismatch = PixelRect::new(10, 40, 1200, 780);
            harness.windows.move_externally(id, mismatch);
            harness.notification(settled(id, mismatch, harness.now()));
            harness.clock();
            assert_eq!(harness.windows.frame(id), mismatch);
            harness.advance(Duration::from_millis(210));
            harness.notification(settled(id, mismatch, harness.now()));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
                    harness.advance(Duration::from_millis(210));
                    harness.notification(settled(id, mismatch, harness.now()));
                    harness.clock();
                    assert_eq!(harness.windows.frame(id), mismatch);
                    harness.step();
                }
                if accepted {
                    harness.windows.accept_placement(id, true);
                } else {
                    harness.windows.accept_commands(id, true);
                }
                harness.advance(Duration::from_millis(210));
                harness.notification(settled(id, mismatch, harness.now()));
                harness.clock();
                assert_eq!(
                    harness.windows.frame(id),
                    if corrected { AREA } else { mismatch }
                );
                harness.step();
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn exhaustion_preserves_published_tiling_mode_and_allocation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let destination = harness
                .latest
                .monitors
                .iter()
                .find_map(|monitor| {
                    tiled_windows(&monitor.layout).iter().find_map(|(window, entry)| match entry {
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
                harness.advance(Duration::from_millis(210));
                harness.notification(settled(id, mismatch, harness.now()));
                harness.clock();
                harness.step();
            }
            assert_eq!(harness.windows.frame(id), mismatch);
            assert_eq!(harness.latest.windows[&id].display_mode, DisplayMode::Tiling);
            assert!(harness.latest.monitors.iter().any(|monitor| {
                tiled_windows(&monitor.layout).iter().any(|(window, entry)| {
                    *window == id
                        && matches!(entry, dome_core::WorkspaceEntry::Tiling { rectangle, .. } if *rectangle == destination)
                })
            }));
            harness.shutdown();
        })
        .await;
}
