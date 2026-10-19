use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    DisplayMode, DomeUpdate, FractionalLength, ManagedWindow, WindowHandle, WorkspaceEntry,
};

use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, native_window_server, observed_window,
    primary_monitor,
};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, WindowNotification,
};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

#[tokio::test(flavor = "current_thread")]
async fn tiled_window_adopts_visible_geometry_and_corrects_to_published_destination() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, mut notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let mut consumer =
                CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            let observation = observed_window(id, INITIAL);
            server.acquire_window(observation.clone(), Rc::new(windows.clone()));
            consumer
                .compositor
                .notification(notifications.try_recv().unwrap(), Instant::now());
            consumer.compositor.notification(
                WindowNotification::Focus {
                    id,
                    minimized: false,
                    trace: dome_core::core_handle::FocusTrace::new("geometry_consumer", None),
                },
                Instant::now(),
            );

            let mut state = consumer.initial_state.clone();
            let workspace = state
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.id == state.focused_workspace)
                .unwrap();
            workspace.members = vec![id];
            workspace.selected_window = Some(id);
            workspace.layout = vec![(
                id,
                WorkspaceEntry::Tiling {
                    rectangle: AREA,
                    visible_rectangle: AREA,
                    is_highlighted: true,
                    spawn_direction: None,
                    corner_radius: FractionalLength::ZERO,
                },
            )];
            state.windows.insert(
                id,
                ManagedWindow {
                    metadata: Box::new(observation.metadata),
                    workspace: Some(workspace.id),
                    display_mode: DisplayMode::Tiling,
                    minimized: false,
                    urgent: false,
                },
            );
            state.selected_window = Some(id);
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            assert_eq!(windows.frame(id), AREA);

            let mut scene = OverlayScene::new();
            scene.replace_logical_state(state);
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(
                scene.native_appearance(&id).unwrap().representation,
                NativeRepresentation::RealWindow
            );

            let observed = dome_core::PixelRect::new(10, 40, 1200, 780);
            tokio::time::sleep(Duration::from_millis(210)).await;
            let now = Instant::now();
            windows.move_externally(id, observed);
            let observation = observed_window(id, observed);
            consumer.compositor.notification(
                WindowNotification::PostMovementGeometryObserved {
                    app: AppObservation::new(
                        PROCESS_ID,
                        vec![observation.clone()],
                        [(id, observation)].into(),
                        [id].into(),
                        now,
                    ),
                },
                now,
            );
            consumer.compositor.submit_eligible_geometry(now);
            assert_eq!(
                windows.frame(id),
                AREA,
                "native correction reaches the supplied destination"
            );
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, observed);
            assert!(
                scene
                    .logical()
                    .unwrap()
                    .workspaces
                    .iter()
                    .flat_map(|workspace| &workspace.layout)
                    .any(|(window, entry)| *window == id
                        && matches!(entry,
                WorkspaceEntry::Tiling { rectangle, .. } if *rectangle == AREA))
            );

            tokio::time::sleep(Duration::from_millis(210)).await;
            let now = Instant::now();
            let observation = observed_window(id, windows.frame(id));
            consumer.compositor.notification(
                WindowNotification::PostMovementGeometryObserved {
                    app: AppObservation::new(
                        PROCESS_ID,
                        vec![observation.clone()],
                        [(id, observation)].into(),
                        [id].into(),
                        now,
                    ),
                },
                now,
            );
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, AREA);
            assert_eq!(windows.frame(id), AREA);
            consumer.stop_core().await;
        })
        .await;
}

