use dome_core::FractionalCoordinate;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use std::ptr::NonNull;

use objc2_application_services::{AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFEqual, CFRetained, CFString, CFType, CGPoint, CGSize,
    kCFBooleanFalse, kCFBooleanTrue,
};
use objc2_core_graphics::{CGSessionCopyCurrentDictionary, CGWindowID};

use super::native::{
    AXError, get_attribute, get_cg_window_id, is_attribute_settable, kAXCloseButtonAttribute,
    kAXEnhancedUserInterfaceAttribute, kAXFocusedWindowAttribute, kAXFrontmostAttribute,
    kAXFullScreenAttribute, kAXMainAttribute, kAXMinimizedAttribute, kAXParentAttribute,
    kAXPositionAttribute, kAXPressAction, kAXRoleAttribute, kAXSizeAttribute, kAXSubroleAttribute,
    kAXTitleAttribute, kAXWindowsAttribute, perform_action, set_attribute_value,
};
use dome_core::{Dimension, FractionalLength, Logical, PixelRect};

pub(super) struct AXApp {
    element: CFRetained<AXUIElement>,
    pid: i32,
    app_name: Option<String>,
    bundle_id: Option<String>,
    /// Whether `kAXEnhancedUserInterfaceAttribute` is settable on this app.
    can_set_enhanced_ui: AtomicBool,
}

// Safety: AXUIElement operations are IPC calls to the accessibility server,
// safe to use from any thread for manipulating other applications' windows.
unsafe impl Send for AXApp {}
unsafe impl Sync for AXApp {}

impl AXApp {
    pub(super) fn pid(&self) -> i32 {
        self.pid
    }

    pub(super) fn element(&self) -> &AXUIElement {
        &self.element
    }

    pub(super) fn refresh_enhanced_ui(&self) {
        let settable = is_attribute_settable(&self.element, &kAXEnhancedUserInterfaceAttribute())
            .unwrap_or(false);
        self.can_set_enhanced_ui.store(settable, Ordering::Relaxed);
    }

    pub(super) fn focused_window(self: Arc<Self>) -> Result<AXWindow, AXError> {
        let focused = get_attribute::<AXUIElement>(&self.element, &kAXFocusedWindowAttribute())?;
        let cg_id = get_cg_window_id(&focused)?;
        Ok(AXWindow::new(focused, cg_id, self))
    }

    pub(super) fn windows(self: Arc<Self>) -> Result<Vec<AXWindow>, AXError> {
        let windows = get_attribute::<CFArray<AXUIElement>>(&self.element, &kAXWindowsAttribute())?;
        let windows = windows
            .into_iter()
            .filter_map(|w| {
                let cg_id = match get_cg_window_id(&w) {
                    Ok(cg_id) => cg_id,
                    Err(error) => {
                        tracing::debug!(process_id = self.pid(), operation = "get_cg_window_id", %error, reason = "native_identity_unavailable", "Accessibility inventory element rejected");
                        return None;
                    }
                };
                Some(AXWindow::new(w, cg_id, self.clone()))
            })
            .collect();
        Ok(windows)
    }

    pub(super) fn new(pid: i32, app_name: Option<String>, bundle_id: Option<String>) -> Self {
        let element = unsafe { AXUIElement::new_application(pid) };
        let can_set_enhanced_ui =
            is_attribute_settable(&element, &kAXEnhancedUserInterfaceAttribute()).unwrap_or(false);
        Self {
            element,
            pid,
            app_name,
            bundle_id,
            can_set_enhanced_ui: AtomicBool::new(can_set_enhanced_ui),
        }
    }

    fn app_name(&self) -> Option<&str> {
        self.app_name.as_deref()
    }

    fn bundle_id(&self) -> Option<&str> {
        self.bundle_id.as_deref()
    }

    /// Whether `kAXEnhancedUserInterfaceAttribute` is settable on this app.
    /// Uses a cached value. `Relaxed` ordering is fine since this is a
    /// performance hint, not a synchronization primitive.
    fn can_set_enhanced_ui(&self) -> bool {
        self.can_set_enhanced_ui.load(Ordering::Relaxed)
    }

