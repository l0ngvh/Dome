use crate::platform::macos::window_server::AttributeOutcome;
use std::rc::Rc;

use dome_core::WindowHandle;

use super::{
    AREA, CompositorHarness, INITIAL, PROCESS_ID, native_window_server, observed_window,
    primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::SimulatedNativeServices;
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{
    AppObservation, NativeFullscreenObservation, SimulatedWindowServer, SystemObservation,
    WindowNotification,
};

async fn admit(harness: &mut CompositorHarness, id: WindowHandle) {
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    acquire_observed_window(
        &harness.server,
        observed_window(id, harness.windows.frame(id)),
        Rc::new(harness.windows.clone()),
    );
    harness.deliver_notifications();
    harness.step();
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
    acquire_observed_window(&server, observation, Rc::new(windows.clone()));
    assert!(!server.contains_window(id));
    assert!(notifications.try_recv().is_err());
    assert_eq!(windows.frame(id), INITIAL);
}

#[tokio::test(flavor = "current_thread")]
async fn early_tracking_keeps_non_root_and_non_settable_windows_unmanaged_by_default() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for trait_name in ["root", "position", "size", "main"] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1 }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;
                let mut observation = observed_window(id, INITIAL);
                match trait_name {
                    "root" => observation.is_root = Some(false),
                    "position" => observation.position_settable = Some(false),
                    "size" => observation.size_settable = Some(false),
                    "main" => observation.main_settable = Some(false),
                    _ => unreachable!(),
                }
                harness
                    .server
                    .state
                    .borrow_mut()
                    .apps
                    .insert(PROCESS_ID, true);
                acquire_observed_window(
                    &harness.server,
                    observation,
                    Rc::new(harness.windows.clone()),
                );
                harness.deliver_notifications();
                harness.step();
                assert!(!harness.latest.windows.contains_key(&id), "{trait_name}");
                assert!(harness.server.contains_window(id));
                assert_eq!(harness.windows.frame(id), INITIAL);
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
                    harness.now(),
                )));
                harness.step();
                assert!(harness.latest.windows.contains_key(&first));
                assert_eq!(
                    harness.latest.windows.contains_key(&second),
                    outcome == "valid",
                    "{outcome}"
                );
                assert_eq!(harness.server.contains_window(second), outcome == "valid");
                assert!(harness.windows.exists(second));
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn removal_relayouts_survivor() {
    tokio::task::LocalSet::new().run_until(async {
        let first = WindowHandle::new(41);
        let second = WindowHandle::new(42);
        let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
        let mut harness = CompositorHarness::start("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true } }", vec![primary_monitor()], windows).await;
        admit(&mut harness, first).await;
        admit(&mut harness, second).await;
        harness.notification(WindowNotification::WindowRemoved(first));
        harness.step();
        assert!(!harness.latest.windows.contains_key(&first));
        assert!(harness.latest.windows.contains_key(&second));
        assert_eq!(harness.windows.frame(second), AREA);
        assert!(!harness.server.contains_window(first));
        harness.shutdown();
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
                    harness.now(),
                )));
                harness.step();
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
            harness.step();
            assert_eq!(
                [harness.windows.frame(first), harness.windows.frame(second)],
                before
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn retained_focus_admission_reaches_core_and_selects_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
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
            harness.windows.take_submissions();
            harness.server.retain_focus(
                id,
                PROCESS_ID,
                dome_core::core_handle::FocusTrace::new(
                    "retained_focus_admission",
                    Some(PROCESS_ID as u32),
                ),
            );
            acquire_observed_window(
                &harness.server,
                observed_window(id, INITIAL),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();

            assert!(harness.latest.windows.contains_key(&id));
            assert_eq!(harness.latest.selected_window, Some(id));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn duplicate_attribute_readiness_starts_one_detected_hook() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "local runs = 0; return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) runs = runs + 1; if runs == 1 then window:tile() else window:float() end end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            let mut pending = observed_window(id, INITIAL);
            pending.role = AttributeOutcome::MessagingFailure;
            pending.metadata.role = None;
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                pending,
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();
            assert!(!harness.latest.windows.contains_key(&id));

            let ready = observed_window(id, INITIAL);
            harness.notification(WindowNotification::AttributesReady(ready.clone()));
            harness.notification(WindowNotification::AttributesReady(ready));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Tiling)
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn detected_hook_observes_reported_absent_role() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) if tostring(window.role) == '<none>' then window:float() end end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            let mut absent = observed_window(id, INITIAL);
            absent.role = AttributeOutcome::ReportedAbsent;
            absent.metadata.role = Some(dome_core::AttributeValue::Absent);
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                absent,
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();

            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Float)
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn pre_detection_role_update_does_not_start_changed_hook() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) window:tile() end, on_window_state_changed = function(window) window:float() end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            let mut pending = observed_window(id, INITIAL);
            pending.subrole = AttributeOutcome::MessagingFailure;
            pending.metadata.subrole = None;
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                pending,
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();

            let mut ready = observed_window(id, INITIAL);
            ready.role = AttributeOutcome::Value("AXGroup".into());
            ready.metadata.role = Some(dome_core::AttributeValue::Value("AXGroup".into()));
            harness.notification(WindowNotification::AllWindows(SystemObservation {
                terminated_pids: vec![],
                hidden_pids: vec![],
                apps: vec![AppObservation::new(
                    PROCESS_ID,
                    vec![ready.clone()],
                    [(id, ready)].into(),
                    [id].into(),
                    harness.now(),
                )],
            }));
            harness.deliver_notifications();
            harness.step();

            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Tiling)
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn sync_role_change_reaches_changed_hook_for_unmanaged_native_fullscreen_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "local changed_runs = 0; return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) window:unmanage() end, on_window_state_changed = function(window) if window.role == AXGroup then changed_runs = changed_runs + 1; if changed_runs == 1 then window:tile() else window:float() end end end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            let mut initial = observed_window(id, INITIAL);
            initial.role = AttributeOutcome::ReportedAbsent;
            initial.metadata.role = Some(dome_core::AttributeValue::Absent);
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                initial,
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();
            assert!(!harness.latest.windows.contains_key(&id));
            assert!(harness.server.contains_window(id));

            let now = harness.now();
            let inventory = |role, metadata_role| {
                let mut changed = observed_window(id, INITIAL);
                changed.role = role;
                changed.metadata.role = metadata_role;
                changed.native_fullscreen = Some(true);
                WindowNotification::AllWindows(SystemObservation {
                    terminated_pids: vec![],
                    hidden_pids: vec![],
                    apps: vec![AppObservation::new(
                        PROCESS_ID,
                        vec![changed.clone()],
                        [(id, changed)].into(),
                        [id].into(),
                        now,
                    )],
                })
            };
            harness.notification(inventory(AttributeOutcome::MessagingFailure, None));
            harness.step();
            assert!(!harness.latest.windows.contains_key(&id));

            let group = Some(dome_core::AttributeValue::Value("AXGroup".into()));
            harness.notification(inventory(
                AttributeOutcome::Value("AXGroup".into()),
                group.clone(),
            ));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Tiling)
            );

            harness.notification(inventory(AttributeOutcome::MessagingFailure, None));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Tiling)
            );

            harness.notification(inventory(
                AttributeOutcome::Value("AXGroup".into()),
                group,
            ));
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Tiling)
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn sync_subrole_change_reaches_changed_hook_for_unmanaged_window() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) window:unmanage() end, on_window_state_changed = function(window) if window.subrole == AXDialog then window:tile() end end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            admit(&mut harness, id).await;
            assert!(!harness.latest.windows.contains_key(&id));
            assert!(harness.server.contains_window(id));

            let mut changed = observed_window(id, INITIAL);
            changed.subrole = AttributeOutcome::Value("AXDialog".into());
            changed.metadata.subrole =
                Some(dome_core::AttributeValue::Value("AXDialog".into()));
            harness.notification(WindowNotification::AllWindows(SystemObservation {
                terminated_pids: vec![],
                hidden_pids: vec![],
                apps: vec![AppObservation::new(
                    PROCESS_ID,
                    vec![changed.clone()],
                    [(id, changed)].into(),
                    [id].into(),
                    harness.now(),
                )],
            }));
            harness.step();

            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Tiling)
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn inventory_native_fullscreen_updates_unmanaged_window_without_changing_mode() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) window:unmanage() end, on_window_state_changed = function(window) if window.is_fullscreen then window:tile() end end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            let mut initial = observed_window(id, INITIAL);
            initial.rect = None;
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                initial,
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();
            assert!(!harness.latest.windows.contains_key(&id));
            assert!(!harness.compositor.controls.contains_key(&id));

            let mut fullscreen = observed_window(id, INITIAL);
            fullscreen.rect = None;
            fullscreen.native_fullscreen = Some(true);
            harness.notification(WindowNotification::AppWindows(AppObservation::new(
                PROCESS_ID,
                vec![fullscreen.clone()],
                [(id, fullscreen)].into(),
                [id].into(),
                harness.now(),
            )));
            harness.step();
            assert!(!harness.latest.windows.contains_key(&id));
            assert!(!harness.compositor.controls.contains_key(&id));

            harness.notification(WindowNotification::Title {
                id,
                title: Some("Changed".into()),
            });
            harness.step();
            assert!(harness.latest.windows.contains_key(&id));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_fullscreen_false_without_geometry_clears_unmanaged_window_fact() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) window:unmanage() end, on_window_state_changed = function(window) if window.is_fullscreen then window:float() else window:tile() end end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            let mut initial = observed_window(id, INITIAL);
            initial.native_fullscreen = Some(true);
            harness
                .server
                .state
                .borrow_mut()
                .apps
                .insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                initial,
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();
            assert!(harness.server.contains_window(id));
            assert!(!harness.latest.windows.contains_key(&id));

            harness.notification(WindowNotification::NativeFullscreen(
                NativeFullscreenObservation::new(
                    id,
                    PROCESS_ID,
                    Some(false),
                    harness.now(),
                    None,
                    None,
                ),
            ));
            harness.step();
            assert!(harness.server.contains_window(id));
            assert!(!harness.latest.windows.contains_key(&id));

            harness.notification(WindowNotification::Title {
                id,
                title: Some("Changed".into()),
            });
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(dome_core::DisplayMode::Tiling)
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn removal_is_not_blocked_by_suppression_and_app_removed_removes_all_handles() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for remove_application in [false, true] {
                let ids = [WindowHandle::new(41), WindowHandle::new(42)];
                let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
                let source = if remove_application {
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1, on_window_detected = function(window) if window.title == 'Document 42' then window.unmanage() end end }"
                } else {
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1 }"
                };
                let mut harness = CompositorHarness::start(
                    source,
                    vec![primary_monitor()],
                    windows,
                )
                .await;
                for id in ids {
                    admit(&mut harness, id).await;
                }
                if remove_application {
                    assert!(!harness.latest.windows.contains_key(&ids[1]));
                    assert!(harness.server.contains_window(ids[1]));
                }
                harness.notification(if remove_application {
                    WindowNotification::AppRemoved { pid: PROCESS_ID }
                } else {
                    WindowNotification::WindowRemoved(ids[0])
                });
                harness.step();
                assert!(!harness.latest.windows.contains_key(&ids[0]));
                assert_eq!(
                    harness.latest.windows.contains_key(&ids[1]),
                    !remove_application
                );
                assert!(!harness.server.contains_window(ids[0]));
                assert_eq!(harness.server.contains_window(ids[1]), !remove_application);
                assert!(ids.iter().all(|id| harness.windows.exists(*id)));
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
            harness.step();
            admit(&mut harness, id).await;
            harness.handle().handle_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".into(),
                    monitor: None,
                },
            });
            harness.step();
            assert!(harness.latest.windows.contains_key(&id));
            assert!(harness.server.contains_window(id));
            assert!(!harness.windows.minimized(id));
            assert_eq!(
                harness.windows.frame(id).x().value(),
                AREA.right().value() - 1
            );
            harness.shutdown();
        })
        .await;
}
