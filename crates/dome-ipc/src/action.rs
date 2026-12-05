use serde::{Deserialize, Serialize};
use std::fmt;

/// A non-owning native handle. The operating system may reuse it after destruction.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowHandle(isize);

impl WindowHandle {
    pub fn new(raw: isize) -> Self {
        Self(raw)
    }

    pub fn get(self) -> isize {
        self.0
    }
}

impl fmt::Debug for WindowHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:x}", self.0)
    }
}

impl fmt::Display for WindowHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:x}", self.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcMessage {
    Action { action: Action },
    Query { query: Query },
    SaveLayout,
    ApplyLayout,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Query {
    Workspaces,
    MinimizedWindows,
    Monitors,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinimizedWindow {
    pub id: WindowHandle,
    pub title: String,
    pub app_name: Option<String>,
    /// Set only on macOS.
    pub bundle_id: Option<String>,
    /// Set only on Windows.
    pub executable_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonitorDetails {
    pub device_name: String,
    pub unique_name: String,
    /// The macOS display identifier, or `None` on other platforms. The value is
    /// valid only for the current login session.
    pub cg_display_id: Option<u32>,
    /// Set only on Windows, which can renumber this name when displays are reconnected.
    pub gdi_device: Option<String>,
    pub work_area: MonitorFrame,
}

/// Every value is in pixels.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonitorFrame {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// One workspace as returned for `Query::Workspaces`, in a form that serializes
/// over IPC. The JSON field names are the stable contract, not this Rust type.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceInfo {
    pub name: String,
    /// The owning monitor's stored `unique_name`, the position-ranked name
    /// shown to the user. For a Parked workspace, this field holds the name of
    /// the monitor the workspace was on when that monitor was unplugged. That
    /// monitor is not currently connected.
    pub monitor: String,
    /// The attached monitor's session-scoped macOS display id, null when parked.
    pub cg_display_id: Option<u32>,
    /// The attached monitor's current Windows GDI device, null when parked.
    /// Windows can reassign it to another display on reconnect.
    pub gdi_device: Option<String>,
    pub state: WorkspaceState,
    pub is_focused: bool,
    pub is_visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceState {
    Attached,
    Parked,
}

/// The IPC wire format tags each variant by its snake_case name, so renaming a variant
/// breaks the wire format.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Focus {
        target: FocusTarget,
    },
    Move {
        target: MoveTarget,
    },
    Toggle {
        target: ToggleTarget,
    },
    Master {
        target: MasterTarget,
    },
    Grow,
    Shrink,
    /// Keymaps cannot bind this action, because a `WindowHandle` does not survive a daemon
    /// restart.
    UnminimizeWindow {
        id: WindowHandle,
    },
    Execute {
        command: String,
    },
    Exit,
    Close,
    Mode {
        name: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorTarget {
    Up,
    Down,
    Left,
    Right,
    Name(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabDirection {
    Next,
    Prev,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusTarget {
    Up,
    Down,
    Left,
    Right,
    Parent,
    Tab {
        direction: TabDirection,
    },
    Workspace {
        name: String,
        monitor: Option<String>,
    },
    Monitor {
        target: MonitorTarget,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveTarget {
    Up,
    Down,
    Left,
    Right,
    Workspace {
        name: String,
        monitor: Option<String>,
    },
    Monitor {
        target: MonitorTarget,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToggleTarget {
    Spawn,
    Direction,
    Layout,
    Float,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasterTarget {
    More,
    Fewer,
}
