use super::{
    NativeWindowServer, WindowNotification, WindowOperations, events::NativeEvent,
    native_registry::NativeWindowRegistry,
};
use model::SimulatedWindowServer;
use std::cell::RefCell;
use std::rc::Rc;
use tokio::sync::mpsc::UnboundedReceiver;

pub(in crate::platform::windows::window_server) mod model;

pub(in crate::platform::windows::window_server) fn simulated_server(
    windows: Rc<SimulatedWindowServer>,
) -> (
    Rc<NativeWindowServer>,
    Rc<dyn super::WindowOperations>,
    UnboundedReceiver<WindowNotification>,
) {
    let (notifications, receiver) = tokio::sync::mpsc::unbounded_channel();
    let (server, operations) = simulated_server_with_notifications(windows, notifications);
    (server, operations, receiver)
}

pub(in crate::platform::windows::window_server) fn simulated_server_with_notifications(
    windows: Rc<SimulatedWindowServer>,
    notifications: tokio::sync::mpsc::UnboundedSender<WindowNotification>,
) -> (Rc<NativeWindowServer>, Rc<dyn super::WindowOperations>) {
    let operations: Rc<dyn super::WindowOperations> = windows.clone();
    let server = Rc::new_cyclic(|owner| NativeWindowServer {
        events: RefCell::new(super::timers::NativeEventState::new()),
        registry: Rc::new(RefCell::new(NativeWindowRegistry::new())),
        source: operations.clone(),
        notifications,
        owner: owner.clone(),
    });
    (server, operations)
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
    let (server, _, mut notifications) = simulated_server(windows);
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
        notifications.try_recv().unwrap(),
        WindowNotification::WindowRemoved(window) if window == hidden
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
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
    let (server, _, mut notifications) = simulated_server(windows);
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
        notifications.try_recv().unwrap(),
        WindowNotification::WindowRemoved(window) if window == retired
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::TitleChanged { window_id, title: None } if window_id == none
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::TitleChanged { window_id, title: Some(title) }
            if window_id == empty && title.is_empty()
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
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
    let (server, _, mut notifications) = simulated_server(windows);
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
        notifications.try_recv().unwrap(),
        WindowNotification::WindowRemoved(window) if window == hidden
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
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
    let placement_context = super::PlacementContext {
        dpi_awareness: 42,
        invisible_border: (1, 2, 3, 4),
    };
    windows.set_placement_context(window, placement_context);
    let completed_read = super::WindowRead {
        placement_context,
        ..completed_read
    };
    let (server, _, mut notifications) = simulated_server(windows);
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
        notifications.try_recv().unwrap(),
        WindowNotification::WindowRemoved(removed) if removed == window
    ));
    assert_eq!(server.registry.borrow().placement_context(window), None);
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn create_replacement_retires_before_regating_and_keeps_one_record() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let (server, _, mut notifications) = simulated_server(windows.clone());
    let native_tasks = tokio::task::LocalSet::new();
    let now = tokio::time::Instant::now();

    native_tasks
        .run_until(async {
            server.consume_event(NativeEvent::WindowShown(window), now);
            assert!(matches!(
                notifications.try_recv().unwrap(),
                WindowNotification::Tracked { window_id, .. } if window_id == window
            ));

            server.consume_event(NativeEvent::WindowCreated(window), now);
            assert!(matches!(
                notifications.try_recv().unwrap(),
                WindowNotification::WindowRemoved(removed) if removed == window
            ));
            assert!(matches!(
                notifications.try_recv().unwrap(),
                WindowNotification::Tracked { window_id, .. } if window_id == window
            ));
            assert_eq!(server.registry.borrow().registered_handles(), vec![window]);

            windows.set_visible(window, false);
            server.consume_event(NativeEvent::WindowCreated(window), now);
            assert!(matches!(
                notifications.try_recv().unwrap(),
                WindowNotification::WindowRemoved(removed) if removed == window
            ));
            assert!(notifications.try_recv().is_err());
            assert_eq!(server.registry.borrow().registered_handles(), vec![window]);
        })
        .await;
    native_tasks.await;
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn enumerated_windows_are_registered_before_inventory_completion() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let placement_context = super::PlacementContext {
        dpi_awareness: 42,
        invisible_border: (1, 2, 3, 4),
    };
    windows.set_placement_context(window, placement_context);
    let (server, _, mut notifications) = simulated_server(windows);

    let now = tokio::time::Instant::now();
    let native_tasks = tokio::task::LocalSet::new();
    native_tasks
        .run_until(async {
            server.observe_enumerated_windows(now);
        })
        .await;
    native_tasks.await;

    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::Tracked { window_id, .. } if window_id == window
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::WindowObserved { window: observed, .. } if observed.id == window
    ));
    assert_eq!(
        server.registry.borrow().placement_context(window),
        Some(placement_context)
    );
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn startup_and_event_promotion_forward_focus_after_tracking_without_activation() {
    let now = tokio::time::Instant::now();

    for startup in [true, false] {
        let windows = Rc::new(SimulatedWindowServer::new());
        let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
        let (server, _, mut notifications) = simulated_server(windows.clone());
        let native_tasks = tokio::task::LocalSet::new();

        native_tasks
            .run_until(async {
                if startup {
                    windows.activate(window).unwrap();
                    windows.take_submissions();
                    server.observe_enumerated_windows(now);
                } else {
                    let trace = dome_core::core_handle::FocusTrace::new("event", Some(1234));
                    server.consume_event(NativeEvent::WindowFocused(window, trace), now);
                }
            })
            .await;
        native_tasks.await;

        assert!(matches!(
            notifications.try_recv().unwrap(),
            WindowNotification::Tracked { window_id, .. } if window_id == window
        ));
        assert!(matches!(
            notifications.try_recv().unwrap(),
            WindowNotification::FocusChanged(window_id, _) if window_id == window
        ));
        assert!(matches!(
            notifications.try_recv().unwrap(),
            WindowNotification::WindowObserved { window: observed, .. } if observed.id == window
        ));
        assert!(notifications.try_recv().is_err());
        assert!(
            !windows
                .take_submissions()
                .iter()
                .any(|(_, operation)| *operation == "activate"),
            "promotion must not request activation"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn reversible_gate_failures_promote_once_after_natural_events() {
    let now = tokio::time::Instant::now();

    for condition in 0..4 {
        let windows = Rc::new(SimulatedWindowServer::new());
        let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
        match condition {
            0 => windows.set_visible(window, false),
            1 => windows.set_minimized(window, true),
            2 => windows.set_cloaked(window, true),
            3 => windows.external_move(window, dome_core::PixelRect::new(10, 20, 0, 0)),
            _ => unreachable!(),
        }
        let (server, _, mut notifications) = simulated_server(windows.clone());
        let native_tasks = tokio::task::LocalSet::new();

        native_tasks
            .run_until(async {
                server.consume_event(NativeEvent::WindowCreated(window), now);
                assert!(notifications.try_recv().is_err());

                match condition {
                    0 => {
                        windows.set_visible(window, true);
                        server.consume_event(NativeEvent::WindowShown(window), now);
                    }
                    1 => {
                        windows.set_minimized(window, false);
                        server.consume_event(NativeEvent::WindowRestored { hwnd_id: window }, now);
                    }
                    2 => {
                        windows.set_cloaked(window, false);
                        server.consume_event(NativeEvent::WindowUncloaked(window), now);
                    }
                    3 => {
                        windows.external_move(window, dome_core::PixelRect::new(10, 20, 300, 200));
                        server.consume_event(
                            NativeEvent::LocationChanged {
                                hwnd_id: window,
                                observed_at: now,
                            },
                            now,
                        );
                        server.consume_elapsed_events(now + std::time::Duration::from_millis(101));
                    }
                    _ => unreachable!(),
                }
            })
            .await;
        native_tasks.await;

        assert!(matches!(
            notifications.try_recv().unwrap(),
            WindowNotification::Tracked { window_id, .. } if window_id == window
        ));
        assert!(matches!(
            notifications.try_recv().unwrap(),
            WindowNotification::WindowObserved { window: observed, .. } if observed.id == window
        ));
        assert!(notifications.try_recv().is_err());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn retained_focus_is_superseded_and_exclusion_discards_it() {
    let now = tokio::time::Instant::now();
    let windows = Rc::new(SimulatedWindowServer::new());
    let older = windows.spawn(dome_core::PixelRect::new(10, 20, 0, 0));
    let newer = windows.spawn(dome_core::PixelRect::new(20, 30, 300, 200));
    let excluded = windows.spawn(dome_core::PixelRect::new(30, 40, 300, 200));
    let (server, _, mut notifications) = simulated_server(windows.clone());
    let native_tasks = tokio::task::LocalSet::new();

    native_tasks
        .run_until(async {
            server.consume_event(
                NativeEvent::WindowFocused(
                    older,
                    dome_core::core_handle::FocusTrace::new("older", Some(1234)),
                ),
                now,
            );
            assert!(notifications.try_recv().is_err());

            // Native activation changes the foreground without supplying a report. The explicit
            // foreground event is the newer ordered observation and supersedes the retained one.
            windows.activate(newer).unwrap();
            windows.take_submissions();
            server.consume_event(
                NativeEvent::WindowFocused(
                    newer,
                    dome_core::core_handle::FocusTrace::new("newer", Some(1234)),
                ),
                now,
            );

            windows.external_move(older, dome_core::PixelRect::new(10, 20, 300, 200));
            server.consume_event(
                NativeEvent::LocationChanged {
                    hwnd_id: older,
                    observed_at: now,
                },
                now,
            );
            server.consume_elapsed_events(now + std::time::Duration::from_millis(101));

            let mut excluded_observation = windows.read_window_facts(excluded).unwrap().0;
            excluded_observation.pid = 0;
            windows.set_observation(excluded_observation);
            server.consume_event(
                NativeEvent::WindowFocused(
                    excluded,
                    dome_core::core_handle::FocusTrace::new("excluded", Some(1234)),
                ),
                now,
            );
        })
        .await;
    native_tasks.await;

    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::Tracked { window_id, .. } if window_id == newer
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::FocusChanged(window_id, _) if window_id == newer
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::WindowObserved { window: observed, .. } if observed.id == newer
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::Tracked { window_id, .. } if window_id == older
    ));
    assert!(matches!(
        notifications.try_recv().unwrap(),
        WindowNotification::WindowObserved { window: observed, .. } if observed.id == older
    ));
    assert!(!server.registry.borrow().contains(excluded));
    assert!(notifications.try_recv().is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn stale_predecessor_completion_keeps_the_successor_registered() {
    let now = tokio::time::Instant::now();
    let windows = Rc::new(SimulatedWindowServer::new());
    let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let predecessor = windows.hold_window_read(window);
    let stale_read = windows.window_read(window).unwrap();
    let (server, _, mut notifications) = simulated_server(windows);
    let native_tasks = tokio::task::LocalSet::new();

    native_tasks
        .run_until(async {
            server.consume_event(NativeEvent::WindowShown(window), now);
            predecessor.arrived.await.unwrap();
            assert!(matches!(
                notifications.try_recv().unwrap(),
                WindowNotification::Tracked { window_id, .. } if window_id == window
            ));

            server.consume_event(NativeEvent::WindowCreated(window), now);
            assert!(matches!(
                notifications.try_recv().unwrap(),
                WindowNotification::WindowRemoved(removed) if removed == window
            ));
            assert!(matches!(
                notifications.try_recv().unwrap(),
                WindowNotification::Tracked { window_id, .. } if window_id == window
            ));
            assert!(predecessor.reply.send(Ok(stale_read)).is_ok());
        })
        .await;
    native_tasks.await;

    assert!(server.registry.borrow().contains(window));
    while let Ok(notification) = notifications.try_recv() {
        assert!(!matches!(
            notification,
            WindowNotification::WindowRemoved(removed) if removed == window
        ));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn inconclusive_full_read_failures_keep_the_promoted_record() {
    for message in ["operation timed out", "access denied", "placement rejected"] {
        let now = tokio::time::Instant::now();
        let windows = Rc::new(SimulatedWindowServer::new());
        let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
        let held = windows.hold_window_read(window);
        let (server, _, mut notifications) = simulated_server(windows);
        let native_tasks = tokio::task::LocalSet::new();
        native_tasks
            .run_until(async {
                server.consume_event(NativeEvent::WindowCreated(window), now);
                held.arrived.await.unwrap();
                assert!(held.reply.send(Err(anyhow::anyhow!(message))).is_ok());
            })
            .await;
        native_tasks.await;

        assert!(server.registry.borrow().contains(window));
        assert!(matches!(
            notifications.try_recv().unwrap(),
            WindowNotification::Tracked { window_id, .. } if window_id == window
        ));
        assert!(notifications.try_recv().is_err());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn valid_again_invalid_handle_failure_retains_the_current_record() {
    let windows = Rc::new(SimulatedWindowServer::new());
    let window = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
    let (server, _, mut notifications) = simulated_server(windows);
    server.registry.borrow_mut().register(window);

    server.handle_native_failure(
        window,
        super::NativeWindowFailure::InvalidWindowHandle,
        "test_invalid_handle",
    );

    assert!(server.registry.borrow().contains(window));
    assert!(notifications.try_recv().is_err());
}
