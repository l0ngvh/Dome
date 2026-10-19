use super::{NativeEvent, WindowEvent};
use dome_core::WindowHandle;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant as ObservationTime};
use tokio::time::Instant;

pub(super) struct NativeEventState {
    movement: HashMap<WindowHandle, (Instant, ObservationTime)>,
    dragging: HashSet<WindowHandle>,
}

impl NativeEventState {
    pub(super) fn new() -> Self {
        Self {
            movement: HashMap::new(),
            dragging: HashSet::new(),
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.movement.values().map(|(deadline, _)| *deadline).min()
    }

    pub(super) fn elapsed(&mut self) -> Vec<WindowEvent> {
        let now = Instant::now();
        let mut events = Vec::new();
        self.movement.retain(|id, (deadline, observed_at)| {
            if *deadline > now {
                return true;
            }
            if self.dragging.remove(id) {
                tracing::debug!(window_handle = %id, operation = "movement_timeout", reason = "drag_safety_timeout", ?observed_at, timeout_ms = DRAG_SAFETY_TIMEOUT.as_millis() as u64, "Drag placement gate expired");
                events.push(WindowEvent::DragEnded {
                    window_id: *id,
                    observed_at: *observed_at,
                });
            } else {
                tracing::trace!(window_handle = %id, operation = "movement_settled", ?observed_at, "Movement quiet interval elapsed");
                events.push(WindowEvent::MovementSettled { window_id: *id });
            }
            false
        });
        events
    }

    pub(super) fn process_event(&mut self, event: NativeEvent) -> Option<WindowEvent> {
        let window_id = event.native();
        match event {
            NativeEvent::WindowCreated(_) => Some(WindowEvent::WindowCreated(window_id)),
            NativeEvent::WindowShown(_) => Some(WindowEvent::WindowShown(window_id)),
            NativeEvent::WindowUncloaked(_) => Some(WindowEvent::WindowUncloaked(window_id)),
            NativeEvent::WindowHidden(_)
            | NativeEvent::WindowCloaked(_)
            | NativeEvent::WindowDestroyed(_) => {
                self.dragging.remove(&window_id);
                self.movement.remove(&window_id);
                Some(WindowEvent::WindowRemoved(window_id))
            }
            NativeEvent::WindowMinimized { observed_at, .. } => {
                Some(WindowEvent::WindowMinimized {
                    window_id,
                    observed_at,
                })
            }
            NativeEvent::WindowRestored { .. } => Some(WindowEvent::WindowRestored { window_id }),
            NativeEvent::WindowTitleChanged(_) => {
                unreachable!("title reads use the async callback")
            }
            NativeEvent::WindowFocused(_, trace) => {
                trace.stage("focus_routing_unthrottled", Some(window_id));
                Some(WindowEvent::FocusChanged(window_id, trace))
            }
            NativeEvent::MoveSizeStart(_) => {
                tracing::debug!(window_handle = %window_id, operation = "movement_started", dragging = true, timeout_ms = DRAG_SAFETY_TIMEOUT.as_millis() as u64, "Native interactive movement started");
                self.dragging.insert(window_id);
                self.movement.insert(
                    window_id,
                    (Instant::now() + DRAG_SAFETY_TIMEOUT, ObservationTime::now()),
                );
                Some(WindowEvent::MovementStarted {
                    window_id,
                    dragging: true,
                })
            }
            NativeEvent::MoveSizeEnd { observed_at, .. } => {
                tracing::debug!(window_handle = %window_id, operation = "movement_ended", ?observed_at, "Native interactive movement ended");
                self.movement.remove(&window_id);
                self.dragging.remove(&window_id);
                Some(WindowEvent::DragEnded {
                    window_id,
                    observed_at,
                })
            }
            NativeEvent::LocationChanged { observed_at, .. } => {
                if self.dragging.contains(&window_id) {
                    return None;
                }
                self.movement.insert(
                    window_id,
                    (Instant::now() + MOVE_DEBOUNCE_INTERVAL, observed_at),
                );
                Some(WindowEvent::MovementStarted {
                    window_id,
                    dragging: false,
                })
            }
        }
    }
}

const MOVE_DEBOUNCE_INTERVAL: Duration = Duration::from_millis(100);
const DRAG_SAFETY_TIMEOUT: Duration = Duration::from_secs(60);

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HWND;

