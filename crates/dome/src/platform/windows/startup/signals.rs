use std::sync::Mutex;

use windows::Win32::System::Console::{
    CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, SetConsoleCtrlHandler,
};
use windows::core::BOOL;

use crate::platform::windows::win32::DesktopShellHandle;

static CONSOLE_STOP: Mutex<Option<DesktopShellHandle>> = Mutex::new(None);

pub(super) struct ConsoleSignals;

impl ConsoleSignals {
    pub(super) fn new(shutdown: DesktopShellHandle) -> anyhow::Result<Self> {
        let mut installed = CONSOLE_STOP.lock().unwrap();
        anyhow::ensure!(installed.is_none(), "console signals already installed");
        unsafe {
            SetConsoleCtrlHandler(Some(console_ctrl_handler), true)?;
        }
        *installed = Some(shutdown);
        Ok(Self)
    }
}

impl Drop for ConsoleSignals {
    fn drop(&mut self) {
        unsafe {
            SetConsoleCtrlHandler(Some(console_ctrl_handler), false).ok();
        }
        CONSOLE_STOP.lock().unwrap().take();
    }
}

unsafe extern "system" fn console_ctrl_handler(control: u32) -> BOOL {
    match control {
        CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT => {
            let shutdown = CONSOLE_STOP.lock().unwrap().clone();
            let Some(shutdown) = shutdown else {
                return BOOL(0);
            };
            tracing::info!(
                operation = "request_shutdown",
                source = "console_control",
                control,
                "Console requested application shutdown"
            );
            if let Err(error) = shutdown.stop() {
                tracing::warn!(%error, operation = "request_shutdown", source = "console_control", control, "Native stop rejected");
            }
            // Windows kills the process after the close handler returns.
            if control == CTRL_CLOSE_EVENT {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            BOOL(1)
        }
        _ => BOOL(0),
    }
}
