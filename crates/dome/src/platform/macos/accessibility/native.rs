use std::fmt;
use std::ptr::NonNull;

use objc2_application_services::{
    AXCopyMultipleAttributeOptions, AXObserver, AXObserverCallback, AXUIElement, AXValue,
    AXValueType,
};
use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};
use objc2_core_graphics::CGWindowID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AXError {
    InvalidUIElement,
    NullCgWindowHandle,
    Other(RawAXError),
}

#[allow(non_snake_case)]
pub(super) fn kAXPressAction() -> CFRetained<CFString> {
    CFString::from_static_str("AXPress")
}

#[allow(non_snake_case)]
pub(super) fn kAXSizeAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXSize")
}

#[allow(non_snake_case)]
pub(super) fn kAXMainAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXMain")
}

#[allow(non_snake_case)]
pub(super) fn kAXRoleAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXRole")
}

#[allow(non_snake_case)]
pub(super) fn kAXTitleAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXTitle")
}

#[allow(non_snake_case)]
pub(super) fn kAXParentAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXParent")
}

#[allow(non_snake_case)]
pub(super) fn kAXMovedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXMoved")
}

#[allow(non_snake_case)]
pub(super) fn kAXWindowsAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXWindows")
}

#[allow(non_snake_case)]
pub(super) fn kAXSubroleAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXSubrole")
}

#[allow(non_snake_case)]
pub(super) fn kAXPositionAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXPosition")
}

#[allow(non_snake_case)]
pub(super) fn kAXResizedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXResized")
}

#[allow(non_snake_case)]
pub(super) fn kAXMinimizedAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXMinimized")
}

#[allow(non_snake_case)]
pub(super) fn kAXFrontmostAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXFrontmost")
}

#[allow(non_snake_case)]
pub(super) fn kAXFullScreenAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXFullScreen")
}

#[allow(non_snake_case)]
pub(super) fn kAXCloseButtonAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXCloseButton")
}

#[allow(non_snake_case)]
pub(super) fn kAXFocusedWindowAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXFocusedWindow")
}

#[allow(non_snake_case)]
pub(super) fn kAXTitleChangedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXTitleChanged")
}

#[allow(non_snake_case)]
pub(super) fn kAXWindowCreatedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXWindowCreated")
}

#[allow(non_snake_case)]
pub(super) fn kAXApplicationShownNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXApplicationShown")
}

#[allow(non_snake_case)]
pub(super) fn kAXApplicationHiddenNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXApplicationHidden")
}

#[allow(non_snake_case)]
pub(super) fn kAXWindowMiniaturizedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXWindowMiniaturized")
}

#[allow(non_snake_case)]
pub(super) fn kAXUIElementDestroyedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXUIElementDestroyed")
}

#[allow(non_snake_case)]
pub(super) fn kAXEnhancedUserInterfaceAttribute() -> CFRetained<CFString> {
    CFString::from_static_str("AXEnhancedUserInterface")
}

#[allow(non_snake_case)]
pub(super) fn kAXFocusedWindowChangedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXFocusedWindowChanged")
}

#[allow(non_snake_case)]
pub(super) fn kAXWindowDeminiaturizedNotification() -> CFRetained<CFString> {
    CFString::from_static_str("AXWindowDeminiaturized")
}

pub(super) fn perform_action(element: &AXUIElement, action: &CFString) -> Result<(), AXError> {
    let res = unsafe { element.perform_action(action) };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    Ok(())
}

pub(super) fn set_attribute_value(
    element: &AXUIElement,
    attribute: &CFString,
    value: &CFType,
) -> Result<(), AXError> {
    let res = unsafe { element.set_attribute_value(attribute, value) };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    Ok(())
}

pub(super) fn get_pid(element: &AXUIElement) -> Result<i32, AXError> {
    let mut pid = 0;
    let value_ptr = NonNull::new(&mut pid as *mut i32).unwrap();
    let res = unsafe { element.pid(value_ptr) };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    Ok(pid)
}

pub(super) fn remove_observer_notification(
    observer: &AXObserver,
    element: &AXUIElement,
    notification: &CFString,
) -> Result<(), AXError> {
    let res = unsafe { observer.remove_notification(element, notification) };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    Ok(())
}

pub(super) fn is_attribute_settable(element: &AXUIElement, attribute: &CFString) -> bool {
    let mut settable: u8 = 0;
    let settable_ptr = NonNull::new(&mut settable as *mut u8).unwrap();
    let res = unsafe { element.is_attribute_settable(attribute, settable_ptr) };
    res == RawAXError::Success && settable != 0
}

pub(super) fn add_observer_notification(
    observer: &AXObserver,
    element: &AXUIElement,
    notification: &CFString,
    refcon: *mut std::ffi::c_void,
) -> Result<(), AXError> {
    let res = unsafe { observer.add_notification(element, notification, refcon) };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    Ok(())
}

pub(super) fn get_cg_window_id(element: &AXUIElement) -> Result<CGWindowID, AXError> {
    unsafe extern "C" {
        fn _AXUIElementGetWindow(element: &AXUIElement, out: *mut CGWindowID) -> RawAXError;
    }
    let mut window_id: CGWindowID = 0;
    let res = unsafe { _AXUIElementGetWindow(element, &mut window_id) };
    if res != RawAXError::Success {
        Err(res.into())
    } else if window_id == 0 {
        Err(AXError::NullCgWindowHandle)
    } else {
        Ok(window_id)
    }
}

