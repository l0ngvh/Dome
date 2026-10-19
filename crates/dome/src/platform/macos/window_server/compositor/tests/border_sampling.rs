use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{
    Dimension, DisplayMode, DomeUpdate, FractionalCoordinate, FractionalLength, ManagedWindow,
    PixelRect, WindowHandle, WorkspaceEntry,
};

use super::{
    CompositorConsumer, INITIAL, PROCESS_ID, native_window_server, observed_window, primary_monitor,
};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::window_server::{
    AppObservation, OrderedWindowSample, SampledWindow, SimulatedWindowServer, WindowNotification,
};
use crate::platform::overlay_scene::OverlayScene;

fn external_inventory(reversed: bool) -> OrderedWindowSample {
    let mut front_to_back = vec![
        SampledWindow {
            window: WindowHandle::new(901),
            frame: Dimension::new(
                FractionalCoordinate::new(-12.5),
                FractionalCoordinate::new(27.25),
                FractionalLength::new(411.75),
                FractionalLength::new(208.5),
            ),
            level: 7,
        },
        SampledWindow {
            window: WindowHandle::new(902),
            frame: Dimension::new(
                FractionalCoordinate::new(102.125),
                FractionalCoordinate::new(83.75),
                FractionalLength::new(305.5),
                FractionalLength::new(177.25),
            ),
            level: -2,
        },
    ];
    if reversed {
        front_to_back.reverse();
        front_to_back[0].level = 11;
        front_to_back[0].frame.x = FractionalCoordinate::new(140.625);
    }
    OrderedWindowSample { front_to_back }
}

#[tokio::test(flavor = "current_thread")]
async fn clock_samples_owned_border_inventory_preserving_order_levels_and_fractional_bounds() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(3), async {
                let windows = SimulatedWindowServer::new(&[]);
                let services = SimulatedNativeServices::new();
                let (server, mut notifications) = native_window_server(&windows, services.clone());
                let mut consumer = CompositorConsumer::new(server, vec![primary_monitor()]).await;
                let mut samples = Vec::new();
                for input in [
                    Some(external_inventory(false)),
                    Some(external_inventory(true)),
                    None,
                    Some(OrderedWindowSample {
                        front_to_back: vec![],
                    }),
                ] {
                    services.set_border_inventory(input);
                    consumer.compositor.clock();
                    let notification = notifications.recv().await.unwrap();
                    assert!(matches!(&notification, WindowNotification::BorderSample(_)));
                    consumer
                        .compositor
                        .notification(notification, Instant::now());
                    let DesktopShellCommand::BorderSample(sample) =
                        consumer.presentations.recv().await.unwrap()
                    else {
                        panic!("expected border sample publication");
                    };
                    samples.push(sample);
                }
                assert!(samples[0].as_ref().unwrap() == &external_inventory(false));
                assert!(samples[1].as_ref().unwrap() == &external_inventory(true));
                assert!(samples[2].is_none());
                assert!(samples[3].as_ref().unwrap().front_to_back.is_empty());
                assert!(
                    samples[0].as_ref().unwrap() == &external_inventory(false),
                    "later samples do not mutate an owned earlier sample"
                );
                consumer.stop_core().await;
            })
            .await
            .expect("border sampling timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn accepted_floating_geometry_is_published_to_native_scene_appearance() {
    tokio::task::LocalSet::new()
        .run_until(async {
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
                    trace: dome_core::core_handle::FocusTrace::new("floating_appearance", None),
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
                WorkspaceEntry::Float {
                    is_highlighted: true,
                    corner_radius: FractionalLength::ZERO,
                },
            )];
            state.windows.insert(
                id,
                ManagedWindow {
                    metadata: Box::new(observed_window(id, INITIAL).metadata),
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
            scene.replace_logical_state(state);
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            let moved = PixelRect::new(215, 175, 330, 240);
            assert_ne!(scene.native_appearance(&id).unwrap().actual_frame, moved);
            tokio::time::sleep(Duration::from_millis(210)).await;
            windows.move_externally(id, moved);
            let observation = observed_window(id, moved);
            consumer.compositor.notification(
                WindowNotification::PostMovementGeometryObserved {
                    app: AppObservation::new(
                        PROCESS_ID,
                        vec![observation.clone()],
                        [(id, observation)].into(),
                        [id].into(),
                        Instant::now(),
                    ),
                },
                Instant::now(),
            );
            while let Ok(command) = consumer.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, moved);
            assert_eq!(windows.frame(id), moved);
            consumer.stop_core().await;
        })
        .await;
}
