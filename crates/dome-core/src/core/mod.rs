pub(crate) use crate::geometry::{Dimension, FractionalLength, Length, Logical, PixelRect};
mod allocator;
mod export;
mod float;
mod fullscreen;
mod hub;
mod master;
mod matcher;
mod minimize;
mod monitor;
mod node;
mod partition_tree;
mod preferred_layout;
mod scrolling;
mod slot;
mod strategy;
mod tiling;
mod workspace;

#[cfg(any(test, feature = "test-harness"))]
#[path = "../test_harness.rs"]
pub mod test_harness;

pub use crate::publication::SizeLimits as SnapshotSizeLimits;
pub(crate) use hub::Hub;
#[cfg(test)]
pub(crate) use hub::fixtures;
pub(crate) use master::{MasterConfig, read_master_count_override, read_master_ratio_override};
pub use matcher::{WindowMatcher, WindowMode, pattern_matches};
use monitor::MonitorSelector;
pub use monitor::ReportedMonitor;
pub use node::Direction;
pub(crate) use node::WindowId;
pub use node::{
    AttributeValue, ContainerId, InitialWindowObservation, LimitObservation, LimitUpdate,
    PartialWindowMetadata, WindowAttributes, WindowHookFields, WindowHookPlatformFields,
    WindowMetadata, WindowSnapshot, WorkspaceId,
};
pub(crate) use partition_tree::{PartitionTreeConfig, SplitMode, TreeLayoutNode};
pub use preferred_layout::PreferredLayouts;
use preferred_layout::{PreferredMaster, PreferredScrolling, PreferredTiling, PreferredWorkspace};
pub(crate) use scrolling::{ColumnConfig, ScrollingConfig};
pub(crate) use strategy::TilingAction;
pub(crate) use tiling::{SizeConstraint, SizeConstraints, Strategy, TilingConfig};

use master::PaneDisplay;

const MAX_ITERATIONS: usize = 10000;

fn bounded_loop() -> impl Iterator<Item = usize> {
    (0..MAX_ITERATIONS).chain(std::iter::once_with(|| {
        panic!("exceeded {MAX_ITERATIONS} iterations")
    }))
}
