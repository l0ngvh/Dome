use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Once;
use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, LoadImageW};
use windows::core::PCWSTR;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, DefWindowProcW, GWLP_USERDATA, GetWindowLongPtrW, HICON,
    MSGFLT_ALLOW, RegisterWindowMessageW, SPI_SETWORKAREA, SetWindowLongPtrW, WM_DISPLAYCHANGE,
    WM_SETTINGCHANGE,
};
use windows::core::w;

use super::tray_menu::{
    MenuEntry, build_menu, focused_tooltip, is_tray_context_menu, show_context_menu,
};
use super::window::{OwnedHwnd, register_class};
use super::wnd_proc::{wnd_proc_no_state, wnd_proc_prologue};
use super::{TRAY_CLASS_NAME, TRAY_UID, WM_APP_TRAY};
use crate::action::{Action, WorkspaceInfo};
use crate::platform::windows::events::EventSender;
use crate::platform::windows::win32::display::DisplayEvent;
use dome_core::{Point, Size};
use windows::Win32::UI::WindowsAndMessaging::{
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
};

pub(super) trait Tray {
    fn update_workspaces(&self, workspaces: &[WorkspaceInfo]);
}

/// Owns the tray icon's hidden top-level window, which receives shell callbacks and
/// taskbar-restart broadcasts that a message-only window would not receive.
pub(in crate::platform::windows) struct NativeTray {
    state: Rc<TrayState>,
    // Must stay declared after `state`, because Rust drops fields in declaration order and
    // the tray icon must be removed before its callback window is destroyed.
    window: OwnedHwnd,
    on_action: Rc<dyn Fn(Action)>,
}

pub(in crate::platform::windows) fn load_icon(id: u16) -> anyhow::Result<HICON> {
    let hmodule = unsafe { GetModuleHandleW(None) }?;
    let instance = HINSTANCE(hmodule.0);
    let handle = unsafe {
        LoadImageW(
            Some(instance),
            PCWSTR(id as usize as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
    }?;
    Ok(HICON(handle.0))
}

impl NativeTray {
    pub(in crate::platform::windows) fn new(
        icon: HICON,
        on_action: Rc<dyn Fn(Action)>,
        events: EventSender<DisplayEvent>,
        commands: super::DesktopShellHandle,
    ) -> anyhow::Result<Self> {
        ensure_tray_class_registered();
        let window = OwnedHwnd::new(
            TRAY_CLASS_NAME,
            WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE,
            Point::new(0, 0),
            Size::new(1, 1),
        )?;

        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        if taskbar_created == 0 {
            tracing::warn!(
                "RegisterWindowMessageW(TaskbarCreated) returned 0, tray will not survive an explorer restart"
            );
        } else if let Err(e) = unsafe {
            ChangeWindowMessageFilterEx(window.hwnd(), taskbar_created, MSGFLT_ALLOW, None)
        } {
            tracing::warn!(window_handle = %super::window_handle(window.hwnd()), error = %e, operation = "ChangeWindowMessageFilterEx", source = "TaskbarCreated", "Taskbar restart message filter unavailable");
        }

        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window.hwnd(),
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        write_tooltip(&mut data.szTip, "");

        let state = Rc::new(TrayState {
            data: RefCell::new(data),
            taskbar_created,
            registration_pending: Cell::new(true),
            registered: Cell::new(false),
            tracking_menu: Cell::new(false),
            events,
            commands,
            menu: RefCell::new(Vec::new()),
        });
        unsafe { SetWindowLongPtrW(window.hwnd(), GWLP_USERDATA, Rc::as_ptr(&state) as isize) };
        Ok(Self {
            state,
            window,
            on_action,
        })
    }

    pub(super) fn is_tracking_menu(&self) -> bool {
        self.state.tracking_menu.get()
    }

    fn set_tooltip(&self, tooltip: &str) {
        let data = {
            let mut data = self.state.data.borrow_mut();
            write_tooltip(&mut data.szTip, tooltip);
            *data
        };
        let registering = self.state.registration_pending.replace(false);
        if !registering && !self.state.registered.get() {
            return;
        }
        let operation = if registering { NIM_ADD } else { NIM_MODIFY };
        let success = unsafe { Shell_NotifyIconW(operation, &data) }.as_bool();
        if registering {
            self.state.registered.set(success);
        }
        if !success {
            tracing::warn!(window_handle = %super::window_handle(data.hWnd), operation = "Shell_NotifyIconW", registering, "Tray update failed");
        } else if registering {
            tracing::info!(window_handle = %super::window_handle(data.hWnd), operation = "register_tray", result = "succeeded", "Tray icon registered");
        }
    }
}

struct TrayState {
    data: RefCell<NOTIFYICONDATAW>,
    taskbar_created: u32,
    registration_pending: Cell<bool>,
    registered: Cell<bool>,
    tracking_menu: Cell<bool>,
    events: EventSender<DisplayEvent>,
    commands: super::DesktopShellHandle,
    menu: RefCell<Vec<MenuEntry>>,
}

struct MenuTracking<'a> {
    tracking: &'a Cell<bool>,
    previous: bool,
}

impl<'a> MenuTracking<'a> {
    fn new(tracking: &'a Cell<bool>) -> Self {
        Self {
            previous: tracking.replace(true),
            tracking,
        }
    }
}

impl Drop for MenuTracking<'_> {
    fn drop(&mut self) {
        self.tracking.set(self.previous);
    }
}