    fn set_frontmost(&self) -> Result<(), AXError> {
        set_attribute_value(&self.element, &kAXFrontmostAttribute(), unsafe {
            kCFBooleanTrue.unwrap()
        })
    }

    fn read_root_window(&self, window_element: &AXUIElement) -> Option<bool> {
        match get_attribute::<AXUIElement>(window_element, &kAXParentAttribute()) {
            Err(AXError::Other(
                objc2_application_services::AXError::NoValue
                | objc2_application_services::AXError::AttributeUnsupported,
            )) => Some(true),
            Err(_) => None,
            Ok(parent) => Some(CFEqual(Some(&*parent), Some(&*self.element))),
        }
    }

    fn set_enhanced_ui(&self, enabled: bool) -> Result<(), AXError> {
        let value = if enabled {
            unsafe { kCFBooleanTrue.unwrap() }
        } else {
            unsafe { kCFBooleanFalse.unwrap() }
        };
        set_attribute_value(&self.element, &kAXEnhancedUserInterfaceAttribute(), value)
    }
}

impl std::fmt::Display for AXApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}] {}",
            self.pid,
            self.app_name.as_deref().unwrap_or("Unknown")
        )?;
        if let Some(bundle_id) = &self.bundle_id {
            write!(f, " ({bundle_id})")?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct AXWindow {
    element: CFRetained<AXUIElement>,
    app: Arc<AXApp>,
    cg_id: CGWindowID,
    title: Option<String>,
    pub(super) placement_rectangle: Option<dome_core::PixelRect<dome_core::Logical>>,
}

// Safety: AXUIElement operations are IPC calls to the accessibility server,
// safe to use from any thread for manipulating other applications' windows.
unsafe impl Send for AXWindow {}
unsafe impl Sync for AXWindow {}

impl std::fmt::Display for AXWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}:{}] {}",
            self.app.pid(),
            self.cg_id,
            self.app.app_name().unwrap_or("Unknown")
        )?;
        if let Some(bundle_id) = self.app.bundle_id() {
            write!(f, " ({bundle_id})")?;
        }
        if let Some(title) = &self.title {
            write!(f, " - {title}")?;
        }
        Ok(())
    }
}

impl AXWindow {
    pub(super) fn cg_id(&self) -> CGWindowID {
        self.cg_id
    }

    pub(super) fn pid(&self) -> i32 {
        self.app.pid()
    }

    pub(super) fn app_name(&self) -> Option<&str> {
        self.app.app_name()
    }

    pub(super) fn bundle_id(&self) -> Option<&str> {
        self.app.bundle_id()
    }

    pub(super) fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub(super) fn read_native_fullscreen(&self) -> Option<bool> {
        read_native_fullscreen(&self.element)
    }

