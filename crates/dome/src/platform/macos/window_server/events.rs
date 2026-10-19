use super::{
    AppObservation, MovementObservation, NativeFullscreenObservation, NativeState,
    NativeWindowServer, SystemObservation,
};
use crate::platform::macos::EventSender;
use dome_core::WindowHandle;
use objc2_core_graphics::CGWindowID;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

pub(in crate::platform::macos) enum NativeEvent {
    ApplicationReady {
        pid: i32,
    },
    FocusObserved {
        pid: i32,
        trace: dome_core::core_handle::FocusTrace,
    },
    TitleObserved(CGWindowID),
    AppHidden {
        pid: i32,
    },
    AppShown {
        pid: i32,
    },
    SpaceChanged,
    FocusChanged {
        pid: i32,
        trace: dome_core::core_handle::FocusTrace,
    },
    AppWindowsChanged {
        pid: i32,
    },
    RefreshTimerElapsed,
    Suspended,
    ResumeWindowManagement,
    ScreenUnlocked,
    TitleChanged(CGWindowID),
    MovementStarted {
        pid: i32,
    },
    MovementSettled {
        pid: i32,
        generation: u64,
    },
    WindowMovedOrResized {
        pid: i32,
    },
    PidObserved {
        pid: i32,
    },
    AppTerminated {
        pid: i32,
    },
}

pub(super) enum WindowEvent {
    SpaceChanged,
    WindowMovedOrResized {
        pid: i32,
    },
    FocusChanged {
        pid: i32,
        trace: dome_core::core_handle::FocusTrace,
    },
    AppWindowsChanged {
        pid: i32,
    },
    RefreshTimerElapsed,
    ScreenUnlocked,
    TitleChanged(WindowHandle),
    MovementStarted {
        pid: i32,
    },
    MovementSettled {
        pid: i32,
    },
    AppRemoved {
        pid: i32,
    },
}

pub(in crate::platform::macos) enum WindowNotification {
    ImmediateMovementObserved(MovementObservation),
    AppWindows(AppObservation),
    Acquired(super::WindowObservation),
    AllWindows(SystemObservation),
    PostMovementGeometryObserved {
        app: AppObservation,
    },
    Focus {
        id: WindowHandle,
        minimized: bool,
        trace: dome_core::core_handle::FocusTrace,
    },
    NativeFullscreen(NativeFullscreenObservation),
    Title {
        id: WindowHandle,
        title: Option<String>,
    },
    AppRemoved {
        pid: i32,
    },
    WindowRemoved(WindowHandle),
    MovementStarted {
        pid: i32,
    },
    MovementStopped {
        pid: i32,
    },
    BorderSample(Option<super::OrderedWindowSample>),
}

const MOVE_DEBOUNCE_INTERVAL: Duration = Duration::from_millis(100);

impl NativeWindowServer {
    pub(super) fn refresh_system_observers(&self, observation: &SystemObservation) {
        for pid in &observation.terminated_pids {
            self.retire_app(*pid);
        }
        let events = self.state.borrow_mut().refresh_observers(observation);
        self.refresh_all_observers();
        let state = self.state.borrow();
        for event in events {
            if let WindowEvent::MovementStarted { pid } = event {
                let _ = state.sender.send(NativeEvent::MovementStarted { pid });
            }
        }
    }

