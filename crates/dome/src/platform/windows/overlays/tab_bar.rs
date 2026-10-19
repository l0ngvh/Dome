use std::cell::RefCell;
use std::rc::Rc;

use super::TabBarPlacement;
use super::drawing::{RenderedWindow, SharedRenderer};
use super::ui_window::{WindowAttributes, WindowInput};
use super::window_input::CoverageCheck;
use crate::config::Appearance;
use crate::platform::overlay_renderer::OverlayRenderer;
use crate::platform::tab_bar::TabBarWidget;
use dome_core::{ContainerId, Physical, Size};

pub(super) struct TabBarOverlay {
    widget: Rc<RefCell<TabBarWidget>>,
    output: RenderedWindow,
    scale: f64,
    size: Size<Physical>,
}

impl TabBarOverlay {
    pub(super) fn new(
        core_handle: dome_core::CoreHandle<dome_core::Physical>,
        drawing: &Rc<RefCell<SharedRenderer>>,
        appearance: Appearance,
        container_id: ContainerId,
        placement: &TabBarPlacement,
        coverage_check: CoverageCheck,
    ) -> anyhow::Result<Self> {
        let rect = placement.native_frame;
        let (renderer, drawing) = SharedRenderer::create_drawing(drawing, rect.size())?;
        let renderer = OverlayRenderer::new(renderer, appearance.theme, &appearance.font);
        let mut widget = TabBarWidget::new(renderer, container_id, placement.content.scale);
        widget.set_content(placement.content.clone());
        let renderer = widget.prepare_drawing();
        let widget = Rc::new(RefCell::new(widget));
        let output = RenderedWindow::new(
            drawing,
            &renderer,
            &WindowAttributes {
                position: rect.position(),
                size: rect.size(),
                click_through: false,
                focusable: false,
                redirection_bitmap: false,
                dpi_changes: None,
            },
            Some(WindowInput::Tabs(
                widget.clone(),
                core_handle,
                coverage_check,
            )),
        )?;
        Ok(Self {
            widget,
            output,
            scale: placement.content.scale,
            size: rect.size(),
        })
    }

    pub(super) fn update(&mut self, placement: &TabBarPlacement) {
        self.widget
            .borrow_mut()
            .set_content(placement.content.clone());
        self.scale = placement.content.scale;
        self.size = placement.native_frame.size();
        let _ = self
            .output
            .window
            .set_frame(placement.native_frame.position(), self.size);
        self.output.window.set_visible(true);
    }

    pub(super) fn paint(&mut self) {
        let renderer = self.widget.borrow_mut().prepare_drawing();
        self.output.paint(&renderer, self.scale as f32, self.size);
    }

    pub(super) fn set_appearance(&mut self, appearance: &Appearance) {
        self.widget
            .borrow_mut()
            .set_style(appearance.theme, &appearance.font);
    }
}

impl Drop for TabBarOverlay {
    fn drop(&mut self) {
        let mut renderer = self.widget.borrow_mut().prepare_retirement();
        renderer.retire();
    }
}
