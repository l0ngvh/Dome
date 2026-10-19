use super::{BorderWindow, OverlayPlacements, SinkOrder, TabBarPlacement};
use crate::action::WorkspaceInfo;
use crate::config::Appearance;
use crate::platform::scene::{DesktopShellSceneUpdate, ProxyGeometry, TabBandGeometry};
use crate::platform::tab_bar::TabBarContent;
use dome_core::{
    ContainerId, FractionalLength, MonitorLayout, Physical, PixelRect, PublishedState,
    WindowHandle, WorkspaceEntry,
};
use std::collections::{HashMap, HashSet};

pub(in crate::platform::windows) struct OverlayScene {
    publication: Option<PublishedState<Physical>>,
    native: HashMap<WindowHandle, NativeAppearance>,
    proxy_overrides: HashMap<WindowHandle, ProxyGeometry<Physical>>,
    tab_band_overrides: HashMap<ContainerId, TabBandGeometry<Physical>>,
    redraw_pending: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform::windows) struct NativeAppearance {
    pub(in crate::platform::windows) actual_frame: PixelRect<Physical>,
    pub(in crate::platform::windows) corner_radius: FractionalLength<dome_core::Logical>,
    pub(in crate::platform::windows) native_focused: bool,
    pub(in crate::platform::windows) representation: NativeRepresentation,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform::windows) enum NativeRepresentation {
    RealWindow,
    Hidden,
    Thumbnail {
        rectangle: PixelRect<Physical>,
        source: PixelRect<Physical>,
        source_size: dome_core::Size<Physical>,
    },
}

impl std::fmt::Display for NativeRepresentation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RealWindow => f.write_str("real"),
            Self::Hidden => f.write_str("hidden"),
            Self::Thumbnail {
                rectangle,
                source,
                source_size,
            } => write!(
                f,
                "thumbnail {rectangle} source {source} of {}x{}",
                source_size.width, source_size.height
            ),
        }
    }
}

pub(in crate::platform::windows) enum NativeAppearanceUpdate {
    Registered {
        window: WindowHandle,
        appearance: NativeAppearance,
    },
    Changed {
        window: WindowHandle,
        appearance: NativeAppearance,
    },
    Retired(WindowHandle),
}

impl OverlayScene {
    pub(in crate::platform::windows) fn new() -> Self {
        Self {
            publication: None,
            native: HashMap::new(),
            proxy_overrides: HashMap::new(),
            tab_band_overrides: HashMap::new(),
            redraw_pending: false,
        }
    }
    pub(in crate::platform::windows) fn apply_scene_update(
        &mut self,
        update: DesktopShellSceneUpdate<Physical>,
    ) {
        match update {
            DesktopShellSceneUpdate::LogicalPublication(publication) => {
                let retained: HashSet<_> = publication
                    .monitors
                    .iter()
                    .filter_map(|monitor| match &monitor.layout {
                        MonitorLayout::Tiled {
                            tabbed_containers, ..
                        } => Some(tabbed_containers),
                        MonitorLayout::Fullscreen { .. } => None,
                    })
                    .flatten()
                    .map(|container| container.id)
                    .collect();
                self.tab_band_overrides
                    .retain(|container, _| retained.contains(container));
                self.replace_publication(publication);
            }
            DesktopShellSceneUpdate::CalculatedGeometry { proxies, tab_bands } => {
                self.proxy_overrides = proxies
                    .into_iter()
                    .filter(|geometry| self.native.contains_key(&geometry.window))
                    .map(|geometry| (geometry.window, geometry))
                    .collect();
                self.tab_band_overrides = tab_bands
                    .into_iter()
                    .map(|geometry| (geometry.container, geometry))
                    .collect();
                self.redraw_pending = true;
            }
        }
    }
    pub(in crate::platform::windows) fn update_native_appearance(
        &mut self,
        update: NativeAppearanceUpdate,
    ) {
        match update {
            NativeAppearanceUpdate::Registered { window, appearance } => {
                self.native.insert(window, appearance);
            }
            NativeAppearanceUpdate::Changed { window, appearance } => {
                if let Some(entry) = self.native.get_mut(&window) {
                    *entry = appearance;
                }
            }
            NativeAppearanceUpdate::Retired(window) => {
                self.native.remove(&window);
                self.proxy_overrides.remove(&window);
            }
        }
        self.redraw_pending = true;
    }
    pub(in crate::platform::windows) fn take_redraw_pending(&mut self) -> bool {
        std::mem::take(&mut self.redraw_pending)
    }
    pub(in crate::platform::windows) fn render_inputs(&self) -> Option<RenderInputs> {
        project_render_inputs(self)
    }

