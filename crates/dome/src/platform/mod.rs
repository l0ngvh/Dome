#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod keymap;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod tab_bar;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod overlay_renderer;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod startup;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(in crate::platform) mod native_control;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(in crate::platform) mod overlay_scene;

#[cfg(any(target_os = "windows", all(target_os = "macos", test)))]
pub(in crate::platform) mod native_commands;
