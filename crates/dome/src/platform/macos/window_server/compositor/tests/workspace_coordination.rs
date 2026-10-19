use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{PublishedState, WindowHandle, WorkspaceEntry};
use futures::StreamExt;

use super::{
    AREA, INITIAL, PROCESS_ID, configured_core, native_window_server, observed_window,
    primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::overlays::scene::{overlay_placements, workspaces_from_published};
use crate::platform::macos::window_server::SimulatedWindowServer;
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

fn focused_workspace(state: &PublishedState<dome_core::Logical>, name: &str) -> bool {
    workspaces_from_published(state)
        .iter()
        .any(|workspace| workspace.name == name && workspace.is_focused)
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_switch_parks_both_acquired_windows_and_return_restores_them() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                for initial_frames in [vec![INITIAL, INITIAL], vec![INITIAL], vec![AREA]] {
                let starts_fullscreen = initial_frames == [AREA];
                let ids: Vec<_> = (41..).take(initial_frames.len()).map(WindowHandle::new).collect();
                let expected_borders = if starts_fullscreen { 0 } else { ids.len() };
                let inputs: Vec<_> = ids.iter().copied().zip(initial_frames).collect();
                let windows = SimulatedWindowServer::new(&inputs);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let (core, core_handle) = configured_core(
                    "return { workspaces = { '1', '2' }, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                    vec![primary_monitor()],
                ).await;
                let mut coordination = CoreCompositor::start(
                    core, core_handle, server.clone(), notifications, 1,
                );
                coordination.core_handle.handle_action(workspace("1"));
                loop {
                    let update = coordination.publications.next().await.unwrap();
                    if focused_workspace(&update.state, "1") {
                        break;
                    }
                }
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                for &id in &ids {
                    server.acquire_window(observed_window(id, windows.frame(id)), Rc::new(windows.clone()));
                }

                let mut scene = OverlayScene::new();
                let started = Instant::now();
                loop {
                    tokio::select! {
                        update = coordination.publications.next() => {
                            scene.replace_logical_state(update.expect("Core publication stream").state);
                        }
                        command = coordination.presentations.recv() => {
                            if let DesktopShellCommand::NativePresentation(update) = command.expect("presentation stream") {
                                scene.update_native_appearance(update);
                            }
                        }
                        () = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                    assert!(started.elapsed() < Duration::from_secs(2), "initial placement timed out: frames={:?}, appearances={:?}, workspaces={:?}", ids.iter().map(|id| windows.frame(*id)).collect::<Vec<_>>(), ids.iter().map(|id| scene.native_appearance(id)).collect::<Vec<_>>(), scene.logical().map(|state| state.workspaces.iter().map(|workspace| (&workspace.name, &workspace.layout)).collect::<Vec<_>>()));
                    let Some(state) = scene.logical() else { continue };
                    let placed = ids.iter().all(|id| {
                        state.workspaces.iter().flat_map(|workspace| &workspace.layout).any(|(window, entry)| {
                            window == id && match entry {
                                WorkspaceEntry::Tiling { rectangle, .. } if !starts_fullscreen => windows.frame(*id) == *rectangle,
                                WorkspaceEntry::Fullscreen { rectangle, .. } if starts_fullscreen => windows.frame(*id) == *rectangle,
                                _ => false,
                            }
                        })
                    });
                    if placed && overlay_placements(state, &scene).borders.len() == expected_borders
                        && ids.iter().all(|id| scene.native_appearance(id).is_some_and(|appearance| matches!(appearance.representation, NativeRepresentation::RealWindow)))
                    {
                        assert!(focused_workspace(state, "1"));
                        break;
                    }
                }
                let frames: Vec<_> = ids.iter().map(|id| windows.frame(*id)).collect();
                coordination.core_handle.handle_action(workspace("2"));
                let started = Instant::now();
                loop {
                    tokio::select! {
                        update = coordination.publications.next() => {
                            scene.replace_logical_state(update.expect("Core publication stream").state);
                        }
                        command = coordination.presentations.recv() => {
                            if let DesktopShellCommand::NativePresentation(update) = command.expect("presentation stream") {
                                scene.update_native_appearance(update);
                            }
                        }
                        () = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                    assert!(started.elapsed() < Duration::from_secs(2), "parking timed out: frames={:?}, appearances={:?}, workspaces={:?}", ids.iter().map(|id| windows.frame(*id)).collect::<Vec<_>>(), ids.iter().map(|id| scene.native_appearance(id)).collect::<Vec<_>>(), scene.logical().map(|state| state.workspaces.iter().map(|workspace| (&workspace.name, &workspace.layout)).collect::<Vec<_>>()));
                    let Some(state) = scene.logical() else { continue };
                    if focused_workspace(state, "2")
                        && ids.iter().all(|id| windows.frame(*id).x().value() == AREA.right().value() - 1)
                        && overlay_placements(state, &scene).borders.is_empty()
                    {
                        assert!(ids.iter().all(|id| !windows.minimized(*id)));
                        break;
                    }
                }
                coordination.core_handle.handle_action(workspace("1"));
                let started = Instant::now();
                loop {
                    tokio::select! {
                        update = coordination.publications.next() => {
                            scene.replace_logical_state(update.expect("Core publication stream").state);
                        }
                        command = coordination.presentations.recv() => {
                            if let DesktopShellCommand::NativePresentation(update) = command.expect("presentation stream") {
                                scene.update_native_appearance(update);
                            }
                        }
                        () = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                    assert!(started.elapsed() < Duration::from_secs(2), "restoration timed out: frames={:?}, appearances={:?}, workspaces={:?}", ids.iter().map(|id| windows.frame(*id)).collect::<Vec<_>>(), ids.iter().map(|id| scene.native_appearance(id)).collect::<Vec<_>>(), scene.logical().map(|state| state.workspaces.iter().map(|workspace| (&workspace.name, &workspace.layout)).collect::<Vec<_>>()));
                    let Some(state) = scene.logical() else { continue };
                    if focused_workspace(state, "1")
                        && ids.iter().map(|id| windows.frame(*id)).collect::<Vec<_>>() == frames
                        && overlay_placements(state, &scene).borders.len() == expected_borders
                        && ids.iter().all(|id| scene.native_appearance(id).is_some_and(|appearance| matches!(appearance.representation, NativeRepresentation::RealWindow)))
                    {
                        assert!(ids.iter().all(|id| !windows.minimized(*id)));
                        break;
                    }
                }
                coordination.shutdown().await;
                }
            }).await.expect("workspace publication and placement timed out");
        })
        .await;
}
