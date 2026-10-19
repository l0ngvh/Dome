use super::*;
use crate::platform::windows::overlays::SinkOrder;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_removal_retires_focused_presentation_for_destroy_hide_and_cloak() {
    bounded(async {
        for removal in [
            NativeEvent::WindowDestroyed,
            NativeEvent::WindowHidden,
            NativeEvent::WindowCloaked,
        ] {
            let mut application = ApplicationFixture::basic().await;
            let id = application.window("retired").await;
            application
                .native_event(NativeEvent::WindowFocused(
                    id,
                    dome_core::core_handle::FocusTrace::new("synthetic_observation", None),
                ))
                .await;
            let focused = application.wait_for("focused native sink presentation", |_, inputs| {
                matches!(inputs.sink_order, SinkOrder::Below(window) if window == id)
            }).await;
            assert!(matches!(focused.sink_order, SinkOrder::Below(window) if window == id));
            assert!(focused.overlays.retained_borders.contains(&id));
            application.native_event(removal(id)).await;
            let removed = application.wait_for_removal(id).await;
            assert!(matches!(removed.sink_order, SinkOrder::NormalTop));
            assert!(!removed.overlays.retained_borders.contains(&id));
            assert!(!removed.reported_frames.contains_key(&id));
            assert!(!removed.taskbar.contains_key(&id));
            let idle = application.tick().await;
            assert!(matches!(idle.sink_order, SinkOrder::NormalTop));
        }
    })
    .await;
}