    #[cfg(test)]
    pub(in crate::platform::windows) fn publication(&self) -> Option<&PublishedState<Physical>> {
        self.publication.as_ref()
    }

    #[cfg(test)]
    pub(in crate::platform::windows) fn native_appearance(
        &self,
        window: &WindowHandle,
    ) -> Option<&NativeAppearance> {
        self.appearance(window)
    }

    fn replace_publication(&mut self, publication: PublishedState<Physical>) {
        self.publication = Some(publication);
        self.redraw_pending = true;
    }

    fn appearance(&self, window: &WindowHandle) -> Option<&NativeAppearance> {
        self.native.get(window)
    }

    fn native_iter(&self) -> impl Iterator<Item = (&WindowHandle, &NativeAppearance)> {
        self.native.iter()
    }
}

pub(in crate::platform::windows) struct RenderInputs {
    pub(in crate::platform::windows) reported_frames:
        HashMap<WindowHandle, crate::platform::windows::window_server::ReportedFrame>,
    pub(in crate::platform::windows) overlays: OverlayPlacements,
    pub(in crate::platform::windows) tabs: HashMap<ContainerId, TabBarPlacement>,
    pub(in crate::platform::windows) taskbar: HashMap<WindowHandle, bool>,
    pub(in crate::platform::windows) sink_order: SinkOrder,
    pub(in crate::platform::windows) appearance: Appearance,
    pub(in crate::platform::windows) workspaces: Vec<crate::action::WorkspaceInfo>,
}

#[cfg(test)]
pub(in crate::platform::windows) fn render_inputs(scene: &OverlayScene) -> Option<RenderInputs> {
    project_render_inputs(scene)
}

fn project_render_inputs(scene: &OverlayScene) -> Option<RenderInputs> {
    let logical = scene.publication.as_ref()?;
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
        .flat_map(|(monitor, _)| match &monitor.layout {
            MonitorLayout::Tiled { windows, .. } => windows.iter().map(|(id, _)| *id).collect(),
            MonitorLayout::Fullscreen { window, .. } => vec![*window],
        })
        .collect();
    let mut overlays = overlay_placements_from_published(logical, scene, &monitors);
    let mut reported_frames = HashMap::new();
    for (&id, native) in scene.native_iter() {
        let Some(window) = logical.windows.get(&id).filter(|window| !window.minimized) else {
            continue;
        };
        let Some((monitor, scale)) = monitors
            .iter()
            .find(|(monitor, _)| Some(monitor.active_workspace) == window.workspace)
        else {
            continue;
        };
        let visible = match &monitor.layout {
            MonitorLayout::Fullscreen {
                window: covering, ..
            } => *covering == id,
            MonitorLayout::Tiled { windows, .. } => windows.iter().any(|(window, layout)| {
                *window == id
                    && match layout {
                        WorkspaceEntry::Tiling {
                            visible_rectangle, ..
                        } => !visible_rectangle.is_empty(),
                        WorkspaceEntry::Float { .. } => true,
                    }
            }),
        };
        if !visible {
            continue;
        }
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
        if let NativeRepresentation::Thumbnail {
            rectangle,
            source,
            source_size,
        } = native.representation
        {
            let (rectangle, source, source_size) = scene
                .proxy_overrides
                .get(&id)
                .map(|geometry| {
                    (
                        geometry.visible,
                        PixelRect::from_pixels(
                            (geometry.visible.x() - geometry.full.x()).coordinate(),
                            (geometry.visible.y() - geometry.full.y()).coordinate(),
                            geometry.visible.width(),
                            geometry.visible.height(),
                        ),
                        geometry.full.size(),
                    )
                })
                .unwrap_or((rectangle, source, source_size));
            overlays.thumbnails.insert(
                id,
                super::ThumbnailPlacement {
                    frame: rectangle,
                    source_rect: source,
                    source_size,
                    scale: *scale,
                },
            );
        }
    }
    Some(RenderInputs {
        reported_frames,
        overlays,
        tabs: tab_placements_from_logical(logical, &scene.tab_band_overrides),
        taskbar: logical
            .windows
            .iter()
            .filter(|(id, _)| scene.appearance(id).is_some())
            .map(|(&id, window)| (id, window.minimized || placed.contains(&id)))
            .collect(),
        sink_order: scene
            .native_iter()
            .find_map(|(&id, native)| native.native_focused.then_some(SinkOrder::Below(id)))
            .unwrap_or(SinkOrder::NormalTop),
        appearance: logical.appearance.clone(),
        workspaces: project_workspaces(logical),
    })
}

