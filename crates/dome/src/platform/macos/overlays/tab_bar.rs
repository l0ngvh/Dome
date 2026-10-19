use super::drawing::{WgpuContext, create_drawing};
use super::placements::{TabBarPlacement, frame_attrs, physical_size};
use super::ui_window::Window;
use super::ui_window::WindowAttributes;
use super::ui_window::WindowLevel;
use super::window_input::WindowInput;
use crate::config::Appearance;
use crate::platform::tab_bar::{TabBarContent, TabPaintContent, TabTarget, tab_paint_callback};
use crate::theme::{Flavor, Theme};
use dome_core::font::FontConfig;
use dome_core::{ContainerId, Physical, Size};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub(super) struct TabBarWidget<Processor = super::Renderer> {
    processor: Processor,
    paint: Arc<Mutex<TabPaintContent>>,
    events: Vec<egui::Event>,
    scale: f64,
}

pub(super) struct TabBarOverlay {
    widget: Rc<RefCell<TabBarWidget>>,
    window: Window,
}

impl TabBarOverlay {
    pub(super) fn new(
        gpu: &WgpuContext,
        appearance: &Appearance,
        container: ContainerId,
        placement: &TabBarPlacement,
        core_handle: dome_core::CoreHandle<dome_core::Logical>,
    ) -> Self {
        let scale = placement.content.scale;
        let size = physical_size(0.0, 0.0, scale);
        let (renderer, surface) = create_drawing(gpu, scale, size, appearance);
        let widget = Rc::new(RefCell::new(TabBarWidget::new(
            renderer,
            container,
            Theme::from_flavor(appearance.theme),
            scale,
        )));
        let (position, size) = frame_attrs(placement.native_frame);
        let window = Window::new(
            &WindowAttributes {
                position,
                size,
                click_through: false,
                focusable: false,
            },
            Some(WindowInput::Tabs(widget.clone(), core_handle)),
        );
        window.set_level(WindowLevel::Bottom);
        surface.attach(&window);
        window.set_visible(true);
        Self { window, widget }
    }

    pub(super) fn update(&self, placement: &TabBarPlacement) {
        let (position, size) = frame_attrs(placement.native_frame);
        self.window.set_frame(position, size);
        self.widget
            .borrow_mut()
            .set_content(placement.content.clone());
        self.window.set_visible(true);
    }

    pub(super) fn render(&self) {
        self.widget.borrow_mut().render();
    }

    pub(super) fn set_appearance(&self, appearance: &Appearance) {
        let mut widget = self.widget.borrow_mut();
        widget.set_style(appearance.theme, &appearance.font);
    }
}

impl Drop for TabBarOverlay {
    fn drop(&mut self) {
        self.window.clear_input();
    }
}

impl<Processor: CallbackProcessor> TabBarWidget<Processor> {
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
        let paint_content = TabPaintContent::new(container, theme, scale);
        let (paint, callback) = tab_paint_callback(paint_content);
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
        self.replace_content(content);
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

    fn render(&mut self) {
        self.paint.lock().unwrap().clear_action();
        self.processor
            .process_callback(self.scale as f32, Vec::new());
        self.paint.lock().unwrap().take_action();
        self.processor.present();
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
