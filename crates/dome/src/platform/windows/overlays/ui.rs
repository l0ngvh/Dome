use std::cell::RefCell;
use std::collections::{HashMap, hash_map::Entry};
use std::rc::Rc;
use tokio::time::Instant;

use super::OverlayPlacements;
use super::TabBarPlacement;
use super::borders::{BorderOverlay, BorderPaintContent, BorderTarget};
use super::drawing::{SharedRenderer, WgpuContext};
use super::tab_bar::TabBarOverlay;
use super::thumbnail_overlays::ThumbnailOverlay;
use super::ui_window::{Window, WindowAttributes};
use crate::config::Appearance;
use crate::platform::windows::events::EventSender;
use crate::platform::windows::win32::{
    DisplayEvent, NativeWindowOrder, native_is_below, native_is_topmost,
};
use crate::platform::windows::window_server::ReportedFrame;
use crate::theme::Theme;
use dome_core::{ContainerId, Point, Size, WindowHandle};

#[derive(Clone, Copy)]
pub(in crate::platform::windows) enum SinkOrder {
    Below(WindowHandle),
    NormalTop,
}

pub(in crate::platform::windows) struct SinkInstructions {
    pub order: SinkOrder,
    pub parked_windows: Vec<WindowHandle>,
}

pub(in crate::platform::windows) struct NativeOverlays {
    borders: HashMap<WindowHandle, BorderOverlay>,
    tabs: HashMap<ContainerId, TabBarOverlay>,
    thumbnails: HashMap<WindowHandle, ThumbnailOverlay>,
    sink: Option<Window>,
    drawing: Rc<RefCell<SharedRenderer>>,
    core_handle: dome_core::CoreHandle<dome_core::Physical>,
    dpi_changes: EventSender<DisplayEvent>,
}

impl NativeOverlays {
    pub(in crate::platform::windows) fn new(
        dpi_changes: EventSender<DisplayEvent>,
        core_handle: dome_core::CoreHandle<dome_core::Physical>,
        graphics: WgpuContext,
        repaint: impl Fn(egui::RequestRepaintInfo) + Send + Sync + 'static,
    ) -> Self {
        Self {
            borders: HashMap::new(),
            tabs: HashMap::new(),
            thumbnails: HashMap::new(),
            sink: None,
            drawing: SharedRenderer::new(graphics, repaint),
            core_handle,
            dpi_changes,
        }
    }

    pub(in crate::platform::windows) fn retire(
        &mut self,
        window: WindowHandle,
    ) -> impl Sized + use<> {
        (
            self.borders.remove(&window),
            self.thumbnails.remove(&window),
        )
    }

    pub(in crate::platform::windows) fn paint_retained(&mut self) {
        for border in self.borders.values_mut() {
            border.paint();
        }
        for tab in self.tabs.values_mut() {
            tab.paint();
        }
        self.drawing.borrow_mut().finish_turn();
    }

    pub(in crate::platform::windows) fn take_windows(&mut self) -> impl Sized + use<> {
        (
            std::mem::take(&mut self.borders),
            std::mem::take(&mut self.tabs),
            std::mem::take(&mut self.thumbnails),
            self.sink.take(),
        )
    }

    pub(in crate::platform::windows) fn ensure_sink(&mut self) -> anyhow::Result<()> {
        if self.sink.is_none() {
            self.sink = Some(Window::new(
                &WindowAttributes {
                    position: Point::new(-32000, -32000),
                    size: Size::new(1, 1),
                    click_through: false,
                    focusable: true,
                    redirection_bitmap: true,
                    dpi_changes: None,
                },
                None,
            )?);
        }
        if let Some(sink) = &self.sink {
            sink.set_visible(true);
        }
        Ok(())
    }

    pub(in crate::platform::windows) fn sink_hwnd(
        &self,
    ) -> Option<windows::Win32::Foundation::HWND> {
        self.sink.as_ref().map(|w| w.hwnd())
    }

    pub(in crate::platform::windows) fn reconcile(
        &mut self,
        placements: &OverlayPlacements,
        appearance: &Appearance,
        sink: &SinkInstructions,
        reported: &HashMap<WindowHandle, ReportedFrame>,
    ) -> anyhow::Result<()> {
        self.borders
            .retain(|id, _| placements.retained_borders.contains(id));
        self.thumbnails
            .retain(|id, _| placements.thumbnails.contains_key(id));
        for border in self.borders.values_mut() {
            border.set_appearance(appearance);
        }
        let theme = Theme::from_flavor(appearance.theme);
        self.reconcile_thumbnails(placements);
        if let Err(error) = self.reconcile_sink(sink) {
            tracing::warn!(%error, operation = "create_focus_sink", "Focus sink unavailable");
        }
        for (id, border) in &mut self.borders {
            if !placements
                .borders
                .iter()
                .any(|candidate| candidate.id == *id)
            {
                border.hide();
            }
        }
        for candidate in &placements.borders {
            let id = candidate.id;
            let target = self.border_target(id, placements, reported);
            let selected = target.and_then(|target| {
                BorderPaintContent::new(target, candidate, &theme).map(|content| (target, content))
            });
            let Some((target, content)) = selected else {
                if let Some(border) = self.borders.get_mut(&id) {
                    border.hide();
                }
                continue;
            };
            let border = match self.borders.entry(id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => match BorderOverlay::new(
                    self.dpi_changes.clone(),
                    &self.drawing,
                    appearance,
                    content,
                ) {
                    Ok(border) => entry.insert(border),
                    Err(error) => {
                        tracing::warn!(window_handle = %id, %error, operation = "create_border", "Border creation failed");
                        continue;
                    }
                },
            };
            if let Err(error) = border
                .update(target, content)
                .and_then(|()| border.repair_order(target.native))
            {
                tracing::debug!(window_handle = %id, %error, operation = "hide_border", reason = "placement_unavailable", "Border hidden after placement rejection");
                border.hide();
            } else {
                border.show();
                border.paint();
            }
        }
        for tab in self.tabs.values_mut() {
            tab.paint();
        }
        self.drawing.borrow_mut().finish_turn();
        Ok(())
    }

