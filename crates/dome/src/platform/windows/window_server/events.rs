use super::{NativeWindowServer, WindowNotification};

use dome_core::WindowHandle;
use tokio::time::Instant;

#[derive(Debug)]
pub(super) enum WindowEvent {
    FocusChanged(WindowHandle, dome_core::core_handle::FocusTrace),
    MovementStarted {
        window_id: WindowHandle,
        dragging: bool,
    },
    MovementSettled {
        window_id: WindowHandle,
    },
    DragEnded {
        window_id: WindowHandle,
        observed_at: Instant,
    },
    WindowRemoved(WindowHandle),
    WindowCreated(WindowHandle),
    WindowShown(WindowHandle),
    WindowUncloaked(WindowHandle),
    WindowMinimized {
        window_id: WindowHandle,
        observed_at: Instant,
    },
    WindowRestored {
        window_id: WindowHandle,
    },
}

#[derive(Debug)]
pub(super) enum NativeEvent {
    WindowCreated(WindowHandle),
    WindowShown(WindowHandle),
    WindowUncloaked(WindowHandle),
    WindowHidden(WindowHandle),
    WindowCloaked(WindowHandle),
    WindowMinimized {
        hwnd_id: WindowHandle,
        observed_at: Instant,
    },
    WindowRestored {
        hwnd_id: WindowHandle,
    },
    WindowTitleChanged(WindowHandle),
    WindowFocused(WindowHandle, dome_core::core_handle::FocusTrace),
    MoveSizeStart(WindowHandle),
    MoveSizeEnd {
        hwnd_id: WindowHandle,
        observed_at: Instant,
    },
    LocationChanged {
        hwnd_id: WindowHandle,
        observed_at: Instant,
    },
    WindowDestroyed(WindowHandle),
}

impl NativeWindowServer {
    pub(super) fn consume_event(&self, event: NativeEvent, now: Instant) {
        if let NativeEvent::WindowFocused(window, trace) = &event {
            trace.stage("callback_owner_delivery", Some(*window));
        }
        let native = event.native();
        if matches!(event, NativeEvent::WindowCreated(_)) && self.registry.borrow().contains(native)
        {
            self.retire_native(native);
        }
        if matches!(
            event,
            NativeEvent::WindowCreated(_)
                | NativeEvent::WindowShown(_)
                | NativeEvent::WindowUncloaked(_)
                | NativeEvent::WindowRestored { .. }
                | NativeEvent::LocationChanged { .. }
                | NativeEvent::WindowFocused(..)
        ) && !self.registry.borrow().contains(native)
        {
            self.register(native);
        }
        let focus_notification = if let NativeEvent::WindowFocused(_, trace) = &event {
            self.registry.borrow_mut().observe_focus(native, *trace)
        } else {
            None
        };
        let Some(id) = self.registry.borrow_mut().consume(&event) else {
            tracing::trace!(window_handle = %native, source = ?event, reason = "unregistered", "Native event rejected");
            return;
        };
        let was_reported = self.registry.borrow().is_reported(id);
        if matches!(
            event,
            NativeEvent::WindowCreated(_)
                | NativeEvent::WindowShown(_)
                | NativeEvent::WindowUncloaked(_)
                | NativeEvent::WindowRestored { .. }
                | NativeEvent::WindowFocused(..)
        ) && !self.promote_if_eligible(id)
        {
            return;
        }
        let promoted = !was_reported && self.registry.borrow().is_reported(id);
        if promoted {
            if let Some(notification) = self.registry.borrow_mut().take_applicable_focus(id) {
                self.emit(notification);
            }
            self.observe(WindowEvent::WindowCreated(id), now);
            return;
        }
        if let Some(notification) = focus_notification {
            self.emit(notification);
            return;
        }
        if matches!(event, NativeEvent::WindowTitleChanged(_)) {
            let owner = self.owner.clone();
            tokio::task::spawn_local(async move {
                let Some(server) = owner.upgrade() else {
                    return;
                };
                if let Some(title) = server.read_title(id).await
                    && server.registry.borrow().eligible(id)
                {
                    server.emit(WindowNotification::TitleChanged {
                        window_id: id,
                        title,
                    });
                }
            });
            return;
        }
        if matches!(&event, NativeEvent::LocationChanged { .. }) {
            let reported = { self.registry.borrow().is_reported(id) };
            if reported {
                self.emit(WindowNotification::ImmediateMovementObserved(
                    self.source.observe_movement(id, now),
                ));
            }
        }
        let event = self.events.borrow_mut().process_event(event, now);
        if let Some(event) = event {
            self.observe(event, now);
        }
    }

    pub(super) fn emit(&self, notification: WindowNotification) {
        if let Err(error) = self.notifications.send(notification) {
            tracing::debug!(%error, operation = "notify_compositor", reason = "receiver_closed", "Native observation dropped");
        }
    }