pub(super) fn create_observer(
    pid: i32,
    callback: AXObserverCallback,
) -> Result<CFRetained<AXObserver>, AXError> {
    let mut observer: *mut AXObserver = std::ptr::null_mut();
    let observer_ptr = NonNull::new(&mut observer as *mut *mut AXObserver).unwrap();
    let res = unsafe { AXObserver::create(pid, callback, observer_ptr) };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    let observer = unsafe { *observer_ptr.as_ptr() };
    // AXObserver::create succeeded, so the observer pointer is non-null.
    let observer = NonNull::new(observer).unwrap();
    let observer = unsafe { CFRetained::from_raw(observer) };
    Ok(observer)
}

pub(super) fn get_attribute<T: objc2_core_foundation::Type>(
    element: &AXUIElement,
    attribute: &CFString,
) -> Result<CFRetained<T>, AXError> {
    let mut value: *const CFType = std::ptr::null();
    let value_ptr = NonNull::new(&mut value as *mut *const CFType).unwrap();

    let res = unsafe { element.copy_attribute_value(attribute, value_ptr) };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    let value = unsafe { *value_ptr.as_ptr() as *mut T };
    // A successful copy returns a non-null retained value.
    let value = NonNull::new(value).unwrap();
    let value = unsafe { CFRetained::from_raw(value) };
    Ok(value)
}

pub(super) fn get_attributes<const N: usize>(
    element: &AXUIElement,
    attributes: &[CFRetained<CFString>; N],
) -> Result<[Result<CFRetained<CFType>, AXError>; N], AXError> {
    let names = CFArray::from_retained_objects(attributes);
    let mut values: *const CFArray = std::ptr::null();
    let values_ptr = NonNull::new(&mut values as *mut *const CFArray).unwrap();
    let res = unsafe {
        element.copy_multiple_attribute_values(
            names.as_opaque(),
            AXCopyMultipleAttributeOptions::empty(),
            values_ptr,
        )
    };
    if res != RawAXError::Success {
        return Err(res.into());
    }
    // A successful copy returns a non-null retained array of Core Foundation values.
    let values = NonNull::new(values.cast_mut()).unwrap();
    let values =
        unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(CFRetained::from_raw(values)) };
    Ok(std::array::from_fn(|index| {
        let value = values
            .get(index)
            .expect("AXUIElementCopyMultipleAttributeValues returns one value per attribute");
        match value.downcast_ref::<AXValue>().and_then(attribute_error) {
            Some(error) => Err(error.into()),
            None => Ok(value),
        }
    }))
}

/// A batched read reports a failed attribute as an `AXValue` that holds the attribute's error code.
fn attribute_error(value: &AXValue) -> Option<RawAXError> {
    let mut error = RawAXError::Success;
    let error_ptr = NonNull::from(&mut error).cast();
    unsafe { value.value(AXValueType::AXError, error_ptr) }.then_some(error)
}

type RawAXError = objc2_application_services::AXError;

impl From<RawAXError> for AXError {
    fn from(err: RawAXError) -> Self {
        if err == RawAXError::InvalidUIElement {
            AXError::InvalidUIElement
        } else {
            AXError::Other(err)
        }
    }
}

impl fmt::Display for AXError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AXError::InvalidUIElement => {
                write!(
                    f,
                    "The AXUIElementRef passed to the function is invalid (code: {})",
                    RawAXError::InvalidUIElement.0
                )
            }
            AXError::NullCgWindowHandle => {
                write!(f, "CGWindowID associated with this AXUIElementRef is null")
            }
            AXError::Other(err) => write!(f, "{}", decorate_raw_ax_error(*err)),
        }
    }
}

impl std::error::Error for AXError {}

fn decorate_raw_ax_error(error: RawAXError) -> String {
    let description = match error {
        RawAXError::Success => "No error occurred",
        RawAXError::Failure => "A system error occurred, such as the failure to allocate an object",
        RawAXError::IllegalArgument => "An illegal argument was passed to the function",
        RawAXError::InvalidUIElement => "The AXUIElementRef passed to the function is invalid",
        RawAXError::InvalidUIElementObserver => {
            "The AXObserverRef passed to the function is not a valid observer"
        }
        RawAXError::CannotComplete => {
            "The function cannot complete because messaging failed or the application is busy/unresponsive"
        }
        RawAXError::AttributeUnsupported => "The attribute is not supported by the AXUIElementRef",
        RawAXError::ActionUnsupported => "The action is not supported by the AXUIElementRef",
        RawAXError::NotificationUnsupported => {
            "The notification is not supported by the AXUIElementRef"
        }
        RawAXError::NotImplemented => "The function or method is not implemented",
        RawAXError::NotificationAlreadyRegistered => {
            "This notification has already been registered for"
        }
        RawAXError::NotificationNotRegistered => "The notification is not registered yet",
        RawAXError::APIDisabled => "The accessibility API is disabled",
        RawAXError::NoValue => "The requested value or AXUIElementRef does not exist",
        RawAXError::ParameterizedAttributeUnsupported => {
            "The parameterized attribute is not supported by the AXUIElementRef"
        }
        RawAXError::NotEnoughPrecision => "Not enough precision",
        _ => "Unknown AXError",
    };
    format!("{} (code: {})", description, error.0)
}
