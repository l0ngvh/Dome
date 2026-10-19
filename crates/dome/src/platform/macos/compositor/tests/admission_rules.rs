use dome_core::{DisplayMode, WindowHandle};

use super::{AREA, CompositorHarness, INITIAL, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::overlays::scene::OverlayScene;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{SimulatedWindowServer, WindowNotification};

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

#[tokio::test(flavor = "current_thread")]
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
                acquire_observed_window(&harness.server, &harness.windows, observation);
                harness.deliver_notifications();
                harness.step();

                harness.handle().handle_action(workspace("barrier"));
                harness.step();
                assert_eq!(harness.latest.windows.contains_key(&id), mismatch.is_some());

                harness.handle().handle_action(workspace("0"));
                harness.step();
                let expected = if mismatch.is_some() { AREA } else { INITIAL };
                assert_eq!(harness.windows.frame(id), expected);
                assert!(harness.server.contains_window(id));
                assert!(harness.windows.exists(id));
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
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
            harness.apply_layout_source(
                "return { Primary = { archive = { layout = 'partition_tree', float = {{ app = 'Editor', bundle_id = 'test.editor', title = 'Document 41' }} } } }",
            );

            acquire_observed_window(&harness.server, &harness.windows, observed_window(first, INITIAL));
            harness.deliver_notifications();
            harness.step();
            assert_eq!(harness.latest.windows[&first].display_mode, DisplayMode::Float);
            assert!(harness.latest.workspaces.iter().any(|workspace| {
                workspace.name == "archive"
                    && harness.latest.windows[&first].workspace == Some(workspace.id)
            }));

            harness.handle().handle_action(workspace("0"));
            harness.step();
            acquire_observed_window(&harness.server, &harness.windows, observed_window(second, INITIAL));
            harness.deliver_notifications();
            harness.step();
            assert_eq!(harness.windows.frame(second), AREA);
            assert_eq!(harness.windows.frame(first).x().value(), 1199);

            harness.handle().handle_action(workspace("archive"));
            harness.step();
            harness.advance(std::time::Duration::from_millis(500));
            harness.notification(WindowNotification::Focus {
                id: first,
                minimized: false,
            });
            harness.step();

            let mut scene = OverlayScene::new();
            scene.apply_scene_update(
                crate::platform::scene::DesktopShellSceneUpdate::LogicalPublication(
                    harness.latest.clone(),
                ),
            );
            for command in harness.take_presentations() {
                if let crate::platform::macos::appkit::tests::ShellCommand::NativePresentation(
                    update,
                ) = command
                {
                    scene.update_native_appearance(update);
                }
            }
            assert!(overlay_placements(&harness.latest, &scene)
                .borders()
                .iter()
                .any(|window| window.id() == first && window.is_highlighted()));
            assert!(scene.native_appearance(&first).is_some());
            assert!(harness.windows.frame(first).x().value() < 1199);
            assert_eq!(harness.windows.frame(second).x().value(), 1199);
            assert!(!harness.windows.minimized(first));
            assert!(!harness.windows.minimized(second));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn admission_judges_borderless_against_system_work_area_not_reserved_area() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let reduced = dome_core::PixelRect::new(0, 70, 1200, 730);
            let windows = SimulatedWindowServer::new(&[(id, reduced)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, reserved_area = function() return { top = 50 } end, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            harness.step();
            assert_eq!(harness.latest.monitors[0].work_area, reduced);

            acquire_observed_window(&harness.server, &harness.windows, observed_window(id, reduced));
            harness.deliver_notifications();
            harness.step();
            assert_eq!(harness.latest.windows[&id].display_mode, DisplayMode::Tiling);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn admission_requires_exact_work_area_coverage_for_fullscreen() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let one_point_short = dome_core::PixelRect::new(1, 21, 1198, 778);
            for (rectangle, expected) in [
                (AREA, DisplayMode::Fullscreen),
                (one_point_short, DisplayMode::Tiling),
            ] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, rectangle)]);
                let mut harness = CompositorHarness::start(
                    "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
                    vec![primary_monitor()],
                    windows,
                )
                .await;
                harness.step();

                acquire_observed_window(
                    &harness.server,
                    &harness.windows,
                    observed_window(id, rectangle),
                );
                harness.deliver_notifications();
                harness.step();
                assert_eq!(
                    harness.latest.windows[&id].display_mode, expected,
                    "{rectangle}"
                );
                harness.shutdown();
            }
        })
        .await;
}