async fn focused_float_consumer(
    with_other_workspace: bool,
) -> (
    CompositorConsumer,
    SimulatedWindowServer,
    dome_core::PublishedState<dome_core::Logical>,
    OverlayScene<dome_core::Logical>,
) {
    let id = WindowHandle::new(41);
    let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
    let (server, mut notifications) =
        native_window_server(&windows, SimulatedNativeServices::new());
    let mut monitors = vec![primary_monitor()];
    if with_other_workspace {
        let mut secondary = primary_monitor();
        secondary.handle = dome_core::MonitorHandle::new(20);
        secondary.device_name = "Secondary".into();
        secondary.cg_display_id = Some(20);
        secondary.bounds = dome_core::PixelRect::new(1200, 0, 1200, 800).to_dimension();
        secondary.work_area = dome_core::PixelRect::new(1200, 20, 1200, 780);
        monitors.push(secondary);
    }
    let mut consumer = CompositorConsumer::new(server.clone(), monitors).await;
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    let observation = observed_window(id, INITIAL);
    server.acquire_window(observation.clone(), Rc::new(windows.clone()));
    consumer
        .compositor
        .notification(notifications.try_recv().unwrap(), Instant::now());
    consumer.compositor.update_native_focus(Some(id));
    let mut state = consumer.initial_state.clone();
    let workspace = state
        .workspaces
        .iter_mut()
        .find(|workspace| workspace.id == state.focused_workspace)
        .unwrap();
    workspace.members = vec![id];
    workspace.selected_window = Some(id);
    workspace.layout = vec![(
        id,
        WorkspaceEntry::Float {
            is_highlighted: true,
            corner_radius: FractionalLength::new(16.0),
        },
    )];
    state.windows.insert(
        id,
        ManagedWindow {
            metadata: Box::new(observation.metadata),
            workspace: Some(workspace.id),
            display_mode: DisplayMode::Float,
            minimized: false,
            urgent: false,
        },
    );
    state.selected_window = Some(id);
    consumer
        .updates
        .unbounded_send(DomeUpdate {
            state: state.clone(),
            commands: vec![],
        })
        .unwrap();
    consumer.compositor.clock();
    let mut scene = OverlayScene::new();
    scene.replace_logical_state(state.clone());
    while let Ok(command) = consumer.presentations.try_recv() {
        if let DesktopShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
    assert_eq!(
        scene.native_appearance(&id).unwrap().representation,
        NativeRepresentation::RealWindow
    );
    assert!(scene.native_appearance(&id).unwrap().native_focused);
    (consumer, windows, state, scene)
}

#[tokio::test(flavor = "current_thread")]
async fn floating_window_adopts_accepted_visible_geometry() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let (mut consumer, windows, state, mut scene) = focused_float_consumer(false).await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            let moved = dome_core::PixelRect::new(200, 150, 300, 200);
            assert_ne!(scene.native_appearance(&id).unwrap().actual_frame, moved);
            windows.move_externally(id, moved);
            let observation = observed_window(id, moved);
            let now = Instant::now();
            consumer.compositor.notification(
                WindowNotification::PostMovementGeometryObserved {
                    app: AppObservation::new(
                        PROCESS_ID,
                        vec![observation.clone()],
                        [(id, observation)].into(),
                        [id].into(),
                        now,
                    ),
                },
                now,
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, moved);
            assert_eq!(
                scene.native_appearance(&id).unwrap().representation,
                NativeRepresentation::RealWindow
            );
            assert!(scene.native_appearance(&id).unwrap().native_focused);
            assert_eq!(windows.frame(id), moved);
            assert!(consumer.compositor.controls.contains_key(&id));
            assert_eq!(state.windows[&id].display_mode, DisplayMode::Float);
            assert!(
                consumer
                    .compositor
                    .logical
                    .as_ref()
                    .unwrap()
                    .windows
                    .contains_key(&id)
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn floating_movement_updates_accepted_geometry_during_drag() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let (mut consumer, windows, state, mut scene) = focused_float_consumer(true).await;
            let destination = windows.frame(id);
            tokio::time::sleep(Duration::from_millis(210)).await;
            consumer.compositor.notification(
                WindowNotification::MovementStarted { pid: PROCESS_ID },
                Instant::now(),
            );
            let mut hidden = state.clone();
            let other = state.monitors[1].active_workspace;
            hidden.monitors[0].active_workspace = other;
            hidden.focused_workspace = other;
            hidden.selected_window = None;
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: hidden.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            scene.replace_logical_state(hidden);
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(
                scene.native_appearance(&id).unwrap().representation,
                NativeRepresentation::Hidden
            );
            assert_eq!(windows.frame(id), destination, "drag blocks parking");
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.update_native_focus(Some(id));
            consumer.compositor.clock();
            scene.replace_logical_state(state);
            let moved = dome_core::PixelRect::new(300, 250, 300, 200);
            windows.move_externally(id, moved);
            let observation = observed_window(id, moved);
            let now = Instant::now();
            consumer.compositor.notification(
                WindowNotification::PostMovementGeometryObserved {
                    app: AppObservation::new(
                        PROCESS_ID,
                        vec![observation.clone()],
                        [(id, observation)].into(),
                        [id].into(),
                        now,
                    ),
                },
                now,
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, moved);
            assert_eq!(
                scene.native_appearance(&id).unwrap().representation,
                NativeRepresentation::RealWindow
            );
            assert!(scene.native_appearance(&id).unwrap().native_focused);
            assert_eq!(windows.frame(id), moved);
            consumer.compositor.notification(
                WindowNotification::MovementStopped { pid: PROCESS_ID },
                Instant::now(),
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(
                windows.frame(id),
                destination,
                "settlement releases retained destination without another observation"
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn floating_window_is_hidden_after_workspace_switch() {
    use crate::action::{Action, FocusTarget, ToggleTarget};
    use crate::platform::macos::dome::compositor::tests::CoreCompositor;
    use crate::platform::macos::overlays::scene::overlay_placements;
    use futures::StreamExt;
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let id = WindowHandle::new(41);
            let second = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL), (second, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = super::configured_core("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }", vec![primary_monitor()]).await;
            let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            server.acquire_window(observed_window(second, INITIAL), Rc::new(windows.clone()));
            loop { let update = owners.publications.next().await.unwrap(); if update.state.windows.contains_key(&id) && update.state.windows.contains_key(&second) { break; } }
            tokio::time::sleep(Duration::from_millis(510)).await;
            server.state.borrow().notifications.send(WindowNotification::Focus { id, minimized: false, trace: dome_core::core_handle::FocusTrace::new("float_workspace", None) }).unwrap();
            loop { let update = owners.publications.next().await.unwrap(); if update.state.selected_window == Some(id) { break; } }
            owners.core_handle.handle_action(Action::Toggle { target: ToggleTarget::Float });
            let mut scene = OverlayScene::new();
            loop {
                tokio::select! {
                    update = owners.publications.next() => { scene.replace_logical_state(update.unwrap().state); }
                    command = owners.presentations.recv() => { if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); } }
                    _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
                if let Some(state) = scene.logical()
                    && state.windows.get(&id).is_some_and(|window| window.display_mode == DisplayMode::Float)
                    && scene.native_appearance(&id).is_some_and(|appearance| appearance.native_focused && appearance.representation == NativeRepresentation::RealWindow)
                    && overlay_placements(state, &scene).borders.iter().any(|border| border.id == id)
                {
                    break;
                }
            }
            let before = windows.frame(id);
            assert!(!windows.minimized(id));
            assert!(before.x().value() < 1200 && before.right().value() > 0);
            assert!(before.y().value() < 800 && before.bottom().value() > 0);
            owners.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "other".into(), monitor: None } });
            loop {
                tokio::select! {
                    update = owners.publications.next() => { scene.replace_logical_state(update.unwrap().state); }
                    command = owners.presentations.recv() => { if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); } }
                    _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
                let Some(state) = scene.logical() else { continue };
                let drawing = overlay_placements(state, &scene);
                if windows.frame(id) == dome_core::PixelRect::new(1199, 799, before.width().value(), before.height().value())
                    && scene.native_appearance(&id).is_some_and(|appearance| appearance.representation == NativeRepresentation::Hidden)
                    && !drawing.borders.iter().any(|border| border.id == id)
                    && !drawing.mirrors.contains_key(&id) {
                    assert!(state.windows.contains_key(&id));
                    assert!(!windows.minimized(id));
                    break;
                }
            }
            owners.shutdown().await;
        }).await.expect("float workspace coordination timed out");
    }).await;
}
