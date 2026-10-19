use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use dome_core::{FractionalCoordinate, LimitObservation, Logical, PixelRect, WindowHandle};
use objc2_core_graphics::CGWindowID;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::platform::macos::EventSender;
use crate::platform::macos::accessibility::AccessibilityApplicationPool;
use crate::platform::macos::appkit::NativeServices;
pub(super) use compositor::Compositor;
use events::WindowEvent;
pub(super) use events::WindowNotification;
pub(in crate::platform::macos) use events::{NativeEvent, send_native_event};
use listeners::EventListener;
pub(super) use observations::{
    AppObservation, MovementObservation, NativeFullscreenObservation, SystemObservation,
    WindowMetadata, WindowObservation,
};
pub(in crate::platform::macos) use observations::{
    NativeAppObservation, NativeFocusedWindow, NativeWindowObservation,
};

pub(super) use native_registry::read_border_windows;
pub(super) use native_registry::{OrderedWindowSample, SampledWindow};

mod compositor;
#[cfg(test)]
pub(in crate::platform::macos) use compositor::tests as compositor_tests;
mod events;
mod listeners;
mod managed_windows;
mod native_registry;
pub(in crate::platform::macos) mod native_window_record;
mod observations;
mod operations;
pub(super) mod reconcile;
mod window_operations;
#[cfg(test)]
pub(in crate::platform::macos) use native_registry::test_windows::acquire_test_window;
#[cfg(test)]
pub(in crate::platform::macos) use window_operations::SimulatedWindowServer;

pub(in crate::platform::macos) enum ObservationInput {
    AcceptedVisible {
        rectangle: PixelRect<Logical>,
        constraint: Option<LimitObservation<Logical>>,
    },
    Restoration(PixelRect<Logical>),
    Minimization,
}

pub(in crate::platform::macos) struct NativeWindowServer {
    pub(super) state: Rc<RefCell<NativeState>>,
    applications: Arc<Mutex<AccessibilityApplicationPool>>,
    pub(in crate::platform::macos) native_services: Box<dyn NativeServices>,
    sources: RefCell<Option<NativeSources>>,
    pub(super) events: RefCell<Option<UnboundedReceiver<NativeEvent>>>,
    records: RefCell<HashMap<WindowHandle, native_window_record::NativeWindowRecord>>,
}

impl NativeWindowServer {
    pub(in crate::platform::macos) fn new(
        is_suspended: Arc<AtomicBool>,
        native_services: Box<dyn NativeServices>,
        sender: EventSender<NativeEvent>,
        events: UnboundedReceiver<NativeEvent>,
    ) -> (Rc<Self>, UnboundedReceiver<WindowNotification>) {
        let (state, notifications) = NativeState::new(is_suspended, sender);
        (
            Self::assemble(state, events, native_services),
            notifications,
        )
    }

    pub(super) fn assemble(
        state: Rc<RefCell<NativeState>>,
        events: UnboundedReceiver<NativeEvent>,
        native_services: Box<dyn NativeServices>,
    ) -> Rc<Self> {
        let applications = state.borrow().pool.clone();
        Rc::new(Self {
            applications,
            state,
            native_services,
            sources: RefCell::new(None),
            events: RefCell::new(Some(events)),
            records: RefCell::new(HashMap::new()),
        })
    }

    pub(in crate::platform::macos) fn close_applications(&self) -> Result<()> {
        let threads = self
            .applications
            .lock()
            .expect("Accessibility pool lock")
            .close();
        let failures = threads
            .into_iter()
            .filter_map(|thread| thread.join().err())
            .count();
        anyhow::ensure!(failures == 0, "{failures} Accessibility workers panicked");
        Ok(())
    }

    pub(in crate::platform::macos) fn contains_window(&self, window: WindowHandle) -> bool {
        self.records.borrow().contains_key(&window)
    }

    pub(in crate::platform::macos) fn process_id(&self, window: WindowHandle) -> Option<i32> {
        self.records.borrow().get(&window).map(|r| r.process_id)
    }

