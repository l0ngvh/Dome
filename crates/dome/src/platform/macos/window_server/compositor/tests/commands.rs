use crate::platform::macos::window_server::AttributeOutcome;
use std::rc::Rc;
use std::time::Duration;

use dome_core::{CompositorCommand, WindowHandle};
use tokio::time::Instant;

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::Action;
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, WindowNotification, WindowObservation,
};

fn inventory(window: WindowObservation, read_started_at: Instant) -> WindowNotification {
    WindowNotification::AppWindows(AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(window.id, window.clone())].into(),
        [window.id].into(),
        read_started_at,
    ))
}

#[tokio::test(flavor = "current_thread")]
async fn close_and_restore_commands_change_native_state_before_observation_changes_core_state() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for restore in [false, true] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;
                harness
                    .server
                    .state
                    .borrow_mut()
                    .apps
                    .insert(PROCESS_ID, true);
                acquire_observed_window(
                    &harness.server,
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
                harness.deliver_notifications();
                harness.step();
                assert!(harness.latest.windows.contains_key(&id));
                assert_eq!(harness.windows.frame(id), AREA);

                harness.advance(Duration::from_millis(500));
                harness.notification(WindowNotification::Focus {
                    id,
                    minimized: false,
                    trace: dome_core::core_handle::FocusTrace::new("command_setup", None),
                });
                harness.step();
                assert_eq!(harness.latest.selected_window, Some(id));

                if restore {
                    harness.windows.minimize_externally(id);
                    harness.advance(Duration::from_millis(210));
                    let mut minimized = observed_window(id, AREA);
                    minimized.minimized = AttributeOutcome::Value(true);
                    harness.notification(inventory(minimized, harness.now()));
                    harness.step();
                    assert!(harness.latest.windows[&id].minimized);
                    assert!(harness.windows.minimized(id));
                    harness
                        .handle()
                        .handle_action(Action::UnminimizeWindow { id });
                } else {
                    assert!(harness.windows.exists(id));
                    harness.handle().handle_action(Action::Close);
                }

                let update = harness.step();
                let expected = if restore {
                    CompositorCommand::Restore(id)
                } else {
                    CompositorCommand::Close(id)
                };
                assert!(update.commands.contains(&expected));
                assert!(harness.latest.windows.contains_key(&id));
                if restore {
                    assert!(!harness.windows.minimized(id));
                    assert!(harness.latest.windows[&id].minimized);
                    harness.advance(Duration::from_millis(210));
                    harness.notification(inventory(
                        observed_window(id, harness.windows.frame(id)),
                        harness.now(),
                    ));
                    harness.step();
                    assert!(!harness.latest.windows[&id].minimized);
                } else {
                    assert!(!harness.windows.exists(id));
                    harness.notification(WindowNotification::WindowRemoved(id));
                    harness.step();
                    assert!(!harness.latest.windows.contains_key(&id));
                }
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn minimized_focus_discards_title_and_restoration_requires_geometry() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let first = WindowHandle::new(41);
            let second = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true } }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            for id in [first, second] {
                acquire_observed_window(
                    &harness.server,
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
            }
            harness.deliver_notifications();
            harness.step();
            assert_eq!(harness.latest.windows.len(), 2);

            harness.advance(Duration::from_millis(230));
            harness.windows.minimize_externally(first);
            let mut minimized = observed_window(first, harness.windows.frame(first));
            minimized.minimized = AttributeOutcome::Value(true);
            harness.notification(inventory(minimized, harness.now()));
            harness.step();
            assert!(harness.latest.windows[&first].minimized);
            assert!(!harness.latest.windows[&second].minimized);

            harness.advance(Duration::from_millis(230));
            harness.notification(WindowNotification::Focus {
                id: first,
                minimized: false,
                trace: dome_core::core_handle::FocusTrace::new("minimized_focus", None),
            });
            harness.notification(WindowNotification::Title {
                id: first,
                title: Some("discard while minimized".into()),
            });
            harness.notification(WindowNotification::Title {
                id: second,
                title: Some("focus and title consumed".into()),
            });
            harness.step();
            assert!(harness.latest.windows[&first].minimized);
            assert_eq!(
                harness.latest.windows[&first].metadata.title(),
                Some("discard while minimized")
            );
            assert_eq!(
                harness.latest.windows[&second].metadata.title(),
                Some("focus and title consumed")
            );
            assert!(!harness.latest.windows[&second].minimized);
            assert!(harness.windows.minimized(first));

            harness.notification(inventory(observed_window(first, INITIAL), harness.now()));
            harness.step();
            assert!(!harness.latest.windows[&first].minimized);
            assert!(!harness.latest.windows[&second].minimized);
            harness.shutdown();
        })
        .await;
}
