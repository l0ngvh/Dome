use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use dome_core::{FractionalCoordinate, Logical, PixelRect, WindowHandle};
use objc2_core_graphics::CGWindowID;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;
use tracing::Instrument;
use tracing::instrument::Instrumented;

use crate::platform::macos::EventSender;
use crate::platform::macos::accessibility::AccessibilityApplicationPool;
use crate::platform::macos::appkit::NativeServices;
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

pub(super) use monitors::{process_monitor_read, select_primary};
pub(super) use native_registry::read_border_windows;
pub(super) use native_registry::{OrderedWindowSample, SampledWindow};

mod events;
mod listeners;
mod managed_windows;
mod monitors;
mod native_registry;
mod native_window_record;
mod observations;
mod operations;
mod window_operations;
#[cfg(test)]
pub(in crate::platform::macos) use native_registry::test_windows::acquire_observed_window;
#[cfg(test)]
pub(in crate::platform::macos) use native_registry::test_windows::acquire_test_window;
#[cfg(test)]
pub(in crate::platform::macos) use native_registry::test_windows::observed_window;
#[cfg(test)]
pub(in crate::platform::macos) use window_operations::SimulatedWindowServer;

pub(in crate::platform::macos) struct NativeWindowServer {
    state: Rc<RefCell<NativeState>>,
    applications: Arc<Mutex<AccessibilityApplicationPool>>,
    native_services: Box<dyn NativeServices>,
    sources: RefCell<Option<NativeSources>>,
    events: RefCell<Option<UnboundedReceiver<Instrumented<NativeEvent>>>>,
    records: RefCell<HashMap<WindowHandle, native_window_record::NativeWindowRecord>>,
}

impl NativeWindowServer {
    pub(in crate::platform::macos) fn new(
        is_suspended: Arc<AtomicBool>,
        native_services: Box<dyn NativeServices>,
        sender: EventSender<NativeEvent>,
        events: UnboundedReceiver<Instrumented<NativeEvent>>,
    ) -> (
        Rc<Self>,
        UnboundedReceiver<Instrumented<WindowNotification>>,
    ) {
        let (state, notifications) = NativeState::new(is_suspended, sender);
        (
            Self::assemble(state, events, native_services),
            notifications,
        )
    }

    pub(in crate::platform::macos) async fn install_sources(self: &Rc<Self>) -> Result<()> {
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
        let server = Rc::downgrade(self);
        let receive = tokio::task::spawn_local(async move {
            while let Some(deadline) = server.upgrade().map(|server| server.deadline()) {
                tokio::select! {
                    event = events.recv() => {
                        let Some(event) = event else { break };
                        let Some(server) = server.upgrade() else { break };
                        let span = event.span().clone();
                        server
                            .receive(event.into_inner(), Instant::now())
                            .instrument(span)
                            .await;
                    }
                    () = async {
                        match deadline {
                            Some(deadline) => tokio::time::sleep_until(deadline).await,
                            None => std::future::pending().await,
                        }
                    } => {
                        let Some(server) = server.upgrade() else { break };
                        server.consume_elapsed_events(Instant::now());
                    }
                }
            }
        })
        .abort_handle();
        self.sources
            .borrow_mut()
            .as_mut()
            .expect("native sources installed")
            .receive = Some(receive);
        self.schedule(WindowEvent::RefreshTimerElapsed, Instant::now());
        Ok(())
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
        record.application.set_frame(native, rectangle)
    }

    /// Animation frames move the window without resizing it, because AppKit runs the application's
    /// resize and redraw path for every size write, even one that leaves the size unchanged.
    pub(in crate::platform::macos) fn set_animation_frame(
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
        record
            .application
            .set_position(native, rectangle.position())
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
        record.application.hide_at(native, x, y)
    }

    pub(in crate::platform::macos) fn minimize(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        record.application.minimize(native)
    }

    pub(in crate::platform::macos) fn unminimize(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        record.application.unminimize(native)
    }

    pub(in crate::platform::macos) fn close(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        record.application.close(native)
    }

