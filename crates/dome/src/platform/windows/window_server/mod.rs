use crate::platform::windows::dispatcher::Dispatcher;
use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::win32::{DesktopShellCommand, DesktopShellHandle, NativeWindowOrder};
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
pub(in crate::platform::windows) use listeners::menu_selection_changes_workspace;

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

#[async_trait::async_trait(?Send)]
trait WindowServer {
    fn native_order(&self, order: WindowOrder) -> NativeWindowOrder;
    fn request_constraints(&self, windows: Vec<WindowHandle>);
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
    ) -> anyhow::Result<()>;
    fn activate(&self, id: WindowHandle) -> anyhow::Result<()>;
    fn read_current_focus(&self) -> Option<WindowHandle>;
    fn observe_movement(&self, id: WindowHandle) -> MovementObservation;
    async fn read_window(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<(WindowObservation, PixelRect<Physical>, MonitorHandle)>;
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

pub(super) struct NativeWindowServer {
    dispatcher: Arc<Dispatcher>,
    events: RefCell<NativeEventState>,
    registry: Rc<RefCell<NativeWindowRegistry>>,
    source: Rc<dyn WindowServer>,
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
    ) -> (Rc<Self>, UnboundedReceiver<WindowNotification>) {
        let (notifications, receiver) = tokio::sync::mpsc::unbounded_channel();
        let events = NativeEventState::new();
        let registry = Rc::new(RefCell::new(NativeWindowRegistry::new()));
        let server = Rc::new_cyclic(|owner| Self {
            dispatcher,
            source: Rc::new(operations::NativeWindowOperations {
                registry: registry.clone(),
                desktop_shell,
                native_commands: native_command_sender,
                owner: owner.clone(),
            }),
            registry,
            events: RefCell::new(events),
            notifications,
            owner: owner.clone(),
        });
        (server, receiver)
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
                for id in server.enumerate_windows() {
                    server.observe(WindowEvent::WindowCreated(id));
                }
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

impl NativeWindowServer {
    fn registry(&self) -> &Rc<RefCell<NativeWindowRegistry>> {
        &self.registry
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

    pub(in crate::platform::windows) async fn read_monitors(
        &self,
    ) -> anyhow::Result<
        Option<(
            Vec<dome_core::ReportedMonitor<Physical>>,
            dome_core::MonitorHandle,
        )>,
    > {
        self.source.read_monitors().await
    }

    pub(in crate::platform::windows) fn enumerate_windows(&self) -> Vec<WindowHandle> {
        let mut windows = Vec::new();
        if let Err(error) = handle::enum_windows(|window| {
            windows.push(self.register(crate::platform::windows::win32::window_handle(window)))
        }) {
            tracing::warn!(%error, operation = "EnumWindows", "Failed to enumerate windows");
        }
        tracing::debug!(
            operation = "enumerate_windows",
            window_count = windows.len(),
            "Native inventory enumeration completed"
        );
        windows
    }

    pub(in crate::platform::windows) fn request_constraints(&self, windows: Vec<WindowHandle>) {
        self.source.request_constraints(windows);
    }

    pub(in crate::platform::windows) fn place_window(
        &self,
        window: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
        landing_dpi: u32,
    ) -> std::time::Instant {
        let at = std::time::Instant::now();
        if let Err(error) = self
            .source
            .place_window(window, order, rectangle, landing_dpi)
        {
            tracing::warn!(window_handle = %window, %error, operation = "place_window", "Placement dispatch failed");
        }
        at
    }

    pub(in crate::platform::windows) fn move_offscreen(
        &self,
        window: WindowHandle,
    ) -> std::time::Instant {
        let at = std::time::Instant::now();
        self.source.move_offscreen(window);
        at
    }

    pub(in crate::platform::windows) fn minimize(
        &self,
        window: WindowHandle,
    ) -> std::time::Instant {
        let at = std::time::Instant::now();
        if let Err(error) = self.source.show_cmd(window, ShowCmd::Minimize) {
            tracing::warn!(window_handle = %window, %error, operation = "minimize", "Minimize dispatch failed but setter was called");
        }
        at
    }

    pub(in crate::platform::windows) fn unminimize(
        &self,
        window: WindowHandle,
    ) -> std::time::Instant {
        let at = std::time::Instant::now();
        if let Err(error) = self.source.show_cmd(window, ShowCmd::Restore) {
            tracing::warn!(window_handle = %window, %error, operation = "unminimize", "Restore dispatch failed but setter was called");
        }
        at
    }

    pub(in crate::platform::windows) fn close(&self, window: WindowHandle) -> anyhow::Result<()> {
        self.source.close(window)
    }

    pub(in crate::platform::windows) fn activate(
        &self,
        window: WindowHandle,
    ) -> anyhow::Result<()> {
        self.source.activate(window)
    }

    pub(in crate::platform::windows) fn read_current_focus(&self) -> Option<WindowHandle> {
        self.source.read_current_focus()
    }

    pub(in crate::platform::windows) fn set_z_order(
        &self,
        window: WindowHandle,
        order: WindowOrder,
    ) {
        self.source.set_z_order(window, order);
    }

    pub(in crate::platform::windows) fn is_topmost(&self, window: WindowHandle) -> Option<bool> {
        self.source.is_topmost(window)
    }

    pub(in crate::platform::windows) fn remove_tab(&self, window: WindowHandle) {
        self.source.remove_tab(window);
    }

    pub(in crate::platform::windows) fn forget_window(&self, window: WindowHandle) {
        self.registry.borrow_mut().forget(window);
    }

    pub(in crate::platform::windows) fn restore_window(
        &self,
        window: WindowHandle,
        rectangle: Option<PixelRect<Physical>>,
        unminimize: bool,
    ) {
        tracing::info!(window_handle = %window, operation = "shutdown_recovery", ?rectangle, unminimize, "Recovering native window on shutdown");
        if let Some(rect) = rectangle {
            self.source
                .set_position(window, WindowOrder::Unchanged, rect);
        }
        if unminimize && let Err(error) = self.source.show_cmd(window, ShowCmd::Restore) {
            tracing::warn!(window_handle = %window, %error, operation = "shutdown_restore", "Window restore on shutdown failed");
        }
    }

    pub(super) async fn read_window(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<(WindowObservation, PixelRect<Physical>, MonitorHandle)> {
        self.source.read_window(window_id).await.inspect_err(|error| {
            if !self.registry.borrow().contains(window_id) {
                tracing::debug!(window_handle = %window_id, %error, operation = "read_window", reason = "retired", "Obsolete window read failed");
            } else {
                tracing::warn!(window_handle = %window_id, %error, operation = "read_window", "Native window read failed");
            }
        })
    }

    fn observe_placement(self: &Rc<Self>, window_id: WindowHandle) {
        let server = self.clone();
        tokio::task::spawn_local(async move {
            let read_started_at = std::time::Instant::now();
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
        let inspect = self.window(window_id)?;
        let result = self
            .dispatcher
            .dispatch(move |marker| inspect.get_window_title(marker));
        Ok(result.await.inspect_err(|error| {
            tracing::warn!(window_handle = %window_id, operation = "read_title", %error, "Native title read dispatch failed");
        })?)
    }

    pub(super) async fn read_constraints(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<dome_core::LimitObservation<Physical>> {
        let inspect = self.window(window_id)?;
        let result = self
            .dispatcher
            .dispatch(move |marker| inspect.get_size_constraints(marker));
        Ok(result.await.inspect_err(|error| {
            tracing::warn!(window_handle = %window_id, operation = "read_constraints", %error, "Native constraint read dispatch failed");
        })?)
    }

    pub(super) fn discover(&self, native: WindowHandle) -> Option<WindowHandle> {
        use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
        if self.registry.borrow().contains(native) {
            return Some(native);
        }
        let handle = crate::platform::windows::win32::hwnd(native);
        let is_root = unsafe { GetAncestor(handle, GA_ROOT) } == handle && !handle.is_invalid();
        tracing::debug!(window_handle = %native, operation = "discover", is_root, "Native discovery classification");
        is_root.then(|| self.register(native))
    }

    fn register(&self, native: WindowHandle) -> WindowHandle {
        self.registry.borrow_mut().register(native)
    }

    fn window(&self, id: WindowHandle) -> anyhow::Result<handle::ExternalHwnd> {
        anyhow::ensure!(self.registry.borrow().contains(id), "Unknown window {id}");
        Ok(handle::ExternalHwnd::new(
            crate::platform::windows::win32::hwnd(id),
        ))
    }
}

#[cfg(test)]
mod placement_observation_tests {
    use super::tests::model::SimulatedWindowServer;
    use super::*;
    use std::time::Instant;

    fn server(
        source: Rc<SimulatedWindowServer>,
    ) -> (
        Rc<NativeWindowServer>,
        UnboundedReceiver<WindowNotification>,
    ) {
        let (notifications, receiver) = tokio::sync::mpsc::unbounded_channel();
        let server = Rc::new_cyclic(|owner| NativeWindowServer {
            dispatcher: Arc::new(Dispatcher::new()),
            events: RefCell::new(NativeEventState::new()),
            registry: Rc::new(RefCell::new(NativeWindowRegistry::new())),
            source,
            notifications,
            owner: owner.clone(),
        });
        (server, receiver)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn placement_observation_delivers_success_and_failure_asynchronously() {
        let source = Rc::new(SimulatedWindowServer::new());
        let frame = PixelRect::new(10, 20, 300, 200);
        let readable = source.spawn(frame);
        let unreadable = source.spawn(frame);
        source.set_readable(unreadable, false);
        let (server, mut receiver) = server(source);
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
        let (server, mut receiver) = server(source);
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
                    observed_at: std::time::Instant::now(),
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