    pub(super) async fn receive(self: &Rc<Self>, event: NativeEvent) {
        let (source_event, process_id, window_handle) = match &event {
            NativeEvent::ApplicationReady { pid } => ("ApplicationReady", Some(*pid), None),
            NativeEvent::FocusObserved { pid, .. } => ("FocusObserved", Some(*pid), None),
            NativeEvent::AppHidden { pid } => ("AppHidden", Some(*pid), None),
            NativeEvent::AppShown { pid } => ("AppShown", Some(*pid), None),
            NativeEvent::FocusChanged { pid, .. } => ("FocusChanged", Some(*pid), None),
            NativeEvent::AppWindowsChanged { pid } => ("AppWindowsChanged", Some(*pid), None),
            NativeEvent::MovementStarted { pid } => ("MovementStarted", Some(*pid), None),
            NativeEvent::PidObserved { pid } => ("PidObserved", Some(*pid), None),
            NativeEvent::AppTerminated { pid } => ("AppTerminated", Some(*pid), None),
            NativeEvent::TitleObserved(id) => (
                "TitleObserved",
                self.process_id(WindowHandle::new(*id as isize)),
                Some(WindowHandle::new(*id as isize)),
            ),
            NativeEvent::TitleChanged(id) => (
                "TitleChanged",
                self.process_id(WindowHandle::new(*id as isize)),
                Some(WindowHandle::new(*id as isize)),
            ),
            NativeEvent::SpaceChanged => ("SpaceChanged", None, None),
            NativeEvent::RefreshTimerElapsed => ("RefreshTimerElapsed", None, None),
            NativeEvent::Suspended => ("Suspended", None, None),
            NativeEvent::ResumeWindowManagement => ("ResumeWindowManagement", None, None),
            NativeEvent::ScreenUnlocked => ("ScreenUnlocked", None, None),
            NativeEvent::MovementSettled { pid, .. } => ("MovementSettled", Some(*pid), None),
            NativeEvent::WindowMovedOrResized { pid } => ("WindowMovedOrResized", Some(*pid), None),
        };
        if let NativeEvent::FocusChanged { trace, .. } = &event {
            trace.stage("throttle_owner_delivery", None);
        }
        tracing::trace!(source_event, ?process_id, window_handle = ?window_handle, "Native event received by window server");
        match event {
            NativeEvent::Suspended => {
                if !self
                    .state
                    .borrow()
                    .suspended
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    tracing::info!(source_event, "Suspending window management");
                }
                self.state
                    .borrow()
                    .suspended
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            NativeEvent::ScreenUnlocked | NativeEvent::ResumeWindowManagement => {
                if self
                    .state
                    .borrow()
                    .suspended
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    tracing::info!(source_event, "Resuming window management");
                }
                self.state
                    .borrow()
                    .suspended
                    .store(false, std::sync::atomic::Ordering::Relaxed);
                if matches!(event, NativeEvent::ResumeWindowManagement) {
                    return;
                }
            }
            NativeEvent::FocusObserved { pid, trace } => {
                let _span = trace.span().entered();
                trace.stage("callback_owner_delivery", None);
                if self
                    .state
                    .borrow()
                    .suspended
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    tracing::debug!(
                        process_id = pid,
                        reason = "suspended",
                        "Focus callback suppressed"
                    );
                    return;
                }
                self.sources
                    .borrow()
                    .as_ref()
                    .expect("native sources installed")
                    .listener
                    .focus_observed(pid, trace);
                return;
            }
            NativeEvent::TitleObserved(id) => {
                self.sources
                    .borrow()
                    .as_ref()
                    .expect("native sources installed")
                    .listener
                    .title_observed(id);
                return;
            }
            _ => {}
        }
        if matches!(
            event,
            NativeEvent::ApplicationReady { .. }
                | NativeEvent::RefreshTimerElapsed
                | NativeEvent::ScreenUnlocked
                | NativeEvent::SpaceChanged
                | NativeEvent::AppWindowsChanged { .. }
                | NativeEvent::AppShown { .. }
                | NativeEvent::FocusChanged { .. }
        ) && let Err(error) = self.register_current_windows().await
        {
            tracing::warn!(source_event, ?process_id, window_handle = ?window_handle, operation = "register_current_windows", %error, "Failed to enumerate native window identities");
        }
        let request = self.process_event(event);
        if let Some(request) = request {
            self.schedule(request);
        }
    }

    pub(super) fn schedule(self: &Rc<Self>, request: WindowEvent) {
        if let WindowEvent::MovementSettled { pid, .. } = &request {
            self.emit(super::WindowNotification::MovementStopped { pid: *pid });
        }
        match request {
            WindowEvent::MovementStarted { pid } => {
                // Emit as notification so Compositor handles blocking.
                self.emit(super::WindowNotification::MovementStarted { pid });
            }
            WindowEvent::AppRemoved { pid } => {
                self.emit(super::WindowNotification::AppRemoved { pid })
            }
            request => {
                let ids: Vec<WindowHandle> = self.records.borrow().keys().copied().collect();
                let owner = Rc::downgrade(self);
                tokio::task::spawn_local(async move {
                    let Some(server) = owner.upgrade() else {
                        return;
                    };
                    if let Some(update) = read_update(&server, request, &ids).await {
                        server.emit(update);
                    }
                });
            }
        }
    }

    pub(super) fn emit(&self, update: super::WindowNotification) {
        self.state.borrow().emit(update);
    }
}

