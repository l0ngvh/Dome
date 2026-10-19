use dome_ipc::DomeClient;
use dome_ipc::action;

#[cfg(target_os = "macos")]
use platform::macos::run_app;

#[cfg(target_os = "windows")]
use platform::windows::run_app;

pub mod cli;
mod config;
mod ipc;
mod logging;
mod platform;
mod theme;
