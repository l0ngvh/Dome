use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    DisplayMode, DomeUpdate, FractionalLength, LimitObservation, LimitUpdate, Logical,
    ManagedWindow, PixelRect, PublishedState, SizeLimits, WindowHandle, WorkspaceEntry,
};
use futures::StreamExt;

use super::{
    AREA, CompositorConsumer, INITIAL, PROCESS_ID, configured_core, native_window_server,
    observed_window, primary_monitor,
};
use crate::action::{Action, ToggleTarget};
use crate::platform::macos::appkit::{MonitorObservation, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::window_server::reconcile::WindowChange;
use crate::platform::macos::window_server::{
    AppObservation, MovementObservation, NativeWindowServer, SimulatedWindowServer,
    WindowNotification,
};
use crate::platform::native_control::{MAX_PLACEMENT_ATTEMPTS, PendingPlacement, PlacementTarget};

fn window_id() -> WindowHandle {
    WindowHandle::new(41)
}
const CENTERED: PixelRect<Logical> = PixelRect::new(50, 45, 1100, 730);
const SMALLER: PixelRect<Logical> = PixelRect::new(7, 31, 1100, 730);

fn fullscreen_entry(state: &PublishedState<Logical>) -> (PixelRect<Logical>, SizeLimits<Logical>) {
    state
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.layout)
        .find_map(|(id, entry)| match entry {
            WorkspaceEntry::Fullscreen { rectangle, limits } if *id == window_id() => {
                Some((*rectangle, *limits))
            }
            _ => None,
        })
        .expect("published fullscreen entry")
}

fn settled(rectangle: PixelRect<Logical>, started: Instant) -> WindowNotification {
    let window = observed_window(window_id(), rectangle);
    WindowNotification::PostMovementGeometryObserved {
        app: AppObservation::new(
            PROCESS_ID,
            vec![window.clone()],
            [(window_id(), window)].into(),
            [window_id()].into(),
            started,
        ),
    }
}

async fn fullscreen_consumer() -> (
    CompositorConsumer,
    SimulatedWindowServer,
    PublishedState<Logical>,
) {
    let windows = SimulatedWindowServer::new(&[(window_id(), INITIAL)]);
    let (server, mut notifications) =
        native_window_server(&windows, SimulatedNativeServices::new());
    let mut consumer = CompositorConsumer::new(server.clone(), vec![primary_monitor()]).await;
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    let observation = observed_window(window_id(), INITIAL);
    server.acquire_window(observation.clone(), Rc::new(windows.clone()));
    consumer
        .compositor
        .notification(notifications.try_recv().unwrap(), Instant::now());
    consumer.compositor.update_native_focus(Some(window_id()));
    let mut state = consumer.initial_state.clone();
    let workspace = state
        .workspaces
        .iter_mut()
        .find(|workspace| workspace.id == state.focused_workspace)
        .unwrap();
    workspace.members = vec![window_id()];
    workspace.selected_window = Some(window_id());
    workspace.fullscreen = Some(window_id());
    workspace.layout = vec![(
        window_id(),
        WorkspaceEntry::Fullscreen {
            rectangle: AREA,
            limits: SizeLimits::none(),
        },
    )];
    state.windows.insert(
        window_id(),
        ManagedWindow {
            metadata: Box::new(observation.metadata),
            workspace: Some(workspace.id),
            display_mode: DisplayMode::Fullscreen,
            minimized: false,
            urgent: false,
        },
    );
    state.selected_window = Some(window_id());
    consumer
        .updates
        .unbounded_send(DomeUpdate {
            state: state.clone(),
            commands: vec![],
        })
        .unwrap();
    consumer.compositor.clock();
    assert_eq!(windows.frame(window_id()), AREA);
    (consumer, windows, state)
}