    pub(in crate::platform::macos) fn activate(&self, window: WindowHandle) -> Result<()> {
        let native =
            CGWindowID::try_from(window.get()).map_err(|_| anyhow::anyhow!("invalid window id"))?;
        let records = self.records.borrow();
        let record = records
            .get(&window)
            .ok_or_else(|| anyhow::anyhow!("no native record for {window}"))?;
        let span = tracing::debug_span!("selection_activation", process_id = record.process_id);
        let _entered = span.enter();
        tracing::trace!(window_handle = %window, "Activation submitted");
        record.application.focus_window(native)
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
        record.application.restore_frame(native, rectangle)
    }

    pub(in crate::platform::macos) fn stop_sources(&self) {
        self.sources.take();
    }

    pub(in crate::platform::macos) fn forget_window(&self, window: WindowHandle) -> Result<()> {
        self.records.borrow_mut().remove(&window);
        Ok(())
    }

    pub(in crate::platform::macos) fn request_app_windows(
        self: &Rc<Self>,
        pid: i32,
        windows: Vec<WindowHandle>,
        now: Instant,
    ) {
        let server = Rc::downgrade(self);
        tokio::task::spawn_local(
            async move {
                let Some(server) = server.upgrade() else {
                    return;
                };
                if let Some(app) = server.read_app_windows(pid, &windows, now).await {
                    server.emit(WindowNotification::AppWindows(app));
                }
            }
            .in_current_span(),
        );
    }

    pub(in crate::platform::macos) fn request_border_sample(self: &Rc<Self>) {
        let server = Rc::downgrade(self);
        tokio::task::spawn_local(
            async move {
                let Some(server) = server.upgrade() else {
                    return;
                };
                let sample = match server.sample_border_windows().await {
                    Ok(sample) => Some(sample),
                    Err(error) => {
                        tracing::warn!(%error, "Border sample read failed");
                        None
                    }
                };
                server.emit(WindowNotification::BorderSample(sample));
            }
            .in_current_span(),
        );
    }

    pub(in crate::platform::macos) fn request_focus(self: &Rc<Self>) {
        let span =
            tracing::debug_span!("protection_expiry_poll", process_id = tracing::field::Empty);
        let _entered = span.enter();
        tracing::trace!("Focus poll requested");
        let server = Rc::downgrade(self);
        tokio::task::spawn_local(
            async move {
                let Some(server) = server.upgrade() else {
                    return;
                };
                tracing::trace!("Focus read started");
                let result = server.read_focus_on_expiry().await;
                match result {
                    Some((window, _)) => {
                        tracing::trace!(window_handle = %window, "Focus read finished")
                    }
                    None => tracing::trace!("Focus read finished"),
                }
                if let Some((id, minimized)) = result {
                    server.emit(WindowNotification::Focus { id, minimized });
                }
            }
            .in_current_span(),
        );
    }

    fn assemble(
        state: Rc<RefCell<NativeState>>,
        events: UnboundedReceiver<Instrumented<NativeEvent>>,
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

    fn process_id(&self, window: WindowHandle) -> Option<i32> {
        self.records.borrow().get(&window).map(|r| r.process_id)
    }

    async fn sample_border_windows(&self) -> Result<OrderedWindowSample> {
        self.native_services.sample_border_windows().await
    }
}

struct NativeState {
    pool: Arc<Mutex<AccessibilityApplicationPool>>,
    suspended: Arc<AtomicBool>,
    sender: EventSender<NativeEvent>,
    notifications: EventSender<WindowNotification>,
    apps: HashMap<i32, bool>,
    observed_pids: std::collections::HashSet<i32>,
    /// Movement settling deadline and whether a native callback reported movement, per process
    /// ID. A `None` deadline means movement is recorded but its settling deadline is not set yet.
    movement: HashMap<i32, (Option<Instant>, bool)>,
}

impl NativeState {
    fn new(
        is_suspended: Arc<AtomicBool>,
        sender: EventSender<NativeEvent>,
    ) -> (
        Rc<RefCell<Self>>,
        UnboundedReceiver<Instrumented<WindowNotification>>,
    ) {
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
            })),
            receiver,
        )
    }

    fn emit(&self, update: WindowNotification) {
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
