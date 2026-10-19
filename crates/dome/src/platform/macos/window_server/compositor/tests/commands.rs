use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{CompositorCommand, WindowHandle};
use futures::StreamExt;

use super::{
    AREA, INITIAL, PROCESS_ID, configured_core, native_window_server, observed_window,
    primary_monitor,
};
use crate::action::Action;
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, WindowNotification, WindowObservation,
};

fn inventory(window: WindowObservation) -> WindowNotification {
    WindowNotification::AppWindows(AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(window.id, window.clone())].into(),
        [window.id].into(),
        Instant::now(),
    ))
}

#[tokio::test(flavor = "current_thread")]
async fn close_and_restore_commands_change_native_state_before_observation_changes_core_state() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(6), async {
            for restore in [false, true] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core("return { border_size = 0, minimum_width = 1, minimum_height = 1 }", vec![primary_monitor()]).await;
                let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                let mut state = owners.publications.next().await.unwrap().state;
                let admission = tokio::time::timeout(Duration::from_secs(1), async {
                    loop {
                        if state.windows.contains_key(&id) && windows.frame(id) == AREA { break; }
                        tokio::select! { update = owners.publications.next() => state = update.unwrap().state, _ = tokio::time::sleep(Duration::from_millis(5)) => {} }
                    }
                }).await;
                assert!(admission.is_ok(), "restore={restore}, selected={:?}, admitted={}, frame={:?}, workspaces={:?}", state.selected_window, state.windows.contains_key(&id), windows.frame(id), state.workspaces.iter().map(|workspace| (&workspace.name, &workspace.members)).collect::<Vec<_>>());
                loop {
                    if matches!(owners.presentations.recv().await.unwrap(), DesktopShellCommand::SetOverlayFocus(true)) { break; }
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                server.state.borrow().emit(WindowNotification::Focus {
                    id,
                    minimized: false,
                    trace: dome_core::core_handle::FocusTrace::new("command_setup", None),
                });
                let focused = tokio::time::timeout(Duration::from_secs(1), async {
                    while state.selected_window != Some(id) {
                        state = owners.publications.next().await.unwrap().state;
                    }
                }).await;
                assert!(focused.is_ok(), "restore={restore}, focus report did not select {id:?}, selected={:?}, admitted={}, frame={:?}", state.selected_window, state.windows.contains_key(&id), windows.frame(id));
                if restore {
                    windows.minimize_externally(id);
                    tokio::time::sleep(Duration::from_millis(210)).await;
                    let mut minimized = observed_window(id, AREA);
                    minimized.minimized = Some(true);
                    server.state.borrow().emit(inventory(minimized));
                    loop {
                        state = owners.publications.next().await.unwrap().state;
                        if state.windows[&id].minimized { break; }
                    }
                    assert!(windows.minimized(id));
                    owners.core_handle.handle_action(Action::UnminimizeWindow { id });
                } else {
                    assert!(windows.exists(id));
                    owners.core_handle.handle_action(Action::Close);
                }
                let expected = if restore { CompositorCommand::Restore(id) } else { CompositorCommand::Close(id) };
                let mut command_received = false;
                loop {
                    let changed = if restore { !windows.minimized(id) } else { !windows.exists(id) };
                    if command_received && changed { break; }
                    tokio::select! {
                        update = owners.publications.next() => {
                            let update = update.unwrap();
                            command_received |= update.commands.contains(&expected);
                            state = update.state;
                        },
                        _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                }
                assert!(state.windows.contains_key(&id), "commands do not manufacture destruction");
                if restore {
                    assert!(state.windows[&id].minimized, "restoration requires a readable observation");
                    tokio::time::sleep(Duration::from_millis(210)).await;
                    server.state.borrow().emit(inventory(observed_window(id, windows.frame(id))));
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if !update.state.windows[&id].minimized { break; }
                    }
                } else {
                    server.state.borrow().emit(WindowNotification::WindowRemoved(id));
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if !update.state.windows.contains_key(&id) { break; }
                    }
                }
                owners.shutdown().await;
            }
        }).await.expect("command delivery or observation publication timed out");
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn minimized_focus_and_title_completion_do_not_restore_until_geometry_and_late_title_is_discarded()
 {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(6), async {
            let first = WindowHandle::new(41);
            let second = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true } }", vec![primary_monitor()]).await;
            let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            for id in [first, second] { server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone())); }
            loop { if owners.publications.next().await.unwrap().state.windows.len() == 2 { break; } }
            tokio::time::sleep(Duration::from_millis(230)).await;
            windows.minimize_externally(first);
            let mut minimized = observed_window(first, windows.frame(first));
            minimized.minimized = Some(true);
            server.state.borrow().emit(inventory(minimized));
            loop {
                let update = owners.publications.next().await.unwrap();
                if update.state.windows[&first].minimized {
                    assert!(!update.state.windows[&second].minimized);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(230)).await;
            server.state.borrow().emit(WindowNotification::Focus { id: first, minimized: false, trace: dome_core::core_handle::FocusTrace::new("minimized_focus", None) });
            server.state.borrow().emit(WindowNotification::Title { id: first, title: Some("discard while minimized".into()) });
            server.state.borrow().emit(WindowNotification::Title { id: second, title: Some("focus and title consumed".into()) });
            loop {
                let update = owners.publications.next().await.unwrap();
                if update.state.windows[&second].metadata.title() == Some("focus and title consumed") {
                    assert!(update.state.windows[&first].minimized);
                    assert_eq!(update.state.windows[&first].metadata.title(), Some("Document 41"));
                    assert!(!update.state.windows[&second].minimized);
                    assert!(windows.minimized(first));
                    break;
                }
            }
            server.state.borrow().emit(inventory(observed_window(first, INITIAL)));
            loop {
                let update = owners.publications.next().await.unwrap();
                if !update.state.windows[&first].minimized {
                    assert!(!update.state.windows[&second].minimized);
                    break;
                }
            }
            server.state.borrow().emit(WindowNotification::WindowRemoved(first));
            loop { if !owners.publications.next().await.unwrap().state.windows.contains_key(&first) { break; } }
            tokio::time::sleep(Duration::from_millis(230)).await;
            server.state.borrow().emit(WindowNotification::Title { id: first, title: Some("too late".into()) });
            server.state.borrow().emit(WindowNotification::Title { id: second, title: Some("late title consumed".into()) });
            loop {
                let update = owners.publications.next().await.unwrap();
                if update.state.windows[&second].metadata.title() == Some("late title consumed") {
                    assert!(!update.state.windows.contains_key(&first));
                    break;
                }
            }
            owners.shutdown().await;
        }).await.expect("minimization and restoration timed out");
    }).await;
}
