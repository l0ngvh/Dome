use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    DisplayMode, DomeUpdate, FractionalCoordinate, FractionalLength, Logical, ManagedWindow,
    PixelRect, PublishedState, WindowHandle, WorkspaceEntry,
};
use futures::StreamExt;

use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, configured_core, native_window_server,
    observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::{
    AppObservation, NativeAppObservation, NativeEvent, NativeFullscreenObservation,
    NativeWindowObservation, NativeWindowServer, SimulatedWindowServer, WindowNotification,
    WindowObservation,
};
use crate::platform::overlay_scene::OverlayScene;

fn inventory(window: WindowObservation) -> AppObservation {
    AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(window.id, window.clone())].into(),
        [window.id].into(),
        Instant::now(),
    )
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

async fn prompt_read(server: &Rc<NativeWindowServer>, window: WindowObservation) {
    let mut reads = server
        .applications
        .lock()
        .unwrap()
        .register_controlled_reads(PROCESS_ID);
    let acquisition = tokio::task::LocalSet::new();
    acquisition
        .run_until(async {
            server
                .receive(NativeEvent::WindowMovedOrResized { pid: PROCESS_ID })
                .await;
            let request = tokio::time::timeout(Duration::from_secs(1), reads.recv())
                .await
                .unwrap()
                .unwrap();
            assert!(request.ids.contains(&(window.id.get() as u32)));
            let window = NativeWindowObservation {
                cg_id: window.id.get() as u32,
                pid: window.pid,
                metadata: window.metadata,
                valid: window.valid,
                minimized: window.minimized,
                native_fullscreen: window.native_fullscreen,
                role: window.role,
                subrole: window.subrole,
                is_root: window.is_root,
                position_settable: window.position_settable,
                size_settable: window.size_settable,
                main_settable: window.main_settable,
                rect: window.rect,
                corner_radius: window.corner_radius,
            };
            assert!(
                request
                    .reply
                    .send(Ok(Some(NativeAppObservation {
                        pid: PROCESS_ID,
                        listed: vec![window.clone()],
                        requested: [(window.cg_id, window)].into(),
                        requested_ids: request.ids,
                        invalid: vec![]
                    })))
                    .is_ok()
            );
            server.applications.lock().unwrap().remove(PROCESS_ID);
            drop(reads);
        })
        .await;
    tokio::time::timeout(Duration::from_secs(1), acquisition)
        .await
        .expect("prompt read completion timed out");
}

fn supplied_layout(
    mut state: PublishedState<Logical>,
    entries: &[(WindowHandle, PixelRect<Logical>, bool)],
) -> PublishedState<Logical> {
    let workspace = state
        .workspaces
        .iter_mut()
        .find(|workspace| workspace.id == state.focused_workspace)
        .unwrap();
    for &(id, rectangle, floating) in entries {
        workspace.members.push(id);
        let entry = if floating {
            WorkspaceEntry::Float {
                is_highlighted: true,
                corner_radius: FractionalLength::ZERO,
            }
        } else {
            WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle: rectangle,
                is_highlighted: true,
                spawn_direction: None,
                corner_radius: FractionalLength::ZERO,
            }
        };
        workspace.layout.push((id, entry));
        state.windows.insert(
            id,
            ManagedWindow {
                metadata: Box::new(observed_window(id, rectangle).metadata),
                workspace: Some(workspace.id),
                display_mode: if floating {
                    DisplayMode::Float
                } else {
                    DisplayMode::Tiling
                },
                minimized: false,
                urgent: false,
            },
        );
    }
    state
}

