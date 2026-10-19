use crate::platform::windows::window_server::WindowObservation;

impl WindowObservation {
    pub(in crate::platform::windows) fn is_manageable(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{
            WS_CHILD, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_THICKFRAME,
        };
        let state = &self.state;
        let excluded_title = is_silent_unmanageable_title(&self.metadata.title);
        if excluded_title || !state.visible || state.minimized || state.cloaked || !state.is_root {
            tracing::debug!(window_handle = %self.id, process_id = self.pid, operation = "admission", result = "rejected", reason = "native_state", excluded_title, state = ?state, class = ?self.metadata.class, "Window admission rejected");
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
            tracing::debug!(window_handle = %self.id, process_id = self.pid, operation = "admission", result = "rejected", reason = "window_style", is_child, is_noactivate, is_transparent, state = ?state, class = ?self.metadata.class, "Window admission rejected");
            return false;
        }

        if is_ex_appwindow {
            return true;
        }

        if is_tool_window {
            tracing::debug!(window_handle = %self.id, process_id = self.pid, operation = "admission", result = "rejected", reason = "tool_window", state = ?state, class = ?self.metadata.class, "Window admission rejected");
            return false;
        }

        if is_popup && !has_caption_affordance && !is_dialog_frame {
            tracing::debug!(window_handle = %self.id, process_id = self.pid, operation = "admission", result = "rejected", reason = "popup_without_caption", state = ?state, class = ?self.metadata.class, "Window admission rejected");
            return false;
        }

        true
    }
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