#[tokio::test(flavor = "current_thread")]
async fn unexplained_settled_result_centers_natively_without_changing_core_intent_or_limits() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows, state) = running_fullscreen("return {}").await;
            assert_eq!(fullscreen_entry(&state), (AREA, SizeLimits::none()));
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), SMALLER);
            server.state.borrow().notifications.send(settled(SMALLER, Instant::now())).unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while windows.frame(window_id()) != CENTERED {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }).await.unwrap();
            let deadline = tokio::time::sleep(Duration::from_millis(50));
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    update = owners.publications.next() => {
                        let state = update.unwrap().state;
                        assert_eq!(fullscreen_entry(&state), (AREA, SizeLimits::none()));
                        assert_eq!(state.windows[&window_id()].display_mode, DisplayMode::Fullscreen);
                    }
                    _ = &mut deadline => break,
                }
            }
            assert_eq!(windows.frame(window_id()), CENTERED);
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn centering_preserves_both_achieved_dimensions_even_when_one_exceeds_the_allocation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, _) = fullscreen_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            let observed = PixelRect::new(7, 31, 1100, 810);
            windows.move_externally(window_id(), observed);
            consumer
                .compositor
                .notification(settled(observed, Instant::now()), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(
                windows.frame(window_id()),
                PixelRect::new(50, 20, 1100, 810)
            );
            assert_eq!(
                fullscreen_entry(consumer.compositor.logical.as_ref().unwrap()).0,
                AREA
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unchanged_publications_preserve_local_target_and_retry_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for maximum_width in [None, Some(FractionalLength::new(1300.0))] {
                let (mut consumer, windows, mut state) = fullscreen_consumer().await;
                if let Some(maximum_width) = maximum_width {
                    let workspace = state
                        .workspaces
                        .iter_mut()
                        .find(|workspace| workspace.members.contains(&window_id()))
                        .unwrap();
                    workspace.layout = vec![(
                        window_id(),
                        WorkspaceEntry::Fullscreen {
                            rectangle: AREA,
                            limits: SizeLimits {
                                max_width: Some(maximum_width),
                                ..SizeLimits::none()
                            },
                        },
                    )];
                    consumer
                        .updates
                        .unbounded_send(DomeUpdate {
                            state: state.clone(),
                            commands: vec![],
                        })
                        .unwrap();
                    consumer.compositor.clock();
                }
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.move_externally(window_id(), SMALLER);
                consumer
                    .compositor
                    .notification(settled(SMALLER, Instant::now()), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(window_id()), CENTERED);
                let attempts = consumer.compositor.controls[&window_id()].placement_attempts;
                for _ in 0..3 {
                    consumer
                        .updates
                        .unbounded_send(DomeUpdate {
                            state: state.clone(),
                            commands: vec![],
                        })
                        .unwrap();
                    consumer.compositor.clock();
                    assert_eq!(windows.frame(window_id()), CENTERED);
                    assert_eq!(
                        consumer.compositor.controls[&window_id()].placement_attempts,
                        attempts
                    );
                    assert_eq!(
                        consumer.compositor.controls[&window_id()].pending_placement,
                        None
                    );
                }
                consumer.stop_core().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn published_mode_exit_then_reentry_restarts_fullscreen_sizing() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, state) = fullscreen_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), SMALLER);
            consumer
                .compositor
                .notification(settled(SMALLER, Instant::now()), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), CENTERED);
            let mut exited = state.clone();
            exited.windows.get_mut(&window_id()).unwrap().display_mode = DisplayMode::Float;
            let workspace = exited
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.members.contains(&window_id()))
                .unwrap();
            workspace.fullscreen = None;
            workspace.layout = vec![(
                window_id(),
                WorkspaceEntry::Float {
                    is_highlighted: true,
                    corner_radius: FractionalLength::ZERO,
                },
            )];
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: exited,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            assert_eq!(
                consumer.compositor.logical.as_ref().unwrap().windows[&window_id()].display_mode,
                DisplayMode::Float
            );
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            assert_eq!(windows.frame(window_id()), AREA);
            assert_eq!(
                consumer.compositor.controls[&window_id()].placement_attempts,
                1
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn changed_allocation_restarts_sizing_when_ordinary_limits_keep_the_fitted_rectangle_equal() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state) = fullscreen_consumer().await;
            let limits = SizeLimits {
                max_width: Some(FractionalLength::new(1100.0)),
                max_height: Some(FractionalLength::new(730.0)),
                ..SizeLimits::none()
            };
            let workspace = state
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.members.contains(&window_id()))
                .unwrap();
            workspace.layout = vec![(
                window_id(),
                WorkspaceEntry::Fullscreen {
                    rectangle: CENTERED,
                    limits,
                },
            )];
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state: state.clone(),
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            tokio::time::sleep(Duration::from_millis(210)).await;
            let observed = PixelRect::new(57, 56, 1000, 680);
            windows.move_externally(window_id(), observed);
            consumer
                .compositor
                .notification(settled(observed, Instant::now()), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(
                windows.frame(window_id()),
                PixelRect::new(100, 70, 1000, 680)
            );
            state.monitors[0].work_area = PixelRect::new(10, 30, 1180, 760);
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            assert_eq!(
                fullscreen_entry(consumer.compositor.logical.as_ref().unwrap()),
                (CENTERED, limits)
            );
            assert_eq!(windows.frame(window_id()), CENTERED);
            assert_eq!(
                consumer.compositor.controls[&window_id()].placement_attempts,
                1
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn already_centered_smaller_result_needs_no_native_write() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, _) = fullscreen_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), CENTERED);
            consumer
                .compositor
                .notification(settled(CENTERED, Instant::now()), Instant::now());
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                None
            );
            assert_eq!(
                consumer.compositor.controls[&window_id()]
                    .placement_target
                    .unwrap()
                    .rectangle(),
                CENTERED
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), CENTERED);
            assert_eq!(
                consumer.compositor.controls[&window_id()].placement_attempts,
                1
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppressed_and_predeadline_reads_cannot_select_a_fallback() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, _) = fullscreen_consumer().await;
            let started = Instant::now();
            windows.move_externally(window_id(), SMALLER);
            consumer
                .compositor
                .notification(settled(SMALLER, started), Instant::now());
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                None
            );
            assert_eq!(
                consumer.compositor.controls[&window_id()]
                    .placement_target
                    .unwrap()
                    .rectangle(),
                AREA
            );
            tokio::time::sleep(Duration::from_millis(210)).await;
            consumer
                .compositor
                .notification(settled(SMALLER, started), Instant::now());
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                None
            );
            assert_eq!(
                consumer.compositor.controls[&window_id()]
                    .placement_target
                    .unwrap()
                    .rectangle(),
                AREA
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), SMALLER);
            consumer
                .compositor
                .notification(settled(SMALLER, Instant::now()), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), CENTERED);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn old_smaller_observation_cannot_replace_a_pending_new_destination() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, mut state) = fullscreen_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), SMALLER);
            consumer
                .compositor
                .notification(settled(SMALLER, Instant::now()), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            tokio::time::sleep(Duration::from_millis(210)).await;
            consumer.compositor.notification(
                WindowNotification::MovementStarted { pid: PROCESS_ID },
                Instant::now(),
            );
            let destination = PixelRect::new(50, 20, 1100, 780);
            state
                .workspaces
                .iter_mut()
                .find(|workspace| workspace.members.contains(&window_id()))
                .unwrap()
                .layout = vec![(
                window_id(),
                WorkspaceEntry::Fullscreen {
                    rectangle: destination,
                    limits: SizeLimits {
                        max_width: Some(FractionalLength::new(1100.0)),
                        ..SizeLimits::none()
                    },
                },
            )];
            consumer
                .updates
                .unbounded_send(DomeUpdate {
                    state,
                    commands: vec![],
                })
                .unwrap();
            consumer.compositor.clock();
            assert_eq!(windows.frame(window_id()), CENTERED);
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                Some(PendingPlacement::Destination)
            );
            consumer.compositor.notification(
                WindowNotification::MovementStopped { pid: PROCESS_ID },
                Instant::now(),
            );
            consumer
                .compositor
                .notification(settled(SMALLER, Instant::now()), Instant::now());
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                Some(PendingPlacement::Destination)
            );
            assert_eq!(
                consumer.compositor.controls[&window_id()].placement_target,
                Some(PlacementTarget::Visible {
                    rectangle: destination,
                    mode: DisplayMode::Fullscreen
                })
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), destination);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn movement_blocked_observation_does_not_center() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, _) = fullscreen_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            consumer.compositor.notification(
                WindowNotification::MovementStarted { pid: PROCESS_ID },
                Instant::now(),
            );
            let smaller = PixelRect::new(0, 20, 1100, 730);
            windows.move_externally(window_id(), smaller);
            let changes = consumer
                .compositor
                .reconcile(settled(smaller, Instant::now()), Instant::now());
            assert!(
                !changes
                    .iter()
                    .any(|change| matches!(change, WindowChange::Constraint { .. }))
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), smaller);
            assert_eq!(
                consumer.compositor.controls[&window_id()].placement_target,
                Some(PlacementTarget::Visible {
                    rectangle: AREA,
                    mode: DisplayMode::Fullscreen
                })
            );
            assert_eq!(
                fullscreen_entry(consumer.compositor.logical.as_ref().unwrap()),
                (AREA, SizeLimits::none())
            );
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn duplicate_unexplained_result_uses_local_centering_correction() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, _) = fullscreen_consumer().await;
            for observed in [
                SMALLER,
                PixelRect::new(60, 55, 1100, 730),
                PixelRect::new(61, 58, 1080, 710),
            ] {
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.move_externally(window_id(), observed);
                consumer
                    .compositor
                    .notification(settled(observed, Instant::now()), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(window_id()), CENTERED);
                assert_eq!(
                    fullscreen_entry(consumer.compositor.logical.as_ref().unwrap()).0,
                    AREA
                );
            }
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn exhaustion_preserves_fullscreen_mode_and_allocation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, _) = fullscreen_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), SMALLER);
            consumer
                .compositor
                .notification(settled(SMALLER, Instant::now()), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), CENTERED);
            assert_eq!(
                consumer.compositor.controls[&window_id()].placement_attempts,
                2
            );
            let off_center = PixelRect::new(60, 55, 1100, 730);
            for attempts in 3..=MAX_PLACEMENT_ATTEMPTS {
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.move_externally(window_id(), off_center);
                consumer
                    .compositor
                    .notification(settled(off_center, Instant::now()), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(window_id()), CENTERED);
                assert_eq!(
                    consumer.compositor.controls[&window_id()].placement_attempts,
                    attempts
                );
            }
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), off_center);
            consumer
                .compositor
                .notification(settled(off_center, Instant::now()), Instant::now());
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                None
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), off_center);
            assert_eq!(
                consumer.compositor.controls[&window_id()]
                    .placement_target
                    .unwrap()
                    .rectangle(),
                CENTERED
            );
            assert_eq!(
                fullscreen_entry(consumer.compositor.logical.as_ref().unwrap()),
                (AREA, SizeLimits::none())
            );
            assert_eq!(
                consumer.compositor.logical.as_ref().unwrap().windows[&window_id()].display_mode,
                DisplayMode::Fullscreen
            );
            consumer.stop_core().await;
        })
        .await;
}

