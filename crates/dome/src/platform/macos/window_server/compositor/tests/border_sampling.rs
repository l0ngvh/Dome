use std::rc::Rc;
use std::time::Duration;

use dome_core::{Dimension, FractionalCoordinate, FractionalLength, PixelRect, WindowHandle};
use tokio::time::Instant;

use super::{CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, ToggleTarget};
use crate::platform::macos::appkit::DesktopShellCommand;
use crate::platform::macos::overlays::scene::overlay_placements;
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

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn clock_samples_owned_border_inventory_preserving_order_levels_and_fractional_bounds() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let windows = SimulatedWindowServer::new(&[]);
            let mut harness =
                CompositorHarness::start("return {}", vec![primary_monitor()], windows).await;
            harness.deliver_notification().await;
            harness.take_presentations();
            let mut samples = Vec::new();
            for input in [
                Some(external_inventory(false)),
                Some(external_inventory(true)),
                None,
                Some(OrderedWindowSample {
                    front_to_back: vec![],
                }),
            ] {
                harness.services.set_border_inventory(input);
                harness.clock();
                harness.deliver_notification().await;
                let command = harness
                    .take_presentations()
                    .into_iter()
                    .find_map(|command| match command {
                        DesktopShellCommand::BorderSample(sample) => Some(sample),
                        _ => None,
                    })
                    .expect("border sample publication");
                samples.push(command);
            }
            assert!(samples[0].as_ref() == Some(&external_inventory(false)));
            assert!(samples[1].as_ref() == Some(&external_inventory(true)));
            assert!(samples[2].is_none());
            assert!(
                samples[3]
                    .as_ref()
                    .is_some_and(|sample| sample.front_to_back.is_empty())
            );
            assert!(
                samples[0].as_ref() == Some(&external_inventory(false)),
                "later samples do not mutate an owned earlier sample"
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn accepted_floating_geometry_is_published_to_native_scene_appearance() {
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
            harness.server.acquire_window(
                observed_window(id, INITIAL),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step().await;
            harness.core.advance(Duration::from_millis(500)).await;
            harness.notification(WindowNotification::Focus {
                id,
                minimized: false,
                trace: dome_core::core_handle::FocusTrace::new("floating_appearance", None),
            });
            harness.step().await;
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step().await;

            let mut scene = OverlayScene::new();
            scene.replace_logical_state(harness.latest.clone());
            for command in harness.take_presentations() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            let moved = PixelRect::new(215, 175, 330, 240);
            assert_ne!(scene.native_appearance(&id).unwrap().actual_frame, moved);
            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.move_externally(id, moved);
            let observation = observed_window(id, moved);
            harness.notification(WindowNotification::PostMovementGeometryObserved {
                app: AppObservation::new(
                    PROCESS_ID,
                    vec![observation.clone()],
                    [(id, observation)].into(),
                    [id].into(),
                    Instant::now(),
                ),
            });
            for command in harness.take_presentations() {
                if let DesktopShellCommand::NativePresentation(update) = command {
                    scene.update_native_appearance(update);
                }
            }
            assert_eq!(scene.native_appearance(&id).unwrap().actual_frame, moved);
            assert_eq!(harness.windows.frame(id), moved);
            let drawing = overlay_placements(&harness.latest, &scene);
            assert!(drawing.borders.iter().any(|border| border.id == id));
            harness.shutdown().await;
        })
        .await;
}
