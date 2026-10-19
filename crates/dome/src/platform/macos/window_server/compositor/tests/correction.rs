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
use crate::action::{Action, ToggleTarget};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, WindowNotification, WindowObservation,
};
use crate::platform::native_control::{PendingPlacement, PlacementObservation, PlacementTarget};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

pub(super) fn inventory(window: WindowObservation) -> AppObservation {
    let id = window.id;
    AppObservation::new(
        PROCESS_ID,
        vec![window.clone()],
        [(id, window)].into(),
        [id].into(),
        Instant::now(),
    )
}

pub(super) fn settled(id: WindowHandle, rectangle: PixelRect<Logical>) -> WindowNotification {
    WindowNotification::PostMovementGeometryObserved {
        app: inventory(observed_window(id, rectangle)),
    }
}

pub(super) fn consume_presentations(
    consumer: &mut CompositorConsumer,
    scene: &mut OverlayScene<Logical>,
) {
    while let Ok(command) = consumer.presentations.try_recv() {
        if let DesktopShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
}

pub(super) async fn tiled_consumer() -> (
    CompositorConsumer,
    SimulatedWindowServer,
    WindowHandle,
    tokio::sync::mpsc::UnboundedReceiver<WindowNotification>,
) {
    tiled_consumer_on(vec![primary_monitor()]).await
}

pub(super) async fn tiled_consumer_on(
    monitors: Vec<dome_core::ReportedMonitor<Logical>>,
) -> (
    CompositorConsumer,
    SimulatedWindowServer,
    WindowHandle,
    tokio::sync::mpsc::UnboundedReceiver<WindowNotification>,
) {
    let destination = monitors[0].work_area;
    let id = WindowHandle::new(41);
    let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
    let (server, mut notifications) =
        native_window_server(&windows, SimulatedNativeServices::new());
    let mut consumer = CompositorConsumer::new(server.clone(), monitors).await;
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    let observation = observed_window(id, INITIAL);
    server.acquire_window(observation.clone(), Rc::new(windows.clone()));
    consumer
        .compositor
        .reconcile(notifications.recv().await.unwrap(), Instant::now());
    consumer.compositor.reconcile(
        WindowNotification::Focus {
            id,
            minimized: false,
            trace: dome_core::core_handle::FocusTrace::new("consumer", None),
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
            rectangle: destination,
            visible_rectangle: destination,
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
            state,
            commands: vec![],
        })
        .unwrap();
    consumer.compositor.clock();
    assert_eq!(windows.frame(id), destination);
    (consumer, windows, id, notifications)
}

#[test]
fn new_visible_destination_resets_budget() {
    let mut control = super::super::WindowControl::new(PROCESS_ID, INITIAL, FractionalLength::ZERO);
    let target = PlacementTarget::Visible {
        rectangle: AREA,
        mode: DisplayMode::Tiling,
    };
    control.set_placement_target(Some(target));
    control.record_placement_attempt(Instant::now());
    for _ in 0..5 {
        control.evaluate_correction(PlacementObservation::Visible(INITIAL), true);
        assert_eq!(
            control.pending_placement,
            Some(PendingPlacement::Correction)
        );
        control.record_placement_attempt(Instant::now());
    }
    control.evaluate_correction(PlacementObservation::Visible(INITIAL), true);
    assert_eq!(control.pending_placement, None);
    control.set_placement_target(Some(PlacementTarget::Visible {
        rectangle: PixelRect::new(20, 30, 700, 500),
        mode: DisplayMode::Tiling,
    }));
    assert_eq!(
        control.pending_placement,
        Some(PendingPlacement::Destination)
    );
    control.record_placement_attempt(Instant::now());
    control.evaluate_correction(PlacementObservation::Visible(INITIAL), true);
    assert_eq!(
        control.pending_placement,
        Some(PendingPlacement::Correction)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn matching_evidence_cancels_correction() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(id, INITIAL);
            consumer
                .compositor
                .reconcile(settled(id, INITIAL), Instant::now());
            assert_eq!(
                consumer.compositor.controls[&id].pending_placement,
                Some(PendingPlacement::Correction)
            );
            windows.move_externally(id, AREA);
            windows.take_submissions();
            consumer
                .compositor
                .reconcile(settled(id, AREA), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert!(windows.take_submissions().is_empty());
            let mut scene = OverlayScene::new();
            consume_presentations(&mut consumer, &mut scene);
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, AREA);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn submission_suppresses_immediate_observations() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            let mut scene = OverlayScene::new();
            consume_presentations(&mut consumer, &mut scene);
            let accepted = scene.native_appearance(&id).unwrap().actual_frame;
            let mismatch = PixelRect::new(10, 40, 1200, 780);
            windows.move_externally(id, mismatch);
            consumer
                .compositor
                .reconcile(settled(id, mismatch), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            consume_presentations(&mut consumer, &mut scene);
            assert_eq!(windows.frame(id), mismatch);
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, accepted);
            tokio::time::sleep(Duration::from_millis(210)).await;
            consumer
                .compositor
                .reconcile(settled(id, mismatch), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            consume_presentations(&mut consumer, &mut scene);
            assert_eq!(windows.frame(id), AREA);
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, mismatch);
            consumer.stop_core().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn accepted_ineffective_placement_consumes_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for ineffective in [4, 5] {
                let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
                windows.accept_placement(id, false);
                let mismatch = PixelRect::new(10, 40, 1200, 780);
                windows.move_externally(id, mismatch);
                for _ in 0..ineffective {
                    tokio::time::sleep(Duration::from_millis(210)).await;
                    consumer
                        .compositor
                        .reconcile(settled(id, mismatch), Instant::now());
                    consumer.compositor.submit_eligible_geometry(Instant::now());
                    assert_eq!(windows.frame(id), mismatch);
                }
                windows.accept_placement(id, true);
                tokio::time::sleep(Duration::from_millis(210)).await;
                consumer
                    .compositor
                    .reconcile(settled(id, mismatch), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(
                    windows.frame(id),
                    if ineffective == 4 { AREA } else { mismatch }
                );
                consumer.stop_core().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn rejected_placement_remains_retryable() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut consumer, windows, id, _notifications) = tiled_consumer().await;
            windows.accept_commands(id, false);
            let mismatch = PixelRect::new(10, 40, 1200, 780);
            windows.move_externally(id, mismatch);
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_millis(210)).await;
                consumer
                    .compositor
                    .reconcile(settled(id, mismatch), Instant::now());
                consumer.compositor.submit_eligible_geometry(Instant::now());
                assert_eq!(windows.frame(id), mismatch);
            }
            windows.accept_commands(id, true);
            consumer
                .compositor
                .reconcile(settled(id, mismatch), Instant::now());
            consumer.compositor.submit_eligible_geometry(Instant::now());
            assert_eq!(windows.frame(id), AREA);
            consumer.stop_core().await;
        })
        .await;
}