    pub(super) fn consume_elapsed_events(&self, now: Instant) {
        let events = self.events.borrow_mut().elapsed(now);
        for event in events {
            if let WindowEvent::MovementSettled { window_id } = event
                && !self.registry.borrow().is_reported(window_id)
            {
                if self.promote_if_eligible(window_id) {
                    if let Some(notification) =
                        self.registry.borrow_mut().take_applicable_focus(window_id)
                    {
                        self.emit(notification);
                    }
                    self.observe(WindowEvent::WindowCreated(window_id), now);
                }
                continue;
            }
            self.observe(event, now);
        }
    }

    pub(super) fn observe(&self, event: WindowEvent, now: Instant) {
        if let Some(notification) = immediate_notification(&event) {
            self.emit(notification);
            // An event that ends a movement also needs the window's final geometry,
            // which only the asynchronous read below can supply.
            if !matches!(
                event,
                WindowEvent::DragEnded { .. } | WindowEvent::MovementSettled { .. }
            ) {
                return;
            }
        }
        let owner = self.owner.clone();
        tokio::task::spawn_local(async move {
            let Some(server) = owner.upgrade() else {
                return;
            };
            if let Some(notification) = observe_event(&server, event, now).await {
                server.emit(notification);
            }
        });
    }
}

impl NativeEvent {
    pub(super) fn native(&self) -> WindowHandle {
        match self {
            Self::WindowCreated(id)
            | Self::WindowShown(id)
            | Self::WindowUncloaked(id)
            | Self::WindowHidden(id)
            | Self::WindowCloaked(id)
            | Self::WindowMinimized { hwnd_id: id, .. }
            | Self::WindowTitleChanged(id)
            | Self::WindowFocused(id, _)
            | Self::MoveSizeStart(id)
            | Self::WindowDestroyed(id) => *id,
            Self::WindowRestored { hwnd_id }
            | Self::MoveSizeEnd { hwnd_id, .. }
            | Self::LocationChanged { hwnd_id, .. } => *hwnd_id,
        }
    }
}

fn immediate_notification(event: &WindowEvent) -> Option<WindowNotification> {
    Some(match *event {
        WindowEvent::WindowRemoved(id) => WindowNotification::WindowRemoved(id),
        WindowEvent::WindowMinimized {
            window_id,
            observed_at,
        } => WindowNotification::WindowMinimized {
            window_id,
            observed_at,
        },
        WindowEvent::FocusChanged(id, trace) => WindowNotification::FocusChanged(id, trace),
        WindowEvent::MovementStarted {
            window_id,
            dragging,
        } => WindowNotification::MovementStarted {
            window_id,
            dragging,
        },
        WindowEvent::DragEnded { window_id, .. } => WindowNotification::DragEnded { window_id },
        WindowEvent::MovementSettled { window_id } => {
            WindowNotification::MovementStopped { window_id }
        }
        _ => return None,
    })
}

