use crate::platform::windows::dispatcher::Dispatcher;
use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::win32::{DesktopShellCommand, DesktopShellHandle};
use dome_core::{MonitorHandle, Physical, PixelRect, WindowHandle};
use events::{NativeEvent, WindowEvent};
use native_registry::NativeWindowRegistry;
pub(super) use observations::{
    MovementObservation, PlacementObservation, WindowMetadata, WindowNotification,
};
use observations::{NativeWindowState, WindowObservation};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use timers::NativeEventState;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::platform::windows) enum WindowOrder {
    Topmost,
    NotTopmost,
    Unchanged,
}

pub(super) mod compositor;
mod events;
mod handle;
mod listeners;
mod native_registry;
mod native_window_record;
mod observations;
mod operations;
mod timers;

#[cfg(test)]
pub(super) mod tests;

#[derive(Debug, Clone, Copy)]
pub(in crate::platform::windows) enum ShowCmd {
    Restore,
    Minimize,
}

pub(super) struct NativeWindowServer {
    events: RefCell<NativeEventState>,
    registry: Rc<RefCell<NativeWindowRegistry>>,
    source: Rc<dyn WindowOperations>,
    notifications: UnboundedSender<WindowNotification>,
    owner: Weak<Self>,
}

impl NativeWindowServer {
    pub(super) fn new(
        native_command_sender: UnboundedSender<DesktopShellCommand>,
        desktop_shell: DesktopShellHandle,
        dispatcher: Arc<Dispatcher>,
    ) -> (
        Rc<Self>,
        Rc<dyn WindowOperations>,
        UnboundedReceiver<WindowNotification>,
    ) {
        let (notifications, receiver) = tokio::sync::mpsc::unbounded_channel();
        let events = NativeEventState::new();
        let registry = Rc::new(RefCell::new(NativeWindowRegistry::new()));
        let source = Rc::new(operations::NativeWindowOperations {
            dispatcher,
            desktop_shell,
            native_commands: native_command_sender,
        });
        let server = Rc::new_cyclic(|owner| Self {
            source: source.clone(),
            registry,
            events: RefCell::new(events),
            notifications,
            owner: owner.clone(),
        });
        (server, source, receiver)
    }

    async fn install_sources(
        &self,
        shutdown: EventSender<BackgroundCommand>,
        processing: impl std::future::Future<Output = bool> + 'static,
    ) -> anyhow::Result<NativeSources> {
        let (native_sender, mut native_events) = EventSender::channel();
        let event_hooks = listeners::start_event_hooks(native_sender, shutdown).await?;
        let owner = self.owner.clone();
        tokio::task::spawn_local(async move {
            if !processing.await {
                return;
            }
            if let Some(server) = owner.upgrade() {
                server.observe_enumerated_windows(tokio::time::Instant::now());
            }
            loop {
                let deadline = match owner.upgrade() {
                    Some(server) => server.events.borrow().deadline(),
                    None => break,
                };
                tokio::select! {
                    event = native_events.recv() => {
                        let Some(event) = event else { break; };
                        let Some(server) = owner.upgrade() else { break; };
                        server.consume_event(event, tokio::time::Instant::now());
                    }
                    _ = async {
                        if let Some(deadline) = deadline { tokio::time::sleep_until(deadline).await; }
                        else { std::future::pending::<()>().await; }
                    } => {
                        let Some(server) = owner.upgrade() else { break; };
                        server.consume_elapsed_events(tokio::time::Instant::now());
                    }
                }
            }
        });
        Ok(NativeSources {
            _event_hooks: event_hooks,
        })
    }
}

