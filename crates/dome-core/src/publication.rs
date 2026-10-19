use std::collections::HashMap;

use crate::core::WorkspaceId;
use crate::{
    ContainerId, Dimension, FractionalLength, Length, LimitObservation, LimitUpdate, MonitorHandle,
    PixelRect, WindowHandle, WindowMetadata,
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

impl std::fmt::Display for CompositorCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Close(window) => write!(f, "close {window}"),
            Self::Minimize(window) => write!(f, "minimize {window}"),
            Self::Restore(window) => write!(f, "restore {window}"),
        }
    }
}

#[derive(Clone)]
pub struct PublishedState<U> {
    pub appearance: crate::config::Appearance,
    pub animation_enabled: bool,
    pub monitors: Vec<PublishedMonitor<U>>,
    pub workspaces: Vec<PublishedWorkspace>,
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
    /// The windows this monitor displays for its active workspace: either the
    /// tiled and floating windows or one fullscreen window.
    pub layout: MonitorLayout<U>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MonitorLayout<U> {
    Tiled {
        windows: Vec<(WindowHandle, WorkspaceEntry<U>)>,
        tabbed_containers: Vec<TabbedContainer<U>>,
    },
    Fullscreen {
        window: WindowHandle,
        rectangle: PixelRect<U>,
        limits: SizeLimits<U>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedWorkspace {
    pub id: WorkspaceId,
    pub name: String,
    pub monitor: MonitorHandle,
    pub attachment: Attachment,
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

/// Lifecycle state of a workspace relative to its origin monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    /// The workspace's `monitor` is its origin monitor, and that monitor is present.
    Attached,
    /// The origin monitor is gone, so the workspace's `monitor` is the primary
    /// monitor, and the workspace is hidden unless it is the primary monitor's
    /// active workspace. A monitor added later with the `unique_name` in `origin`
    /// takes the workspace back.
    Parked { origin: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceEntry<U> {
    Tiling {
        rectangle: PixelRect<U>,
        visible_rectangle: PixelRect<U>,
        is_highlighted: bool,
    },
    Float {
        is_highlighted: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabbedContainer<U> {
    pub id: ContainerId,
    /// The band keeps its configured height even when that height exceeds the
    /// container.
    pub tab_bar_band: PixelRect<U>,
    /// This field is `PixelRect::ZERO` when no part of the tab bar band is visible.
    pub visible_tab_bar_band: PixelRect<U>,
    pub is_highlighted: bool,
    pub active_tab_index: usize,
    pub tabs: Vec<TabEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabEntry {
    pub child: crate::Child,
    pub title: String,
}

/// OS-reported size limits, in content-box space, which is what an app's stated
/// minimum or maximum describes.
#[derive(Debug, PartialEq)]
pub struct SizeLimits<U> {
    pub min_width: Option<FractionalLength<U>>,
    pub min_height: Option<FractionalLength<U>>,
    pub max_width: Option<FractionalLength<U>>,
    pub max_height: Option<FractionalLength<U>>,
}

impl<U> Copy for SizeLimits<U> {}
impl<U> std::fmt::Display for SizeLimits<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let limit = |length: Option<FractionalLength<U>>| {
            length.map_or_else(|| "none".to_owned(), |length| length.to_string())
        };
        write!(
            f,
            "min_width {} min_height {} max_width {} max_height {}",
            limit(self.min_width),
            limit(self.min_height),
            limit(self.max_width),
            limit(self.max_height)
        )
    }
}
impl<U> Clone for SizeLimits<U> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<U> Default for SizeLimits<U> {
    fn default() -> Self {
        Self {
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
        }
    }
}

impl<U> SizeLimits<U> {
    pub(crate) fn apply_observation(&mut self, observed: LimitObservation<U>) {
        let update = |name: &str,
                      min: &mut Option<FractionalLength<U>>,
                      max: &mut Option<FractionalLength<U>>,
                      new_min: LimitUpdate<U>,
                      new_max: LimitUpdate<U>| {
            match new_min {
                LimitUpdate::Unchanged => {}
                LimitUpdate::Cleared => *min = None,
                LimitUpdate::Set(new_min) => {
                    *min = Some(new_min);
                    if max.is_some_and(|m| m < new_min) {
                        tracing::debug!(
                            axis = name,
                            prior_max = max.unwrap_or(FractionalLength::ZERO).value(),
                            min = new_min.value(),
                            "Core maximum size limit raised"
                        );
                        *max = Some(new_min);
                    }
                }
            }
            match new_max {
                LimitUpdate::Unchanged => {}
                LimitUpdate::Cleared => *max = None,
                LimitUpdate::Set(new_max) => {
                    *max = Some(new_max);
                    if min.is_some_and(|m| m > new_max) {
                        tracing::debug!(
                            axis = name,
                            prior_min = min.unwrap_or(FractionalLength::ZERO).value(),
                            max = new_max.value(),
                            "Core minimum size limit lowered"
                        );
                        *min = Some(new_max);
                    }
                }
            }
        };

        update(
            "width",
            &mut self.min_width,
            &mut self.max_width,
            observed.min_width,
            observed.max_width,
        );
        update(
            "height",
            &mut self.min_height,
            &mut self.max_height,
            observed.min_height,
            observed.max_height,
        );
    }
}
