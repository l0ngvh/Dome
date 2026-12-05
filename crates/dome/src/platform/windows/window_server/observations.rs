use dome_core::{
    FractionalLength, LimitObservation, Logical, MonitorHandle, Physical, PixelRect, WindowHandle,
};
use tokio::time::Instant;

pub(super) enum WindowChange {
    Tracked {
        window_id: WindowHandle,
        rect: PixelRect<Physical>,
    },
    AttributesReady {
        window: WindowObservation,
        elevated: bool,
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
    FullscreenObservation {
        window_id: WindowHandle,
        observed_fullscreen: bool,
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
pub(in crate::platform::windows) struct GateObservation {
    pub(super) id: WindowHandle,
    pub(super) pid: u32,
    pub(super) message_only: bool,
    pub(super) state: NativeWindowState,
    pub(super) rect: PixelRect<Physical>,
}

#[derive(Debug, Clone)]
pub(in crate::platform::windows) struct WindowObservation {
    pub(super) id: WindowHandle,
    pub(super) pid: u32,
    pub(super) metadata: WindowMetadata,
    pub(super) constraints: LimitObservation<Physical>,
    pub(super) corner_radius: FractionalLength<Logical>,
    pub(super) state: NativeWindowState,
}

#[derive(Debug, Clone)]
pub(super) struct NativeWindowState {
    pub(super) visible: bool,
    pub(super) minimized: bool,
    pub(super) cloaked: bool,
    pub(super) is_root: bool,
    pub(super) style: u32,
    pub(super) extended_style: u32,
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
    pub(in crate::platform::windows) style: u32,
    pub(in crate::platform::windows) ex_style: u32,
    pub(in crate::platform::windows) is_owned: bool,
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
    pub(super) id: WindowHandle,
    pub(super) read_started_at: Instant,
    pub(super) rect: Option<PixelRect<Physical>>,
    pub(super) monitor: Option<MonitorHandle>,
    pub(super) minimized: Option<bool>,
}

#[derive(Debug)]
pub(in crate::platform::windows) enum WindowNotification {
    Tracked {
        window_id: WindowHandle,
        rect: PixelRect<Physical>,
    },
    WindowObserved {
        window: WindowObservation,
        elevated: bool,
        rect: PixelRect<Physical>,
        monitor: MonitorHandle,
        dragged_at: Option<Instant>,
        read_started_at: Instant,
    },
    ImmediateMovementObserved(MovementObservation),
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