pub(in crate::platform::windows) struct ReportedFrame {
    pub(super) frame: PixelRect<Physical>,
    pub(super) scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PlacementContext {
    dpi_awareness: isize,
    invisible_border: (i32, i32, i32, i32),
}

impl Default for PlacementContext {
    fn default() -> Self {
        Self {
            dpi_awareness: windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2.0
                as isize,
            invisible_border: (0, 0, 0, 0),
        }
    }
}

pub(super) struct WindowRead {
    observation: WindowObservation,
    elevated: bool,
    rectangle: PixelRect<Physical>,
    monitor: MonitorHandle,
    placement_context: PlacementContext,
}

#[derive(Debug)]
pub(super) enum NativeWindowFailure {
    InvalidWindowHandle,
    Inconclusive(anyhow::Error),
}

#[async_trait::async_trait(?Send)]
pub(in crate::platform::windows) trait WindowOperations {
    fn enumerate_windows(&self) -> Vec<WindowHandle>;
    fn observe_gate(&self, window: WindowHandle) -> observations::GateObservation;
    async fn read_monitors(
        &self,
    ) -> anyhow::Result<
        Option<(
            Vec<dome_core::ReportedMonitor<Physical>>,
            dome_core::MonitorHandle,
        )>,
    >;
    fn is_window(&self, id: WindowHandle) -> bool;
    fn set_position(&self, id: WindowHandle, z: WindowOrder, rect: PixelRect<Physical>);
    fn place_window(
        &self,
        id: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
        landing_dpi: u32,
        context: PlacementContext,
    ) -> NativeWindowResult<()>;
    fn activate(&self, id: WindowHandle) -> NativeWindowResult<()>;
    fn read_current_focus(&self) -> Option<(WindowHandle, Option<u32>)>;
    fn observe_movement(&self, id: WindowHandle, now: tokio::time::Instant) -> MovementObservation;
    async fn read_window(&self, id: WindowHandle) -> NativeWindowResult<WindowRead>;
    async fn read_title(&self, id: WindowHandle) -> NativeWindowResult<Option<String>>;
    async fn read_constraints(
        &self,
        id: WindowHandle,
    ) -> NativeWindowResult<dome_core::LimitObservation<Physical>>;
    async fn read_placement(
        &self,
        id: WindowHandle,
    ) -> NativeWindowResult<(PlacementObservation, dome_core::LimitObservation<Physical>)>;
    fn set_z_order(&self, id: WindowHandle, z: WindowOrder) -> NativeWindowResult<()>;
    fn is_topmost(&self, id: WindowHandle) -> NativeWindowResult<bool>;
    fn move_offscreen(&self, id: WindowHandle) -> NativeWindowResult<()>;
    fn show_cmd(&self, id: WindowHandle, command: ShowCmd) -> NativeWindowResult<()>;
    fn close(&self, id: WindowHandle) -> NativeWindowResult<()>;
    fn remove_tab(&self, id: WindowHandle);
}

impl std::fmt::Display for NativeWindowFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidWindowHandle => formatter.write_str("invalid window handle"),
            Self::Inconclusive(error) => error.fmt(formatter),
        }
    }
}

type NativeWindowResult<T> = Result<T, NativeWindowFailure>;

enum ObservationInput {
    AcceptedVisible(PixelRect<Physical>),
    Restoration(PixelRect<Physical>),
    Minimization,
}

struct NativeSources {
    _event_hooks: listeners::EventHookHandle,
}

impl NativeWindowServer {
    fn contains_window(&self, window: WindowHandle) -> bool {
        self.registry.borrow().contains(window)
    }

    fn registered_windows(&self) -> Vec<WindowHandle> {
        self.registry.borrow().registered_handles()
    }

    fn request_constraints(&self, windows: Vec<WindowHandle>) {
        for window_id in windows {
            if !self.registry.borrow().eligible(window_id) {
                continue;
            }
            let owner = self.owner.clone();
            tokio::task::spawn_local(async move {
                let Some(server) = owner.upgrade() else {
                    return;
                };
                match server.source.read_constraints(window_id).await {
                    Ok(constraints) if server.registry.borrow().eligible(window_id) => {
                        server.emit(WindowNotification::ConstraintsChanged {
                            window_id,
                            constraints,
                        });
                    }
                    Err(failure) => {
                        server.handle_native_failure(window_id, failure, "read_constraints")
                    }
                    _ => {}
                }
            });
        }
    }

    fn retire_native(&self, window: WindowHandle) {
        self.events.borrow_mut().retire(window);
        if self.registry.borrow_mut().retire(window) {
            self.emit(WindowNotification::WindowRemoved(window));
        }
    }

    fn retire_if_invalid(&self, window: WindowHandle) {
        if self.source.is_window(window) {
            tracing::trace!(window_handle = %window, operation = "retire_if_invalid", result = "retained", "Native identity remains valid after failed operation");
            return;
        }
        self.retire_native(window);
    }

    fn handle_native_failure(
        &self,
        window: WindowHandle,
        failure: NativeWindowFailure,
        operation: &'static str,
    ) {
        match failure {
            NativeWindowFailure::InvalidWindowHandle => self.retire_if_invalid(window),
            NativeWindowFailure::Inconclusive(error) => {
                if !self.registry.borrow().contains(window) {
                    tracing::debug!(window_handle = %window, %error, operation, reason = "retired", "Obsolete native operation failed");
                } else {
                    tracing::warn!(window_handle = %window, %error, operation, "Native window operation failed inconclusively");
                }
            }
        }
    }

    async fn read_window(&self, window_id: WindowHandle) -> Option<WindowRead> {
        match self.source.read_window(window_id).await {
            Ok(read) => Some(read),
            Err(failure) => {
                self.handle_native_failure(window_id, failure, "read_window");
                None
            }
        }
    }

    async fn read_placement(
        &self,
        window_id: WindowHandle,
    ) -> Option<(PlacementObservation, dome_core::LimitObservation<Physical>)> {
        match self.source.read_placement(window_id).await {
            Ok(read) => Some(read),
            Err(failure) => {
                self.handle_native_failure(window_id, failure, "read_placement");
                None
            }
        }
    }

