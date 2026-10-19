pub mod action;
pub mod response;
pub mod socket;

mod client;

pub use action::{
    Action, FocusTarget, IpcMessage, MasterTarget, MinimizedWindow, MonitorDetails, MonitorTarget,
    MoveTarget, Query, TabDirection, ToggleTarget, WindowHandle, WorkspaceInfo,
};
pub use client::DomeClient;
pub use response::Response;
pub use socket::{socket_name, socket_path};
