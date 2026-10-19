use crate::platform::windows::dispatcher::Dispatcher;
use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::win32::{DesktopShellCommand, DesktopShellHandle};
use dome_core::{MonitorHandle, Physical, PixelRect, WindowHandle};
use events::{NativeEvent, WindowEvent};
use native_registry::NativeWindowRegistry;
pub(super) use observations::{
    MovementObservation, NativeWindowState, PlacementObservation, WindowMetadata,
    WindowNotification, WindowObservation,
};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use timers::NativeEventState;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub(super) enum ObservationInput {
    AcceptedVisible(PixelRect<Physical>),
    Restoration(PixelRect<Physical>),
    Minimization,
}

pub(super) mod compositor;
mod events;
mod handle;
mod listeners;
mod native_registry;
pub(super) mod native_window_record;
mod observations;
mod operations;
pub(super) mod reconcile;
pub(super) mod timers;

#[cfg(test)]
pub(super) mod tests;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::platform::windows) enum WindowOrder {
    Topmost,
    NotTopmost,
    Unchanged,
}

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

pub(super) struct NativeSources {
    _event_hooks: listeners::EventHookHandle,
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

    pub(super) async fn install_sources(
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
                server.observe_enumerated_windows();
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
                        server.consume_event(event);
                    }
                    _ = async {
                        if let Some(deadline) = deadline { tokio::time::sleep_until(deadline).await; }
                        else { std::future::pending::<()>().await; }
                    } => {
                        let Some(server) = owner.upgrade() else { break; };
                        server.consume_elapsed_events();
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
    pub frame: PixelRect<Physical>,
    pub scale: f64,
}

impl NativeWindowServer {
    pub(in crate::platform::windows) fn contains_window(&self, window: WindowHandle) -> bool {
        self.registry.borrow().contains(window)
    }

    pub(in crate::platform::windows) fn registered_windows(&self) -> Vec<WindowHandle> {
        self.registry.borrow().registered_handles()
    }

    pub(in crate::platform::windows) fn request_constraints(&self, windows: Vec<WindowHandle>) {
        for window_id in windows {
            if !self.registry.borrow().eligible(window_id) {
                continue;
            }
            let owner = self.owner.clone();
            tokio::task::spawn_local(async move {
                let Some(server) = owner.upgrade() else {
                    return;
                };
                let result = server.source.read_constraints(window_id).await;
                if let Ok(constraints) = result
                    && server.registry.borrow().eligible(window_id)
                {
                    server.emit(WindowNotification::ConstraintsChanged {
                        window_id,
                        constraints,
                    });
                }
            });
        }
    }

    pub(in crate::platform::windows) fn forget_window(&self, window: WindowHandle) {
        self.registry.borrow_mut().forget(window);
    }

    pub(super) async fn read_window(&self, window_id: WindowHandle) -> anyhow::Result<WindowRead> {
        self.source.read_window(window_id).await.inspect_err(|error| {
            if !self.registry.borrow().contains(window_id) {
                tracing::debug!(window_handle = %window_id, %error, operation = "read_window", reason = "retired", "Obsolete window read failed");
            } else {
                tracing::warn!(window_handle = %window_id, %error, operation = "read_window", "Native window read failed");
            }
        })
    }

