use crate::platform::windows::dispatcher::Dispatcher;
use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::win32::DesktopShellHandle;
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
use tracing::Instrument;
use tracing::instrument::Instrumented;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::platform::windows) enum WindowOrder {
    Topmost,
    NotTopmost,
    Unchanged,
}

mod events;
mod handle;
mod listeners;
mod monitors;
mod native_registry;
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
    notifications: UnboundedSender<Instrumented<WindowNotification>>,
    weak_self: Weak<Self>,
}

impl NativeWindowServer {
    pub(super) fn new(
        desktop_shell: DesktopShellHandle,
        dispatcher: Arc<Dispatcher>,
    ) -> (
        Rc<Self>,
        UnboundedReceiver<Instrumented<WindowNotification>>,
    ) {
        let (notifications, receiver) = tokio::sync::mpsc::unbounded_channel();
        let events = NativeEventState::new();
        let registry = Rc::new(RefCell::new(NativeWindowRegistry::new()));
        let source = Rc::new(operations::NativeWindowOperations {
            dispatcher,
            desktop_shell,
        });
        let server = Rc::new_cyclic(|weak_self| Self {
            source,
            registry,
            events: RefCell::new(events),
            notifications,
            weak_self: weak_self.clone(),
        });
        (server, receiver)
    }

