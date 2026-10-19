use super::{
    BorderDisplayPlacement, BorderWindow, MirrorPlacement, OverlayPlacements, TabBarPlacement,
    TilingOverlayPlacement, WindowLevel,
};
use crate::config::Appearance;
use crate::platform::scene::{DesktopShellSceneUpdate, ProxyGeometry, TabBandGeometry};
use crate::platform::tab_bar::TabBarContent;
use dome_core::{
    ContainerId, Coordinate, Dimension, FractionalCoordinate, FractionalLength, Logical,
    MonitorHandle, MonitorLayout, PixelRect, PublishedState, WindowHandle, WorkspaceEntry,
    WorkspaceId,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::collections::HashMap;

pub(in crate::platform::macos) struct OverlayScene {
    publication: Option<PublishedState<Logical>>,
    native: HashMap<WindowHandle, NativeAppearance>,
    proxy_overrides: HashMap<WindowHandle, ProxyGeometry<Logical>>,
    tab_band_overrides: HashMap<ContainerId, TabBandGeometry<Logical>>,
    redraw_pending: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform::macos) struct NativeAppearance {
    pub(in crate::platform::macos) actual_frame: PixelRect<Logical>,
    pub(in crate::platform::macos) corner_radius: FractionalLength<Logical>,
    pub(in crate::platform::macos) native_focused: bool,
    pub(in crate::platform::macos) representation: NativeRepresentation,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform::macos) enum NativeRepresentation {
    RealWindow,
    Hidden,
    Mirror {
        rectangle: PixelRect<Logical>,
        source: PixelRect<Logical>,
        source_size: dome_core::Size<Logical>,
        scale: f64,
        floating: bool,
    },
}

/// Prints `real window`, `hidden`, or `mirror <rectangle> source <rectangle>
/// source_size <width>x<height> scale <scale>`, followed by `floating` for a
/// floating mirror.
impl std::fmt::Display for NativeRepresentation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RealWindow => f.write_str("real window"),
            Self::Hidden => f.write_str("hidden"),
            Self::Mirror {
                rectangle,
                source,
                source_size,
                scale,
                floating,
            } => {
                write!(
                    f,
                    "mirror {rectangle} source {source} source_size {}x{} scale {scale}",
                    source_size.width, source_size.height
                )?;
                if *floating {
                    f.write_str(" floating")?;
                }
                Ok(())
            }
        }
    }
}

pub(in crate::platform::macos) enum NativeAppearanceUpdate {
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

pub(in crate::platform::macos) struct RenderInputs {
    pub(in crate::platform::macos) overlays: OverlayPlacements,
    pub(in crate::platform::macos) tabs: HashMap<ContainerId, TabBarPlacement>,
    pub(in crate::platform::macos) appearance: Appearance,
    pub(in crate::platform::macos) overlay_focus_candidate: Option<(MonitorHandle, WorkspaceId)>,
    pub(in crate::platform::macos) workspaces: Vec<crate::action::WorkspaceInfo>,
}

impl OverlayScene {
    pub(in crate::platform::macos) fn new() -> Self {
        Self {
            publication: None,
            native: HashMap::new(),
            proxy_overrides: HashMap::new(),
            tab_band_overrides: HashMap::new(),
            redraw_pending: false,
        }
    }