    pub(in crate::platform::windows) async fn read_placement(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<(PlacementObservation, dome_core::LimitObservation<Physical>)> {
        self.source.read_placement(window_id).await.inspect_err(|error| {
            if !self.registry.borrow().contains(window_id) {
                tracing::debug!(window_handle = %window_id, %error, operation = "read_placement", reason = "retired", "Obsolete placement read failed");
            } else {
                tracing::warn!(window_handle = %window_id, %error, operation = "read_placement", "Native placement read failed");
            }
        })
    }

    pub(super) async fn read_title(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<Option<String>> {
        self.source.read_title(window_id).await
    }

    pub(super) fn discover(&self, native: WindowHandle) -> Option<WindowHandle> {
        if self.registry.borrow().contains(native) {
            return Some(native);
        }
        let is_root = self.source.is_root(native);
        tracing::trace!(window_handle = %native, operation = "discover", is_root, "Native discovery classification");
        is_root.then(|| self.register(native))
    }

    fn observe_enumerated_windows(&self) {
        for window in self.source.enumerate_windows() {
            let window = self.register(window);
            self.observe(WindowEvent::WindowCreated(window));
        }
    }

    fn observe_placement(self: &Rc<Self>, window_id: WindowHandle) {
        let server = self.clone();
        tokio::task::spawn_local(async move {
            let read_started_at = tokio::time::Instant::now();
            let result = server.read_placement(window_id).await.ok();
            if let Some(notification) =
                server
                    .registry
                    .borrow()
                    .complete_placement(window_id, read_started_at, result)
            {
                server.emit(notification);
            }
        });
    }

    fn register(&self, native: WindowHandle) -> WindowHandle {
        self.registry.borrow_mut().register(native)
    }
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
    rectangle: PixelRect<Physical>,
    monitor: MonitorHandle,
    placement_context: PlacementContext,
}

#[async_trait::async_trait(?Send)]
pub(in crate::platform::windows) trait WindowOperations {
    fn enumerate_windows(&self) -> Vec<WindowHandle>;
    fn is_root(&self, window: WindowHandle) -> bool;
    async fn read_monitors(
        &self,
    ) -> anyhow::Result<
        Option<(
            Vec<dome_core::ReportedMonitor<Physical>>,
            dome_core::MonitorHandle,
        )>,
    >;
    fn set_position(&self, id: WindowHandle, z: WindowOrder, rect: PixelRect<Physical>);
    fn place_window(
        &self,
        id: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
        landing_dpi: u32,
        context: PlacementContext,
    ) -> anyhow::Result<()>;
    fn activate(&self, id: WindowHandle) -> anyhow::Result<()>;
    fn read_current_focus(&self) -> Option<(WindowHandle, Option<u32>)>;
    fn observe_movement(&self, id: WindowHandle) -> MovementObservation;
    async fn read_window(&self, id: WindowHandle) -> anyhow::Result<WindowRead>;
    async fn read_title(&self, id: WindowHandle) -> anyhow::Result<Option<String>>;
    async fn read_constraints(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<dome_core::LimitObservation<Physical>>;
    async fn read_placement(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<(PlacementObservation, dome_core::LimitObservation<Physical>)>;
    fn set_z_order(&self, id: WindowHandle, z: WindowOrder);
    fn is_topmost(&self, id: WindowHandle) -> Option<bool>;
    fn move_offscreen(&self, id: WindowHandle);
    fn show_cmd(&self, id: WindowHandle, command: ShowCmd) -> anyhow::Result<()>;
    fn close(&self, id: WindowHandle) -> anyhow::Result<()>;
    fn remove_tab(&self, id: WindowHandle);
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
        let before = Instant::now();
        local
            .run_until(async {
                server.observe_placement(readable);
                server.observe_placement(unreadable);
                assert!(matches!(
                    receiver.try_recv(),
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty)
                ));
            })
            .await;
        local.await;
        let after = Instant::now();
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
            assert!(before <= read_started_at && read_started_at <= after);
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
        local
            .run_until(async {
                for window in [hidden, cloaked, retired, minimized] {
                    server.register(window);
                    server.observe_placement(window);
                }
                let mut registry = server.registry.borrow_mut();
                registry.consume(&NativeEvent::WindowHidden(hidden));
                registry.consume(&NativeEvent::WindowCloaked(cloaked));
                registry.consume(&NativeEvent::WindowDestroyed(retired));
                registry.consume(&NativeEvent::WindowMinimized {
                    hwnd_id: minimized,
                    observed_at: tokio::time::Instant::now(),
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
