pub mod config;
mod core;
mod dome;
pub use dome::Dome;
mod geometry;
pub use geometry::{
    Coordinate, Dimension, FractionalCoordinate, FractionalLength, FractionalOffset,
    FractionalPoint, FractionalSize, Length, Logical, Offset, Physical, PixelRect, Point,
    ReservedArea, Size, UnitKind,
};
pub mod font;
pub mod theme;

pub mod publication;
pub use publication::{
    Attachment, CompositorCommand, DisplayMode, DomeUpdate, ManagedWindow, PublishedMonitor,
    PublishedState, PublishedWorkspace, SizeLimits, WorkspaceEntry,
};

pub use core::{
    ContainerId, Direction, LimitObservation, LimitUpdate, MasterConfig, PaneDisplay,
    PartitionTreeConfig, PreferredLayouts, PreferredMaster, PreferredScrolling, PreferredTiling,
    PreferredWorkspace, ReportedMonitor, SizeConstraint, SizeConstraints, SplitMode, Strategy,
    TabEntry, TilingConfig, TreeLayoutNode, WindowMatcher, WindowMetadata, WorkspaceId,
    pattern_matches,
};
pub use dome_ipc::action;

pub mod core_handle;
pub use config::{KeymapEffects, PlatformOperations};
pub use core_handle::CoreHandle;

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
