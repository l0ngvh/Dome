pub(in crate::platform) use drawing::Renderer;
pub(super) use drawing::{WgpuContext, prepare_wgpu_components};
pub(in crate::platform) use font::resolve_system_font;
use placements::{BorderWindow, OverlayPlacements, TabBarPlacement, ThumbnailPlacement};
pub(super) use ui::{NativeOverlays, SinkInstructions, SinkOrder};

mod borders;
mod drawing;
mod font;
mod placements;
mod tab_bar;
mod thumbnail;
mod thumbnail_overlays;
mod ui;
mod ui_window;
mod window_input;
mod wnd_proc;

pub(in crate::platform::windows) mod scene;
