use std::time::Duration;

use dome_core::{PixelRect, Point, PublishedState, WindowHandle, WorkspaceEntry};

use super::correction::tiled_harness_with_animation;
use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget, MoveTarget, TabDirection, ToggleTarget};
use crate::platform::animation::{
    RectangleAnimation, RectangleProgress, TransitionDirection, bounded_transition_endpoint,
};
use crate::platform::macos::appkit::tests::ShellCommand;
use crate::platform::macos::overlays::scene::{NativeRepresentation, OverlayScene};
use crate::platform::macos::overlays::scene::{overlay_placements, workspaces_from_published};
use crate::platform::macos::window_server::{
    SimulatedWindowServer, WindowNotification, acquire_observed_window,
};

fn rectangle_is_inside<U>(rectangle: PixelRect<U>, bounds: PixelRect<U>) -> bool {
    rectangle.x() >= bounds.x()
        && rectangle.y() >= bounds.y()
        && rectangle.right() <= bounds.right()
        && rectangle.bottom() <= bounds.bottom()
}

fn center_is_inside<U>(rectangle: PixelRect<U>, bounds: PixelRect<U>) -> bool {
    let center_x = i64::from(rectangle.x().value()) + i64::from(rectangle.width().value()) / 2;
    let center_y = i64::from(rectangle.y().value()) + i64::from(rectangle.height().value()) / 2;
    (i64::from(bounds.x().value())..i64::from(bounds.right().value())).contains(&center_x)
        && (i64::from(bounds.y().value())..i64::from(bounds.bottom().value())).contains(&center_y)
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

/// A tile with room to slide to its workspace endpoint.
const SLIDING_TILE: PixelRect<dome_core::Logical> = PixelRect::new(100, 120, 1000, 580);
const SLIDING_TILE_ENDPOINT: PixelRect<dome_core::Logical> = PixelRect::new(199, 219, 1000, 580);

async fn sliding_tile_harness() -> (CompositorHarness, WindowHandle) {
    let (mut harness, id) = tiled_harness_with_animation(true).await;
    harness.effects.borrow_mut().files.insert(
        "compositor-config.lua".into(),
        "return { animation_enabled = true, border_size = 100, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
    );
    harness.handle().reload();
    harness.step();
    harness.advance(Duration::from_millis(180));
    harness.clock();
    assert_eq!(harness.windows.frame(id), SLIDING_TILE);
    (harness, id)
}

fn moved_to(
    frame: PixelRect<dome_core::Logical>,
    position: Point<dome_core::Logical>,
) -> PixelRect<dome_core::Logical> {
    PixelRect::from_pixels(position.x(), position.y(), frame.width(), frame.height())
}

fn focused_workspace(state: &PublishedState<dome_core::Logical>, name: &str) -> bool {
    workspaces_from_published(state)
        .iter()
        .any(|workspace| workspace.name == name && workspace.is_focused)
}

fn project(harness: &mut CompositorHarness, scene: &mut OverlayScene) {
    scene.apply_scene_update(
        crate::platform::scene::DesktopShellSceneUpdate::LogicalPublication(harness.latest.clone()),
    );
    for command in harness.take_presentations() {
        if let ShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_switch_parks_both_acquired_windows_and_return_restores_them() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for initial_frames in [vec![INITIAL, INITIAL], vec![INITIAL], vec![AREA]] {
                let starts_fullscreen = initial_frames == [AREA];
                let ids: Vec<_> = (41..)
                    .take(initial_frames.len())
                    .map(WindowHandle::new)
                    .collect();
                let expected_borders = if starts_fullscreen { 0 } else { ids.len() };
                let inputs: Vec<_> = ids.iter().copied().zip(initial_frames).collect();
                let windows = SimulatedWindowServer::new(&inputs);
                let mut harness = CompositorHarness::start(
                    "return { workspaces = { '1', '2' }, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;

                harness.handle().handle_action(workspace("1"));
                harness.step();
                assert!(focused_workspace(&harness.latest, "1"));

                for &id in &ids {
                    acquire_observed_window(&harness.server, &harness.windows, observed_window(id, harness.windows.frame(id)));
                }
                harness.deliver_notifications();
                harness.step();

                let mut scene = OverlayScene::new();
                project(&mut harness, &mut scene);
                for id in &ids {
                    if starts_fullscreen {
                        let (rectangle, _) = super::fullscreen_placement(&harness.latest, *id)
                            .expect("admitted window covers the monitor");
                        assert_eq!(harness.windows.frame(*id), rectangle);
                    } else {
                        let entry = harness
                            .latest
                            .monitors
                            .iter()
                            .flat_map(|monitor| super::tiled_windows(&monitor.layout))
                            .find(|(window, _)| window == id)
                            .map(|(_, entry)| entry)
                            .expect("admitted window in workspace layout");
                        let WorkspaceEntry::Tiling { rectangle, .. } = entry else {
                            panic!("unexpected layout entry: {entry:?}");
                        };
                        assert_eq!(harness.windows.frame(*id), *rectangle);
                    }
                    assert!(scene.native_appearance(id).is_some_and(|appearance| {
                        matches!(appearance.representation, NativeRepresentation::RealWindow)
                    }));
                }
                assert_eq!(
                    overlay_placements(&harness.latest, &scene).borders().len(),
                    expected_borders
                );
                let frames: Vec<_> = ids
                    .iter()
                    .map(|id| harness.windows.frame(*id))
                    .collect();

                harness.handle().handle_action(workspace("2"));
                harness.step();
                project(&mut harness, &mut scene);
                assert!(focused_workspace(&harness.latest, "2"));
                assert!(ids.iter().all(|id| {
                    harness.windows.frame(*id).x().value() == AREA.right().value() - 1
                }));
                assert!(overlay_placements(&harness.latest, &scene).borders().is_empty());
                assert!(ids.iter().all(|id| !harness.windows.minimized(*id)));

                harness.handle().handle_action(workspace("1"));
                harness.step();
                project(&mut harness, &mut scene);
                assert!(focused_workspace(&harness.latest, "1"));
                assert_eq!(
                    ids.iter()
                        .map(|id| harness.windows.frame(*id))
                        .collect::<Vec<_>>(),
                    frames
                );
                assert_eq!(
                    overlay_placements(&harness.latest, &scene).borders().len(),
                    expected_borders
                );
                assert!(ids.iter().all(|id| scene.native_appearance(id).is_some_and(
                    |appearance| matches!(
                        appearance.representation,
                        NativeRepresentation::RealWindow
                    )
                )));
                assert!(ids.iter().all(|id| !harness.windows.minimized(*id)));
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn parked_reveal_starts_at_the_bounded_endpoint_and_finishes_exactly() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = sliding_tile_harness().await;
            harness.handle().handle_action(workspace("other"));
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();
            let parked = harness.windows.frame(id);
            assert_ne!(parked, SLIDING_TILE);

            harness.handle().handle_action(workspace("0"));
            harness.step();
            let endpoint = harness.windows.frame(id);
            assert_eq!(
                endpoint,
                bounded_transition_endpoint(
                    SLIDING_TILE,
                    PixelRect::from_dimension(harness.latest.monitors[0].bounds),
                    TransitionDirection::Workspace {
                        toward_bottom_right: true,
                    },
                )
            );
            assert_ne!(endpoint, parked);
            harness.advance(Duration::from_millis(180));
            harness.clock();
            assert_eq!(harness.windows.frame(id), SLIDING_TILE);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hide_then_show_before_a_clock_keeps_the_visible_frame() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(180));
            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);

            harness.handle().handle_action(workspace("other"));
            let update = harness.core.step(harness.now());
            harness.latest = update.state;
            harness.handle().handle_action(workspace("0"));
            let update = harness.core.step(harness.now());
            harness.latest = update.state;

            harness.clock();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn vertical_scrolling_exit_and_return_follow_the_prior_full_geometry() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [
                dome_core::WindowHandle::new(41),
                dome_core::WindowHandle::new(42),
                dome_core::WindowHandle::new(43),
                dome_core::WindowHandle::new(44),
            ];
            let windows = super::SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness = super::CompositorHarness::start_with_animation(
                "return { border_size = 0, layout = 'scrolling', minimum_height = 400 }",
                vec![super::primary_monitor()],
                windows,
                true,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, super::observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' }, { title = 'Document 43' }, { title = 'Document 44' } } } } } } }");
            harness.advance(Duration::from_millis(180));
            harness.clock();

            for _ in 0..3 {
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Down,
                });
                harness.step();
                harness.advance(Duration::from_millis(180));
                harness.clock();
            }
            let hidden = ids
                .into_iter()
                .find_map(|id| {
                    super::tiled_windows(&harness.latest.monitors[0].layout)
                        .iter()
                        .find_map(|(window, entry)| match entry {
                            dome_core::WorkspaceEntry::Tiling {
                                rectangle,
                                visible_rectangle,
                                ..
                            } if *window == id && visible_rectangle.is_empty() => {
                                Some((id, *rectangle))
                            }
                            _ => None,
                        })
                })
                .expect("fully clipped tile");
            let exit_endpoint = harness.windows.last_placement_target(hidden.0).unwrap();
            assert_eq!(exit_endpoint.y().value(), 1);
            assert_eq!(exit_endpoint.x(), hidden.1.x());
            assert_eq!(exit_endpoint.width(), hidden.1.width());

            for _ in 0..3 {
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Up,
                });
                harness.step();
            }
            let target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    dome_core::WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if *window == hidden.0 && !visible_rectangle.is_empty() => Some(*rectangle),
                    _ => None,
                })
                .expect("returned tile");
            assert_eq!(harness.windows.frame(hidden.0), exit_endpoint);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let return_midpoint = harness.windows.frame(hidden.0);
            assert_ne!(return_midpoint, exit_endpoint);
            assert_ne!(return_midpoint, target);

            harness.handle().handle_action(workspace("other"));
            harness.step();
            let workspace_endpoint = bounded_transition_endpoint(
                target,
                PixelRect::from_dimension(harness.latest.monitors[0].bounds),
                TransitionDirection::Workspace {
                    toward_bottom_right: true,
                },
            );
            let expected_workspace_midpoint =
                match RectangleAnimation::start(return_midpoint, workspace_endpoint, harness.now())
                    .frame(harness.now() + Duration::from_millis(90))
                {
                    RectangleProgress::Running(frame) => frame,
                    RectangleProgress::Complete(_) => panic!("midpoint completed early"),
                };
            assert_eq!(harness.windows.frame(hidden.0), return_midpoint);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(hidden.0), expected_workspace_midpoint);
            assert_ne!(harness.windows.frame(hidden.0), exit_endpoint);
            assert_ne!(harness.windows.frame(hidden.0), target);
            assert!(hidden.1.y().value() < 0);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn blocked_workspace_entry_uses_the_latest_target_from_a_fresh_endpoint() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.handle().handle_action(workspace("other"));
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();

            harness.advance(Duration::from_millis(210));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.handle().handle_action(workspace("0"));
            harness.step();
            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 20, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            let latest_target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| (*window == id).then_some(entry))
                .and_then(|entry| match entry {
                    dome_core::WorkspaceEntry::Tiling { rectangle, .. } => Some(*rectangle),
                    dome_core::WorkspaceEntry::Float { .. } => None,
                })
                .expect("latest target");
            assert_ne!(latest_target, AREA);
            let endpoint = bounded_transition_endpoint(
                latest_target,
                PixelRect::from_dimension(harness.latest.monitors[0].bounds),
                TransitionDirection::Workspace {
                    toward_bottom_right: true,
                },
            );
            assert_ne!(harness.windows.frame(id), endpoint);

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.clock();
            assert_eq!(
                harness.windows.frame(id),
                moved_to(AREA, endpoint.position())
            );
            harness.advance(Duration::from_millis(180));
            harness.clock();
            assert_eq!(harness.windows.frame(id), latest_target);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_entry_resumes_from_its_submitted_frame_after_movement() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = sliding_tile_harness().await;
            harness.handle().handle_action(workspace("other"));
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();

            harness.handle().handle_action(workspace("0"));
            harness.step();
            let target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| (*window == id).then_some(entry))
                .and_then(|entry| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } => Some(*rectangle),
                    WorkspaceEntry::Float { .. } => None,
                })
                .expect("workspace entry target");
            let endpoint = bounded_transition_endpoint(
                target,
                PixelRect::from_dimension(harness.latest.monitors[0].bounds),
                TransitionDirection::Workspace {
                    toward_bottom_right: true,
                },
            );
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let submitted_midpoint = harness.windows.frame(id);
            assert_ne!(submitted_midpoint, endpoint);
            assert_ne!(submitted_midpoint, target);

            harness.advance(Duration::from_millis(210));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.windows.take_submissions();
            harness.clock();
            assert!(harness.windows.take_submissions().is_empty());
            assert_eq!(harness.windows.frame(id), submitted_midpoint);

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            let resumed_at = harness.now();
            harness.clock();
            assert_eq!(harness.windows.frame(id), submitted_midpoint);
            let expected_midpoint =
                match RectangleAnimation::start(submitted_midpoint, target, resumed_at)
                    .frame(resumed_at + Duration::from_millis(90))
                {
                    RectangleProgress::Running(frame) => frame,
                    RectangleProgress::Complete(_) => panic!("midpoint completed early"),
                };
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), expected_midpoint);
            assert_ne!(harness.windows.frame(id), endpoint);
            assert_ne!(harness.windows.frame(id), target);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), target);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_exit_reaches_the_bounded_endpoint_before_parking() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = sliding_tile_harness().await;
            harness.windows.take_submissions();

            harness.handle().handle_action(workspace("other"));
            harness.step();
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 0);
            harness.windows.take_submissions();

            harness.advance(Duration::from_millis(180));
            harness.clock();
            assert_eq!(
                harness.windows.take_submissions(),
                vec![(id, "set_position"), (id, "hide_at")]
            );
            assert_eq!(
                harness.windows.last_placement_target(id),
                Some(SLIDING_TILE_ENDPOINT)
            );
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 1);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_exit_keeps_the_window_center_on_the_assigned_monitor() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let assigned_bounds = PixelRect::new(-1000, 100, 1000, 700);
            let mut assigned_monitor = primary_monitor();
            assigned_monitor.handle = dome_core::MonitorHandle::new(20);
            assigned_monitor.device_name = "Assigned".into();
            assigned_monitor.bounds = assigned_bounds.to_dimension();
            assigned_monitor.work_area = assigned_bounds;
            assigned_monitor.cg_display_id = Some(20);

            let (mut harness, id) = super::correction::tiled_harness_with_monitors_and_animation(
                vec![primary_monitor(), assigned_monitor.clone()],
                true,
            )
            .await;
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.advance(Duration::from_millis(500));
            harness.handle().window_focused(id, false);
            harness.step();
            harness.handle().handle_action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "0".into(),
                    monitor: Some("Assigned".into()),
                },
            });
            harness.step();
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".into(),
                    monitor: Some("Assigned".into()),
                },
            });
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();
            let target = harness.windows.frame(id);
            assert!(rectangle_is_inside(target, assigned_bounds));

            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".into(),
                    monitor: Some("Assigned".into()),
                },
            });
            harness.step();
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let exit_midpoint = harness.windows.frame(id);
            assert_eq!(exit_midpoint.size(), target.size());
            assert!(center_is_inside(exit_midpoint, assigned_bounds));

            let endpoint = bounded_transition_endpoint(
                target,
                assigned_bounds,
                TransitionDirection::Workspace {
                    toward_bottom_right: true,
                },
            );
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let exit_frame = moved_to(target, endpoint.position());
            assert_eq!(harness.windows.last_placement_target(id), Some(exit_frame));
            assert!(rectangle_is_inside(endpoint, assigned_bounds));
            assert!(center_is_inside(exit_frame, assigned_bounds));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_exit_waits_for_monitor_context_before_parking() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.windows.take_submissions();

            harness.advance(Duration::from_millis(210));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            assert!(harness.compositor.controls[&id].movement_blocks_placement);
            harness.handle().handle_action(workspace("other"));
            harness.step();
            assert!(
                harness.compositor.controls[&id]
                    .animation
                    .animation
                    .is_none()
            );
            assert!(harness.windows.take_submissions().is_empty());
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 0);

            let original_bounds = PixelRect::new(0, 0, 1200, 800);
            let replacement_bounds = PixelRect::new(200, 100, 900, 650);
            let original_endpoint = bounded_transition_endpoint(
                AREA,
                original_bounds,
                TransitionDirection::Workspace {
                    toward_bottom_right: true,
                },
            );
            let replacement_endpoint = bounded_transition_endpoint(
                AREA,
                replacement_bounds,
                TransitionDirection::Workspace {
                    toward_bottom_right: true,
                },
            );
            assert_ne!(replacement_endpoint, original_endpoint);

            let mut replacement = super::primary_monitor();
            replacement.bounds = replacement_bounds.to_dimension();
            replacement.work_area = replacement_bounds;
            harness
                .handle()
                .apply_monitors(vec![replacement.clone()], replacement.handle);
            harness.step();
            assert_eq!(harness.latest.monitors[0].bounds, replacement.bounds);
            assert_eq!(
                harness.compositor.logical.as_ref().unwrap().monitors[0].bounds,
                replacement.bounds
            );
            assert_eq!(
                harness.compositor.controls[&id]
                    .placement_target
                    .map(|target| target.rectangle()),
                Some(AREA)
            );
            assert!(
                harness.compositor.controls[&id]
                    .animation
                    .animation
                    .is_none()
            );
            assert!(harness.windows.take_submissions().is_empty());
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 0);
            assert!(harness.compositor.controls[&id].pending_placement.is_some());

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            assert!(!harness.compositor.controls[&id].movement_blocks_placement);
            harness.clock();
            assert_eq!(
                harness.windows.take_submissions(),
                vec![(id, "set_position")]
            );
            harness.advance(Duration::from_millis(180));
            harness.clock();
            assert_eq!(
                harness.windows.take_submissions(),
                vec![(id, "set_position"), (id, "hide_at")]
            );
            assert_eq!(
                harness
                    .windows
                    .last_placement_target(id)
                    .map(PixelRect::position),
                Some(replacement_endpoint.position())
            );
            assert_ne!(
                harness
                    .windows
                    .last_placement_target(id)
                    .map(PixelRect::position),
                Some(original_endpoint.position())
            );
            assert_eq!(harness.compositor.controls[&id].hide_attempts, 1);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_reveal_interrupts_exit_from_the_current_frame() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = sliding_tile_harness().await;

            harness.handle().handle_action(workspace("other"));
            harness.step();
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let exit_midpoint = harness.windows.frame(id);
            assert_ne!(exit_midpoint, SLIDING_TILE);
            assert_ne!(exit_midpoint, SLIDING_TILE_ENDPOINT);

            harness.handle().handle_action(workspace("0"));
            harness.step();
            assert_eq!(harness.windows.frame(id), exit_midpoint);
            let expected_return_midpoint =
                match RectangleAnimation::start(exit_midpoint, SLIDING_TILE, harness.now())
                    .frame(harness.now() + Duration::from_millis(90))
                {
                    RectangleProgress::Running(frame) => frame,
                    RectangleProgress::Complete(_) => panic!("midpoint completed early"),
                };
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let return_midpoint = harness.windows.frame(id);
            assert_eq!(return_midpoint, expected_return_midpoint);
            assert_ne!(return_midpoint, SLIDING_TILE_ENDPOINT);
            assert_ne!(return_midpoint, SLIDING_TILE);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(id), SLIDING_TILE);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn fullscreen_hides_and_reveals_other_windows_in_place() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [dome_core::WindowHandle::new(41), dome_core::WindowHandle::new(42)];
            let windows = super::SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness = super::CompositorHarness::start_with_animation(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                vec![super::primary_monitor()],
                windows,
                true,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, super::observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.windows.take_submissions();

            let tiled_frames = ids.map(|id| (id, harness.windows.frame(id)));
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step();
            let fullscreen = ids
                .into_iter()
                .find(|id| super::fullscreen_placement(&harness.latest, *id).is_some())
                .expect("one window becomes fullscreen");
            let fullscreen_target = super::fullscreen_placement(&harness.latest, fullscreen)
                .expect("published fullscreen target")
                .0;
            let fullscreen_start = tiled_frames
                .into_iter()
                .find_map(|(id, frame)| (id == fullscreen).then_some(frame))
                .expect("prior tiled frame");
            let hidden = ids
                .into_iter()
                .find(|id| super::fullscreen_placement(&harness.latest, *id).is_none())
                .expect("fullscreen hides the other window");
            let hidden_submissions: Vec<_> = harness
                .windows
                .take_submissions()
                .into_iter()
                .filter(|(id, _)| *id == hidden)
                .collect();
            assert_eq!(hidden_submissions, vec![(hidden, "hide_at")]);

            let expected_midpoint =
                match RectangleAnimation::start(fullscreen_start, fullscreen_target, harness.now())
                    .frame(harness.now() + Duration::from_millis(90))
                {
                    RectangleProgress::Running(frame) => frame,
                    RectangleProgress::Complete(_) => panic!("midpoint completed early"),
                };
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(
                harness.windows.frame(fullscreen),
                moved_to(fullscreen_start, expected_midpoint.position())
            );
            harness.advance(Duration::from_millis(90));
            harness.clock();
            assert_eq!(harness.windows.frame(fullscreen), fullscreen_target);

            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step();
            let target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(id, entry)| (*id == hidden).then_some(entry))
                .and_then(|entry| match entry {
                    dome_core::WorkspaceEntry::Tiling { rectangle, .. } => Some(*rectangle),
                    dome_core::WorkspaceEntry::Float { .. } => None,
                })
                .expect("revealed tiling target");
            assert_eq!(harness.windows.frame(hidden), target);
            assert_eq!(
                harness
                    .windows
                    .take_submissions()
                    .into_iter()
                    .filter(|(id, _)| *id == hidden)
                    .collect::<Vec<_>>(),
                vec![(hidden, "set_frame")]
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn deferred_fullscreen_reveal_writes_the_latest_target_in_place() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [dome_core::WindowHandle::new(41), dome_core::WindowHandle::new(42)];
            let windows = super::SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness = super::CompositorHarness::start_with_animation(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                vec![super::primary_monitor()],
                windows,
                true,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, super::observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step();
            let hidden = ids
                .into_iter()
                .find(|id| super::fullscreen_placement(&harness.latest, *id).is_none())
                .expect("fullscreen hides the other window");

            harness.advance(Duration::from_millis(210));
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step();
            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 20, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            let latest_target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(id, entry)| (*id == hidden).then_some(entry))
                .and_then(|entry| match entry {
                    dome_core::WorkspaceEntry::Tiling { rectangle, .. } => Some(*rectangle),
                    dome_core::WorkspaceEntry::Float { .. } => None,
                })
                .expect("latest reveal target");
            harness.windows.take_submissions();

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.clock();
            assert_eq!(
                harness.compositor.controls[&hidden].placement_target,
                Some(crate::platform::placement::PlacementTarget::Visible {
                    rectangle: latest_target,
                    mode: dome_core::DisplayMode::Tiling,
                })
            );
            assert_eq!(harness.windows.frame(hidden), latest_target);
            assert_eq!(
                harness
                    .windows
                    .take_submissions()
                    .into_iter()
                    .filter(|(id, _)| *id == hidden)
                    .collect::<Vec<_>>(),
                vec![(hidden, "set_frame")]
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tab_switch_hides_and_reveals_in_place() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [dome_core::WindowHandle::new(41), dome_core::WindowHandle::new(42)];
            let windows = super::SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness = super::CompositorHarness::start_with_animation(
                "return { border_size = 0, layout = 'master', minimum_width = 1, minimum_height = 1 }",
                vec![super::primary_monitor()],
                windows,
                true,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, super::observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.apply_layout_source("return { Primary = { ['0'] = { layout = 'master', master = { display = 'tabbed' }, master_count = 2 } } }");
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.windows.take_submissions();
            let shown_before = ids
                .into_iter()
                .find(|id| {
                    super::tiled_windows(&harness.latest.monitors[0].layout)
                        .iter()
                        .any(|(window, _)| window == id)
                })
                .expect("selected tab before switch");

            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Tab {
                    direction: TabDirection::Prev,
                },
            });
            harness.step();
            let shown_after = ids
                .into_iter()
                .find(|id| {
                    super::tiled_windows(&harness.latest.monitors[0].layout)
                        .iter()
                        .any(|(window, _)| window == id)
                })
                .expect("selected tab after switch");
            assert_ne!(shown_after, shown_before);
            let target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(id, entry)| (*id == shown_after).then_some(entry))
                .and_then(|entry| match entry {
                    dome_core::WorkspaceEntry::Tiling { rectangle, .. } => Some(*rectangle),
                    dome_core::WorkspaceEntry::Float { .. } => None,
                })
                .expect("revealed tab target");
            let submissions = harness.windows.take_submissions();
            assert_eq!(
                submissions
                    .iter()
                    .copied()
                    .filter(|(id, _)| *id == shown_before)
                    .collect::<Vec<_>>(),
                vec![(shown_before, "hide_at")]
            );
            assert_eq!(
                submissions
                    .iter()
                    .copied()
                    .filter(|(id, operation)| {
                        *id == shown_after && matches!(*operation, "set_frame" | "hide_at")
                    })
                    .collect::<Vec<_>>(),
                vec![(shown_after, "set_frame")]
            );
            assert_eq!(harness.windows.frame(shown_after), target);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn disabled_scrolling_and_fullscreen_transitions_submit_directly() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [
                dome_core::WindowHandle::new(41),
                dome_core::WindowHandle::new(42),
                dome_core::WindowHandle::new(43),
                dome_core::WindowHandle::new(44),
            ];
            let windows = super::SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness = super::CompositorHarness::start_with_animation(
                "return { animation_enabled = false, border_size = 0, layout = 'scrolling', minimum_height = 400 }",
                vec![super::primary_monitor()],
                windows,
                false,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, super::observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' }, { title = 'Document 43' }, { title = 'Document 44' } } } } } } }");
            harness.windows.take_submissions();
            let mut previously_clipped: Vec<WindowHandle> =
                super::tiled_windows(&harness.latest.monitors[0].layout)
                    .iter()
                    .filter_map(|(window, entry)| {
                        matches!(
                            entry,
                            dome_core::WorkspaceEntry::Tiling {
                                visible_rectangle,
                                ..
                            } if visible_rectangle.is_empty()
                        )
                        .then_some(*window)
                    })
                    .collect();
            let mut newly_clipped_count = 0;
            for _ in 0..3 {
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Down,
                });
                harness.step();
                let clipped: Vec<_> = super::tiled_windows(&harness.latest.monitors[0].layout)
                    .iter()
                    .filter_map(|(window, entry)| {
                        matches!(
                            entry,
                            dome_core::WorkspaceEntry::Tiling {
                                visible_rectangle,
                                ..
                            } if visible_rectangle.is_empty()
                        )
                        .then_some(*window)
                    })
                    .collect();
                let submissions = harness.windows.take_submissions();
                for newly_clipped in clipped
                    .iter()
                    .filter(|window| !previously_clipped.contains(*window))
                {
                    newly_clipped_count += 1;
                    assert_eq!(
                        submissions
                            .iter()
                            .copied()
                            .filter(|(window, _)| window == newly_clipped)
                            .collect::<Vec<_>>(),
                        vec![(*newly_clipped, "hide_at")]
                    );
                }
                previously_clipped = clipped;
            }
            assert!(newly_clipped_count > 0);
            let hidden = ids
                .into_iter()
                .find(|id| {
                    super::tiled_windows(&harness.latest.monitors[0].layout)
                        .iter()
                        .any(|(window, entry)| matches!(entry, dome_core::WorkspaceEntry::Tiling { visible_rectangle, .. } if *window == *id && visible_rectangle.is_empty()))
                })
                .expect("fully clipped tile");
            assert!(harness.windows.frame(hidden) != INITIAL);

            for _ in 0..3 {
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Up,
                });
                harness.step();
            }
            let target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    dome_core::WorkspaceEntry::Tiling { rectangle, visible_rectangle, .. }
                        if *window == hidden && !visible_rectangle.is_empty() => Some(*rectangle),
                    _ => None,
                })
                .expect("returned tile");
            assert_eq!(harness.windows.frame(hidden), target);

            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step();
            let fullscreen_hidden = ids
                .into_iter()
                .find(|id| super::fullscreen_placement(&harness.latest, *id).is_none())
                .expect("fullscreen hides another window");
            assert!(harness.windows.take_submissions().iter().any(|(id, operation)| {
                *id == fullscreen_hidden && *operation == "hide_at"
            }));
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step();
            let fullscreen_target = super::tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(id, entry)| (*id == fullscreen_hidden).then_some(entry))
                .and_then(|entry| match entry {
                    dome_core::WorkspaceEntry::Tiling { rectangle, .. } => Some(*rectangle),
                    dome_core::WorkspaceEntry::Float { .. } => None,
                })
                .expect("fullscreen reveal target");
            assert_eq!(harness.windows.frame(fullscreen_hidden), fullscreen_target);
            assert_eq!(
                harness
                    .windows
                    .take_submissions()
                    .into_iter()
                    .filter(|(id, _)| *id == fullscreen_hidden)
                    .collect::<Vec<_>>(),
                vec![(fullscreen_hidden, "set_frame")]
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn disabled_workspace_transition_parks_and_reveals_directly() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = tiled_harness_with_animation(true).await;
            harness.advance(Duration::from_millis(180));
            harness.clock();
            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = false, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into(),
            );
            harness.handle().reload();
            harness.step();
            harness.windows.take_submissions();

            harness.handle().handle_action(workspace("other"));
            harness.step();
            assert_eq!(harness.windows.take_submissions(), vec![(id, "hide_at")]);
            assert_ne!(harness.windows.frame(id), AREA);

            harness.handle().handle_action(workspace("0"));
            harness.step();
            assert_eq!(harness.windows.frame(id), AREA);
            harness.shutdown();
        })
        .await;
}
