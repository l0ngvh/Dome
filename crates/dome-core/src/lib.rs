pub mod config;
mod core;
mod dome;
mod effects;
pub use dome::Dome;
pub use effects::{KeymapEffects, PlatformOperations};
mod geometry;
pub use geometry::{
    Coordinate, Dimension, FractionalCoordinate, FractionalLength, FractionalSize, Length, Logical,
    Offset, Physical, PixelRect, Point, Size, UnitKind,
};
pub mod font;
pub mod theme;

pub mod publication;
pub use publication::{
    Attachment, CompositorCommand, DisplayMode, DomeUpdate, ManagedWindow, MonitorLayout,
    PublishedMonitor, PublishedState, PublishedWorkspace, SizeLimits, TabEntry, TabbedContainer,
    WorkspaceEntry,
};

pub use core::{
    ContainerId, Direction, LimitObservation, LimitUpdate, PreferredLayouts, ReportedMonitor,
    WindowMatcher, WindowMetadata, WorkspaceId, pattern_matches,
};
use dome_ipc::action;

pub mod core_handle;
pub use core_handle::{CoreHandle, CoreStopped};

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-harness"))]
pub use core::test_harness;

mod handle;
pub use handle::{MonitorHandle, WindowHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Child {
    Window(WindowHandle),
    Container(ContainerId),
}

impl std::fmt::Display for Child {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Window(handle) => write!(f, "{handle}"),
            Self::Container(id) => write!(f, "{id}"),
        }
    }
}