    pub(in crate::platform::macos) fn set_frame(
        &self,
        window: WindowHandle,
        rectangle: PixelRect<Logical>,
    ) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        tracing::trace!(window_handle = %window, process_id = record.process_id, operation = "set_frame", target_rectangle = ?rectangle, "Submitting native window request");
        record.application.set_frame(native, rectangle)
    }

    pub(in crate::platform::macos) fn hide_at(
        &self,
        window: WindowHandle,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        tracing::debug!(window_handle = %window, process_id = record.process_id, operation = "hide_at", parking_x = x.value(), parking_y = y.value(), "Submitting native window request");
        record.application.hide_at(native, x, y)
    }

    pub(in crate::platform::macos) fn minimize(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        tracing::debug!(window_handle = %window, process_id = record.process_id, operation = "minimize", result = "submitting", "Submitting native window request");
        record.application.minimize(native)
    }

    pub(in crate::platform::macos) fn unminimize(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        tracing::debug!(window_handle = %window, process_id = record.process_id, operation = "unminimize", result = "submitting", "Submitting native window request");
        record.application.unminimize(native)
    }

    pub(in crate::platform::macos) fn close(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        tracing::debug!(window_handle = %window, process_id = record.process_id, operation = "close", result = "submitting", "Submitting native window request");
        record.application.close(native)
    }

    pub(in crate::platform::macos) fn activate(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        let trace = dome_core::core_handle::FocusTrace::new(
            "selection_activation",
            Some(record.process_id as u32),
        );
        trace.stage("activation_submission", Some(window));
        tracing::debug!(window_handle = %window, process_id = record.process_id, operation = "activate", result = "submitting", "Submitting native window request");
        record.application.focus_window(native, trace)
    }

    pub(in crate::platform::macos) fn restore_frame(
        &self,
        window: WindowHandle,
        rectangle: PixelRect<Logical>,
    ) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        tracing::debug!(window_handle = %window, process_id = record.process_id, operation = "restore_frame", target_rectangle = ?rectangle, "Submitting native window request");
        record.application.restore_frame(native, rectangle)
    }

    pub(in crate::platform::macos) async fn sample_border_windows(
        &self,
    ) -> Result<OrderedWindowSample> {
        self.native_services.sample_border_windows().await
    }

    pub(in crate::platform::macos) fn stop_sources(&self) {
        tracing::debug!("Stopping native window event sources");
        self.sources.take();
    }

    pub(in crate::platform::macos) fn forget_window(&self, window: WindowHandle) -> Result<()> {
        if let Some(record) = self.records.borrow_mut().remove(&window) {
            tracing::debug!(window_handle = %window, process_id = record.process_id, operation = "forget_window", "Native record forgotten");
        }
        Ok(())
    }

    pub(in crate::platform::macos) fn request_app_windows(
        self: &Rc<Self>,
        pid: i32,
        windows: Vec<WindowHandle>,
    ) {
        let owner = Rc::downgrade(self);
        tokio::task::spawn_local(async move {
            let Some(server) = owner.upgrade() else {
                return;
            };
            if let Some(app) = server.read_app_windows(pid, &windows).await {
                server.emit(WindowNotification::AppWindows(app));
            }
        });
    }

    pub(in crate::platform::macos) fn request_border_sample(self: &Rc<Self>) {
        let owner = Rc::downgrade(self);
        tokio::task::spawn_local(async move {
            let Some(server) = owner.upgrade() else {
                return;
            };
            let sample = match server.sample_border_windows().await {
                Ok(sample) => Some(sample),
                Err(error) => {
                    tracing::trace!(%error, "Border sample unavailable");
                    None
                }
            };
            server.emit(WindowNotification::BorderSample(sample));
        });
    }

    pub(in crate::platform::macos) fn request_focus(self: &Rc<Self>) {
        let trace = dome_core::core_handle::FocusTrace::new("protection_expiry_poll", None);
        trace.stage("poll_requested", None);
        let owner = Rc::downgrade(self);
        tokio::task::spawn_local(async move {
            use tracing::Instrument;
            let Some(server) = owner.upgrade() else {
                return;
            };
            trace.stage("focus_read_start", None);
            let started_at = tokio::time::Instant::now();
            let result = server
                .read_focus_on_expiry(trace)
                .instrument(trace.span())
                .await;
            trace.stage("focus_read_completion", result.map(|(id, _)| id));
            tracing::trace!(origin = trace.origin, started_at = ?trace.started_at, read_duration_ms = started_at.elapsed().as_secs_f64() * 1000.0, found = result.is_some(), "Focus read completed");
            if let Some((id, minimized)) = result {
                let trace = dome_core::core_handle::FocusTrace {
                    process_id: server.process_id(id).map(|pid| pid as u32),
                    ..trace
                };
                server.emit(WindowNotification::Focus {
                    id,
                    minimized,
                    trace,
                });
            }
        });
    }

    pub(in crate::platform::macos) async fn install_sources(
        self: &Rc<Self>,
        processing: impl std::future::Future<Output = bool> + 'static,
    ) -> Result<()> {
        assert!(
            self.sources.borrow().is_none(),
            "native sources already installed"
        );
        let (sender, suspended) = {
            let state = self.state.borrow();
            (state.sender.clone(), state.suspended.clone())
        };
        let mut events = self
            .events
            .borrow_mut()
            .take()
            .expect("native sources installed once");
        self.sources.replace(Some(NativeSources {
            listener: EventListener::new(sender, suspended),
            receive: None,
        }));
        if let Err(error) = self.register_current_windows().await {
            self.sources.take();
            return Err(error);
        }
        self.refresh_all_observers();
        let owner = Rc::downgrade(self);
        let receive = tokio::task::spawn_local(async move {
            if !processing.await {
                return;
            }
            while let Some(event) = events.recv().await {
                let Some(server) = owner.upgrade() else { break };
                server.receive(event).await;
            }
        })
        .abort_handle();
        self.sources
            .borrow_mut()
            .as_mut()
            .expect("native sources installed")
            .receive = Some(receive);
        self.schedule(WindowEvent::RefreshTimerElapsed);
        Ok(())
    }
}

