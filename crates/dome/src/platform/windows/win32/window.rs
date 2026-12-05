use dome_core::{Physical, Point, Size};
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HCURSOR, HWND_MESSAGE, IDC_ARROW, LoadCursorW, RegisterClassW,
    WINDOW_EX_STYLE, WNDCLASSW, WNDPROC, WS_POPUP,
};
use windows::core::{PCWSTR, w};

pub(in crate::platform::windows) struct OwnedHwnd {
    hwnd: HWND,
}

pub(in crate::platform::windows) fn register_class(name: PCWSTR, wndproc: WNDPROC) {
    let instance: HINSTANCE = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => module.into(),
        Err(e) => {
            tracing::error!(?e, "GetModuleHandleW failed registering window class");
            return;
        }
    };
    let cursor: HCURSOR = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let class = WNDCLASSW {
        lpfnWndProc: wndproc,
        hInstance: instance,
        lpszClassName: name,
        hCursor: cursor,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
}

impl OwnedHwnd {
    pub(super) fn message_only(class: PCWSTR) -> anyhow::Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                class,
                w!(""),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        Ok(Self { hwnd })
    }

    pub(in crate::platform::windows) fn new(
        class: PCWSTR,
        ex_style: WINDOW_EX_STYLE,
        position: Point<Physical>,
        size: Size<Physical>,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            size.width().value() > 0 && size.height().value() > 0,
            "window size must be positive"
        );
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class,
                w!(""),
                WS_POPUP,
                position.x().value(),
                position.y().value(),
                i32::try_from(size.width().value())?,
                i32::try_from(size.height().value())?,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        tracing::debug!(window_handle = %super::window_handle(hwnd), operation = "CreateWindowExW", ?position, ?size, "Native owned window created");
        Ok(Self { hwnd })
    }

    pub(in crate::platform::windows) fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for OwnedHwnd {
    /// Win32 refuses to destroy a window owned by another thread, so an `OwnedHwnd` must be
    /// dropped on the thread that created the window.
    fn drop(&mut self) {
        if let Err(e) = unsafe { DestroyWindow(self.hwnd) } {
            tracing::error!(window_handle = %super::window_handle(self.hwnd), error = %e, operation = "DestroyWindow", "Failed to destroy owned window");
        } else {
            tracing::debug!(window_handle = %super::window_handle(self.hwnd), operation = "DestroyWindow", result = "succeeded", "Native owned window destroyed");
        }
    }
}