    pub(super) fn get_position(
        &self,
    ) -> Result<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)> {
        get_position(&self.element)
    }

    /// As we're tracking windows with CGWindowID, we have to check whether a window is still valid
    /// as macOS can reuse CGWindowID of deleted windows.
    pub(super) fn is_valid(&self) -> bool {
        if is_screen_locked() {
            return true;
        }
        let is_deleted = matches!(
            get_attribute::<CFString>(&self.element, &kAXRoleAttribute()),
            Err(AXError::InvalidUIElement)
        );
        if is_deleted {
            tracing::trace!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), valid = false, "Accessibility window element is deleted");
            return false;
        }
        true
    }

    pub(super) fn read_minimized_outcome(
        &self,
    ) -> crate::platform::macos::window_server::AttributeOutcome<bool> {
        match get_attribute::<CFBoolean>(&self.element, &kAXMinimizedAttribute()) {
            Ok(value) => {
                crate::platform::macos::window_server::AttributeOutcome::Value(value.as_bool())
            }
            Err(AXError::Other(
                objc2_application_services::AXError::NoValue
                | objc2_application_services::AXError::AttributeUnsupported,
            )) => crate::platform::macos::window_server::AttributeOutcome::ReportedAbsent,
            Err(_) => crate::platform::macos::window_server::AttributeOutcome::MessagingFailure,
        }
    }

    #[tracing::instrument(level = "trace", skip(self), fields(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "set_frame"))]
    pub(super) fn set_frame(&self, rect: PixelRect<Logical>) -> Result<()> {
        let dim = rect.to_dimension();
        self.with_animation_disabled(|| {
            self.set_position(dim.x, dim.y)?;
            self.set_size(dim.width, dim.height)
        })
        .context("set_frame")
    }

    pub(super) fn focus(&self) -> Result<()> {
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "focus", "Requesting frontmost application and main window");
        self.app.set_frontmost().context("set_frontmost")?;
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "set_frontmost", result = "native_call_returned", "Native application activation setter returned");
        set_attribute_value(&self.element, &kAXMainAttribute(), unsafe {
            kCFBooleanTrue.unwrap()
        })
        .context("set_main")?;
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "set_main", result = "native_call_returned", "Native main window setter returned");
        Ok(())
    }

    /// Hide the window by moving it offscreen.
    pub(super) fn hide_at(
        &self,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "hide_at", parking_x = x.value(), parking_y = y.value(), "Requesting offscreen position");
        self.with_animation_disabled(|| self.set_position(x, y))
            .context("hide_at")
    }

    pub(super) fn minimize(&self) -> Result<()> {
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "minimize", "Requesting native minimization");
        set_attribute_value(&self.element, &kAXMinimizedAttribute(), unsafe {
            kCFBooleanTrue.unwrap()
        })
        .context("minimize")
    }

    pub(super) fn unminimize(&self) -> Result<()> {
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "unminimize", "Requesting native restoration");
        set_attribute_value(&self.element, &kAXMinimizedAttribute(), unsafe {
            kCFBooleanFalse.unwrap()
        })
        .context("unminimize")
    }

    pub(super) fn close(&self) -> Result<()> {
        tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "close", "Requesting native close button press");
        let button = match get_attribute::<AXUIElement>(&self.element, &kAXCloseButtonAttribute()) {
            Ok(b) => b,
            Err(e) => {
                if matches!(
                    e,
                    AXError::InvalidUIElement
                        | AXError::Other(
                            objc2_application_services::AXError::AttributeUnsupported
                                | objc2_application_services::AXError::NoValue
                        )
                ) {
                    tracing::debug!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "close", error = %e, result = "no_action", "Native close button unavailable");
                } else {
                    tracing::warn!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "close", error = %e, result = "no_action", "Native close button read failed");
                }
                return Ok(());
            }
        };
        perform_action(&button, &kAXPressAction()).context("press_close_button")
    }

    pub(super) fn get_size(
        &self,
    ) -> Result<(FractionalLength<Logical>, FractionalLength<Logical>)> {
        get_size(&self.element)
    }

    pub(super) fn read_role(
        &self,
    ) -> crate::platform::macos::window_server::AttributeOutcome<String> {
        read_string_outcome(&self.element, &kAXRoleAttribute())
    }

    pub(super) fn read_subrole(
        &self,
    ) -> crate::platform::macos::window_server::AttributeOutcome<String> {
        read_string_outcome(&self.element, &kAXSubroleAttribute())
    }

    pub(super) fn read_root_window(&self) -> Option<bool> {
        self.app.read_root_window(&self.element)
    }

    pub(super) fn read_position_settable(&self) -> Option<bool> {
        is_attribute_settable(&self.element, &kAXPositionAttribute()).ok()
    }

    pub(super) fn read_size_settable(&self) -> Option<bool> {
        is_attribute_settable(&self.element, &kAXSizeAttribute()).ok()
    }

    pub(super) fn read_main_settable(&self) -> Option<bool> {
        is_attribute_settable(&self.element, &kAXMainAttribute()).ok()
    }

    fn new(element: CFRetained<AXUIElement>, cg_id: CGWindowID, app: Arc<AXApp>) -> Self {
        let title = get_attribute::<CFString>(&element, &kAXTitleAttribute())
            .map(|t| t.to_string())
            .ok();

        Self {
            element,
            app,
            cg_id,
            title,
            placement_rectangle: None,
        }
    }

    fn with_animation_disabled<F>(&self, f: F) -> Result<()>
    where
        F: FnOnce() -> Result<()>,
    {
        let can_set = self.app.can_set_enhanced_ui();
        if can_set && let Err(error) = self.app.set_enhanced_ui(false) {
            self.report_enhanced_ui_failure("disable_enhanced_ui", error);
        }
        let result = f();
        if can_set && let Err(error) = self.app.set_enhanced_ui(true) {
            self.report_enhanced_ui_failure("enable_enhanced_ui", error);
        }
        result
    }

    fn report_enhanced_ui_failure(&self, operation: &str, error: AXError) {
        if enhanced_ui_is_unsupported(error) {
            return;
        }
        tracing::warn!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation, %error, "Enhanced UI setter failed");
    }

    fn set_position(
        &self,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        let pos_ptr: *mut CGPoint = &mut CGPoint::new(x.value(), y.value());
        let pos_ptr = NonNull::new(pos_ptr.cast()).unwrap();
        let pos_ptr = unsafe { AXValue::new(AXValueType::CGPoint, pos_ptr) }.unwrap();
        let result = set_attribute_value(&self.element, &kAXPositionAttribute(), &pos_ptr);
        if result.is_ok() {
            tracing::trace!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "set_position", x = x.value(), y = y.value(), result = "native_call_returned", "Native position setter returned");
        }
        result.with_context(|| format!("set_position x={} y={}", x.value(), y.value()))
    }

    fn set_size(
        &self,
        width: FractionalLength<Logical>,
        height: FractionalLength<Logical>,
    ) -> Result<()> {
        let size_ptr: *mut CGSize = &mut CGSize::new(width.value(), height.value());
        let size = NonNull::new(size_ptr.cast()).unwrap();
        let size = unsafe { AXValue::new(AXValueType::CGSize, size) }.unwrap();
        let result = set_attribute_value(&self.element, &kAXSizeAttribute(), &size);
        if result.is_ok() {
            tracing::trace!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), process_id = self.pid(), operation = "set_size", width = width.value(), height = height.value(), result = "native_call_returned", "Native size setter returned");
        }
        result
            .with_context(|| format!("set_size width={} height={}", width.value(), height.value()))
    }
}

