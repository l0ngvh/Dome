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
    AXError, get_attribute, get_attributes, get_cg_window_id, is_attribute_settable,
    kAXCloseButtonAttribute, kAXEnhancedUserInterfaceAttribute, kAXFocusedWindowAttribute,
    kAXFrontmostAttribute, kAXFullScreenAttribute, kAXMainAttribute, kAXMinimizedAttribute,
    kAXParentAttribute, kAXPositionAttribute, kAXPressAction, kAXRoleAttribute, kAXSizeAttribute,
    kAXSubroleAttribute, kAXTitleAttribute, kAXWindowsAttribute, perform_action,
    set_attribute_value,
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
        let settable = is_attribute_settable(&self.element, &kAXEnhancedUserInterfaceAttribute());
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
                let cg_id = get_cg_window_id(&w).ok()?;
                Some(AXWindow::new(w, cg_id, self.clone()))
            })
            .collect();
        Ok(windows)
    }

    pub(super) fn new(pid: i32, app_name: Option<String>, bundle_id: Option<String>) -> Self {
        let element = unsafe { AXUIElement::new_application(pid) };
        let can_set_enhanced_ui =
            is_attribute_settable(&element, &kAXEnhancedUserInterfaceAttribute());
        Self {
            element,
            pid,
            app_name,
            bundle_id,
            can_set_enhanced_ui: AtomicBool::new(can_set_enhanced_ui),
        }
    }

    pub(super) fn with_animation_disabled<T>(&self, f: impl FnOnce() -> T) -> T {
        let can_set = self.can_set_enhanced_ui();
        if can_set
            && let Err(error) = self.set_enhanced_ui(false)
            && !enhanced_ui_is_unsupported(error)
        {
            tracing::warn!(%error, "Enhanced UI disable failed");
        }
        let result = f();
        if can_set
            && let Err(error) = self.set_enhanced_ui(true)
            && !enhanced_ui_is_unsupported(error)
        {
            tracing::warn!(%error, "Enhanced UI enable failed");
        }
        result
    }

    fn app_name(&self) -> Option<&str> {
        self.app_name.as_deref()
    }

    fn bundle_id(&self) -> Option<&str> {
        self.bundle_id.as_deref()
    }

    fn can_set_enhanced_ui(&self) -> bool {
        // The flag is a performance hint that no other memory access depends on.
        self.can_set_enhanced_ui.load(Ordering::Relaxed)
    }

    fn set_frontmost(&self) -> Result<(), AXError> {
        set_attribute_value(&self.element, &kAXFrontmostAttribute(), unsafe {
            kCFBooleanTrue.unwrap()
        })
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

pub(super) struct WindowAttributes {
    /// macOS reuses the CGWindowID of a deleted window, so a tracked ID alone does not prove that
    /// the window still exists.
    pub(super) valid: bool,
    pub(super) role: Option<String>,
    pub(super) subrole: Option<String>,
    pub(super) position: Option<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)>,
    pub(super) size: Option<(FractionalLength<Logical>, FractionalLength<Logical>)>,
    pub(super) minimized: Option<bool>,
    pub(super) native_fullscreen: Option<bool>,
    /// A sheet or child panel has a window as its parent rather than the application.
    pub(super) is_root: bool,
    pub(super) close_button: Option<Dimension<Logical>>,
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
        decode_native_fullscreen(get_attribute(&self.element, &kAXFullScreenAttribute()))
    }

    pub(super) fn get_position(
        &self,
    ) -> Result<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)> {
        decode_position(get_attribute(&self.element, &kAXPositionAttribute()))
    }

    pub(super) fn read_minimized(&self) -> Result<bool> {
        decode_minimized(get_attribute(&self.element, &kAXMinimizedAttribute()))
    }

    pub(super) fn read_attributes(&self) -> WindowAttributes {
        // The target application's main thread answers each Accessibility request and checks
        // Dome's permission every time.
        let attributes = get_attributes(
            &self.element,
            &[
                kAXRoleAttribute(),
                kAXSubroleAttribute(),
                kAXPositionAttribute(),
                kAXSizeAttribute(),
                kAXMinimizedAttribute(),
                kAXFullScreenAttribute(),
                kAXParentAttribute(),
                kAXCloseButtonAttribute(),
            ],
        );
        let [
            role,
            subrole,
            position,
            size,
            minimized,
            fullscreen,
            parent,
            close_button,
        ] = attributes.unwrap_or_else(|error| std::array::from_fn(|_| Err(error)));
        let minimized = decode_minimized(minimized).inspect_err(|error| {
            if !matches!(
                error.downcast_ref::<AXError>(),
                Some(
                    AXError::InvalidUIElement
                        | AXError::Other(objc2_application_services::AXError::NoValue)
                )
            ) {
                tracing::warn!(window_handle = %dome_core::WindowHandle::new(self.cg_id as isize), %error, "Native minimization read failed");
            }
        });
        WindowAttributes {
            valid: !matches!(role, Err(AXError::InvalidUIElement)) || is_screen_locked(),
            role: decode_string(role),
            subrole: decode_string(subrole),
            position: decode_position(position).ok(),
            size: decode_size(size).ok(),
            minimized: minimized.ok(),
            native_fullscreen: decode_native_fullscreen(fullscreen),
            is_root: match parent {
                Err(_) => true,
                Ok(parent) => CFEqual(Some(&*parent), Some(self.app.element())),
            },
            close_button: close_button_frame(close_button),
        }
    }

    /// Expects enhanced UI to be off for the whole application while it runs.
    pub(super) fn set_frame(&self, rect: PixelRect<Logical>) -> Result<()> {
        let dim = rect.to_dimension();
        self.set_position(dim.x, dim.y)
            .and_then(|()| self.set_size(dim.width, dim.height))
            .context("set_frame")
    }

    pub(super) fn focus(&self) -> Result<()> {
        self.app.set_frontmost().context("set_frontmost")?;
        set_attribute_value(&self.element, &kAXMainAttribute(), unsafe {
            kCFBooleanTrue.unwrap()
        })
        .context("set_main")?;
        Ok(())
    }

    pub(super) fn hide_at(
        &self,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        self.app
            .with_animation_disabled(|| self.set_position(x, y))
            .context("hide_at")
    }

    pub(super) fn minimize(&self) -> Result<()> {
        set_attribute_value(&self.element, &kAXMinimizedAttribute(), unsafe {
            kCFBooleanTrue.unwrap()
        })
        .context("minimize")
    }

    pub(super) fn unminimize(&self) -> Result<()> {
        set_attribute_value(&self.element, &kAXMinimizedAttribute(), unsafe {
            kCFBooleanFalse.unwrap()
        })
        .context("unminimize")
    }

    pub(super) fn close(&self) -> Result<()> {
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
                    tracing::debug!(error = %e, "Native close button unavailable");
                } else {
                    tracing::warn!(error = %e, "Native close button read failed");
                }
                return Ok(());
            }
        };
        perform_action(&button, &kAXPressAction()).context("press_close_button")
    }

    pub(super) fn get_size(
        &self,
    ) -> Result<(FractionalLength<Logical>, FractionalLength<Logical>)> {
        decode_size(get_attribute(&self.element, &kAXSizeAttribute()))
    }

    pub(super) fn is_position_settable(&self) -> bool {
        is_attribute_settable(&self.element, &kAXPositionAttribute())
    }

    pub(super) fn is_size_settable(&self) -> bool {
        is_attribute_settable(&self.element, &kAXSizeAttribute())
    }

    pub(super) fn is_main_settable(&self) -> bool {
        is_attribute_settable(&self.element, &kAXMainAttribute())
    }

    /// Expects enhanced UI to be off for the whole application while it runs.
    pub(super) fn set_position(
        &self,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        let pos_ptr: *mut CGPoint = &mut CGPoint::new(x.value(), y.value());
        let pos_ptr = NonNull::new(pos_ptr.cast()).unwrap();
        let pos_ptr = unsafe { AXValue::new(AXValueType::CGPoint, pos_ptr) }.unwrap();
        let result = set_attribute_value(&self.element, &kAXPositionAttribute(), &pos_ptr);
        result.with_context(|| format!("set_position x={} y={}", x.value(), y.value()))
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

    fn set_size(
        &self,
        width: FractionalLength<Logical>,
        height: FractionalLength<Logical>,
    ) -> Result<()> {
        let size_ptr: *mut CGSize = &mut CGSize::new(width.value(), height.value());
        let size = NonNull::new(size_ptr.cast()).unwrap();
        let size = unsafe { AXValue::new(AXValueType::CGSize, size) }.unwrap();
        let result = set_attribute_value(&self.element, &kAXSizeAttribute(), &size);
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
}

type AttributeRead = Result<CFRetained<CFType>, AXError>;

fn decode_string(value: AttributeRead) -> Option<String> {
    Some(value.ok()?.downcast_ref::<CFString>()?.to_string())
}

fn decode_minimized(value: AttributeRead) -> Result<bool> {
    let value = value?;
    let minimized = value
        .downcast_ref::<CFBoolean>()
        .context("AXMinimized is not a boolean")?;
    Ok(minimized.as_bool())
}

fn decode_native_fullscreen(value: AttributeRead) -> Option<bool> {
    match value {
        Ok(value) => value
            .downcast_ref::<CFBoolean>()
            .map(|value| value.as_bool()),
        Err(AXError::Other(objc2_application_services::AXError::AttributeUnsupported)) => {
            Some(false)
        }
        Err(_) => None,
    }
}

fn decode_position(
    value: AttributeRead,
) -> Result<(FractionalCoordinate<Logical>, FractionalCoordinate<Logical>)> {
    let value = value?;
    let mut cg_pos = CGPoint::new(0.0, 0.0);
    let ptr = NonNull::new((&mut cg_pos as *mut CGPoint).cast()).unwrap();
    let is_point = value
        .downcast_ref::<AXValue>()
        .is_some_and(|value| unsafe { value.value(AXValueType::CGPoint, ptr) });
    anyhow::ensure!(is_point, "AXValue is not a CGPoint");
    anyhow::ensure!(
        cg_pos.x.is_finite() && cg_pos.y.is_finite(),
        "invalid accessibility window position"
    );
    Ok((
        FractionalCoordinate::new(cg_pos.x),
        FractionalCoordinate::new(cg_pos.y),
    ))
}

fn decode_size(
    value: AttributeRead,
) -> Result<(FractionalLength<Logical>, FractionalLength<Logical>)> {
    let value = value?;
    let mut cg_size = CGSize::new(0.0, 0.0);
    let ptr = NonNull::new((&mut cg_size as *mut CGSize).cast()).unwrap();
    let is_size = value
        .downcast_ref::<AXValue>()
        .is_some_and(|value| unsafe { value.value(AXValueType::CGSize, ptr) });
    anyhow::ensure!(is_size, "AXValue is not a CGSize");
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

fn close_button_frame(value: AttributeRead) -> Option<Dimension<Logical>> {
    let button = value.ok()?.downcast::<AXUIElement>().ok()?;
    let [position, size] =
        get_attributes(&button, &[kAXPositionAttribute(), kAXSizeAttribute()]).ok()?;
    let (x, y) = decode_position(position).ok()?;
    let (width, height) = decode_size(size).ok()?;
    Some(Dimension::new(x, y, width, height))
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

    // The session dictionary holds this key only while the screen is locked.
    let locked_key = CFString::from_static_str("CGSSessionScreenIsLocked");
    if dict.contains_key(&locked_key) {
        return true;
    }

    // This key is false while the display is off or asleep.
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
