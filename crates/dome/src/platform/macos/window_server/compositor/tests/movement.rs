use std::time::Duration;

use dome_core::{DisplayMode, FractionalCoordinate, FractionalLength, PixelRect, WorkspaceEntry};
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
) -> WindowNotification {
    WindowNotification::ImmediateMovementObserved(MovementObservation {
        id,
        pid: PROCESS_ID,
        rect: Some(rectangle),
        minimized: Some(false),
        native_fullscreen: Some(false),
        corner_radius: None,
        read_started_at: Instant::now(),
    })
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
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
                harness.core.advance(Duration::from_millis(500)).await;
                harness.notification(WindowNotification::Focus {
                    id,
                    minimized: false,
                    trace: dome_core::core_handle::FocusTrace::new("movement", None),
                });
                harness.step().await;
                assert_eq!(harness.latest.selected_window, Some(id));
                harness.core.advance(Duration::from_millis(210)).await;
                harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
                harness.notification(WindowNotification::ImmediateMovementObserved(
                    MovementObservation {
                        id,
                        pid: PROCESS_ID,
                        rect: evidence.0,
                        minimized: evidence.1,
                        native_fullscreen: evidence.2,
                        corner_radius: None,
                        read_started_at: Instant::now(),
                    },
                ));
                harness.handle().handle_action(workspace("other"));
                harness.step().await;
                assert!(harness.latest.workspaces.iter().any(|workspace| {
                    workspace.id == harness.latest.focused_workspace && workspace.name == "other"
                }));
                harness.handle().handle_action(workspace("0"));
                harness.step().await;
                assert_eq!(harness.latest.selected_window, Some(id));
                assert_eq!(
                    harness.latest.windows[&id].workspace,
                    Some(harness.latest.focused_workspace)
                );
                assert_eq!(harness.windows.frame(id), AREA);
                harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
                harness.clock();
                assert_eq!(harness.windows.frame(id), AREA);
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn prompt_movement_publishes_fullscreen_without_settlement() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.core.advance(Duration::from_millis(230)).await;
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
                    read_started_at: Instant::now(),
                },
            ));
            harness.step().await;
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Fullscreen
            );
            assert!(
                harness
                    .latest
                    .workspaces
                    .iter()
                    .flat_map(|workspace| &workspace.layout)
                    .any(|(window, entry)| *window == id
                        && matches!(entry, WorkspaceEntry::Fullscreen { .. }))
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn prompt_movement_preserves_known_minimization_until_readable_restoration() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.core.advance(Duration::from_millis(230)).await;
            harness.windows.minimize_externally(id);
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(immediate(id, INITIAL));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id,
                    pid: PROCESS_ID,
                    rect: Some(INITIAL),
                    minimized: Some(true),
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: Instant::now(),
                },
            ));
            harness.step().await;
            assert!(harness.latest.windows[&id].minimized);

            harness.core.advance(Duration::from_millis(230)).await;
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id,
                    pid: PROCESS_ID,
                    rect: Some(INITIAL),
                    minimized: None,
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: Instant::now(),
                },
            ));
            harness.step().await;
            assert!(harness.latest.windows[&id].minimized);

            harness.core.advance(Duration::from_millis(230)).await;
            harness.windows.unminimize(id).unwrap();
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.notification(immediate(id, INITIAL));
            harness.step().await;
            assert!(!harness.latest.windows[&id].minimized);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn floating_movement_is_adopted_while_tiled_drag_waits_for_completion() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            harness.core.advance(Duration::from_millis(500)).await;
            harness.notification(WindowNotification::Focus {
                id,
                minimized: false,
                trace: dome_core::core_handle::FocusTrace::new("movement", None),
            });
            harness.step().await;
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step().await;
            assert_eq!(harness.latest.windows[&id].display_mode, DisplayMode::Float);
            harness.core.advance(Duration::from_millis(210)).await;

            let floating = PixelRect::new(140, 160, 420, 300);
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.windows.move_externally(id, floating);
            harness.notification(immediate(id, floating));
            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.clock();
            assert_eq!(harness.windows.frame(id), floating);

            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step().await;
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Tiling
            );
            harness.core.advance(Duration::from_millis(210)).await;
            let dragged = PixelRect::new(30, 50, 800, 600);
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.windows.move_externally(id, dragged);
            harness.notification(settled(id, dragged));
            harness.clock();
            assert_eq!(harness.windows.frame(id), dragged);
            harness.step().await;
            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.core.advance(Duration::from_millis(210)).await;
            harness.notification(settled(id, dragged));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_fullscreen_exit_requires_confirmed_geometry_and_preserves_parking() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness().await;
            let notification = |fullscreen: Option<bool>, geometry: bool| {
                WindowNotification::NativeFullscreen(NativeFullscreenObservation::new(
                    id,
                    PROCESS_ID,
                    fullscreen,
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
            harness.step().await;
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Fullscreen
            );

            harness.handle().handle_action(workspace("other"));
            harness.step().await;
            assert_eq!(
                harness.windows.frame(id).x().value(),
                AREA.right().value() - 1
            );
            assert!(!harness.windows.minimized(id));
            harness.handle().handle_action(workspace("0"));
            harness.step().await;

            for incomplete in [notification(None, true), notification(Some(false), false)] {
                harness.notification(incomplete);
                harness.step().await;
                assert_eq!(
                    harness.latest.windows[&id].display_mode,
                    DisplayMode::Fullscreen
                );
            }

            harness.windows.move_externally(id, INITIAL);
            harness.notification(notification(Some(false), true));
            harness.step().await;
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                DisplayMode::Tiling
            );
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown().await;
        })
        .await;
}
