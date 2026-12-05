pub(super) use dome_effects::platform_operations;
pub(super) use dome_monitors::{select_primary, validate_monitors};

pub(super) mod compositor;
mod dome_effects;
mod dome_monitors;
pub(super) mod layout;
mod window_metadata;