    pub(in crate::platform::windows) fn repaint(
        &mut self,
        viewport: egui::ViewportId,
        deadline: Instant,
    ) {
        self.drawing.borrow_mut().repaint(viewport, deadline);
    }

    pub(in crate::platform::windows) fn reconcile_tabs_from_logical(
        &mut self,
        tabs: &HashMap<ContainerId, TabBarPlacement>,
        appearance: &Appearance,
        coverage_check: super::window_input::CoverageCheck,
    ) {
        self.tabs.retain(|id, _| tabs.contains_key(id));
        for (id, placement) in tabs {
            if placement.native_frame.is_empty() {
                continue;
            }
            let overlay = match self.tabs.entry(*id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => match TabBarOverlay::new(
                    self.core_handle.clone(),
                    &self.drawing,
                    appearance.clone(),
                    *id,
                    placement,
                    coverage_check.clone(),
                ) {
                    Ok(overlay) => entry.insert(overlay),
                    Err(error) => {
                        tracing::warn!(container_id = ?id, %error, operation = "create_tab_bar", "Tab bar creation failed");
                        continue;
                    }
                },
            };
            overlay.set_appearance(appearance);
            overlay.update(placement);
        }
    }

    fn border_target(
        &self,
        id: WindowHandle,
        placements: &OverlayPlacements,
        reported: &HashMap<WindowHandle, ReportedFrame>,
    ) -> Option<BorderTarget> {
        if placements.thumbnails.contains_key(&id) {
            return self.thumbnails.get(&id)?.border_target();
        }
        let reported = reported.get(&id)?;
        Some(BorderTarget {
            native: id,
            frame: reported.frame,
            scale: reported.scale,
        })
    }

    fn reconcile_thumbnails(&mut self, placements: &OverlayPlacements) {
        for (id, placement) in &placements.thumbnails {
            let overlay = match self.thumbnails.entry(*id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    match ThumbnailOverlay::new(self.core_handle.clone(), *id, placement) {
                        Ok(overlay) => entry.insert(overlay),
                        Err(error) => {
                            tracing::warn!(window_handle = %id, %error, operation = "create_thumbnail", "Thumbnail creation failed");
                            continue;
                        }
                    }
                }
            };
            if let Err(error) = overlay.update(placement) {
                tracing::debug!(window_handle = %id, %error, operation = "place_thumbnail", target = ?placement.frame, reason = "placement_unavailable", "Thumbnail border target unavailable");
            }
        }
    }

    fn reconcile_sink(&mut self, instructions: &SinkInstructions) -> anyhow::Result<()> {
        if self.sink.is_none() {
            self.sink = Some(Window::new(
                &WindowAttributes {
                    position: Point::new(-32000, -32000),
                    size: Size::new(1, 1),
                    click_through: false,
                    focusable: true,
                    redirection_bitmap: true,
                    dpi_changes: None,
                },
                None,
            )?);
        }
        let sink = self.sink.as_ref().expect("created focus sink");
        sink.set_visible(true);
        let id = crate::platform::windows::win32::window_handle(sink.hwnd());
        let topmost = native_is_topmost(id);
        if topmost == Some(true) {
            let _ = sink.set_z_order(NativeWindowOrder::NotTopmost);
        }
        let misplaced_parked = instructions
            .parked_windows
            .iter()
            .any(|parked| native_is_below(*parked, id) == Some(false));
        match instructions.order {
            SinkOrder::Below(reference) => {
                if let Some(reference_topmost) = native_is_topmost(reference) {
                    let below = native_is_below(id, reference);
                    if topmost == Some(true) || below == Some(false) || misplaced_parked {
                        let _ = sink.set_z_order(if reference_topmost {
                            NativeWindowOrder::Top
                        } else {
                            NativeWindowOrder::After(reference)
                        });
                    }
                }
            }
            SinkOrder::NormalTop => {
                if topmost == Some(true) || misplaced_parked {
                    let _ = sink.set_z_order(NativeWindowOrder::Top);
                }
            }
        }
        Ok(())
    }
}
