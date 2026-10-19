use super::ui_window::Point;
use crate::platform::tab_bar::TabBarWidget;
use dome_core::{Logical, Physical, Size, WindowHandle};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) enum WindowInput {
    Tabs(Rc<RefCell<TabBarWidget>>, dome_core::CoreHandle<Logical>),
    Mirror(WindowHandle, dome_core::CoreHandle<Logical>),
}

impl WindowInput {
    pub(super) fn set_geometry(&mut self, scale: f64, size: Size<Physical>) {
        if let Self::Tabs(widget, _) = self {
            widget.borrow_mut().set_input_geometry(scale, size);
        }
    }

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
