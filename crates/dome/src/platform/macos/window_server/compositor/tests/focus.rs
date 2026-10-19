use std::rc::Rc;
use std::time::Duration;

use dome_core::WindowHandle;

use super::{CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::tests::ShellCommand;
use crate::platform::macos::overlays::scene::OverlayScene;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{SimulatedWindowServer, WindowNotification};

fn first_window() -> WindowHandle {
    WindowHandle::new(41)
}

fn second_window() -> WindowHandle {
    WindowHandle::new(42)
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

fn focus(id: WindowHandle, minimized: bool) -> WindowNotification {
    WindowNotification::Focus {
        id,
        minimized,
    }
}

fn project(harness: &mut CompositorHarness, scene: &mut OverlayScene) {
    scene.replace_publication(harness.latest.clone());
    for command in harness.take_presentations() {
        if let ShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
}

async fn selected_second() -> (CompositorHarness, OverlayScene) {
    let windows =
        SimulatedWindowServer::new(&[(first_window(), INITIAL), (second_window(), INITIAL)]);
    let mut harness = CompositorHarness::start(
        "return { workspaces = { '0', 'empty' } }",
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
    for id in [first_window(), second_window()] {
        acquire_observed_window(
            &harness.server,
            observed_window(id, INITIAL),
            Rc::new(harness.windows.clone()),
        );
    }
    harness.deliver_notifications();
    harness.step();

    harness.handle().set_focus(first_window());
    harness.step();
    harness.windows.take_submissions();
    harness.handle().set_focus(second_window());
    harness.step();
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

#[tokio::test(flavor = "current_thread")]
async fn empty_workspace_authorizes_overlay_focus_and_return_revokes_it() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, _) = selected_second().await;
            harness.take_presentations();

            harness.handle().handle_action(workspace("empty"));
            harness.step();
            assert_eq!(harness.latest.selected_window, None);
            assert!(
                harness
                    .take_presentations()
                    .iter()
                    .any(|command| matches!(command, ShellCommand::SetOverlayFocus(true)))
            );

            harness.handle().handle_action(workspace("0"));
            harness.step();
            assert!(harness.latest.selected_window.is_some());
            assert!(
                harness
                    .take_presentations()
                    .iter()
                    .any(|command| matches!(command, ShellCommand::SetOverlayFocus(false)))
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(second_window()));
            assert!(
                scene
                    .native_appearance(&first_window())
                    .unwrap()
                    .native_focused
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn focus_after_suppression_expires_reaches_core() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, mut scene) = selected_second().await;
            harness.advance(Duration::from_millis(550));
            harness.notification(focus(first_window(), false));
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(first_window()));
            assert!(
                scene
                    .native_appearance(&first_window())
                    .is_some_and(|appearance| appearance.native_focused)
            );
            assert!(
                overlay_placements(&harness.latest, &scene)
                    .borders()
                    .iter()
                    .any(|border| border.id() == first_window() && border.is_highlighted())
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn minimized_focus_not_forwarded_or_tracked() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, mut scene) = selected_second().await;
            harness.advance(Duration::from_millis(550));
            harness.notification(focus(second_window(), false));
            project(&mut harness, &mut scene);
            assert!(
                scene
                    .native_appearance(&second_window())
                    .is_some_and(|appearance| appearance.native_focused)
            );

            harness.notification(focus(first_window(), true));
            harness.step();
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
            harness.step();
            project(&mut harness, &mut scene);
            assert_eq!(harness.latest.selected_window, Some(first_window()));
            assert!(
                scene
                    .native_appearance(&first_window())
                    .unwrap()
                    .native_focused
            );
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn adopted_native_focus_still_activates_the_new_selection() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, _) = selected_second().await;
            harness.advance(Duration::from_millis(550));
            harness.windows.take_submissions();

            harness.notification(focus(first_window(), false));
            harness.step();

            assert_eq!(harness.latest.selected_window, Some(first_window()));
            assert!(
                harness
                    .windows
                    .take_submissions()
                    .iter()
                    .any(|(id, operation)| *id == first_window() && *operation == "focus")
            );
            harness.shutdown();
        })
        .await;
}
