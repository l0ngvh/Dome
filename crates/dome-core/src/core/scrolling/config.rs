use crate::core::SizeConstraint;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ScrollingConfig {
    /// Width that a new scrolling column starts with.
    pub(crate) column_width: SizeConstraint,
}
