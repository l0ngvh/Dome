use std::time::Duration;

use dome_core::{FractionalCoordinate, FractionalLength, PixelRect, WindowHandle};
use tokio::time::Instant;

use super::correction::{inventory, settled, tiled_harness, tiled_harness_with_animation};
use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{
    MovementObservation, NativeFullscreenObservation, SimulatedWindowServer, SystemObservation,
    WindowNotification,
};

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

fn immediate(
    id: WindowHandle,
    rectangle: Option<PixelRect<dome_core::Logical>>,
    minimized: Option<bool>,
    read_started_at: Instant,
) -> WindowNotification {
    WindowNotification::ImmediateMovementObserved(MovementObservation {
        id,
        pid: PROCESS_ID,
        rect: rectangle,
        minimized,
        native_fullscreen: Some(false),
        corner_radius: None,
        read_started_at,
    })
}

#[tokio::test(flavor = "current_thread")]
async fn movement_and_inventory_routes_report_native_minimization() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for route in 0..3 {
                let (mut harness, id) = tiled_harness().await;
                harness.advance(Duration::from_millis(210));
                harness.windows.minimize_externally(id);
                let mut observation = observed_window(id, AREA);
                observation.minimized = Some(true);
                let notification = match route {
                    0 => immediate(id, None, Some(true), harness.now()),
                    1 => WindowNotification::PostMovementGeometryObserved {
                        app: inventory(observation, harness.now()),
                    },
                    _ => WindowNotification::AllWindows(SystemObservation {
                        apps: vec![inventory(observation, harness.now())],
                        terminated_pids: vec![],
                        hidden_pids: vec![],
                    }),
                };
                harness.notification(notification);
                harness.step();
                assert!(harness.latest.windows[&id].minimized);
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn successful_hiding_submission_suppresses_immediate_evidence() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for route in 0..3 {
                let (mut harness, id) = tiled_harness().await;
                harness.handle().handle_action(workspace("hidden"));
                harness.step();
                let parked = harness.windows.frame(id);
                assert_eq!(parked.x().value(), AREA.right().value() - 1);
                let mismatch = PixelRect::new(90, 110, 1200, 780);
                harness.windows.move_externally(id, mismatch);
                let notification = match route {
                    0 => immediate(id, Some(mismatch), Some(false), harness.now()),
                    1 => settled(id, mismatch, harness.now()),
                    _ => WindowNotification::AppWindows(inventory(
                        observed_window(id, mismatch),
                        harness.now(),
                    )),
                };
                harness.notification(notification);
                harness.clock();
                assert_eq!(harness.windows.frame(id), mismatch);

                harness.advance(Duration::from_millis(210));
                let notification = match route {
                    0 => immediate(id, Some(mismatch), Some(false), harness.now()),
                    1 => settled(id, mismatch, harness.now()),
                    _ => WindowNotification::AppWindows(inventory(
                        observed_window(id, mismatch),
                        harness.now(),
                    )),
                };
                harness.notification(notification);
                harness.clock();
                assert_eq!(
                    harness.windows.frame(id).x().value(),
                    AREA.right().value() - 1
                );
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn adjusted_parking_uses_all_display_intersections() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for (y, width, height, second_display, expected_x) in [
                (981, 800, 632, false, 1511),
                (950, 800, 632, false, 1511),
                (941, 1504, 942, false, 1511),
                (950, 800, 632, true, 3023),
            ] {
                let mut primary = primary_monitor();
                primary.bounds = PixelRect::new(0, 0, 1512, 982).to_dimension();
                primary.work_area = PixelRect::new(0, 32, 1512, 950);
                let mut monitors = vec![primary.clone()];
                if second_display {
                    let mut secondary = primary;
                    secondary.handle = dome_core::MonitorHandle::new(20);
                    secondary.cg_display_id = Some(20);
                    secondary.device_name = "Secondary".into();
                    secondary.bounds = PixelRect::new(1512, 0, 1512, 982).to_dimension();
                    secondary.work_area = PixelRect::new(1512, 32, 1512, 950);
                    monitors.push(secondary);
                }

                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                    monitors,
                    windows,
                )
                .await;
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
                harness.deliver_notifications();
                harness.step();
                let destination = harness.windows.frame(id);

                harness.handle().handle_action(workspace("hidden"));
                harness.step();
                assert_eq!(
                    (harness.windows.frame(id).x().value(), harness.windows.frame(id).y().value()),
                    (expected_x, 981)
                );

                let adjusted = PixelRect::new(1511, y, width, height);
                harness.windows.move_externally(id, adjusted);
                harness.advance(Duration::from_millis(210));
                harness.notification(WindowNotification::AppWindows(inventory(observed_window(
                    id, adjusted,
                ), harness.now())));
                harness.clock();
                assert_eq!(
                    harness.windows.frame(id),
                    if second_display {
                        PixelRect::new(3023, 981, width, height)
                    } else {
                        adjusted
                    }
                );
                assert!(!harness.windows.minimized(id));

                harness.handle().handle_action(workspace("0"));
                harness.step();
                assert_eq!(harness.windows.frame(id), destination);
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hiding_escalates_to_minimization_and_workspace_return_restores() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.handle().handle_action(workspace("hidden"));
            harness.step();
            assert!(!harness.windows.minimized(id));
            for attempt in 2..=4 {
                harness.advance(Duration::from_millis(210));
                harness.windows.unminimize(id).unwrap();
                harness.windows.move_externally(id, INITIAL);
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                assert_eq!(harness.windows.minimized(id), attempt == 4);
                harness.step();
            }
            for attempt in 5..=7 {
                harness.advance(Duration::from_millis(210));
                harness.windows.unminimize(id).unwrap();
                harness.windows.move_externally(id, INITIAL);
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                assert_eq!(harness.windows.minimized(id), attempt <= 6);
                harness.step();
            }
            harness.handle().handle_action(workspace("0"));
            harness.step();
            assert!(!harness.windows.minimized(id));
            assert_eq!(harness.windows.frame(id), AREA);

            harness.handle().handle_action(workspace("hidden"));
            harness.step();
            assert!(harness.windows.minimized(id));
            for attempt in 2..=7 {
                harness.advance(Duration::from_millis(210));
                harness.windows.unminimize(id).unwrap();
                harness.windows.move_externally(id, INITIAL);
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                assert_eq!(harness.windows.minimized(id), attempt <= 6);
                harness.step();
            }
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_minimization_while_hiding_preserves_membership_and_restores_on_return() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let original_workspace = harness.latest.windows[&id].workspace.unwrap();
            harness.handle().handle_action(workspace("hidden"));
            harness.step();
            for _ in 2..=4 {
                harness.advance(Duration::from_millis(210));
                harness.windows.unminimize(id).unwrap();
                harness.windows.move_externally(id, INITIAL);
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                harness.step();
            }
            assert!(harness.windows.minimized(id));

            harness.advance(Duration::from_millis(210));
            harness.notification(immediate(id, None, Some(true), harness.now()));
            harness.step();
            assert!(!harness.latest.windows[&id].minimized);
            assert_eq!(
                harness.latest.windows[&id].workspace,
                Some(original_workspace)
            );

            harness.advance(Duration::from_millis(210));
            harness.windows.unminimize(id).unwrap();
            harness.windows.move_externally(id, INITIAL);
            harness.notification(settled(id, INITIAL, harness.now()));
            harness.clock();
            assert!(harness.windows.minimized(id));
            harness.step();
            assert!(!harness.latest.windows[&id].minimized);
            assert_eq!(
                harness.latest.windows[&id].workspace,
                Some(original_workspace)
            );
            assert_ne!(harness.latest.selected_window, Some(id));

            harness.handle().handle_action(workspace("0"));
            harness.step();
            assert!(!harness.windows.minimized(id));
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn accepted_ineffective_minimization_consumes_hide_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for (ineffective, minimized) in [(5, true), (6, false)] {
                let (mut harness, id) = tiled_harness().await;
                harness.windows.accept_placement(id, false);
                harness.windows.accept_minimization(id, false);
                harness.handle().handle_action(workspace("hidden"));
                harness.step();
                for _ in 2..=ineffective {
                    harness.advance(Duration::from_millis(210));
                    harness.notification(settled(id, AREA, harness.now()));
                    harness.clock();
                    assert!(!harness.windows.minimized(id));
                    harness.step();
                }
                harness.windows.accept_minimization(id, true);
                harness.advance(Duration::from_millis(210));
                harness.notification(settled(id, AREA, harness.now()));
                harness.clock();
                assert_eq!(harness.windows.minimized(id), minimized);
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn rejected_hiding_submission_remains_retryable_without_escalation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.windows.accept_commands(id, false);
            harness.handle().handle_action(workspace("hidden"));
            harness.step();
            for _ in 0..6 {
                harness.advance(Duration::from_millis(210));
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                assert_eq!(harness.windows.frame(id), AREA);
                assert!(!harness.windows.minimized(id));
                harness.step();
            }
            harness.windows.accept_commands(id, true);
            harness.notification(settled(id, INITIAL, harness.now()));
            harness.clock();
            assert_eq!(
                harness.windows.frame(id).x().value(),
                AREA.right().value() - 1
            );
            assert!(!harness.windows.minimized(id));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppressed_inventory_and_missing_geometry_do_not_submit_or_transition() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.windows.take_submissions();
            harness.windows.minimize_externally(id);
            let mut minimized = observed_window(id, AREA);
            minimized.minimized = Some(true);
            harness.notification(WindowNotification::AppWindows(inventory(
                minimized.clone(),
                harness.now(),
            )));
            harness.clock();
            assert!(harness.windows.take_submissions().is_empty());
            harness.step();
            assert!(!harness.latest.windows[&id].minimized);

            harness.advance(Duration::from_millis(210));
            for evidence in [
                immediate(id, None, None, harness.now()),
                immediate(id, None, Some(false), harness.now()),
            ] {
                harness.notification(evidence);
                harness.clock();
                assert!(harness.windows.take_submissions().is_empty());
            }
            harness.windows.unminimize(id).unwrap();
            harness.windows.move_externally(id, INITIAL);
            harness.notification(WindowNotification::AppWindows(inventory(
                observed_window(id, INITIAL),
                harness.now(),
            )));
            harness.clock();
            assert!(
                harness
                    .windows
                    .take_submissions()
                    .iter()
                    .any(|(window, operation)| *window == id && *operation == "set_frame")
            );
            harness.step();

            harness.advance(Duration::from_millis(210));
            harness.notification(WindowNotification::AppWindows(inventory(
                minimized,
                harness.now(),
            )));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn repeated_hidden_publications_do_not_reset_hide_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.handle().handle_action(workspace("hidden"));
            harness.step();
            for _ in 2..=6 {
                harness.advance(Duration::from_millis(210));
                harness.windows.unminimize(id).unwrap();
                harness.windows.move_externally(id, INITIAL);
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                harness.step();
            }
            for _ in 0..2 {
                harness.handle().handle_action(workspace("hidden"));
                harness.step();
            }
            harness.advance(Duration::from_millis(210));
            harness.windows.unminimize(id).unwrap();
            harness.windows.move_externally(id, INITIAL);
            harness.notification(settled(id, INITIAL, harness.now()));
            harness.clock();
            assert!(!harness.windows.minimized(id));
            assert_eq!(harness.windows.frame(id), INITIAL);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn genuine_minimize_restores_into_current_workspace() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let original = harness.latest.windows[&id].workspace.unwrap();
            harness.advance(Duration::from_millis(210));
            harness.windows.minimize_externally(id);
            harness.notification(immediate(id, Some(AREA), Some(true), harness.now()));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);
            assert_eq!(harness.latest.windows[&id].workspace, None);

            harness.handle().handle_action(workspace("other"));
            harness.step();
            let destination = harness.latest.focused_workspace;
            assert_ne!(destination, original);
            harness.windows.unminimize(id).unwrap();
            harness.notification(immediate(id, Some(INITIAL), Some(false), harness.now()));
            harness.step();
            assert!(!harness.latest.windows[&id].minimized);
            assert_eq!(harness.latest.windows[&id].workspace, Some(destination));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_fullscreen_report_does_not_restore_logically_minimized_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.advance(Duration::from_millis(210));
            harness.windows.minimize_externally(id);
            harness.notification(immediate(id, Some(AREA), Some(true), harness.now()));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation {
                    id,
                    pid: PROCESS_ID,
                    is_native_fullscreen: Some(true),
                    read_started_at: harness.now(),
                    position: Some((
                        FractionalCoordinate::new(INITIAL.x().value() as f64),
                        FractionalCoordinate::new(INITIAL.y().value() as f64),
                    )),
                    size: Some((
                        FractionalLength::new(INITIAL.width().value() as f64),
                        FractionalLength::new(INITIAL.height().value() as f64),
                    )),
                },
            ));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);
            assert_eq!(harness.latest.windows[&id].workspace, None);
            assert!(harness.windows.minimized(id));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unknown_minimization_evidence_does_not_restore_until_inventory_is_complete() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.windows.minimize_externally(id);
            harness.advance(Duration::from_millis(210));
            let mut observation = observed_window(id, AREA);
            observation.minimized = Some(true);
            harness.notification(WindowNotification::AllWindows(SystemObservation {
                apps: vec![inventory(observation, harness.now())],
                terminated_pids: vec![],
                hidden_pids: vec![],
            }));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);

            for input in [
                immediate(id, Some(INITIAL), None, harness.now()),
                immediate(id, None, Some(false), harness.now()),
            ] {
                harness.notification(input);
                harness.step();
                assert!(harness.latest.windows[&id].minimized);
            }
            harness.windows.unminimize(id).unwrap();
            let mut restored = observed_window(id, INITIAL);
            restored.minimized = Some(false);
            harness.notification(WindowNotification::AllWindows(SystemObservation {
                apps: vec![inventory(restored, harness.now())],
                terminated_pids: vec![],
                hidden_pids: vec![],
            }));
            harness.step();
            assert!(!harness.latest.windows[&id].minimized);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn animated_exit_preserves_the_complete_hide_and_minimize_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.windows.accept_placement(id, false);
            harness.windows.accept_minimization(id, true);
            harness.windows.take_submissions();

            harness.handle().handle_action(workspace("hidden"));
            harness.step();
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 0);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 1);

            for expected_attempts in 2..=6 {
                harness.advance(Duration::from_millis(210));
                harness.windows.unminimize(id).unwrap();
                harness.windows.move_externally(id, INITIAL);
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                assert_eq!(
                    harness.compositor.controls[&id].hide_attempts,
                    expected_attempts
                );
                assert_eq!(harness.windows.minimized(id), expected_attempts >= 4);
                if expected_attempts < 4 {
                    harness.step();
                }
            }
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn newly_managed_hidden_window_parks_without_a_visible_frame() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = dome_core::WindowHandle::new(41);
            let windows = super::SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = super::CompositorHarness::start_with_animation(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                vec![super::primary_monitor()],
                windows,
                true,
            )
            .await;
            acquire_observed_window(&harness.server, &harness.windows, super::observed_window(id, INITIAL));
            harness.deliver_notifications();
            harness.handle().handle_action(Action::Move {
                target: crate::action::MoveTarget::Workspace {
                    name: "hidden".into(),
                    monitor: None,
                },
            });
            harness.step();

            assert_eq!(harness.windows.take_submissions(), vec![(id, "hide_at")]);
            assert_ne!(harness.windows.frame(id), INITIAL);
            harness.shutdown();
        })
        .await;
}
