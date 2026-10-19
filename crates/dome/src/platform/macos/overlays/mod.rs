pub(super) use capture::{CaptureHandle, FrameTarget, NativeCaptures, run_captures};
pub(in crate::platform) use drawing::Renderer;
pub(super) use drawing::prepare_wgpu_context;
pub(in crate::platform) use font::resolve_system_font;
pub(super) use placements::{
    BorderDisplayPlacement, BorderWindow, MirrorPlacement, OverlayPlacements, TabBarPlacement,
    TilingOverlayPlacement,
};
pub(super) use ui::NativeOverlays;
pub(super) use ui_window::WindowLevel;

mod borders;
mod capture;
mod drawing;
mod font;
mod mirror_overlays;
mod placements;
mod tab_bar;
mod ui;
mod ui_window;
mod window_input;

pub(in crate::platform::macos) mod scene;