    async fn read_title(&self, window_id: WindowHandle) -> Option<Option<String>> {
        match self.source.read_title(window_id).await {
            Ok(title) => Some(title),
            Err(failure) => {
                self.handle_native_failure(window_id, failure, "read_title");
                None
            }
        }
    }

    fn promote_if_eligible(&self, native: WindowHandle) -> bool {
        if self.registry.borrow().is_reported(native) {
            return true;
        }
        let observation = self.source.observe_gate(native);
        if let Some(notification) = self
            .registry
            .borrow_mut()
            .promote(observation, std::process::id())
        {
            self.emit(notification);
            true
        } else {
            false
        }
    }

    fn forward_focus_after_promotion(&self, window: WindowHandle, origin: &'static str) {
        let current_focus = self.source.read_current_focus();
        if current_focus.is_some_and(|(focused, _)| focused == window) {
            let trace = dome_core::core_handle::FocusTrace::new(
                origin,
                current_focus.and_then(|(_, process)| process),
            );
            if let Some(notification) = self.registry.borrow_mut().observe_focus(window, trace) {
                self.emit(notification);
            }
        } else if let Some(notification) = self.registry.borrow_mut().take_applicable_focus(window)
        {
            self.emit(notification);
        }
    }

    fn observe_enumerated_windows(&self, now: tokio::time::Instant) {
        for window in self.source.enumerate_windows() {
            let window = self.register(window);
            if self.promote_if_eligible(window) {
                self.forward_focus_after_promotion(window, "startup_foreground_read");
                self.observe(WindowEvent::WindowCreated(window), now);
            }
        }
    }

    fn observe_placement(self: &Rc<Self>, window_id: WindowHandle, now: tokio::time::Instant) {
        let server = self.clone();
        tokio::task::spawn_local(async move {
            let result = server.read_placement(window_id).await;
            if let Some(notification) = server
                .registry
                .borrow()
                .complete_placement(window_id, now, result)
            {
                server.emit(notification);
            }
        });
    }

    fn register(&self, native: WindowHandle) -> WindowHandle {
        self.registry.borrow_mut().register(native)
    }
}

impl NativeWindowServer {
    fn registry(&self) -> &RefCell<NativeWindowRegistry> {
        &self.registry
    }
}

#[cfg(test)]
mod placement_observation_tests {
    use super::tests::model::SimulatedWindowServer;
    use super::*;
    use tokio::time::Instant;

    enum FailingControl {
        TopmostRead,
        ZOrder,
        Offscreen,
        Placement,
    }

