pub use dome_ipc::action;
pub use dome_ipc::{
    Action, DomeClient, FocusTarget, IpcMessage, MasterTarget, MonitorTarget, MoveTarget, Query,
    TabDirection, ToggleTarget, WindowHandle,
};

#[cfg(target_os = "macos")]
pub use platform::macos::run_app;

#[cfg(target_os = "windows")]
pub use platform::windows::run_app;

pub mod cli;
mod config;
mod ipc;
mod logging;
mod platform;
mod theme;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn run_app(_config_path: Option<String>, _layout_path: Option<String>) -> anyhow::Result<()> {
    anyhow::bail!("dome has no window backend on this platform")
}
