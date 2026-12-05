use std::rc::Rc;

use dome_core::{PublishedState, WindowHandle, WorkspaceEntry};

use super::{
    AREA, CompositorHarness, INITIAL, PROCESS_ID, displayed_entry, observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::tests::ShellCommand;
use crate::platform::macos::overlays::scene::workspaces_from_published;
use crate::platform::macos::window_server::SimulatedWindowServer;
use crate::platform::macos::window_server::acquire_observed_window;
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

fn project(harness: &mut CompositorHarness, scene: &mut OverlayScene<dome_core::Logical>) {
    scene.replace_logical_state(harness.latest.clone());
    for command in harness.take_presentations() {
        if let ShellCommand::NativePresentation(update) = command {
            scene.update_native_appearance(update);
        }
    }
}

/// Whether a displayed monitor shows `id` as fullscreen or as a tile, matching `fullscreen`.
fn expected_display(
    scene: &OverlayScene<dome_core::Logical>,
    id: WindowHandle,
    fullscreen: bool,
) -> bool {
    if fullscreen {
        super::fullscreen_placement(scene.logical().unwrap(), id).is_some()
    } else {
        matches!(
            displayed_entry(scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        )
    }
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_switch_parks_both_acquired_windows_and_return_restores_them() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for initial_frames in [vec![INITIAL, INITIAL], vec![INITIAL], vec![AREA]] {
                let ids: Vec<_> = (41..)
                    .take(initial_frames.len())
                    .map(WindowHandle::new)
                    .collect();
                let inputs: Vec<_> = ids
                    .iter()
                    .copied()
                    .zip(initial_frames.iter().copied())
                    .collect();
                let windows = SimulatedWindowServer::new(&inputs);
                let mut harness = CompositorHarness::start(
                    "return { workspaces = { '1', '2' }, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;

                harness.handle().handle_action(workspace("1"));
                harness.step();
                assert!(focused_workspace(&harness.latest, "1"));

                harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                for &id in &ids {
                    acquire_observed_window(
                        &harness.server,
                        observed_window(id, harness.windows.frame(id)),
                        Rc::new(harness.windows.clone()),
                    );
                }
                harness.deliver_notifications();
                harness.step();

                let mut scene = OverlayScene::new();
                project(&mut harness, &mut scene);
                for (id, initial_frame) in ids.iter().zip(&initial_frames) {
                    if *initial_frame == AREA {
                        let (rectangle, _) = super::fullscreen_placement(&harness.latest, *id)
                            .expect("admitted window covers the monitor");
                        assert_eq!(harness.windows.frame(*id), rectangle);
                    } else {
                        let entry = harness
                            .latest
                            .monitors
                            .iter()
                            .flat_map(|monitor| super::tiled_windows(&monitor.layout))
                            .find(|(window, _)| window == id)
                            .map(|(_, entry)| entry)
                            .expect("admitted window in workspace layout");
                        let WorkspaceEntry::Tiling { rectangle, .. } = entry else {
                            panic!("unexpected layout entry: {entry:?}");
                        };
                        assert_eq!(harness.windows.frame(*id), *rectangle);
                    }
                    assert!(scene.native_appearance(id).is_some_and(|appearance| {
                        matches!(appearance.representation, NativeRepresentation::RealWindow)
                    }));
                }
                assert!(ids.iter().zip(&initial_frames).all(|(id, initial_frame)| {
                    expected_display(&scene, *id, *initial_frame == AREA)
                }));
                let frames: Vec<_> = ids
                    .iter()
                    .map(|id| harness.windows.frame(*id))
                    .collect();

                harness.handle().handle_action(workspace("2"));
                harness.step();
                project(&mut harness, &mut scene);
                assert!(focused_workspace(&harness.latest, "2"));
                assert!(ids.iter().all(|id| {
                    harness.windows.frame(*id).x().value() == AREA.right().value() - 1
                }));
                assert!(ids.iter().all(|id| {
                    displayed_entry(&scene, *id).is_none()
                        && super::fullscreen_placement(scene.logical().unwrap(), *id).is_none()
                }));
                assert!(ids.iter().all(|id| !harness.windows.minimized(*id)));

                harness.handle().handle_action(workspace("1"));
                harness.step();
                project(&mut harness, &mut scene);
                assert!(focused_workspace(&harness.latest, "1"));
                assert_eq!(
                    ids.iter()
                        .map(|id| harness.windows.frame(*id))
                        .collect::<Vec<_>>(),
                    frames
                );
                assert!(ids.iter().zip(&initial_frames).all(|(id, initial_frame)| {
                    expected_display(&scene, *id, *initial_frame == AREA)
                }));
                assert!(ids.iter().all(|id| scene.native_appearance(id).is_some_and(
                    |appearance| matches!(
                        appearance.representation,
                        NativeRepresentation::RealWindow
                    )
                )));
                assert!(ids.iter().all(|id| !harness.windows.minimized(*id)));
                harness.shutdown();
            }
        })
        .await;
}