impl AXWindow {
    pub(super) fn read_title(&self) -> Option<String> {
        get_attribute::<CFString>(&self.element, &kAXTitleAttribute())
            .map(|t| t.to_string())
            .ok()
    }
    pub(super) fn read_close_button_frame(&self) -> Option<Dimension<Logical>> {
        read_close_button_frame(&self.element)
    }
}

fn read_string_outcome(
    element: &AXUIElement,
    attribute: &CFString,
) -> crate::platform::macos::window_server::AttributeOutcome<String> {
    match get_attribute::<CFString>(element, attribute) {
        Ok(value) => {
            crate::platform::macos::window_server::AttributeOutcome::Value(value.to_string())
        }
        Err(AXError::Other(
            objc2_application_services::AXError::NoValue
            | objc2_application_services::AXError::AttributeUnsupported,
        )) => crate::platform::macos::window_server::AttributeOutcome::ReportedAbsent,
        Err(_) => crate::platform::macos::window_server::AttributeOutcome::MessagingFailure,
    }
}

fn read_native_fullscreen(element: &AXUIElement) -> Option<bool> {
    match get_attribute::<CFBoolean>(element, &kAXFullScreenAttribute()) {
        Ok(value) => Some(value.as_bool()),
        Err(AXError::Other(objc2_application_services::AXError::AttributeUnsupported)) => {
            Some(false)
        }
        Err(_) => None,
    }
}

fn get_position(
    element: &AXUIElement,
) -> Result<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)> {
    let pos = get_attribute::<AXValue>(element, &kAXPositionAttribute())?;
    let mut cg_pos = CGPoint::new(0.0, 0.0);
    let ptr = NonNull::new((&mut cg_pos as *mut CGPoint).cast()).unwrap();
    if !unsafe { pos.value(AXValueType::CGPoint, ptr) } {
        anyhow::bail!("AXValue is not a CGPoint");
    }
    anyhow::ensure!(
        cg_pos.x.is_finite() && cg_pos.y.is_finite(),
        "invalid accessibility window position"
    );
    Ok((
        FractionalCoordinate::new(cg_pos.x),
        FractionalCoordinate::new(cg_pos.y),
    ))
}

