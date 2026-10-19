pub(in crate::platform::windows) use dome_core::{MonitorHandle, WindowHandle};
use dome_core::{Physical, PixelRect};
use std::collections::HashSet;
use windows::Win32::Foundation::{ERROR_SUCCESS, GetLastError, HWND, RECT, SetLastError};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDPREV, GWL_EXSTYLE, GetWindow, GetWindowLongW, GetWindowRect, HWND_NOTOPMOST, HWND_TOP,
    HWND_TOPMOST, IsWindow, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetWindowPos, WS_EX_TOPMOST,
};

pub(in crate::platform::windows) fn window_handle(hwnd: HWND) -> WindowHandle {
    WindowHandle::new(hwnd.0 as isize)
}

pub(in crate::platform::windows) fn hwnd(handle: WindowHandle) -> HWND {
    HWND(handle.get() as *mut _)
}

pub(in crate::platform::windows) fn monitor_handle(monitor: HMONITOR) -> MonitorHandle {
    MonitorHandle::new(monitor.0 as isize)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::platform::windows) enum NativeWindowOrder {
    Topmost,
    NotTopmost,
    Top,
    After(WindowHandle),
    Unchanged,
}

impl From<NativeWindowOrder> for Option<HWND> {
    fn from(z: NativeWindowOrder) -> Self {
        match z {
            NativeWindowOrder::Topmost => Some(HWND_TOPMOST),
            NativeWindowOrder::NotTopmost => Some(HWND_NOTOPMOST),
            NativeWindowOrder::Top => Some(HWND_TOP),
            NativeWindowOrder::After(id) => Some(hwnd(id)),
            NativeWindowOrder::Unchanged => None,
        }
    }
}

pub(in crate::platform::windows) fn rect_to_pixel_rect(rect: RECT) -> PixelRect<Physical> {
    PixelRect::new(
        rect.left,
        rect.top,
        u32::try_from((i64::from(rect.right) - i64::from(rect.left)).max(0))
            .expect("width out of range"),
        u32::try_from((i64::from(rect.bottom) - i64::from(rect.top)).max(0))
            .expect("height out of range"),
    )
}

/// Returns the invisible border widths (left, top, right, bottom) in physical pixels.
pub(in crate::platform::windows) fn get_invisible_border(hwnd: HWND) -> (i32, i32, i32, i32) {
    let mut window_rect = RECT::default();
    let mut frame_rect = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut window_rect).is_err() {
            return (0, 0, 0, 0);
        }
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame_rect as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
        {
            return (0, 0, 0, 0);
        }
    }
    (
        frame_rect.left - window_rect.left,
        frame_rect.top - window_rect.top,
        window_rect.right - frame_rect.right,
        window_rect.bottom - frame_rect.bottom,
    )
}

pub(in crate::platform::windows) fn native_is_topmost(id: WindowHandle) -> Option<bool> {
    let hwnd = hwnd(id);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        SetLastError(ERROR_SUCCESS);
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (style == 0 && GetLastError() != ERROR_SUCCESS) || !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        Some(style as u32 & WS_EX_TOPMOST.0 != 0)
    }
}

pub(in crate::platform::windows) fn native_predecessor(hwnd: HWND) -> Option<WindowHandle> {
    predecessor(hwnd).ok().flatten()
}

pub(in crate::platform::windows) fn native_is_below(
    id: WindowHandle,
    reference: WindowHandle,
) -> Option<bool> {
    if !unsafe { IsWindow(Some(hwnd(id))).as_bool() && IsWindow(Some(hwnd(reference))).as_bool() } {
        return None;
    }
    if id == reference {
        return Some(false);
    }
    let mut visited = HashSet::new();
    let mut current = id;
    for _ in 0..65_536 {
        if !visited.insert(current) {
            return None;
        }
        match predecessor(hwnd(current)).ok()? {
            Some(previous) if previous == reference => {
                return unsafe {
                    IsWindow(Some(hwnd(id))).as_bool() && IsWindow(Some(hwnd(reference))).as_bool()
                }
                .then_some(true);
            }
            Some(previous) => current = previous,
            None => {
                return unsafe {
                    IsWindow(Some(hwnd(id))).as_bool() && IsWindow(Some(hwnd(reference))).as_bool()
                }
                .then_some(false);
            }
        }
    }
    None
}

fn predecessor(hwnd: HWND) -> Result<Option<WindowHandle>, ()> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err(());
        }
        SetLastError(ERROR_SUCCESS);
        let previous = GetWindow(hwnd, GW_HWNDPREV);
        let error = GetLastError();
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err(());
        }
        match previous {
            Ok(previous) if IsWindow(Some(previous)).as_bool() => Ok(Some(window_handle(previous))),
            Err(_) if error == ERROR_SUCCESS => Ok(None),
            _ => Err(()),
        }
    }
}

pub(in crate::platform::windows) fn write_z_order(
    hwnd: HWND,
    z: NativeWindowOrder,
) -> anyhow::Result<()> {
    if z == NativeWindowOrder::Unchanged {
        return Ok(());
    }
    let insert_after: Option<HWND> = z.into();
    let flags = SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_NOMOVE | SWP_NOSIZE;
    unsafe {
        SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, flags).inspect_err(|error| {
            tracing::warn!(window_handle = %window_handle(hwnd), operation = "set_z_order", ?z, %error, "Native order request failed");
        })?;
    }
    tracing::debug!(window_handle = %window_handle(hwnd), operation = "set_z_order", ?z, result = "issued", "Native order request issued, awaiting observation");
    Ok(())
}
