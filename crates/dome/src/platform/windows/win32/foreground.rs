use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

pub(in crate::platform::windows) fn focus_process_id(
    window: dome_core::WindowHandle,
) -> Option<u32> {
    if !tracing::enabled!(tracing::Level::DEBUG) && !tracing::enabled!(tracing::Level::TRACE) {
        return None;
    }
    let mut process_id = 0;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
            super::hwnd(window),
            Some(&mut process_id),
        )
    };
    (process_id != 0).then_some(process_id)
}

/// Windows blocks SetForegroundWindow unless the calling process just received input.
/// Attaching input queues would make deactivation wait on a potentially hung app.
/// A grab from a higher-integrity window can still fail under UIPI.
pub(in crate::platform::windows) fn force_set_foreground(hwnd: HWND) {
    let input = [INPUT {
        r#type: INPUT_MOUSE,
        ..Default::default()
    }];
    let window_handle = super::window_handle(hwnd);
    tracing::debug!(%window_handle, operation = "activate", "Executing native activation");
    let inserted = unsafe { SendInput(&input, size_of::<INPUT>() as i32) };
    if inserted != input.len() as u32 {
        tracing::warn!(%window_handle, operation = "SendInput", inserted, requested = input.len(), "Activation input was not fully inserted");
    }

    if !unsafe { SetForegroundWindow(hwnd) }.as_bool() {
        tracing::warn!(%window_handle, operation = "SetForegroundWindow", result = "rejected", "Native activation failed, another app may have focus lock");
    } else {
        tracing::debug!(%window_handle, operation = "SetForegroundWindow", result = "setter_succeeded", focus_confirmed = false, "Native activation setter succeeded without confirming focus");
    }
}
