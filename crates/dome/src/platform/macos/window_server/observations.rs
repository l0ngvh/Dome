use dome_core::{FractionalCoordinate, WindowMatcher, pattern_matches};
use dome_core::{FractionalLength, Logical, PixelRect, WindowHandle};
use objc2_core_graphics::CGWindowID;
use std::collections::{HashMap, HashSet};
use tokio::time::Instant;

#[derive(Clone)]
pub(in crate::platform::macos) struct WindowObservation {
    pub(in crate::platform::macos) id: WindowHandle,
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) metadata: WindowMetadata,
    pub(in crate::platform::macos) valid: bool,
    pub(in crate::platform::macos) minimized: Option<bool>,
    pub(in crate::platform::macos) native_fullscreen: Option<bool>,
    pub(in crate::platform::macos) role: Option<String>,
    pub(in crate::platform::macos) subrole: Option<String>,
    pub(in crate::platform::macos) is_root: bool,
    pub(in crate::platform::macos) position_settable: bool,
    pub(in crate::platform::macos) size_settable: bool,
    pub(in crate::platform::macos) main_settable: bool,
    pub(in crate::platform::macos) rect: Option<PixelRect<Logical>>,
    pub(in crate::platform::macos) corner_radius: Option<FractionalLength<Logical>>,
}

impl WindowObservation {
    pub(in crate::platform::macos) fn is_manageable(&self) -> bool {
        self.metadata.title.is_some()
            && self.role.as_deref() == Some("AXWindow")
            && self.subrole.as_deref() == Some("AXStandardWindow")
            && self.is_root
            && self.position_settable
            && self.size_settable
            && self.main_settable
            && !self.minimized.unwrap_or(false)
    }
}

#[derive(Clone)]
pub(in crate::platform::macos) struct NativeWindowObservation {
    pub(in crate::platform::macos) cg_id: CGWindowID,
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) metadata: WindowMetadata,
    pub(in crate::platform::macos) valid: bool,
    pub(in crate::platform::macos) minimized: Option<bool>,
    pub(in crate::platform::macos) native_fullscreen: Option<bool>,
    pub(in crate::platform::macos) role: Option<String>,
    pub(in crate::platform::macos) subrole: Option<String>,
    pub(in crate::platform::macos) is_root: bool,
    pub(in crate::platform::macos) position_settable: bool,
    pub(in crate::platform::macos) size_settable: bool,
    pub(in crate::platform::macos) main_settable: bool,
    pub(in crate::platform::macos) rect: Option<PixelRect<Logical>>,
    pub(in crate::platform::macos) corner_radius: Option<FractionalLength<Logical>>,
}

pub(in crate::platform::macos) struct AppObservation {
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) listed: Vec<WindowObservation>,
    pub(in crate::platform::macos) requested: HashMap<WindowHandle, WindowObservation>,
    pub(in crate::platform::macos) requested_ids: HashSet<WindowHandle>,
    pub(in crate::platform::macos) read_started_at: Instant,
}

impl AppObservation {
    pub(super) fn new(
        pid: i32,
        listed: Vec<WindowObservation>,
        requested: HashMap<WindowHandle, WindowObservation>,
        requested_ids: HashSet<WindowHandle>,
        read_started_at: Instant,
    ) -> Self {
        Self {
            pid,
            listed,
            requested,
            requested_ids,
            read_started_at,
        }
    }
}

pub(in crate::platform::macos) struct SystemObservation {
    pub(in crate::platform::macos) terminated_pids: Vec<i32>,
    pub(in crate::platform::macos) hidden_pids: Vec<i32>,
    pub(in crate::platform::macos) apps: Vec<AppObservation>,
}

pub(in crate::platform::macos) struct NativeFullscreenObservation {
    pub(in crate::platform::macos) id: WindowHandle,
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) is_native_fullscreen: Option<bool>,
    pub(in crate::platform::macos) read_started_at: Instant,
    pub(in crate::platform::macos) position:
        Option<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)>,
    pub(in crate::platform::macos) size:
        Option<(FractionalLength<Logical>, FractionalLength<Logical>)>,
}

