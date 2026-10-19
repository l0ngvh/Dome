use super::drawing::{WgpuContext, create_drawing};
use super::placements::{TabBarPlacement, frame_attrs, physical_size};
use super::ui_window::Window;
use super::ui_window::WindowAttributes;
use super::ui_window::WindowLevel;
use super::window_input::{CoverageCheck, WindowInput};
use crate::config::Appearance;
use crate::platform::tab_bar::TabBarWidget;
use dome_core::ContainerId;
use std::cell::RefCell;
use std::rc::Rc;

pub(in crate::platform::macos) struct TabBarOverlay {
    widget: Rc<RefCell<TabBarWidget>>,
    window: Window,
}

impl TabBarOverlay {
    pub(in crate::platform::macos) fn new(
        gpu: &WgpuContext,
        appearance: &Appearance,
        container: ContainerId,
        placement: &TabBarPlacement,
        core_handle: dome_core::CoreHandle<dome_core::Logical>,
        coverage_check: CoverageCheck,
    ) -> Self {
        let scale = placement.content.scale;
        let size = physical_size(0.0, 0.0, scale);
        let (renderer, surface) = create_drawing(gpu, scale, size, appearance);
        let widget = Rc::new(RefCell::new(TabBarWidget::new(renderer, container, scale)));
        let (position, size) = frame_attrs(placement.native_frame);
        let window = Window::new(
            &WindowAttributes {
                position,
                size,
                click_through: false,
                focusable: false,
            },
            Some(WindowInput::Tabs(
                widget.clone(),
                core_handle,
                coverage_check,
            )),
        );
        window.set_level(WindowLevel::Bottom);
        surface.attach(&window);
        window.set_visible(true);
        Self { window, widget }
    }
}

impl TabBarOverlay {
    pub(in crate::platform::macos) fn update(&self, placement: &TabBarPlacement) {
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

    pub(in crate::platform::macos) fn set_appearance(&self, appearance: &Appearance) {
        let mut widget = self.widget.borrow_mut();
        widget.set_style(appearance.theme, &appearance.font);
    }
}

impl Drop for TabBarOverlay {
    fn drop(&mut self) {
        self.window.clear_input();
    }
}
