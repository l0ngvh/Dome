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
        let tracked: Vec<CGWindowID> = self.windows.keys().copied().collect();
        let mut observed = HashMap::new();
        let mut observations = Vec::new();
        for mut window in listed {
            let id = window.cg_id();
            if let Some(previous) = self.windows.get(&id) {
                window.placement_rectangle = previous.placement_rectangle;
            }
            let observation = observe(&window);
            if observation.valid {
                observations.push(observation.clone());
                self.windows.insert(id, window);
            }
            observed.insert(id, observation);
        }
        // A native fullscreen window can hide the application's other windows from the list.
        for id in &tracked {
            if !observed.contains_key(id) {
                observed.insert(*id, observe(&self.windows[id]));
            }
        }
        let invalid: Vec<_> = observed
            .iter()
            .filter_map(|(&id, observation)| (!observation.valid).then_some(id))
            .collect();
        for id in &invalid {
            self.windows.remove(id);
        }
        let requested = tracked
            .into_iter()
            .filter(|id| requested_ids.contains(id))
            .filter_map(|id| Some((id, observed.remove(&id)?)))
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
        let observation = NativeFocusedWindow {
            cg_id: id,
            minimized: window.read_minimized()?,
            pid: window.pid(),
            is_native_fullscreen: window.read_native_fullscreen(),
            position: window.get_position().ok(),
            size: window.get_size().ok(),
        };
        self.windows.insert(id, window);
        Ok(Some(observation))
    }
}

fn metadata(window: &AXWindow) -> WindowMetadata {
    WindowMetadata {
        title: window.title().map(str::to_owned),
        app_name: window.app_name().map(str::to_owned),
        bundle_id: window.bundle_id().map(str::to_owned),
    }
}

fn observe(window: &AXWindow) -> NativeWindowObservation {
    let attributes = window.read_attributes();
    NativeWindowObservation {
        cg_id: window.cg_id(),
        pid: window.pid(),
        metadata: metadata(window),
        valid: attributes.valid,
        minimized: attributes.minimized,
        native_fullscreen: attributes.native_fullscreen,
        role: attributes.role,
        subrole: attributes.subrole,
        is_root: attributes.is_root,
        position_settable: window.is_position_settable(),
        size_settable: window.is_size_settable(),
        main_settable: window.is_main_settable(),
        rect: attributes
            .position
            .zip(attributes.size)
            .map(|((x, y), (w, h))| PixelRect::from_dimension(Dimension::new(x, y, w, h))),
        corner_radius: attributes
            .position
            .map(|origin| corner_radius(origin, attributes.close_button)),
    }
}
