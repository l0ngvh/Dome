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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttributeValue<T> {
    Value(T),
    Absent,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartialWindowMetadata {
    pub title: Option<String>,
    pub macos_role: Option<AttributeValue<String>>,
    pub macos_subrole: Option<AttributeValue<String>>,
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

    fn hook_fields(&self) -> WindowHookFields;

    /// Stores a conclusive macOS role and subrole pair, returning whether it changed.
    /// Non-macOS metadata does not keep this platform-specific state.
    fn set_macos_role(
        &mut self,
        _role: AttributeValue<String>,
        _subrole: AttributeValue<String>,
    ) -> bool {
        false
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

#[derive(Debug, Clone)]
pub struct WindowHookFields {
    pub title: Option<String>,
    pub application: Option<String>,
    pub platform: Option<WindowHookPlatformFields>,
}

#[derive(Debug, Clone)]
pub enum WindowHookPlatformFields {
    Macos {
        bundle_id: Option<String>,
        role: AttributeValue<String>,
        subrole: AttributeValue<String>,
        position_settable: Option<bool>,
        size_settable: Option<bool>,
        main_settable: Option<bool>,
    },
    Windows {
        process: String,
        process_path: Option<String>,
        class: Option<String>,
        aumid: Option<String>,
        style: u32,
        ex_style: u32,
        is_owned: bool,
    },
}

pub struct InitialWindowObservation<U> {
    pub first_sight_border_box: Option<PixelRect<U>>,
    pub metadata: PartialWindowMetadata,
}

pub struct WindowAttributes {
    pub metadata: Box<dyn WindowMetadata>,
    pub is_fullscreen: bool,
    pub is_root: Option<bool>,
    pub elevated: Option<bool>,
    pub native_fullscreen: Option<bool>,
}

pub struct WindowSnapshot<U> {
    pub metadata: Box<dyn WindowMetadata>,
    pub is_fullscreen: bool,
    pub limits: SizeLimits<U>,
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

#[derive(Debug)]
pub(super) enum WindowMetadataState {
    Pending(PartialWindowMetadata),
    Detected(Box<dyn WindowMetadata>),
}

impl Clone for WindowMetadataState {
    fn clone(&self) -> Self {
        match self {
            Self::Pending(metadata) => Self::Pending(metadata.clone()),
            Self::Detected(metadata) => Self::Detected(metadata.clone_box()),
        }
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum LayoutMembership<U> {
    Unmanaged,
    Attached { workspace: WorkspaceId },
    Minimized { resume: Option<DisplayMode<U>> },
}

#[derive(Debug)]
pub(super) struct Window<U> {
    pub(super) handle: crate::WindowHandle,
    pub(super) membership: LayoutMembership<U>,
    pub(super) urgent: bool,
    pub(super) metadata: WindowMetadataState,
    pub(super) limits: SizeLimits<U>,
    pub(super) is_fullscreen: bool,
    /// Border-box rectangle observed at first sight, before any Dome placement.
    pub(super) first_sight_border_box: Option<PixelRect<U>>,
}

impl<U: Clone> Node for Window<U> {
    type Id = WindowId;
}

impl<U: Clone> Clone for Window<U> {
    fn clone(&self) -> Self {
        Self {
            handle: self.handle,
            metadata: self.metadata.clone(),
            membership: self.membership.clone(),
            urgent: self.urgent,
            limits: self.limits,
            is_fullscreen: self.is_fullscreen,
            first_sight_border_box: self.first_sight_border_box,
        }
    }
}

impl<U: Copy> Window<U> {
    pub(super) fn is_managed(&self) -> bool {
        matches!(
            self.membership,
            LayoutMembership::Attached { .. } | LayoutMembership::Minimized { resume: Some(_) }
        )
    }

    pub(super) fn is_detected(&self) -> bool {
        matches!(self.metadata, WindowMetadataState::Detected(_))
    }

    pub(super) fn workspace(&self) -> Option<WorkspaceId> {
        match self.membership {
            LayoutMembership::Attached { workspace } => Some(workspace),
            LayoutMembership::Unmanaged | LayoutMembership::Minimized { .. } => None,
        }
    }

    pub(super) fn is_minimized(&self) -> bool {
        matches!(self.membership, LayoutMembership::Minimized { .. })
    }

    pub(super) fn limits(&self) -> SizeLimits<U> {
        self.limits
    }

    pub(super) fn title(&self) -> &str {
        match &self.metadata {
            WindowMetadataState::Pending(metadata) => metadata.title.as_deref().unwrap_or(""),
            WindowMetadataState::Detected(metadata) => metadata.title().unwrap_or(""),
        }
    }

    pub(super) fn metadata(&self) -> Option<&dyn WindowMetadata> {
        match &self.metadata {
            WindowMetadataState::Pending(_) => None,
            WindowMetadataState::Detected(metadata) => Some(metadata.as_ref()),
        }
    }

    pub(super) fn metadata_mut(&mut self) -> Option<&mut Box<dyn WindowMetadata>> {
        match &mut self.metadata {
            WindowMetadataState::Pending(_) => None,
            WindowMetadataState::Detected(metadata) => Some(metadata),
        }
    }

    pub(super) fn require_metadata(&self) -> &dyn WindowMetadata {
        self.metadata().expect("detected window has metadata")
    }

    pub(super) fn set_workspace(&mut self, ws: Option<WorkspaceId>) {
        let prior = self.workspace();
        self.membership = ws.map_or(LayoutMembership::Unmanaged, |workspace| {
            LayoutMembership::Attached { workspace }
        });
        if prior != ws {
            tracing::debug!(window_handle = %self.handle, prior_workspace = ?prior, workspace = ?ws, operation = "set_workspace", "Core window workspace membership changed");
        }
    }

    pub(super) fn new(
        handle: crate::WindowHandle,
        membership: LayoutMembership<U>,
        metadata: WindowMetadataState,
        is_fullscreen: bool,
        limits: SizeLimits<U>,
        first_sight_border_box: Option<PixelRect<U>>,
    ) -> Self {
        Self {
            handle,
            membership,
            urgent: false,
            metadata,
            limits,
            is_fullscreen,
            first_sight_border_box,
        }
    }
}
