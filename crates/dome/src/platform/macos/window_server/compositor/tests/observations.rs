use std::rc::Rc;

use dome_core::WindowHandle;
use tokio::time::Instant;

use super::{
    AREA, CompositorHarness, INITIAL, PROCESS_ID, native_window_server, observed_window,
    primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::SimulatedNativeServices;
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, SystemObservation, WindowNotification,
};

async fn admit(harness: &mut CompositorHarness, id: WindowHandle) {
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    harness.server.acquire_window(
        observed_window(id, harness.windows.frame(id)),
        Rc::new(harness.windows.clone()),
    );
    harness.deliver_notifications();
    harness.step().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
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

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_access_precedes_manageability_and_later_discovery_is_reconsidered() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for rejected in [
                "title",
                "role",
                "subrole",
                "root",
                "position",
                "size",
                "main",
                "minimized",
            ] {
                let id = WindowHandle::new(41);
                let other = WindowHandle::new(42);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL), (other, INITIAL)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;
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
                harness
                    .server
                    .state
                    .borrow_mut()
                    .apps
                    .insert(PROCESS_ID, true);
                harness
                    .server
                    .acquire_window(observation, Rc::new(harness.windows.clone()));
                harness.deliver_notifications();
                harness.step().await;
                assert!(!harness.latest.windows.contains_key(&id), "{rejected}");
                admit(&mut harness, other).await;
                assert!(harness.latest.windows.contains_key(&other));
                assert_eq!(harness.windows.frame(id), INITIAL);
                harness.server.acquire_window(
                    observed_window(id, INITIAL),
                    Rc::new(harness.windows.clone()),
                );
                harness.deliver_notifications();
                harness.step().await;
                assert!(harness.latest.windows.contains_key(&id), "{rejected}");
                assert_ne!(harness.windows.frame(id), INITIAL);
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn list_omission_retains_valid_requested_window_and_propagates_invalid_or_missing_removal() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for outcome in ["valid", "invalid", "missing"] {
                let first = WindowHandle::new(41);
                let second = WindowHandle::new(42);
                let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;
                admit(&mut harness, first).await;
                admit(&mut harness, second).await;
                let listed = observed_window(first, harness.windows.frame(first));
                let mut requested = std::collections::HashMap::from([(first, listed.clone())]);
                if outcome != "missing" {
                    let mut individual = observed_window(second, harness.windows.frame(second));
                    individual.valid = outcome == "valid";
                    requested.insert(second, individual);
                }
                harness.notification(WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![listed],
                    requested,
                    [first, second].into(),
                    Instant::now(),
                )));
                harness.step().await;
                assert!(harness.latest.windows.contains_key(&first));
                assert_eq!(
                    harness.latest.windows.contains_key(&second),
                    outcome == "valid",
                    "{outcome}"
                );
                assert_eq!(harness.server.contains_window(second), outcome == "valid");
                assert!(harness.windows.exists(second));
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn removal_relayouts_survivor() {
    tokio::task::LocalSet::new().run_until(async {
        let first = WindowHandle::new(41);
        let second = WindowHandle::new(42);
        let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
        let mut harness = CompositorHarness::start("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true } }", vec![primary_monitor()], windows).await;
        admit(&mut harness, first).await;
        admit(&mut harness, second).await;
        harness.notification(WindowNotification::WindowRemoved(first));
        harness.step().await;
        assert!(!harness.latest.windows.contains_key(&first));
        assert!(harness.latest.windows.contains_key(&second));
        assert_eq!(harness.windows.frame(second), AREA);
        assert!(!harness.server.contains_window(first));
        harness.shutdown().await;
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn incomplete_retained_observations_and_empty_system_inventory_preserve_unrequested_windows()
{
    tokio::task::LocalSet::new()
        .run_until(async {
            let first = WindowHandle::new(41);
            let second = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            admit(&mut harness, first).await;
            admit(&mut harness, second).await;
            let before = [harness.windows.frame(first), harness.windows.frame(second)];
            for missing in [false, true] {
                let mut failed = observed_window(first, before[0]);
                failed.valid = false;
                let requested = if missing {
                    Default::default()
                } else {
                    [(first, failed)].into()
                };
                harness.notification(WindowNotification::AppWindows(AppObservation::new(
                    PROCESS_ID,
                    vec![observed_window(first, before[0])],
                    requested,
                    [first].into(),
                    Instant::now(),
                )));
                harness.step().await;
                assert!(harness.latest.windows.contains_key(&first));
                assert!(harness.latest.windows.contains_key(&second));
                assert_eq!(
                    [harness.windows.frame(first), harness.windows.frame(second)],
                    before
                );
            }
            harness.notification(WindowNotification::AllWindows(SystemObservation {
                terminated_pids: vec![],
                hidden_pids: vec![],
                apps: vec![],
            }));
            harness.step().await;
            assert_eq!(
                [harness.windows.frame(first), harness.windows.frame(second)],
                before
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn removal_is_not_blocked_by_suppression_and_app_removed_removes_all_handles() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for remove_application in [false, true] {
                let ids = [WindowHandle::new(41), WindowHandle::new(42)];
                let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;
                for id in ids {
                    admit(&mut harness, id).await;
                }
                harness.notification(if remove_application {
                    WindowNotification::AppRemoved { pid: PROCESS_ID }
                } else {
                    WindowNotification::WindowRemoved(ids[0])
                });
                harness.step().await;
                assert!(!harness.latest.windows.contains_key(&ids[0]));
                assert_eq!(
                    harness.latest.windows.contains_key(&ids[1]),
                    !remove_application
                );
                assert!(!harness.server.contains_window(ids[0]));
                assert_eq!(harness.server.contains_window(ids[1]), !remove_application);
                assert!(ids.iter().all(|id| harness.windows.exists(*id)));
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_availability_does_not_make_hidden_workspace_visible() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { workspaces = { 'home', 'away' }, border_size = 0 }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".into(),
                    monitor: None,
                },
            });
            harness.step().await;
            admit(&mut harness, id).await;
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".into(),
                    monitor: None,
                },
            });
            harness.step().await;
            assert!(harness.latest.windows.contains_key(&id));
            assert!(harness.server.contains_window(id));
            assert!(!harness.windows.minimized(id));
            assert_eq!(
                harness.windows.frame(id).x().value(),
                AREA.right().value() - 1
            );
            harness.shutdown().await;
        })
        .await;
}
