use super::{BorderWindow, OverlayPlacements, SinkOrder, TabBarPlacement};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};
use crate::platform::tab_bar::TabBarContent;
use dome_core::{FractionalLength, Physical, PublishedState, WindowHandle, WorkspaceEntry};
use std::collections::{HashMap, HashSet};
pub(in crate::platform::windows) struct RenderInputs {
    pub reported_frames:
        HashMap<WindowHandle, crate::platform::windows::window_server::ReportedFrame>,
    pub overlays: OverlayPlacements,
    pub taskbar: HashMap<WindowHandle, bool>,
    pub sink_order: SinkOrder,
    pub workspaces: Vec<crate::action::WorkspaceInfo>,
}

pub(in crate::platform::windows) fn render_inputs(
    scene: &OverlayScene<Physical>,
) -> Option<RenderInputs> {
    let logical = scene.logical()?;
    let monitors: Vec<_> = logical
        .monitors
        .iter()
        .filter_map(|monitor| {
            monitor
                .scale
                .filter(|scale| scale.is_finite() && *scale > 0.0)
                .map(|scale| (monitor, scale))
        })
        .collect();
    let placed: HashSet<_> = monitors
        .iter()
        .flat_map(|(monitor, _)| {
            logical
                .workspaces
                .iter()
                .filter(move |workspace| workspace.id == monitor.active_workspace)
                .flat_map(|workspace| workspace.layout.iter().map(|(id, _)| *id))
        })
        .collect();
    let mut overlays = overlay_placements_from_published(logical, &monitors);
    overlays
        .retained_borders
        .retain(|id| scene.native_appearance(id).is_some());
    overlays.borders.retain(|border| {
        scene
            .native_appearance(&border.id)
            .is_some_and(|native| !matches!(native.representation, NativeRepresentation::Hidden))
    });
    let mut reported_frames = HashMap::new();
    for (&id, native) in scene.native_iter() {
        let Some(window) = logical.windows.get(&id).filter(|window| !window.minimized) else {
            continue;
        };
        let Some(workspace) = logical
            .workspaces
            .iter()
            .find(|workspace| Some(workspace.id) == window.workspace)
        else {
            continue;
        };
        if !workspace.layout.iter().any(|(window, layout)| {
            *window == id
                && match layout {
                    WorkspaceEntry::Tiling {
                        visible_rectangle, ..
                    } => !visible_rectangle.is_empty(),
                    _ => true,
                }
        }) {
            continue;
        }
        let Some((_, scale)) = monitors
            .iter()
            .find(|(monitor, _)| monitor.active_workspace == workspace.id)
        else {
            continue;
        };
        if matches!(native.representation, NativeRepresentation::Hidden) {
            continue;
        }
        reported_frames.insert(
            id,
            crate::platform::windows::window_server::ReportedFrame {
                frame: native.actual_frame,
                scale: *scale,
            },
        );
        if let NativeRepresentation::Thumbnail { rectangle, source } = native.representation {
            overlays.thumbnails.insert(
                id,
                super::ThumbnailPlacement {
                    frame: rectangle,
                    source_rect: source,
                    scale: *scale,
                },
            );
        }
    }
    for border in &mut overlays.borders {
        if let Some(native) = scene.native_appearance(&border.id) {
            border.corner_radius = native.corner_radius;
        }
    }
    Some(RenderInputs {
        reported_frames,
        overlays,
        taskbar: logical
            .windows
            .iter()
            .filter(|(id, _)| scene.native_appearance(id).is_some())
            .map(|(&id, window)| (id, window.minimized || placed.contains(&id)))
            .collect(),
        sink_order: scene
            .native_iter()
            .find_map(|(&id, native)| native.native_focused.then_some(SinkOrder::Below(id)))
            .unwrap_or(SinkOrder::NormalTop),
        workspaces: workspaces_from_published(logical),
    })
}