    pub(in crate::platform::macos) fn apply_scene_update(
        &mut self,
        update: DesktopShellSceneUpdate<Logical>,
    ) {
        match update {
            DesktopShellSceneUpdate::LogicalPublication(publication) => {
                let retained: std::collections::HashSet<_> = publication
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

    pub(in crate::platform::macos) fn update_native_appearance(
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

    pub(in crate::platform::macos) fn has_publication(&self) -> bool {
        self.publication.is_some()
    }
    pub(in crate::platform::macos) fn request_redraw(&mut self) {
        self.redraw_pending = true;
    }
    pub(in crate::platform::macos) fn take_redraw_pending(&mut self) -> bool {
        std::mem::take(&mut self.redraw_pending)
    }
    pub(in crate::platform::macos) fn render_inputs(&self) -> Option<RenderInputs> {
        let publication = self.publication.as_ref()?;
        Some(RenderInputs {
            overlays: project_overlays(publication, self),
            tabs: tab_placements_from_logical(publication, &self.tab_band_overrides),
            appearance: publication.appearance.clone(),
            overlay_focus_candidate: publication
                .selected_window
                .is_none()
                .then_some((publication.focused_monitor, publication.focused_workspace)),
            workspaces: project_workspaces(publication),
        })
    }

    #[cfg(test)]
    pub(in crate::platform::macos) fn publication(&self) -> Option<&PublishedState<Logical>> {
        self.publication.as_ref()
    }

    #[cfg(test)]
    pub(in crate::platform::macos) fn native_appearance(
        &self,
        window: &WindowHandle,
    ) -> Option<&NativeAppearance> {
        self.appearance(window)
    }

    fn replace_publication(&mut self, publication: PublishedState<Logical>) {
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

#[cfg(test)]
pub(in crate::platform::macos) fn overlay_placements(
    state: &PublishedState<Logical>,
    scene: &OverlayScene,
) -> OverlayPlacements {
    project_overlays(state, scene)
}

fn project_overlays(state: &PublishedState<Logical>, scene: &OverlayScene) -> OverlayPlacements {
    let primary_full_height = state
        .monitors
        .iter()
        .find(|m| {
            m.bounds.x == FractionalCoordinate::ZERO && m.bounds.y == FractionalCoordinate::ZERO
        })
        .or_else(|| state.monitors.first())
        .map(|m| m.bounds.height)
        .unwrap_or(FractionalLength::ZERO);

    let cocoa_frame = |dimension| dimension_to_ns_rect_cocoa(primary_full_height, dimension);

    let mut result = OverlayPlacements {
        tiling: HashMap::new(),
        borders: Vec::new(),
        border_displays: HashMap::new(),
        mirrors: HashMap::new(),
    };

    for (&window, native) in scene.native_iter() {
        let Some(published) = state
            .windows
            .get(&window)
            .filter(|window| !window.minimized)
        else {
            continue;
        };
        let visible = state
            .monitors
            .iter()
            .filter(|monitor| Some(monitor.active_workspace) == published.workspace)
            .any(|monitor| match &monitor.layout {
                MonitorLayout::Fullscreen {
                    window: covering, ..
                } => *covering == window,
                MonitorLayout::Tiled { windows, .. } => windows.iter().any(|(id, layout)| {
                    *id == window
                        && match layout {
                            WorkspaceEntry::Tiling {
                                visible_rectangle, ..
                            } => !visible_rectangle.is_empty(),
                            WorkspaceEntry::Float { .. } => true,
                        }
                }),
            });
        if !visible {
            continue;
        }
        if let NativeRepresentation::Mirror {
            rectangle,
            source,
            source_size,
            scale,
            floating,
        } = native.representation
        {
            let (rectangle, source, source_size) = scene
                .proxy_overrides
                .get(&window)
                .map(|geometry| {
                    (
                        geometry.visible,
                        PixelRect::from_pixels(
                            Coordinate::ZERO + (geometry.visible.x() - geometry.full.x()),
                            Coordinate::ZERO + (geometry.visible.y() - geometry.full.y()),
                            geometry.visible.width(),
                            geometry.visible.height(),
                        ),
                        geometry.full.size(),
                    )
                })
                .unwrap_or((rectangle, source, source_size));
            result.mirrors.insert(
                window,
                MirrorPlacement {
                    cocoa_frame: cocoa_frame(rectangle.to_dimension()),
                    source: source.to_dimension(),
                    source_size,
                    scale,
                    border: None,
                    level: if floating {
                        WindowLevel::Floating
                    } else {
                        WindowLevel::Bottom
                    },
                },
            );
        }
    }

    for monitor in &state.monitors {
        let scale = monitor.scale.expect("macOS reports backing scale");
        let border_thickness = FractionalLength::from_pixels(monitor.border_thickness);
        let monitor_dimension = monitor.work_area.to_dimension();

        result.border_displays.insert(
            monitor.handle,
            BorderDisplayPlacement {
                bounds: monitor.bounds,
                cocoa_frame: cocoa_frame(monitor.bounds),
                scale,
            },
        );

        let tiling = TilingOverlayPlacement {
            cocoa_frame: cocoa_frame(monitor_dimension),
        };

        if let MonitorLayout::Tiled { windows, .. } = &monitor.layout {
            for (handle, layout) in windows {
                let Some(native) = scene.appearance(handle) else {
                    continue;
                };
                if matches!(native.representation, NativeRepresentation::Hidden) {
                    continue;
                }
                let is_highlighted = match layout {
                    WorkspaceEntry::Tiling {
                        visible_rectangle,
                        is_highlighted,
                        ..
                    } => {
                        if visible_rectangle.is_empty() {
                            continue;
                        }
                        *is_highlighted
                    }
                    WorkspaceEntry::Float { is_highlighted } => {
                        let displayed = match native.representation {
                            NativeRepresentation::Mirror { rectangle, .. } => scene
                                .proxy_overrides
                                .get(handle)
                                .map_or(rectangle, |geometry| geometry.visible),
                            _ => native.actual_frame,
                        };
                        if displayed.is_empty() {
                            continue;
                        }
                        *is_highlighted
                    }
                };
                let border = BorderWindow {
                    id: *handle,
                    is_highlighted,
                    urgent: state
                        .windows
                        .get(handle)
                        .is_some_and(|window| window.urgent),
                    thickness: border_thickness,
                    corner_radius: native.corner_radius,
                };
                if let NativeRepresentation::Mirror { .. } = native.representation {
                    if let Some(mirror) = result.mirrors.get_mut(handle) {
                        mirror.border = Some(border);
                    }
                } else {
                    result.borders.push(border);
                }
            }
        }

        result.tiling.insert(monitor.handle, tiling);
    }

    result
}

fn tab_placements_from_logical(
    state: &PublishedState<Logical>,
    overrides: &HashMap<ContainerId, TabBandGeometry<Logical>>,
) -> HashMap<ContainerId, TabBarPlacement> {
    let primary_full_height = state
        .monitors
        .iter()
        .find(|m| {
            m.bounds.x == FractionalCoordinate::ZERO && m.bounds.y == FractionalCoordinate::ZERO
        })
        .or_else(|| state.monitors.first())
        .map(|m| m.bounds.height)
        .unwrap_or(FractionalLength::ZERO);
    let cocoa_frame = |dim| dimension_to_ns_rect_cocoa(primary_full_height, dim);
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
            if !container.tabs.is_empty() {
                let (full, visible) = overrides.get(&container.id).map_or(
                    (container.tab_bar_band, container.visible_tab_bar_band),
                    |geometry| (geometry.full, geometry.visible),
                );
                result.insert(
                    container.id,
                    TabBarPlacement {
                        native_frame: cocoa_frame(visible.to_dimension()),
                        content: TabBarContent {
                            scale,
                            surface_size: visible.to_dimension().size(),
                            canvas_size: full.to_dimension().size(),
                            border: border_thickness,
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

/// Converts Quartz top-left coordinates to Cocoa bottom-left coordinates.
fn dimension_to_ns_rect_cocoa(
    primary_full_height: FractionalLength<Logical>,
    dim: Dimension<Logical>,
) -> NSRect {
    NSRect::new(
        NSPoint::new(
            dim.x.value(),
            (primary_full_height.offset() - dim.y.offset() - dim.height).value(),
        ),
        NSSize::new(dim.width.value(), dim.height.value()),
    )
}

#[cfg(test)]
pub(in crate::platform::macos) fn workspaces_from_published(
    state: &PublishedState<Logical>,
) -> Vec<crate::action::WorkspaceInfo> {
    project_workspaces(state)
}

fn project_workspaces(state: &PublishedState<Logical>) -> Vec<crate::action::WorkspaceInfo> {
    use crate::action::{WorkspaceInfo, WorkspaceState};
    use dome_core::publication::Attachment;

    state
        .workspaces
        .iter()
        .map(|ws| {
            let is_visible = state.monitors.iter().any(|m| m.active_workspace == ws.id);
            let (monitor_name, cg_display_id, gdi_device, ws_state) = match &ws.attachment {
                Attachment::Attached => {
                    match state.monitors.iter().find(|m| m.handle == ws.monitor) {
                        Some(m) => (
                            m.unique_name.clone(),
                            m.cg_display_id,
                            m.gdi_device.clone(),
                            WorkspaceState::Attached,
                        ),
                        None => (String::new(), None, None, WorkspaceState::Attached),
                    }
                }
                Attachment::Parked { origin } => {
                    (origin.clone(), None, None, WorkspaceState::Parked)
                }
            };
            WorkspaceInfo {
                name: ws.name.clone(),
                monitor: monitor_name,
                cg_display_id,
                gdi_device,
                state: ws_state,
                is_focused: ws.id == state.focused_workspace,
                is_visible,
            }
        })
        .collect()
}

#[cfg(test)]
pub(in crate::platform::macos) mod tests {
    use super::*;
    use crate::platform::macos::overlays::scene::{NativeAppearance, NativeAppearanceUpdate};
    use dome_core::PixelRect;

    use crate::action::Action;
    use dome_core::ReportedMonitor;
    use dome_core::test_harness::{TestCore, TestEffects};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn test_native_appearance() -> NativeAppearance {
        NativeAppearance {
            actual_frame: PixelRect::new(0, 0, 0, 0),
            corner_radius: FractionalLength::ZERO,
            native_focused: false,
            representation: NativeRepresentation::RealWindow,
        }
    }

    pub(in crate::platform::macos) fn dimension_to_ns_rect_cocoa(
        primary_full_height: FractionalLength<Logical>,
        dim: Dimension<Logical>,
    ) -> NSRect {
        super::dimension_to_ns_rect_cocoa(primary_full_height, dim)
    }

    #[test]
    fn convert_fractional_quartz_frame_inverts_y_against_full_primary_height() {
        let rectangle = dimension_to_ns_rect_cocoa(
            FractionalLength::new(900.5),
            Dimension::new(
                FractionalCoordinate::new(-100.25),
                FractionalCoordinate::new(31.75),
                FractionalLength::new(240.5),
                FractionalLength::new(150.25),
            ),
        );
        assert_eq!(
            rectangle,
            NSRect::new(NSPoint::new(-100.25, 718.5), NSSize::new(240.5, 150.25))
        );
    }

    #[test]
    fn registered_creates_native_appearance() {
        let mut scene = OverlayScene::new();
        let window = WindowHandle::new(1);
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: test_native_appearance(),
        });
        assert!(scene.native_appearance(&window).is_some());
    }

    #[test]
    fn retired_removes_native_appearance() {
        let mut scene = OverlayScene::new();
        let window = WindowHandle::new(1);
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: test_native_appearance(),
        });
        scene.update_native_appearance(NativeAppearanceUpdate::Retired(window));
        assert!(scene.native_appearance(&window).is_none());
    }

    #[test]
    fn changed_without_prior_registration_is_ignored() {
        let mut scene = OverlayScene::new();
        let window = WindowHandle::new(1);
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: test_native_appearance(),
        });
        assert!(scene.native_appearance(&window).is_none());
    }

    #[test]
    fn taking_pending_redraw_clears_state() {
        let mut scene = OverlayScene::new();
        scene.request_redraw();
        assert!(scene.take_redraw_pending());
        assert!(!scene.take_redraw_pending());
    }

    #[test]
    fn every_scene_update_makes_drawing_eligible() {
        let mut scene = OverlayScene::new();
        let window = WindowHandle::new(1);
        assert!(!scene.take_redraw_pending());

        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: test_native_appearance(),
        });
        assert!(scene.take_redraw_pending());

        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: test_native_appearance(),
        });
        assert!(scene.take_redraw_pending());

        scene.update_native_appearance(NativeAppearanceUpdate::Retired(window));
        assert!(scene.take_redraw_pending());

        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: test_native_appearance(),
        });
        assert!(scene.take_redraw_pending());
        assert!(scene.native_appearance(&window).is_none());
    }

