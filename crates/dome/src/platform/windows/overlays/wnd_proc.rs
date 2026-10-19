use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GWLP_USERDATA, GetWindowLongPtrW, MA_NOACTIVATE, WM_CLOSE, WM_DPICHANGED,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use crate::platform::windows::overlays::ui_window::MouseButton;
use crate::platform::windows::overlays::ui_window::Point;
use crate::platform::windows::overlays::ui_window::WindowState;
use dome_core::Physical;

use crate::platform::windows::win32::{wnd_proc_no_state, wnd_proc_prologue};

pub(super) unsafe extern "system" fn aux_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(reply) = wnd_proc_prologue(hwnd, msg, lparam) {
        return reply;
    }

    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;
    if state_ptr.is_null() {
        return wnd_proc_no_state(hwnd, msg, wparam, lparam);
    }

    let state = unsafe { &*state_ptr };
    dispatch_input(state, hwnd, msg, wparam, lparam)
}

fn dispatch_input(
    state: &WindowState,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    match msg {
        WM_DPICHANGED => {
            tracing::trace!(window_handle = %crate::platform::windows::win32::window_handle(hwnd), "Native DPI change received");
            if let Some(events) = &state.dpi_changes
                && let Err(error) =
                    events.send(crate::platform::windows::win32::DisplayEvent::WorkAreaChanged)
            {
                tracing::debug!(%error, "Display receiver stopped");
            }
            LRESULT(0)
        }
        WM_PAINT => {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                EndPaint(hwnd, &ps).ok().ok();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(input) = state.input.borrow_mut().as_mut()
                && input.set_geometry(hwnd)
            {
                input.mouse_moved(client_point(lparam));
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(input) = state.input.borrow_mut().as_mut()
                && input.set_geometry(hwnd)
            {
                input.mouse_down(client_point(lparam), MouseButton::Primary);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(input) = state.input.borrow_mut().as_mut()
                && input.set_geometry(hwnd)
            {
                input.mouse_up(client_point(lparam), MouseButton::Primary);
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            if let Some(input) = state.input.borrow_mut().as_mut()
                && input.set_geometry(hwnd)
            {
                input.mouse_down(client_point(lparam), MouseButton::Secondary);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if let Some(input) = state.input.borrow_mut().as_mut()
                && input.set_geometry(hwnd)
            {
                input.mouse_up(client_point(lparam), MouseButton::Secondary);
            }
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            if let Some(input) = state.input.borrow_mut().as_mut()
                && input.set_geometry(hwnd)
            {
                input.mouse_down(client_point(lparam), MouseButton::Middle);
            }
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            if let Some(input) = state.input.borrow_mut().as_mut()
                && input.set_geometry(hwnd)
            {
                input.mouse_up(client_point(lparam), MouseButton::Middle);
            }
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn client_point(lparam: LPARAM) -> Point<Physical> {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    Point::new(x, y)
}