pub(in crate::platform::windows) fn overlay_placements_from_published(
    state: &PublishedState<Physical>,
    monitors: &[(&dome_core::PublishedMonitor<Physical>, f64)],
) -> OverlayPlacements {
    let managed: HashSet<_> = state.windows.keys().copied().collect();
    let mut result = OverlayPlacements {
        retained_borders: managed,
        borders: Vec::new(),
        thumbnails: HashMap::new(),
    };
    for &(monitor, scale) in monitors {
        let active_workspace = state
            .workspaces
            .iter()
            .find(|ws| ws.monitor == monitor.handle && ws.id == monitor.active_workspace);
        if let Some(workspace) = active_workspace {
            for (handle, layout) in &workspace.layout {
                match layout {
                    WorkspaceEntry::Tiling {
                        visible_rectangle,
                        is_highlighted,
                        corner_radius,
                        ..
                    } => {
                        if !visible_rectangle.is_empty() {
                            result.borders.push(BorderWindow {
                                id: *handle,
                                is_highlighted: *is_highlighted,
                                urgent: state
                                    .windows
                                    .get(handle)
                                    .is_some_and(|window| window.urgent),
                                thickness: FractionalLength::from_pixels(monitor.border_thickness)
                                    .to_logical(scale),
                                corner_radius: *corner_radius,
                            });
                        }
                    }
                    WorkspaceEntry::Float {
                        is_highlighted,
                        corner_radius,
                    } => {
                        result.borders.push(BorderWindow {
                            id: *handle,
                            is_highlighted: *is_highlighted,
                            urgent: state
                                .windows
                                .get(handle)
                                .is_some_and(|window| window.urgent),
                            thickness: FractionalLength::from_pixels(monitor.border_thickness)
                                .to_logical(scale),
                            corner_radius: *corner_radius,
                        });
                    }
                    WorkspaceEntry::Fullscreen { .. } => {}
                }
            }
        }
    }
    result
}

pub(in crate::platform::windows) fn tab_placements_from_logical(
    state: &PublishedState<Physical>,
) -> HashMap<dome_core::ContainerId, TabBarPlacement> {
    let mut result = HashMap::new();
    for workspace in &state.workspaces {
        let monitor = state
            .monitors
            .iter()
            .find(|m| m.active_workspace == workspace.id);
        let Some(monitor) = monitor else { continue };
        let scale = match monitor.scale {
            Some(s) if s.is_finite() && s > 0.0 => s,
            _ => continue,
        };
        let border_thickness = FractionalLength::from_pixels(monitor.border_thickness);
        for container in &workspace.containers {
            if container.is_tabbed && !container.visible_tab_bar_band.is_empty() {
                result.insert(
                    container.id,
                    TabBarPlacement {
                        native_frame: container.visible_tab_bar_band,
                        content: TabBarContent {
                            scale,
                            surface_size: container.visible_tab_bar_band.to_logical(scale).size(),
                            canvas_size: container.tab_bar_band.to_logical(scale).size(),
                            border: border_thickness.to_logical(scale),
                            tabs: container.tabs.clone(),
                            active_index: container.active_tab_index,
                            is_highlighted: container.is_highlighted,
                        },
                    },
                );
            }
        }
    }
    result
}

