use crate::platform::macos::window_server::AttributeOutcome;
use std::rc::Rc;
use std::time::Duration;

use dome_core::{
    FractionalCoordinate, FractionalLength, Logical, MonitorHandle, PixelRect, ReportedMonitor,
    WindowHandle, WorkspaceEntry,
};
use tokio::time::Instant;

use super::{
    AREA, CompositorHarness, INITIAL, PROCESS_ID, displayed_entry, observed_window,
    primary_monitor, representation, tiled_windows,
};
use crate::action::{Action, FocusTarget, ToggleTarget};
use crate::platform::macos::appkit::tests::ShellCommand;
use crate::platform::macos::window_server::acquire_observed_window;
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

fn inventory(
    window: crate::platform::macos::window_server::WindowObservation,
    read_started_at: Instant,
) -> AppObservation {
    AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(window.id, window.clone())].into(),
        [window.id].into(),
        read_started_at,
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

fn project(harness: &mut CompositorHarness, scene: &mut OverlayScene<Logical>) {
    scene.replace_logical_state(harness.latest.clone());
    for command in harness.take_presentations() {
        if let ShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
}

/// Returns the mirror representation of a window that a monitor currently displays.
fn displayed_mirror(
    scene: &OverlayScene<Logical>,
    id: WindowHandle,
) -> Option<&NativeRepresentation<Logical>> {
    displayed_entry(scene, id)?;
    representation(scene, id)
        .filter(|representation| matches!(representation, NativeRepresentation::Mirror { .. }))
}

/// Returns the native corner radius of a displayed tile that the scene shows through its real
/// window.
fn real_tile_radius(
    scene: &OverlayScene<Logical>,
    id: WindowHandle,
) -> Option<FractionalLength<Logical>> {
    let appearance = scene.native_appearance(&id)?;
    (matches!(
        displayed_entry(scene, id),
        Some(WorkspaceEntry::Tiling { .. })
    ) && matches!(appearance.representation, NativeRepresentation::RealWindow))
    .then_some(appearance.corner_radius)
}

/// Returns the fullscreen window that a monitor currently displays.
fn displayed_fullscreen(scene: &OverlayScene<Logical>) -> Option<WindowHandle> {
    scene
        .logical()
        .unwrap()
        .monitors
        .iter()
        .find_map(|monitor| match monitor.layout {
            dome_core::MonitorLayout::Fullscreen { window, .. } => Some(window),
            dome_core::MonitorLayout::Tiled { .. } => None,
        })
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
        acquire_observed_window(
            &harness.server,
            observed_window(id, INITIAL),
            Rc::new(harness.windows.clone()),
        );
    }
    harness.deliver_notifications();
    harness.step();
    harness
}

