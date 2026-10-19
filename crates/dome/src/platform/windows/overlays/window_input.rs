use super::tab_bar::{CallbackProcessor, TabBarWidget};
use crate::platform::windows::overlays::ui_window::{MouseButton, Point};
use dome_core::{Physical, WindowHandle};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) enum WindowInput<Processor = super::Renderer> {
    Tabs(
        Rc<RefCell<TabBarWidget<Processor>>>,
        dome_core::CoreHandle<Physical>,
    ),
    Thumbnail(WindowHandle, dome_core::CoreHandle<Physical>),
}

impl WindowInput<super::Renderer> {
    pub(super) fn set_geometry(&mut self, hwnd: windows::Win32::Foundation::HWND) -> bool {
        let Self::Tabs(widget, _) = self else {
            return true;
        };
        let mut rect = windows::Win32::Foundation::RECT::default();
        if let Err(error) =
            unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect) }
        {
            tracing::warn!(window_handle = %crate::platform::windows::win32::window_handle(hwnd), %error, "Tab input dimensions unavailable");
            return false;
        }
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
        if dpi == 0 || rect.right <= rect.left || rect.bottom <= rect.top {
            return false;
        }
        widget.borrow_mut().set_input_geometry(
            f64::from(dpi) / 96.0,
            dome_core::Size::new(
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32,
            ),
        );
        true
    }
}

impl<Processor: CallbackProcessor> WindowInput<Processor> {
    pub(super) fn mouse_moved(&mut self, at: Point<Physical>) {
        if let Self::Tabs(widget, _) = self {
            let mut widget = widget.borrow_mut();
            let position = pointer_position(at, widget.scale());
            widget.push_pointer_moved(position);
            drop(widget);
            self.process_tabs();
        }
    }

    pub(super) fn mouse_down(&mut self, at: Point<Physical>, button: MouseButton) {
        match self {
            Self::Tabs(widget, _) => {
                let mut widget = widget.borrow_mut();
                let Some(position) = primary_pointer_position(at, button, widget.scale()) else {
                    return;
                };
                widget.push_pointer_button(position, true);
                drop(widget);
                self.process_tabs();
            }
            Self::Thumbnail(window_id, core_handle) => {
                if button == MouseButton::Primary {
                    tracing::debug!(window_handle = %window_id, "Thumbnail click requested focus");
                    core_handle.set_focus(*window_id);
                }
            }
        }
    }

    pub(super) fn mouse_up(&mut self, at: Point<Physical>, button: MouseButton) {
        if let Self::Tabs(widget, _) = self {
            let mut widget = widget.borrow_mut();
            let Some(position) = primary_pointer_position(at, button, widget.scale()) else {
                return;
            };
            widget.push_pointer_button(position, false);
            drop(widget);
            self.process_tabs();
        }
    }

    fn process_tabs(&mut self) {
        if let Self::Tabs(widget, core_handle) = self {
            let clicked = widget.borrow_mut().process();
            if let Some(target) = clicked {
                tracing::debug!(container = %target.container, child = %target.child, "Tab click requested focus");
                core_handle.focus_tab(target.container, target.child);
            }
        }
    }
}

fn pointer_position(at: Point<Physical>, scale: f64) -> egui::Pos2 {
    let at = at.to_logical(scale);
    egui::pos2(at.x().value() as f32, at.y().value() as f32)
}

fn primary_pointer_position(
    at: Point<Physical>,
    button: MouseButton,
    scale: f64,
) -> Option<egui::Pos2> {
    (button == MouseButton::Primary).then(|| pointer_position(at, scale))
}

#[cfg(test)]
mod tests {
    //! This headless fixture exercises buffered Windows pointer adaptation through shared tab
    //! painting. It deliberately omits `SharedRenderer::run_root`, `consume`, callback transfer,
    //! and repaint propagation; cross-target checking and Windows runtime use cover that native
    //! renderer path.

    use super::*;
    use crate::platform::tab_bar::test_tab_input;
    use crate::theme::{Flavor, Theme};
    use dome_core::Size;
    use std::sync::Arc;

    struct HeadlessProcessor {
        callback: Option<Arc<egui::DeferredViewportUiCallback>>,
        context: egui::Context,
        size: Size<Physical>,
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
    fn pointer_events_select_equal_title_target_after_release() {
        let (mut core, container, content) = test_tab_input::<Physical>();
        let target = content.tabs[1].child;
        let context = egui::Context::default();
        context.global_style_mut(|style| style.interaction.selectable_labels = false);
        let mut widget = TabBarWidget::new_for_test(
            HeadlessProcessor {
                callback: None,
                context,
                size: Size::new(300, 40),
            },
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

        input.mouse_moved(point);
        input.mouse_down(point, MouseButton::Primary);
        assert_ne!(
            core.step(tokio::time::Instant::now()).state.selected_window,
            child_window(target)
        );
        input.mouse_up(point, MouseButton::Primary);
        assert_eq!(
            core.step(tokio::time::Instant::now()).state.selected_window,
            child_window(target)
        );
        core.stop(tokio::time::Instant::now());
    }

    fn child_window(child: dome_core::Child) -> Option<dome_core::WindowHandle> {
        match child {
            dome_core::Child::Window(window) => Some(window),
            dome_core::Child::Container(_) => None,
        }
    }
}
