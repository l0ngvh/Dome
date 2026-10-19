#[cfg(test)]
pub(in crate::platform::windows) use desktop_shell::DesktopShellCommand;
pub(super) use desktop_shell::DesktopShellHandle;
pub(super) use display::{DisplayEvent, MonitorInfo, get_all_monitors};
pub(super) use event_loop::RunLoop;
pub(super) use handle::{
    MonitorHandle, NativeWindowOrder, WindowHandle, get_invisible_border, hwnd, monitor_handle,
    native_is_below, native_is_topmost, native_predecessor, rect_to_pixel_rect, window_handle,
    write_z_order,
};
pub(super) use message_only_window::MessageOnlyWindow;
pub(super) use tray::{NativeTray, load_icon};
pub(super) use window::{OwnedHwnd, register_class};
pub(super) use wnd_proc::{wnd_proc_no_state, wnd_proc_prologue};

use windows::Win32::UI::WindowsAndMessaging::WM_APP;
use windows::core::{PCWSTR, w};

pub(in crate::platform::windows) use foreground::focus_process_id;

mod desktop_shell;
mod display;
mod event_loop;
mod foreground;
mod frame_clock;
mod handle;
mod message_only_window;
mod taskbar;
mod tray;
mod tray_menu;
mod window;
mod wnd_proc;

const WM_APP_COMMAND: u32 = WM_APP;
const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_STOP: u32 = WM_APP + 2;
const WM_APP_FRAME: u32 = WM_APP + 3;
const WM_APP_NATIVE_COMMANDS: u32 = WM_APP + 4;
const TRAY_UID: u32 = 1;
const TRAY_CLASS_NAME: PCWSTR = w!("DomeTrayWindow");
const MESSAGE_ONLY_CLASS_NAME: PCWSTR = w!("DomeMessageOnlyWindow");
