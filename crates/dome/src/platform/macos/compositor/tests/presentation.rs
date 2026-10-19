use std::time::Duration;

use dome_core::{
    Dimension, FractionalCoordinate, FractionalLength, Logical, MonitorHandle, PixelRect,
    ReportedMonitor, WindowHandle, WorkspaceEntry,
};
use tokio::time::Instant;

use super::{
    AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor, tiled_windows,
};
use crate::action::{Action, FocusTarget, ToggleTarget};
use crate::platform::animation::{RectanglePairAnimation, RectangleProgress};
use crate::platform::macos::appkit::tests::ShellCommand;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::overlays::scene::tests::dimension_to_ns_rect_cocoa;
use crate::platform::macos::overlays::scene::{
    NativeAppearanceUpdate, NativeRepresentation, OverlayScene,
};
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{
    AppObservation, NativeFullscreenObservation, SimulatedWindowServer, WindowNotification,
};
use crate::platform::scene::{DesktopShellSceneUpdate, ProxyGeometry, TabBandGeometry};

fn first_window() -> WindowHandle {
    WindowHandle::new(41)
}

fn second_window() -> WindowHandle {
    WindowHandle::new(42)
}

fn third_window() -> WindowHandle {
    WindowHandle::new(43)
}

fn fourth_window() -> WindowHandle {
    WindowHandle::new(44)
}

fn inventory(
    window: crate::platform::macos::window_server::WindowObservation,
    read_started_at: Instant,
) -> AppObservation {
    AppObservation {
        pid: PROCESS_ID,
        listed: vec![window.clone()],
        requested: [(window.id, window.clone())].into(),
        requested_ids: [window.id].into(),
        read_started_at,
    }
}

fn focus(id: WindowHandle) -> WindowNotification {
    WindowNotification::Focus {
        id,
        minimized: false,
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

#[tokio::test(flavor = "current_thread")]
async fn queued_publications_relay_in_order_and_idle_clock_is_silent() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = first_window();
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { workspaces = { '0', 'other' }, border_size = 0, minimum_width = 1, minimum_height = 1 }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
            harness.deliver_notifications();
            harness.step();
            harness.take_presentations();
            harness.windows.take_submissions();

            harness.handle().handle_action(Action::Close);
            let command_publication = harness.core.step(harness.now());
            harness.handle().handle_action(workspace("other"));
            let final_publication = harness.core.step(harness.now());
            harness.latest = final_publication.state.clone();
            harness.clock();

            let mut scene = OverlayScene::new();
            let mut relayed_workspaces = Vec::new();
            for command in harness.take_presentations() {
                if let ShellCommand::SceneUpdate(update) = command {
                    if let crate::platform::scene::DesktopShellSceneUpdate::LogicalPublication(
                        state,
                    ) = &update
                    {
                        relayed_workspaces.push(state.focused_workspace);
                    }
                    scene.apply_scene_update(update);
                }
            }
            assert_eq!(
                relayed_workspaces,
                [
                    command_publication.state.focused_workspace,
                    final_publication.state.focused_workspace,
                ]
            );
            assert_ne!(relayed_workspaces[0], relayed_workspaces[1]);
            assert_eq!(
                scene.publication().unwrap().focused_workspace,
                final_publication.state.focused_workspace
            );
            assert_eq!(
                harness
                    .windows
                    .take_submissions()
                    .into_iter()
                    .filter(|submission| *submission == (id, "close"))
                    .count(),
                1
            );

            harness.clock();
            assert!(harness.take_presentations().into_iter().all(|command| {
                !matches!(command, ShellCommand::SceneUpdate(_))
            }));
            harness.shutdown();
        })
        .await;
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
    scene: &mut OverlayScene,
) -> crate::platform::macos::overlays::OverlayPlacements {
    scene.apply_scene_update(DesktopShellSceneUpdate::LogicalPublication(
        harness.latest.clone(),
    ));
    apply_presentations(harness, scene);
    overlay_placements(&harness.latest, scene)
}

fn apply_presentations(harness: &mut CompositorHarness, scene: &mut OverlayScene) {
    for command in harness.take_presentations() {
        match command {
            ShellCommand::NativePresentation(update) => scene.update_native_appearance(update),
            ShellCommand::SceneUpdate(update) => scene.apply_scene_update(update),
            _ => {}
        }
    }
}

fn calculated_proxies(harness: &mut CompositorHarness) -> Vec<Vec<ProxyGeometry<Logical>>> {
    harness
        .take_presentations()
        .into_iter()
        .filter_map(|command| match command {
            ShellCommand::SceneUpdate(DesktopShellSceneUpdate::CalculatedGeometry {
                proxies,
                ..
            }) => Some(proxies),
            _ => None,
        })
        .collect()
}

type CalculatedGeometrySets = (Vec<ProxyGeometry<Logical>>, Vec<TabBandGeometry<Logical>>);

fn assert_publication_matches(
    actual: &dome_core::PublishedState<Logical>,
    expected: &dome_core::PublishedState<Logical>,
) {
    assert_eq!(actual.appearance.theme, expected.appearance.theme);
    assert_eq!(actual.appearance.font, expected.appearance.font);
    assert_eq!(actual.animation_enabled, expected.animation_enabled);
    assert_eq!(actual.monitors, expected.monitors);
    assert_eq!(actual.workspaces, expected.workspaces);
    assert_eq!(actual.selected_window, expected.selected_window);
    assert_eq!(actual.focused_monitor, expected.focused_monitor);
    assert_eq!(actual.focused_workspace, expected.focused_workspace);
    assert_eq!(actual.windows.len(), expected.windows.len());
    for (window, expected_window) in &expected.windows {
        let actual_window = &actual.windows[window];
        assert_eq!(actual_window.workspace, expected_window.workspace);
        assert_eq!(actual_window.display_mode, expected_window.display_mode);
        assert_eq!(actual_window.minimized, expected_window.minimized);
        assert_eq!(actual_window.urgent, expected_window.urgent);
        assert_eq!(
            actual_window.metadata.app_name(),
            expected_window.metadata.app_name()
        );
        assert_eq!(
            actual_window.metadata.title(),
            expected_window.metadata.title()
        );
        assert_eq!(
            actual_window.metadata.bundle_id(),
            expected_window.metadata.bundle_id()
        );
        assert_eq!(
            actual_window.metadata.executable_path(),
            expected_window.metadata.executable_path()
        );
        assert_eq!(
            actual_window.metadata.to_string(),
            expected_window.metadata.to_string()
        );
        assert_eq!(
            format!("{:?}", actual_window.metadata),
            format!("{:?}", expected_window.metadata)
        );
    }
}

