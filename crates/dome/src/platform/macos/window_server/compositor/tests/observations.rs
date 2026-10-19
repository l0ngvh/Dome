use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    DisplayMode, DomeUpdate, FractionalLength, Logical, ManagedWindow, PixelRect, PublishedState,
    WindowHandle, WorkspaceEntry,
};
use futures::StreamExt;

use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, configured_core, native_window_server,
    observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::SimulatedNativeServices;
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::window_server::reconcile::WindowChange;
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, SystemObservation, WindowNotification, WindowObservation,
};

fn inventory(windows: Vec<WindowObservation>) -> AppObservation {
    AppObservation::new(
        PROCESS_ID,
        windows.clone(),
        windows
            .iter()
            .map(|window| (window.id, window.clone()))
            .collect(),
        windows.iter().map(|window| window.id).collect(),
        Instant::now(),
    )
}

fn tiled_state(
    mut state: PublishedState<Logical>,
    windows: &[(WindowHandle, PixelRect<Logical>)],
) -> PublishedState<Logical> {
    let workspace = state
        .workspaces
        .iter_mut()
        .find(|workspace| workspace.id == state.focused_workspace)
        .unwrap();
    for &(id, rectangle) in windows {
        workspace.members.push(id);
        workspace.layout.push((
            id,
            WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle: rectangle,
                is_highlighted: false,
                spawn_direction: None,
                corner_radius: FractionalLength::ZERO,
            },
        ));
        state.windows.insert(
            id,
            ManagedWindow {
                metadata: Box::new(observed_window(id, rectangle).metadata),
                workspace: Some(workspace.id),
                display_mode: DisplayMode::Tiling,
                minimized: false,
                urgent: false,
            },
        );
    }
    state
}

#[tokio::test(flavor = "current_thread")]
async fn own_process_window_is_rejected_before_acquired_notification() {
    let id = WindowHandle::new(41);
    let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
    let (server, mut notifications) =
        native_window_server(&windows, SimulatedNativeServices::new());
    let mut observation = observed_window(id, INITIAL);
    observation.pid = std::process::id() as i32;
    server.state.borrow_mut().apps.insert(observation.pid, true);
    server.acquire_window(observation, Rc::new(windows.clone()));
    assert!(!server.contains_window(id));
    assert!(notifications.try_recv().is_err());
    assert_eq!(windows.frame(id), INITIAL);
}

