#[cfg(target_os = "macos")]
pub(crate) mod macos;

#[cfg(target_os = "windows")]
pub(crate) mod windows;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(in crate::platform) mod animation;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod keymap;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod tab_bar;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod overlay_style;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod startup;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(in crate::platform) mod placement;

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(in crate::platform) mod scene;