#[tokio::test(flavor = "current_thread")]
async fn repeated_prompt_movement_reads_leave_workspace_navigation_available() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(15), async {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
                let mut owners =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                loop {
                    if owners
                        .publications
                        .next()
                        .await
                        .unwrap()
                        .state
                        .windows
                        .contains_key(&id)
                    {
                        break;
                    }
                }
                loop {
                    if matches!(
                        owners.presentations.recv().await.unwrap(),
                        DesktopShellCommand::SetOverlayFocus(true)
                    ) {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
                server.state.borrow().emit(WindowNotification::Focus {
                    id,
                    minimized: false,
                    trace: dome_core::core_handle::FocusTrace::new("old_movement_setup", None),
                });
                let mut selected = None;
                let focused = tokio::time::timeout(Duration::from_secs(1), async {
                    loop {
                        let state = owners.publications.next().await.unwrap().state;
                        selected = state.selected_window;
                        if selected == Some(id) {
                            break;
                        }
                    }
                })
                .await;
                assert!(
                    focused.is_ok(),
                    "focus report did not select {id:?}, selected={selected:?}, frame={:?}",
                    windows.frame(id)
                );
                let cases = [
                    (Some(PixelRect::new(0, 0, 1200, 800)), Some(false)),
                    (Some(INITIAL), None),
                    (None, Some(false)),
                    (Some(INITIAL), Some(false)),
                ];
                for (round, (rectangle, fullscreen)) in (0..4)
                    .flat_map(|_| cases)
                    .chain([(None, Some(true))])
                    .enumerate()
                {
                    tokio::time::sleep(Duration::from_millis(230)).await;
                    let mut observation = observed_window(id, INITIAL);
                    observation.rect = rectangle;
                    observation.native_fullscreen = fullscreen;
                    prompt_read(&server, observation).await;
                    owners.core_handle.handle_action(workspace("other"));
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if update.state.workspaces.iter().any(|workspace| {
                            workspace.id == update.state.focused_workspace
                                && workspace.name == "other"
                        }) {
                            break;
                        }
                    }
                    owners.core_handle.handle_action(workspace("0"));
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if update.state.workspaces.iter().any(|workspace| {
                            workspace.id == update.state.focused_workspace && workspace.name == "0"
                        }) {
                            assert_eq!(
                                update.state.selected_window,
                                Some(id),
                                "round={round}, rectangle={rectangle:?}, fullscreen={fullscreen:?}, members={:?}, frame={:?}",
                                update.state.workspaces.iter().map(|workspace| (&workspace.name, &workspace.members)).collect::<Vec<_>>(),
                                windows.frame(id)
                            );
                            break;
                        }
                    }
                }
                owners.shutdown().await;
            })
            .await
            .expect("movement workspace navigation timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn prompt_read_publishes_fullscreen_without_settlement_delivery() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
                let mut owners =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                loop {
                    let update = owners.publications.next().await.unwrap();
                    if update.state.windows.contains_key(&id) {
                        assert!(
                            update
                                .state
                                .workspaces
                                .iter()
                                .flat_map(|workspace| &workspace.layout)
                                .any(|(window, entry)| *window == id
                                    && matches!(entry, WorkspaceEntry::Tiling { .. }))
                        );
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(230)).await;
                let mut observation = observed_window(id, PixelRect::new(0, 0, 1200, 800));
                observation.native_fullscreen = Some(true);
                prompt_read(&server, observation).await;
                loop {
                    let update = owners.publications.next().await.unwrap();
                    if update
                        .state
                        .workspaces
                        .iter()
                        .flat_map(|workspace| &workspace.layout)
                        .any(|(window, entry)| {
                            *window == id && matches!(entry, WorkspaceEntry::Fullscreen { .. })
                        })
                    {
                        break;
                    }
                }
                owners.shutdown().await;
            })
            .await
            .expect("prompt fullscreen publication timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn prompt_movement_preserves_known_minimization_until_readable_restoration_reaches_scene() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(6), async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
            let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            let mut scene = OverlayScene::new();
            loop {
                tokio::select! {
                    update = owners.publications.next() => scene.replace_logical_state(update.unwrap().state),
                    command = owners.presentations.recv() => if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
                }
                if scene.logical().is_some_and(|state| state.windows.contains_key(&id) && overlay_placements(state, &scene).borders.iter().any(|border| border.id == id)) { break; }
            }
            for minimized in [Some(true), None, Some(false)] {
                tokio::time::sleep(Duration::from_millis(230)).await;
                let mut observation = observed_window(id, INITIAL);
                observation.minimized = minimized;
                prompt_read(&server, observation).await;
                match minimized {
                    None => {
                        let observation_window = tokio::time::sleep(Duration::from_millis(40));
                        tokio::pin!(observation_window);
                        loop {
                            tokio::select! {
                                _ = &mut observation_window => break,
                                update = owners.publications.next() => scene.replace_logical_state(update.unwrap().state),
                                command = owners.presentations.recv() => if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
                            }
                            assert!(scene.logical().unwrap().windows[&id].minimized);
                            assert!(overlay_placements(scene.logical().unwrap(), &scene).borders.is_empty());
                        }
                        assert!(scene.logical().unwrap().windows[&id].minimized);
                        assert!(overlay_placements(scene.logical().unwrap(), &scene).borders.is_empty());
                    }
                    Some(expected_minimized) => {
                        loop {
                            tokio::select! {
                                update = owners.publications.next() => scene.replace_logical_state(update.unwrap().state),
                                command = owners.presentations.recv() => if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
                            }
                            let state = scene.logical().unwrap();
                            let borders = overlay_placements(state, &scene).borders;
                            if state.windows[&id].minimized == expected_minimized
                                && borders.iter().any(|border| border.id == id) != expected_minimized
                            {
                                break;
                            }
                        }
                    }
                }
            }
            owners.shutdown().await;
        }).await.expect("movement presentation timed out");
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn floating_movement_survives_processing_and_tiled_drag_waits_for_completion() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for floating in [false, true] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (server, mut notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let mut consumer =
                    CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                consumer
                    .compositor
                    .notification(notifications.recv().await.unwrap(), Instant::now());
                consumer.compositor.notification(
                    WindowNotification::Focus {
                        id,
                        minimized: false,
                        trace: dome_core::core_handle::FocusTrace::new("movement_consumer", None),
                    },
                    Instant::now(),
                );
                let mut state =
                    supplied_layout(consumer.initial_state.clone(), &[(id, AREA, floating)]);
                state.selected_window = Some(id);
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state: state.clone(),
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                let expected = windows.frame(id);
                tokio::time::sleep(Duration::from_millis(210)).await;
                let external = PixelRect::new(170, 190, 350, 260);
                windows.move_externally(id, external);
                consumer.compositor.notification(
                    WindowNotification::MovementStarted { pid: PROCESS_ID },
                    Instant::now(),
                );
                consumer.compositor.notification(
                    WindowNotification::PostMovementGeometryObserved {
                        app: inventory(observed_window(id, external)),
                    },
                    Instant::now(),
                );
                consumer.compositor.clock();
                assert_eq!(windows.frame(id), external);
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state: state.clone(),
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                assert_eq!(windows.frame(id), external);
                let mut scene = OverlayScene::new();
                scene.replace_logical_state(state);
                while let Ok(command) = consumer.presentations.try_recv() {
                    if let DesktopShellCommand::NativePresentation(update) = command {
                        scene.update_native_appearance(update);
                    }
                }
                assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, external);
                assert!(
                    overlay_placements(scene.logical().unwrap(), &scene)
                        .borders
                        .iter()
                        .any(|border| border.id == id)
                );
                consumer.compositor.notification(
                    WindowNotification::MovementStopped { pid: PROCESS_ID },
                    Instant::now(),
                );
                consumer.compositor.notification(
                    WindowNotification::AppWindows(inventory(observed_window(id, external))),
                    Instant::now(),
                );
                consumer.compositor.clock();
                if floating {
                    assert_eq!(windows.frame(id), external);
                    let mut tiled =
                        supplied_layout(consumer.initial_state.clone(), &[(id, AREA, false)]);
                    tiled.selected_window = Some(id);
                    consumer
                        .updates
                        .unbounded_send(DomeUpdate {
                            state: tiled,
                            commands: vec![],
                        })
                        .unwrap();
                    consumer.compositor.clock();
                    assert_eq!(windows.frame(id), AREA);
                } else {
                    assert_eq!(windows.frame(id), expected);
                }
                consumer.stop_core().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn application_suppression_keeps_prompt_reads_and_real_settlement_releases_pending_publication()
 {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let first = WindowHandle::new(41);
                let second = WindowHandle::new(42);
                let destination = PixelRect::new(40, 60, 500, 400);
                let changed = PixelRect::new(60, 80, 600, 500);
                let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
                let (server, mut notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let mut consumer =
                    CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                for id in [first, second] {
                    server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                    consumer
                        .compositor
                        .notification(notifications.recv().await.unwrap(), Instant::now());
                }
                let mut reads = server
                    .applications
                    .lock()
                    .unwrap()
                    .register_controlled_reads(PROCESS_ID);
                let acquisition = tokio::task::LocalSet::new();
                acquisition
                    .run_until(async {
                        let state = supplied_layout(
                            consumer.initial_state.clone(),
                            &[(first, destination, false)],
                        );
                        consumer
                            .updates
                            .unbounded_send(DomeUpdate {
                                state,
                                commands: vec![],
                            })
                            .unwrap();
                        consumer.compositor.clock();
                        assert_eq!(windows.frame(first), destination);
                        server
                            .receive(NativeEvent::WindowMovedOrResized { pid: PROCESS_ID })
                            .await;
                        while let Ok(notification) = notifications.try_recv() {
                            consumer
                                .compositor
                                .notification(notification, Instant::now());
                        }
                        let state = supplied_layout(
                            consumer.initial_state.clone(),
                            &[(first, destination, false), (second, destination, false)],
                        );
                        consumer
                            .updates
                            .unbounded_send(DomeUpdate {
                                state,
                                commands: vec![],
                            })
                            .unwrap();
                        consumer.compositor.clock();
                        assert_eq!(
                            windows.frame(second),
                            destination,
                            "sibling placement suppresses movement-start for the application"
                        );
                        let prompt = reads.recv().await.unwrap();
                        assert_eq!(prompt.ids.len(), 2);
                        assert!(prompt.reply.send(Ok(None)).is_ok());
                        let event = {
                            let mut events = server.events.borrow_mut().take().unwrap();
                            let event = events.recv().await.unwrap();
                            *server.events.borrow_mut() = Some(events);
                            event
                        };
                        assert!(matches!(
                            event,
                            NativeEvent::MovementSettled {
                                pid: PROCESS_ID,
                                ..
                            }
                        ));
                        server.receive(event).await;
                        let settled = reads.recv().await.unwrap();
                        assert_eq!(settled.ids.len(), 2);
                        while let Ok(notification) = notifications.try_recv() {
                            consumer
                                .compositor
                                .notification(notification, Instant::now());
                        }
                        assert!(settled.reply.send(Ok(None)).is_ok());
                    })
                    .await;
                acquisition.await;
                server.close_applications().unwrap();
                tokio::time::sleep(Duration::from_millis(210)).await;
                server
                    .receive(NativeEvent::WindowMovedOrResized { pid: PROCESS_ID })
                    .await;
                while let Ok(notification) = notifications.try_recv() {
                    consumer
                        .compositor
                        .notification(notification, Instant::now());
                }
                let state = supplied_layout(
                    consumer.initial_state.clone(),
                    &[(first, destination, false), (second, changed, false)],
                );
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state,
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                assert_eq!(
                    windows.frame(second),
                    destination,
                    "unsuppressed movement blocks the new destination"
                );
                let event = {
                    let mut events = server.events.borrow_mut().take().unwrap();
                    let event = events.recv().await.unwrap();
                    *server.events.borrow_mut() = Some(events);
                    event
                };
                assert!(matches!(
                    event,
                    NativeEvent::MovementSettled {
                        pid: PROCESS_ID,
                        ..
                    }
                ));
                server.receive(event).await;
                while let Ok(notification) = notifications.try_recv() {
                    consumer
                        .compositor
                        .notification(notification, Instant::now());
                }
                consumer.compositor.clock();
                assert_eq!(
                    windows.frame(second),
                    changed,
                    "settlement releases placement despite unavailable application reads"
                );
                consumer.stop_core().await;
            })
            .await
            .expect("movement suppression or settlement timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_fullscreen_mode_requires_confirmed_geometry_exit_and_preserves_parking() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(6), async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core("return { border_size = 0, minimum_width = 1, minimum_height = 1 }", vec![primary_monitor()]).await;
            let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            let mut state = owners.publications.next().await.unwrap().state;
            loop {
                if state.windows.contains_key(&id) && windows.frame(id) == AREA { break; }
                tokio::select! { update = owners.publications.next() => state = update.unwrap().state, _ = tokio::time::sleep(Duration::from_millis(5)) => {} }
            }
            assert_eq!(state.windows[&id].display_mode, DisplayMode::Tiling);
            let native = PixelRect::new(0, 0, 1200, 800);
            windows.move_externally(id, native);
            let notification = |fullscreen: Option<bool>, geometry: bool| WindowNotification::NativeFullscreen(NativeFullscreenObservation::new(id, PROCESS_ID, fullscreen, geometry.then_some((FractionalCoordinate::new(70.0), FractionalCoordinate::new(90.0))), geometry.then_some((FractionalLength::new(300.0), FractionalLength::new(200.0)))));
            server.state.borrow().emit(notification(Some(true), false));
            loop { state = owners.publications.next().await.unwrap().state; if state.windows[&id].display_mode == DisplayMode::Fullscreen { break; } }
            let fullscreen_target = state.workspaces.iter().flat_map(|workspace| &workspace.layout).find_map(|(window, entry)| match entry {
                WorkspaceEntry::Fullscreen { rectangle, .. } if *window == id => Some(*rectangle),
                _ => None,
            }).unwrap();
            while windows.frame(id) != fullscreen_target {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert_eq!(windows.frame(id), fullscreen_target);
            owners.core_handle.handle_action(workspace("other"));
            loop {
                if state.workspaces.iter().any(|workspace| workspace.id == state.focused_workspace && workspace.name == "other") && windows.frame(id).x().value() == AREA.right().value() - 1 { break; }
                tokio::select! { update = owners.publications.next() => state = update.unwrap().state, _ = tokio::time::sleep(Duration::from_millis(5)) => {} }
            }
            assert!(!windows.minimized(id));
            owners.core_handle.handle_action(workspace("0"));
            loop { state = owners.publications.next().await.unwrap().state; if state.workspaces.iter().any(|workspace| workspace.id == state.focused_workspace && workspace.name == "0") { break; } }
            tokio::time::sleep(Duration::from_millis(230)).await;
            for (fullscreen, geometry, title) in [(None, true, "unknown fullscreen consumed"), (Some(false), false, "missing geometry consumed")] {
                server.state.borrow().emit(notification(fullscreen, geometry));
                server.state.borrow().emit(WindowNotification::Title { id, title: Some(title.into()) });
                loop { state = owners.publications.next().await.unwrap().state; if state.windows[&id].metadata.title() == Some(title) { break; } }
                assert_eq!(state.windows[&id].display_mode, DisplayMode::Fullscreen);
            }
            windows.move_externally(id, INITIAL);
            server.state.borrow().emit(notification(Some(false), true));
            loop {
                if state.windows[&id].display_mode == DisplayMode::Tiling && windows.frame(id) == AREA { break; }
                tokio::select! { update = owners.publications.next() => state = update.unwrap().state, _ = tokio::time::sleep(Duration::from_millis(5)) => {} }
            }
            owners.shutdown().await;
        }).await.expect("native fullscreen transition timed out");
    }).await;
}
