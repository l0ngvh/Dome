use std::rc::Rc;

use dome_core::{DisplayMode, WindowHandle, WorkspaceEntry};

use super::{
    AREA, CompositorHarness, INITIAL, PROCESS_ID, displayed_entry, observed_window,
    primary_monitor, representation,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{SimulatedWindowServer, WindowNotification};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

#[tokio::test(flavor = "current_thread")]
async fn config_ignore_list_no_longer_rejects_windows() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 }, ignore = {{ app = 'Editor', bundle_id = 'test.editor', title = 'Document 41' }} }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                observed_window(id, INITIAL),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();

            harness.handle().handle_action(workspace("barrier"));
            harness.step();
            // The ignore list in config no longer rejects windows. The window
            // reaches the detected hook, which tiles it by default.
            assert!(harness.latest.windows.contains_key(&id));
            harness.shutdown();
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

            harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                observed_window(first, INITIAL),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();
            assert_eq!(harness.latest.windows[&first].display_mode, Some(DisplayMode::Float));
            assert!(harness.latest.workspaces.iter().any(|workspace| {
                workspace.name == "archive"
                    && harness.latest.windows[&first].workspace == Some(workspace.id)
            }));

            harness.handle().handle_action(workspace("0"));
            harness.step();
            acquire_observed_window(
                &harness.server,
                observed_window(second, INITIAL),
                Rc::new(harness.windows.clone()),
            );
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
                trace: dome_core::core_handle::FocusTrace::new("workspace_rule", None),
            });
            harness.step();

            let mut scene = OverlayScene::new();
            scene.replace_logical_state(harness.latest.clone());
            for command in harness.take_presentations() {
                if let crate::platform::macos::appkit::tests::ShellCommand::NativePresentation(
                    update,
                ) = command
                {
                    scene.update_native_appearance(update);
                }
            }
            assert!(matches!(
                displayed_entry(&scene, first),
                Some(WorkspaceEntry::Float {
                    is_highlighted: true,
                    ..
                })
            ));
            assert!(matches!(
                representation(&scene, first),
                Some(NativeRepresentation::RealWindow)
            ));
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

            harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            acquire_observed_window(
                &harness.server,
                observed_window(id, reduced),
                Rc::new(harness.windows.clone()),
            );
            harness.deliver_notifications();
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(DisplayMode::Tiling)
            );
            harness.shutdown();
        })
        .await;
}