fn get_size(
    element: &AXUIElement,
) -> Result<(FractionalLength<Logical>, FractionalLength<Logical>)> {
    let size = get_attribute::<AXValue>(element, &kAXSizeAttribute())?;
    let mut cg_size = CGSize::new(0.0, 0.0);
    let ptr = NonNull::new((&mut cg_size as *mut CGSize).cast()).unwrap();
    if !unsafe { size.value(AXValueType::CGSize, ptr) } {
        anyhow::bail!("AXValue is not a CGSize");
    }
    anyhow::ensure!(
        cg_size.width.is_finite()
            && cg_size.height.is_finite()
            && cg_size.width >= 0.0
            && cg_size.height >= 0.0,
        "invalid accessibility window size"
    );
    Ok((
        FractionalLength::new(cg_size.width),
        FractionalLength::new(cg_size.height),
    ))
}

fn read_close_button_frame(element: &AXUIElement) -> Option<Dimension<Logical>> {
    let button = get_attribute::<AXUIElement>(element, &kAXCloseButtonAttribute()).ok()?;
    let position = get_attribute::<AXValue>(&button, &kAXPositionAttribute()).ok()?;
    let size = get_attribute::<AXValue>(&button, &kAXSizeAttribute()).ok()?;
    let mut origin = CGPoint::new(0.0, 0.0);
    let mut extent = CGSize::new(0.0, 0.0);
    let has_origin =
        unsafe { position.value(AXValueType::CGPoint, NonNull::from(&mut origin).cast()) };
    let has_extent = unsafe { size.value(AXValueType::CGSize, NonNull::from(&mut extent).cast()) };
    (has_origin
        && has_extent
        && origin.x.is_finite()
        && origin.y.is_finite()
        && extent.width.is_finite()
        && extent.height.is_finite()
        && extent.width >= 0.0
        && extent.height >= 0.0)
        .then(|| {
            Dimension::new(
                FractionalCoordinate::new(origin.x),
                FractionalCoordinate::new(origin.y),
                FractionalLength::new(extent.width),
                FractionalLength::new(extent.height),
            )
        })
}

fn enhanced_ui_is_unsupported(error: AXError) -> bool {
    matches!(
        error,
        AXError::Other(
            objc2_application_services::AXError::AttributeUnsupported
                | objc2_application_services::AXError::NotImplemented
        )
    )
}

fn is_screen_locked() -> bool {
    let Some(dict) = CGSessionCopyCurrentDictionary() else {
        return false;
    };
    let dict: &CFDictionary<CFString, CFType> = unsafe { dict.cast_unchecked() };

    // CGSSessionScreenIsLocked is present when screen is locked
    let locked_key = CFString::from_static_str("CGSSessionScreenIsLocked");
    if dict.contains_key(&locked_key) {
        return true;
    }

    // kCGSSessionOnConsoleKey is false when screen is off/sleeping
    let on_console_key = CFString::from_static_str("kCGSSessionOnConsoleKey");
    if let Some(value) = dict.get(&on_console_key)
        && let Some(b) = value.downcast_ref::<CFBoolean>()
    {
        return !b.as_bool();
    }

    false
}

#[cfg(test)]
mod logging_tests {
    use super::{AXError, enhanced_ui_is_unsupported};
    use objc2_application_services::AXError as NativeError;

    #[test]
    fn optional_enhanced_ui_absence_does_not_hide_operational_failures() {
        for error in [
            NativeError::AttributeUnsupported,
            NativeError::NotImplemented,
        ] {
            assert!(enhanced_ui_is_unsupported(error.into()));
        }
        for error in [
            NativeError::CannotComplete,
            NativeError::APIDisabled,
            NativeError::Failure,
        ] {
            assert!(!enhanced_ui_is_unsupported(error.into()));
        }
        assert!(!enhanced_ui_is_unsupported(AXError::InvalidUIElement));
    }
}