async fn receive_output(coordination: &mut CoreCompositor, scene: &mut OverlayScene<Logical>) {
    tokio::select! {
        update = coordination.publications.next() => scene.replace_logical_state(update.unwrap().state),
        command = coordination.presentations.recv() => {
            if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
        }
        _ = tokio::time::sleep(Duration::from_millis(5)) => {}
    }
}

fn allocation(state: &PublishedState<Logical>, id: WindowHandle) -> Option<PixelRect<Logical>> {
    state
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.layout)
        .find_map(|(window, entry)| match entry {
            WorkspaceEntry::Tiling { rectangle, .. } if *window == id => Some(*rectangle),
            _ => None,
        })
}

#[tokio::test(flavor = "current_thread")]
async fn exhaustion_preserves_mode_and_allocation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(8), async {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
                let mut coordination =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                let mut scene = OverlayScene::new();
                let destination = loop {
                    receive_output(&mut coordination, &mut scene).await;
                    if let Some(rectangle) = scene.logical().and_then(|state| allocation(state, id))
                        && windows.frame(id) == rectangle
                    {
                        break rectangle;
                    }
                };
                let mismatch = PixelRect::new(
                    destination.x().value() + 10,
                    destination.y().value() + 10,
                    destination.width().value(),
                    destination.height().value(),
                );
                for _ in 0..5 {
                    tokio::time::sleep(Duration::from_millis(210)).await;
                    windows.move_externally(id, mismatch);
                    server
                        .state
                        .borrow()
                        .notifications
                        .send(settled(id, mismatch))
                        .unwrap();
                    while windows.frame(id) != destination {
                        receive_output(&mut coordination, &mut scene).await;
                    }
                }
                tokio::time::sleep(Duration::from_millis(210)).await;
                windows.move_externally(id, mismatch);
                server
                    .state
                    .borrow()
                    .notifications
                    .send(settled(id, mismatch))
                    .unwrap();
                let deadline = tokio::time::Instant::now() + Duration::from_millis(250);
                while tokio::time::Instant::now() < deadline {
                    receive_output(&mut coordination, &mut scene).await;
                }
                assert_eq!(windows.frame(id), mismatch);
                assert_eq!(allocation(scene.logical().unwrap(), id), Some(destination));
                assert_eq!(
                    scene.logical().unwrap().windows[&id].display_mode,
                    DisplayMode::Tiling
                );
                assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, mismatch);
                coordination.shutdown().await;
            })
            .await
            .expect("correction coordination timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn float_does_not_correct_visible_geometry() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut scene = OverlayScene::new();
            let mut phase = "initial tiled placement";
            let mut placed = false;
            let result = tokio::time::timeout(Duration::from_secs(8), async {
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
                let mut coordination =
                    CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                while !scene
                    .logical()
                    .is_some_and(|state| allocation(state, id) == Some(windows.frame(id)))
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                phase = "Core selection after explicit focus input";
                coordination.core_handle.set_focus(id);
                while scene
                    .logical()
                    .is_none_or(|state| state.selected_window != Some(id))
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                server
                    .state
                    .borrow()
                    .notifications
                    .send(WindowNotification::Focus {
                        id,
                        minimized: false,
                        trace: dome_core::core_handle::FocusTrace::new("float", None),
                    })
                    .unwrap();
                windows.take_submissions();
                coordination.core_handle.handle_action(Action::Toggle {
                    target: ToggleTarget::Float,
                });
                phase = "Float placement and focused native presentation";
                while !placed
                    || !scene
                        .logical()
                        .is_some_and(|state| state.windows[&id].display_mode == DisplayMode::Float)
                    || !scene.native_appearance(&id).is_some_and(|appearance| {
                        appearance.native_focused
                            && appearance.representation == NativeRepresentation::RealWindow
                    })
                {
                    receive_output(&mut coordination, &mut scene).await;
                    placed |= windows
                        .take_submissions()
                        .iter()
                        .any(|(window, operation)| *window == id && *operation == "set_frame");
                }
                for rectangle in [
                    PixelRect::new(150, 180, 340, 250),
                    PixelRect::new(210, 230, 380, 270),
                ] {
                    phase = "external Float movement presentation";
                    tokio::time::sleep(Duration::from_millis(210)).await;
                    windows.move_externally(id, rectangle);
                    server
                        .state
                        .borrow()
                        .notifications
                        .send(settled(id, rectangle))
                        .unwrap();
                    while scene.native_appearance(&id).unwrap().actual_frame != rectangle {
                        receive_output(&mut coordination, &mut scene).await;
                    }
                    let deadline = tokio::time::Instant::now() + Duration::from_millis(50);
                    while tokio::time::Instant::now() < deadline {
                        receive_output(&mut coordination, &mut scene).await;
                    }
                    assert_eq!(windows.frame(id), rectangle);
                    let appearance = scene.native_appearance(&id).unwrap();
                    assert!(appearance.native_focused);
                    assert_eq!(appearance.representation, NativeRepresentation::RealWindow);
                    assert!(
                        !windows
                            .take_submissions()
                            .iter()
                            .any(|(window, operation)| *window == id && *operation == "set_frame")
                    );
                }
                phase = "shutdown";
                coordination.shutdown().await;
            })
            .await;
            assert!(
                result.is_ok(),
                "Float coordination timed out during {phase}. Selected window {:?}, mode {:?}, allocation {:?}, native appearance {:?}, frame {:?}, Float placement observed {placed}",
                scene.logical().and_then(|state| state.selected_window),
                scene
                    .logical()
                    .and_then(|state| state.windows.get(&id).map(|window| window.display_mode)),
                scene.logical().and_then(|state| allocation(state, id)),
                scene.native_appearance(&id),
                windows.frame(id),
            );
        })
        .await;
}