    pub(in crate::platform::macos) fn published_tabbed_state()
    -> (dome_core::PublishedState<Logical>, dome_core::ContainerId) {
        #[derive(Debug, Clone)]
        struct TestMetadata(String);
        impl std::fmt::Display for TestMetadata {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
        impl dome_core::WindowMetadata for TestMetadata {
            fn app_name(&self) -> Option<String> {
                None
            }
            fn title(&self) -> Option<&str> {
                Some(&self.0)
            }
            fn set_title(&mut self, title: String) {
                self.0 = title;
            }
            fn clone_box(&self) -> Box<dyn dome_core::WindowMetadata> {
                Box::new(self.clone())
            }
            fn matches_window_matcher(&self, _: &dome_core::WindowMatcher) -> bool {
                false
            }
            fn to_window_matcher(&self) -> dome_core::WindowMatcher {
                dome_core::WindowMatcher::default()
            }
        }
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        effects
            .borrow_mut()
            .files
            .insert("scene-test.lua".to_owned(), "return {}".to_owned());
        let mut core = futures::executor::block_on(TestCore::new(
            "scene-test.lua".to_owned(),
            "unused.json".to_owned(),
            vec![ReportedMonitor::<Logical> {
                handle: MonitorHandle::new(1),
                device_name: "screen".to_string(),
                bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
                work_area: PixelRect::new(0, 20, 1200, 780),
                scale: Some(1.0),
                cg_display_id: None,
                gdi_device: None,
            }],
            MonitorHandle::new(1),
            effects,
        ))
        .unwrap();
        let handle = core.handle();
        let now = tokio::time::Instant::now();
        core.step(now);
        for id in 1..=3 {
            handle.insert_window(
                WindowHandle::new(id),
                Box::new(TestMetadata(format!("window-{id}"))),
                PixelRect::new(0, 0, 300, 200),
                false,
            );
        }
        handle.window_focused(WindowHandle::new(3), false);
        handle.handle_action(Action::Toggle {
            target: crate::action::ToggleTarget::Layout,
        });
        let state = core.step(now).state;
        core.stop(now);
        let dome_core::MonitorLayout::Tiled {
            tabbed_containers, ..
        } = &state.monitors[0].layout
        else {
            panic!("tabbed state is tiled")
        };
        (
            state.clone(),
            tabbed_containers.first().expect("tabbed container").id,
        )
    }

    #[test]
    fn publication_makes_drawing_eligible_and_preserves_pending_work() {
        let (publication, _) = published_tabbed_state();
        let mut scene = OverlayScene::new();
        assert!(!scene.has_publication());
        assert!(!scene.take_redraw_pending());

        scene.replace_publication(publication.clone());
        assert!(scene.has_publication());
        assert!(scene.take_redraw_pending());

        scene.replace_publication(publication.clone());
        scene.replace_publication(publication);
        assert!(scene.take_redraw_pending());
        assert!(!scene.take_redraw_pending());
    }

    #[test]
    fn render_inputs_join_latest_publication_and_native_appearance() {
        let (mut publication, container) = published_tabbed_state();
        let window = *publication.windows.keys().next().unwrap();
        publication.selected_window = None;
        let expected_focus = Some((publication.focused_monitor, publication.focused_workspace));
        let expected_theme = publication.appearance.theme;
        let expected_font = publication.appearance.font.clone();

        let mut scene = OverlayScene::new();
        assert!(scene.render_inputs().is_none());
        scene.replace_publication(publication.clone());
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: test_native_appearance(),
        });
        let first = scene.render_inputs().unwrap();
        assert!(first.tabs.contains_key(&container));
        assert_eq!(first.appearance.theme, expected_theme);
        assert_eq!(first.appearance.font, expected_font);
        assert_eq!(first.overlay_focus_candidate, expected_focus);
        assert_eq!(first.workspaces.len(), publication.workspaces.len());
        assert!(
            first
                .overlays
                .border_displays
                .contains_key(&publication.focused_monitor)
        );