#[tokio::test(flavor = "current_thread")]
async fn native_access_precedes_manageability_and_later_discovery_is_reconsidered() {
    tokio::task::LocalSet::new().run_until(async {
        for rejected in ["title", "role", "subrole", "root", "position", "size", "main", "minimized"] {
            let id = WindowHandle::new(41);
            let other = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL), (other, INITIAL)]);
            let (server, mut notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let mut consumer = CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
            let mut observation = observed_window(id, INITIAL);
            match rejected {
                "title" => observation.metadata.title = None,
                "role" => observation.role = Some("AXButton".into()),
                "subrole" => observation.subrole = Some("AXDialog".into()),
                "root" => observation.is_root = false,
                "position" => observation.position_settable = false,
                "size" => observation.size_settable = false,
                "main" => observation.main_settable = false,
                "minimized" => observation.minimized = Some(true),
                _ => unreachable!(),
            }
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observation.clone(), Rc::new(windows.clone()));
            let acquired = notifications.recv().await.unwrap();
            assert!(matches!(&acquired, WindowNotification::Acquired(window) if window.id == id));
            assert!(consumer.compositor.reconcile(acquired, Instant::now()).is_empty(), "{rejected}");
            assert_eq!(server.read_title(id).await, Some(None));
            assert!(!consumer.compositor.controls.contains_key(&id));
            server.acquire_window(observed_window(other, INITIAL), Rc::new(windows.clone()));
            let changes = consumer.compositor.reconcile(notifications.recv().await.unwrap(), Instant::now());
            assert!(matches!(changes.as_slice(), [WindowChange::Added { window, .. }] if window.id == other));
            let state = tiled_state(consumer.initial_state.clone(), &[(other, AREA)]);
            consumer.updates.unbounded_send(DomeUpdate { state, commands: vec![] }).unwrap();
            consumer.compositor.clock();
            assert!(consumer.compositor.reconcile(WindowNotification::AppWindows(inventory(vec![observation])), Instant::now()).is_empty());
            assert!(consumer.compositor.reconcile(WindowNotification::Focus { id, minimized: false, trace: dome_core::core_handle::FocusTrace::new("unmanageable", None) }, Instant::now()).is_empty());
            assert_eq!(windows.frame(id), INITIAL);
            assert_eq!(windows.frame(other), AREA);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            let changes = consumer.compositor.reconcile(notifications.try_recv().unwrap(), Instant::now());
            assert!(matches!(changes.as_slice(), [WindowChange::Added { window, .. }] if window.id == id), "{rejected}");
            let state = tiled_state(consumer.initial_state.clone(), &[(id, AREA), (other, AREA)]);
            consumer.updates.unbounded_send(DomeUpdate { state, commands: vec![] }).unwrap();
            consumer.compositor.clock();
            let target = consumer.compositor.controls[&id].placement_target;
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            while let Ok(notification) = notifications.try_recv() {
                consumer.compositor.notification(notification, Instant::now());
            }
            assert_eq!(consumer.compositor.controls[&id].placement_target, target);
            assert_eq!(windows.frame(id), AREA);
            consumer.stop_core().await;
        }
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn list_omission_retains_valid_requested_window_and_propagates_invalid_or_missing_removal() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(8), async {
                for outcome in ["valid", "invalid", "missing"] {
                    let first = WindowHandle::new(41);
                    let second = WindowHandle::new(42);
                    let windows =
                        SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
                    let (server, notifications) =
                        native_window_server(&windows, SimulatedNativeServices::new());
                    let (core, handle) = configured_core(
                        "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
                        vec![primary_monitor()],
                    )
                    .await;
                    let mut owners =
                        CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                    for id in [first, second] {
                        server
                            .acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                    }
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if update.state.windows.len() == 2 {
                            break;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(230)).await;
                    let listed = observed_window(first, windows.frame(first));
                    let mut requested = std::collections::HashMap::from([(first, listed.clone())]);
                    if outcome != "missing" {
                        let mut individual = observed_window(second, windows.frame(second));
                        individual.valid = outcome == "valid";
                        requested.insert(second, individual);
                    }
                    server.state.borrow().emit(WindowNotification::AppWindows(
                        AppObservation::new(
                            PROCESS_ID,
                            vec![listed],
                            requested,
                            [first, second].into(),
                            Instant::now(),
                        ),
                    ));
                    server.state.borrow().emit(WindowNotification::Title {
                        id: first,
                        title: Some("inventory processed".into()),
                    });
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if update.state.windows.get(&first).is_some_and(|window| {
                            window.metadata.title() == Some("inventory processed")
                        }) {
                            assert_eq!(
                                update.state.windows.contains_key(&second),
                                outcome == "valid",
                                "{outcome}"
                            );
                            assert!(update.state.windows.contains_key(&first));
                            break;
                        }
                    }
                    assert_eq!(server.contains_window(second), outcome == "valid");
                    assert!(
                        windows.exists(second),
                        "retirement does not close native windows"
                    );
                    owners.shutdown().await;
                }
            })
            .await
            .expect("inventory removal publication timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn removal_relayouts_survivor_and_late_inventory_and_movement_cannot_readmit() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let first = WindowHandle::new(41);
            let second = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true } }", vec![primary_monitor()]).await;
            let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            for id in [first, second] { server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone())); }
            let mut state = owners.publications.next().await.unwrap().state;
            loop {
                if state.windows.len() == 2 && windows.frame(second) != INITIAL && windows.frame(second) != AREA { break; }
                tokio::select! {
                    update = owners.publications.next() => state = update.unwrap().state,
                    _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
            }
            server.state.borrow().emit(WindowNotification::WindowRemoved(first));
            loop {
                if !state.windows.contains_key(&first) && windows.frame(second) == AREA { break; }
                tokio::select! {
                    update = owners.publications.next() => state = update.unwrap().state,
                    _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
            }
            assert!(state.windows.contains_key(&second));
            assert!(windows.exists(second));
            tokio::time::sleep(Duration::from_millis(210)).await;
            server.state.borrow().emit(WindowNotification::AppWindows(inventory(vec![observed_window(first, INITIAL)])));
            server.state.borrow().emit(WindowNotification::PostMovementGeometryObserved { app: inventory(vec![observed_window(first, PixelRect::new(500, 500, 100, 100))]) });
            server.state.borrow().emit(WindowNotification::Title { id: second, title: Some("late inputs processed".into()) });
            loop {
                let update = owners.publications.next().await.unwrap();
                if update.state.windows[&second].metadata.title() == Some("late inputs processed") {
                    assert!(!update.state.windows.contains_key(&first));
                    break;
                }
            }
            assert_eq!(windows.frame(second), AREA);
            assert!(!server.contains_window(first));
            owners.shutdown().await;
        }).await.expect("removal and survivor placement timed out");
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn incomplete_retained_observations_and_empty_system_inventory_preserve_unrequested_windows()
{
    tokio::task::LocalSet::new()
        .run_until(async {
            let first = WindowHandle::new(41);
            let second = WindowHandle::new(42);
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
            let state = tiled_state(
                consumer.initial_state.clone(),
                &[(first, AREA), (second, INITIAL)],
            );
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            let before = [windows.frame(first), windows.frame(second)];
            for missing in [false, true] {
                let mut failed = observed_window(first, INITIAL);
                failed.valid = false;
                let requested = if missing {
                    Default::default()
                } else {
                    [(first, failed)].into()
                };
                let changes = consumer.compositor.reconcile(
                    WindowNotification::AppWindows(AppObservation::new(
                        PROCESS_ID,
                        vec![observed_window(first, INITIAL)],
                        requested,
                        [first].into(),
                        Instant::now(),
                    )),
                    Instant::now(),
                );
                assert!(
                    !changes
                        .iter()
                        .any(|change| matches!(change, WindowChange::Removed(_)))
                );
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert!(server.contains_window(first) && server.contains_window(second));
                assert_eq!([windows.frame(first), windows.frame(second)], before);
            }
            assert!(
                consumer
                    .compositor
                    .reconcile(
                        WindowNotification::AllWindows(SystemObservation {
                            terminated_pids: vec![],
                            hidden_pids: vec![],
                            apps: vec![]
                        }),
                        Instant::now()
                    )
                    .is_empty()
            );
            assert_eq!([windows.frame(first), windows.frame(second)], before);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn late_old_handle_inputs_do_not_modify_minimized_survivor_and_titles_are_discarded() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let old = WindowHandle::new(41);
            let survivor = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(old, INITIAL), (survivor, INITIAL)]);
            let (server, mut notifications) =
                native_window_server(&windows, SimulatedNativeServices::new());
            let mut consumer =
                CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(old, INITIAL), Rc::new(windows.clone()));
            consumer
                .compositor
                .notification(notifications.recv().await.unwrap(), Instant::now());
            let state = tiled_state(consumer.initial_state.clone(), &[(old, AREA)]);
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            consumer
                .compositor
                .notification(WindowNotification::WindowRemoved(old), Instant::now());
            server.acquire_window(observed_window(survivor, INITIAL), Rc::new(windows.clone()));
            while let Ok(notification) = notifications.try_recv() {
                consumer
                    .compositor
                    .notification(notification, Instant::now());
            }
            let mut state = tiled_state(consumer.initial_state.clone(), &[(survivor, AREA)]);
            state.windows.get_mut(&survivor).unwrap().minimized = true;
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            windows.minimize_externally(survivor);
            let mut minimized = observed_window(old, INITIAL);
            minimized.minimized = Some(true);
            for notification in [
                WindowNotification::Title {
                    id: old,
                    title: Some("stale title".into()),
                },
                WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![],
                    [(old, minimized)].into(),
                    [old].into(),
                    Instant::now(),
                )),
                WindowNotification::PostMovementGeometryObserved {
                    app: inventory(vec![observed_window(old, PixelRect::new(10, 20, 90, 70))]),
                },
                WindowNotification::Title {
                    id: survivor,
                    title: Some("must be discarded while minimized".into()),
                },
            ] {
                assert!(
                    consumer
                        .compositor
                        .reconcile(notification, Instant::now())
                        .is_empty()
                );
            }
            let changes = consumer
                .compositor
                .reconcile(WindowNotification::WindowRemoved(old), Instant::now());
            assert!(matches!(changes.as_slice(), [WindowChange::Removed(id)] if *id == old));
            let logical = consumer.compositor.logical.as_ref().unwrap();
            assert_eq!(logical.windows.len(), 1);
            assert!(logical.windows[&survivor].minimized);
            assert_eq!(
                logical.windows[&survivor].metadata.title(),
                Some("Document 42")
            );
            assert!(windows.minimized(survivor));
            assert_eq!(windows.frame(survivor), INITIAL);
            consumer
                .compositor
                .notification(WindowNotification::WindowRemoved(survivor), Instant::now());
            assert!(
                consumer
                    .compositor
                    .reconcile(
                        WindowNotification::Title {
                            id: survivor,
                            title: Some("too late".into())
                        },
                        Instant::now()
                    )
                    .is_empty()
            );
            assert!(!server.contains_window(survivor));
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn removal_is_not_blocked_by_focus_or_geometry_suppression_and_app_removed_removes_all_handles()
 {
    tokio::task::LocalSet::new()
        .run_until(async {
            for remove_application in [false, true] {
                let ids = [WindowHandle::new(41), WindowHandle::new(42)];
                let windows = SimulatedWindowServer::new(&[(ids[0], INITIAL), (ids[1], INITIAL)]);
                let (server, mut notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let mut consumer =
                    CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                for id in ids {
                    server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                    consumer
                        .compositor
                        .notification(notifications.recv().await.unwrap(), Instant::now());
                }
                let mut state = tiled_state(
                    consumer.initial_state.clone(),
                    &[(ids[0], AREA), (ids[1], AREA)],
                );
                state.selected_window = Some(ids[0]);
                consumer
                    .updates
                    .unbounded_send(DomeUpdate {
                        state,
                        commands: vec![],
                    })
                    .unwrap();
                consumer.compositor.clock();
                assert!(consumer.compositor.is_focus_suppressed(Instant::now()));
                assert!(consumer.compositor.controls[&ids[0]].geometry_suppressed(Instant::now()));
                let notification = if remove_application {
                    WindowNotification::AppRemoved { pid: PROCESS_ID }
                } else {
                    WindowNotification::WindowRemoved(ids[0])
                };
                let changes = consumer.compositor.reconcile(notification, Instant::now());
                let removed: std::collections::HashSet<_> = changes
                    .into_iter()
                    .filter_map(|change| match change {
                        WindowChange::Removed(id) => Some(id),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    removed,
                    if remove_application {
                        ids.into()
                    } else {
                        [ids[0]].into()
                    }
                );
                assert!(!server.contains_window(ids[0]));
                assert_eq!(server.contains_window(ids[1]), !remove_application);
                assert!(ids.iter().all(|id| windows.exists(*id)));
                consumer.stop_core().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_availability_does_not_make_hidden_workspace_visible() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let (core, handle) = configured_core("return { workspaces = { 'home', 'away' }, border_size = 0 }", vec![primary_monitor()]).await;
            let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            owners.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "home".into(), monitor: None } });
            loop { let update = owners.publications.next().await.unwrap(); if update.state.workspaces.iter().any(|workspace| workspace.id == update.state.focused_workspace && workspace.name == "home") { break; } }
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            let mut state = owners.publications.next().await.unwrap().state;
            loop {
                if state.windows.contains_key(&id) && windows.frame(id) != INITIAL { break; }
                tokio::select! { update = owners.publications.next() => state = update.unwrap().state, _ = tokio::time::sleep(Duration::from_millis(5)) => {} }
            }
            owners.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "away".into(), monitor: None } });
            loop {
                if state.workspaces.iter().any(|workspace| workspace.id == state.focused_workspace && workspace.name == "away") && windows.frame(id).x().value() == AREA.right().value() - 1 { break; }
                tokio::select! { update = owners.publications.next() => state = update.unwrap().state, _ = tokio::time::sleep(Duration::from_millis(5)) => {} }
            }
            assert!(state.windows.contains_key(&id));
            assert!(server.contains_window(id));
            assert!(!windows.minimized(id));
            owners.shutdown().await;
        }).await.expect("workspace visibility timed out");
    }).await;
}