fn calculated_geometry(
    harness: &mut CompositorHarness,
    scene: &mut OverlayScene,
) -> Vec<CalculatedGeometrySets> {
    harness
        .take_presentations()
        .into_iter()
        .filter_map(|command| match command {
            ShellCommand::SceneUpdate(DesktopShellSceneUpdate::CalculatedGeometry {
                proxies,
                tab_bands,
            }) => {
                scene.apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                    proxies: proxies.clone(),
                    tab_bands: tab_bands.clone(),
                });
                Some((proxies, tab_bands))
            }
            ShellCommand::SceneUpdate(update) => {
                scene.apply_scene_update(update);
                None
            }
            ShellCommand::NativePresentation(update) => {
                scene.update_native_appearance(update);
                None
            }
            _ => None,
        })
        .collect()
}

fn calculated_tab_bands(
    harness: &mut CompositorHarness,
    scene: &mut OverlayScene,
) -> Vec<Vec<TabBandGeometry<Logical>>> {
    calculated_geometry(harness, scene)
        .into_iter()
        .map(|(_, tab_bands)| tab_bands)
        .collect()
}

fn assert_native_submission_count(
    harness: &CompositorHarness,
    window: WindowHandle,
    expected: usize,
) {
    let submissions = harness.windows.take_submissions();
    let actual = submissions
        .iter()
        .filter(|(submitted, _)| *submitted == window)
        .count();
    assert_eq!(
        actual, expected,
        "unexpected proxy-source submissions: {submissions:?}"
    );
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
    for id in [first_window(), second_window()] {
        acquire_observed_window(
            &harness.server,
            &harness.windows,
            observed_window(id, INITIAL),
        );
    }
    harness.deliver_notifications();
    harness.step();
    harness
}

