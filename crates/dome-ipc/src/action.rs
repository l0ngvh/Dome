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

/// `bundle_id` is populated on macOS, `executable_path` on Windows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinimizedWindow {
    pub id: WindowHandle,
    pub title: String,
    pub app_name: Option<String>,
    pub bundle_id: Option<String>,
    pub executable_path: Option<String>,
}

/// Wire DTO for `Query::Monitors`. Not `MonitorInfo`, which both platform layers
/// already define.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonitorDetails {
    pub device_name: String,
    pub unique_name: String,
    /// Session-scoped.
    pub cg_display_id: Option<u32>,
    /// Windows can reassign it to another display, so it is restamped every
    /// reconcile.
    pub gdi_device: Option<String>,
    pub work_area: MonitorFrame,
}

/// Core's `PixelRect` is generic over a unit tag, so it does not serialize.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonitorFrame {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Serializable workspace metadata for IPC queries. External tools (status bars,
/// scripts) consume this as JSON over IPC -- the JSON field names are the
/// stability contract, not this Rust type.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceInfo {
    pub name: String,
    /// The owning monitor's stored `unique_name`, the position-ranked name
    /// shown to the user. For a Parked workspace this is the ORIGIN
    /// monitor's stored `unique_name`, frozen at unplug, which is NOT
    /// currently connected.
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
    /// Not bindable in a keymap because a `WindowHandle` is not stable
    /// across daemon restarts, so a bound id would mean nothing after a reload.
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
