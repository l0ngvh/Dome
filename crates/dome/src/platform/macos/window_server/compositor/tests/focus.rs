use std::rc::Rc;
use std::time::Duration;

use dome_core::{Logical, WindowHandle};
use futures::StreamExt;

use super::{
    INITIAL, PROCESS_ID, configured_core, native_window_server, observed_window, primary_monitor,
};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::{
    NativeWindowServer, SimulatedWindowServer, WindowNotification,
};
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

async fn receive_output(coordination: &mut CoreCompositor, scene: &mut OverlayScene<Logical>) {
    tokio::select! {
        update = coordination.publications.next() => scene.replace_logical_state(update.unwrap().state),
        command = coordination.presentations.recv() => {
            if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
        }
        _ = tokio::time::sleep(Duration::from_millis(5)) => {}
    }
}

async fn selected_second() -> (
    CoreCompositor,
    Rc<NativeWindowServer>,
    OverlayScene<Logical>,
) {
    let windows =
        SimulatedWindowServer::new(&[(first_window(), INITIAL), (second_window(), INITIAL)]);
    let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
    let (core, handle) = configured_core("return {}", vec![primary_monitor()]).await;
    let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
    server.state.borrow_mut().apps.insert(PROCESS_ID, true);
    for id in [first_window(), second_window()] {
        server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
    }
    let mut scene = OverlayScene::new();
    while scene.logical().is_none_or(|state| state.windows.len() != 2) {
        receive_output(&mut coordination, &mut scene).await;
    }
    coordination.core_handle.set_focus(first_window());
    while scene
        .logical()
        .is_none_or(|state| state.selected_window != Some(first_window()))
    {
        receive_output(&mut coordination, &mut scene).await;
    }
    windows.take_submissions();
    coordination.core_handle.set_focus(second_window());
    let mut activated = false;
    while !activated
        || scene
            .logical()
            .is_none_or(|state| state.selected_window != Some(second_window()))
    {
        receive_output(&mut coordination, &mut scene).await;
        activated |= windows
            .take_submissions()
            .iter()
            .any(|(id, operation)| *id == second_window() && *operation == "focus");
    }
    (coordination, server, scene)
}

#[tokio::test(flavor = "current_thread")]
async fn focus_during_suppression_updates_native_focus_but_not_core() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let (mut coordination, server, mut scene) = selected_second().await;
                server
                    .state
                    .borrow()
                    .notifications
                    .send(focus(first_window(), false))
                    .unwrap();
                while !scene
                    .native_appearance(&first_window())
                    .is_some_and(|appearance| appearance.native_focused)
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                let deadline = tokio::time::Instant::now() + Duration::from_millis(100);
                while tokio::time::Instant::now() < deadline {
                    receive_output(&mut coordination, &mut scene).await;
                    assert_eq!(
                        scene.logical().unwrap().selected_window,
                        Some(second_window())
                    );
                }
                assert!(
                    scene
                        .native_appearance(&first_window())
                        .unwrap()
                        .native_focused
                );
                coordination.shutdown().await;
            })
            .await
            .expect("suppressed focus coordination timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn focus_after_suppression_expires_reaches_core() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let (mut coordination, server, mut scene) = selected_second().await;
                tokio::time::sleep(Duration::from_millis(550)).await;
                server
                    .state
                    .borrow()
                    .notifications
                    .send(focus(first_window(), false))
                    .unwrap();
                loop {
                    receive_output(&mut coordination, &mut scene).await;
                    if scene.logical().unwrap().selected_window == Some(first_window())
                        && scene
                            .native_appearance(&first_window())
                            .is_some_and(|appearance| appearance.native_focused)
                        && overlay_placements(scene.logical().unwrap(), &scene)
                            .borders
                            .iter()
                            .any(|border| border.id == first_window() && border.is_highlighted)
                    {
                        break;
                    }
                }
                coordination.shutdown().await;
            })
            .await
            .expect("expired focus coordination timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn minimized_focus_not_forwarded_or_tracked() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let (mut coordination, server, mut scene) = selected_second().await;
                tokio::time::sleep(Duration::from_millis(550)).await;
                server
                    .state
                    .borrow()
                    .notifications
                    .send(focus(second_window(), false))
                    .unwrap();
                while !scene
                    .native_appearance(&second_window())
                    .is_some_and(|appearance| appearance.native_focused)
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                server
                    .state
                    .borrow()
                    .notifications
                    .send(focus(first_window(), true))
                    .unwrap();
                let deadline = tokio::time::Instant::now() + Duration::from_millis(100);
                while tokio::time::Instant::now() < deadline {
                    receive_output(&mut coordination, &mut scene).await;
                    assert_eq!(
                        scene.logical().unwrap().selected_window,
                        Some(second_window())
                    );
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
                }
                server
                    .state
                    .borrow()
                    .notifications
                    .send(focus(first_window(), false))
                    .unwrap();
                while scene.logical().unwrap().selected_window != Some(first_window())
                    || !scene
                        .native_appearance(&first_window())
                        .unwrap()
                        .native_focused
                {
                    receive_output(&mut coordination, &mut scene).await;
                }
                coordination.shutdown().await;
            })
            .await
            .expect("minimized focus coordination timed out");
        })
        .await;
}