impl NativeState {
    pub(super) fn refresh_observers(&mut self, system: &SystemObservation) -> Vec<WindowEvent> {
        for pid in system.terminated_pids.iter().chain(&system.hidden_pids) {
            self.movement.remove(pid);
        }
        let visible_pids: HashSet<_> = system
            .apps
            .iter()
            .filter(|app| !app.listed.is_empty())
            .map(|app| app.pid)
            .collect();
        let pids: Vec<_> = self
            .observed_pids
            .union(&visible_pids)
            .copied()
            .filter(|pid| {
                !system.terminated_pids.contains(pid)
                    && !system.hidden_pids.contains(pid)
                    && !self.movement.contains_key(pid)
            })
            .collect();
        pids.into_iter()
            .map(|pid| self.record_movement(pid, false))
            .collect()
    }

    fn record_movement(&mut self, pid: i32, real_callback: bool) -> WindowEvent {
        let had_real = self.movement.get(&pid).is_some_and(|(_, _, had)| *had);
        let has_real = had_real || real_callback;
        let generation = self.next_timer_generation();
        let sender = self.sender.clone();
        let timer =
            crate::platform::macos::timers::Timer::once(MOVE_DEBOUNCE_INTERVAL, move || {
                let _ = sender.send(NativeEvent::MovementSettled { pid, generation });
            });
        self.movement.insert(pid, (generation, timer, has_real));
        WindowEvent::MovementStarted { pid }
    }
}

impl NativeWindowServer {
    pub(super) fn process_event(&self, event: NativeEvent) -> Option<WindowEvent> {
        if let NativeEvent::AppTerminated { pid } = &event {
            self.retire_app(*pid);
        }
        let mut state = self.state.borrow_mut();
        match event {
            NativeEvent::ApplicationReady { pid } => state
                .apps
                .contains_key(&pid)
                .then_some(WindowEvent::AppWindowsChanged { pid }),
            NativeEvent::AppHidden { pid } => {
                let previous = state.apps.insert(pid, false);
                if previous != Some(false) {
                    tracing::info!(
                        process_id = pid,
                        visible = false,
                        source_event = "app_hidden",
                        "Application visibility changed"
                    );
                }
                state.movement.remove(&pid);
                (previous != Some(false)).then_some(WindowEvent::AppRemoved { pid })
            }
            NativeEvent::AppShown { pid } => {
                let previous = state.apps.insert(pid, true);
                if previous != Some(true) {
                    tracing::info!(
                        process_id = pid,
                        visible = true,
                        source_event = "app_shown",
                        "Application visibility changed"
                    );
                }
                Some(WindowEvent::AppWindowsChanged { pid })
            }
            NativeEvent::SpaceChanged => Some(WindowEvent::SpaceChanged),
            NativeEvent::FocusChanged { pid, trace } => {
                trace.stage("focus_read_scheduled", None);
                Some(WindowEvent::FocusChanged { pid, trace })
            }
            NativeEvent::AppWindowsChanged { pid } => Some(WindowEvent::AppWindowsChanged { pid }),
            NativeEvent::RefreshTimerElapsed => Some(WindowEvent::RefreshTimerElapsed),
            NativeEvent::ScreenUnlocked => Some(WindowEvent::ScreenUnlocked),
            NativeEvent::MovementStarted { pid } => state
                .movement
                .contains_key(&pid)
                .then_some(WindowEvent::MovementStarted { pid }),
            NativeEvent::TitleChanged(id) => {
                let handle = dome_core::WindowHandle::new(id as isize);
                self.contains_window(handle)
                    .then_some(WindowEvent::TitleChanged(handle))
            }
            NativeEvent::MovementSettled { pid, generation } => {
                if state
                    .movement
                    .get(&pid)
                    .is_some_and(|(current, _, _)| *current == generation)
                {
                    let (_, _, has_real) = state.movement.remove(&pid).expect("current movement");
                    if has_real {
                        tracing::debug!(process_id = pid, generation, "Native movement settled");
                    } else {
                        tracing::trace!(
                            process_id = pid,
                            generation,
                            reason = "inventory_refresh",
                            "Synthetic movement settled"
                        );
                    }
                    Some(WindowEvent::MovementSettled { pid })
                } else {
                    tracing::trace!(
                        process_id = pid,
                        generation,
                        reason = "stale_generation",
                        "Movement settling event rejected"
                    );
                    None
                }
            }
            NativeEvent::WindowMovedOrResized { pid } => {
                if state.suspended.load(std::sync::atomic::Ordering::Relaxed)
                    || state.apps.get(&pid) != Some(&true)
                {
                    tracing::trace!(process_id = pid, suspended = state.suspended.load(std::sync::atomic::Ordering::Relaxed), visible = ?state.apps.get(&pid), reason = "suspended_or_hidden", "Native movement event rejected");
                    return None;
                }
                state.record_movement(pid, true);
                state.emit(WindowNotification::MovementStarted { pid });
                Some(WindowEvent::WindowMovedOrResized { pid })
            }
            NativeEvent::PidObserved { pid } => {
                if state.apps.contains_key(&pid) {
                    state.observed_pids.insert(pid);
                }
                None
            }
            NativeEvent::FocusObserved { .. }
            | NativeEvent::TitleObserved(_)
            | NativeEvent::Suspended
            | NativeEvent::ResumeWindowManagement => {
                unreachable!("owner handles coordination events before native state")
            }
            NativeEvent::AppTerminated { pid } => {
                let previous = state.apps.remove(&pid);
                state.movement.remove(&pid);
                (previous == Some(true)).then_some(WindowEvent::AppRemoved { pid })
            }
        }
    }
}

