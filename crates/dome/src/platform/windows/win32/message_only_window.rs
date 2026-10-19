use super::WindowHandle;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Once;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GWLP_USERDATA, GetWindowLongPtrW, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    SendNotifyMessageW, SetWindowLongPtrW,
};

use tracing::Instrument;
use tracing::instrument::Instrumented;

use super::desktop_shell::DesktopShellCommand;
use super::event_loop::RunLoop;
use super::window::{OwnedHwnd, register_class};
use super::{
    MESSAGE_ONLY_CLASS_NAME, WM_APP_COMMAND, WM_APP_FRAME, WM_APP_NATIVE_COMMANDS, WM_APP_STOP,
};

pub(super) fn wake_frame(window: WindowHandle) -> anyhow::Result<()> {
    unsafe {
        PostMessageW(
            Some(super::hwnd(window)),
            WM_APP_FRAME,
            WPARAM(0),
            LPARAM(0),
        )
    }?;
    Ok(())
}

pub(super) fn wake_native_commands(window: WindowHandle) {
    let handle = super::hwnd(window);
    if let Err(error) =
        unsafe { PostMessageW(Some(handle), WM_APP_NATIVE_COMMANDS, WPARAM(0), LPARAM(0)) }
            .inspect_err(|error| tracing::debug!(window_handle = %window, %error, "Posted native wake failed, trying notification"))
        && let Err(fallback_error) =
            unsafe { SendNotifyMessageW(handle, WM_APP_NATIVE_COMMANDS, WPARAM(0), LPARAM(0)) }
    {
        tracing::error!(window_handle = %window, %error, %fallback_error, "Cannot wake native command receiver");
        std::process::abort();
    }
}

pub(super) fn post_command(
    window: WindowHandle,
    command: Instrumented<DesktopShellCommand>,
) -> anyhow::Result<()>
where
    Instrumented<DesktopShellCommand>: Send,
{
    let handle = super::hwnd(window);
    let command = Box::into_raw(Box::new(command));
    let result = unsafe {
        PostMessageW(
            Some(handle),
            WM_APP_COMMAND,
            WPARAM(0),
            LPARAM(command as isize),
        )
    };
    if let Err(error) = result {
        // Only successful posting transfers ownership to the window's queue.
        let command = unsafe { Box::from_raw(command) };
        if !matches!(command.inner(), DesktopShellCommand::Stop) {
            return Err(error.into());
        }
        drop(command);
        tracing::debug!(window_handle = %window, %error, "Posted native stop failed, trying notification");
        // No heap payload can be stranded in an unenumerable sent message. Unlike
        // posted commands, this notification can bypass a full posted-message queue.
        if let Err(fallback_error) =
            unsafe { SendNotifyMessageW(handle, WM_APP_STOP, WPARAM(0), LPARAM(0)) }
        {
            tracing::error!(window_handle = %window, %error, %fallback_error, "Cannot deliver native stop");
            std::process::abort();
        }
    }
    Ok(())
}

pub(in crate::platform::windows) struct MessageOnlyWindow {
    window: OwnedHwnd,
    run_loop: Box<RefCell<Weak<RunLoop>>>,
}

impl MessageOnlyWindow {
    pub(in crate::platform::windows) fn new() -> anyhow::Result<Self> {
        static REGISTER: Once = Once::new();
        REGISTER.call_once(|| register_class(MESSAGE_ONLY_CLASS_NAME, Some(message_only_wnd_proc)));
        let window = OwnedHwnd::message_only(MESSAGE_ONLY_CLASS_NAME)?;
        let message_window = Self {
            window,
            run_loop: Box::new(RefCell::new(Weak::new())),
        };
        unsafe {
            SetWindowLongPtrW(
                message_window.window.hwnd(),
                GWLP_USERDATA,
                &*message_window.run_loop as *const RefCell<Weak<RunLoop>> as isize,
            )
        };
        Ok(message_window)
    }

    pub(in crate::platform::windows) fn handle(&self) -> super::DesktopShellHandle {
        super::DesktopShellHandle::new(super::window_handle(self.window.hwnd()))
    }

    pub(super) fn attach(&self, run_loop: Weak<RunLoop>) {
        self.run_loop.replace(run_loop);
    }

    pub(super) fn close(&self) {
        // Queue cleanup can dispatch sent messages, so detach the run loop first.
        unsafe { SetWindowLongPtrW(self.window.hwnd(), GWLP_USERDATA, 0) };
        while self.take_command().is_some() {}
    }

    fn take_command(&self) -> Option<Instrumented<DesktopShellCommand>> {
        take_command(self.window.hwnd())
    }
}

impl Drop for MessageOnlyWindow {
    fn drop(&mut self) {
        self.close();
    }
}

fn run_loop(hwnd: HWND) -> Option<Rc<RunLoop>> {
    let run_loop =
        unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<Weak<RunLoop>>;
    unsafe { run_loop.as_ref() }?.borrow().upgrade()
}

fn dispatch_command(hwnd: HWND, command: Instrumented<DesktopShellCommand>) -> LRESULT {
    let Some(run_loop) = run_loop(hwnd) else {
        return LRESULT(0);
    };
    run_loop.dispatch(command);
    LRESULT(0)
}

fn take_command(hwnd: HWND) -> Option<Instrumented<DesktopShellCommand>> {
    let mut message = MSG::default();
    while unsafe {
        PeekMessageW(
            &mut message,
            Some(hwnd),
            WM_APP_COMMAND,
            WM_APP_COMMAND,
            PM_REMOVE,
        )
    }
    .as_bool()
    {
        // WM_QUIT bypasses PeekMessage's range filter and carries no payload.
        if message.message == WM_APP_COMMAND {
            return Some(*unsafe {
                Box::from_raw(message.lParam.0 as *mut Instrumented<DesktopShellCommand>)
            });
        }
    }
    None
}

unsafe extern "system" fn message_only_wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(reply) = super::wnd_proc::wnd_proc_prologue(hwnd, message, lparam) {
        return reply;
    }
    if message == WM_APP_FRAME {
        let Some(run_loop) = run_loop(hwnd) else {
            return LRESULT(0);
        };
        run_loop.on_frame();
        return LRESULT(0);
    }
    if message == WM_APP_COMMAND {
        let command = unsafe { Box::from_raw(lparam.0 as *mut Instrumented<DesktopShellCommand>) };
        return dispatch_command(hwnd, *command);
    }
    if message == WM_APP_NATIVE_COMMANDS {
        return dispatch_command(
            hwnd,
            DesktopShellCommand::NativeCommandsReady.in_current_span(),
        );
    }
    if message == WM_APP_STOP {
        return dispatch_command(hwnd, DesktopShellCommand::Stop.in_current_span());
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
