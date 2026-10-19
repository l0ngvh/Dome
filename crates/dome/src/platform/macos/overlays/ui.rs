use super::borders::{BorderOverlay, TilingOverlay, compose_borders};
use super::capture::{CaptureHandle, FrameTarget};
use super::drawing::WgpuContext;
use super::mirror_overlays::MirrorOverlay;
use super::placements::{OverlayPlacements, TabBarPlacement};
use super::tab_bar::TabBarOverlay;
use crate::config::Appearance;
use crate::platform::macos::window_server::OrderedWindowSample;
use dome_core::{ContainerId, MonitorHandle, WindowHandle};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub(in crate::platform::macos) struct NativeOverlays {
    tiling: HashMap<MonitorHandle, TilingOverlay>,
    tabs: HashMap<ContainerId, TabBarOverlay>,
    borders: HashMap<MonitorHandle, BorderOverlay>,
    mirrors: HashMap<WindowHandle, MirrorOverlay>,
    gpu: Rc<WgpuContext>,
    captures: CaptureHandle,
    core_handle: dome_core::CoreHandle<dome_core::Logical>,
}

impl NativeOverlays {
    pub(in crate::platform::macos) fn new(
        gpu: Rc<WgpuContext>,
        captures: CaptureHandle,
        core_handle: dome_core::CoreHandle<dome_core::Logical>,
    ) -> Self {
        Self {
            tiling: HashMap::new(),
            tabs: HashMap::new(),
            borders: HashMap::new(),
            mirrors: HashMap::new(),
            gpu,
            captures,
            core_handle,
        }
    }
}

impl NativeOverlays {
    pub(in crate::platform::macos) fn retire(
        &mut self,
        window: WindowHandle,
    ) -> impl Sized + use<> {
        self.mirrors.remove(&window)
    }

    pub(in crate::platform::macos) fn paint_retained(&mut self) {
        for mirror in self.mirrors.values_mut() {
            mirror.present();
        }
        for border in self.borders.values_mut() {
            border.paint();
        }
        for tab in self.tabs.values() {
            tab.render();
        }
    }

    pub(in crate::platform::macos) fn take_windows(&mut self) -> impl Sized + use<> {
        (
            std::mem::take(&mut self.tiling),
            std::mem::take(&mut self.tabs),
            std::mem::take(&mut self.borders),
            std::mem::take(&mut self.mirrors),
        )
    }

    pub(in crate::platform::macos) fn request_capture_recovery(&self) {
        for mirror in self.mirrors.values() {
            mirror.request_recovery();
        }
    }

    pub(in crate::platform::macos) fn deliver_frame(
        &mut self,
        target: &FrameTarget,
        surface: &objc2::rc::Retained<objc2_io_surface::IOSurface>,
    ) {
        if let Some(mirror) = self.mirrors.get_mut(&target.window) {
            mirror.receive(target, surface.clone());
        }
    }
}

impl NativeOverlays {
    pub(in crate::platform::macos) fn reconcile(
        &mut self,
        placements: &OverlayPlacements,
        appearance: &Appearance,
        sample: Option<&OrderedWindowSample>,
    ) -> anyhow::Result<()> {
        self.tiling
            .retain(|id, _| placements.tiling.contains_key(id));
        self.borders
            .retain(|id, _| placements.border_displays.contains_key(id));
        self.mirrors
            .retain(|id, _| placements.mirrors.contains_key(id));
        for (id, placement) in &placements.tiling {
            let overlay = self
                .tiling
                .entry(*id)
                .or_insert_with(|| TilingOverlay::new(placement));
            overlay.update(placement);
        }
        let theme = crate::theme::Theme::from_flavor(appearance.theme);
        for (id, placement) in &placements.mirrors {
            let overlay = self.mirrors.entry(*id).or_insert_with(|| {
                MirrorOverlay::new(
                    *id,
                    placement,
                    &theme,
                    &self.captures,
                    self.core_handle.clone(),
                )
            });
            overlay.update(placement, &theme);
        }
        for overlay in self.mirrors.values_mut() {
            overlay.present();
        }
        for (id, display) in &placements.border_displays {
            self.borders
                .entry(*id)
                .or_insert_with(|| BorderOverlay::new(&self.gpu, appearance, display));
        }
        let targets = placements
            .borders
            .iter()
            .map(|border| (border.id, *border))
            .collect();
        let excluded = self
            .borders
            .values()
            .map(|border| border.window.window_handle())
            .collect::<anyhow::Result<HashSet<_>>>();
        let composed = match (sample, excluded) {
            (Some(sample), Ok(excluded)) => {
                compose_borders(sample, &targets, &excluded, &placements.border_displays)
            }
            (_, Err(error)) => {
                tracing::trace!(%error, "Border exclusion identity unavailable");
                HashMap::new()
            }
            _ => HashMap::new(),
        };
        for (id, border) in &mut self.borders {
            if let Some(content) = composed.get(id).filter(|content| !content.is_empty()) {
                border.update(&placements.border_displays[id], content, appearance);
                border.window.set_visible(true);
                border.paint();
            } else {
                border.hide();
            }
        }
        Ok(())
    }

    pub(in crate::platform::macos) fn reconcile_tabs(
        &mut self,
        tabs: &HashMap<ContainerId, TabBarPlacement>,
        appearance: &Appearance,
        coverage_check: super::window_input::CoverageCheck,
    ) {
        self.tabs.retain(|id, _| tabs.contains_key(id));
        for (id, placement) in tabs {
            let overlay = self.tabs.entry(*id).or_insert_with(|| {
                TabBarOverlay::new(
                    &self.gpu,
                    appearance,
                    *id,
                    placement,
                    self.core_handle.clone(),
                    coverage_check.clone(),
                )
            });
            overlay.set_appearance(appearance);
            overlay.update(placement);
        }
        for overlay in self.tabs.values() {
            overlay.render();
        }
    }

    pub(in crate::platform::macos) fn focus_tiling(&self, id: MonitorHandle) {
        if let Some(overlay) = self.tiling.get(&id) {
            overlay.focus();
        }
    }
}
