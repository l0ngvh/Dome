use super::native::{kAXFrontmostAttribute, set_attribute_value};
use objc2_application_services::AXUIElement;
use objc2_core_foundation::kCFBooleanTrue;

/// macOS 14+ "cooperative activation" silently ignores `NSApplication::activate()` for
/// self-activation.
/// Without this, `makeKeyAndOrderFront` only makes a Dome-owned window key inside Dome's
/// AppKit context while the OS-level foreground app stays elsewhere.
pub(in crate::platform::macos) fn activate_self() {
    let pid = std::process::id() as i32;
    let ax_app = unsafe { AXUIElement::new_application(pid) };
    tracing::debug!(
        process_id = pid,
        operation = "activate_self",
        "Requesting Dome foreground activation"
    );
    if let Err(error) = set_attribute_value(&ax_app, &kAXFrontmostAttribute(), unsafe {
        kCFBooleanTrue.unwrap()
    }) {
        tracing::warn!(process_id = pid, operation = "activate_self", %error, "Dome foreground activation failed");
    }
}
