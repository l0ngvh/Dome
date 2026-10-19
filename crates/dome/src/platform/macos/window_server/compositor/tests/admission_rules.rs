use std::rc::Rc;

use dome_core::{DisplayMode, WindowHandle};

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::{SimulatedWindowServer, WindowNotification};
use crate::platform::overlay_scene::OverlayScene;

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn acquired_native_metadata_requires_exact_ignore_rule_match() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for mismatch in [None, Some("app"), Some("bundle"), Some("title")] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 }, ignore = {{ app = 'Editor', bundle_id = 'test.editor', title = 'Document 41' }} }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;
                let mut observation = observed_window(id, INITIAL);
                match mismatch {
                    Some("app") => observation.metadata.app_name = Some("Editor Preview".into()),
                    Some("bundle") => {
                        observation.metadata.bundle_id = Some("test.editor.preview".into())
                    }
                    Some("title") => observation.metadata.title = Some("Document 410".into()),
                    None => {}
                    _ => unreachable!(),
                }
                harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                harness
                    .server
                    .acquire_window(observation, Rc::new(harness.windows.clone()));
                harness.deliver_notifications();
                harness.step().await;

                harness.handle().handle_action(workspace("barrier"));
                harness.step().await;
                assert_eq!(harness.latest.windows.contains_key(&id), mismatch.is_some());

                harness.handle().handle_action(workspace("0"));
                harness.step().await;
                let expected = if mismatch.is_some() { AREA } else { INITIAL };
                assert_eq!(harness.windows.frame(id), expected);
                assert!(harness.server.contains_window(id));
                assert!(harness.windows.exists(id));
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn applied_workspace_float_rules_route_exact_metadata_and_publish_highlighted_scene() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let first = WindowHandle::new(41);
            let second = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            harness.effects.borrow_mut().files.insert(
                "compositor-layout.lua".into(),
                "return { Primary = { archive = { layout = 'partition_tree', float = {{ app = 'Editor', bundle_id = 'test.editor', title = 'Document 41' }} } } }".into(),
            );
            harness.handle().apply_layout().await.unwrap();
            harness.step().await;

            harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            harness.server.acquire_window(
                observed_window(first, INITIAL),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step().await;
            assert_eq!(harness.latest.windows[&first].display_mode, DisplayMode::Float);
            assert!(harness.latest.workspaces.iter().any(|workspace| {
                workspace.name == "archive" && workspace.members.contains(&first)
            }));

            harness.handle().handle_action(workspace("0"));
            harness.step().await;
            harness.server.acquire_window(
                observed_window(second, INITIAL),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step().await;
            assert_eq!(harness.windows.frame(second), AREA);
            assert_eq!(harness.windows.frame(first).x().value(), 1199);

            harness.handle().handle_action(workspace("archive"));
            harness.step().await;
            harness.core.advance(std::time::Duration::from_millis(500)).await;
            harness.notification(WindowNotification::Focus {
                id: first,
                minimized: false,
                trace: dome_core::core_handle::FocusTrace::new("workspace_rule", None),
            });
            harness.step().await;

            let mut scene = OverlayScene::new();
            scene.replace_logical_state(harness.latest.clone());
            for command in harness.take_presentations() {
                if let crate::platform::macos::appkit::DesktopShellCommand::NativePresentation(
                    update,
                ) = command
                {
                    scene.update_native_appearance(update);
                }
            }
            assert!(overlay_placements(&harness.latest, &scene)
                .borders
                .iter()
                .any(|window| window.id == first && window.is_highlighted));
            assert!(scene.native_appearance(&first).is_some());
            assert!(harness.windows.frame(first).x().value() < 1199);
            assert_eq!(harness.windows.frame(second).x().value(), 1199);
            assert!(!harness.windows.minimized(first));
            assert!(!harness.windows.minimized(second));
            harness.shutdown().await;
        })
        .await;
}
