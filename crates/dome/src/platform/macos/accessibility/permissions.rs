//! Accessibility trust for the Dome process, which macOS requires before Dome can read or move
//! the windows of other apps. Only the user can grant the trust, in System Settings.

use objc2_application_services::AXIsProcessTrusted;
use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
use std::time::Duration;
use tokio::time::Instant;

const POLL_INTERVAL: Duration = Duration::from_millis(500);
const GRANT_WAIT: Duration = Duration::from_secs(60);

pub(in crate::platform::macos) fn ensure_permissions() -> bool {
    if unsafe { AXIsProcessTrusted() } {
        tracing::info!("Accessibility already granted");
    } else {
        prompt_for_accessibility();
        tracing::info!("Waiting for the Accessibility grant");
        if !wait_for_accessibility() {
            tracing::error!(
                "Accessibility not granted, exiting. Turn Dome on under Privacy & Security > Accessibility, then open Dome again. If the switch is already on, run: tccutil reset Accessibility com.longvh.dome"
            );
            return false;
        }
        tracing::info!("Accessibility granted");
    }
    true
}

/// Gives up after one minute.
fn wait_for_accessibility() -> bool {
    let deadline = Instant::now() + GRANT_WAIT;
    while Instant::now() < deadline {
        // `AXIsProcessTrusted` does not report a new grant to a thread that only sleeps.
        unsafe {
            CFRunLoop::run_in_mode(kCFRunLoopDefaultMode, POLL_INTERVAL.as_secs_f64(), false);
        }
        if unsafe { AXIsProcessTrusted() } {
            return true;
        }
    }
    false
}

/// Asks macOS to show its Accessibility permission dialog for Dome when Dome is
/// not trusted yet.
fn prompt_for_accessibility() {
    use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
    use objc2_core_foundation::{CFDictionary, kCFBooleanTrue};

    unsafe {
        AXIsProcessTrustedWithOptions(Some(
            CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[kCFBooleanTrue.unwrap()])
                .as_opaque(),
        ));
    }
}