pub(in crate::platform::windows) fn workspaces_from_published(
    state: &PublishedState<Physical>,
) -> Vec<crate::action::WorkspaceInfo> {
    crate::platform::windows::dome::layout::workspaces_from_published(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::keymap::{KeymapPublisher, KeymapView};
    use crate::platform::overlay_scene::{NativeAppearance, NativeAppearanceUpdate};
    use dome_core::{Dome, MonitorHandle, PixelRect, PlatformOperations, ReportedMonitor};
    use futures::StreamExt;

    #[tokio::test(flavor = "current_thread")]
    async fn rendering_uses_published_monitor_scale_and_native_frame() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let area = PixelRect::<Physical>::new(0, 0, 1600, 1000);
                let frame = PixelRect::<Physical>::new(210, 140, 480, 330);
                let id = WindowHandle::new(1);
                let operations = PlatformOperations {
                    read_file: Box::new(|path| {
                        Box::pin(async move {
                            Ok(match path.as_str() {
                                "scene-config.lua" => "return { border_size = 8 }".to_owned(),
                                "scene-layout.lua" => "return {}".to_owned(),
                                _ => panic!("unexpected input path {path}"),
                            })
                        })
                    }),
                    save_layout: Box::new(|_, _| panic!("no layout writes")),
                    execute: Box::new(|_, _| panic!("no commands")),
                    launch_completion: Box::new(|_, _| panic!("no launch")),
                    set_log_level: Box::new(|_| {}),
                    sync_login_item: Box::new(|_| {}),
                    exit: Box::new(|| panic!("no exit")),
                };
                let (sender, _receiver) = std::sync::mpsc::channel();
                let (mut core, handle) = Dome::<Physical>::new(
                    "scene-config.lua".to_owned(),
                    "scene-layout.lua".to_owned(),
                    vec![ReportedMonitor {
                        handle: MonitorHandle::new(1),
                        device_name: "primary".to_owned(),
                        bounds: area.to_dimension(),
                        work_area: area,
                        scale: Some(1.0),
                        cg_display_id: None,
                        gdi_device: Some("DISPLAY1".to_owned()),
                    }],
                    MonitorHandle::new(1),
                    operations,
                    Box::new(KeymapPublisher::new(KeymapView::new(), sender)),
                )
                .await
                .unwrap();
                let mut updates = core.subscribe();
                let running = tokio::task::spawn_local(core.run());
                handle.insert_window(
                    id,
                    Box::new(crate::platform::windows::window_server::WindowMetadata {
                        title: Some("tile".to_owned()),
                        process: "test.exe".to_owned(),
                        process_path: None,
                        class: None,
                        aumid: None,
                        app_name: None,
                    }),
                    frame,
                    FractionalLength::ZERO,
                    false,
                );
                let original = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    loop {
                        let state = updates.next().await.expect("Core publication").state;
                        if state.windows.contains_key(&id) {
                            break state;
                        }
                    }
                })
                .await
                .expect("tile publication");
                handle.request_stop();
                running.await.unwrap();

                let mut scene = OverlayScene::new();
                scene.replace_logical_state(original.clone());
                scene.update_native_appearance(NativeAppearanceUpdate::Registered {
                    window: id,
                    appearance: NativeAppearance {
                        actual_frame: frame,
                        corner_radius: FractionalLength::new(7.0),
                        native_focused: true,
                        representation: NativeRepresentation::RealWindow,
                    },
                });
                let initial = render_inputs(&scene).unwrap();
                assert_eq!(initial.reported_frames[&id].frame, frame);
                assert_eq!(initial.reported_frames[&id].scale, 1.0);
                assert_eq!(initial.overlays.borders.len(), 1);
                assert_eq!(
                    initial.overlays.borders[0].thickness,
                    FractionalLength::new(8.0)
                );

                for urgent in [true, false] {
                    let mut state = original.clone();
                    state.windows.get_mut(&id).unwrap().urgent = urgent;
                    scene.replace_logical_state(state);
                    let drawing = render_inputs(&scene).unwrap();
                    assert_eq!(drawing.overlays.borders.len(), 1);
                    assert_eq!(drawing.overlays.borders[0].urgent, urgent);
                }

                for scale in [
                    None,
                    Some(0.0),
                    Some(-1.0),
                    Some(f64::NAN),
                    Some(f64::INFINITY),
                ] {
                    let mut state = original.clone();
                    state.monitors[0].scale = scale;
                    scene.replace_logical_state(state);
                    let drawing = render_inputs(&scene).unwrap();
                    assert!(drawing.reported_frames.is_empty(), "scale {scale:?}");
                    assert!(drawing.overlays.borders.is_empty(), "scale {scale:?}");
                }
                let mut state = original;
                state.monitors[0].scale = Some(2.0);
                scene.replace_logical_state(state);
                let drawing = render_inputs(&scene).unwrap();
                assert_eq!(drawing.reported_frames.len(), 1);
                assert_eq!(drawing.reported_frames[&id].frame, frame);
                assert_eq!(drawing.reported_frames[&id].scale, 2.0);
                assert_eq!(drawing.overlays.borders.len(), 1);
                let border = &drawing.overlays.borders[0];
                assert_eq!(border.id, id);
                assert_eq!(border.thickness, FractionalLength::new(4.0));
                assert_eq!(border.corner_radius, FractionalLength::new(7.0));
            })
            .await;
    }
}
