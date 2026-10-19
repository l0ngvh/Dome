pub(super) use dome_effects::platform_operations;
pub(super) use dome_monitors::{process_monitor_read, select_primary};

pub(super) mod compositor;
mod dome_effects;
mod dome_monitors;
pub(super) mod layout;
