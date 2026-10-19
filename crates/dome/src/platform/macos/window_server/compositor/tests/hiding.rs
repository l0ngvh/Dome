use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{DomeUpdate, Logical, PixelRect, PublishedState, WindowHandle};
use futures::StreamExt;

use super::correction::{
    consume_presentations, inventory, settled, tiled_consumer, tiled_consumer_on,
};
use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, configured_core, native_window_server,
    observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::window_server::{
    NativeFullscreenObservation, NativeWindowServer, SimulatedWindowServer, SystemObservation,
    WindowNotification, observations::MovementObservation, reconcile::WindowChange,
};
use crate::platform::overlay_scene::OverlayScene;

fn hidden(mut state: PublishedState<Logical>) -> PublishedState<Logical> {
    state.selected_window = None;
    for workspace in &mut state.workspaces {
        workspace.layout.clear();
        workspace.selected_window = None;
    }
    state
}

fn minimized_state(
    mut state: PublishedState<Logical>,
    id: WindowHandle,
) -> PublishedState<Logical> {
    let window = state.windows.get_mut(&id).unwrap();
    window.minimized = true;
    window.workspace = None;
    if state.selected_window == Some(id) {
        state.selected_window = None;
    }
    for workspace in &mut state.workspaces {
        workspace.members.retain(|window| *window != id);
        workspace.layout.retain(|(window, _)| *window != id);
        if workspace.selected_window == Some(id) {
            workspace.selected_window = None;
        }
    }
    state
}

fn immediate(
    id: WindowHandle,
    rectangle: Option<PixelRect<Logical>>,
    minimized: Option<bool>,
) -> WindowNotification {
    WindowNotification::ImmediateMovementObserved(MovementObservation {
        id,
        pid: PROCESS_ID,
        rect: rectangle,
        minimized,
        native_fullscreen: Some(false),
        corner_radius: None,
        read_started_at: Instant::now(),
    })
}

async fn minimizing_consumer() -> (
    CompositorConsumer,
    SimulatedWindowServer,
    WindowHandle,
    PublishedState<Logical>,
    tokio::sync::mpsc::UnboundedReceiver<WindowNotification>,
) {
    let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
    let visible = consumer.compositor.logical.clone().unwrap();
    consumer.compositor.receive_update(DomeUpdate {
        state: hidden(visible.clone()),
        commands: vec![],
    });
    consumer.compositor.submit_eligible_geometry(Instant::now());
    for _ in 2..=4 {
        tokio::time::sleep(Duration::from_millis(210)).await;
        windows.move_externally(id, INITIAL);
        consumer
            .compositor
            .reconcile(settled(id, INITIAL), Instant::now());
        consumer.compositor.submit_eligible_geometry(Instant::now());
    }
    assert!(windows.minimized(id));
    (consumer, windows, id, visible, _notifications)
}