#[tokio::test(flavor = "current_thread")]
async fn unfocused_visible_float_uses_a_mirror_with_its_border() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.advance(Duration::from_millis(500));
            harness.notification(focus(first_window()));
            harness.step();
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step();
            harness.advance(Duration::from_millis(500));
            let focused_frame = harness.windows.frame(first_window());
            harness.notification(focus(second_window()));
            harness.clock();

            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            assert!(matches!(
                displayed_entry(&scene, first_window()),
                Some(WorkspaceEntry::Float { .. })
            ));
            assert!(matches!(
                displayed_mirror(&scene, first_window()),
                Some(NativeRepresentation::Mirror { floating: true, .. })
            ));
            assert_ne!(harness.windows.frame(first_window()), focused_frame);

            harness.notification(focus(first_window()));
            harness.clock();
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, first_window()).is_none());
            assert_eq!(harness.windows.frame(first_window()), focused_frame);

            harness.notification(focus(second_window()));
            harness.clock();
            project(&mut harness, &mut scene);
            assert!(matches!(
                displayed_entry(&scene, first_window()),
                Some(WorkspaceEntry::Float { .. })
            ));
            assert!(displayed_mirror(&scene, first_window()).is_some());
            assert_ne!(harness.windows.frame(first_window()), focused_frame);
            harness.step();
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_omission_and_return_publish_complete_float_and_real_window_placements() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.advance(Duration::from_millis(500));
            harness.notification(focus(first_window()));
            harness.step();
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step();
            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            assert!(matches!(
                displayed_entry(&scene, first_window()),
                Some(WorkspaceEntry::Float { .. })
            ));
            assert!(matches!(
                representation(&scene, first_window()),
                Some(NativeRepresentation::RealWindow)
            ));

            harness.handle().handle_action(workspace("other"));
            harness.step();
            project(&mut harness, &mut scene);
            assert!(
                [first_window(), second_window()]
                    .iter()
                    .all(|id| displayed_entry(&scene, *id).is_none())
            );

            harness.handle().handle_action(workspace("0"));
            harness.step();
            project(&mut harness, &mut scene);
            assert!(matches!(
                displayed_entry(&scene, first_window()),
                Some(WorkspaceEntry::Float { .. })
            ));
            assert!(matches!(
                representation(&scene, first_window()),
                Some(NativeRepresentation::RealWindow)
            ));
            assert!(!harness.windows.minimized(first_window()));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_focus_reparks_a_selected_float_without_changing_logical_selection() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.advance(Duration::from_millis(500));
            harness.notification(focus(first_window()));
            harness.step();
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step();

            let displayed = harness.windows.frame(first_window());
            let mut scene = OverlayScene::new();
            harness.update_native_focus(Some(first_window()));
            harness.clock();
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, first_window()).is_none());

            harness.update_native_focus(Some(second_window()));
            harness.clock();
            project(&mut harness, &mut scene);
            let Some(NativeRepresentation::Mirror {
                source_size,
                floating,
                ..
            }) = displayed_mirror(&scene, first_window())
            else {
                panic!("the unfocused float is mirrored");
            };
            assert_eq!(*source_size, displayed.size());
            assert!(*floating);
            assert_ne!(harness.windows.frame(first_window()), displayed);
            assert_eq!(
                harness.windows.frame(first_window()).size(),
                displayed.size()
            );
            assert_eq!(harness.latest.selected_window, Some(first_window()));

            harness.update_native_focus(Some(first_window()));
            harness.clock();
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, first_window()).is_none());
            assert_eq!(harness.windows.frame(first_window()), displayed);
            assert_eq!(harness.latest.selected_window, Some(first_window()));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
                acquire_observed_window(
                    &harness.server,
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step();

            let (mirrored, rectangle, visible) = tiled_windows(&harness.latest.monitors[0].layout)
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
            project(&mut harness, &mut scene);
            let Some(NativeRepresentation::Mirror {
                source,
                source_size,
                scale,
                ..
            }) = displayed_mirror(&scene, mirrored)
            else {
                panic!("the clipped tile is mirrored");
            };
            assert_eq!(*source_size, rectangle.size());
            assert_eq!(
                source.x().value(),
                visible.x().value() - rectangle.x().value()
            );
            assert_eq!(
                source.y().value(),
                visible.y().value() - rectangle.y().value()
            );
            assert_eq!(*scale, 2.0);
            assert_ne!(harness.windows.frame(mirrored).position(), rectangle.position());
            assert_eq!(harness.windows.frame(mirrored).size(), rectangle.size());

            let mut scaled_primary = primary.clone();
            scaled_primary.scale = Some(1.5);
            harness.handle().apply_monitors(
                vec![scaled_primary.clone(), secondary_monitor(1200, 2.0)],
                scaled_primary.handle,
            );
            harness.step();
            project(&mut harness, &mut scene);
            let Some(NativeRepresentation::Mirror { scale, .. }) = displayed_mirror(&scene, mirrored)
            else {
                panic!("the rescaled tile stays mirrored");
            };
            assert_eq!(*scale, 1.5);

            harness.handle().apply_monitors(
                vec![scaled_primary.clone(), secondary_monitor(2400, 2.0)],
                scaled_primary.handle,
            );
            harness.step();
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, mirrored).is_none());
            assert_eq!(harness.windows.frame(mirrored), rectangle);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
                acquire_observed_window(
                    &harness.server,
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step();
            harness
                .apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' } } } } } } }");

            let ordinary_edge = tiled_windows(&harness.latest.monitors[0].layout).iter()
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
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, ordinary_edge).is_none());

            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            let top_clipped = tiled_windows(&harness.latest.monitors[0].layout).iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if visible_rectangle.y() > rectangle.y() => Some(*id),
                    _ => None,
                })
                .expect("Core publishes a top-clipped tile after scrolling to the lower window");
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, top_clipped).is_some());

            let ids = [first_window(), second_window(), WindowHandle::new(43)];
            harness.shutdown();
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
                acquire_observed_window(
                    &harness.server,
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step();
            let (crossing, rectangle) = tiled_windows(&harness.latest.monitors[0].layout).iter()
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
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, crossing).is_some());

            let center = rectangle.x().value() + rectangle.width().value() as i32 / 2;
            let mut adjacent = secondary_monitor(center, 2.0);
            adjacent.bounds.x = FractionalCoordinate::new(f64::from(center));
            adjacent.work_area = PixelRect::new(center, 20, 1200, 780);
            harness
                .handle()
                .apply_monitors(vec![primary.clone(), adjacent], primary.handle);
            harness.step();
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, crossing).is_some());

            harness.handle().apply_monitors(
                vec![primary.clone(), secondary_monitor(2400, 2.0)],
                primary.handle,
            );
            harness.step();
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, crossing).is_none());
            assert_eq!(harness.windows.frame(crossing), rectangle);

            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
                acquire_observed_window(
                    &harness.server,
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step();
            harness
                .apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' }, { title = 'Document 43' }, { title = 'Document 44' } } } } } } }");

            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            assert!(ids.iter().all(|id| displayed_mirror(&scene, *id).is_none()));
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            project(&mut harness, &mut scene);
            let (clipped, initial_source) = ids
                .iter()
                .find_map(|id| match displayed_mirror(&scene, *id) {
                    Some(NativeRepresentation::Mirror { source, .. }) => Some((*id, *source)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("a clipped tile: {:?}", harness.latest.monitors[0].layout));
            let full_rectangle = tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *id == clipped => Some(*rectangle),
                    _ => None,
                })
                .unwrap();
            let parked = harness.windows.frame(clipped);

            harness.update_native_focus(Some(clipped));
            harness.clock();
            project(&mut harness, &mut scene);
            assert!(displayed_mirror(&scene, clipped).is_none());
            assert_eq!(harness.windows.frame(clipped), full_rectangle);
            harness.update_native_focus(None);
            harness.clock();
            project(&mut harness, &mut scene);
            assert!(matches!(
                displayed_mirror(&scene, clipped),
                Some(NativeRepresentation::Mirror { source, .. }) if *source == initial_source
            ));
            assert_eq!(harness.windows.frame(clipped), parked);

            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Up,
            });
            harness.step();
            project(&mut harness, &mut scene);
            assert!(ids.iter().all(|id| displayed_mirror(&scene, *id).is_none()));
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            project(&mut harness, &mut scene);
            assert!(matches!(
                displayed_mirror(&scene, clipped),
                Some(NativeRepresentation::Mirror { source, .. }) if *source == initial_source
            ));
            assert_eq!(harness.windows.frame(clipped), parked);

            let hidden = first_window();
            let hidden_rectangle = tiled_windows(&harness.latest.monitors[0].layout).iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *id == hidden => Some(*rectangle),
                    _ => None,
                })
                .expect("the tile is visible before scrolling it completely away");
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            assert!(
                tiled_windows(&harness.latest.monitors[0].layout).iter()
                    .all(|(id, _)| *id != hidden),
                "Core omits a tile whose visible region is empty"
            );
            project(&mut harness, &mut scene);
            assert!(displayed_entry(&scene, hidden).is_none());
            assert_ne!(harness.windows.frame(hidden), hidden_rectangle);

            harness.update_native_focus(Some(hidden));
            harness.clock();
            project(&mut harness, &mut scene);
            assert!(displayed_entry(&scene, hidden).is_none());
            assert_ne!(harness.windows.frame(hidden), hidden_rectangle);

            for _ in 0..2 {
                harness.handle().handle_action(Action::Focus {
                    target: FocusTarget::Up,
                });
                harness.step();
            }
            let restored_rectangle = tiled_windows(&harness.latest.monitors[0].layout).iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if *id == hidden && !visible_rectangle.is_empty() => Some(*rectangle),
                    _ => None,
                })
                .expect("Core publishes the restored tile with a visible region");
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(hidden));
            assert_eq!(harness.windows.frame(hidden), restored_rectangle);
            assert!(real_tile_radius(&scene, hidden).is_some());
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn empty_primary_work_area_preserves_monitor_bounds_and_scale() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut primary = primary_monitor();
            primary.work_area = PixelRect::new(0, 0, 0, 0);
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
            project(&mut harness, &mut scene);
            let published = scene.logical().unwrap();
            let monitor = |handle| {
                published
                    .monitors
                    .iter()
                    .find(|monitor| monitor.handle == handle)
                    .unwrap()
            };

            assert_eq!(published.focused_monitor, primary.handle);
            assert!(monitor(primary.handle).work_area.is_empty());
            assert_eq!(monitor(primary.handle).bounds, primary.bounds);
            assert_eq!(monitor(primary.handle).scale, Some(1.5));
            assert_eq!(monitor(secondary.handle).scale, Some(2.0));
            assert_eq!(monitor(secondary.handle).bounds, secondary.bounds);
            assert!(published.windows.is_empty());
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
                    harness.now(),
                    None,
                    None,
                ),
            ));
            harness.step();
            assert!(!harness.latest.windows.contains_key(&first_window()));
            assert!(harness.take_presentations().into_iter().all(|command| {
                !matches!(
                    command,
                    ShellCommand::NativePresentation(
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
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
            acquire_observed_window(
                &harness.server,
                observation,
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(true),
                    harness.now(),
                    None,
                    None,
                ),
            ));
            harness.step();
            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            assert_eq!(displayed_fullscreen(&scene), Some(first_window()));

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(false),
                    harness.now(),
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
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::new(16.0))
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn non_settable_completion_is_tracked_but_unmanaged_by_default() {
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
            rejected.size_settable = Some(false);
            rejected.corner_radius = Some(FractionalLength::new(8.0));
            acquire_observed_window(
                &harness.server,
                rejected.clone(),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: inventory(rejected, harness.now()),
            });
            harness.step();

            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            assert!(!harness.latest.windows.contains_key(&first_window()));
            assert!(harness.server.contains_window(first_window()));
            assert!(scene.native_appearance(&first_window()).is_some());
            assert!(displayed_entry(&scene, first_window()).is_none());
            assert_eq!(harness.windows.frame(first_window()), INITIAL);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn accepted_radius_changes_reach_real_scene_without_losing_focus() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = two_windows().await;
            harness.advance(Duration::from_millis(500));
            harness.notification(focus(first_window()));
            harness.step();
            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::new(16.0))
            );

            let mut observation =
                observed_window(first_window(), harness.windows.frame(first_window()));
            observation.corner_radius = Some(FractionalLength::new(4.0));
            harness.notification(WindowNotification::AppWindows(AppObservation::new(
                PROCESS_ID,
                vec![observation],
                Default::default(),
                Default::default(),
                harness.now(),
            )));
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::new(4.0))
            );
            assert!(matches!(
                displayed_entry(&scene, first_window()),
                Some(WorkspaceEntry::Tiling {
                    is_highlighted: true,
                    ..
                })
            ));
            assert_eq!(harness.latest.selected_window, Some(first_window()));

            let mut missing =
                observed_window(first_window(), harness.windows.frame(first_window()));
            missing.corner_radius = None;
            harness.notification(WindowNotification::AppWindows(AppObservation::new(
                PROCESS_ID,
                vec![missing],
                Default::default(),
                Default::default(),
                harness.now(),
            )));
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::new(4.0))
            );

            harness.advance(Duration::from_millis(210));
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
                    app: inventory(invalid, harness.now()),
                });
                harness.step();
                project(&mut harness, &mut scene);
                assert_eq!(
                    real_tile_radius(&scene, first_window()),
                    Some(FractionalLength::new(4.0)),
                    "{missing} observation changed the published radius"
                );
            }

            let mut zero = observed_window(first_window(), harness.windows.frame(first_window()));
            zero.corner_radius = Some(FractionalLength::ZERO);
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: inventory(zero, harness.now()),
            });
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::ZERO)
            );

            harness.handle().handle_action(workspace("other"));
            harness.step();
            project(&mut harness, &mut scene);
            assert!(
                [first_window(), second_window()]
                    .iter()
                    .all(|id| displayed_entry(&scene, *id).is_none())
            );
            harness.advance(Duration::from_millis(210));
            let mut hidden = observed_window(first_window(), harness.windows.frame(first_window()));
            hidden.corner_radius = Some(FractionalLength::new(8.0));
            harness.notification(WindowNotification::AppWindows(inventory(
                hidden,
                harness.now(),
            )));
            harness.step();
            project(&mut harness, &mut scene);
            assert!(
                [first_window(), second_window()]
                    .iter()
                    .all(|id| displayed_entry(&scene, *id).is_none())
            );
            harness.handle().handle_action(workspace("0"));
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::ZERO)
            );

            harness.advance(Duration::from_millis(210));
            harness.windows.minimize_externally(first_window());
            let mut minimized =
                observed_window(first_window(), harness.windows.frame(first_window()));
            minimized.minimized = AttributeOutcome::Value(true);
            harness.notification(WindowNotification::AppWindows(inventory(
                minimized,
                harness.now(),
            )));
            harness.step();
            assert!(harness.latest.windows[&first_window()].minimized);
            project(&mut harness, &mut scene);
            assert!(displayed_entry(&scene, first_window()).is_none());
            let mut ignored =
                observed_window(first_window(), harness.windows.frame(first_window()));
            ignored.corner_radius = Some(FractionalLength::new(2.0));
            harness.notification(WindowNotification::AppWindows(inventory(
                ignored,
                harness.now(),
            )));
            harness.step();
            harness.windows.unminimize(first_window()).unwrap();
            harness.notification(WindowNotification::AppWindows(inventory(
                observed_window(first_window(), harness.windows.frame(first_window())),
                harness.now(),
            )));
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::ZERO)
            );

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(true),
                    harness.now(),
                    None,
                    None,
                ),
            ));
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(displayed_fullscreen(&scene), Some(first_window()));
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
                        harness.now(),
                        position,
                        size,
                    ),
                ));
                harness.step();
                assert_eq!(
                    harness.latest.windows[&first_window()].display_mode,
                    Some(dome_core::DisplayMode::Fullscreen)
                );
                project(&mut harness, &mut scene);
                assert_eq!(displayed_fullscreen(&scene), Some(first_window()));
            }
            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    first_window(),
                    PROCESS_ID,
                    Some(false),
                    harness.now(),
                    Some((
                        FractionalCoordinate::new(0.0),
                        FractionalCoordinate::new(20.0),
                    )),
                    Some((FractionalLength::new(1200.0), FractionalLength::new(780.0))),
                ),
            ));
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(
                real_tile_radius(&scene, first_window()),
                Some(FractionalLength::ZERO)
            );

            harness.notification(WindowNotification::WindowRemoved(first_window()));
            harness.step();
            project(&mut harness, &mut scene);
            assert!(scene.native_appearance(&first_window()).is_none());
            assert!(!harness.latest.windows.contains_key(&first_window()));
            harness.shutdown();
        })
        .await;
}