fn tab_placements_from_logical(
    state: &PublishedState<Physical>,
    overrides: &HashMap<ContainerId, TabBandGeometry<Physical>>,
) -> HashMap<dome_core::ContainerId, TabBarPlacement> {
    let mut result = HashMap::new();
    for monitor in &state.monitors {
        let MonitorLayout::Tiled {
            tabbed_containers, ..
        } = &monitor.layout
        else {
            continue;
        };
        let scale = match monitor.scale {
            Some(s) if s.is_finite() && s > 0.0 => s,
            _ => continue,
        };
        let border_thickness = FractionalLength::from_pixels(monitor.border_thickness);
        for container in tabbed_containers {
            let (full, visible) = overrides.get(&container.id).map_or(
                (container.tab_bar_band, container.visible_tab_bar_band),
                |geometry| (geometry.full, geometry.visible),
            );
            if !visible.is_empty() {
                result.insert(
                    container.id,
                    TabBarPlacement {
                        native_frame: visible,
                        content: TabBarContent {
                            scale,
                            surface_size: visible.to_logical(scale).size(),
                            canvas_size: full.to_logical(scale).size(),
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

fn overlay_placements_from_published(
    state: &PublishedState<Physical>,
    scene: &OverlayScene,
    monitors: &[(&dome_core::PublishedMonitor<Physical>, f64)],
) -> OverlayPlacements {
    let mut result = OverlayPlacements {
        retained_borders: state
            .windows
            .keys()
            .copied()
            .filter(|id| scene.appearance(id).is_some())
            .collect(),
        borders: Vec::new(),
        thumbnails: HashMap::new(),
    };
    for &(monitor, scale) in monitors {
        let MonitorLayout::Tiled { windows, .. } = &monitor.layout else {
            continue;
        };
        for (handle, layout) in windows {
            let Some(native) = scene
                .appearance(handle)
                .filter(|native| !matches!(native.representation, NativeRepresentation::Hidden))
            else {
                continue;
            };
            let (is_highlighted, clip) = match layout {
                WorkspaceEntry::Tiling {
                    visible_rectangle,
                    is_highlighted,
                    ..
                } => {
                    if visible_rectangle.is_empty() {
                        continue;
                    }
                    (*is_highlighted, Some(monitor.work_area))
                }
                WorkspaceEntry::Float { is_highlighted } => (*is_highlighted, None),
            };
            result.borders.push(BorderWindow {
                id: *handle,
                is_highlighted,
                urgent: state
                    .windows
                    .get(handle)
                    .is_some_and(|window| window.urgent),
                thickness: FractionalLength::from_pixels(monitor.border_thickness)
                    .to_logical(scale),
                corner_radius: native.corner_radius,
                clip,
            });
        }
    }
    result
}

#[cfg(test)]
pub(in crate::platform::windows) fn workspaces_from_published(
    state: &PublishedState<Physical>,
) -> Vec<WorkspaceInfo> {
    project_workspaces(state)
}

fn project_workspaces(state: &PublishedState<Physical>) -> Vec<WorkspaceInfo> {
    state
        .workspaces
        .iter()
        .map(|ws| {
            let is_visible = state.monitors.iter().any(|m| m.active_workspace == ws.id);
            let (monitor_name, cg_display_id, gdi_device, workspace_state) = match &ws.attachment {
                dome_core::Attachment::Attached => {
                    let monitor = state.monitors.iter().find(|m| m.handle == ws.monitor);
                    match monitor {
                        Some(m) => (
                            m.unique_name.clone(),
                            m.cg_display_id,
                            m.gdi_device.clone(),
                            crate::action::WorkspaceState::Attached,
                        ),
                        None => (
                            String::new(),
                            None,
                            None,
                            crate::action::WorkspaceState::Attached,
                        ),
                    }
                }
                dome_core::Attachment::Parked { origin } => (
                    origin.clone(),
                    None,
                    None,
                    crate::action::WorkspaceState::Parked,
                ),
            };
            WorkspaceInfo {
                name: ws.name.clone(),
                monitor: monitor_name,
                cg_display_id,
                gdi_device,
                state: workspace_state,
                is_focused: ws.id == state.focused_workspace,
                is_visible,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::overlays::scene::{NativeAppearance, NativeAppearanceUpdate};
    use dome_core::test_harness::{TestCore, TestEffects};
    use dome_core::{Length, MonitorHandle, PixelRect, ReportedMonitor};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn rendering_uses_published_monitor_scale_and_native_frame() {
        let area = PixelRect::<Physical>::new(0, 0, 1600, 1000);
        let frame = PixelRect::<Physical>::new(210, 140, 480, 330);
        let id = WindowHandle::new(1);
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        effects.borrow_mut().files.insert(
            "scene-config.lua".to_owned(),
            "return { border_size = 8 }".to_owned(),
        );
        effects
            .borrow_mut()
            .files
            .insert("scene-layout.lua".to_owned(), "return {}".to_owned());
        let mut core = futures::executor::block_on(TestCore::<Physical>::new(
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
            effects,
        ))
        .unwrap();
        let handle = core.handle();
        let now = tokio::time::Instant::now();
        core.step(now);
        handle.insert_window(
            id,
            Box::new(
                crate::platform::windows::window_server::tests::window_metadata("tile", "test.exe"),
            ),
            frame,
            false,
        );
        let original = core.step(now).state;
        assert!(original.windows.contains_key(&id));
        core.stop(now);

        let mut scene = OverlayScene::new();
        scene.replace_publication(original.clone());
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
            scene.replace_publication(state);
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
            scene.replace_publication(state);
            let drawing = render_inputs(&scene).unwrap();
            assert!(drawing.reported_frames.is_empty(), "scale {scale:?}");
            assert!(drawing.overlays.borders.is_empty(), "scale {scale:?}");
        }
        let mut state = original;
        state.monitors[0].scale = Some(2.0);
        scene.replace_publication(state);
        let drawing = render_inputs(&scene).unwrap();
        assert_eq!(drawing.reported_frames.len(), 1);
        assert_eq!(drawing.reported_frames[&id].frame, frame);
        assert_eq!(drawing.reported_frames[&id].scale, 2.0);
        assert_eq!(drawing.overlays.borders.len(), 1);
        let border = &drawing.overlays.borders[0];
        assert_eq!(border.id, id);
        assert_eq!(border.thickness, FractionalLength::new(4.0));
        assert_eq!(border.corner_radius, FractionalLength::new(7.0));
    }

    fn published_state(windows: &[WindowHandle], tabbed: bool) -> PublishedState<Physical> {
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        effects
            .borrow_mut()
            .files
            .insert("overlay-input.lua".to_owned(), "return {}".to_owned());
        effects
            .borrow_mut()
            .files
            .insert("overlay-layout.lua".to_owned(), "return {}".to_owned());
        let mut core = futures::executor::block_on(TestCore::<Physical>::new(
            "overlay-input.lua".to_owned(),
            "overlay-layout.lua".to_owned(),
            vec![ReportedMonitor::<Physical> {
                handle: dome_core::MonitorHandle::new(1),
                device_name: "screen".to_string(),
                bounds: PixelRect::<Physical>::new(0, 0, 1200, 900).to_dimension(),
                work_area: PixelRect::<Physical>::new(0, 0, 1200, 900),
                scale: Some(1.5),
                cg_display_id: None,
                gdi_device: Some("DISPLAY1".to_string()),
            }],
            dome_core::MonitorHandle::new(1),
            effects,
        ))
        .unwrap();
        let handle = core.handle();
        let now = tokio::time::Instant::now();
        core.step(now);
        for &id in windows {
            handle.insert_window(
                id,
                Box::new(
                    crate::platform::windows::window_server::tests::window_metadata(
                        "editor",
                        "editor.exe",
                    ),
                ),
                PixelRect::<Physical>::new(100, 100, 400, 300),
                false,
            );
        }
        if tabbed {
            if let Some(&last) = windows.last() {
                handle.window_focused(last, false);
            }
            handle.handle_action(crate::action::Action::Toggle {
                target: crate::action::ToggleTarget::Layout,
            });
        }
        let state = core.step(now).state;
        assert!(windows.iter().all(|id| state.windows.contains_key(id)));
        core.stop(now);
        state
    }

    fn published_state_with_layout(
        layout: Vec<(WindowHandle, WorkspaceEntry<Physical>)>,
        windows: &[WindowHandle],
    ) -> PublishedState<Physical> {
        let mut state = published_state(windows, false);
        state.selected_window = None;
        state.monitors[0].border_thickness = Length::new(4);
        let focused = state.focused_monitor;
        let monitor = state
            .monitors
            .iter_mut()
            .find(|monitor| monitor.handle == focused)
            .expect("Core publishes the focused monitor");
        monitor.layout = MonitorLayout::Tiled {
            windows: layout,
            tabbed_containers: Vec::new(),
        };
        state
    }

    fn scene_with_native_radii(
        state: &PublishedState<Physical>,
        radii: &[(WindowHandle, FractionalLength<dome_core::Logical>)],
    ) -> OverlayScene {
        let mut scene = OverlayScene::new();
        scene.replace_publication(state.clone());
        for &(window, corner_radius) in radii {
            scene.update_native_appearance(NativeAppearanceUpdate::Registered {
                window,
                appearance: NativeAppearance {
                    actual_frame: PixelRect::new(100, 100, 400, 300),
                    corner_radius,
                    native_focused: false,
                    representation: NativeRepresentation::RealWindow,
                },
            });
        }
        scene
    }

    fn monitors_with_scale(
        state: &PublishedState<Physical>,
    ) -> Vec<(&dome_core::PublishedMonitor<Physical>, f64)> {
        state
            .monitors
            .iter()
            .filter_map(|m| m.scale.map(|s| (m, s)))
            .collect()
    }

    fn native_appearance(frame: PixelRect<Physical>, native_focused: bool) -> NativeAppearance {
        NativeAppearance {
            actual_frame: frame,
            corner_radius: FractionalLength::new(7.0),
            native_focused,
            representation: NativeRepresentation::RealWindow,
        }
    }

    #[test]
    fn publication_makes_drawing_eligible_and_preserves_pending_work() {
        let publication = published_state(&[WindowHandle::new(1)], false);
        let mut scene = OverlayScene::new();
        assert!(!scene.take_redraw_pending());

        scene.replace_publication(publication.clone());
        assert!(scene.take_redraw_pending());

        scene.replace_publication(publication.clone());
        scene.replace_publication(publication);
        assert!(scene.take_redraw_pending());
        assert!(!scene.take_redraw_pending());
    }

    #[test]
    fn lifecycle_updates_invalidate_and_late_change_cannot_recreate() {
        let mut scene = OverlayScene::new();
        let window = WindowHandle::new(1);
        let frame = PixelRect::new(10, 20, 300, 200);
        assert!(!scene.take_redraw_pending());

        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: native_appearance(frame, false),
        });
        assert!(scene.take_redraw_pending());
        assert!(scene.native_appearance(&window).is_some());

        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: native_appearance(frame, true),
        });
        assert!(scene.take_redraw_pending());
        assert!(scene.native_appearance(&window).unwrap().native_focused);

        scene.update_native_appearance(NativeAppearanceUpdate::Retired(window));
        assert!(scene.take_redraw_pending());
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: native_appearance(frame, false),
        });
        assert!(scene.take_redraw_pending());
        assert!(scene.native_appearance(&window).is_none());
    }

    #[test]
    fn render_inputs_join_latest_publication_and_native_appearance() {
        let first = WindowHandle::new(1);
        let second = WindowHandle::new(2);
        let mut publication = published_state(&[first, second], true);
        let expected_theme = publication.appearance.theme;
        let expected_font = publication.appearance.font.clone();
        let tab = match &publication.monitors[0].layout {
            MonitorLayout::Tiled {
                tabbed_containers, ..
            } => tabbed_containers.first().unwrap().id,
            MonitorLayout::Fullscreen { .. } => panic!("the fixture is tiled"),
        };
        let frame = PixelRect::new(100, 100, 400, 300);
        let mut scene = OverlayScene::new();
        assert!(scene.render_inputs().is_none());
        scene.replace_publication(publication.clone());
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window: first,
            appearance: native_appearance(frame, false),
        });
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window: second,
            appearance: native_appearance(frame, true),
        });
        let initial = scene.render_inputs().unwrap();
        assert!(initial.tabs.contains_key(&tab));
        assert_eq!(initial.taskbar.len(), 2);
        assert!(matches!(initial.sink_order, SinkOrder::Below(window) if window == second));
        assert_eq!(initial.appearance.theme, expected_theme);
        assert_eq!(initial.appearance.font, expected_font);
        assert_eq!(initial.workspaces.len(), publication.workspaces.len());
        assert_eq!(initial.reported_frames.len(), 2);

        publication.windows.get_mut(&first).unwrap().minimized = true;
        scene.replace_publication(publication.clone());
        let latest_publication = scene.render_inputs().unwrap();
        assert!(latest_publication.taskbar[&first]);
        assert!(!latest_publication.reported_frames.contains_key(&first));

        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window: second,
            appearance: native_appearance(frame, false),
        });
        let latest_native = scene.render_inputs().unwrap();
        assert!(matches!(latest_native.sink_order, SinkOrder::NormalTop));
    }

    #[test]
    fn prepare_partial_tile_converts_border_thickness_to_logical_scale() {
        let id = WindowHandle::new(1);
        let state = published_state_with_layout(
            vec![(
                id,
                WorkspaceEntry::Tiling {
                    rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                    visible_rectangle: PixelRect::<Physical>::new(0, 0, 160, 100),
                    is_highlighted: true,
                },
            )],
            &[id],
        );
        let scene = scene_with_native_radii(&state, &[(id, FractionalLength::new(8.0))]);
        let result =
            overlay_placements_from_published(&state, &scene, &monitors_with_scale(&state));
        assert_eq!(result.borders.len(), 1);
        let border = &result.borders[0];
        assert_eq!(border.id, id);
        assert_eq!(border.thickness, FractionalLength::new(4.0 / 1.5));
        assert_eq!(border.corner_radius, FractionalLength::new(8.0));
        assert_eq!(border.clip, Some(PixelRect::new(0, 0, 1200, 900)));
    }

    #[test]
    fn prepare_tile_filters_empty_content_but_not_zero_radius() {
        let id = WindowHandle::new(1);
        for (name, visible_rectangle, corner_radius, border_expected) in [
            (
                "partial",
                PixelRect::<Physical>::new(0, 0, 160, 100),
                FractionalLength::new(8.0),
                true,
            ),
            (
                "square",
                PixelRect::<Physical>::new(0, 0, 160, 100),
                FractionalLength::ZERO,
                true,
            ),
            (
                "fully visible",
                PixelRect::<Physical>::new(-40, -20, 200, 120),
                FractionalLength::new(8.0),
                true,
            ),
            (
                "empty visible rectangle",
                PixelRect::new(0, 0, 0, 0),
                FractionalLength::new(8.0),
                false,
            ),
        ] {
            let state = published_state_with_layout(
                vec![(
                    id,
                    WorkspaceEntry::Tiling {
                        rectangle: PixelRect::<Physical>::new(-40, -20, 200, 120),
                        visible_rectangle,
                        is_highlighted: true,
                    },
                )],
                &[id],
            );
            let scene = scene_with_native_radii(&state, &[(id, corner_radius)]);
            let result =
                overlay_placements_from_published(&state, &scene, &monitors_with_scale(&state));
            assert_eq!(result.borders.len(), usize::from(border_expected), "{name}");
            if border_expected {
                assert_eq!(result.borders[0].corner_radius, corner_radius, "{name}");
            }
        }
    }

    #[test]
    fn prepare_clipped_tab_band_preserves_taller_canvas_at_live_scale() {
        let mut state = published_state(&[WindowHandle::new(1), WindowHandle::new(2)], true);
        let MonitorLayout::Tiled {
            tabbed_containers, ..
        } = &mut state.monitors[0].layout
        else {
            panic!("the tabbed workspace is tiled");
        };
        let placement = tabbed_containers
            .first_mut()
            .expect("Core publishes the toggled tabbed container");
        let container_id = placement.id;
        placement.tab_bar_band = PixelRect::<Physical>::new(100, 200, 600, 48);
        placement.visible_tab_bar_band = PixelRect::<Physical>::new(100, 200, 600, 12);
        placement.active_tab_index = 1;
        placement.is_highlighted = true;
        let tabs = placement.tabs.clone();
        assert_eq!(tabs.len(), 2);
        state.monitors[0].border_thickness = Length::new(3);
        for scale in [1.5, 2.0] {
            state.monitors[0].scale = Some(scale);
            let result = tab_placements_from_logical(&state, &HashMap::new());
            let tab = &result[&container_id];
            assert_eq!(
                tab.native_frame,
                PixelRect::<Physical>::new(100, 200, 600, 12)
            );
            assert_eq!(
                tab.content.surface_size,
                dome_core::FractionalSize::new(600.0 / scale, 12.0 / scale)
            );
            assert_eq!(
                tab.content.canvas_size,
                dome_core::FractionalSize::new(600.0 / scale, 48.0 / scale)
            );
            assert_eq!(tab.content.border, FractionalLength::new(3.0 / scale));
            assert_eq!(tab.content.tabs, tabs);
            assert_eq!(tab.content.active_index, 1);
            assert!(tab.content.is_highlighted);
        }
        let MonitorLayout::Tiled {
            tabbed_containers, ..
        } = &mut state.monitors[0].layout
        else {
            unreachable!("the layout was tiled above");
        };
        tabbed_containers[0].visible_tab_bar_band = PixelRect::new(0, 0, 0, 0);
        let result = tab_placements_from_logical(&state, &HashMap::new());
        assert!(result.is_empty());
    }

    #[test]
    fn prepare_float_retains_normal_and_zero_radius_border_candidates() {
        let id = WindowHandle::new(1);
        for (name, corner_radius) in [
            ("normal float", FractionalLength::new(8.0)),
            ("zero radius float", FractionalLength::ZERO),
        ] {
            let state = published_state_with_layout(
                vec![(
                    id,
                    WorkspaceEntry::Float {
                        is_highlighted: false,
                    },
                )],
                &[id],
            );
            let scene = scene_with_native_radii(&state, &[(id, corner_radius)]);
            let result =
                overlay_placements_from_published(&state, &scene, &monitors_with_scale(&state));
            assert_eq!(result.borders.len(), 1, "{name}");
            let border = &result.borders[0];
            assert_eq!(border.id, id, "{name}");
            assert_eq!(border.corner_radius, corner_radius, "{name}");
            assert_eq!(border.clip, None, "{name}");
        }
    }
    #[test]
    fn native_presentation_controls_thumbnail_while_logical_selection_only_highlights() {
        let id = WindowHandle::new(1);
        let rectangle = PixelRect::new(-40, -20, 200, 120);
        let visible_rectangle = PixelRect::new(0, 0, 160, 100);
        let mut state = published_state_with_layout(
            vec![(
                id,
                WorkspaceEntry::Tiling {
                    rectangle,
                    visible_rectangle,
                    is_highlighted: true,
                },
            )],
            &[id],
        );
        state.selected_window = Some(id);
        let mut scene = OverlayScene::new();
        scene.replace_publication(state.clone());
        let mut native = NativeAppearance {
            actual_frame: rectangle,
            corner_radius: FractionalLength::new(7.0),
            native_focused: false,
            representation: NativeRepresentation::Thumbnail {
                rectangle: visible_rectangle,
                source: PixelRect::new(40, 20, 160, 100),
                source_size: rectangle.size(),
            },
        };
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window: id,
            appearance: native.clone(),
        });
        let first = render_inputs(&scene).unwrap();
        assert_eq!(
            first.overlays.thumbnails[&id].source_rect,
            PixelRect::new(40, 20, 160, 100)
        );
        assert!(first.overlays.borders[0].is_highlighted);
        assert_eq!(
            first.overlays.borders[0].corner_radius,
            FractionalLength::new(7.0)
        );
        native.native_focused = true;
        native.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window: id,
            appearance: native.clone(),
        });
        let focused = render_inputs(&scene).unwrap();
        assert!(focused.overlays.thumbnails.is_empty());
        assert_eq!(focused.reported_frames[&id].frame, rectangle);
        scene.update_native_appearance(NativeAppearanceUpdate::Retired(id));
        scene.replace_publication(state);
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window: id,
            appearance: native,
        });
        let retired = render_inputs(&scene).unwrap();
        assert!(retired.overlays.thumbnails.is_empty());
        assert!(retired.overlays.retained_borders.is_empty());
        assert!(retired.overlays.borders.is_empty());
        assert!(retired.reported_frames.is_empty());
        assert!(!scene.publication().unwrap().monitors.is_empty());
    }
}
