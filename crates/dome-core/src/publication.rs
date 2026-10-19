use std::collections::HashMap;

use crate::core::WorkspaceId;
use crate::{
    ContainerId, Dimension, Direction, FractionalLength, Length, MonitorHandle, PixelRect,
    TabEntry, WindowHandle, WindowMetadata,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DisplayMode {
    Tiling,
    Float,
    Fullscreen,
}

impl std::fmt::Display for DisplayMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tiling => write!(f, "tiling"),
            Self::Float => write!(f, "float"),
            Self::Fullscreen => write!(f, "fullscreen"),
        }
    }
}

#[derive(Clone)]
pub struct DomeUpdate<U> {
    pub state: PublishedState<U>,
    pub commands: Vec<CompositorCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompositorCommand {
    Close(WindowHandle),
    Minimize(WindowHandle),
    Restore(WindowHandle),
}

#[derive(Clone)]
pub struct PublishedState<U> {
    pub appearance: crate::config::Appearance,
    pub monitors: Vec<PublishedMonitor<U>>,
    pub workspaces: Vec<PublishedWorkspace<U>>,
    pub windows: HashMap<WindowHandle, ManagedWindow>,
    pub selected_window: Option<WindowHandle>,
    pub focused_monitor: MonitorHandle,
    pub focused_workspace: WorkspaceId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PublishedMonitor<U> {
    pub handle: MonitorHandle,
    pub device_name: String,
    pub unique_name: String,
    pub cg_display_id: Option<u32>,
    pub gdi_device: Option<String>,
    pub bounds: Dimension<U>,
    pub system_work_area: PixelRect<U>,
    pub work_area: PixelRect<U>,
    pub scale: Option<f64>,
    pub active_workspace: WorkspaceId,
    pub border_thickness: Length<U>,
}

#[derive(Clone, PartialEq)]
pub struct PublishedWorkspace<U> {
    pub id: WorkspaceId,
    pub name: String,
    pub monitor: MonitorHandle,
    pub attachment: Attachment,
    pub members: Vec<WindowHandle>,
    pub selected_window: Option<WindowHandle>,
    pub fullscreen: Option<WindowHandle>,
    pub layout: Vec<(WindowHandle, WorkspaceEntry<U>)>,
    pub containers: Vec<ContainerPlacement<U>>,
}

#[derive(Clone)]
pub struct ManagedWindow {
    pub metadata: Box<dyn WindowMetadata>,
    pub workspace: Option<WorkspaceId>,
    pub display_mode: DisplayMode,
    pub minimized: bool,
    pub urgent: bool,
}

impl Clone for Box<dyn WindowMetadata> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    Attached,
    Parked { origin: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceEntry<U> {
    Tiling {
        rectangle: PixelRect<U>,
        visible_rectangle: PixelRect<U>,
        is_highlighted: bool,
        spawn_direction: Option<Direction>,
        corner_radius: FractionalLength<crate::Logical>,
    },
    Float {
        is_highlighted: bool,
        corner_radius: FractionalLength<crate::Logical>,
    },
    Fullscreen {
        rectangle: PixelRect<U>,
        limits: SizeLimits<U>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContainerPlacement<U> {
    pub id: ContainerId,
    pub border_box: PixelRect<U>,
    pub visible_border_box: PixelRect<U>,
    pub tab_bar_band: PixelRect<U>,
    pub visible_tab_bar_band: PixelRect<U>,
    pub is_highlighted: bool,
    pub spawn_direction: Option<Direction>,
    pub is_tabbed: bool,
    pub active_tab_index: usize,
    pub tabs: Vec<TabEntry>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SizeLimits<U> {
    pub min_width: Option<FractionalLength<U>>,
    pub min_height: Option<FractionalLength<U>>,
    pub max_width: Option<FractionalLength<U>>,
    pub max_height: Option<FractionalLength<U>>,
}

impl<U> SizeLimits<U> {
    pub const fn none() -> Self {
        Self {
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
        }
    }
}
