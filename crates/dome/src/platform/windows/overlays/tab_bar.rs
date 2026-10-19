use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use super::TabBarPlacement;
use super::drawing::{RenderedWindow, SharedRenderer};
use super::ui_window::{WindowAttributes, WindowInput};
use crate::config::Appearance;
use crate::platform::tab_bar::{TabBarContent, TabPaintContent, TabTarget, tab_paint_callback};
use crate::theme::{Flavor, Theme};
use dome_core::font::FontConfig;
use dome_core::{ContainerId, Physical, Size};

pub(super) struct TabBarWidget<Processor = super::Renderer> {
    processor: Processor,
    paint: Arc<Mutex<TabPaintContent>>,
    events: Vec<egui::Event>,
    scale: f64,
}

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
    ) -> anyhow::Result<Self> {
        let rect = placement.native_frame;
        let (renderer, drawing) =
            SharedRenderer::create_drawing(drawing, rect.size(), &appearance)?;
        let mut widget = TabBarWidget::new(
            renderer,
            container_id,
            Theme::from_flavor(appearance.theme),
            placement.content.scale,
        );
        widget.set_content(placement.content.clone());
        let renderer = widget.prepare_drawing().clone();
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
            Some(WindowInput::Tabs(widget.clone(), core_handle)),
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
        if let Err(error) = self
            .output
            .window
            .set_frame(placement.native_frame.position(), self.size)
        {
            tracing::warn!(frame = %placement.native_frame, %error, "Tab bar placement failed");
        }
        self.output.window.set_visible(true);
    }

    pub(super) fn paint(&mut self) {
        let renderer = self.widget.borrow_mut().prepare_drawing().clone();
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
        let mut widget = self.widget.borrow_mut();
        let renderer = widget.prepare_retirement();
        renderer.retire();
    }
}

impl<Processor: CallbackProcessor> TabBarWidget<Processor> {
    pub(super) fn scale(&self) -> f64 {
        self.scale
    }

    pub(super) fn push_pointer_moved(&mut self, position: egui::Pos2) {
        self.events.push(egui::Event::PointerMoved(position));
    }

    pub(super) fn push_pointer_button(&mut self, position: egui::Pos2, pressed: bool) {
        self.events.push(egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }

    #[cfg(test)]
    pub(super) fn replace_content_for_test(&mut self, content: TabBarContent) -> bool {
        self.replace_content(content)
    }

    pub(super) fn process(&mut self) -> Option<TabTarget> {
        let events = std::mem::take(&mut self.events);
        self.paint.lock().unwrap().clear_action();
        self.processor.process_callback(self.scale as f32, events);
        self.paint.lock().unwrap().take_action()
    }

    #[cfg(test)]
    pub(super) fn new_for_test(
        processor: Processor,
        container: ContainerId,
        theme: Theme,
        scale: f64,
    ) -> Self {
        Self::new(processor, container, theme, scale)
    }

    fn replace_content(&mut self, content: TabBarContent) -> bool {
        self.scale = content.scale;
        self.paint.lock().unwrap().replace_content(content)
    }

    fn new(mut processor: Processor, container: ContainerId, theme: Theme, scale: f64) -> Self {
        let (paint, callback) = tab_paint_callback(TabPaintContent::new(container, theme, scale));
        processor.set_callback(callback);
        Self {
            processor,
            paint,
            events: Vec::new(),
            scale,
        }
    }
}

impl TabBarWidget<super::Renderer> {
    pub(super) fn set_input_geometry(&mut self, scale: f64, size: Size<Physical>) {
        self.scale = scale;
        self.processor.set_input_size(size);
    }

    fn set_content(&mut self, content: TabBarContent) {
        let scale = content.scale;
        let size = Size::new(
            (content.surface_size.width().logical() * scale)
                .round()
                .max(1.0) as u32,
            (content.surface_size.height().logical() * scale)
                .round()
                .max(1.0) as u32,
        );
        if self.replace_content(content) {
            self.processor.mark_dirty();
        }
        self.processor.resize(scale as f32, size);
    }

    fn set_style(&mut self, flavor: Flavor, font: &FontConfig) {
        self.processor.set_font(font);
        self.processor.set_theme(flavor);
        self.paint
            .lock()
            .unwrap()
            .replace_style(self.processor.theme());
    }

    fn prepare_drawing(&mut self) -> &super::Renderer {
        self.paint.lock().unwrap().clear_action();
        &self.processor
    }

    fn prepare_retirement(&mut self) -> &mut super::Renderer {
        self.events.clear();
        self.paint.lock().unwrap().clear_action();
        &mut self.processor
    }
}

pub(super) trait CallbackProcessor {
    fn set_callback(&mut self, callback: Arc<egui::DeferredViewportUiCallback>);
    fn process_callback(&mut self, scale: f32, events: Vec<egui::Event>);
}

impl CallbackProcessor for super::Renderer {
    fn set_callback(&mut self, callback: Arc<egui::DeferredViewportUiCallback>) {
        self.set_callback(callback);
    }

    fn process_callback(&mut self, scale: f32, events: Vec<egui::Event>) {
        self.process_callback(scale, events);
    }
}
