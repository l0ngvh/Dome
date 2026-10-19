use std::rc::Rc;

use dome_core::{Logical, PixelRect, WindowHandle};

use super::super::{NativeWindowServer, SimulatedWindowServer, WindowMetadata, WindowObservation};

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
            },
            valid: true,
            minimized: Some(false),
            native_fullscreen: Some(false),
            role: Some("AXWindow".into()),
            subrole: Some("AXStandardWindow".into()),
            is_root: true,
            position_settable: true,
            size_settable: true,
            main_settable: true,
            rect: Some(rectangle),
            corner_radius: None,
        },
        Rc::new(windows.clone()),
    );
}
