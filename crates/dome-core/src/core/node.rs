pub(super) use crate::geometry::{
    Dimension, FractionalLength, Length, Logical, PixelRect, pixels_from_lua_number,
};

use crate::core::allocator::{Node, NodeId};
use crate::core::matcher::WindowMatcher;
use crate::publication::SizeLimits;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Horizontal,
    Vertical,
}

impl std::fmt::Display for Direction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Direction::Horizontal => write!(f, "Horizontal"),
            Direction::Vertical => write!(f, "Vertical"),
        }
    }
}

pub trait WindowMetadata: std::fmt::Display + std::fmt::Debug + Send + Sync + 'static {
    fn app_name(&self) -> Option<String>;
    fn title(&self) -> Option<&str>;
    fn set_title(&mut self, title: String);
    fn clone_box(&self) -> Box<dyn WindowMetadata>;

    fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool;

    /// Every populated platform field is included for maximum specificity.
    fn to_window_matcher(&self) -> WindowMatcher;

    fn bundle_id(&self) -> Option<String> {
        None
    }

    fn executable_path(&self) -> Option<String> {
        None
    }
}

#[derive(Debug, Default, PartialEq)]
pub enum LimitUpdate<U> {
    #[default]
    Unchanged,
    Cleared,
    Set(FractionalLength<U>),
}

impl<U> Copy for LimitUpdate<U> {}
/// Prints the new value, `cleared` or `unchanged`.
impl<U> std::fmt::Display for LimitUpdate<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unchanged => write!(f, "unchanged"),
            Self::Cleared => write!(f, "cleared"),
            Self::Set(length) => length.fmt(f),
        }
    }
}
impl<U> Clone for LimitUpdate<U> {
    fn clone(&self) -> Self {
        *self
    }
}

#[derive(Debug, PartialEq)]
pub struct LimitObservation<U> {
    pub min_width: LimitUpdate<U>,
    pub min_height: LimitUpdate<U>,
    pub max_width: LimitUpdate<U>,
    pub max_height: LimitUpdate<U>,
}

impl<U> Copy for LimitObservation<U> {}
impl<U> std::fmt::Display for LimitObservation<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "min_width {} min_height {} max_width {} max_height {}",
            self.min_width, self.min_height, self.max_width, self.max_height
        )
    }
}
impl<U> Clone for LimitObservation<U> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<U> Default for LimitObservation<U> {
    fn default() -> Self {
        Self {
            min_width: LimitUpdate::Unchanged,
            min_height: LimitUpdate::Unchanged,
            max_width: LimitUpdate::Unchanged,
            max_height: LimitUpdate::Unchanged,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContainerId(usize);

impl std::fmt::Display for ContainerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ContainerId({})", self.0)
    }
}

impl NodeId for ContainerId {
    fn new(id: usize) -> Self {
        Self(id)
    }
    fn get(self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WorkspaceId(usize);

impl std::fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WorkspaceId({})", self.0)
    }
}

impl NodeId for WorkspaceId {
    fn new(id: usize) -> Self {
        Self(id)
    }
    fn get(self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct WindowId(usize);

impl std::fmt::Display for WindowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WindowId({})", self.0)
    }
}

impl NodeId for WindowId {
    fn new(id: usize) -> Self {
        Self(id)
    }
    fn get(self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MonitorId(usize);

impl NodeId for MonitorId {
    fn new(id: usize) -> Self {
        Self(id)
    }
    fn get(self) -> usize {
        self.0
    }
}

impl std::fmt::Display for MonitorId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MonitorId({})", self.0)
    }
}

/// Effective per-child layout constraints in border-box space.
///
/// `FractionalLength::ZERO` on a `max_*` field means "unbounded" on that axis.
#[derive(Debug, Clone, Copy)]
pub(super) struct Constraints<U> {
    pub(super) min_width: FractionalLength<U>,
    pub(super) min_height: FractionalLength<U>,
    pub(super) max_width: FractionalLength<U>,
    pub(super) max_height: FractionalLength<U>,
}

/// An opaque, ordered collection of children. Strategies define what may go inside
/// a container and own any per-container arrangement state.
#[derive(Debug, Clone)]
pub(super) struct Container {
    pub(super) children: Vec<Child>,
    pub(super) workspace: WorkspaceId,
}

impl Node for Container {
    type Id = ContainerId;
}

impl Container {
    pub(super) fn children(&self) -> &[Child] {
        &self.children
    }

    pub(super) fn position_of(&self, child: Child) -> usize {
        self.children.iter().position(|c| *c == child).unwrap()
    }

    pub(super) fn replace_child_if_present(&mut self, old: Child, new: Child) {
        if let Some(pos) = self.children.iter().position(|c| *c == old) {
            self.children[pos] = new;
        }
    }
}

/// Child role in a tiling tree. A `Window` is always a leaf. A `Container`
/// is child of either another container or the workspace. Workspaces are
/// never children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Child {
    Window(WindowId),
    Container(ContainerId),
}

impl std::fmt::Display for Child {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Child::Window(id) => write!(f, "{}", id),
            Child::Container(id) => write!(f, "{}", id),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) enum DisplayMode<U> {
    #[default]
    Tiling,
    Float {
        border_box: PixelRect<U>,
    },
    Fullscreen,
}

impl<U> std::fmt::Display for DisplayMode<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tiling => write!(f, "tiling"),
            Self::Float { .. } => write!(f, "float"),
            Self::Fullscreen => write!(f, "fullscreen"),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Window<U> {
    pub(super) handle: crate::WindowHandle,
    workspace: Option<WorkspaceId>,
    is_minimized: bool,
    pub(super) urgent: bool,
    pub(super) metadata: Box<dyn WindowMetadata>,
    pub(super) limits: SizeLimits<U>,
}

impl<U: Clone> Node for Window<U> {
    type Id = WindowId;
}

impl<U: Copy> Window<U> {
    /// None if the window is minimized (is_minimized <=> workspace().is_none()).
    pub(super) fn workspace(&self) -> Option<WorkspaceId> {
        self.workspace
    }

    pub(super) fn is_minimized(&self) -> bool {
        self.is_minimized
    }

    pub(super) fn limits(&self) -> SizeLimits<U> {
        self.limits
    }

    pub(super) fn title(&self) -> &str {
        self.metadata.title().unwrap_or("")
    }

    pub(super) fn set_minimized(&mut self, v: bool) {
        self.is_minimized = v;
    }

    pub(super) fn set_workspace(&mut self, ws: Option<WorkspaceId>) {
        self.workspace = ws;
    }

    pub(super) fn new(
        handle: crate::WindowHandle,
        workspace: WorkspaceId,
        metadata: Box<dyn WindowMetadata>,
    ) -> Self {
        Self {
            handle,
            workspace: Some(workspace),
            is_minimized: false,
            urgent: false,
            metadata,
            limits: SizeLimits::default(),
        }
    }
}