async fn observe_event(
    server: &NativeWindowServer,
    event: WindowEvent,
    read_started_at: Instant,
) -> Option<WindowNotification> {
    match event {
        WindowEvent::WindowCreated(id)
        | WindowEvent::WindowShown(id)
        | WindowEvent::WindowUncloaked(id) => {
            let read = server.read_window(id).await?;
            let notification = server.registry.borrow().complete_with_elevation(
                read.observation,
                read.rectangle,
                read.monitor,
                None,
                read_started_at,
                read.elevated,
            );
            if notification.is_some() {
                server
                    .registry
                    .borrow_mut()
                    .retain_placement_context(id, read.placement_context);
            }
            notification
        }
        WindowEvent::DragEnded {
            window_id,
            observed_at,
        } => {
            let read = server.read_window(window_id).await?;
            let notification = server.registry.borrow().complete_with_elevation(
                read.observation,
                read.rectangle,
                read.monitor,
                Some(observed_at),
                read_started_at,
                read.elevated,
            );
            if notification.is_some() {
                server
                    .registry
                    .borrow_mut()
                    .retain_placement_context(window_id, read.placement_context);
            }
            notification
        }
        WindowEvent::MovementSettled { window_id } | WindowEvent::WindowRestored { window_id } => {
            let result = server.read_placement(window_id).await;
            server
                .registry
                .borrow()
                .complete_placement(window_id, read_started_at, result)
        }
        _ => immediate_notification(&event),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::window_server::{
        WindowOperations,
        tests::{model::SimulatedWindowServer, simulated_server},
    };
    use std::rc::Rc;
    use std::time::Duration;

    #[tokio::test(flavor = "current_thread")]
    async fn raw_location_events_wait_until_settled_before_gating_inventory() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let frame = dome_core::PixelRect::new(10, 20, 300, 200);
        let id = windows.spawn(frame);
        let (server, _, mut received) = simulated_server(windows.clone());
        server.registry.borrow_mut().register(id);
        let now = Instant::now();
        let old = now - Duration::from_secs(60);
        for _ in 0..3 {
            server.consume_event(
                NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: old,
                },
                now,
            );
            assert!(
                matches!(received.try_recv().unwrap(), WindowNotification::MovementStarted { window_id, dragging: false } if window_id == id)
            );
            assert!(received.try_recv().is_err());
        }
        assert!(!server.registry.borrow().is_reported(id));
        server.consume_event(NativeEvent::MoveSizeStart(id), now);
        assert!(
            matches!(received.try_recv().unwrap(), WindowNotification::MovementStarted { window_id, dragging: true } if window_id == id)
        );
        for _ in 0..3 {
            server.consume_event(
                NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: old,
                },
                now,
            );
            assert!(received.try_recv().is_err());
        }
        server.consume_event(NativeEvent::WindowHidden(id), now);
        assert!(
            matches!(received.try_recv().unwrap(), WindowNotification::WindowRemoved(window) if window == id)
        );
        server.consume_event(
            NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: old,
            },
            now,
        );
        assert!(received.try_recv().is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn inventory_window_is_gated_after_movement_settles() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let id = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
        let (server, _, mut received) = simulated_server(windows);
        let now = Instant::now();

        let native_tasks = tokio::task::LocalSet::new();
        native_tasks
            .run_until(async {
                server.consume_event(
                    NativeEvent::LocationChanged {
                        hwnd_id: id,
                        observed_at: now,
                    },
                    now,
                );
                assert!(
                    matches!(received.try_recv().unwrap(), WindowNotification::MovementStarted { window_id, dragging: false } if window_id == id)
                );
                assert!(!server.registry.borrow().is_reported(id));

                server.consume_elapsed_events(now + Duration::from_millis(100));
                assert!(matches!(
                    received.try_recv().unwrap(),
                    WindowNotification::Tracked { window_id, .. } if window_id == id
                ));
            })
            .await;
        native_tasks.await;
        assert!(matches!(
            received.try_recv().unwrap(),
            WindowNotification::WindowObserved { window, .. } if window.id == id
        ));
        assert!(server.registry.borrow().is_reported(id));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn first_sighting_focus_emits_tracking_before_focus() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let id = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
        windows.activate(id).unwrap();
        let (server, _, mut received) = simulated_server(windows);
        let trace = dome_core::core_handle::FocusTrace::new("test", Some(1234));

        server.consume_event(NativeEvent::WindowFocused(id, trace), Instant::now());

        assert!(matches!(
            received.try_recv().unwrap(),
            WindowNotification::Tracked { window_id, .. } if window_id == id
        ));
        assert!(matches!(
            received.try_recv().unwrap(),
            WindowNotification::FocusChanged(window_id, observed_trace)
                if window_id == id && observed_trace == trace
        ));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn focus_retained_while_invisible_is_forwarded_after_show() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let id = windows.spawn(dome_core::PixelRect::new(10, 20, 300, 200));
        windows.set_visible(id, false);
        windows.activate(id).unwrap();
        let (server, _, mut received) = simulated_server(windows.clone());
        let trace = dome_core::core_handle::FocusTrace::new("test", Some(1234));
        let now = Instant::now();

        server.consume_event(NativeEvent::WindowFocused(id, trace), now);
        assert!(received.try_recv().is_err());
        assert!(server.registry.borrow().contains(id));
        assert!(!server.registry.borrow().is_reported(id));

        windows.set_visible(id, true);
        server.consume_event(NativeEvent::WindowShown(id), now);

        assert!(matches!(
            received.try_recv().unwrap(),
            WindowNotification::Tracked { window_id, .. } if window_id == id
        ));
        assert!(matches!(
            received.try_recv().unwrap(),
            WindowNotification::FocusChanged(window_id, observed_trace)
                if window_id == id && observed_trace == trace
        ));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn retired_window_does_not_produce_observed_notification() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let frame = dome_core::PixelRect::new(10, 20, 300, 200);
        let id = windows.spawn(frame);
        let placement_context = super::super::PlacementContext {
            dpi_awareness: 42,
            invisible_border: (1, 2, 3, 4),
        };
        windows.set_placement_context(id, placement_context);
        let (server, _, _received) = simulated_server(windows.clone());
        server.registry.borrow_mut().register(id);
        let now = Instant::now();
        assert!(matches!(
            observe_event(&server, WindowEvent::WindowCreated(id), now).await,
            Some(WindowNotification::WindowObserved { window, rect, .. })
                if window.id == id && rect == frame
        ));
        assert_eq!(
            server.registry.borrow().placement_context(id),
            Some(placement_context)
        );
        assert_eq!(
            server
                .registry
                .borrow_mut()
                .consume(&NativeEvent::WindowDestroyed(id)),
            Some(id)
        );
        assert!(
            observe_event(&server, WindowEvent::WindowCreated(id), now)
                .await
                .is_none(),
            "retired window must not produce observed notification"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn placement_completion_delivers_per_read_minimization_not_cached_state() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let frame = dome_core::PixelRect::new(10, 20, 300, 200);
        let id = windows.spawn(frame);
        let (server, _, _received) = simulated_server(windows.clone());
        server.registry.borrow_mut().register(id);
        let now = Instant::now();

        server
            .registry
            .borrow_mut()
            .consume(&NativeEvent::WindowMinimized {
                hwnd_id: id,
                observed_at: now,
            });

        let result =
            observe_event(&server, WindowEvent::MovementSettled { window_id: id }, now).await;
        assert!(
            matches!(
                &result,
                Some(WindowNotification::PlacementChanged {
                    placement: Some(super::super::PlacementObservation::Visible { rect, .. }),
                    ..
                }) if *rect == frame
            ),
            "cached minimized=true must not override per-read Visible placement: {result:?}"
        );

        server
            .registry
            .borrow_mut()
            .consume(&NativeEvent::WindowRestored { hwnd_id: id });
        windows
            .show_cmd(id, super::super::ShowCmd::Minimize)
            .unwrap();
        let result =
            observe_event(&server, WindowEvent::MovementSettled { window_id: id }, now).await;
        assert!(
            matches!(
                &result,
                Some(WindowNotification::PlacementChanged {
                    placement: Some(super::super::PlacementObservation::Minimized),
                    ..
                })
            ),
            "cached minimized=false must not override per-read Minimized placement: {result:?}"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn drag_end_completion_delivers_per_read_minimization_not_cached_state() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let frame = dome_core::PixelRect::new(10, 20, 300, 200);
        let id = windows.spawn(frame);
        let (server, _, _received) = simulated_server(windows.clone());
        server.registry.borrow_mut().register(id);
        let now = Instant::now();

        server
            .registry
            .borrow_mut()
            .consume(&NativeEvent::WindowMinimized {
                hwnd_id: id,
                observed_at: now,
            });

        let observed_at = now;
        let result = observe_event(
            &server,
            WindowEvent::DragEnded {
                window_id: id,
                observed_at,
            },
            observed_at,
        )
        .await;
        assert!(
            matches!(
                &result,
                Some(WindowNotification::WindowObserved { window, .. }) if !window.state.minimized
            ),
            "cached minimized=true must not override per-read minimized=false in drag-end: {result:?}"
        );

        server
            .registry
            .borrow_mut()
            .consume(&NativeEvent::WindowRestored { hwnd_id: id });
        windows
            .show_cmd(id, super::super::ShowCmd::Minimize)
            .unwrap();
        let result = observe_event(
            &server,
            WindowEvent::DragEnded {
                window_id: id,
                observed_at,
            },
            observed_at,
        )
        .await;
        assert!(
            matches!(
                &result,
                Some(WindowNotification::WindowObserved { window, .. }) if window.state.minimized
            ),
            "cached minimized=false must not override per-read minimized=true in drag-end: {result:?}"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn movement_settled_stamps_read_at_dispatch() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let frame = dome_core::PixelRect::new(10, 20, 300, 200);
        let id = windows.spawn(frame);
        let (server, _, _received) = simulated_server(windows.clone());
        server.registry.borrow_mut().register(id);

        let dispatched_at = Instant::now();
        let result = observe_event(
            &server,
            WindowEvent::MovementSettled { window_id: id },
            dispatched_at,
        )
        .await;
        match &result {
            Some(WindowNotification::PlacementChanged {
                read_started_at, ..
            }) => {
                assert_eq!(*read_started_at, dispatched_at);
            }
            other => panic!("expected PlacementChanged, got {other:?}"),
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn drag_end_stamps_read_at_dispatch_not_callback_time() {
        let windows = Rc::new(SimulatedWindowServer::new());
        let frame = dome_core::PixelRect::new(10, 20, 300, 200);
        let id = windows.spawn(frame);
        let (server, _, _received) = simulated_server(windows.clone());
        server.registry.borrow_mut().register(id);

        let dispatched_at = Instant::now();
        let old_callback = dispatched_at - Duration::from_secs(60);
        let result = observe_event(
            &server,
            WindowEvent::DragEnded {
                window_id: id,
                observed_at: old_callback,
            },
            dispatched_at,
        )
        .await;
        match &result {
            Some(WindowNotification::WindowObserved {
                read_started_at, ..
            }) => {
                assert_eq!(
                    *read_started_at, dispatched_at,
                    "read_started_at must be stamped at dispatch, not from callback"
                );
            }
            other => panic!("expected WindowObserved, got {other:?}"),
        }
    }
}
