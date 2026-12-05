use std::rc::Rc;

use dome_core::{FractionalLength, Logical, PixelRect, WindowHandle};

use super::super::observations::NativeWindowObservation;
use super::super::window_operations::WindowOperations;
use super::super::{
    AttributeOutcome, NativeWindowServer, SimulatedWindowServer, WindowMetadata, WindowObservation,
};

/// Submits a discovery candidate through the registry's acquisition, as native
/// discovery does after an Accessibility read.
pub(in crate::platform::macos::window_server) fn acquire_observed_window(
    server: &NativeWindowServer,
    window: WindowObservation,
    application: Rc<dyn WindowOperations>,
) {
    server.acquire_window(window, application);
}

pub(in crate::platform::macos) fn acquire_test_window(
    server: &NativeWindowServer,
    windows: &SimulatedWindowServer,
    id: WindowHandle,
    rectangle: PixelRect<Logical>,
) {
    let process_id = -41;
    server.state.borrow_mut().apps.insert(process_id, true);
    server.acquire_window(
        WindowObservation {
            id,
            pid: process_id,
            metadata: WindowMetadata {
                title: Some(format!("Document {}", id.get())),
                app_name: Some("Editor".into()),
                bundle_id: Some("test.editor".into()),
                role: Some(dome_core::AttributeValue::Value("AXWindow".into())),
                subrole: Some(dome_core::AttributeValue::Value("AXStandardWindow".into())),
                position_settable: Some(true),
                size_settable: Some(true),
                main_settable: Some(true),
            },
            valid: true,
            minimized: AttributeOutcome::Value(false),
            native_fullscreen: Some(false),
            role: AttributeOutcome::Value("AXWindow".into()),
            subrole: AttributeOutcome::Value("AXStandardWindow".into()),
            is_root: Some(true),
            position_settable: Some(true),
            size_settable: Some(true),
            main_settable: Some(true),
            rect: Some(rectangle),
            corner_radius: None,
        },
        Rc::new(windows.clone()),
    );
}

pub(in crate::platform::macos::window_server) fn observed_window(
    native_id: u32,
    pid: i32,
    title: &str,
) -> NativeWindowObservation {
    NativeWindowObservation {
        cg_id: native_id,
        pid,
        metadata: WindowMetadata {
            title: Some(title.into()),
            app_name: Some("Editor".into()),
            bundle_id: None,
            role: Some(dome_core::AttributeValue::Value("AXWindow".into())),
            subrole: Some(dome_core::AttributeValue::Value("AXStandardWindow".into())),
            position_settable: Some(true),
            size_settable: Some(true),
            main_settable: Some(true),
        },
        valid: true,
        minimized: AttributeOutcome::Value(false),
        native_fullscreen: Some(false),
        role: AttributeOutcome::Value("AXWindow".into()),
        subrole: AttributeOutcome::Value("AXStandardWindow".into()),
        is_root: Some(true),
        position_settable: Some(true),
        size_settable: Some(true),
        main_settable: Some(true),
        rect: Some(PixelRect::new(10, 20, 300, 200)),
        corner_radius: Some(FractionalLength::new(12.0)),
    }
}