impl NativeFullscreenObservation {
    pub(super) fn new(
        id: WindowHandle,
        pid: i32,
        is_native_fullscreen: Option<bool>,
        read_started_at: Instant,
        position: Option<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)>,
        size: Option<(FractionalLength<Logical>, FractionalLength<Logical>)>,
    ) -> Self {
        Self {
            id,
            pid,
            is_native_fullscreen,
            read_started_at,
            position,
            size,
        }
    }
}

pub(in crate::platform::macos) struct NativeAppObservation {
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) listed: Vec<NativeWindowObservation>,
    pub(in crate::platform::macos) requested: HashMap<CGWindowID, NativeWindowObservation>,
    pub(in crate::platform::macos) requested_ids: Vec<CGWindowID>,
    pub(in crate::platform::macos) invalid: Vec<CGWindowID>,
}

#[derive(Debug, Clone)]
pub(in crate::platform::macos) struct WindowMetadata {
    pub(in crate::platform::macos) title: Option<String>,
    pub(in crate::platform::macos) app_name: Option<String>,
    pub(in crate::platform::macos) bundle_id: Option<String>,
}

impl std::fmt::Display for WindowMetadata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.app_name.as_deref().unwrap_or("Unknown"))?;
        if let Some(bid) = &self.bundle_id {
            write!(f, " ({bid})")?;
        }
        if let Some(t) = &self.title {
            write!(f, " - {t}")?;
        }
        Ok(())
    }
}

impl dome_core::WindowMetadata for WindowMetadata {
    fn app_name(&self) -> Option<String> {
        self.app_name.clone()
    }
    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
    fn bundle_id(&self) -> Option<String> {
        self.bundle_id.clone()
    }
    fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }
    fn clone_box(&self) -> Box<dyn dome_core::WindowMetadata> {
        Box::new(self.clone())
    }

    fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool {
        let app = self.app_name.as_deref();
        let bundle_id = self.bundle_id.as_deref();
        let title = self.title.as_deref();

        if let Some(p) = matcher.app.as_deref()
            && !app.is_some_and(|a| pattern_matches(p, a))
        {
            return false;
        }
        if let Some(p) = matcher.bundle_id.as_deref()
            && !bundle_id.is_some_and(|b| pattern_matches(p, b))
        {
            return false;
        }
        if let Some(p) = matcher.title.as_deref()
            && !title.is_some_and(|t| pattern_matches(p, t))
        {
            return false;
        }
        if app.is_none() && bundle_id.is_none() && title.is_none() {
            return false;
        }
        matcher.app.is_some() || matcher.bundle_id.is_some() || matcher.title.is_some()
    }

    fn to_window_matcher(&self) -> WindowMatcher {
        WindowMatcher {
            app: self.app_name.clone(),
            bundle_id: self.bundle_id.clone(),
            title: self.title.clone(),
            ..Default::default()
        }
    }
}

pub(in crate::platform::macos) struct NativeFocusedWindow {
    pub(in crate::platform::macos) cg_id: CGWindowID,
    pub(in crate::platform::macos) minimized: bool,
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) is_native_fullscreen: Option<bool>,
    pub(in crate::platform::macos) position:
        Option<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)>,
    pub(in crate::platform::macos) size:
        Option<(FractionalLength<Logical>, FractionalLength<Logical>)>,
}

#[derive(Clone, Copy)]
pub(in crate::platform::macos) struct MovementObservation {
    pub(in crate::platform::macos) id: WindowHandle,
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) rect: Option<PixelRect<Logical>>,
    pub(in crate::platform::macos) minimized: Option<bool>,
    pub(in crate::platform::macos) native_fullscreen: Option<bool>,
    pub(in crate::platform::macos) corner_radius: Option<FractionalLength<Logical>>,
    pub(in crate::platform::macos) read_started_at: Instant,
}