pub(super) struct NativeState {
    pub(super) pool: Arc<Mutex<AccessibilityApplicationPool>>,
    pub(super) suspended: Arc<AtomicBool>,
    pub(super) sender: EventSender<NativeEvent>,
    pub(super) notifications: EventSender<WindowNotification>,
    pub(super) apps: HashMap<i32, bool>,
    pub(super) observed_pids: std::collections::HashSet<i32>,
    pub(super) movement: HashMap<i32, (u64, crate::platform::macos::timers::Timer, bool)>,
    timer_generation: u64,
}

impl NativeState {
    pub(super) fn new(
        is_suspended: Arc<AtomicBool>,
        sender: EventSender<NativeEvent>,
    ) -> (Rc<RefCell<Self>>, UnboundedReceiver<WindowNotification>) {
        let (notifications, receiver) = EventSender::channel();
        (
            Rc::new(RefCell::new(Self {
                pool: Arc::new(Mutex::new(AccessibilityApplicationPool::default())),
                suspended: is_suspended,
                sender,
                notifications,
                apps: HashMap::new(),
                observed_pids: std::collections::HashSet::new(),
                movement: HashMap::new(),
                timer_generation: 0,
            })),
            receiver,
        )
    }

    pub(super) fn next_timer_generation(&mut self) -> u64 {
        self.timer_generation = self
            .timer_generation
            .checked_add(1)
            .expect("timer generations exhausted");
        self.timer_generation
    }

    pub(super) fn emit(&self, update: WindowNotification) {
        let _ = self.notifications.send(update);
    }
}

struct NativeSources {
    listener: EventListener,
    receive: Option<tokio::task::AbortHandle>,
}

impl Drop for NativeSources {
    fn drop(&mut self) {
        if let Some(receive) = &self.receive {
            receive.abort();
        }
    }
}
