use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use objc2_core_graphics::CGWindowID;

use crate::platform::macos::EventSender;
use crate::platform::macos::timers::Throttle;
use crate::platform::macos::window_server::{NativeEvent, send_native_event};

const FRAME_THROTTLE: Duration = Duration::from_millis(16);
const SYNC_INTERVAL: Duration = Duration::from_secs(5);

pub(super) struct EventListener {
    focus_throttle: FocusThrottle,
    title_throttle: TitleThrottle,
    refresh: tokio::task::AbortHandle,
}
impl EventListener {
    pub(super) fn focus_observed(&self, pid: i32, trace: dome_core::core_handle::FocusTrace) {
        trace.stage("throttle_submit", None);
        self.focus_throttle.submit((pid, trace));
    }
    pub(super) fn title_observed(&self, id: CGWindowID) {
        self.title_throttle.submit(id);
    }
    pub(super) fn new(sender: EventSender<NativeEvent>, suspended: Arc<AtomicBool>) -> Self {
        let (focus_throttle, title_throttle) = setup_throttles(sender.clone());
        let refresh = tokio::task::spawn_local(async move {
            loop {
                tokio::time::sleep(SYNC_INTERVAL).await;
                if !suspended.load(Ordering::Relaxed) {
                    send_native_event(&sender, NativeEvent::RefreshTimerElapsed);
                }
            }
        })
        .abort_handle();
        Self {
            focus_throttle,
            title_throttle,
            refresh,
        }
    }
}
impl Drop for EventListener {
    fn drop(&mut self) {
        self.refresh.abort();
    }
}

type FocusThrottle = Throttle<(i32, dome_core::core_handle::FocusTrace)>;
type TitleThrottle = Throttle<CGWindowID>;

fn setup_throttles(sender: EventSender<NativeEvent>) -> (FocusThrottle, TitleThrottle) {
    let sender2 = sender.clone();

    let focus_throttle = Throttle::new(
        Duration::from_millis(500),
        move |(pid, trace): (i32, dome_core::core_handle::FocusTrace)| {
            trace.stage("throttle_delivery", None);
            send_native_event(&sender, NativeEvent::FocusChanged { pid, trace });
        },
    );

    let title_throttle = Throttle::new(FRAME_THROTTLE, move |cg_id: CGWindowID| {
        send_native_event(&sender2, NativeEvent::TitleChanged(cg_id));
    });

    (focus_throttle, title_throttle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::core_handle::FocusTrace;

    #[tokio::test(start_paused = true)]
    async fn focus_throttle_preserves_callback_context_for_leading_and_latest_delivery() {
        tokio::task::LocalSet::new().run_until(async {
            let (sender, mut events) = EventSender::channel();
            let (focus, _title) = setup_throttles(sender);
            let first = FocusTrace {
                origin: "synthetic_callback", process_id: Some(41),
                started_at: tokio::time::Instant::now() - Duration::from_secs(2),
            };
            let latest = FocusTrace { process_id: Some(42), ..first };
            focus.submit((41, first));
            assert!(matches!(events.recv().await, Some(NativeEvent::FocusChanged { pid: 41, trace }) if trace == first));
            focus.submit((43, first));
            focus.submit((42, latest));
            assert!(events.try_recv().is_err());
            tokio::time::advance(Duration::from_millis(500)).await;
            assert!(matches!(events.recv().await, Some(NativeEvent::FocusChanged { pid: 42, trace }) if trace == latest));
            assert!(events.try_recv().is_err());
        }).await;
    }
}
