use std::time::Duration;

use dome_core::{DisplayMode, FractionalCoordinate, FractionalLength, PixelRect};
use tokio::time::Instant;

use super::correction::{settled, tiled_harness};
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
                    trace: dome_core::core_handle::FocusTrace::new("movement", None),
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
                Some(DisplayMode::Fullscreen)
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
                trace: dome_core::core_handle::FocusTrace::new("movement", None),
            });
            harness.step();
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(DisplayMode::Float)
            );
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
                Some(DisplayMode::Tiling)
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
                WindowNotification::NativeFullscreen(NativeFullscreenObservation::new(
                    id,
                    PROCESS_ID,
                    fullscreen,
                    read_started_at,
                    geometry.then_some((
                        FractionalCoordinate::new(INITIAL.x().value() as f64),
                        FractionalCoordinate::new(INITIAL.y().value() as f64),
                    )),
                    geometry.then_some((
                        FractionalLength::new(INITIAL.width().value() as f64),
                        FractionalLength::new(INITIAL.height().value() as f64),
                    )),
                ))
            };

            harness.notification(notification(Some(true), false));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(DisplayMode::Fullscreen)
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
                    Some(DisplayMode::Fullscreen)
                );
            }

            harness.windows.move_externally(id, INITIAL);
            harness.notification(notification(Some(false), true));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(DisplayMode::Tiling)
            );
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}