    fn run_failing_control(
        operations: &dyn WindowOperations,
        window: WindowHandle,
        control: FailingControl,
    ) -> NativeWindowResult<()> {
        match control {
            FailingControl::TopmostRead => operations.is_topmost(window).map(|_| ()),
            FailingControl::ZOrder => operations.set_z_order(window, WindowOrder::NotTopmost),
            FailingControl::Offscreen => operations.move_offscreen(window),
            FailingControl::Placement => operations.place_window(
                window,
                WindowOrder::Unchanged,
                PixelRect::new(20, 30, 320, 210),
                96,
                PlacementContext::default(),
            ),
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn invalid_control_failures_retire_inventory_once() {
        for control in [
            FailingControl::TopmostRead,
            FailingControl::ZOrder,
            FailingControl::Offscreen,
            FailingControl::Placement,
        ] {
            let source = Rc::new(SimulatedWindowServer::new());
            let window = source.spawn(PixelRect::new(10, 20, 300, 200));
            let (server, operations, mut receiver) = super::tests::simulated_server(source);
            server.register(window);
            assert!(server.promote_if_eligible(window));
            receiver.try_recv().unwrap();
            operations.close(window).unwrap();

            let failure = run_failing_control(operations.as_ref(), window, control).unwrap_err();
            server.handle_native_failure(window, failure, "test_control");
            assert!(matches!(
                receiver.try_recv().unwrap(),
                WindowNotification::WindowRemoved(removed) if removed == window
            ));
            assert!(!server.contains_window(window));

            let failure = operations.is_topmost(window).unwrap_err();
            server.handle_native_failure(window, failure, "test_control_repeat");
            assert!(receiver.try_recv().is_err());
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn inconclusive_control_failures_retain_inventory() {
        for control in [
            FailingControl::TopmostRead,
            FailingControl::ZOrder,
            FailingControl::Offscreen,
            FailingControl::Placement,
        ] {
            let source = Rc::new(SimulatedWindowServer::new());
            let window = source.spawn(PixelRect::new(10, 20, 300, 200));
            let (server, operations, mut receiver) = super::tests::simulated_server(source.clone());
            server.register(window);
            assert!(server.promote_if_eligible(window));
            receiver.try_recv().unwrap();
            source.set_readable(window, false);

            let failure = run_failing_control(operations.as_ref(), window, control).unwrap_err();
            assert!(matches!(failure, NativeWindowFailure::Inconclusive(_)));
            server.handle_native_failure(window, failure, "test_control");
            assert!(server.contains_window(window));
            assert!(receiver.try_recv().is_err());
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn failed_read_of_invalid_native_identity_retires_inventory_once() {
        let source = Rc::new(SimulatedWindowServer::new());
        let window = source.spawn(PixelRect::new(10, 20, 300, 200));
        let (server, operations, mut receiver) = super::tests::simulated_server(source);
        server.register(window);
        assert!(server.promote_if_eligible(window));
        assert!(matches!(
            receiver.try_recv().unwrap(),
            WindowNotification::Tracked { window_id, .. } if window_id == window
        ));

        operations.close(window).unwrap();
        assert!(server.read_placement(window).await.is_none());
        assert!(matches!(
            receiver.try_recv().unwrap(),
            WindowNotification::WindowRemoved(removed) if removed == window
        ));
        assert!(!server.contains_window(window));

        assert!(server.read_placement(window).await.is_none());
        assert!(receiver.try_recv().is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn inconclusive_native_failure_retains_inventory() {
        let source = Rc::new(SimulatedWindowServer::new());
        let window = source.spawn(PixelRect::new(10, 20, 300, 200));
        let (server, _, mut receiver) = super::tests::simulated_server(source);
        server.register(window);
        assert!(server.promote_if_eligible(window));
        receiver.try_recv().unwrap();

        server.handle_native_failure(
            window,
            NativeWindowFailure::Inconclusive(anyhow::anyhow!("access denied")),
            "test_read",
        );

        assert!(server.contains_window(window));
        assert!(receiver.try_recv().is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn placement_observation_delivers_success_and_failure_asynchronously() {
        let source = Rc::new(SimulatedWindowServer::new());
        let frame = PixelRect::new(10, 20, 300, 200);
        let readable = source.spawn(frame);
        let unreadable = source.spawn(frame);
        source.set_readable(unreadable, false);
        let (server, _, mut receiver) = super::tests::simulated_server(source);
        server.register(readable);
        server.register(unreadable);
        let local = tokio::task::LocalSet::new();
        let now = Instant::now();
        local
            .run_until(async {
                server.observe_placement(readable, now);
                server.observe_placement(unreadable, now);
                assert!(matches!(
                    receiver.try_recv(),
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty)
                ));
            })
            .await;
        local.await;
        let mut successes = 0;
        let mut failures = 0;
        while let Ok(notification) = receiver.try_recv() {
            let WindowNotification::PlacementChanged {
                window_id,
                read_started_at,
                placement,
                constraints,
            } = notification
            else {
                panic!("unexpected notification {notification:?}");
            };
            assert_eq!(read_started_at, now);
            if window_id == readable {
                assert!(matches!(
                    placement,
                    Some(PlacementObservation::Visible { rect, .. }) if rect == frame
                ));
                assert!(constraints.is_some());
                successes += 1;
            } else {
                assert_eq!(window_id, unreadable);
                assert!(placement.is_none());
                assert!(constraints.is_none());
                failures += 1;
            }
        }
        assert_eq!((successes, failures), (1, 1));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn placement_observation_uses_current_native_eligibility_and_minimization() {
        let source = Rc::new(SimulatedWindowServer::new());
        let frame = PixelRect::new(10, 20, 300, 200);
        let hidden = source.spawn(frame);
        let cloaked = source.spawn(frame);
        let retired = source.spawn(frame);
        let minimized = source.spawn(frame);
        let (server, _, mut receiver) = super::tests::simulated_server(source);
        let local = tokio::task::LocalSet::new();
        let now = Instant::now();
        local
            .run_until(async {
                for window in [hidden, cloaked, retired, minimized] {
                    server.register(window);
                    server.observe_placement(window, now);
                }
                let mut registry = server.registry.borrow_mut();
                registry.consume(&NativeEvent::WindowHidden(hidden));
                registry.consume(&NativeEvent::WindowCloaked(cloaked));
                registry.consume(&NativeEvent::WindowDestroyed(retired));
                registry.consume(&NativeEvent::WindowMinimized {
                    hwnd_id: minimized,
                    observed_at: now,
                });
            })
            .await;
        local.await;
        assert!(matches!(
            receiver.try_recv().unwrap(),
            WindowNotification::PlacementChanged {
                window_id,
                placement: Some(PlacementObservation::Minimized),
                constraints: Some(_),
                ..
            } if window_id == minimized
        ));
        assert!(matches!(
            receiver.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
    }
}
