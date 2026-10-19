use std::time::Duration;

use dome_core::{DisplayMode, FractionalCoordinate, FractionalLength, PixelRect};
use tokio::time::Instant;

use super::correction::{settled, tiled_harness, tiled_harness_with_animation};
use super::{AREA, INITIAL, PROCESS_ID};
use crate::action::{Action, FocusTarget, ToggleTarget};
use crate::platform::macos::window_server::{
    MovementObservation, NativeFullscreenObservation, WindowNotification,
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
    id: dome_core::WindowHandle,
    rectangle: PixelRect<dome_core::Logical>,
    read_started_at: Instant,
) -> WindowNotification {
    WindowNotification::ImmediateMovementObserved(MovementObservation {
        id,
        pid: PROCESS_ID,
        rect: Some(rectangle),
        minimized: Some(false),
        native_fullscreen: Some(false),
        corner_radius: None,
        read_started_at,
    })
}

#[tokio::test(flavor = "current_thread")]
async fn visible_target_animates_from_discovered_frame_and_finishes_exactly() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            assert_eq!(harness.windows.frame(id), INITIAL);

            harness.advance(Duration::from_millis(90));
            harness.clock();
            let midpoint = PixelRect::new(9, 29, 300, 200);
            assert_eq!(harness.windows.frame(id), midpoint);
            let control = &harness.compositor.controls[&id];
            assert_eq!(control.placement_attempts, 0);
            assert_eq!(control.pending_evaluation, None);
            assert!(control.geometry_suppressed(harness.now()));

            // Republishing an unchanged target must not restart the running calculation.
            harness.step();
            assert_eq!(harness.windows.frame(id), midpoint);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            {
                let control = &harness.compositor.controls[&id];
                assert_eq!(control.placement_attempts, 1);
                assert_eq!(control.pending_evaluation, Some(AREA));
            }

            let clamped = PixelRect::new(AREA.x().value(), AREA.y().value(), 900, 700);
            harness.advance(Duration::from_millis(210));
            harness.windows.move_externally(id, clamped);
            harness.notification(settled(id, clamped, harness.now()));
            assert_eq!(harness.compositor.controls[&id].pending_evaluation, None);
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn animated_final_placement_retries_exact_target_without_spending_budget_on_intermediates() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.windows.accept_placement(id, false);
            harness.windows.take_submissions();

            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.compositor.controls[&id].placement_attempts, 0);

            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.compositor.controls[&id].placement_attempts, 1);
            assert_eq!(harness.windows.last_placement_target(id), Some(AREA));

            for expected_attempts in 2..=6 {
                harness.advance(Duration::from_millis(210));
                harness.notification(settled(id, INITIAL, harness.now()));
                harness.clock();
                assert_eq!(
                    harness.compositor.controls[&id].placement_attempts,
                    expected_attempts
                );
                assert_eq!(harness.windows.last_placement_target(id), Some(AREA));
            }

            harness.windows.take_submissions();
            harness.advance(Duration::from_millis(210));
            harness.notification(settled(id, INITIAL, harness.now()));
            harness.clock();
            assert_eq!(harness.compositor.controls[&id].placement_attempts, 6);
            assert!(harness.windows.take_submissions().is_empty());
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn changed_target_retargets_from_the_current_calculated_frame() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let first_midpoint = harness.windows.frame(id);

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 4, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            assert_eq!(harness.windows.frame(id), first_midpoint);
            let target = PixelRect::new(4, 24, 1192, 772);

            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), PixelRect::new(5, 25, 300, 200));

            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), target);

            // A later destination starts from the last submitted final frame, not the stale
            // accepted frame that preceded both animations.
            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 8, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), PixelRect::new(8, 28, 1192, 772));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn movement_blocked_destination_resumes_from_the_shown_frame() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(210));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), INITIAL);

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.clock();
            assert_eq!(harness.windows.frame(id), INITIAL);
            harness.advance(Duration::from_millis(180));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn logical_minimization_stops_running_intermediates() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let midpoint = harness.windows.frame(id);

            harness.advance(Duration::from_millis(210));
            harness.windows.minimize_externally(id);
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id,
                    pid: PROCESS_ID,
                    rect: Some(midpoint),
                    minimized: Some(true),
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: harness.now(),
                },
            ));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);

            harness.advance(Duration::from_millis(180));
            harness.clock();
            assert_eq!(harness.windows.frame(id), midpoint);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn logical_minimization_discards_a_pending_workspace_exit() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.windows.take_submissions();

            harness.advance(Duration::from_millis(210));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.handle().handle_action(workspace("other"));
            harness.step();
            assert_eq!(
                harness.compositor.controls[&id]
                    .animation
                    .pending_visibility,
                Some(crate::platform::animation::VisibilityTransition::Workspace)
            );
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 0);

            harness.windows.minimize_externally(id);
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id,
                    pid: PROCESS_ID,
                    rect: Some(AREA),
                    minimized: Some(true),
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: harness.now(),
                },
            ));
            harness.step();

            let control = &harness.compositor.controls[&id];
            assert!(harness.latest.windows[&id].minimized);
            assert_eq!(control.placement_target, None);
            assert_eq!(control.animation.pending_visibility, None);
            assert!(!control.animation.requested);
            assert!(control.animation.animation.is_none());
            assert_eq!(control.hide_attempts, 0);
            let frame_before_exit = harness.windows.frame(id);
            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.windows.take_submissions();
            for _ in 0..=2 {
                harness.advance(Duration::from_millis(90));
                harness.clock();
            }
            assert!(harness.windows.take_submissions().is_empty());
            assert_eq!(harness.windows.frame(id), frame_before_exit);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn disabling_running_animation_submits_exact_destination() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_ne!(harness.windows.frame(id), AREA);

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = false, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            assert_eq!(harness.windows.frame(id), AREA);

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            assert_eq!(harness.windows.frame(id), AREA);

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 4, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.advance(Duration::from_millis(30));
            harness.clock();
            assert_eq!(harness.windows.frame(id), PixelRect::new(2, 22, 1200, 780));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn prompt_movement_observation_does_not_block_workspace_navigation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for evidence in [
                (
                    Some(PixelRect::new(0, 0, 1200, 800)),
                    Some(false),
                    Some(false),
                ),
                (Some(INITIAL), None, Some(false)),
                (None, Some(false), Some(false)),
                (Some(INITIAL), Some(false), Some(false)),
                (Some(INITIAL), Some(false), Some(true)),
            ] {
                let (mut harness, id) = tiled_harness().await;
                harness.advance(Duration::from_millis(500));
                harness.notification(WindowNotification::Focus {
                    id,
                    minimized: false,
                });
                harness.step();
                assert_eq!(harness.latest.selected_window, Some(id));
                harness.advance(Duration::from_millis(210));
                harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
                harness.notification(WindowNotification::ImmediateMovementObserved(
                    MovementObservation {
                        id,
                        pid: PROCESS_ID,
                        rect: evidence.0,
                        minimized: evidence.1,
                        native_fullscreen: evidence.2,
                        corner_radius: None,
                        read_started_at: harness.now(),
                    },
                ));
                harness.handle().handle_action(workspace("other"));
                harness.step();
                assert!(harness.latest.workspaces.iter().any(|workspace| {
                    workspace.id == harness.latest.focused_workspace && workspace.name == "other"
                }));
                harness.handle().handle_action(workspace("0"));
                harness.step();
                assert_eq!(harness.latest.selected_window, Some(id));
                assert_eq!(
                    harness.latest.windows[&id].workspace,
                    Some(harness.latest.focused_workspace)
                );
                assert_eq!(harness.windows.frame(id), AREA);
                harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
                harness.clock();
                assert_eq!(harness.windows.frame(id), AREA);
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn prompt_movement_publishes_fullscreen_without_settlement() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.advance(Duration::from_millis(230));
            let fullscreen = PixelRect::new(0, 0, 1200, 800);
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id,
                    pid: PROCESS_ID,
                    rect: Some(fullscreen),
                    minimized: Some(false),
                    native_fullscreen: Some(true),
                    corner_radius: None,
                    read_started_at: harness.now(),
                },
            ));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Fullscreen
            );
            assert!(super::fullscreen_placement(&harness.latest, id).is_some());
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn prompt_movement_preserves_known_minimization_until_readable_restoration() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.advance(Duration::from_millis(230));
            harness.windows.minimize_externally(id);
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(immediate(id, INITIAL, harness.now()));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id,
                    pid: PROCESS_ID,
                    rect: Some(INITIAL),
                    minimized: Some(true),
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: harness.now(),
                },
            ));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);

            harness.advance(Duration::from_millis(230));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id,
                    pid: PROCESS_ID,
                    rect: Some(INITIAL),
                    minimized: None,
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: harness.now(),
                },
            ));
            harness.step();
            assert!(harness.latest.windows[&id].minimized);

            harness.advance(Duration::from_millis(230));
            harness.windows.unminimize(id).unwrap();
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(immediate(id, INITIAL, harness.now()));
            harness.step();
            assert!(!harness.latest.windows[&id].minimized);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn floating_movement_is_adopted_while_tiled_drag_waits_for_completion() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.advance(Duration::from_millis(500));
            harness.notification(WindowNotification::Focus {
                id,
                minimized: false,
            });
            harness.step();
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step();
            assert_eq!(harness.latest.windows[&id].display_mode, DisplayMode::Float);
            harness.advance(Duration::from_millis(210));

            let floating = PixelRect::new(140, 160, 420, 300);
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.windows.move_externally(id, floating);
            harness.notification(immediate(id, floating, harness.now()));
            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.clock();
            assert_eq!(harness.windows.frame(id), floating);

            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Tiling
            );
            harness.advance(Duration::from_millis(210));
            let dragged = PixelRect::new(30, 50, 800, 600);
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.windows.move_externally(id, dragged);
            harness.notification(settled(id, dragged, harness.now()));
            harness.clock();
            assert_eq!(harness.windows.frame(id), dragged);
            harness.step();
            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.advance(Duration::from_millis(210));
            harness.notification(settled(id, dragged, harness.now()));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_fullscreen_exit_requires_confirmed_geometry_and_preserves_parking() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let read_started_at = harness.now();
            let notification = |fullscreen: Option<bool>, geometry: bool| {
                WindowNotification::NativeFullscreen(NativeFullscreenObservation {
                    id,
                    pid: PROCESS_ID,
                    is_native_fullscreen: fullscreen,
                    read_started_at,
                    position: geometry.then_some((
                        FractionalCoordinate::new(INITIAL.x().value() as f64),
                        FractionalCoordinate::new(INITIAL.y().value() as f64),
                    )),
                    size: geometry.then_some((
                        FractionalLength::new(INITIAL.width().value() as f64),
                        FractionalLength::new(INITIAL.height().value() as f64),
                    )),
                })
            };

            harness.notification(notification(Some(true), false));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Fullscreen
            );

            harness.handle().handle_action(workspace("other"));
            harness.step();
            assert_eq!(
                harness.windows.frame(id).x().value(),
                AREA.right().value() - 1
            );
            assert!(!harness.windows.minimized(id));
            harness.handle().handle_action(workspace("0"));
            harness.step();

            for incomplete in [notification(None, true), notification(Some(false), false)] {
                harness.notification(incomplete);
                harness.step();
                assert_eq!(
                    harness.latest.windows[&id].display_mode,
                    DisplayMode::Fullscreen
                );
            }

            harness.windows.move_externally(id, INITIAL);
            harness.notification(notification(Some(false), true));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Tiling
            );
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}
