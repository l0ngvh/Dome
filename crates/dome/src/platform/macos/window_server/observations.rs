use dome_core::{FractionalCoordinate, WindowMatcher, pattern_matches};
use dome_core::{FractionalLength, Logical, PixelRect, WindowHandle};
use objc2_core_graphics::CGWindowID;
use std::collections::{HashMap, HashSet};
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::platform::macos) enum AttributeOutcome<T> {
    Value(T),
    ReportedAbsent,
    MessagingFailure,
}

impl<T> AttributeOutcome<T> {
    pub(super) fn as_value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::ReportedAbsent | Self::MessagingFailure => None,
        }
    }

    pub(super) fn unwrap_or(self, fallback: T) -> T {
        self.value_or(fallback)
    }

    pub(super) fn into_attribute_value(self) -> Option<dome_core::AttributeValue<T>> {
        match self {
            Self::Value(value) => Some(dome_core::AttributeValue::Value(value)),
            Self::ReportedAbsent => Some(dome_core::AttributeValue::Absent),
            Self::MessagingFailure => None,
        }
    }

    fn value_or(self, fallback: T) -> T {
        match self {
            Self::Value(value) => value,
            Self::ReportedAbsent | Self::MessagingFailure => fallback,
        }
    }

    fn is_conclusive(&self) -> bool {
        !matches!(self, Self::MessagingFailure)
    }
}

#[derive(Clone)]
pub(in crate::platform::macos) struct TrackObservation {
    pub(super) id: WindowHandle,
    pub(super) pid: i32,
    pub(super) first_sight_border_box: Option<PixelRect<Logical>>,
    pub(super) title: Option<String>,
}

#[derive(Clone)]
pub(in crate::platform::macos) struct WindowObservation {
    pub(super) id: WindowHandle,
    pub(super) pid: i32,
    pub(super) metadata: WindowMetadata,
    pub(super) valid: bool,
    pub(super) minimized: AttributeOutcome<bool>,
    pub(super) native_fullscreen: Option<bool>,
    pub(super) role: AttributeOutcome<String>,
    pub(super) subrole: AttributeOutcome<String>,
    pub(super) is_root: Option<bool>,
    pub(super) position_settable: Option<bool>,
    pub(super) size_settable: Option<bool>,
    pub(super) main_settable: Option<bool>,
    pub(super) rect: Option<PixelRect<Logical>>,
    pub(super) corner_radius: Option<FractionalLength<Logical>>,
}

impl WindowObservation {
    pub(super) fn attributes_ready(&self) -> bool {
        self.role.is_conclusive() && self.subrole.is_conclusive()
    }
}

#[derive(Clone)]
pub(in crate::platform::macos) struct NativeWindowObservation {
    pub(in crate::platform::macos) cg_id: CGWindowID,
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) metadata: WindowMetadata,
    pub(in crate::platform::macos) valid: bool,
    pub(in crate::platform::macos) minimized: AttributeOutcome<bool>,
    pub(in crate::platform::macos) native_fullscreen: Option<bool>,
    pub(in crate::platform::macos) role: AttributeOutcome<String>,
    pub(in crate::platform::macos) subrole: AttributeOutcome<String>,
    pub(in crate::platform::macos) is_root: Option<bool>,
    pub(in crate::platform::macos) position_settable: Option<bool>,
    pub(in crate::platform::macos) size_settable: Option<bool>,
    pub(in crate::platform::macos) main_settable: Option<bool>,
    pub(in crate::platform::macos) rect: Option<PixelRect<Logical>>,
    pub(in crate::platform::macos) corner_radius: Option<FractionalLength<Logical>>,
}

pub(in crate::platform::macos) struct AppObservation {
    pub(super) pid: i32,
    pub(super) listed: Vec<WindowObservation>,
    pub(super) requested: HashMap<WindowHandle, WindowObservation>,
    pub(super) requested_ids: HashSet<WindowHandle>,
    pub(super) read_started_at: Instant,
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
    pub(super) terminated_pids: Vec<i32>,
    pub(super) hidden_pids: Vec<i32>,
    pub(super) apps: Vec<AppObservation>,
}

pub(in crate::platform::macos) struct NativeFullscreenObservation {
    pub(super) id: WindowHandle,
    pub(super) pid: i32,
    pub(super) is_native_fullscreen: Option<bool>,
    pub(super) read_started_at: Instant,
    pub(super) position: Option<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)>,
    pub(super) size: Option<(FractionalLength<Logical>, FractionalLength<Logical>)>,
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
    pub(in crate::platform::macos) role: Option<dome_core::AttributeValue<String>>,
    pub(in crate::platform::macos) subrole: Option<dome_core::AttributeValue<String>>,
    pub(in crate::platform::macos) position_settable: Option<bool>,
    pub(in crate::platform::macos) size_settable: Option<bool>,
    pub(in crate::platform::macos) main_settable: Option<bool>,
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

    fn hook_fields(&self) -> dome_core::WindowHookFields {
        dome_core::WindowHookFields {
            title: self.title.clone(),
            application: self.app_name.clone(),
            platform: Some(dome_core::WindowHookPlatformFields::Macos {
                bundle_id: self.bundle_id.clone(),
                role: self
                    .role
                    .clone()
                    .unwrap_or(dome_core::AttributeValue::Absent),
                subrole: self
                    .subrole
                    .clone()
                    .unwrap_or(dome_core::AttributeValue::Absent),
                position_settable: self.position_settable,
                size_settable: self.size_settable,
                main_settable: self.main_settable,
            }),
        }
    }

    fn set_macos_role(
        &mut self,
        role: dome_core::AttributeValue<String>,
        subrole: dome_core::AttributeValue<String>,
    ) -> bool {
        if self.role.as_ref() == Some(&role) && self.subrole.as_ref() == Some(&subrole) {
            return false;
        }
        self.role = Some(role);
        self.subrole = Some(subrole);
        true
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
    pub(in crate::platform::macos) minimized: AttributeOutcome<bool>,
    pub(in crate::platform::macos) pid: i32,
    pub(in crate::platform::macos) valid: bool,
    pub(in crate::platform::macos) title: Option<String>,
    pub(in crate::platform::macos) is_native_fullscreen: Option<bool>,
    pub(in crate::platform::macos) position:
        Option<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)>,
    pub(in crate::platform::macos) size:
        Option<(FractionalLength<Logical>, FractionalLength<Logical>)>,
}

#[derive(Clone, Copy)]
pub(in crate::platform::macos) struct MovementObservation {
    pub(super) id: WindowHandle,
    pub(super) pid: i32,
    pub(super) rect: Option<PixelRect<Logical>>,
    pub(super) minimized: Option<bool>,
    pub(super) native_fullscreen: Option<bool>,
    pub(super) corner_radius: Option<FractionalLength<Logical>>,
    pub(super) read_started_at: Instant,
}
