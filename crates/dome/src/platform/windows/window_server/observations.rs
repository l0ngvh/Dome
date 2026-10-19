use dome_core::{
    FractionalLength, LimitObservation, Logical, MonitorHandle, Physical, PixelRect, WindowHandle,
};
use tokio::time::Instant;

pub(in crate::platform::windows) enum WindowChange {
    Added {
        window: WindowObservation,
        rect: PixelRect<Physical>,
        borderless: bool,
    },
    CornerRadius {
        window_id: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    },
    Removed(WindowHandle),
    Minimized(WindowHandle),
    Focus {
        window_id: WindowHandle,
        was_minimized: bool,
        trace: dome_core::core_handle::FocusTrace,
    },
    Movement {
        window_id: WindowHandle,
        unminimized: bool,
        borderless: Option<bool>,
        constraints: Option<LimitObservation<Physical>>,
    },
    Title {
        window_id: WindowHandle,
        title: String,
    },
    Constraints {
        window_id: WindowHandle,
        constraints: LimitObservation<Physical>,
    },
}

#[derive(Debug, Clone)]
pub(in crate::platform::windows) struct WindowObservation {
    pub(in crate::platform::windows) id: WindowHandle,
    pub(in crate::platform::windows) pid: u32,
    pub(in crate::platform::windows) metadata: WindowMetadata,
    pub(in crate::platform::windows) constraints: LimitObservation<Physical>,
    pub(in crate::platform::windows) corner_radius: FractionalLength<Logical>,
    pub(in crate::platform::windows) state: NativeWindowState,
}

#[derive(Debug, Clone)]
pub(in crate::platform::windows) struct NativeWindowState {
    pub(in crate::platform::windows) visible: bool,
    pub(in crate::platform::windows) minimized: bool,
    pub(in crate::platform::windows) cloaked: bool,
    pub(in crate::platform::windows) is_root: bool,
    pub(in crate::platform::windows) style: u32,
    pub(in crate::platform::windows) extended_style: u32,
}

impl std::fmt::Display for WindowObservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[pid={}|window_id={}] ", self.pid, self.id)?;
        write!(f, "{}", self.metadata)
    }
}

#[derive(Debug, Clone)]
pub(in crate::platform::windows) struct WindowMetadata {
    pub(in crate::platform::windows) title: Option<String>,
    pub(in crate::platform::windows) process: String,
    pub(in crate::platform::windows) process_path: Option<String>,
    pub(in crate::platform::windows) class: Option<String>,
    pub(in crate::platform::windows) aumid: Option<String>,
    pub(in crate::platform::windows) app_name: Option<String>,
}

impl std::fmt::Display for WindowMetadata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.app_name.as_deref() {
            Some(name) => write!(f, "{name} ({})", self.process)?,
            None => write!(f, "{}", self.process)?,
        }
        if let Some(title) = &self.title {
            write!(f, " - {title}")?;
        }
        if let Some(class) = &self.class {
            write!(f, " class={class}")?;
        }
        if let Some(aumid) = &self.aumid {
            write!(f, " aumid={aumid}")?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(in crate::platform::windows) enum PlacementObservation {
    Minimized,
    Visible {
        rect: PixelRect<Physical>,
        monitor: MonitorHandle,
        corner_radius: FractionalLength<Logical>,
    },
}

#[derive(Debug)]
pub(in crate::platform::windows) struct MovementObservation {
    pub id: WindowHandle,
    pub read_started_at: Instant,
    pub rect: Option<PixelRect<Physical>>,
    pub monitor: Option<MonitorHandle>,
    pub minimized: Option<bool>,
}

#[derive(Debug)]
pub(in crate::platform::windows) enum WindowNotification {
    ImmediateMovementObserved(MovementObservation),
    WindowObserved {
        window: WindowObservation,
        rect: PixelRect<Physical>,
        monitor: MonitorHandle,
        dragged_at: Option<Instant>,
        read_started_at: Instant,
    },
    WindowRemoved(WindowHandle),
    WindowMinimized {
        window_id: WindowHandle,
        observed_at: Instant,
    },
    FocusChanged(WindowHandle, dome_core::core_handle::FocusTrace),
    MovementStarted {
        window_id: WindowHandle,
        dragging: bool,
    },
    DragEnded {
        window_id: WindowHandle,
    },
    MovementStopped {
        window_id: WindowHandle,
    },
    PlacementChanged {
        window_id: WindowHandle,
        read_started_at: Instant,
        placement: Option<PlacementObservation>,
        constraints: Option<LimitObservation<Physical>>,
    },
    TitleChanged {
        window_id: WindowHandle,
        title: Option<String>,
    },
    ConstraintsChanged {
        window_id: WindowHandle,
        constraints: LimitObservation<Physical>,
    },
}
