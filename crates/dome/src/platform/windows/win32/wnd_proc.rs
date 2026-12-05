use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetClientRect, MA_NOACTIVATE, WM_ERASEBKGND, WM_GETDPISCALEDSIZE,
    WM_MOUSEACTIVATE,
};

/// The replies need no window state, because the messages they answer can arrive during
/// window creation while `GWLP_USERDATA` is still null.
pub(in crate::platform::windows) fn wnd_proc_prologue(
    hwnd: HWND,
    msg: u32,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match msg {
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_GETDPISCALEDSIZE => {
            // The reply assumes the window has no non-client area, so the client size is
            // the whole window size. Keeping the current size stops Windows 11 from
            // resizing the window automatically when its DPI changes.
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

/// Use only for messages that arrive before the window's state is stored.
pub(in crate::platform::windows) fn wnd_proc_no_state(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Dome windows never activate on click, including a click during window creation.
    if msg == WM_MOUSEACTIVATE {
        LRESULT(MA_NOACTIVATE as isize)
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}
