use std::rc::Rc;
use std::time::Duration;

use dome_core::{Logical, WindowHandle};

use super::{CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::platform::macos::appkit::DesktopShellCommand;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::{SimulatedWindowServer, WindowNotification};
use crate::platform::overlay_scene::OverlayScene;

fn first_window() -> WindowHandle {
    WindowHandle::new(41)
}

fn second_window() -> WindowHandle {
    WindowHandle::new(42)
}

fn focus(id: WindowHandle, minimized: bool) -> WindowNotification {
    WindowNotification::Focus {
        id,
        minimized,
        trace: dome_core::core_handle::FocusTrace::new("focus_consumer", None),
    }
}

fn project(harness: &mut CompositorHarness, scene: &mut OverlayScene<Logical>) {
    scene.replace_logical_state(harness.latest.clone());
    for command in harness.take_presentations() {
        if let DesktopShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
}

async fn selected_second() -> (CompositorHarness, OverlayScene<Logical>) {
    let windows =
        SimulatedWindowServer::new(&[(first_window(), INITIAL), (second_window(), INITIAL)]);
    let mut harness = CompositorHarness::start("return {}", vec![primary_monitor()], windows).await;
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    for id in [first_window(), second_window()] {
        harness.server.acquire_window(
            observed_window(id, INITIAL),
            Rc::new(harness.windows.clone()),
        );
    }
    harness.deliver_notifications();
    harness.step().await;

    harness.handle().set_focus(first_window());
    harness.step().await;
    harness.windows.take_submissions();
    harness.handle().set_focus(second_window());
    harness.step().await;
    assert!(
        harness
            .windows
            .take_submissions()
            .iter()
            .any(|(id, operation)| *id == second_window() && *operation == "focus")
    );
    assert_eq!(harness.latest.selected_window, Some(second_window()));

    let mut scene = OverlayScene::new();
    project(&mut harness, &mut scene);
    (harness, scene)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn focus_during_suppression_updates_native_focus_but_not_core() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, mut scene) = selected_second().await;
            harness.notification(focus(first_window(), false));
            project(&mut harness, &mut scene);
            assert!(
                scene
                    .native_appearance(&first_window())
                    .is_some_and(|appearance| appearance.native_focused)
            );
            harness.step().await;
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(second_window()));
            assert!(
                scene
                    .native_appearance(&first_window())
                    .unwrap()
                    .native_focused
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn focus_after_suppression_expires_reaches_core() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, mut scene) = selected_second().await;
            harness.core.advance(Duration::from_millis(550)).await;
            harness.notification(focus(first_window(), false));
            harness.step().await;
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(first_window()));
            assert!(
                scene
                    .native_appearance(&first_window())
                    .is_some_and(|appearance| appearance.native_focused)
            );
            assert!(
                overlay_placements(&harness.latest, &scene)
                    .borders
                    .iter()
                    .any(|border| border.id == first_window() && border.is_highlighted)
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn minimized_focus_not_forwarded_or_tracked() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, mut scene) = selected_second().await;
            harness.core.advance(Duration::from_millis(550)).await;
            harness.notification(focus(second_window(), false));
            project(&mut harness, &mut scene);
            assert!(
                scene
                    .native_appearance(&second_window())
                    .is_some_and(|appearance| appearance.native_focused)
            );

            harness.notification(focus(first_window(), true));
            harness.step().await;
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(second_window()));
            assert!(
                scene
                    .native_appearance(&second_window())
                    .unwrap()
                    .native_focused
            );
            assert!(
                !scene
                    .native_appearance(&first_window())
                    .unwrap()
                    .native_focused
            );

            harness.notification(focus(first_window(), false));
            harness.step().await;
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(first_window()));
            assert!(
                scene
                    .native_appearance(&first_window())
                    .unwrap()
                    .native_focused
            );
            harness.shutdown().await;
        })
        .await;
}
