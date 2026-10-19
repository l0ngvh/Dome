use super::{
    NativeWindowServer, WindowNotification, events::NativeEvent,
    native_registry::NativeWindowRegistry,
};
use dome_core::WindowHandle;
use model::SimulatedWindowServer;
use std::cell::RefCell;
use std::rc::Rc;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

pub(in crate::platform::windows) mod model;

pub(in crate::platform::windows) fn simulated_server(
    windows: Rc<SimulatedWindowServer>,
) -> (
    Rc<NativeWindowServer>,
    UnboundedReceiver<tracing::instrument::Instrumented<WindowNotification>>,
) {
    let (notifications, receiver) = tokio::sync::mpsc::unbounded_channel();
    let server = simulated_server_with_notifications(windows, notifications);
    (server, receiver)
}

pub(in crate::platform::windows::window_server) fn simulated_server_with_notifications(
    windows: Rc<SimulatedWindowServer>,
    notifications: tokio::sync::mpsc::UnboundedSender<
        tracing::instrument::Instrumented<WindowNotification>,
    >,
) -> Rc<NativeWindowServer> {
    Rc::new_cyclic(|weak_self| NativeWindowServer {
        events: RefCell::new(super::timers::NativeEventState::new()),
        registry: Rc::new(RefCell::new(NativeWindowRegistry::new())),
        source: windows,
        notifications,
        weak_self: weak_self.clone(),
    })
}

pub(in crate::platform::windows) fn window_metadata(
    title: &str,
    process: &str,
) -> super::WindowMetadata {
    super::WindowMetadata {
        title: Some(title.to_owned()),
        process: process.to_owned(),
        process_path: None,
        class: None,
        aumid: None,
        app_name: None,
    }
}

/// Native window events delivered to a server the way the Win32 event hooks deliver them, for
/// tests outside the window server.
pub(in crate::platform::windows) mod event_hooks {
    use super::{Instant, NativeEvent, NativeWindowServer, WindowHandle};

    pub(in crate::platform::windows) fn window_created(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        server.consume_event(NativeEvent::WindowCreated(window), now);
    }

    pub(in crate::platform::windows) fn window_destroyed(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        server.consume_event(NativeEvent::WindowDestroyed(window), now);
    }

    pub(in crate::platform::windows) fn window_hidden(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        server.consume_event(NativeEvent::WindowHidden(window), now);
    }

    pub(in crate::platform::windows) fn window_cloaked(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        server.consume_event(NativeEvent::WindowCloaked(window), now);
    }

    pub(in crate::platform::windows) fn window_restored(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        server.consume_event(NativeEvent::WindowRestored { hwnd_id: window }, now);
    }

    pub(in crate::platform::windows) fn location_changed(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        location_changed_at(server, window, now, now);
    }

    pub(in crate::platform::windows) fn location_changed_at(
        server: &NativeWindowServer,
        window: WindowHandle,
        observed_at: Instant,
        now: Instant,
    ) {
        server.consume_event(
            NativeEvent::LocationChanged {
                hwnd_id: window,
                observed_at,
            },
            now,
        );
    }

    pub(in crate::platform::windows) fn move_size_started(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        server.consume_event(NativeEvent::MoveSizeStart(window), now);
    }

    pub(in crate::platform::windows) fn move_size_ended(
        server: &NativeWindowServer,
        window: WindowHandle,
        now: Instant,
    ) {
        server.consume_event(
            NativeEvent::MoveSizeEnd {
                hwnd_id: window,
                observed_at: now,
            },
            now,
        );
    }

