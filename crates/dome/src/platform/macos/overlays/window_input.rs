use super::ui_window::Point;
use crate::platform::tab_bar::TabBarWidget;
use dome_core::{ContainerId, Logical, Physical, Size, WindowHandle};
use std::cell::RefCell;
use std::rc::Rc;

pub(in crate::platform::macos) type CoverageCheck = Rc<dyn Fn(ContainerId) -> bool>;

pub(in crate::platform::macos) enum WindowInput {
    Tabs(
        Rc<RefCell<TabBarWidget>>,
        dome_core::CoreHandle<Logical>,
        CoverageCheck,
    ),
    Mirror(WindowHandle, dome_core::CoreHandle<Logical>),
}

impl WindowInput {
    pub(super) fn set_geometry(&mut self, scale: f64, size: Size<Physical>) {
        if let Self::Tabs(widget, _, _) = self {
            widget.borrow_mut().set_input_geometry(scale, size);
        }
    }

    pub(in crate::platform::macos) fn mouse_down(&mut self, at: Point<Logical>) {
        match self {
            Self::Tabs(_, _, _) => self.tab_pointer(at, true),
            Self::Mirror(window, core_handle) => {
                core_handle.set_focus(*window);
            }
        }
    }

    pub(in crate::platform::macos) fn mouse_up(&mut self, at: Point<Logical>) {
        self.tab_pointer(at, false);
    }

    fn tab_pointer(&mut self, at: Point<Logical>, pressed: bool) {
        if let Self::Tabs(widget, core_handle, coverage_check) = self {
            let clicked = {
                let mut widget = widget.borrow_mut();
                widget.push_pointer_button(pointer_position(at), pressed);
                widget.process()
            };
            if let Some(target) = clicked
                && !coverage_check(target.container)
            {
                core_handle.focus_tab(target.container, target.child);
            }
        }
    }
}

fn pointer_position(at: Point<Logical>) -> egui::Pos2 {
    egui::pos2(at.x().value() as f32, at.y().value() as f32)
}
