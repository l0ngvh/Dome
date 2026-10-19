use std::rc::Rc;
use std::time::Duration;

use dome_core::{
    FractionalCoordinate, FractionalLength, Logical, MonitorHandle, PixelRect, ReportedMonitor,
    WindowHandle, WorkspaceEntry,
};
use tokio::time::Instant;

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget, ToggleTarget};
use crate::platform::macos::appkit::DesktopShellCommand;
use crate::platform::macos::overlays::{WindowLevel, scene::overlay_placements};
use crate::platform::macos::window_server::{
    AppObservation, NativeFullscreenObservation, SimulatedWindowServer, WindowNotification,
};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

fn first_window() -> WindowHandle {
    WindowHandle::new(41)
}

fn second_window() -> WindowHandle {
    WindowHandle::new(42)
}

fn inventory(window: crate::platform::macos::window_server::WindowObservation) -> AppObservation {
    AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(window.id, window.clone())].into(),
        [window.id].into(),
        Instant::now(),
    )
}

fn focus(id: WindowHandle) -> WindowNotification {
    WindowNotification::Focus {
        id,
        minimized: false,
        trace: dome_core::core_handle::FocusTrace::new("presentation_test", None),
    }
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

fn secondary_monitor(x: i32, scale: f64) -> ReportedMonitor<Logical> {
    ReportedMonitor {
        handle: MonitorHandle::new(20),
        device_name: "Secondary".into(),
        bounds: PixelRect::new(x, 0, 1200, 800).to_dimension(),
        work_area: PixelRect::new(x, 20, 1200, 780),
        scale: Some(scale),
        cg_display_id: Some(20),
        gdi_device: None,
    }
}

fn project(
    harness: &mut CompositorHarness,
    scene: &mut OverlayScene<dome_core::Logical>,
) -> crate::platform::macos::overlays::OverlayPlacements {
    scene.replace_logical_state(harness.latest.clone());
    for command in harness.take_presentations() {
        if let DesktopShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
    overlay_placements(&harness.latest, scene)
}

async fn two_windows() -> CompositorHarness {
    let windows =
        SimulatedWindowServer::new(&[(first_window(), INITIAL), (second_window(), INITIAL)]);
    let mut harness = CompositorHarness::start(
        "return { workspaces = { '0', 'other' }, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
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
    for id in [first_window(), second_window()] {
        harness.server.acquire_window(
            observed_window(id, INITIAL),
            Rc::new(harness.windows.clone()),
        );
    }
    harness.deliver_notifications();
    harness.step().await;
    harness
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unfocused_visible_float_uses_a_mirror_with_its_border() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.core.advance(Duration::from_millis(500)).await;
            harness.notification(focus(first_window()));
            harness.step().await;
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step().await;
            harness.core.advance(Duration::from_millis(500)).await;
            let focused_frame = harness.windows.frame(first_window());
            harness.notification(focus(second_window()));
            harness.clock();

            let mut scene = OverlayScene::new();
            let drawing = project(&mut harness, &mut scene);
            let mirror = &drawing.mirrors[&first_window()];
            assert_eq!(mirror.border.as_ref().unwrap().id, first_window());
            assert!(matches!(
                scene
                    .native_appearance(&first_window())
                    .unwrap()
                    .representation,
                NativeRepresentation::Mirror { floating: true, .. }
            ));
            assert_ne!(harness.windows.frame(first_window()), focused_frame);

            harness.notification(focus(first_window()));
            harness.clock();
            let focused = project(&mut harness, &mut scene);
            assert!(!focused.mirrors.contains_key(&first_window()));
            assert_eq!(harness.windows.frame(first_window()), focused_frame);

            harness.notification(focus(second_window()));
            harness.clock();
            let reparking = project(&mut harness, &mut scene);
            assert!(reparking.mirrors.contains_key(&first_window()));
            assert_ne!(harness.windows.frame(first_window()), focused_frame);
            harness.step().await;

            assert!(
                reparking.mirrors[&first_window()]
                    .border
                    .as_ref()
                    .is_some_and(|border| border.id == first_window())
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn workspace_omission_and_return_publish_complete_float_and_real_window_placements() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.core.advance(Duration::from_millis(500)).await;
            harness.notification(focus(first_window()));
            harness.step().await;
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step().await;
            let mut scene = OverlayScene::new();
            assert!(!project(&mut harness, &mut scene).borders.is_empty());

            harness.handle().handle_action(workspace("other"));
            harness.step().await;
            let hidden = project(&mut harness, &mut scene);
            assert!(hidden.borders.is_empty());
            assert!(hidden.mirrors.is_empty());

            harness.handle().handle_action(workspace("0"));
            harness.step().await;
            let restored = project(&mut harness, &mut scene);
            assert!(!restored.borders.is_empty());
            assert!(scene.native_appearance(&first_window()).is_some());
            assert!(!harness.windows.minimized(first_window()));
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_focus_reparks_a_selected_float_without_changing_logical_selection() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.core.advance(Duration::from_millis(500)).await;
            harness.notification(focus(first_window()));
            harness.step().await;
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step().await;

            let displayed = harness.windows.frame(first_window());
            let mut scene = OverlayScene::new();
            harness.update_native_focus(Some(first_window()));
            harness.clock();
            let focused = project(&mut harness, &mut scene);
            assert!(!focused.mirrors.contains_key(&first_window()));

            harness.update_native_focus(Some(second_window()));
            harness.clock();
            let unfocused = project(&mut harness, &mut scene);
            let mirror = &unfocused.mirrors[&first_window()];
            assert_eq!(mirror.source_size, displayed.size());
            assert!(matches!(mirror.level, WindowLevel::Floating));
            assert_ne!(harness.windows.frame(first_window()), displayed);
            assert_eq!(
                harness.windows.frame(first_window()).size(),
                displayed.size()
            );
            assert_eq!(harness.latest.selected_window, Some(first_window()));

            harness.update_native_focus(Some(first_window()));
            harness.clock();
            let refocused = project(&mut harness, &mut scene);
            assert!(!refocused.mirrors.contains_key(&first_window()));
            assert_eq!(harness.windows.frame(first_window()), displayed);
            assert_eq!(harness.latest.selected_window, Some(first_window()));
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn tiled_mirror_uses_core_crop_parks_source_and_tracks_monitor_bounds_and_scale() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [first_window(), second_window(), WindowHandle::new(43)];
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let primary = primary_monitor();
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, layout = 'scrolling', scrolling = { column_width = '75%' } }",
                vec![primary.clone(), secondary_monitor(1200, 2.0)],
                windows,
            )
            .await;
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            for id in ids {
                harness.server.acquire_window(
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step().await;

            let (mirrored, rectangle, visible) = harness
                .latest
                .workspaces
                .iter()
                .find(|workspace| workspace.id == harness.latest.monitors[0].active_workspace)
                .unwrap()
                .layout
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if rectangle != visible_rectangle && !visible_rectangle.is_empty() => {
                        Some((*id, *rectangle, *visible_rectangle))
                    }
                    _ => None,
                })
                .expect("scrolling layout publishes a clipped tile");
            let mut scene = OverlayScene::new();
            let drawing = project(&mut harness, &mut scene);
            let mirror = &drawing.mirrors[&mirrored];
            assert_eq!(mirror.source_size, rectangle.size());
            assert_eq!(
                mirror.source.x.value(),
                f64::from(visible.x().value() - rectangle.x().value())
            );
            assert_eq!(
                mirror.source.y.value(),
                f64::from(visible.y().value() - rectangle.y().value())
            );
            assert_eq!(mirror.scale, 2.0);
            assert_ne!(harness.windows.frame(mirrored).position(), rectangle.position());
            assert_eq!(harness.windows.frame(mirrored).size(), rectangle.size());

            let mut scaled_primary = primary.clone();
            scaled_primary.scale = Some(1.5);
            harness.handle().apply_monitors(
                vec![scaled_primary.clone(), secondary_monitor(1200, 2.0)],
                scaled_primary.handle,
            );
            harness.step().await;
            assert_eq!(project(&mut harness, &mut scene).mirrors[&mirrored].scale, 1.5);

            harness.handle().apply_monitors(
                vec![scaled_primary.clone(), secondary_monitor(2400, 2.0)],
                scaled_primary.handle,
            );
            harness.step().await;
            let separated = project(&mut harness, &mut scene);
            assert!(!separated.mirrors.contains_key(&mirrored));
            assert_eq!(harness.windows.frame(mirrored), rectangle);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn core_clipping_drives_the_tiled_mirror_decision_matrix() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[
                (first_window(), INITIAL),
                (second_window(), INITIAL),
            ]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, layout = 'scrolling', minimum_height = 600 }",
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
            for id in [first_window(), second_window()] {
                harness.server.acquire_window(
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step().await;
            harness
                .apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' } } } } } } }")
                .await;

            let ordinary_edge = harness.latest.workspaces[0]
                .layout
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if rectangle != visible_rectangle
                        && visible_rectangle.y() == rectangle.y()
                        && visible_rectangle.x() == rectangle.x() => Some(*id),
                    _ => None,
                })
                .expect("Core publishes a bottom-clipped tile");
            let mut scene = OverlayScene::new();
            assert!(!project(&mut harness, &mut scene).mirrors.contains_key(&ordinary_edge));

            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step().await;
            let top_clipped = harness.latest.workspaces[0]
                .layout
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if visible_rectangle.y() > rectangle.y() => Some(*id),
                    _ => None,
                })
                .expect("Core publishes a top-clipped tile after scrolling to the lower window");
            assert!(project(&mut harness, &mut scene).mirrors.contains_key(&top_clipped));

            let ids = [first_window(), second_window(), WindowHandle::new(43)];
            harness.shutdown().await;
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let primary = primary_monitor();
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, layout = 'scrolling', scrolling = { column_width = '75%' } }",
                vec![primary.clone(), secondary_monitor(1200, 2.0)],
                windows,
            )
            .await;
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            for id in ids {
                harness.server.acquire_window(
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step().await;
            let (crossing, rectangle) = harness.latest.workspaces[0]
                .layout
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if rectangle.x() != visible_rectangle.x()
                        || rectangle.right() != visible_rectangle.right() => Some((*id, *rectangle)),
                    _ => None,
                })
                .expect("Core publishes a horizontally clipped tile");
            let mut scene = OverlayScene::new();
            assert!(project(&mut harness, &mut scene).mirrors.contains_key(&crossing));

            let center = rectangle.x().value() + rectangle.width().value() as i32 / 2;
            let mut adjacent = secondary_monitor(center, 2.0);
            adjacent.bounds.x = FractionalCoordinate::new(f64::from(center));
            adjacent.work_area = PixelRect::new(center, 20, 1200, 780);
            harness
                .handle()
                .apply_monitors(vec![primary.clone(), adjacent], primary.handle);
            harness.step().await;
            assert!(project(&mut harness, &mut scene).mirrors.contains_key(&crossing));

            harness.handle().apply_monitors(
                vec![primary.clone(), secondary_monitor(2400, 2.0)],
                primary.handle,
            );
            harness.step().await;
            assert!(!project(&mut harness, &mut scene).mirrors.contains_key(&crossing));
            assert_eq!(harness.windows.frame(crossing), rectangle);

            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn clipped_tile_recrops_and_reparks_on_native_focus() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [
                first_window(),
                second_window(),
                WindowHandle::new(43),
                WindowHandle::new(44),
            ];
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, layout = 'scrolling', minimum_height = 400 }",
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
            for id in ids {
                harness.server.acquire_window(
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step().await;
            harness
                .apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' }, { title = 'Document 43' }, { title = 'Document 44' } } } } } } }")
                .await;

            let mut scene = OverlayScene::new();
            assert!(project(&mut harness, &mut scene).mirrors.is_empty());
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step().await;
            let initial = project(&mut harness, &mut scene);
            let (&clipped, mirror) = initial
                .mirrors
                .iter()
                .next()
                .unwrap_or_else(|| panic!("a clipped tile: {:?}", harness.latest.workspaces[0].layout));
            let initial_source = mirror.source;
            let full_rectangle = harness.latest.workspaces[0]
                .layout
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *id == clipped => Some(*rectangle),
                    _ => None,
                })
                .unwrap();
            let parked = harness.windows.frame(clipped);

            harness.update_native_focus(Some(clipped));
            harness.clock();
            assert!(!project(&mut harness, &mut scene).mirrors.contains_key(&clipped));
            assert_eq!(harness.windows.frame(clipped), full_rectangle);
            harness.update_native_focus(None);
            harness.clock();
            assert_eq!(project(&mut harness, &mut scene).mirrors[&clipped].source, initial_source);
            assert_eq!(harness.windows.frame(clipped), parked);

            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Up,
            });
            harness.step().await;
            assert!(project(&mut harness, &mut scene).mirrors.is_empty());
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step().await;
            assert_eq!(project(&mut harness, &mut scene).mirrors[&clipped].source, initial_source);
            assert_eq!(harness.windows.frame(clipped), parked);

            let hidden = first_window();
            let hidden_rectangle = harness.latest.workspaces[0]
                .layout
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *id == hidden => Some(*rectangle),
                    _ => None,
                })
                .expect("the tile is visible before scrolling it completely away");
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step().await;
            assert!(
                harness.latest.workspaces[0]
                    .layout
                    .iter()
                    .all(|(id, _)| *id != hidden),
                "Core omits a tile whose visible region is empty"
            );
            let hidden_drawing = project(&mut harness, &mut scene);
            assert!(!hidden_drawing.mirrors.contains_key(&hidden));
            assert!(hidden_drawing.borders.iter().all(|border| border.id != hidden));
            assert_ne!(harness.windows.frame(hidden), hidden_rectangle);

            harness.update_native_focus(Some(hidden));
            harness.clock();
            let focused_hidden = project(&mut harness, &mut scene);
            assert!(!focused_hidden.mirrors.contains_key(&hidden));
            assert!(focused_hidden.borders.iter().all(|border| border.id != hidden));
            assert_ne!(harness.windows.frame(hidden), hidden_rectangle);

            for _ in 0..2 {
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Up,
                });
                harness.step().await;
            }
            let restored_rectangle = harness.latest.workspaces[0]
                .layout
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if *id == hidden && !visible_rectangle.is_empty() => Some(*rectangle),
                    _ => None,
                })
                .expect("Core publishes the restored tile with a visible region");
            let restored = project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(hidden));
            assert_eq!(harness.windows.frame(hidden), restored_rectangle);
            assert!(!restored.mirrors.contains_key(&hidden));
            assert!(restored.borders.iter().any(|border| border.id == hidden));
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn empty_primary_work_area_preserves_monitor_bounds_scale_and_cocoa_projection() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut primary = primary_monitor();
            primary.work_area = PixelRect::ZERO;
            primary.bounds = PixelRect::new(0, 0, 1000, 900).to_dimension();
            primary.bounds.height = FractionalLength::new(900.5);
            primary.scale = Some(1.5);
            let mut secondary = secondary_monitor(1000, 2.0);
            secondary.bounds.height = FractionalLength::new(800.0);
            let windows = SimulatedWindowServer::new(&[]);
            let mut harness = CompositorHarness::start(
                "return {}",
                vec![primary.clone(), secondary.clone()],
                windows,
            )
            .await;
            let mut scene = OverlayScene::new();
            let drawing = project(&mut harness, &mut scene);

            assert_eq!(harness.latest.focused_monitor, primary.handle);
            assert!(harness.latest.monitors[0].work_area.is_empty());
            assert_eq!(harness.latest.monitors[0].bounds, primary.bounds);
            assert_eq!(drawing.border_displays[&primary.handle].scale, 1.5);
            assert_eq!(drawing.border_displays[&secondary.handle].scale, 2.0);
            assert_eq!(
                drawing.border_displays[&secondary.handle].bounds,
                secondary.bounds
            );
            assert_eq!(
                drawing.tiling[&secondary.handle].cocoa_frame.origin.y,
                100.5
            );
            assert!(drawing.borders.is_empty());
            assert!(drawing.mirrors.is_empty());
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_fullscreen_before_admission_creates_no_publication_or_presentation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[(first_window(), INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0 }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            harness.take_presentations();
            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(true),
                    None,
                    None,
                ),
            ));
            harness.step().await;
            assert!(!harness.latest.windows.contains_key(&first_window()));
            assert!(harness.take_presentations().into_iter().all(|command| {
                !matches!(
                    command,
                    DesktopShellCommand::NativePresentation(
                        crate::platform::overlay_scene::NativeAppearanceUpdate::Registered {
                            window,
                            ..
                        } | crate::platform::overlay_scene::NativeAppearanceUpdate::Changed {
                            window,
                            ..
                        } | crate::platform::overlay_scene::NativeAppearanceUpdate::Retired(window)
                    ) if window == first_window()
                )
            }));
            assert_eq!(harness.windows.frame(first_window()), INITIAL);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_fullscreen_admission_keeps_fallback_radius_after_exit() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[(first_window(), AREA)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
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
            let mut observation = observed_window(first_window(), AREA);
            observation.native_fullscreen = Some(true);
            harness
                .server
                .acquire_window(observation, Rc::new(harness.windows.clone()));
            harness.deliver_notifications();
            harness.step().await;

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(true),
                    None,
                    None,
                ),
            ));
            harness.step().await;
            let mut scene = OverlayScene::new();
            assert!(project(&mut harness, &mut scene).borders.is_empty());

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(false),
                    Some((
                        FractionalCoordinate::new(AREA.x().value().into()),
                        FractionalCoordinate::new(AREA.y().value().into()),
                    )),
                    Some((
                        FractionalLength::new(f64::from(AREA.width().value())),
                        FractionalLength::new(f64::from(AREA.height().value())),
                    )),
                ),
            ));
            harness.step().await;
            assert!(
                project(&mut harness, &mut scene)
                    .borders
                    .iter()
                    .any(|border| {
                        border.id == first_window()
                            && border.corner_radius == FractionalLength::new(16.0)
                    })
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn rejected_admission_and_invalid_movement_publish_no_window_or_radius() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[(first_window(), INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0 }",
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
            harness.take_presentations();

            let mut rejected = observed_window(first_window(), INITIAL);
            rejected.size_settable = false;
            rejected.corner_radius = Some(FractionalLength::new(8.0));
            harness
                .server
                .acquire_window(rejected.clone(), Rc::new(harness.windows.clone()));
            harness.deliver_notifications();
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: inventory(rejected),
            });
            harness.step().await;

            let mut scene = OverlayScene::new();
            let drawing = project(&mut harness, &mut scene);
            assert!(!harness.latest.windows.contains_key(&first_window()));
            assert!(scene.native_appearance(&first_window()).is_none());
            assert!(
                drawing
                    .borders
                    .iter()
                    .all(|border| border.id != first_window())
            );
            assert!(!drawing.mirrors.contains_key(&first_window()));
            assert_eq!(harness.windows.frame(first_window()), INITIAL);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn accepted_radius_changes_reach_real_scene_without_losing_focus() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.core.advance(Duration::from_millis(500)).await;
            harness.notification(focus(first_window()));
            harness.step().await;
            let mut scene = OverlayScene::new();
            let initial = project(&mut harness, &mut scene);
            assert!(initial.borders.iter().any(|border| {
                border.id == first_window() && border.corner_radius == FractionalLength::new(16.0)
            }));

            let mut observation =
                observed_window(first_window(), harness.windows.frame(first_window()));
            observation.corner_radius = Some(FractionalLength::new(4.0));
            harness.notification(WindowNotification::AppWindows(AppObservation::new(
                PROCESS_ID,
                vec![observation],
                Default::default(),
                Default::default(),
                Instant::now(),
            )));
            harness.step().await;
            let drawing = project(&mut harness, &mut scene);
            assert!(drawing.borders.iter().any(|border| {
                border.id == first_window()
                    && border.corner_radius == FractionalLength::new(4.0)
                    && border.is_highlighted
            }));
            assert_eq!(harness.latest.selected_window, Some(first_window()));

            let mut missing =
                observed_window(first_window(), harness.windows.frame(first_window()));
            missing.corner_radius = None;
            harness.notification(WindowNotification::AppWindows(AppObservation::new(
                PROCESS_ID,
                vec![missing],
                Default::default(),
                Default::default(),
                Instant::now(),
            )));
            harness.step().await;
            assert!(
                project(&mut harness, &mut scene)
                    .borders
                    .iter()
                    .any(|border| {
                        border.id == first_window()
                            && border.corner_radius == FractionalLength::new(4.0)
                    })
            );

            harness.core.advance(Duration::from_millis(210)).await;
            for missing in ["valid", "rectangle", "native fullscreen"] {
                let mut invalid =
                    observed_window(first_window(), harness.windows.frame(first_window()));
                invalid.corner_radius = Some(FractionalLength::ZERO);
                match missing {
                    "valid" => invalid.valid = false,
                    "rectangle" => invalid.rect = None,
                    "native fullscreen" => invalid.native_fullscreen = None,
                    _ => unreachable!(),
                }
                harness.notification(WindowNotification::PostMovementGeometryObserved {
                    app: inventory(invalid),
                });
                harness.step().await;
                assert!(
                    project(&mut harness, &mut scene)
                        .borders
                        .iter()
                        .any(|border| {
                            border.id == first_window()
                                && border.corner_radius == FractionalLength::new(4.0)
                        }),
                    "{missing} observation changed the published radius"
                );
            }

            let mut zero = observed_window(first_window(), harness.windows.frame(first_window()));
            zero.corner_radius = Some(FractionalLength::ZERO);
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: inventory(zero),
            });
            harness.step().await;
            assert!(
                project(&mut harness, &mut scene)
                    .borders
                    .iter()
                    .any(|border| {
                        border.id == first_window()
                            && border.corner_radius == FractionalLength::ZERO
                    })
            );

            harness.handle().handle_action(workspace("other"));
            harness.step().await;
            assert!(project(&mut harness, &mut scene).borders.is_empty());
            harness.core.advance(Duration::from_millis(210)).await;
            let mut hidden = observed_window(first_window(), harness.windows.frame(first_window()));
            hidden.corner_radius = Some(FractionalLength::new(8.0));
            harness.notification(WindowNotification::AppWindows(inventory(hidden)));
            harness.step().await;
            assert!(project(&mut harness, &mut scene).borders.is_empty());
            harness.handle().handle_action(workspace("0"));
            harness.step().await;
            assert!(
                project(&mut harness, &mut scene)
                    .borders
                    .iter()
                    .any(|border| {
                        border.id == first_window()
                            && border.corner_radius == FractionalLength::ZERO
                    })
            );

            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.minimize_externally(first_window());
            let mut minimized =
                observed_window(first_window(), harness.windows.frame(first_window()));
            minimized.minimized = Some(true);
            harness.notification(WindowNotification::AppWindows(inventory(minimized)));
            harness.step().await;
            assert!(harness.latest.windows[&first_window()].minimized);
            assert!(
                project(&mut harness, &mut scene)
                    .borders
                    .iter()
                    .all(|border| border.id != first_window())
            );
            let mut ignored =
                observed_window(first_window(), harness.windows.frame(first_window()));
            ignored.corner_radius = Some(FractionalLength::new(2.0));
            harness.notification(WindowNotification::AppWindows(inventory(ignored)));
            harness.step().await;
            harness.windows.unminimize(first_window()).unwrap();
            harness.notification(WindowNotification::AppWindows(inventory(observed_window(
                first_window(),
                harness.windows.frame(first_window()),
            ))));
            harness.step().await;
            assert!(
                project(&mut harness, &mut scene)
                    .borders
                    .iter()
                    .any(|border| {
                        border.id == first_window()
                            && border.corner_radius == FractionalLength::ZERO
                    })
            );

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(true),
                    None,
                    None,
                ),
            ));
            harness.step().await;
            assert!(project(&mut harness, &mut scene).borders.is_empty());
            for (position, size) in [
                (
                    None,
                    Some((FractionalLength::new(1200.0), FractionalLength::new(780.0))),
                ),
                (
                    Some((
                        FractionalCoordinate::new(0.0),
                        FractionalCoordinate::new(20.0),
                    )),
                    None,
                ),
            ] {
                harness.notification(WindowNotification::NativeFullscreen(
                    NativeFullscreenObservation::new(
                        first_window(),
                        PROCESS_ID,
                        Some(false),
                        position,
                        size,
                    ),
                ));
                harness.step().await;
                assert_eq!(
                    harness.latest.windows[&first_window()].display_mode,
                    dome_core::DisplayMode::Fullscreen
                );
                assert!(project(&mut harness, &mut scene).borders.is_empty());
            }
            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(false),
                    Some((
                        FractionalCoordinate::new(0.0),
                        FractionalCoordinate::new(20.0),
                    )),
                    Some((FractionalLength::new(1200.0), FractionalLength::new(780.0))),
                ),
            ));
            harness.step().await;
            assert!(
                project(&mut harness, &mut scene)
                    .borders
                    .iter()
                    .any(|border| {
                        border.id == first_window()
                            && border.corner_radius == FractionalLength::ZERO
                    })
            );

            harness.notification(WindowNotification::WindowRemoved(first_window()));
            harness.step().await;
            project(&mut harness, &mut scene);
            assert!(scene.native_appearance(&first_window()).is_none());
            assert!(!harness.latest.windows.contains_key(&first_window()));
            harness.shutdown().await;
        })
        .await;
}