    fn native(value: usize) -> WindowHandle {
        crate::platform::windows::win32::window_handle(HWND(value as *mut _))
    }

    #[tokio::test(start_paused = true)]
    async fn every_native_focus_emits_immediate_focus_changed() {
        let mut events = NativeEventState::new();
        let first = WindowHandle::new(1);
        let second = WindowHandle::new(2);
        let trace = dome_core::core_handle::FocusTrace {
            origin: "synthetic_callback",
            started_at: std::time::Instant::now() - Duration::from_secs(2),
            process_id: Some(42),
        };
        assert!(
            matches!(events.process_event(NativeEvent::WindowFocused(native(1), trace)), Some(WindowEvent::FocusChanged(id, routed)) if id == first && routed == trace)
        );
        tokio::time::advance(Duration::from_millis(100)).await;
        assert!(
            matches!(events.process_event(NativeEvent::WindowFocused(native(2), trace)), Some(WindowEvent::FocusChanged(id, routed)) if id == second && routed == trace)
        );
        tokio::time::advance(Duration::from_millis(100)).await;
        assert!(
            matches!(events.process_event(NativeEvent::WindowFocused(native(1), trace)), Some(WindowEvent::FocusChanged(id, routed)) if id == first && routed == trace)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn process_movement_burst_settles_after_latest_quiet_interval() {
        let mut events = NativeEventState::new();
        let window = WindowHandle::new(1);
        let first = ObservationTime::now();
        let latest = first + Duration::from_millis(40);
        let settled_deadline = Instant::now() + Duration::from_millis(140);
        for observed_at in [first, latest] {
            assert!(
                matches!(events.process_event(NativeEvent::LocationChanged { hwnd_id: native(1), observed_at }), Some(WindowEvent::MovementStarted { window_id, dragging: false }) if window_id == window)
            );
            assert_eq!(
                events.deadline(),
                Some(Instant::now() + MOVE_DEBOUNCE_INTERVAL)
            );
            tokio::time::advance(Duration::from_millis(40)).await;
        }
        assert_eq!(events.deadline(), Some(settled_deadline));
        tokio::time::advance(Duration::from_millis(59)).await;
        assert!(events.elapsed().is_empty());
        assert_eq!(events.deadline(), Some(settled_deadline));
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(
            matches!(events.elapsed().as_slice(), [WindowEvent::MovementSettled { window_id }] if *window_id == window)
        );
        assert_eq!(events.deadline(), None);
        assert!(events.elapsed().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn process_drag_end_preserves_completion_time_without_delayed_settle() {
        let mut events = NativeEventState::new();
        let window = WindowHandle::new(1);
        let safety_deadline = Instant::now() + DRAG_SAFETY_TIMEOUT;
        assert!(
            events
                .process_event(NativeEvent::MoveSizeStart(native(1)))
                .is_some()
        );
        tokio::time::advance(Duration::from_millis(500)).await;
        let end_time = ObservationTime::now();
        assert!(
            matches!(events.process_event(NativeEvent::MoveSizeEnd { hwnd_id: native(1), observed_at: end_time }), Some(WindowEvent::DragEnded { window_id, observed_at }) if window_id == window && observed_at == end_time)
        );
        tokio::time::advance(Duration::from_millis(200)).await;
        assert!(events.elapsed().is_empty());
        tokio::time::advance(safety_deadline - Instant::now()).await;
        assert!(events.elapsed().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn drag_safety_timeout_emits_drag_ended() {
        let mut events = NativeEventState::new();
        let window = WindowHandle::new(1);
        assert!(
            events
                .process_event(NativeEvent::MoveSizeStart(native(1)))
                .is_some()
        );
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(events.elapsed().is_empty());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(
            matches!(events.elapsed().as_slice(), [WindowEvent::DragEnded { window_id, .. }] if *window_id == window)
        );
    }
}