    pub(in crate::platform::windows) fn timers_elapsed(server: &NativeWindowServer, now: Instant) {
        server.consume_elapsed_events(now);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn constraint_completion_requires_current_eligibility() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let hidden = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let visible = windows.spawn(dome_core::PixelRect::new(30, 40, 500, 400));
    let failed = windows.spawn(dome_core::PixelRect::new(50, 60, 700, 600));
    let hidden_read = windows.hold_constraint_read(hidden);
    let visible_read = windows.hold_constraint_read(visible);
    let failed_read = windows.hold_constraint_read(failed);
    let (server, mut notifications) = simulated_server(windows);
    for window in [hidden, visible, failed] {
        server.registry.borrow_mut().register(window);
    }

    let now = tokio::time::Instant::now();
    let native_tasks = tokio::task::LocalSet::new();
    native_tasks
        .run_until(async {
            server.request_constraints(vec![hidden, visible, failed]);
            hidden_read.arrived.await.unwrap();
            visible_read.arrived.await.unwrap();
            failed_read.arrived.await.unwrap();
            server.consume_event(NativeEvent::WindowHidden(hidden), now);
            hidden_read
                .reply
                .send(Ok(dome_core::LimitObservation::default()))
                .unwrap();
            visible_read
                .reply
                .send(Ok(dome_core::LimitObservation {
                    min_width: dome_core::LimitUpdate::Set(dome_core::FractionalLength::new(250.0)),
                    ..Default::default()
                }))
                .unwrap();
            failed_read
                .reply
                .send(Err(anyhow::anyhow!("constraint unavailable")))
                .unwrap();
        })
        .await;
    native_tasks.await;

    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::WindowRemoved(window) if window == hidden
    ));
    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::ConstraintsChanged { window_id, constraints }
            if window_id == visible
                && constraints.min_width
                    == dome_core::LimitUpdate::Set(dome_core::FractionalLength::new(250.0))
    ));
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn title_completion_distinguishes_none_empty_changed_retired_and_failed() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let none = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let empty = windows.spawn(dome_core::PixelRect::new(30, 40, 300, 200));
    let changed = windows.spawn(dome_core::PixelRect::new(40, 50, 300, 200));
    let retired = windows.spawn(dome_core::PixelRect::new(50, 60, 300, 200));
    let failed = windows.spawn(dome_core::PixelRect::new(70, 80, 300, 200));
    let none_read = windows.hold_title_read(none);
    let empty_read = windows.hold_title_read(empty);
    let changed_read = windows.hold_title_read(changed);
    let retired_read = windows.hold_title_read(retired);
    let failed_read = windows.hold_title_read(failed);
    let (server, mut notifications) = simulated_server(windows);
    for window in [none, empty, changed, retired, failed] {
        server.registry.borrow_mut().register(window);
    }

    let now = tokio::time::Instant::now();
    let native_tasks = tokio::task::LocalSet::new();
    native_tasks
        .run_until(async {
            for window in [none, empty, changed, retired, failed] {
                server.consume_event(NativeEvent::WindowTitleChanged(window), now);
            }
            none_read.arrived.await.unwrap();
            empty_read.arrived.await.unwrap();
            changed_read.arrived.await.unwrap();
            retired_read.arrived.await.unwrap();
            failed_read.arrived.await.unwrap();
            server.consume_event(NativeEvent::WindowDestroyed(retired), now);
            none_read.reply.send(Ok(None)).unwrap();
            empty_read.reply.send(Ok(Some(String::new()))).unwrap();
            changed_read.reply.send(Ok(Some("changed".into()))).unwrap();
            retired_read
                .reply
                .send(Ok(Some("obsolete".into())))
                .unwrap();
            failed_read
                .reply
                .send(Err(anyhow::anyhow!("title unavailable")))
                .unwrap();
        })
        .await;
    native_tasks.await;

    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::WindowRemoved(window) if window == retired
    ));
    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::TitleChanged { window_id, title: None } if window_id == none
    ));
    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::TitleChanged { window_id, title: Some(title) }
            if window_id == empty && title.is_empty()
    ));
    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::TitleChanged { window_id, title: Some(title) }
            if window_id == changed && title == "changed"
    ));
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn placement_completion_requires_current_eligibility() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let hidden = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let visible = windows.spawn(dome_core::PixelRect::new(30, 40, 500, 400));
    let hidden_read = windows.hold_placement_read(hidden);
    let visible_read = windows.hold_placement_read(visible);
    let (server, mut notifications) = simulated_server(windows);
    server.registry.borrow_mut().register(hidden);
    server.registry.borrow_mut().register(visible);

    let now = tokio::time::Instant::now();
    let native_tasks = tokio::task::LocalSet::new();
    native_tasks
        .run_until(async {
            server.observe_placement(hidden, now);
            server.observe_placement(visible, now);
            hidden_read.arrived.await.unwrap();
            visible_read.arrived.await.unwrap();
            server.consume_event(NativeEvent::WindowHidden(hidden), now);
            hidden_read
                .reply
                .send(Ok((
                    super::PlacementObservation::Visible {
                        rect: dome_core::PixelRect::new(10, 20, 300, 200),
                        monitor: dome_core::MonitorHandle::new(1),
                        corner_radius: dome_core::FractionalLength::ZERO,
                    },
                    dome_core::LimitObservation::default(),
                )))
                .unwrap();
            visible_read
                .reply
                .send(Err(anyhow::anyhow!("placement unavailable")))
                .unwrap();
        })
        .await;
    native_tasks.await;

    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::WindowRemoved(window) if window == hidden
    ));
    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::PlacementChanged {
            window_id,
            placement: None,
            constraints: None,
            ..
        } if window_id == visible
    ));
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn inventory_completion_discards_a_window_hidden_during_read() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let held = windows.hold_window_read(window);
    let completed_read = windows.window_read(window).unwrap();
    let (server, mut notifications) = simulated_server(windows);
    server.registry.borrow_mut().register(window);

    let now = tokio::time::Instant::now();
    let native_tasks = tokio::task::LocalSet::new();
    native_tasks
        .run_until(async {
            server.observe(super::events::WindowEvent::WindowCreated(window), now);
            held.arrived.await.unwrap();
            server.consume_event(NativeEvent::WindowHidden(window), now);
            assert!(held.reply.send(Ok(completed_read)).is_ok());
        })
        .await;
    native_tasks.await;

    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::WindowRemoved(removed) if removed == window
    ));
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn enumerated_windows_are_registered_before_inventory_completion() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    windows.set_dpi_awareness(window, 42);
    windows.set_invisible_border(window, (1, 2, 3, 4));
    let (server, mut notifications) = simulated_server(windows);

    let now = tokio::time::Instant::now();
    let native_tasks = tokio::task::LocalSet::new();
    native_tasks
        .run_until(async {
            server.observe_enumerated_windows(now);
        })
        .await;
    native_tasks.await;

    assert!(matches!(
        notifications.try_recv().unwrap().into_inner(),
        WindowNotification::WindowObserved {
            window: observed,
            dpi_awareness: 42,
            invisible_border: (1, 2, 3, 4),
            ..
        } if observed.id == window
    ));
    assert!(notifications.try_recv().is_err());
}