impl Drop for TrayState {
    fn drop(&mut self) {
        if self.registered.get()
            && !unsafe { Shell_NotifyIconW(NIM_DELETE, self.data.get_mut()) }.as_bool()
        {
            tracing::warn!(window_handle = %super::window_handle(self.data.get_mut().hWnd), operation = "remove_tray", "Tray icon removal failed");
        }
    }
}

impl Tray for NativeTray {
    fn update_workspaces(&self, workspaces: &[WorkspaceInfo]) {
        self.set_tooltip(&focused_tooltip(workspaces));
        *self.state.menu.borrow_mut() = build_menu(workspaces, self.on_action.clone());
    }
}

impl Drop for NativeTray {
    fn drop(&mut self) {
        unsafe { SetWindowLongPtrW(self.window.hwnd(), GWLP_USERDATA, 0) };
    }
}

fn ensure_tray_class_registered() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| register_class(TRAY_CLASS_NAME, Some(tray_wnd_proc)));
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(reply) = wnd_proc_prologue(hwnd, msg, lparam) {
        return reply;
    }

    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayState;
    if state_ptr.is_null() {
        return wnd_proc_no_state(hwnd, msg, wparam, lparam);
    }

    let state = unsafe { &*state_ptr };
    match msg {
        WM_DISPLAYCHANGE => {
            tracing::debug!(
                operation = "display_change",
                source = "WM_DISPLAYCHANGE",
                "Native display change received"
            );
            if let Err(error) = state.events.send(DisplayEvent::DisplayChanged) {
                tracing::debug!(%error, "Display receiver stopped");
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE if wparam.0 == SPI_SETWORKAREA.0 as usize => {
            tracing::debug!(
                operation = "display_change",
                source = "SPI_SETWORKAREA",
                "Native work area change received"
            );
            if let Err(error) = state.events.send(DisplayEvent::WorkAreaChanged) {
                tracing::debug!(%error, "Display receiver stopped");
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            if is_tray_context_menu(lparam) {
                let tracking = MenuTracking::new(&state.tracking_menu);
                let entries = state.menu.borrow().clone();
                if let Some(item) = show_context_menu(hwnd, &entries) {
                    (item.action)();
                }
                drop(tracking);
                if let Some(window) = state.commands.native_window() {
                    super::message_only_window::wake_native_commands(window);
                }
            }
            LRESULT(0)
        }
        _ => {
            if state.taskbar_created != 0 && msg == state.taskbar_created {
                tracing::info!(window_handle = %super::window_handle(hwnd), operation = "recover_tray", source = "TaskbarCreated", result = "pending", "Explorer restart requires tray registration");
                state.registered.set(false);
                state.registration_pending.set(true);
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
    }
}

fn write_tooltip(dst: &mut [u16], tooltip: &str) {
    let wide: Vec<u16> = tooltip.encode_utf16().collect();
    let n = wide.len().min(dst.len().saturating_sub(1));
    dst[..n].copy_from_slice(&wide[..n]);
    for slot in dst.iter_mut().skip(n) {
        *slot = 0;
    }
}