pub(in crate::platform::macos) fn send_native_event(
    sender: &EventSender<NativeEvent>,
    event: NativeEvent,
) {
    if sender.send(event).is_err() {
        tracing::debug!("Owner loop closed, event dropped");
    }
}

async fn read_update(
    server: &NativeWindowServer,
    request: WindowEvent,
    ids: &[WindowHandle],
) -> Option<super::WindowNotification> {
    Some(match request {
        WindowEvent::WindowMovedOrResized { pid } => {
            let app = server.read_app_windows(pid, ids).await?;
            for window in app.requested.into_values().filter(|window| window.valid) {
                server.emit(WindowNotification::ImmediateMovementObserved(
                    MovementObservation {
                        id: window.id,
                        pid: window.pid,
                        rect: window.rect,
                        minimized: window.minimized,
                        native_fullscreen: window.native_fullscreen,
                        corner_radius: window.corner_radius,
                        read_started_at: app.read_started_at,
                    },
                ));
            }
            return None;
        }
        WindowEvent::AppWindowsChanged { pid } => {
            super::WindowNotification::AppWindows(server.read_app_windows(pid, ids).await?)
        }
        WindowEvent::MovementSettled { pid } => {
            super::WindowNotification::PostMovementGeometryObserved {
                app: server.read_app_windows(pid, ids).await?,
            }
        }
        WindowEvent::RefreshTimerElapsed | WindowEvent::ScreenUnlocked => {
            super::WindowNotification::AllWindows(server.read_all_windows(ids).await)
        }
        WindowEvent::FocusChanged { pid, trace } => {
            use tracing::Instrument;
            trace.stage("focus_read_start", None);
            let started_at = Instant::now();
            let result = server.read_focus(pid, trace).instrument(trace.span()).await;
            tracing::trace!(stage = "focus_read_completion", origin = trace.origin, process_id = pid,
                window_handle = ?result.map(|(id, _)| id), started_at = ?trace.started_at,
                observation_age_ms = trace.started_at.elapsed().as_secs_f64() * 1000.0,
                read_duration_ms = started_at.elapsed().as_secs_f64() * 1000.0,
                found = result.is_some(), "Focus read completed");
            let (id, minimized) = result?;
            super::WindowNotification::Focus {
                id,
                minimized,
                trace,
            }
        }
        WindowEvent::SpaceChanged => {
            super::WindowNotification::NativeFullscreen(server.read_native_fullscreen().await?)
        }
        WindowEvent::TitleChanged(id) => super::WindowNotification::Title {
            id,
            title: server.read_title(id).await?,
        },
        WindowEvent::AppRemoved { pid } => super::WindowNotification::AppRemoved { pid },
        WindowEvent::MovementStarted { .. } => {
            unreachable!("MovementStarted is handled directly by schedule")
        }
    })
}
