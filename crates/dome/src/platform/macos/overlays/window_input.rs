use super::tab_bar::{CallbackProcessor, TabBarWidget};
use super::ui_window::Point;
use dome_core::{Logical, Physical, Size, WindowHandle};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) enum WindowInput<Processor = super::Renderer> {
    Tabs(
        Rc<RefCell<TabBarWidget<Processor>>>,
        dome_core::CoreHandle<Logical>,
    ),
    Mirror(WindowHandle, dome_core::CoreHandle<Logical>),
}

impl WindowInput<super::Renderer> {
    pub(super) fn set_geometry(&mut self, scale: f64, size: Size<Physical>) {
        if let Self::Tabs(widget, _) = self {
            widget.borrow_mut().set_input_geometry(scale, size);
        }
    }
}

impl<Processor: CallbackProcessor> WindowInput<Processor> {
    pub(super) fn mouse_down(&mut self, at: Point<Logical>) {
        match self {
            Self::Tabs(_, _) => self.tab_pointer(at, true),
            Self::Mirror(window, core_handle) => {
                core_handle.set_focus(*window);
            }
        }
    }

    pub(super) fn mouse_up(&mut self, at: Point<Logical>) {
        self.tab_pointer(at, false);
    }

    fn tab_pointer(&mut self, at: Point<Logical>, pressed: bool) {
        if let Self::Tabs(widget, core_handle) = self {
            let clicked = {
                let mut widget = widget.borrow_mut();
                widget.push_pointer_button(pointer_position(at), pressed);
                widget.process()
            };
            if let Some(target) = clicked {
                core_handle.focus_tab(target.container, target.child);
            }
        }
    }
}

fn pointer_position(at: Point<Logical>) -> egui::Pos2 {
    egui::pos2(at.x().value() as f32, at.y().value() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::tab_bar::test_tab_input;
    use crate::theme::{Flavor, Theme};
    use dome_core::{Logical, Point, Size};
    use std::sync::Arc;

    struct HeadlessProcessor {
        callback: Option<Arc<egui::DeferredViewportUiCallback>>,
        context: egui::Context,
        size: Size<dome_core::Physical>,
    }

    impl CallbackProcessor for HeadlessProcessor {
        fn set_callback(&mut self, callback: Arc<egui::DeferredViewportUiCallback>) {
            self.callback = Some(callback);
        }

        fn process_callback(&mut self, scale: f32, events: Vec<egui::Event>) {
            let callback = self.callback.as_ref().expect("callback installed").clone();
            let screen = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(
                    self.size.width().value() as f32 / scale,
                    self.size.height().value() as f32 / scale,
                ),
            );
            let _ = self.context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(scale),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    events,
                    ..Default::default()
                },
                move |user_interface| callback(user_interface),
            );
        }
    }

    #[test]
    fn widget_adapts_press_and_release_through_shared_painting() {
        let (mut core, container, content) = test_tab_input::<Logical>();
        let target = content.tabs[1].child;
        let context = egui::Context::default();
        context.global_style_mut(|style| style.interaction.selectable_labels = false);
        let processor = HeadlessProcessor {
            callback: None,
            context,
            size: Size::new(300, 40),
        };
        let mut widget = TabBarWidget::new_for_test(
            processor,
            container,
            Theme::from_flavor(Flavor::Mocha),
            1.0,
        );
        widget.replace_content_for_test(content);
        widget.process();
        widget.process();
        let widget = Rc::new(RefCell::new(widget));
        let mut input = WindowInput::Tabs(widget, core.handle());
        let point = Point::new(150, 20);

        input.mouse_down(point);
        let pressed = core.step(tokio::time::Instant::now());
        assert_ne!(pressed.state.selected_window, child_window(target));

        input.mouse_up(point);
        let released = core.step(tokio::time::Instant::now());
        assert_eq!(released.state.selected_window, child_window(target));
        core.stop(tokio::time::Instant::now());
    }

    #[test]
    fn equal_titles_keep_distinct_targets_through_widget_input() {
        let (mut core, container, content) = test_tab_input::<Logical>();
        let expected = content.tabs[2].child;
        let context = egui::Context::default();
        context.global_style_mut(|style| style.interaction.selectable_labels = false);
        let processor = HeadlessProcessor {
            callback: None,
            context,
            size: Size::new(300, 40),
        };
        let mut widget = TabBarWidget::new_for_test(
            processor,
            container,
            Theme::from_flavor(Flavor::Mocha),
            1.0,
        );
        widget.replace_content_for_test(content);
        widget.process();
        widget.process();
        let mut input = WindowInput::Tabs(Rc::new(RefCell::new(widget)), core.handle());
        let point = Point::new(250, 20);
        input.mouse_down(point);
        input.mouse_up(point);
        let publication = core.step(tokio::time::Instant::now());
        assert_eq!(publication.state.selected_window, child_window(expected));
        core.stop(tokio::time::Instant::now());
    }

    fn child_window(child: dome_core::Child) -> Option<dome_core::WindowHandle> {
        match child {
            dome_core::Child::Window(window) => Some(window),
            dome_core::Child::Container(_) => None,
        }
    }
}