    pub(in crate::platform::windows) async fn install_sources(
        &self,
        shutdown: EventSender<BackgroundCommand>,
    ) -> anyhow::Result<NativeSources> {
        let (native_sender, mut native_events) = EventSender::channel();
        let event_hooks = listeners::start_event_hooks(native_sender, shutdown).await?;
        let server = self.weak_self.clone();
        tokio::task::spawn_local(async move {
            if let Some(server) = server.upgrade() {
                server.observe_enumerated_windows(tokio::time::Instant::now());
            }
            loop {
                let deadline = match server.upgrade() {
                    Some(server) => server.events.borrow().deadline(),
                    None => break,
                };
                tokio::select! {
                    event = native_events.recv() => {
                        let Some(event) = event else { break; };
                        let Some(server) = server.upgrade() else { break; };
                        let span = event.span().clone();
                        span.in_scope(|| server.consume_event(event.into_inner(), tokio::time::Instant::now()));
                    }
                    _ = async {
                        if let Some(deadline) = deadline { tokio::time::sleep_until(deadline).await; }
                        else { std::future::pending::<()>().await; }
                    } => {
                        let Some(server) = server.upgrade() else { break; };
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

pub(in crate::platform::windows) struct NativeSources {
    _event_hooks: listeners::EventHookHandle,
}

impl NativeWindowServer {
    pub(in crate::platform::windows) fn contains_window(&self, window: WindowHandle) -> bool {
        self.registry.borrow().contains(window)
    }

    pub(in crate::platform::windows) fn eligible(&self, window: WindowHandle) -> bool {
        self.registry.borrow().eligible(window)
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

    pub(in crate::platform::windows) fn set_position(
        &self,
        window: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
    ) {
        self.source.set_position(window, order, rectangle);
    }

    pub(in crate::platform::windows) fn place_window(
        &self,
        window: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
        landing_dpi: u32,
        dpi_awareness: isize,
        invisible_border: (i32, i32, i32, i32),
    ) -> anyhow::Result<()> {
        self.source.place_window(
            window,
            order,
            rectangle,
            landing_dpi,
            dpi_awareness,
            invisible_border,
        )
    }

    pub(in crate::platform::windows) fn activate(
        &self,
        window: WindowHandle,
    ) -> anyhow::Result<()> {
        self.source.activate(window)
    }

    pub(in crate::platform::windows) fn read_current_focus(
        &self,
    ) -> Option<(WindowHandle, Option<u32>)> {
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

    pub(in crate::platform::windows) fn move_offscreen(&self, window: WindowHandle) {
        self.source.move_offscreen(window);
    }

    pub(in crate::platform::windows) fn show_cmd(
        &self,
        window: WindowHandle,
        command: ShowCmd,
    ) -> anyhow::Result<()> {
        self.source.show_cmd(window, command)
    }

    pub(in crate::platform::windows) fn close(&self, window: WindowHandle) -> anyhow::Result<()> {
        self.source.close(window)
    }

    pub(in crate::platform::windows) fn remove_tab(&self, window: WindowHandle) {
        self.source.remove_tab(window);
    }

    pub(in crate::platform::windows) fn registered_windows(&self) -> Vec<WindowHandle> {
        self.registry.borrow().registered_handles()
    }

    pub(in crate::platform::windows) fn request_constraints(&self, windows: Vec<WindowHandle>) {
        for window_id in windows {
            if !self.registry.borrow().eligible(window_id) {
                continue;
            }
            let server = self.weak_self.clone();
            tokio::task::spawn_local(
                async move {
                    let Some(server) = server.upgrade() else {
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
                }
                .in_current_span(),
            );
        }
    }

    pub(in crate::platform::windows) fn forget_window(&self, window: WindowHandle) {
        self.registry.borrow_mut().forget(window);
    }

    pub(in crate::platform::windows) fn observe_placement(
        self: &Rc<Self>,
        window_id: WindowHandle,
        now: tokio::time::Instant,
    ) {
        let server = self.clone();
        tokio::task::spawn_local(
            async move {
                let result = server.read_placement(window_id).await.ok();
                if let Some(notification) = server
                    .registry
                    .borrow()
                    .complete_placement(window_id, now, result)
                {
                    server.emit(notification);
                }
            }
            .in_current_span(),
        );
    }

    async fn read_window(&self, window_id: WindowHandle) -> anyhow::Result<WindowRead> {
        self.source.read_window(window_id).await.inspect_err(|error| {
            if !self.registry.borrow().contains(window_id) {
                tracing::debug!(window_handle = %window_id, %error, "Window read failed for destroyed window");
            } else {
                tracing::warn!(window_handle = %window_id, %error, "Native window read failed");
            }
        })
    }

    async fn read_placement(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<(PlacementObservation, dome_core::LimitObservation<Physical>)> {
        self.source.read_placement(window_id).await.inspect_err(|error| {
            if !self.registry.borrow().contains(window_id) {
                tracing::debug!(window_handle = %window_id, %error, "Placement read failed for destroyed window");
            } else {
                tracing::warn!(window_handle = %window_id, %error, "Native placement read failed");
            }
        })
    }

    async fn read_title(&self, window_id: WindowHandle) -> anyhow::Result<Option<String>> {
        self.source.read_title(window_id).await
    }

    fn discover(&self, native: WindowHandle) -> Option<WindowHandle> {
        if self.registry.borrow().contains(native) {
            return Some(native);
        }
        let is_root = self.source.is_root(native);
        is_root.then(|| self.register(native))
    }

    fn observe_enumerated_windows(&self, now: tokio::time::Instant) {
        for window in self.source.enumerate_windows() {
            let window = self.register(window);
            self.observe(WindowEvent::WindowCreated(window), now);
        }
    }

    fn register(&self, native: WindowHandle) -> WindowHandle {
        self.registry.borrow_mut().register(native)
    }
}

struct WindowRead {
    observation: WindowObservation,
    rectangle: PixelRect<Physical>,
    monitor: MonitorHandle,
    dpi_awareness: isize,
    invisible_border: (i32, i32, i32, i32),
}

#[async_trait::async_trait(?Send)]
trait WindowOperations {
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
        dpi_awareness: isize,
        invisible_border: (i32, i32, i32, i32),
    ) -> anyhow::Result<()>;
    fn activate(&self, id: WindowHandle) -> anyhow::Result<()>;
    fn read_current_focus(&self) -> Option<(WindowHandle, Option<u32>)>;
    fn observe_movement(&self, id: WindowHandle, now: tokio::time::Instant) -> MovementObservation;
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
        let (server, mut receiver) = super::tests::simulated_server(source);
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
            let notification = notification.into_inner();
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
        let (server, mut receiver) = super::tests::simulated_server(source);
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
            receiver.try_recv().unwrap().into_inner(),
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