        publication.selected_window = Some(window);
        scene.replace_publication(publication);
        let latest = scene.render_inputs().unwrap();
        assert_eq!(latest.overlay_focus_candidate, None);
    }

    fn set_shown_windows(
        state: &mut dome_core::PublishedState<Logical>,
        workspace: dome_core::WorkspaceId,
        windows: Vec<(dome_core::WindowHandle, dome_core::WorkspaceEntry<Logical>)>,
    ) {
        let monitor = state
            .monitors
            .iter_mut()
            .find(|monitor| monitor.active_workspace == workspace)
            .expect("the workspace is shown");
        match &mut monitor.layout {
            dome_core::MonitorLayout::Tiled { windows: shown, .. } => *shown = windows,
            layout => {
                *layout = dome_core::MonitorLayout::Tiled {
                    windows,
                    tabbed_containers: Vec::new(),
                }
            }
        }
    }

    #[test]
    fn tiled_borders_follow_visible_content_and_published_thickness() {
        let (mut logical, _) = published_tabbed_state();
        let window = *logical.windows.keys().next().unwrap();
        let workspace = logical.windows[&window].workspace.unwrap();
        let monitor = logical
            .monitors
            .iter_mut()
            .find(|monitor| monitor.active_workspace == workspace)
            .unwrap();
        monitor.border_thickness = dome_core::Length::new(3);
        let rectangle = PixelRect::new(-20, 10, 100, 80);
        let mut scene = OverlayScene::new();
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: NativeAppearance {
                actual_frame: rectangle,
                corner_radius: FractionalLength::new(7.0),
                native_focused: false,
                representation: NativeRepresentation::RealWindow,
            },
        });
        for (visible_rectangle, urgent) in [
            (rectangle, false),
            (rectangle, true),
            (rectangle, false),
            (PixelRect::new(0, 20, 80, 70), true),
            (PixelRect::new(0, 0, 0, 0), true),
        ] {
            logical.windows.get_mut(&window).unwrap().urgent = urgent;
            set_shown_windows(
                &mut logical,
                workspace,
                vec![(
                    window,
                    dome_core::WorkspaceEntry::Tiling {
                        rectangle,
                        visible_rectangle,
                        is_highlighted: true,
                    },
                )],
            );
            scene.replace_publication(logical.clone());
            let projected = overlay_placements(scene.publication().unwrap(), &scene);
            if visible_rectangle.is_empty() {
                assert!(projected.borders.is_empty());
            } else {
                assert_eq!(projected.borders.len(), 1);
                let border = &projected.borders[0];
                assert_eq!(border.id, window);
                assert_eq!(border.thickness, FractionalLength::new(3.0));
                assert_eq!(border.corner_radius, FractionalLength::new(7.0));
                assert!(border.is_highlighted);
                assert_eq!(border.urgent, urgent);
            }
            assert!(projected.mirrors.is_empty());
        }
    }

    #[test]
    fn unequal_display_heights_keep_cocoa_frames_fixed_when_secondary_is_focused() {
        use dome_core::test_harness::{TestCore, TestEffects};
        use dome_core::{MonitorHandle, ReportedMonitor};
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        use std::cell::RefCell;
        use std::rc::Rc;

        let primary = MonitorHandle::new(1);
        let secondary = MonitorHandle::new(2);
        let (fixture, _) = published_tabbed_state();
        let (&window, managed) = fixture.windows.iter().next().unwrap();
        let rectangle = PixelRect::new(-40, 50, 800, 600);
        let mut logical = {
            let effects = Rc::new(RefCell::new(TestEffects::default()));
            effects
                .borrow_mut()
                .files
                .insert("projection-test.lua".to_owned(), "return {}".to_owned());
            let mut core = futures::executor::block_on(TestCore::<Logical>::new(
                "projection-test.lua".to_owned(),
                "unused.json".to_owned(),
                vec![
                    ReportedMonitor {
                        handle: primary,
                        device_name: "primary".to_string(),
                        bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
                        work_area: PixelRect::new(0, 20, 1200, 780),
                        scale: Some(1.0),
                        cg_display_id: None,
                        gdi_device: None,
                    },
                    ReportedMonitor {
                        handle: secondary,
                        device_name: "secondary".to_string(),
                        bounds: PixelRect::new(1200, -100, 1600, 1000).to_dimension(),
                        work_area: PixelRect::new(1200, -80, 1600, 980),
                        scale: Some(2.0),
                        cg_display_id: None,
                        gdi_device: None,
                    },
                ],
                primary,
                effects,
            ))
            .unwrap();
            let now = tokio::time::Instant::now();
            let handle = core.handle();
            core.step(now);
            handle.insert_window(window, managed.metadata.clone(), rectangle, false);
            let state = core.step(now).state;
            assert!(state.windows.contains_key(&window));
            core.stop(now);
            state
        };
        assert_eq!(logical.monitors.len(), 2);
        assert_eq!(logical.focused_monitor, primary);
        for (monitor, height) in [(primary, 800.0), (secondary, 1000.0)] {
            let published = logical
                .monitors
                .iter()
                .find(|entry| entry.handle == monitor)
                .unwrap();
            assert_eq!(published.bounds.height, FractionalLength::new(height));
        }
        // Keep the secondary first so vector order cannot substitute for the Quartz origin.
        logical
            .monitors
            .sort_by_key(|monitor| monitor.handle == primary);
        let mut scene = OverlayScene::new();
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: NativeAppearance {
                actual_frame: rectangle,
                corner_radius: FractionalLength::ZERO,
                native_focused: false,
                representation: NativeRepresentation::Mirror {
                    rectangle,
                    source: PixelRect::new(0, 0, 800, 600),
                    source_size: rectangle.size(),
                    scale: 1.0,
                    floating: false,
                },
            },
        });
        for focused_monitor in [primary, secondary, primary] {
            logical.focused_monitor = focused_monitor;
            scene.replace_publication(logical.clone());
            let projected = overlay_placements(scene.publication().unwrap(), &scene);
            assert_eq!(
                projected.border_displays[&primary].cocoa_frame,
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1200.0, 800.0)),
            );
            assert_eq!(
                projected.border_displays[&secondary].cocoa_frame,
                NSRect::new(NSPoint::new(1200.0, -100.0), NSSize::new(1600.0, 1000.0)),
            );
            assert_eq!(
                projected.tiling[&primary].cocoa_frame,
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1200.0, 780.0)),
            );
            assert_eq!(
                projected.tiling[&secondary].cocoa_frame,
                NSRect::new(NSPoint::new(1200.0, -100.0), NSSize::new(1600.0, 980.0)),
            );
            assert_eq!(
                projected.mirrors[&window].cocoa_frame,
                NSRect::new(NSPoint::new(-40.0, 150.0), NSSize::new(800.0, 600.0)),
            );
        }
    }

    #[test]
    fn native_only_mirror_changes_and_retirement_drive_the_real_renderer_projection() {
        use dome_core::WorkspaceEntry;
        let (mut logical, _) = published_tabbed_state();
        let window = *logical.windows.keys().next().unwrap();
        let workspace = logical.windows[&window].workspace.unwrap();
        set_shown_windows(
            &mut logical,
            workspace,
            vec![(
                window,
                WorkspaceEntry::Float {
                    is_highlighted: true,
                },
            )],
        );
        logical.selected_window = Some(window);
        logical.windows.get_mut(&window).unwrap().urgent = true;
        let mut scene = OverlayScene::new();
        scene.replace_publication(logical.clone());
        let rectangle = PixelRect::new(-40, 50, 800, 600);
        let mut presentation = NativeAppearance {
            actual_frame: rectangle,
            corner_radius: FractionalLength::new(7.0),
            native_focused: false,
            representation: NativeRepresentation::Mirror {
                rectangle,
                source: PixelRect::new(0, 0, 800, 600),
                source_size: rectangle.size(),
                scale: 2.0,
                floating: true,
            },
        };
        scene.update_native_appearance(NativeAppearanceUpdate::Registered {
            window,
            appearance: presentation.clone(),
        });
        let projected = overlay_placements(scene.publication().unwrap(), &scene);
        assert_eq!(
            projected.mirrors[&window].source,
            PixelRect::new(0, 0, 800, 600).to_dimension()
        );
        assert_eq!(projected.mirrors[&window].cocoa_frame.size.width, 800.0);
        assert!(projected.borders.is_empty());
        let border = projected.mirrors[&window].border.unwrap();
        assert_eq!(border.id, window);
        assert!(border.is_highlighted);
        assert!(border.urgent);
        assert_eq!(border.corner_radius, FractionalLength::new(7.0));

        let calculated_full = PixelRect::new(-20, 70, 900, 700);
        let calculated_visible = PixelRect::new(10, 100, 700, 500);
        scene.apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
            tab_bands: Vec::new(),
            proxies: vec![ProxyGeometry {
                window,
                full: calculated_full,
                visible: calculated_visible,
            }],
        });
        let calculated = overlay_placements(scene.publication().unwrap(), &scene);
        let mirror = &calculated.mirrors[&window];
        assert_eq!(mirror.source_size, calculated_full.size());
        assert_eq!(
            mirror.source,
            PixelRect::new(30, 30, 700, 500).to_dimension()
        );
        assert_eq!(mirror.cocoa_frame.size.width, 700.0);
        assert_eq!(mirror.scale, 2.0);
        assert!(mirror.is_floating());
        scene.apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
            proxies: Vec::new(),
            tab_bands: Vec::new(),
        });

        presentation.native_focused = true;
        presentation.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let focused = overlay_placements(scene.publication().unwrap(), &scene);
        assert!(focused.mirrors.is_empty());
        assert_eq!(focused.borders, vec![border]);

        set_shown_windows(
            &mut logical,
            workspace,
            vec![(
                window,
                WorkspaceEntry::Float {
                    is_highlighted: false,
                },
            )],
        );
        scene.replace_publication(logical.clone());
        presentation.native_focused = false;
        presentation.corner_radius = FractionalLength::new(12.0);
        presentation.representation = NativeRepresentation::Mirror {
            rectangle,
            source: PixelRect::new(10, 20, 800, 600),
            source_size: dome_core::Size::new(850, 650),
            scale: 1.5,
            floating: true,
        };
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let unfocused = overlay_placements(scene.publication().unwrap(), &scene);
        assert!(unfocused.borders.is_empty());
        let mirror = &unfocused.mirrors[&window];
        assert_eq!(
            mirror.source,
            PixelRect::new(10, 20, 800, 600).to_dimension()
        );
        assert_eq!(mirror.source_size, dome_core::Size::new(850, 650));
        assert_ne!(mirror.source_size, presentation.actual_frame.size());
        assert_eq!(mirror.scale, 1.5);
        assert!(!mirror.border.unwrap().is_highlighted);
        assert_eq!(
            mirror.border.unwrap().corner_radius,
            FractionalLength::new(12.0)
        );

        set_shown_windows(
            &mut logical,
            workspace,
            vec![(
                window,
                WorkspaceEntry::Tiling {
                    rectangle,
                    visible_rectangle: rectangle,
                    is_highlighted: false,
                },
            )],
        );
        scene.replace_publication(logical.clone());
        let tiled = overlay_placements(scene.publication().unwrap(), &scene);
        assert_eq!(tiled.mirrors[&window].border, mirror.border);
        assert!(tiled.borders.is_empty());

        presentation.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let tiled = overlay_placements(scene.publication().unwrap(), &scene);
        assert!(tiled.mirrors.is_empty());
        assert_eq!(tiled.borders, vec![mirror.border.unwrap()]);

        presentation.representation = NativeRepresentation::Hidden;
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation.clone(),
        });
        let hidden = overlay_placements(scene.publication().unwrap(), &scene);
        assert!(hidden.borders.is_empty());
        assert!(hidden.mirrors.is_empty());
        presentation.representation = NativeRepresentation::RealWindow;
        scene.update_native_appearance(NativeAppearanceUpdate::Retired(window));
        scene.replace_publication(logical);
        scene.update_native_appearance(NativeAppearanceUpdate::Changed {
            window,
            appearance: presentation,
        });
        let retired = overlay_placements(scene.publication().unwrap(), &scene);
        assert!(retired.mirrors.is_empty());
        assert!(retired.borders.is_empty());
        assert!(!retired.tiling.is_empty());
    }
}