async fn running_fullscreen(
    source: &str,
) -> (
    CoreCompositor,
    Rc<NativeWindowServer>,
    SimulatedWindowServer,
    PublishedState<Logical>,
) {
    let windows = SimulatedWindowServer::new(&[(window_id(), INITIAL)]);
    let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
    let source = format!(
        "local config = (function() {source} end)()\nconfig.border_size = 0\nconfig.minimum_width = 1\nconfig.minimum_height = 1\nconfig.partition_tree = {{ automatic_tiling = true, tab_bar_height = 1 }}\nreturn config"
    );
    let (core, handle) = configured_core(&source, vec![primary_monitor()]).await;
    let mut owners = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    server.acquire_window(
        observed_window(window_id(), INITIAL),
        Rc::new(windows.clone()),
    );
    let mut latest = None;
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let update = owners.publications.next().await.unwrap();
            let admitted = update.state.windows.contains_key(&window_id());
            latest = Some(update.state);
            if admitted {
                break;
            }
        }
        let rectangle = latest
            .as_ref()
            .unwrap()
            .workspaces
            .iter()
            .flat_map(|workspace| &workspace.layout)
            .find_map(|(id, entry)| match entry {
                WorkspaceEntry::Tiling { rectangle, .. } if *id == window_id() => Some(*rectangle),
                _ => None,
            })
            .expect("admitted tiled placement before fullscreen toggle");
        while windows.frame(window_id()) != rectangle {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "fullscreen admission timed out, selection={:?}, managed={:?}, frame={:?}",
            latest.as_ref().map(|state| state.selected_window),
            latest
                .as_ref()
                .map(|state| state.windows.keys().collect::<Vec<_>>()),
            windows.frame(window_id())
        )
    });
    tokio::time::sleep(Duration::from_millis(510)).await;
    server
        .state
        .borrow()
        .notifications
        .send(WindowNotification::Focus {
            id: window_id(),
            minimized: false,
            trace: dome_core::core_handle::FocusTrace::new("fullscreen_test", None),
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let update = owners.publications.next().await.unwrap();
            let selected = update.state.selected_window == Some(window_id());
            latest = Some(update.state);
            if selected {
                break;
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "fullscreen focus timed out, selection={:?}, managed={:?}, frame={:?}",
            latest.as_ref().map(|state| state.selected_window),
            latest
                .as_ref()
                .map(|state| state.windows.keys().collect::<Vec<_>>()),
            windows.frame(window_id())
        )
    });
    owners.core_handle.handle_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    let state = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let update = owners.publications.next().await.unwrap();
            if update
                .state
                .windows
                .get(&window_id())
                .is_some_and(|window| window.display_mode == DisplayMode::Fullscreen)
            {
                break update.state;
            }
        }
    })
    .await
    .unwrap();
    let rectangle = fullscreen_entry(&state).0;
    tokio::time::timeout(Duration::from_secs(3), async {
        while windows.frame(window_id()) != rectangle {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    (owners, server, windows, state)
}

fn display_read(area: PixelRect<Logical>) -> MonitorObservation {
    MonitorObservation {
        display_id: 10,
        name: "Primary".into(),
        x: f64::from(area.x().value()),
        y: 0.0,
        width: f64::from(area.width().value()),
        height: 800.0,
        top_inset: f64::from(area.y().value()),
        bottom_inset: 800.0 - f64::from(area.bottom().value()),
        is_primary: true,
        backing_scale: 2.0,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn fallback_centers_in_the_published_work_area_with_reserved_margins() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (owners, server, windows, state) = running_fullscreen(
                "return { reserved_area = function() return { top = 100, bottom = 50 } end }",
            )
            .await;
            assert_eq!(
                fullscreen_entry(&state).0,
                PixelRect::new(0, 120, 1200, 630)
            );
            tokio::time::sleep(Duration::from_millis(210)).await;
            let smaller = PixelRect::new(7, 131, 1100, 580);
            windows.move_externally(window_id(), smaller);
            server
                .state
                .borrow()
                .notifications
                .send(settled(smaller, Instant::now()))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while windows.frame(window_id()) != PixelRect::new(50, 145, 1100, 580) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn eligible_aligned_smaller_observation_reports_ordinary_limits_before_core_fits() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, _) = fullscreen_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            let smaller = PixelRect::new(0, 20, 1100, 730);
            windows.move_externally(window_id(), smaller);
            let immediate = consumer.compositor.reconcile(
                WindowNotification::ImmediateMovementObserved(MovementObservation {
                    id: window_id(),
                    pid: PROCESS_ID,
                    rect: Some(smaller),
                    minimized: Some(false),
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: Instant::now(),
                }),
                Instant::now(),
            );
            assert!(
                !immediate
                    .iter()
                    .any(|change| matches!(change, WindowChange::Constraint { .. }))
            );
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                None
            );
            assert_eq!(
                consumer.compositor.controls[&window_id()]
                    .placement_target
                    .unwrap()
                    .rectangle(),
                AREA
            );
            let settled_changes = consumer
                .compositor
                .reconcile(settled(smaller, Instant::now()), Instant::now());
            assert!(settled_changes.iter().any(|change| matches!(change,
                WindowChange::Constraint { window_id: id, constraint }
                    if *id == window_id()
                    && constraint.max_width == LimitUpdate::Set(FractionalLength::new(1100.0))
                    && constraint.max_height == LimitUpdate::Set(FractionalLength::new(730.0))
            )));
            assert_eq!(
                consumer.compositor.controls[&window_id()].pending_placement,
                None,
                "limit evidence does not compete with Core fitting"
            );
            assert_eq!(
                consumer.compositor.controls[&window_id()]
                    .placement_target
                    .unwrap()
                    .rectangle(),
                AREA
            );
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(window_id()), smaller);
            consumer.stop_core().await;
            for route in ["timed settlement", "untimed settlement", "inventory"] {
                let (mut owners, server, windows, _) = running_fullscreen("return {}").await;
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.move_externally(window_id(), smaller);
                let observation = observed_window(window_id(), smaller);
                let now = Instant::now();
                let app = AppObservation::new(
                    PROCESS_ID,
                    vec![observation.clone()],
                    [(window_id(), observation)].into(),
                    [window_id()].into(),
                    now,
                );
                let notification = match route {
                    "inventory" => WindowNotification::AppWindows(app),
                    _ => WindowNotification::PostMovementGeometryObserved { app },
                };
                server
                    .state
                    .borrow()
                    .notifications
                    .send(notification)
                    .unwrap();
                let fitted = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        let entry = fullscreen_entry(&update.state);
                        if entry.1.max_width == Some(FractionalLength::new(1100.0))
                            && entry.1.max_height == Some(FractionalLength::new(730.0))
                        {
                            break entry;
                        }
                    }
                })
                .await
                .expect(route);
                assert_eq!(fitted.0, CENTERED, "{route}");
                tokio::time::timeout(Duration::from_secs(3), async {
                    while windows.frame(window_id()) != CENTERED {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect(route);
                let title = format!("After {route}");
                owners
                    .core_handle
                    .set_window_title(window_id(), title.clone());
                let later = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if update.state.windows[&window_id()].metadata.title()
                            == Some(title.as_str())
                        {
                            break update.state;
                        }
                    }
                })
                .await
                .unwrap();
                assert_eq!(fullscreen_entry(&later), fitted, "{route}");
                owners.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn identical_reserved_margins_do_not_restore_the_full_resize_request() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows, _) = running_fullscreen(
                "return { reserved_area = function() return { top = 0, bottom = 0 } end }",
            )
            .await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), SMALLER);
            server
                .state
                .borrow()
                .notifications
                .send(settled(SMALLER, Instant::now()))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while windows.frame(window_id()) != CENTERED {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            owners
                .display_reads
                .send(Ok(vec![display_read(AREA)]))
                .unwrap();
            let mut refreshed = display_read(AREA);
            refreshed.name = "Primary refreshed".into();
            owners.display_reads.send(Ok(vec![refreshed])).unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let update = owners.publications.next().await.unwrap();
                    if update.state.monitors[0].device_name == "Primary refreshed"
                        && update.state.monitors[0].work_area == AREA
                        && fullscreen_entry(&update.state).0 == AREA
                    {
                        break;
                    }
                }
            })
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(windows.frame(window_id()), CENTERED);
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn changed_monitor_allocation_restarts_sizing() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows, _) = running_fullscreen("return {}").await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), SMALLER);
            server
                .state
                .borrow()
                .notifications
                .send(settled(SMALLER, Instant::now()))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while windows.frame(window_id()) != CENTERED {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            let changed = PixelRect::new(20, 20, 1180, 780);
            owners
                .display_reads
                .send(Ok(vec![display_read(changed)]))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let update = owners.publications.next().await.unwrap();
                    if fullscreen_entry(&update.state).0 == changed {
                        break;
                    }
                }
                while windows.frame(window_id()) != changed {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn repeated_identical_ordinary_limits_preserve_local_center_and_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows, _) = running_fullscreen("return {}").await;
            let constraint = LimitObservation {
                max_width: LimitUpdate::Set(FractionalLength::new(1300.0)),
                ..Default::default()
            };
            owners
                .core_handle
                .set_window_constraint(window_id(), constraint);
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let update = owners.publications.next().await.unwrap();
                    if fullscreen_entry(&update.state).1.max_width
                        == Some(FractionalLength::new(1300.0))
                    {
                        break;
                    }
                }
            })
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(250)).await;
            windows.move_externally(window_id(), SMALLER);
            server
                .state
                .borrow()
                .notifications
                .send(settled(SMALLER, Instant::now()))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while windows.frame(window_id()) != CENTERED {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            for iteration in 0..3 {
                owners
                    .core_handle
                    .set_window_constraint(window_id(), constraint);
                let title = format!("Constraint publication {iteration}");
                owners
                    .core_handle
                    .set_window_title(window_id(), title.clone());
                let state = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        let update = owners.publications.next().await.unwrap();
                        if update.state.windows[&window_id()].metadata.title()
                            == Some(title.as_str())
                        {
                            break update.state;
                        }
                    }
                })
                .await
                .unwrap();
                assert_eq!(
                    fullscreen_entry(&state).1.max_width,
                    Some(FractionalLength::new(1300.0))
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
                assert_eq!(windows.frame(window_id()), CENTERED);
            }
            owners.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn effective_constraint_change_restarts_sizing_even_when_core_rectangle_is_unchanged() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut owners, server, windows, _) = running_fullscreen("return {}").await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(window_id(), SMALLER);
            server
                .state
                .borrow()
                .notifications
                .send(settled(SMALLER, Instant::now()))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while windows.frame(window_id()) != CENTERED {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            owners.core_handle.set_window_constraint(
                window_id(),
                LimitObservation {
                    max_width: LimitUpdate::Set(FractionalLength::new(1300.0)),
                    ..Default::default()
                },
            );
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let update = owners.publications.next().await.unwrap();
                    if fullscreen_entry(&update.state).1.max_width
                        == Some(FractionalLength::new(1300.0))
                    {
                        assert_eq!(fullscreen_entry(&update.state).0, AREA);
                        break;
                    }
                }
                while windows.frame(window_id()) != AREA {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(210)).await;
            let smaller = PixelRect::new(7, 31, 1120, 740);
            windows.move_externally(window_id(), smaller);
            server
                .state
                .borrow()
                .notifications
                .send(settled(smaller, Instant::now()))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                while windows.frame(window_id()) != PixelRect::new(40, 40, 1120, 740) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            owners.shutdown().await;
        })
        .await;
}
