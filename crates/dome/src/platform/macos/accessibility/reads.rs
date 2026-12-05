use std::collections::HashMap;

use anyhow::Result;
use dome_core::{Dimension, PixelRect};
use objc2_core_graphics::CGWindowID;

use super::application::NativeAccessibility;
use super::corner_radius::corner_radius;
use super::elements::AXWindow;
use crate::platform::macos::window_server::{
    NativeAppObservation, NativeFocusedWindow, NativeWindowObservation, WindowMetadata,
};

impl NativeAccessibility {
    pub(super) fn read_windows(
        &mut self,
        requested_ids: Vec<CGWindowID>,
    ) -> Result<Option<NativeAppObservation>> {
        self.application.refresh_enhanced_ui();
        let listed = self.application.clone().windows()?;
        let observed: HashMap<_, _> = self
            .windows
            .iter()
            .map(|(&id, window)| (id, observe(window)))
            .collect();
        let mut invalid: Vec<_> = observed
            .iter()
            .filter_map(|(&id, observation)| (!observation.valid).then_some(id))
            .collect();
        let mut observations = Vec::new();
        for mut window in listed {
            let id = window.cg_id();
            if let Some(previous) = self.windows.get(&id) {
                window.placement_rectangle = previous.placement_rectangle;
            }
            let observation = observe(&window);
            if observation.valid {
                self.windows.insert(id, window);
                observations.push(observation);
                invalid.retain(|invalid_id| *invalid_id != id);
            } else {
                invalid.push(id);
            }
        }
        for id in &invalid {
            self.windows.remove(id);
        }
        let requested = observed
            .into_iter()
            .filter(|(id, _)| requested_ids.contains(id))
            .collect();
        Ok(Some(NativeAppObservation {
            pid: self.application.pid(),
            listed: observations,
            requested,
            requested_ids,
            invalid,
        }))
    }

    pub(super) fn read_focus(&mut self) -> Result<Option<NativeFocusedWindow>> {
        let mut window = self.application.clone().focused_window()?;
        let id = window.cg_id();
        if let Some(previous) = self.windows.get(&id) {
            window.placement_rectangle = previous.placement_rectangle;
        }
        let position = window.get_position().ok();
        let size = window.get_size().ok();
        let observation = NativeFocusedWindow {
            cg_id: id,
            minimized: window.read_minimized_outcome(),
            pid: window.pid(),
            valid: window.is_valid(),
            title: window.title().map(str::to_owned),
            is_native_fullscreen: window.read_native_fullscreen(),
            position,
            size,
        };
        self.windows.insert(id, window);
        Ok(Some(observation))
    }
}

fn metadata(
    window: &AXWindow,
    role: &crate::platform::macos::window_server::AttributeOutcome<String>,
    subrole: &crate::platform::macos::window_server::AttributeOutcome<String>,
) -> WindowMetadata {
    let conclusive =
        |outcome: &crate::platform::macos::window_server::AttributeOutcome<String>| match outcome {
            crate::platform::macos::window_server::AttributeOutcome::Value(value) => {
                Some(dome_core::AttributeValue::Value(value.clone()))
            }
            crate::platform::macos::window_server::AttributeOutcome::ReportedAbsent => {
                Some(dome_core::AttributeValue::Absent)
            }
            crate::platform::macos::window_server::AttributeOutcome::MessagingFailure => None,
        };
    WindowMetadata {
        title: window.title().map(str::to_owned),
        app_name: window.app_name().map(str::to_owned),
        bundle_id: window.bundle_id().map(str::to_owned),
        role: conclusive(role),
        subrole: conclusive(subrole),
        position_settable: window.read_position_settable(),
        size_settable: window.read_size_settable(),
        main_settable: window.read_main_settable(),
    }
}

fn observe(window: &AXWindow) -> NativeWindowObservation {
    let position = window.get_position().inspect_err(|error| {
        tracing::trace!(window_handle = %dome_core::WindowHandle::new(window.cg_id() as isize), process_id = window.pid(), operation = "get_position", %error, "Native inventory position unavailable");
    }).ok();
    let size = window.get_size().inspect_err(|error| {
        tracing::trace!(window_handle = %dome_core::WindowHandle::new(window.cg_id() as isize), process_id = window.pid(), operation = "get_size", %error, "Native inventory size unavailable");
    }).ok();
    let role = window.read_role();
    let subrole = window.read_subrole();
    let metadata = metadata(window, &role, &subrole);
    NativeWindowObservation {
        cg_id: window.cg_id(),
        pid: window.pid(),
        metadata,
        valid: window.is_valid(),
        minimized: window.read_minimized_outcome(),
        native_fullscreen: window.read_native_fullscreen(),
        role,
        subrole,
        is_root: window.read_root_window(),
        position_settable: window.read_position_settable(),
        size_settable: window.read_size_settable(),
        main_settable: window.read_main_settable(),
        rect: position
            .zip(size)
            .map(|((x, y), (w, h))| PixelRect::from_dimension(Dimension::new(x, y, w, h))),
        corner_radius: position
            .map(|origin| corner_radius(origin, window.read_close_button_frame())),
    }
}