#[tokio::test(flavor = "current_thread")]
async fn tab_band_animation_tracks_shell_geometry_and_retires_on_omission() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [first_window(), second_window()];
            let mut harness = CompositorHarness::start_with_animation(
                "return { workspaces = { '0', 'other' }, animation_enabled = true, border_size = 10, layout = 'master', minimum_width = 1, minimum_height = 1 }",
                vec![primary_monitor()],
                SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL))),
                true,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.apply_layout_source("return { Primary = { ['0'] = { layout = 'master', master = { display = 'tabbed' }, master_count = 2 } } }");
            harness.advance(Duration::from_millis(180));
            harness.clock();

            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            let initial_container = match &harness.latest.monitors[0].layout {
                dome_core::MonitorLayout::Tiled { tabbed_containers, .. } => {
                    tabbed_containers.first().unwrap().clone()
                }
                dome_core::MonitorLayout::Fullscreen { .. } => panic!("expected tabbed layout"),
            };
            let initial_pair = (
                initial_container.tab_bar_band,
                initial_container.visible_tab_bar_band,
            );
            let initial_placement = &scene.render_inputs().unwrap().tabs[&initial_container.id];
            let initial_frame = initial_placement.native_frame;

            let proxy_window = ids[0];
            let original_appearance = scene.native_appearance(&proxy_window).unwrap().clone();
            let native_full = PixelRect::new(40, 50, 700, 500);
            let native_visible = PixelRect::new(70, 80, 500, 300);
            let mut proxy_appearance = original_appearance.clone();
            proxy_appearance.representation = NativeRepresentation::Mirror {
                rectangle: native_visible,
                source: PixelRect::new(30, 30, 500, 300),
                source_size: native_full.size(),
                scale: 1.0,
                floating: false,
            };
            scene.update_native_appearance(NativeAppearanceUpdate::Changed {
                window: proxy_window,
                appearance: proxy_appearance,
            });
            let supplied_full = PixelRect::new(120, 140, 800, 600);
            let supplied_visible = PixelRect::new(180, 190, 620, 430);
            let supplied_band_full = PixelRect::new(
                initial_pair.0.x().value() + 20,
                initial_pair.0.y().value() + 30,
                initial_pair.0.width().value(),
                initial_pair.0.height().value(),
            );
            let supplied_band_visible = PixelRect::new(
                initial_pair.1.x().value() + 20,
                initial_pair.1.y().value() + 30,
                initial_pair.1.width().value(),
                initial_pair.1.height().value(),
            );
            scene.apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                proxies: vec![ProxyGeometry {
                    window: proxy_window,
                    full: supplied_full,
                    visible: supplied_visible,
                }],
                tab_bands: vec![TabBandGeometry {
                    container: initial_container.id,
                    full: supplied_band_full,
                    visible: supplied_band_visible,
                }],
            });
            let supplied_inputs = scene.render_inputs().unwrap();
            let supplied_tab = &supplied_inputs.tabs[&initial_container.id];
            assert_eq!(
                supplied_tab.native_frame,
                dimension_to_ns_rect_cocoa(
                    harness.latest.monitors[0].bounds.height,
                    supplied_band_visible.to_dimension(),
                )
            );
            assert_eq!(
                supplied_tab.content.canvas_size,
                supplied_band_full.to_dimension().size()
            );
            assert_eq!(
                supplied_tab.content.surface_size,
                supplied_band_visible.to_dimension().size()
            );
            let supplied_overlays = overlay_placements(&harness.latest, &scene);
            let supplied_mirror = &supplied_overlays.mirrors()[&proxy_window];
            assert_eq!(supplied_mirror.source_size(), supplied_full.size());
            assert_eq!(
                supplied_mirror.source(),
                PixelRect::new(60, 50, 620, 430).to_dimension()
            );
            assert_eq!(
                supplied_mirror.border_frame().unwrap(),
                Dimension::new(
                    FractionalCoordinate::new(170.0),
                    FractionalCoordinate::new(170.0),
                    FractionalLength::new(640.0),
                    FractionalLength::new(450.0),
                )
            );
            let real_window = ids
                .into_iter()
                .find(|window| *window != proxy_window)
                .unwrap();
            assert_eq!(
                scene.native_appearance(&real_window).unwrap().actual_frame,
                INITIAL
            );

            scene.apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                proxies: Vec::new(),
                tab_bands: Vec::new(),
            });
            let fallback_inputs = scene.render_inputs().unwrap();
            assert_eq!(
                fallback_inputs.tabs[&initial_container.id].native_frame,
                initial_frame
            );
            assert_eq!(
                fallback_inputs.tabs[&initial_container.id]
                    .content
                    .canvas_size,
                initial_pair.0.to_dimension().size()
            );
            let fallback_overlays = overlay_placements(&harness.latest, &scene);
            let fallback_mirror = &fallback_overlays.mirrors()[&proxy_window];
            assert_eq!(fallback_mirror.source_size(), native_full.size());
            assert_eq!(
                fallback_mirror.source(),
                PixelRect::new(30, 30, 500, 300).to_dimension()
            );
            scene.update_native_appearance(NativeAppearanceUpdate::Changed {
                window: proxy_window,
                appearance: original_appearance,
            });

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { workspaces = { '0', 'other' }, animation_enabled = true, border_size = 10, layout = 'master', minimum_width = 1, minimum_height = 1, reserved_area = function() return { top = 100 } end }".into(),
            );
            let started_at = harness.now();
            harness.handle().reload();
            harness.step();
            let first_frames = calculated_tab_bands(&mut harness, &mut scene);
            let target_container = match &harness.latest.monitors[0].layout {
                dome_core::MonitorLayout::Tiled { tabbed_containers, .. } => {
                    tabbed_containers.first().unwrap().clone()
                }
                dome_core::MonitorLayout::Fullscreen { .. } => panic!("expected tabbed layout"),
            };
            let target_pair = (
                target_container.tab_bar_band,
                target_container.visible_tab_bar_band,
            );
            assert_ne!(target_pair, initial_pair);
            assert!(first_frames.iter().flatten().any(|geometry| {
                geometry.container == initial_container.id
                    && (geometry.full, geometry.visible) == initial_pair
            }));
            assert!(!first_frames.iter().flatten().any(|geometry| {
                geometry.container == initial_container.id
                    && (geometry.full, geometry.visible) == target_pair
            }));

            harness.advance(Duration::from_millis(90));
            harness.clock();
            let frames = calculated_tab_bands(&mut harness, &mut scene);
            let midpoint = frames
                .iter()
                .flatten()
                .find(|geometry| geometry.container == initial_container.id)
                .unwrap();
            let expected = RectanglePairAnimation::start(
                initial_pair.0,
                initial_pair.1,
                target_pair.0,
                target_pair.1,
                started_at,
            )
            .frame(harness.now());
            let expected_pair = (
                match expected.0 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
                match expected.1 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
            );
            assert_eq!((midpoint.full, midpoint.visible), expected_pair);
            let midpoint_tab = &scene.render_inputs().unwrap().tabs[&initial_container.id];
            assert_eq!(midpoint_tab.content.surface_size, midpoint.visible.to_dimension().size());
            assert_eq!(midpoint_tab.content.canvas_size, midpoint.full.to_dimension().size());
            assert_eq!(
                midpoint_tab.content.is_highlighted,
                target_container.is_highlighted
            );
            assert_eq!(
                midpoint_tab.native_frame,
                dimension_to_ns_rect_cocoa(
                    harness.latest.monitors[0].bounds.height,
                    midpoint.visible.to_dimension(),
                )
            );

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { workspaces = { '0', 'other' }, animation_enabled = false, border_size = 10, layout = 'master', minimum_width = 1, minimum_height = 1, reserved_area = function() return { top = 100 } end }".into(),
            );
            harness.handle().reload();
            harness.step();
            let disabled = calculated_tab_bands(&mut harness, &mut scene);
            assert!(disabled.iter().flatten().any(|geometry| {
                geometry.container == initial_container.id
                    && (geometry.full, geometry.visible) == target_pair
            }));
            harness.clock();
            let after_disable = calculated_tab_bands(&mut harness, &mut scene);
            let mut disable_sequence = disabled;
            disable_sequence.extend(after_disable);
            let exact_index = disable_sequence
                .iter()
                .position(|bands| {
                    bands.iter().any(|geometry| {
                        geometry.container == initial_container.id
                            && (geometry.full, geometry.visible) == target_pair
                    })
                })
                .unwrap();
            harness.clock();
            disable_sequence.extend(calculated_tab_bands(&mut harness, &mut scene));
            assert!(disable_sequence[exact_index + 1..]
                .iter()
                .any(Vec::is_empty));

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { workspaces = { '0', 'other' }, animation_enabled = true, border_size = 30, layout = 'master', minimum_width = 1, minimum_height = 1, reserved_area = function() return { top = 200 } end }".into(),
            );
            harness.handle().reload();
            harness.step();
            calculated_tab_bands(&mut harness, &mut scene);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            calculated_tab_bands(&mut harness, &mut scene);

            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.core.step(harness.now());
            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { workspaces = { '0', 'other' }, animation_enabled = true, border_size = 50, layout = 'master', minimum_width = 1, minimum_height = 1, reserved_area = function() return { top = 300 } end }".into(),
            );
            harness.handle().reload();
            harness.core.run_ready_batch(harness.now()).unwrap().unwrap();
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            let returned = harness.core.step(harness.now());
            harness.latest = returned.state.clone();
            harness.clock();
            let reuse_sets = calculated_tab_bands(&mut harness, &mut scene);
            let returned_container = match &harness.latest.monitors[0].layout {
                dome_core::MonitorLayout::Tiled { tabbed_containers, .. } => {
                    tabbed_containers.first().unwrap()
                }
                dome_core::MonitorLayout::Fullscreen { .. } => panic!("expected returned tabs"),
            };
            assert!(reuse_sets.iter().flatten().all(|geometry| {
                geometry.container != initial_container.id
                    || (geometry.full, geometry.visible)
                        == (
                            returned_container.tab_bar_band,
                            returned_container.visible_tab_bar_band,
                        )
            }));
            assert_eq!(returned_container.id, initial_container.id);
            assert_ne!(
                (returned_container.tab_bar_band, returned_container.visible_tab_bar_band),
                target_pair
            );
            let returned_tab = &scene.render_inputs().unwrap().tabs[&returned_container.id];
            assert_eq!(
                (
                    returned_tab.native_frame.size.width,
                    returned_tab.native_frame.size.height,
                ),
                (
                    returned_container.visible_tab_bar_band.width().value() as f64,
                    returned_container.visible_tab_bar_band.height().value() as f64,
                )
            );
            assert_eq!(
                returned_tab.content.canvas_size,
                returned_container.tab_bar_band.to_dimension().size()
            );
            assert_eq!(
                returned_tab.content.surface_size,
                returned_container.visible_tab_bar_band.to_dimension().size()
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn queued_decoration_targets_and_disable_relay_combined_exact_geometry() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [
                first_window(),
                second_window(),
                third_window(),
                fourth_window(),
            ];
            let mut harness = CompositorHarness::start_with_animation(
                "return { animation_enabled = true, border_size = 10, layout = 'master', minimum_width = 1, minimum_height = 400 }",
                vec![primary_monitor()],
                SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL))),
                true,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.apply_layout_source("return { Primary = { ['0'] = { layout = 'master', master = { display = 'tabbed' }, master_count = 2 } } }");
            harness.handle().set_focus(fourth_window());
            harness.step();
            harness.advance(Duration::from_millis(180));
            harness.clock();
            let mut scene = OverlayScene::new();
            project(&mut harness, &mut scene);
            let initial_container = match &harness.latest.monitors[0].layout {
                dome_core::MonitorLayout::Tiled { tabbed_containers, .. } => {
                    tabbed_containers[0].clone()
                }
                dome_core::MonitorLayout::Fullscreen { .. } => panic!("expected tabs"),
            };
            let initial_pair = (
                initial_container.tab_bar_band,
                initial_container.visible_tab_bar_band,
            );
            let proxy_window = tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if rectangle != visible_rectangle && !visible_rectangle.is_empty() => {
                        Some(*window)
                    }
                    _ => None,
                })
                .expect("master secondary pane supplies a clipped proxy");
            let initial_proxy = tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if *window == proxy_window => Some((*rectangle, *visible_rectangle)),
                    _ => None,
                })
                .unwrap();
            harness.take_presentations();

            let mut queued_publications = Vec::new();
            for top in [20, 40] {
                harness.effects.borrow_mut().files.insert(
                    "compositor-config.lua".into(),
                    format!("return {{ animation_enabled = true, border_size = 10, layout = 'master', minimum_width = 1, minimum_height = 400, reserved_area = function() return {{ top = {top} }} end }}"),
                );
                harness.handle().reload();
                queued_publications.push(harness.core.step(harness.now()).state);
            }
            let latest_publication = queued_publications[1].clone();
            harness.latest = latest_publication.clone();
            let started_at = harness.now();
            harness.clock();

            let commands = harness.take_presentations();
            let scene_updates = commands
                .iter()
                .filter_map(|command| match command {
                    ShellCommand::SceneUpdate(update) => Some(update),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(scene_updates.len(), 3);
            match scene_updates.as_slice() {
                [
                    DesktopShellSceneUpdate::LogicalPublication(first),
                    DesktopShellSceneUpdate::LogicalPublication(second),
                    DesktopShellSceneUpdate::CalculatedGeometry { .. },
                ] => {
                    assert_publication_matches(first, &queued_publications[0]);
                    assert_publication_matches(second, &latest_publication);
                }
                _ => panic!("expected two ordered logical publications before calculated geometry"),
            }
            for command in commands {
                match command {
                    ShellCommand::SceneUpdate(update) => scene.apply_scene_update(update),
                    ShellCommand::NativePresentation(update) => scene.update_native_appearance(update),
                    _ => {}
                }
            }
            assert_publication_matches(scene.publication().unwrap(), &latest_publication);

            let latest_container = match &latest_publication.monitors[0].layout {
                dome_core::MonitorLayout::Tiled { tabbed_containers, .. } => {
                    tabbed_containers[0].clone()
                }
                dome_core::MonitorLayout::Fullscreen { .. } => panic!("expected tabs"),
            };
            let latest_pair = (
                latest_container.tab_bar_band,
                latest_container.visible_tab_bar_band,
            );
            let latest_proxy = tiled_windows(&latest_publication.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if *window == proxy_window => Some((*rectangle, *visible_rectangle)),
                    _ => None,
                })
                .unwrap();
            assert_ne!(latest_pair, initial_pair);
            assert_ne!(latest_proxy, initial_proxy);

            harness.advance(Duration::from_millis(90));
            harness.clock();
            let midpoint_sets = calculated_geometry(&mut harness, &mut scene);
            let (midpoint_proxies, midpoint_bands) = midpoint_sets.last().unwrap();
            let midpoint_band = midpoint_bands
                .iter()
                .find(|geometry| geometry.container == initial_container.id)
                .unwrap();
            let expected_band = RectanglePairAnimation::start(
                initial_pair.0,
                initial_pair.1,
                latest_pair.0,
                latest_pair.1,
                started_at,
            )
            .frame(harness.now());
            assert_eq!(
                (midpoint_band.full, midpoint_band.visible),
                (
                    match expected_band.0 {
                        RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                    },
                    match expected_band.1 {
                        RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                    },
                )
            );
            assert!(midpoint_proxies.iter().any(|geometry| {
                geometry.window == proxy_window
                    && (geometry.full, geometry.visible) != latest_proxy
            }));

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = false, border_size = 10, layout = 'master', minimum_width = 1, minimum_height = 400, reserved_area = function() return { top = 40 } end }".into(),
            );
            harness.handle().reload();
            harness.step();
            let disabled_sets = calculated_geometry(&mut harness, &mut scene);
            assert!(disabled_sets.iter().any(|(proxies, bands)| {
                proxies.iter().any(|geometry| {
                    geometry.window == proxy_window
                        && (geometry.full, geometry.visible) == latest_proxy
                }) && bands.iter().any(|geometry| {
                    geometry.container == initial_container.id
                        && (geometry.full, geometry.visible) == latest_pair
                })
            }));
            harness.clock();
            harness.clock();
            assert!(calculated_geometry(&mut harness, &mut scene)
                .iter()
                .any(|(proxies, bands)| proxies.is_empty() && bands.is_empty()));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn supplied_proxy_overrides_animate_crop_and_repark_source_for_changed_targets() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let ids = [first_window(), second_window(), WindowHandle::new(43)];
            let mut harness = CompositorHarness::start_with_animation(
                "return { animation_enabled = true, border_size = 10, layout = 'scrolling', minimum_height = 400 }",
                vec![primary_monitor(), secondary_monitor(1200, 2.0)],
                SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL))),
                true,
            )
            .await;
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness.windows.take_submissions();
            harness
                .apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' }, { title = 'Document 43' } } } } } } }");
            harness.windows.take_submissions();
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            let mirrored = tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if rectangle != visible_rectangle && !visible_rectangle.is_empty() => Some(*id),
                    _ => None,
                })
                .expect("scrolling layout publishes a clipped proxy");
            let park_submissions = harness.windows.take_submissions();
            assert_eq!(
                park_submissions
                    .iter()
                    .filter(|(window, operation)| *window == mirrored && *operation == "set_frame")
                    .count(),
                1
            );
            let first_target = tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *window == mirrored => {
                        Some(*rectangle)
                    }
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                harness.windows.frame(mirrored).position(),
                PixelRect::new(2399, 799, 1, 1).position()
            );
            assert_eq!(harness.windows.frame(mirrored).size(), first_target.size());

            let mut scene = OverlayScene::new();
            let initial = project(&mut harness, &mut scene);
            let mirror = &initial.mirrors()[&mirrored];
            assert!(matches!(
                scene.native_appearance(&mirrored).unwrap().representation,
                NativeRepresentation::Mirror { .. }
            ));
            let parked = harness.windows.frame(mirrored);
            assert_native_submission_count(&harness, mirrored, 0);

            let target_full = PixelRect::new(120, 100, 800, 600);
            let target_visible = PixelRect::new(180, 140, 620, 430);
            scene.apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                tab_bands: Vec::new(),
                proxies: vec![ProxyGeometry {
                    window: mirrored,
                    full: target_full,
                    visible: target_visible,
                }],
            });
            let supplied = overlay_placements(&harness.latest, &scene);
            let supplied_mirror = &supplied.mirrors()[&mirrored];
            assert_eq!(supplied_mirror.border().unwrap().id(), mirrored);
            assert_eq!(
                (
                    supplied_mirror.cocoa_frame().origin.x,
                    supplied_mirror.cocoa_frame().origin.y,
                    supplied_mirror.cocoa_frame().size.width,
                    supplied_mirror.cocoa_frame().size.height,
                ),
                (180.0, 230.0, 620.0, 430.0)
            );
            assert_eq!(
                supplied_mirror.border_frame().unwrap(),
                Dimension::new(
                    FractionalCoordinate::new(170.0),
                    FractionalCoordinate::new(220.0),
                    FractionalLength::new(640.0),
                    FractionalLength::new(450.0),
                )
            );
            assert_eq!(supplied_mirror.source_size(), target_full.size());
            assert_eq!(
                supplied_mirror.source(),
                PixelRect::new(60, 40, 620, 430).to_dimension()
            );
            assert_eq!(supplied_mirror.scale(), mirror.scale());
            assert!(!supplied_mirror.is_floating());

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 10, layout = 'scrolling', minimum_height = 500 }".into(),
            );
            harness.handle().reload();
            harness.step();
            let second_target = tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *window == mirrored => {
                        Some(*rectangle)
                    }
                    _ => None,
                })
                .unwrap();
            assert_native_submission_count(&harness, mirrored, 1);
            assert_eq!(harness.windows.frame(mirrored).position(), parked.position());
            assert_eq!(harness.windows.frame(mirrored).size(), second_target.size());
            calculated_proxies(&mut harness);
            assert_native_submission_count(&harness, mirrored, 0);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let frames = calculated_proxies(&mut harness);
            let midpoint = frames.last().unwrap().first().unwrap();
            let expected_midpoint = ProxyGeometry {
                window: mirrored,
                full: PixelRect::new(310, -165, 580, 468),
                visible: PixelRect::new(310, 20, 580, 283),
            };
            assert_eq!(midpoint, &expected_midpoint);
            scene.apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                proxies: vec![expected_midpoint],
                tab_bands: Vec::new(),
            });
            let midpoint_placement = overlay_placements(&harness.latest, &scene);
            let midpoint_mirror = &midpoint_placement.mirrors()[&mirrored];
            assert_eq!(
                (
                    midpoint_mirror.cocoa_frame().origin.x,
                    midpoint_mirror.cocoa_frame().origin.y,
                    midpoint_mirror.cocoa_frame().size.width,
                    midpoint_mirror.cocoa_frame().size.height,
                ),
                (310.0, 497.0, 580.0, 283.0)
            );
            assert_eq!(
                midpoint_mirror.border_frame().unwrap(),
                Dimension::new(
                    FractionalCoordinate::new(300.0),
                    FractionalCoordinate::new(487.0),
                    FractionalLength::new(600.0),
                    FractionalLength::new(303.0),
                )
            );
            assert_eq!(harness.windows.frame(mirrored).position(), parked.position());
            assert_native_submission_count(&harness, mirrored, 0);

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = true, border_size = 10, layout = 'scrolling', minimum_height = 600 }".into(),
            );
            harness.handle().reload();
            harness.step();
            let third_target = tiled_windows(&harness.latest.monitors[0].layout)
                .iter()
                .find_map(|(window, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *window == mirrored => {
                        Some(*rectangle)
                    }
                    _ => None,
                })
                .unwrap();
            assert_native_submission_count(&harness, mirrored, 1);
            assert_eq!(harness.windows.frame(mirrored).position(), parked.position());
            assert_eq!(harness.windows.frame(mirrored).size(), third_target.size());
            calculated_proxies(&mut harness);
            assert_native_submission_count(&harness, mirrored, 0);
            harness.advance(Duration::from_millis(90));
            harness.clock();
            let retargeted = calculated_proxies(&mut harness);
            assert_eq!(
                retargeted.last().unwrap().first().unwrap(),
                &ProxyGeometry {
                    window: mirrored,
                    full: PixelRect::new(310, -362, 580, 566),
                    visible: PixelRect::new(310, 20, 580, 184),
                }
            );
            assert_native_submission_count(&harness, mirrored, 0);

            harness.effects.borrow_mut().files.insert(
                "compositor-config.lua".into(),
                "return { animation_enabled = false, border_size = 10, layout = 'scrolling', minimum_height = 600 }".into(),
            );
            harness.handle().reload();
            harness.step();
            let disabled = calculated_proxies(&mut harness);
            let exact = disabled.iter().rev().find_map(|proxies| proxies.first()).unwrap();
            assert_eq!(
                exact,
                &ProxyGeometry {
                    window: mirrored,
                    full: PixelRect::new(310, -390, 580, 580),
                    visible: PixelRect::new(310, 20, 580, 170),
                }
            );
            assert_eq!(harness.windows.frame(mirrored).position(), parked.position());
            assert_native_submission_count(&harness, mirrored, 0);

            harness.clock();
            assert_eq!(calculated_proxies(&mut harness), [Vec::new()]);
            assert_native_submission_count(&harness, mirrored, 0);
            harness.clock();
            assert!(calculated_proxies(&mut harness).is_empty());
            assert_native_submission_count(&harness, mirrored, 0);
            harness.shutdown();
        })
        .await;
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
            let drawing = project(&mut harness, &mut scene);
            let mirror = &drawing.mirrors()[&first_window()];
            assert_eq!(mirror.border().unwrap().id(), first_window());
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
            assert!(!focused.mirrors().contains_key(&first_window()));
            assert_eq!(harness.windows.frame(first_window()), focused_frame);

            harness.notification(focus(second_window()));
            harness.clock();
            let reparking = project(&mut harness, &mut scene);
            assert!(reparking.mirrors().contains_key(&first_window()));
            assert_ne!(harness.windows.frame(first_window()), focused_frame);
            harness.step();

            assert!(
                reparking.mirrors()[&first_window()]
                    .border()
                    .is_some_and(|border| border.id() == first_window())
            );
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
            assert!(!project(&mut harness, &mut scene).borders().is_empty());

            harness.handle().handle_action(workspace("other"));
            harness.step();
            let hidden = project(&mut harness, &mut scene);
            assert!(hidden.borders().is_empty());
            assert!(hidden.mirrors().is_empty());

            harness.handle().handle_action(workspace("0"));
            harness.step();
            let restored = project(&mut harness, &mut scene);
            assert!(!restored.borders().is_empty());
            assert!(scene.native_appearance(&first_window()).is_some());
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
            let focused = project(&mut harness, &mut scene);
            assert!(!focused.mirrors().contains_key(&first_window()));

            harness.update_native_focus(Some(second_window()));
            harness.clock();
            let unfocused = project(&mut harness, &mut scene);
            let mirror = &unfocused.mirrors()[&first_window()];
            assert_eq!(mirror.source_size(), displayed.size());
            assert!(mirror.is_floating());
            assert_ne!(harness.windows.frame(first_window()), displayed);
            assert_eq!(
                harness.windows.frame(first_window()).size(),
                displayed.size()
            );
            assert_eq!(harness.latest.selected_window, Some(first_window()));

            harness.update_native_focus(Some(first_window()));
            harness.clock();
            let refocused = project(&mut harness, &mut scene);
            assert!(!refocused.mirrors().contains_key(&first_window()));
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
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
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
            let drawing = project(&mut harness, &mut scene);
            let mirror = &drawing.mirrors()[&mirrored];
            assert_eq!(mirror.source_size(), rectangle.size());
            assert_eq!(
                mirror.source().x.value(),
                f64::from(visible.x().value() - rectangle.x().value())
            );
            assert_eq!(
                mirror.source().y.value(),
                f64::from(visible.y().value() - rectangle.y().value())
            );
            assert_eq!(mirror.scale(), 2.0);
            assert_ne!(harness.windows.frame(mirrored).position(), rectangle.position());
            assert_eq!(harness.windows.frame(mirrored).size(), rectangle.size());

            let mut scaled_primary = primary.clone();
            scaled_primary.scale = Some(1.5);
            harness.handle().apply_monitors(
                vec![scaled_primary.clone(), secondary_monitor(1200, 2.0)],
                scaled_primary.handle,
            );
            harness.step();
            assert_eq!(project(&mut harness, &mut scene).mirrors()[&mirrored].scale(), 1.5);

            harness.handle().apply_monitors(
                vec![scaled_primary.clone(), secondary_monitor(2400, 2.0)],
                scaled_primary.handle,
            );
            harness.step();
            let separated = project(&mut harness, &mut scene);
            assert!(!separated.mirrors().contains_key(&mirrored));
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
            for id in [first_window(), second_window()] {
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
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
            assert!(!project(&mut harness, &mut scene).mirrors().contains_key(&ordinary_edge));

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
            assert!(project(&mut harness, &mut scene).mirrors().contains_key(&top_clipped));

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
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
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
            assert!(project(&mut harness, &mut scene).mirrors().contains_key(&crossing));

            let center = rectangle.x().value() + rectangle.width().value() as i32 / 2;
            let mut adjacent = secondary_monitor(center, 2.0);
            adjacent.bounds.x = FractionalCoordinate::new(f64::from(center));
            adjacent.work_area = PixelRect::new(center, 20, 1200, 780);
            harness
                .handle()
                .apply_monitors(vec![primary.clone(), adjacent], primary.handle);
            harness.step();
            assert!(project(&mut harness, &mut scene).mirrors().contains_key(&crossing));

            harness.handle().apply_monitors(
                vec![primary.clone(), secondary_monitor(2400, 2.0)],
                primary.handle,
            );
            harness.step();
            assert!(!project(&mut harness, &mut scene).mirrors().contains_key(&crossing));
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
            for id in ids {
                acquire_observed_window(&harness.server, &harness.windows, observed_window(id, INITIAL));
            }
            harness.deliver_notifications();
            harness.step();
            harness
                .apply_layout_source("return { Primary = { ['0'] = { layout = 'scrolling', columns = { { children = { { title = 'Document 41' }, { title = 'Document 42' }, { title = 'Document 43' }, { title = 'Document 44' } } } } } } }");

            let mut scene = OverlayScene::new();
            assert!(project(&mut harness, &mut scene).mirrors().is_empty());
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            let initial = project(&mut harness, &mut scene);
            let (&clipped, mirror) = initial
                .mirrors()
                .iter()
                .next()
                .unwrap_or_else(|| panic!("a clipped tile: {:?}", harness.latest.monitors[0].layout));
            let initial_source = mirror.source();
            let full_rectangle = tiled_windows(&harness.latest.monitors[0].layout).iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling { rectangle, .. } if *id == clipped => Some(*rectangle),
                    _ => None,
                })
                .unwrap();
            let parked = harness.windows.frame(clipped);

            harness.update_native_focus(Some(clipped));
            harness.clock();
            assert!(!project(&mut harness, &mut scene).mirrors().contains_key(&clipped));
            assert_eq!(harness.windows.frame(clipped), full_rectangle);
            harness.update_native_focus(None);
            harness.clock();
            assert_eq!(project(&mut harness, &mut scene).mirrors()[&clipped].source(), initial_source);
            assert_eq!(harness.windows.frame(clipped), parked);

            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Up,
            });
            harness.step();
            assert!(project(&mut harness, &mut scene).mirrors().is_empty());
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            assert_eq!(project(&mut harness, &mut scene).mirrors()[&clipped].source(), initial_source);
            assert_eq!(harness.windows.frame(clipped), parked);

            let hidden = first_window();
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Down,
            });
            harness.step();
            let hidden_rectangle = tiled_windows(&harness.latest.monitors[0].layout).iter()
                .find_map(|(id, entry)| match entry {
                    WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        ..
                    } if *id == hidden && *visible_rectangle == PixelRect::new(0, 0, 0, 0) => {
                        Some(*rectangle)
                    }
                    _ => None,
                })
                .expect("Core retains the fully clipped tile and its full rectangle");
            let hidden_drawing = project(&mut harness, &mut scene);
            assert!(!hidden_drawing.mirrors().contains_key(&hidden));
            assert!(hidden_drawing.borders().iter().all(|border| border.id() != hidden));
            assert_ne!(harness.windows.frame(hidden), hidden_rectangle);

            harness.update_native_focus(Some(hidden));
            harness.clock();
            let focused_hidden = project(&mut harness, &mut scene);
            assert!(!focused_hidden.mirrors().contains_key(&hidden));
            assert!(focused_hidden.borders().iter().all(|border| border.id() != hidden));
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
            let restored = project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(hidden));
            assert_eq!(harness.windows.frame(hidden), restored_rectangle);
            assert!(!restored.mirrors().contains_key(&hidden));
            assert!(restored.borders().iter().any(|border| border.id() == hidden));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn empty_primary_work_area_preserves_monitor_bounds_scale_and_cocoa_projection() {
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
            let drawing = project(&mut harness, &mut scene);

            assert_eq!(harness.latest.focused_monitor, primary.handle);
            assert!(harness.latest.monitors[0].work_area.is_empty());
            assert_eq!(harness.latest.monitors[0].bounds, primary.bounds);
            assert_eq!(drawing.border_displays()[&primary.handle].scale(), 1.5);
            assert_eq!(drawing.border_displays()[&secondary.handle].scale(), 2.0);
            assert_eq!(
                drawing.border_displays()[&secondary.handle].bounds(),
                secondary.bounds
            );
            assert_eq!(
                drawing.tiling()[&secondary.handle].cocoa_frame().origin.y,
                100.5
            );
            assert!(drawing.borders().is_empty());
            assert!(drawing.mirrors().is_empty());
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
                NativeFullscreenObservation { id: first_window(), pid: PROCESS_ID, is_native_fullscreen: Some(true), read_started_at: harness.now(), position: None, size: None },
            ));
            harness.step();
            assert!(!harness.latest.windows.contains_key(&first_window()));
            assert!(harness.take_presentations().into_iter().all(|command| {
                !matches!(
                    command,
                    ShellCommand::NativePresentation(
                        crate::platform::macos::overlays::scene::NativeAppearanceUpdate::Registered {
                            window,
                            ..
                        } | crate::platform::macos::overlays::scene::NativeAppearanceUpdate::Changed {
                            window,
                            ..
                        } | crate::platform::macos::overlays::scene::NativeAppearanceUpdate::Retired(window)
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
            let mut observation = observed_window(first_window(), AREA);
            observation.native_fullscreen = Some(true);
            acquire_observed_window(&harness.server, &harness.windows, observation);
            harness.deliver_notifications();
            harness.step();

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation {
                    id: first_window(),
                    pid: PROCESS_ID,
                    is_native_fullscreen: Some(true),
                    read_started_at: harness.now(),
                    position: None,
                    size: None,
                },
            ));
            harness.step();
            let mut scene = OverlayScene::new();
            assert!(project(&mut harness, &mut scene).borders().is_empty());

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation {
                    id: first_window(),
                    pid: PROCESS_ID,
                    is_native_fullscreen: Some(false),
                    read_started_at: harness.now(),
                    position: Some((
                        FractionalCoordinate::new(AREA.x().value().into()),
                        FractionalCoordinate::new(AREA.y().value().into()),
                    )),
                    size: Some((
                        FractionalLength::new(f64::from(AREA.width().value())),
                        FractionalLength::new(f64::from(AREA.height().value())),
                    )),
                },
            ));
            harness.step();
            assert!(
                project(&mut harness, &mut scene)
                    .borders()
                    .iter()
                    .any(|border| {
                        border.id() == first_window()
                            && border.corner_radius() == FractionalLength::new(16.0)
                    })
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
            harness.take_presentations();

            let mut rejected = observed_window(first_window(), INITIAL);
            rejected.size_settable = false;
            rejected.corner_radius = Some(FractionalLength::new(8.0));
            acquire_observed_window(&harness.server, &harness.windows, rejected.clone());
            harness.deliver_notifications();
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: inventory(rejected, harness.now()),
            });
            harness.step();

            let mut scene = OverlayScene::new();
            let drawing = project(&mut harness, &mut scene);
            assert!(!harness.latest.windows.contains_key(&first_window()));
            assert!(scene.native_appearance(&first_window()).is_none());
            assert!(
                drawing
                    .borders()
                    .iter()
                    .all(|border| border.id() != first_window())
            );
            assert!(!drawing.mirrors().contains_key(&first_window()));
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
            let initial = project(&mut harness, &mut scene);
            assert!(initial.borders().iter().any(|border| {
                border.id() == first_window()
                    && border.corner_radius() == FractionalLength::new(16.0)
            }));

            let mut observation =
                observed_window(first_window(), harness.windows.frame(first_window()));
            observation.corner_radius = Some(FractionalLength::new(4.0));
            harness.notification(WindowNotification::AppWindows(AppObservation {
                pid: PROCESS_ID,
                listed: vec![observation],
                requested: Default::default(),
                requested_ids: Default::default(),
                read_started_at: harness.now(),
            }));
            harness.step();
            let drawing = project(&mut harness, &mut scene);
            assert!(drawing.borders().iter().any(|border| {
                border.id() == first_window()
                    && border.corner_radius() == FractionalLength::new(4.0)
                    && border.is_highlighted()
            }));
            assert_eq!(harness.latest.selected_window, Some(first_window()));

            let mut missing =
                observed_window(first_window(), harness.windows.frame(first_window()));
            missing.corner_radius = None;
            harness.notification(WindowNotification::AppWindows(AppObservation {
                pid: PROCESS_ID,
                listed: vec![missing],
                requested: Default::default(),
                requested_ids: Default::default(),
                read_started_at: harness.now(),
            }));
            harness.step();
            assert!(
                project(&mut harness, &mut scene)
                    .borders()
                    .iter()
                    .any(|border| {
                        border.id() == first_window()
                            && border.corner_radius() == FractionalLength::new(4.0)
                    })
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
                assert!(
                    project(&mut harness, &mut scene)
                        .borders()
                        .iter()
                        .any(|border| {
                            border.id() == first_window()
                                && border.corner_radius() == FractionalLength::new(4.0)
                        }),
                    "{missing} observation changed the published radius"
                );
            }

            let mut zero = observed_window(first_window(), harness.windows.frame(first_window()));
            zero.corner_radius = Some(FractionalLength::ZERO);
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: inventory(zero, harness.now()),
            });
            harness.step();
            assert!(
                project(&mut harness, &mut scene)
                    .borders()
                    .iter()
                    .any(|border| {
                        border.id() == first_window()
                            && border.corner_radius() == FractionalLength::ZERO
                    })
            );

            harness.handle().handle_action(workspace("other"));
            harness.step();
            assert!(project(&mut harness, &mut scene).borders().is_empty());
            harness.advance(Duration::from_millis(210));
            let mut hidden = observed_window(first_window(), harness.windows.frame(first_window()));
            hidden.corner_radius = Some(FractionalLength::new(8.0));
            harness.notification(WindowNotification::AppWindows(inventory(
                hidden,
                harness.now(),
            )));
            harness.step();
            assert!(project(&mut harness, &mut scene).borders().is_empty());
            harness.handle().handle_action(workspace("0"));
            harness.step();
            assert!(
                project(&mut harness, &mut scene)
                    .borders()
                    .iter()
                    .any(|border| {
                        border.id() == first_window()
                            && border.corner_radius() == FractionalLength::ZERO
                    })
            );

            harness.advance(Duration::from_millis(210));
            harness.windows.minimize_externally(first_window());
            let mut minimized =
                observed_window(first_window(), harness.windows.frame(first_window()));
            minimized.minimized = Some(true);
            harness.notification(WindowNotification::AppWindows(inventory(
                minimized,
                harness.now(),
            )));
            harness.step();
            assert!(harness.latest.windows[&first_window()].minimized);
            assert!(
                project(&mut harness, &mut scene)
                    .borders()
                    .iter()
                    .all(|border| border.id() != first_window())
            );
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
            assert!(
                project(&mut harness, &mut scene)
                    .borders()
                    .iter()
                    .any(|border| {
                        border.id() == first_window()
                            && border.corner_radius() == FractionalLength::ZERO
                    })
            );

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation {
                    id: first_window(),
                    pid: PROCESS_ID,
                    is_native_fullscreen: Some(true),
                    read_started_at: harness.now(),
                    position: None,
                    size: None,
                },
            ));
            harness.step();
            assert!(project(&mut harness, &mut scene).borders().is_empty());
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
                    NativeFullscreenObservation {
                        id: first_window(),
                        pid: PROCESS_ID,
                        is_native_fullscreen: Some(false),
                        read_started_at: harness.now(),
                        position,
                        size,
                    },
                ));
                harness.step();
                assert_eq!(
                    harness.latest.windows[&first_window()].display_mode,
                    dome_core::DisplayMode::Fullscreen
                );
                assert!(project(&mut harness, &mut scene).borders().is_empty());
            }
            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation {
                    id: first_window(),
                    pid: PROCESS_ID,
                    is_native_fullscreen: Some(false),
                    read_started_at: harness.now(),
                    position: Some((
                        FractionalCoordinate::new(0.0),
                        FractionalCoordinate::new(20.0),
                    )),
                    size: Some((FractionalLength::new(1200.0), FractionalLength::new(780.0))),
                },
            ));
            harness.step();
            assert!(
                project(&mut harness, &mut scene)
                    .borders()
                    .iter()
                    .any(|border| {
                        border.id() == first_window()
                            && border.corner_radius() == FractionalLength::ZERO
                    })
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
