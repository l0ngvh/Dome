use dome_core::{
    FractionalLength, LimitObservation, Logical, MonitorHandle, Physical, PixelRect, WindowHandle,
    WindowMatcher, pattern_matches,
};
use tokio::time::Instant;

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
    pub(super) title: Option<String>,
    pub(super) process: String,
    pub(super) process_path: Option<String>,
    pub(in crate::platform::windows) class: Option<String>,
    pub(super) aumid: Option<String>,
    pub(super) app_name: Option<String>,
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

impl WindowObservation {
    pub(in crate::platform::windows) fn is_manageable(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{
            WS_CHILD, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_THICKFRAME,
        };
        let state = &self.state;
        let excluded_title = is_silent_unmanageable_title(&self.metadata.title);
        if excluded_title || !state.visible || state.minimized || state.cloaked || !state.is_root {
            return false;
        }
        let has_caption_affordance = state.style & WS_THICKFRAME.0 != 0
            || state.style & WS_MINIMIZEBOX.0 != 0
            || state.style & WS_MAXIMIZEBOX.0 != 0;
        let is_ex_appwindow = state.extended_style & WS_EX_APPWINDOW.0 != 0;
        let is_tool_window = state.extended_style & WS_EX_TOOLWINDOW.0 != 0;
        let is_dialog_frame = state.extended_style & WS_EX_DLGMODALFRAME.0 != 0;
        let is_noactivate = state.extended_style & WS_EX_NOACTIVATE.0 != 0;
        let is_transparent = state.extended_style & WS_EX_TRANSPARENT.0 != 0;
        let is_popup = state.style & WS_POPUP.0 != 0;
        let is_child = state.style & WS_CHILD.0 != 0;

        if is_child || is_noactivate || is_transparent {
            return false;
        }

        if is_ex_appwindow {
            return true;
        }

        if is_tool_window {
            return false;
        }

        if is_popup && !has_caption_affordance && !is_dialog_frame {
            return false;
        }

        true
    }
}

impl dome_core::WindowMetadata for WindowMetadata {
    fn app_name(&self) -> Option<String> {
        self.app_name
            .clone()
            .or_else(|| Some(display_from_process(&self.process)))
    }
    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
    fn executable_path(&self) -> Option<String> {
        self.process_path.clone()
    }
    fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }
    fn clone_box(&self) -> Box<dyn dome_core::WindowMetadata> {
        Box::new(self.clone())
    }

    fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool {
        let app = self.app_name.as_deref();
        let title = self.title.as_deref();
        let class = self.class.as_deref();
        let aumid = self.aumid.as_deref();

        if let Some(p) = matcher.process.as_deref()
            && !pattern_matches(p, &self.process)
        {
            return false;
        }
        if let Some(p) = matcher.title.as_deref()
            && !title.is_some_and(|t| pattern_matches(p, t))
        {
            return false;
        }
        if let Some(p) = matcher.class.as_deref()
            && !class.is_some_and(|c| pattern_matches(p, c))
        {
            return false;
        }
        if let Some(p) = matcher.aumid.as_deref()
            && !aumid.is_some_and(|a| pattern_matches(p, a))
        {
            return false;
        }
        if let Some(p) = matcher.app.as_deref()
            && !app.is_some_and(|a| pattern_matches(p, a))
        {
            return false;
        }
        matcher.app.is_some()
            || matcher.process.is_some()
            || matcher.title.is_some()
            || matcher.class.is_some()
            || matcher.aumid.is_some()
    }

    fn to_window_matcher(&self) -> WindowMatcher {
        WindowMatcher {
            app: self.app_name.clone(),
            process: Some(self.process.clone()),
            title: self.title.clone(),
            class: self.class.clone(),
            aumid: self.aumid.clone(),
            ..Default::default()
        }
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
    pub(in crate::platform::windows) id: WindowHandle,
    pub(in crate::platform::windows) read_started_at: Instant,
    pub(in crate::platform::windows) rect: Option<PixelRect<Physical>>,
    pub(in crate::platform::windows) monitor: Option<MonitorHandle>,
    pub(in crate::platform::windows) minimized: Option<bool>,
}

#[derive(Debug)]
pub(in crate::platform::windows) enum WindowNotification {
    ImmediateMovementObserved(MovementObservation),
    WindowObserved {
        window: WindowObservation,
        rect: PixelRect<Physical>,
        monitor: MonitorHandle,
        dpi_awareness: isize,
        invisible_border: (i32, i32, i32, i32),
        dragged_at: Option<Instant>,
        read_started_at: Instant,
    },
    WindowRemoved(WindowHandle),
    WindowMinimized {
        window_id: WindowHandle,
        observed_at: Instant,
    },
    FocusChanged(WindowHandle),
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

fn is_silent_unmanageable_title(title: &Option<String>) -> bool {
    let Some(title) = title else { return false };
    matches!(
        title.as_str(),
        "NVIDIA GeForce Overlay"
            | "NVIDIA GeForce Overlay DT"
            | "Program Manager"
            | "SysFader"
            | "AMD:CCC-AEMCapturingWindow"
            | ""
    )
}

fn display_from_process(process: &str) -> String {
    process.strip_suffix(".exe").unwrap_or(process).to_string()
}
