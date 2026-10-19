use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetClientRect, MA_NOACTIVATE, WM_ERASEBKGND, WM_GETDPISCALEDSIZE,
    WM_MOUSEACTIVATE,
};

/// Universal messages handled before the per-window state lookup, because they can arrive
/// during creation while `GWLP_USERDATA` is still null.
pub(in crate::platform::windows) fn wnd_proc_prologue(
    hwnd: HWND,
    msg: u32,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match msg {
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_GETDPISCALEDSIZE => {
            // The window must have no non-client area. Retaining its current size
            // prevents automatic DPI resizing on Windows 11.
            let mut rect = RECT::default();
            unsafe { GetClientRect(hwnd, &mut rect).ok() };
            let size = windows::Win32::Foundation::SIZE {
                cx: rect.right - rect.left,
                cy: rect.bottom - rect.top,
            };
            let out = lparam.0 as *mut windows::Win32::Foundation::SIZE;
            unsafe { *out = size };
            Some(LRESULT(1))
        }
        _ => None,
    }
}

/// The reply for a message that arrives before the window's state is stored.
/// `WM_MOUSEACTIVATE` can arrive during creation, and the crate never raises a window on
/// click, so decline activation.
pub(in crate::platform::windows) fn wnd_proc_no_state(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        LRESULT(MA_NOACTIVATE as isize)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}
