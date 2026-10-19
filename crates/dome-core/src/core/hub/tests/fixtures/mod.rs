pub mod configuration;
pub mod logging;
pub(crate) mod saved_layout;
mod snapshot;
pub(crate) mod test_dome;
mod window_labels;

pub(crate) use test_dome::{
    TestDome, fullscreen_window, is_float, is_tiled, monitor, monitor_in, shown_layout,
    tabbed_containers, tiled_windows, tiling_rectangle, window, window_in, workspace_entry,
};
