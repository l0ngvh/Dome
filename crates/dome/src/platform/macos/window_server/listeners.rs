use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use objc2_core_graphics::CGWindowID;
use tokio::time::Instant;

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
    pub(super) fn focus_observed(&mut self, pid: i32, now: Instant) {
        tracing::trace!("Focus report submitted to throttle");
        self.focus_throttle.submit(pid, now);
    }
    pub(super) fn title_observed(&mut self, id: CGWindowID, now: Instant) {
        self.title_throttle.submit(id, now);
    }
    pub(super) fn deadline(&self) -> Option<Instant> {
        [
            self.focus_throttle.deadline(),
            self.title_throttle.deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    pub(super) fn elapsed(&mut self, now: Instant) {
        self.focus_throttle.elapsed(now);
        self.title_throttle.elapsed(now);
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

type FocusThrottle = Throttle<i32>;
type TitleThrottle = Throttle<CGWindowID>;

fn setup_throttles(sender: EventSender<NativeEvent>) -> (FocusThrottle, TitleThrottle) {
    let sender2 = sender.clone();

    let focus_throttle = Throttle::new(Duration::from_millis(500), move |pid: i32| {
        tracing::trace!("Focus report released by throttle");
        send_native_event(&sender, NativeEvent::FocusChanged { pid });
    });

    let title_throttle = Throttle::new(FRAME_THROTTLE, move |cg_id: CGWindowID| {
        send_native_event(&sender2, NativeEvent::TitleChanged(cg_id));
    });

    (focus_throttle, title_throttle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_throttle_delivers_leading_and_latest_process() {
        let (sender, mut events) = EventSender::channel();
        let (mut focus, _title) = setup_throttles(sender);
        let now = Instant::now();
        focus.submit(41, now);
        assert!(matches!(
            events
                .try_recv()
                .map(tracing::instrument::Instrumented::into_inner),
            Ok(NativeEvent::FocusChanged { pid: 41 })
        ));
        focus.submit(43, now);
        focus.submit(42, now);
        assert!(events.try_recv().is_err());
        focus.elapsed(now + Duration::from_millis(500));
        assert!(matches!(
            events
                .try_recv()
                .map(tracing::instrument::Instrumented::into_inner),
            Ok(NativeEvent::FocusChanged { pid: 42 })
        ));
        assert!(events.try_recv().is_err());
    }
}