#[tokio::test(flavor = "current_thread")]
async fn movement_observed_reports_minimization_without_native_flag_guard() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.minimize_externally(id);
            let changes = consumer
                .compositor
                .reconcile(immediate(id, None, Some(true)), Instant::now());
            assert!(
                changes.iter().any(
                    |change| matches!(change, WindowChange::Minimized(window) if *window == id)
                )
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn settled_movement_reports_minimization() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.minimize_externally(id);
            let mut observation = observed_window(id, AREA);
            observation.minimized = Some(true);
            let changes = consumer.compositor.reconcile(
                WindowNotification::PostMovementGeometryObserved {
                    app: inventory(observation),
                },
                Instant::now(),
            );
            assert!(
                changes.iter().any(
                    |change| matches!(change, WindowChange::Minimized(window) if *window == id)
                )
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn all_windows_inventory_reports_minimization_and_restoration() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.minimize_externally(id);
            let mut observation = observed_window(id, AREA);
            observation.minimized = Some(true);
            let changes = consumer.compositor.reconcile(
                WindowNotification::AllWindows(SystemObservation {
                    apps: vec![inventory(observation)],
                    terminated_pids: vec![],
                    hidden_pids: vec![],
                }),
                Instant::now(),
            );
            assert!(
                changes.iter().any(
                    |change| matches!(change, WindowChange::Minimized(window) if *window == id)
                )
            );
            let minimized = minimized_state(consumer.compositor.logical.clone().unwrap(), id);
            consumer.compositor.receive_update(DomeUpdate {
                state: minimized,
                commands: vec![],
            });
            windows.unminimize(id).unwrap();
            let changes = consumer.compositor.reconcile(
                WindowNotification::AllWindows(SystemObservation {
                    apps: vec![inventory(observed_window(id, AREA))],
                    terminated_pids: vec![],
                    hidden_pids: vec![],
                }),
                Instant::now(),
            );
            assert!(
                changes.iter().any(
                    |change| matches!(change, WindowChange::Restored(window) if *window == id)
                )
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppressed_inventory_causes_no_logical_transition() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            windows.minimize_externally(id);
            let mut observation = observed_window(id, AREA);
            observation.minimized = Some(true);
            let changes = consumer.compositor.reconcile(
                WindowNotification::AppWindows(inventory(observation.clone())),
                Instant::now(),
            );
            assert!(!changes.iter().any(|change| matches!(
                change,
                WindowChange::Minimized(_) | WindowChange::Restored(_)
            )));
            tokio::time::sleep(Duration::from_millis(210)).await;
            let changes = consumer.compositor.reconcile(
                WindowNotification::AppWindows(inventory(observation)),
                Instant::now(),
            );
            assert!(
                changes.iter().any(
                    |change| matches!(change, WindowChange::Minimized(window) if *window == id)
                )
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn logically_minimized_unknown_evidence_does_not_restore() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            let minimized = minimized_state(consumer.compositor.logical.clone().unwrap(), id);
            consumer.compositor.receive_update(DomeUpdate {
                state: minimized,
                commands: vec![],
            });
            tokio::time::sleep(Duration::from_millis(210)).await;
            for input in [
                immediate(id, Some(INITIAL), None),
                immediate(id, None, Some(false)),
            ] {
                let changes = consumer.compositor.reconcile(input, Instant::now());
                assert!(
                    !changes
                        .iter()
                        .any(|change| matches!(change, WindowChange::Restored(_)))
                );
            }
            windows.move_externally(id, INITIAL);
            let changes = consumer.compositor.reconcile(
                WindowNotification::AppWindows(inventory(observed_window(id, INITIAL))),
                Instant::now(),
            );
            assert!(
                changes.iter().any(
                    |change| matches!(change, WindowChange::Restored(window) if *window == id)
                )
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn fullscreen_notification_for_logically_minimized_window_does_not_restore() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, _, id, _notifications) = tiled_consumer().await;
            let minimized = minimized_state(consumer.compositor.logical.clone().unwrap(), id);
            consumer.compositor.receive_update(DomeUpdate {
                state: minimized,
                commands: vec![],
            });
            tokio::time::sleep(Duration::from_millis(210)).await;
            let changes = consumer.compositor.reconcile(
                WindowNotification::NativeFullscreen(NativeFullscreenObservation::new(
                    id,
                    PROCESS_ID,
                    Some(true),
                    None,
                    None,
                )),
                Instant::now(),
            );
            assert!(!changes.iter().any(|change| matches!(
                change,
                WindowChange::Restored(_) | WindowChange::EnteredNativeFullscreen { .. }
            )));
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hiding_escalates_from_offscreen_to_minimize() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            consumer.compositor.receive_update(DomeUpdate {
                state: hidden(consumer.compositor.logical.clone().unwrap()),
                commands: vec![],
            });
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), PixelRect::new(1199, 799, 1200, 780));
            assert!(!windows.minimized(id));
            for attempt in 2..=7 {
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.unminimize(id).unwrap();
                windows.move_externally(id, INITIAL);
                consumer
                    .compositor
                    .reconcile(settled(id, INITIAL), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                if attempt <= 3 {
                    assert_eq!(windows.frame(id), PixelRect::new(1199, 799, 300, 200));
                    assert!(!windows.minimized(id));
                } else {
                    assert_eq!(windows.frame(id), INITIAL);
                    assert_eq!(windows.minimized(id), attempt <= 6);
                }
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn show_then_hide_resets_budget_preserves_strategy() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            let visible = consumer.compositor.logical.clone().unwrap();
            for cycle in 0..2 {
                consumer.compositor.receive_update(DomeUpdate {
                    state: hidden(visible.clone()),
                    commands: vec![],
                });
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.minimized(id), cycle == 1);
                for attempt in 2..=7 {
                    tokio::time::sleep(Duration::from_millis(210)).await;
                    windows.unminimize(id).unwrap();
                    windows.move_externally(id, INITIAL);
                    consumer
                        .compositor
                        .reconcile(settled(id, INITIAL), Instant::now());
                    consumer.compositor.submit_eligible_geometry(Instant::now());
                    assert_eq!(
                        windows.minimized(id),
                        (cycle == 1 || attempt >= 4) && attempt <= 6
                    );
                    if cycle == 0 && attempt <= 3 {
                        assert_eq!(windows.frame(id).x().value(), 1199);
                    } else {
                        assert_eq!(windows.frame(id), INITIAL);
                    }
                }
                windows.minimize_externally(id);
                consumer.compositor.receive_update(DomeUpdate {
                    state: visible.clone(),
                    commands: vec![],
                });
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert!(!windows.minimized(id));
                assert_eq!(windows.frame(id), AREA);
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn repeated_hidden_publications_do_not_reset_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            let state = hidden(consumer.compositor.logical.clone().unwrap());
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            for _ in 2..=6 {
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.unminimize(id).unwrap();
                windows.move_externally(id, INITIAL);
                consumer
                    .compositor
                    .reconcile(settled(id, INITIAL), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
            }
            for urgent in [true, false] {
                let mut publication = state.clone();
                publication.windows.get_mut(&id).unwrap().urgent = urgent;
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state: publication,
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
            }
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.unminimize(id).unwrap();
            windows.move_externally(id, INITIAL);
            consumer
                .compositor
                .reconcile(settled(id, INITIAL), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), INITIAL);
            assert!(!windows.minimized(id));
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn successful_hiding_submission_starts_suppression() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for route in 0..3 {
                let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
                tokio::time::sleep(Duration::from_millis(210)).await;
                let mut scene = OverlayScene::new();
                consume_presentations(&mut consumer, &mut scene);
                let accepted = scene.native_appearance(&id).unwrap().actual_frame;
                let mismatch = PixelRect::new(90, 110, 1200, 780);
                assert_ne!(accepted, mismatch);
                consumer.compositor.receive_update(DomeUpdate {
                    state: hidden(consumer.compositor.logical.clone().unwrap()),
                    commands: vec![],
                });
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(id), PixelRect::new(1199, 799, 1200, 780));
                windows.move_externally(id, mismatch);
                for eligible in [false, true] {
                    if eligible {
                        tokio::time::sleep(Duration::from_millis(210)).await;
                    }
                    let input = match route {
                        0 => immediate(id, Some(mismatch), Some(false)),
                        1 => settled(id, mismatch),
                        _ => {
                            WindowNotification::AppWindows(inventory(observed_window(id, mismatch)))
                        }
                    };
                    consumer.compositor.reconcile(input, Instant::now());
                    consumer.compositor.submit_eligible_geometry(Instant::now());
                    consume_presentations(&mut consumer, &mut scene);
                    assert_eq!(
                        windows.frame(id),
                        if eligible {
                            PixelRect::new(1199, 799, 1200, 780)
                        } else {
                            mismatch
                        }
                    );
                    assert_eq!(
                        scene.native_appearance(&id).unwrap().actual_frame,
                        if eligible { mismatch } else { accepted }
                    );
                    assert!(!windows.minimized(id));
                }
                consumer.stop_core().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn accepted_ineffective_offscreen_hides_escalate_to_minimization() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            windows.accept_placement(id, false);
            consumer.compositor.receive_update(DomeUpdate {
                state: hidden(consumer.compositor.logical.clone().unwrap()),
                commands: vec![],
            });
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), AREA);
            assert!(!windows.minimized(id));
            for attempt in 2..=4 {
                tokio::time::sleep(Duration::from_millis(210)).await;
                consumer
                    .compositor
                    .reconcile(settled(id, AREA), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(id), AREA);
                assert_eq!(windows.minimized(id), attempt == 4);
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn accepted_ineffective_minimization_consumes_hide_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for ineffective in [5, 6] {
                let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
                windows.accept_placement(id, false);
                windows.accept_minimization(id, false);
                consumer.compositor.receive_update(DomeUpdate {
                    state: hidden(consumer.compositor.logical.clone().unwrap()),
                    commands: vec![],
                });
                consumer.compositor.submit_eligible_geometry(Instant::now());
                for _ in 2..=ineffective {
                    tokio::time::sleep(Duration::from_millis(210)).await;
                    consumer
                        .compositor
                        .reconcile(settled(id, AREA), Instant::now());
                    consumer.compositor.submit_eligible_geometry(Instant::now());
                    assert_eq!(windows.frame(id), AREA);
                    assert!(!windows.minimized(id));
                }
                windows.accept_minimization(id, true);
                tokio::time::sleep(Duration::from_millis(210)).await;
                consumer
                    .compositor
                    .reconcile(settled(id, AREA), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(id), AREA);
                assert_eq!(windows.minimized(id), ineffective == 5);
                consumer.stop_core().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn rejected_hiding_remains_retryable_without_escalation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            windows.accept_commands(id, false);
            consumer.compositor.receive_update(DomeUpdate {
                state: hidden(consumer.compositor.logical.clone().unwrap()),
                commands: vec![],
            });
            consumer.compositor.submit_eligible_geometry(Instant::now());
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_millis(210)).await;
                consumer
                    .compositor
                    .reconcile(settled(id, AREA), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(id), AREA);
                assert!(!windows.minimized(id));
            }
            windows.accept_commands(id, true);
            consumer
                .compositor
                .reconcile(settled(id, AREA), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), PixelRect::new(1199, 799, 1200, 780));
            assert!(!windows.minimized(id));
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_minimization_under_hidden_target_is_hiding_success() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _, _notifications) = minimizing_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            assert!(windows.minimized(id));
            let changes = consumer
                .compositor
                .reconcile(immediate(id, None, Some(true)), Instant::now());
            assert!(!changes.iter().any(|change| matches!(
                change,
                WindowChange::Minimized(_) | WindowChange::Restored(_)
            )));
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn visible_non_minimized_evidence_restores_logically_minimized_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            let minimized = minimized_state(consumer.compositor.logical.clone().unwrap(), id);
            consumer.compositor.receive_update(DomeUpdate {
                state: minimized,
                commands: vec![],
            });
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(id, INITIAL);
            let changes = consumer
                .compositor
                .reconcile(settled(id, INITIAL), Instant::now());
            assert!(
                changes.iter().any(
                    |change| matches!(change, WindowChange::Restored(window) if *window == id)
                )
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn superseded_read_rejected_after_destination_change() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            let visible = consumer.compositor.logical.clone().unwrap();
            consumer.compositor.receive_update(DomeUpdate {
                state: hidden(visible.clone()),
                commands: vec![],
            });
            consumer.compositor.submit_eligible_geometry(Instant::now());
            let mismatch = PixelRect::new(90, 110, 1200, 780);
            let stale = inventory(observed_window(id, mismatch));
            consumer.compositor.receive_update(DomeUpdate {
                state: visible,
                commands: vec![],
            });
            consumer.compositor.submit_eligible_geometry(Instant::now());
            let mut scene = OverlayScene::new();
            consume_presentations(&mut consumer, &mut scene);
            let accepted = scene.native_appearance(&id).unwrap().actual_frame;
            assert_ne!(accepted, mismatch);
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(id, mismatch);
            consumer
                .compositor
                .reconcile(WindowNotification::AppWindows(stale), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            consume_presentations(&mut consumer, &mut scene);
            assert_eq!(windows.frame(id), mismatch);
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, accepted);
            consumer.compositor.reconcile(
                WindowNotification::AppWindows(inventory(observed_window(id, mismatch))),
                Instant::now(),
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            consume_presentations(&mut consumer, &mut scene);
            assert_eq!(windows.frame(id), AREA);
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, mismatch);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn absent_inventory_and_missing_geometry_cause_no_submission() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            let mut scene = OverlayScene::new();
            consume_presentations(&mut consumer, &mut scene);
            let accepted = scene.native_appearance(&id).unwrap().actual_frame;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.take_submissions();
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert!(windows.take_submissions().is_empty());
            for minimized in [None, Some(false)] {
                consumer
                    .compositor
                    .reconcile(immediate(id, None, minimized), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                consume_presentations(&mut consumer, &mut scene);
                assert!(windows.take_submissions().is_empty());
                assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, accepted);
            }
            let mismatch = PixelRect::new(10, 40, 1200, 780);
            windows.move_externally(id, mismatch);
            consumer
                .compositor
                .reconcile(settled(id, mismatch), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), AREA);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn adjusted_parking_uses_all_display_intersections() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for (y, width, height, second) in [
                (981, 800, 632, false),
                (950, 800, 632, false),
                (941, 1504, 942, false),
                (950, 800, 632, true),
            ] {
                let mut primary = primary_monitor();
                primary.bounds = PixelRect::new(0, 0, 1512, 982).to_dimension();
                primary.work_area = PixelRect::new(0, 32, 1512, 950);
                let mut monitors = vec![primary.clone()];
                if second {
                    let mut secondary = primary;
                    secondary.handle = dome_core::MonitorHandle::new(20);
                    secondary.cg_display_id = Some(20);
                    secondary.device_name = "Secondary".into();
                    secondary.bounds = PixelRect::new(1512, 0, 1512, 982).to_dimension();
                    secondary.work_area = PixelRect::new(1512, 32, 1512, 950);
                    monitors.push(secondary);
                }
                let (mut consumer, windows, id, _notifications) = tiled_consumer_on(monitors).await;
                let visible = consumer.compositor.logical.clone().unwrap();
                let destination = windows.frame(id);
                consumer.compositor.receive_update(DomeUpdate {
                    state: hidden(visible.clone()),
                    commands: vec![],
                });
                consumer.compositor.submit_eligible_geometry(Instant::now());
                let expected_x = if second { 3023 } else { 1511 };
                assert_eq!(
                    (windows.frame(id).x().value(), windows.frame(id).y().value()),
                    (expected_x, 981)
                );
                let adjusted = PixelRect::new(1511, y, width, height);
                windows.move_externally(id, adjusted);
                tokio::time::sleep(Duration::from_millis(210)).await;
                consumer.compositor.reconcile(
                    WindowNotification::AppWindows(inventory(observed_window(id, adjusted))),
                    Instant::now(),
                );
                consumer.compositor.submit_eligible_geometry(Instant::now());
                if second {
                    assert_eq!(windows.frame(id), PixelRect::new(3023, 981, width, height));
                } else {
                    assert_eq!(windows.frame(id), adjusted);
                }
                assert!(!windows.minimized(id));
                consumer.compositor.receive_update(DomeUpdate {
                    state: visible,
                    commands: vec![],
                });
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(id), destination);
                assert!(!windows.minimized(id));
                consumer.stop_core().await;
            }
        })
        .await;
}

