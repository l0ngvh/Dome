use std::rc::Rc;
use std::time::Duration;

use dome_core::{DisplayMode, PixelRect, WindowHandle};

use super::correction::{settled, tiled_harness};
use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget, ToggleTarget};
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

async fn focused_harness() -> (CompositorHarness, WindowHandle) {
    let (mut harness, id) = tiled_harness().await;
    harness.advance(Duration::from_millis(500));
    harness.notification(WindowNotification::Focus {
        id,
        minimized: false,
        trace: dome_core::core_handle::FocusTrace::new("geometry", None),
    });
    harness.step();
    (harness, id)
}

#[tokio::test(flavor = "current_thread")]
async fn floating_window_adopts_external_geometry_without_correction() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut harness, id) = focused_harness().await;
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Float,
            });
            harness.step();
            assert_eq!(
                harness.latest.windows[&id].display_mode,
                Some(DisplayMode::Float)
            );

            for observed in [
                PixelRect::new(150, 180, 340, 250),
                PixelRect::new(210, 230, 380, 270),
            ] {
                harness.advance(Duration::from_millis(210));
                harness.windows.move_externally(id, observed);
                harness.windows.take_submissions();
                harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
                harness.notification(settled(id, observed, harness.now()));
                harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
                harness.clock();
                assert_eq!(harness.windows.frame(id), observed);
                assert!(
                    !harness
                        .windows
                        .take_submissions()
                        .iter()
                        .any(|(window, operation)| { *window == id && *operation == "set_frame" })
                );
                harness.step();
            }
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn floating_window_is_parked_and_restored_by_real_workspace_updates() {
    tokio::task::LocalSet::new().run_until(async {
        let id = WindowHandle::new(41);
        let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
        let mut harness = CompositorHarness::start(
            "return { workspaces = { '0', 'hidden' }, border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }",
            vec![primary_monitor()],
            windows,
        ).await;
        harness.server.state.borrow_mut().apps.insert(PROCESS_ID, true);
        acquire_observed_window(&harness.server, observed_window(id, INITIAL), Rc::new(harness.windows.clone()));
        harness.deliver_notifications();
        harness.step();
        harness.advance(Duration::from_millis(500));
        harness.notification(WindowNotification::Focus {
            id,
            minimized: false,
            trace: dome_core::core_handle::FocusTrace::new("float", None),
        });
        harness.step();
        harness.handle().handle_action(Action::Toggle { target: ToggleTarget::Float });
        harness.step();
        let visible = harness.windows.frame(id);

        harness.handle().handle_action(workspace("hidden"));
        harness.step();
        assert_eq!(harness.windows.frame(id).x().value(), AREA.right().value() - 1);
        harness.handle().handle_action(workspace("0"));
        harness.step();
        assert_eq!(harness.windows.frame(id), visible);
        harness.shutdown();
    }).await;
}
