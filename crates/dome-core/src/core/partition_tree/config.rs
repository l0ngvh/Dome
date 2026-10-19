use crate::core::node::{Length, Logical};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PartitionTreeConfig {
    pub(crate) tab_bar_height: Length<Logical>,
    pub(crate) automatic_tiling: bool,
}