fn hidden_window() -> WindowHandle {
    WindowHandle::new(41)
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

async fn receive_output(coordination: &mut CoreCompositor, scene: &mut OverlayScene<Logical>) {
    tokio::select! {
        update = coordination.publications.next() => scene.replace_logical_state(update.unwrap().state),
        command = coordination.presentations.recv() => {
            if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
        }
        _ = tokio::time::sleep(Duration::from_millis(5)) => {}
    }
}

async fn hiding_core() -> (
    CoreCompositor,
    Rc<NativeWindowServer>,
    SimulatedWindowServer,
    OverlayScene<Logical>,
    PixelRect<Logical>,
) {
    let windows = SimulatedWindowServer::new(&[(hidden_window(), INITIAL)]);
    let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
    let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
    let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    server.acquire_window(
        observed_window(hidden_window(), INITIAL),
        Rc::new(windows.clone()),
    );
    let mut scene = OverlayScene::new();
    let destination = loop {
        receive_output(&mut coordination, &mut scene).await;
        if let Some(state) = scene.logical()
            && let Some(rectangle) = state
                .workspaces
                .iter()
                .flat_map(|workspace| &workspace.layout)
                .find_map(|(id, entry)| match entry {
                    dome_core::WorkspaceEntry::Tiling { rectangle, .. }
                        if *id == hidden_window() =>
                    {
                        Some(*rectangle)
                    }
                    _ => None,
                })
            && windows.frame(hidden_window()) == rectangle
        {
            break rectangle;
        }
    };
    let original_workspace = scene.logical().unwrap().windows[&hidden_window()]
        .workspace
        .unwrap();
    coordination.core_handle.handle_action(workspace("B"));
    while scene.logical().unwrap().focused_workspace == original_workspace
        || windows.frame(hidden_window()).x().value() != 1199
    {
        receive_output(&mut coordination, &mut scene).await;
    }
    for attempt in 2..=4 {
        tokio::time::sleep(Duration::from_millis(210)).await;
        windows.move_externally(hidden_window(), INITIAL);
        server
            .state
            .borrow()
            .notifications
            .send(settled(hidden_window(), INITIAL))
            .unwrap();
        if attempt < 4 {
            while windows.frame(hidden_window()).x().value() != 1199 {
                receive_output(&mut coordination, &mut scene).await;
            }
        } else {
            while !windows.minimized(hidden_window()) {
                receive_output(&mut coordination, &mut scene).await;
            }
        }
    }
    tokio::time::sleep(Duration::from_millis(210)).await;
    let mut observation = observed_window(hidden_window(), windows.frame(hidden_window()));
    observation.minimized = Some(true);
    server
        .state
        .borrow()
        .notifications
        .send(WindowNotification::AppWindows(inventory(observation)))
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(50);
    while tokio::time::Instant::now() < deadline {
        receive_output(&mut coordination, &mut scene).await;
    }
    assert_eq!(
        scene.logical().unwrap().windows[&hidden_window()].workspace,
        Some(original_workspace)
    );
    assert!(!scene.logical().unwrap().windows[&hidden_window()].minimized);
    (coordination, server, windows, scene, destination)
}

#[tokio::test(flavor = "current_thread")]
async fn inventory_minimization_during_hiding_preserves_membership_then_return_restores() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(8), async {
                let (mut coordination, server, windows, mut scene, destination) =
                    hiding_core().await;
                let original = scene.logical().unwrap().windows[&hidden_window()]
                    .workspace
                    .unwrap();
                let name = scene
                    .logical()
                    .unwrap()
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == original)
                    .unwrap()
                    .name
                    .clone();
                coordination.core_handle.handle_action(workspace(&name));
                while scene.logical().unwrap().focused_workspace != original
                    || windows.minimized(hidden_window())
                    || windows.frame(hidden_window()) != destination
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                tokio::time::sleep(Duration::from_millis(210)).await;
                server
                    .state
                    .borrow()
                    .notifications
                    .send(settled(hidden_window(), destination))
                    .unwrap();
                let deadline = tokio::time::Instant::now() + Duration::from_millis(50);
                while tokio::time::Instant::now() < deadline {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert_eq!(
                    scene.logical().unwrap().windows[&hidden_window()].workspace,
                    Some(original)
                );
                assert!(!scene.logical().unwrap().windows[&hidden_window()].minimized);
                assert!(!windows.minimized(hidden_window()));
                assert_eq!(windows.frame(hidden_window()), destination);
                coordination.shutdown().await;

                let (mut consumer, windows, id, visible, _notifications) =
                    minimizing_consumer().await;
                tokio::time::sleep(Duration::from_millis(210)).await;
                let mut observation = observed_window(id, windows.frame(id));
                observation.minimized = Some(true);
                let changes = consumer.compositor.reconcile(
                    WindowNotification::AppWindows(inventory(observation)),
                    Instant::now(),
                );
                assert!(!changes.iter().any(|change| matches!(
                    change,
                    WindowChange::Minimized(_) | WindowChange::Restored(_)
                )));
                consumer.compositor.receive_update(DomeUpdate {
                    state: visible,
                    commands: vec![],
                });
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert!(!windows.minimized(id));
                assert_eq!(windows.frame(id), AREA);
                tokio::time::sleep(Duration::from_millis(210)).await;
                let changes = consumer
                    .compositor
                    .reconcile(settled(id, AREA), Instant::now());
                assert!(
                    !changes
                        .iter()
                        .any(|change| matches!(change, WindowChange::Restored(_)))
                );
                consumer.stop_core().await;
            })
            .await
            .expect("hiding restoration coordination timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn genuine_minimize_after_hiding_cycle_reports_logical_minimization() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(8), async {
                let (mut coordination, server, windows, mut scene, destination) =
                    hiding_core().await;
                let original = scene.logical().unwrap().windows[&hidden_window()]
                    .workspace
                    .unwrap();
                let name = scene
                    .logical()
                    .unwrap()
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == original)
                    .unwrap()
                    .name
                    .clone();
                coordination.core_handle.handle_action(workspace(&name));
                while scene.logical().unwrap().focused_workspace != original
                    || windows.minimized(hidden_window())
                    || windows.frame(hidden_window()) != destination
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert!(!windows.minimized(hidden_window()));
                tokio::time::sleep(Duration::from_millis(210)).await;
                server
                    .state
                    .borrow()
                    .notifications
                    .send(settled(hidden_window(), destination))
                    .unwrap();
                while !scene
                    .native_appearance(&hidden_window())
                    .is_some_and(|appearance| appearance.actual_frame == destination)
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                windows.minimize_externally(hidden_window());
                let mut observation = observed_window(hidden_window(), destination);
                observation.minimized = Some(true);
                server
                    .state
                    .borrow()
                    .notifications
                    .send(WindowNotification::AppWindows(inventory(observation)))
                    .unwrap();
                while !scene.logical().unwrap().windows[&hidden_window()].minimized {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert_eq!(
                    scene.logical().unwrap().windows[&hidden_window()].workspace,
                    None
                );
                assert!(
                    !scene
                        .logical()
                        .unwrap()
                        .workspaces
                        .iter()
                        .any(|workspace| workspace.members.contains(&hidden_window()))
                );
                coordination.shutdown().await;
            })
            .await
            .expect("genuine minimization after hiding timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn genuine_minimize_then_restore_to_different_workspace() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(8), async {
                let windows = SimulatedWindowServer::new(&[(hidden_window(), INITIAL)]);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
                let mut coordination =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(
                    observed_window(hidden_window(), INITIAL),
                    Rc::new(windows.clone()),
                );
                let mut scene = OverlayScene::new();
                while !scene
                    .logical()
                    .is_some_and(|state| state.windows.contains_key(&hidden_window()))
                    || windows.frame(hidden_window()) == INITIAL
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                let original = scene.logical().unwrap().windows[&hidden_window()]
                    .workspace
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.minimize_externally(hidden_window());
                let mut observation =
                    observed_window(hidden_window(), windows.frame(hidden_window()));
                observation.minimized = Some(true);
                server
                    .state
                    .borrow()
                    .notifications
                    .send(WindowNotification::AppWindows(inventory(observation)))
                    .unwrap();
                while !scene.logical().unwrap().windows[&hidden_window()].minimized {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert_eq!(
                    scene.logical().unwrap().windows[&hidden_window()].workspace,
                    None
                );
                coordination.core_handle.handle_action(workspace("B"));
                while !scene.logical().unwrap().workspaces.iter().any(|workspace| {
                    workspace.name == "B"
                        && workspace.id == scene.logical().unwrap().focused_workspace
                }) {
                    receive_output(&mut coordination, &mut scene).await;
                }
                let destination_workspace = scene.logical().unwrap().focused_workspace;
                assert_ne!(destination_workspace, original);
                windows.unminimize(hidden_window()).unwrap();
                windows.move_externally(hidden_window(), INITIAL);
                server
                    .state
                    .borrow()
                    .notifications
                    .send(WindowNotification::AppWindows(inventory(observed_window(
                        hidden_window(),
                        INITIAL,
                    ))))
                    .unwrap();
                while scene.logical().unwrap().windows[&hidden_window()].minimized {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert_eq!(
                    scene.logical().unwrap().windows[&hidden_window()].workspace,
                    Some(destination_workspace)
                );
                assert!(
                    scene
                        .logical()
                        .unwrap()
                        .workspaces
                        .iter()
                        .any(|workspace| workspace.id == destination_workspace
                            && workspace.members.contains(&hidden_window()))
                );
                coordination.shutdown().await;
            })
            .await
            .expect("restoration to workspace B timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn reappearance_after_accepted_hiding_permits_correction_when_unselected() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(8), async {
                let (mut coordination, server, windows, mut scene, _) = hiding_core().await;
                let original = scene.logical().unwrap().windows[&hidden_window()]
                    .workspace
                    .unwrap();
                assert_ne!(
                    scene.logical().unwrap().selected_window,
                    Some(hidden_window())
                );
                server
                    .state
                    .borrow()
                    .notifications
                    .send(immediate(hidden_window(), None, Some(true)))
                    .unwrap();
                let deadline = tokio::time::Instant::now() + Duration::from_millis(50);
                while tokio::time::Instant::now() < deadline {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert_eq!(
                    scene.logical().unwrap().windows[&hidden_window()].workspace,
                    Some(original)
                );
                assert!(!scene.logical().unwrap().windows[&hidden_window()].minimized);
                windows.unminimize(hidden_window()).unwrap();
                windows.move_externally(hidden_window(), INITIAL);
                server
                    .state
                    .borrow()
                    .notifications
                    .send(settled(hidden_window(), INITIAL))
                    .unwrap();
                while !windows.minimized(hidden_window()) {
                    receive_output(&mut coordination, &mut scene).await;
                }
                let deadline = tokio::time::Instant::now() + Duration::from_millis(50);
                while tokio::time::Instant::now() < deadline {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert_eq!(
                    scene.logical().unwrap().windows[&hidden_window()].workspace,
                    Some(original)
                );
                assert!(!scene.logical().unwrap().windows[&hidden_window()].minimized);
                assert_ne!(
                    scene.logical().unwrap().selected_window,
                    Some(hidden_window())
                );
                coordination.shutdown().await;

                let (mut consumer, windows, id, _, _notifications) = minimizing_consumer().await;
                tokio::time::sleep(Duration::from_millis(210)).await;
                let changes = consumer
                    .compositor
                    .reconcile(immediate(id, None, Some(true)), Instant::now());
                assert!(!changes.iter().any(|change| matches!(
                    change,
                    WindowChange::Minimized(_) | WindowChange::Restored(_)
                )));
                windows.unminimize(id).unwrap();
                windows.move_externally(id, INITIAL);
                assert_ne!(
                    consumer
                        .compositor
                        .logical
                        .as_ref()
                        .unwrap()
                        .selected_window,
                    Some(id)
                );
                let changes = consumer
                    .compositor
                    .reconcile(settled(id, INITIAL), Instant::now());
                assert!(
                    !changes
                        .iter()
                        .any(|change| matches!(change, WindowChange::Restored(_)))
                );
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert!(windows.minimized(id));
                consumer.stop_core().await;
            })
            .await
            .expect("hidden reappearance coordination timed out");
        })
        .await;
}
