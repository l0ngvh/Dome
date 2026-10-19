use crate::platform::windows::events::EventSender;
use crate::platform::windows::win32::DisplayEvent;
use std::cell::RefCell;
use std::sync::Once;

use crate::platform::windows::win32::{OwnedHwnd, register_class};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWLP_USERDATA, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOREDRAW, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::{PCWSTR, w};

use super::wnd_proc::aux_wnd_proc;
pub(super) use crate::platform::windows::overlays::window_input::WindowInput;
use crate::platform::windows::win32::NativeWindowOrder;
use crate::platform::windows::win32::write_z_order;
use dome_core::Physical;
pub(super) use dome_core::{Point, Size};

const CLASS_NAME: PCWSTR = w!("DomeAuxiliaryWindow");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MouseButton {
    Primary,
    Secondary,
    Middle,
}

#[derive(Clone)]
pub(super) struct WindowAttributes {
    pub(super) position: Point<Physical>,
    pub(super) size: Size<Physical>,
    pub(super) click_through: bool,
    /// Permits activation but does not request it.
    pub(super) focusable: bool,
    pub(super) redirection_bitmap: bool,
    pub(super) dpi_changes: Option<EventSender<DisplayEvent>>,
}

/// Per-window state stored behind `GWLP_USERDATA`.
pub(super) struct WindowState {
    pub(super) input: RefCell<Option<WindowInput>>,
    pub(super) dpi_changes: Option<EventSender<DisplayEvent>>,
    /// Retains the attached visual independently of the renderer until replaced or dropped.
    content_target: RefCell<Option<IDCompositionTarget>>,
}

pub(super) struct Window {
    window: OwnedHwnd,
    state: *mut WindowState,
}

impl Window {
    pub(super) fn new(
        attributes: &WindowAttributes,
        input: Option<WindowInput>,
    ) -> anyhow::Result<Self> {
        ensure_class_registered();
        let window = OwnedHwnd::new(
            CLASS_NAME,
            ex_style_for(attributes),
            attributes.position,
            attributes.size,
        )?;
        // GWLP_USERDATA holds one machine word, so the state is boxed to a thin pointer.
        let state: *mut WindowState = Box::into_raw(Box::new(WindowState {
            input: RefCell::new(input),
            dpi_changes: attributes.dpi_changes.clone(),
            content_target: RefCell::new(None),
        }));
        unsafe { SetWindowLongPtrW(window.hwnd(), GWLP_USERDATA, state as isize) };
        Ok(Self { window, state })
    }

    pub(super) fn set_frame(
        &self,
        position: Point<Physical>,
        size: Size<Physical>,
    ) -> anyhow::Result<()> {
        assert!(
            size.width().value() > 0 && size.height().value() > 0,
            "window size must be positive"
        );
        unsafe {
            SetWindowPos(
                self.window.hwnd(),
                None,
                position.x().value(),
                position.y().value(),
                i32::try_from(size.width().value()).expect("window width out of range"),
                i32::try_from(size.height().value()).expect("window height out of range"),
                SWP_NOZORDER | SWP_NOACTIVATE,
            ).inspect_err(|error| {
                tracing::warn!(window_handle = %crate::platform::windows::win32::window_handle(self.hwnd()), operation = "set_overlay_frame", ?position, ?size, %error, "Native overlay placement failed");
            })?;
        }
        Ok(())
    }

    pub(super) fn set_frame_without_redraw(
        &self,
        position: Point<Physical>,
        size: Size<Physical>,
    ) -> anyhow::Result<()> {
        assert!(
            size.width().value() > 0 && size.height().value() > 0,
            "window size must be positive"
        );
        unsafe {
            SetWindowPos(
                self.window.hwnd(),
                None,
                position.x().value(),
                position.y().value(),
                i32::try_from(size.width().value()).expect("window width out of range"),
                i32::try_from(size.height().value()).expect("window height out of range"),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
            ).inspect_err(|error| {
                tracing::warn!(window_handle = %crate::platform::windows::win32::window_handle(self.hwnd()), operation = "set_overlay_frame_without_redraw", ?position, ?size, %error, "Native overlay placement failed");
            })?;
        }
        Ok(())
    }

    pub(super) fn set_visible(&self, visible: bool) {
        let cmd = if visible { SW_SHOWNA } else { SW_HIDE };
        let previously_visible = unsafe { ShowWindow(self.window.hwnd(), cmd) }.as_bool();
        if visible != previously_visible {
            tracing::debug!(window_handle = %crate::platform::windows::win32::window_handle(self.hwnd()), operation = "ShowWindow", visible, previously_visible, result = "returned", "Native overlay visibility change requested");
        }
    }

    pub(super) fn set_z_order(&self, z: NativeWindowOrder) -> anyhow::Result<()> {
        write_z_order(self.hwnd(), z)
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    pub(super) fn set_content_visual(
        &self,
        device: &IDCompositionDevice,
        visual: &IDCompositionVisual,
    ) -> anyhow::Result<()> {
        let target = unsafe { device.CreateTargetForHwnd(self.window.hwnd(), true)? };
        *unsafe { &*self.state }.content_target.borrow_mut() = Some(target.clone());
        unsafe {
            target.SetRoot(visual)?;
            device.Commit()?;
        }
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { SetWindowLongPtrW(self.window.hwnd(), GWLP_USERDATA, 0) };
        drop(unsafe { Box::from_raw(self.state) });
    }
}

fn ex_style_for(attributes: &WindowAttributes) -> WINDOW_EX_STYLE {
    let mut ex_style = WS_EX_TOOLWINDOW;
    if !attributes.redirection_bitmap {
        ex_style |= WS_EX_NOREDIRECTIONBITMAP;
    }
    if attributes.click_through {
        ex_style |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
    }
    if !attributes.focusable {
        ex_style |= WS_EX_NOACTIVATE;
    }
    ex_style
}

fn ensure_class_registered() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| register_class(CLASS_NAME, Some(aux_wnd_proc)));
}
