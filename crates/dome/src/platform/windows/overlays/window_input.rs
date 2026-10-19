use crate::platform::tab_bar::TabBarWidget;
use crate::platform::windows::overlays::ui_window::{MouseButton, Point};
use dome_core::{ContainerId, Physical, WindowHandle};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) type CoverageCheck = Rc<dyn Fn(ContainerId) -> bool>;

pub(super) enum WindowInput {
    Tabs(
        Rc<RefCell<TabBarWidget>>,
        dome_core::CoreHandle<Physical>,
        CoverageCheck,
    ),
    Thumbnail(WindowHandle, dome_core::CoreHandle<Physical>),
}

impl WindowInput {
    pub(super) fn set_geometry(&mut self, hwnd: windows::Win32::Foundation::HWND) -> bool {
        let Self::Tabs(widget, _, _) = self else {
            return true;
        };
        let mut rect = windows::Win32::Foundation::RECT::default();
        if let Err(error) =
            unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect) }
        {
            tracing::warn!(window_handle = %crate::platform::windows::win32::window_handle(hwnd), %error, operation = "GetClientRect", source = "tab_input", "Tab input dimensions unavailable");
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

    pub(super) fn mouse_moved(&mut self, at: Point<Physical>) {
        if let Self::Tabs(widget, _, _) = self {
            let mut widget = widget.borrow_mut();
            let position = pointer_position(at, widget.scale());
            widget.push_pointer_moved(position);
            drop(widget);
            self.process_tabs();
        }
    }

    pub(super) fn mouse_down(&mut self, at: Point<Physical>, button: MouseButton) {
        match self {
            Self::Tabs(widget, _, _) => {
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
                    tracing::debug!(window_handle = %window_id, operation = "set_focus", source = "thumbnail_input", "Submitting thumbnail focus intent to Core");
                    core_handle.set_focus(*window_id);
                }
            }
        }
    }

    pub(super) fn mouse_up(&mut self, at: Point<Physical>, button: MouseButton) {
        if let Self::Tabs(widget, _, _) = self {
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
        if let Self::Tabs(widget, core_handle, coverage_check) = self {
            let clicked = widget.borrow_mut().process();
            if let Some(target) = clicked
                && !coverage_check(target.container)
            {
                tracing::debug!(operation = "focus_tab", container = ?target.container, child = ?target.child, source = "tab_input", "Submitting tab focus intent to Core");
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
