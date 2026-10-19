use std::rc::Rc;

use dome_core::publication::Attachment;
use dome_core::{Logical, MonitorHandle, PixelRect, WindowHandle};

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window};
use crate::action::{Action, FocusTarget, MoveTarget};
use crate::platform::macos::appkit::MonitorObservation;
use crate::platform::macos::dome::{process_monitor_read, select_primary};
use crate::platform::macos::overlays::scene::workspaces_from_published;
use crate::platform::macos::window_server::SimulatedWindowServer;
use crate::platform::macos::window_server::acquire_observed_window;

const SOURCE: &str = "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }";

fn monitor(id: u32, name: &str, area: PixelRect<Logical>, primary: bool) -> MonitorObservation {
    MonitorObservation::simulated(id, name, area, primary)
}

fn reported(
    monitors: Vec<MonitorObservation>,
) -> (Vec<dome_core::ReportedMonitor<Logical>>, MonitorHandle) {
    let monitors = process_monitor_read(Ok(monitors)).unwrap();
    let primary = select_primary(&monitors);
    let mut reported: Vec<_> = monitors.iter().map(Into::into).collect();
    let primary_index = reported
        .iter()
        .position(|monitor: &dome_core::ReportedMonitor<Logical>| monitor.handle == primary)
        .unwrap();
    reported.swap(0, primary_index);
    (reported, primary)
}

fn focus(name: &str, monitor: Option<&str>) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: monitor.map(Into::into),
        },
    }
}

async fn admit(harness: &mut CompositorHarness, id: WindowHandle) {
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    acquire_observed_window(
        &harness.server,
        observed_window(id, INITIAL),
        Rc::new(harness.windows.clone()),
    );
    harness.deliver_notifications();
    harness.step();
}

#[tokio::test(flavor = "current_thread")]
async fn initial_topology_uses_unique_names_reserved_areas_and_native_frames() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let second = PixelRect::new(1200, 20, 900, 780);
            let (monitors, _) = reported(vec![
                monitor(20, "same", second, true),
                monitor(10, "same", AREA, false),
            ]);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 }, reserved_area = function(monitor) return { top = if monitor.name == 'same #1' then 10 else 30 } end }",
                monitors,
                windows,
            )
            .await;
            admit(&mut harness, id).await;
            assert_eq!(harness.latest.focused_monitor, MonitorHandle::new(20));
            assert_eq!(harness.windows.frame(id), PixelRect::new(1200, 50, 900, 750));
            let mut names = harness
                .latest
                .monitors
                .iter()
                .map(|monitor| monitor.unique_name.as_str())
                .collect::<Vec<_>>();
            names.sort_unstable();
            assert_eq!(names, ["same #1", "same #2"]);

            harness.handle().window_focused_with_trace(id, false, dome_core::core_handle::FocusTrace::new(tracing::Span::none()));
            harness.handle().handle_action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "0".into(),
                    monitor: Some("same #1".into()),
                },
            });
            harness
                .handle()
                .handle_action(focus("0", Some("same #1")));
            harness.step();
            assert_eq!(harness.latest.focused_monitor, MonitorHandle::new(10));
            assert_eq!(harness.windows.frame(id), PixelRect::new(0, 30, 1200, 770));
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn topology_rename_remove_and_reintroduce_preserves_workspace_membership() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let second = PixelRect::new(1200, 20, 900, 780);
            let (initial, _) = reported(vec![monitor(10, "Primary", AREA, true)]);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(SOURCE, initial, windows).await;
            admit(&mut harness, id).await;
            assert_eq!(harness.windows.frame(id), AREA);

            harness.display_read(Ok(vec![
                monitor(10, "Primary", AREA, true),
                monitor(20, "Secondary", second, false),
            ]));
            harness.step();
            assert_eq!(harness.latest.monitors.len(), 2);
            harness.handle().window_focused_with_trace(
                id,
                false,
                dome_core::core_handle::FocusTrace::new(tracing::Span::none()),
            );
            harness.handle().handle_action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "work".into(),
                    monitor: Some("Secondary".into()),
                },
            });
            harness
                .handle()
                .handle_action(focus("work", Some("Secondary")));
            harness.step();
            assert_eq!(harness.windows.frame(id), second);

            harness.display_read(Ok(vec![
                monitor(10, "Primary", AREA, true),
                monitor(20, "Renamed", second, false),
            ]));
            harness.step();
            assert!(
                workspaces_from_published(&harness.latest)
                    .iter()
                    .any(|row| {
                        row.name == "work"
                            && row.monitor == "Renamed"
                            && row.cg_display_id == Some(20)
                    })
            );
            assert_eq!(harness.windows.frame(id), second);

            harness.display_read(Ok(vec![monitor(10, "Primary", AREA, true)]));
            harness.step();
            let parked = harness
                .latest
                .workspaces
                .iter()
                .find(|workspace| workspace.name == "work")
                .unwrap();
            assert_eq!(
                parked.attachment,
                Attachment::Parked {
                    origin: "Renamed".into()
                }
            );
            assert_eq!(parked.monitor, MonitorHandle::new(10));
            let parked_row = workspaces_from_published(&harness.latest)
                .into_iter()
                .find(|row| row.name == "work")
                .unwrap();
            assert_eq!(parked_row.monitor, "Renamed");
            assert_eq!(parked_row.cg_display_id, None);
            assert_eq!(parked_row.state, crate::action::WorkspaceState::Parked);
            assert_eq!(harness.latest.windows[&id].workspace, Some(parked.id));
            assert_eq!(
                harness.windows.frame(id).x().value(),
                AREA.right().value() - 1
            );
            assert!(
                harness
                    .latest
                    .monitors
                    .iter()
                    .all(|monitor| monitor.active_workspace != parked.id)
            );

            harness.display_read(Ok(vec![
                monitor(10, "Primary", AREA, true),
                monitor(30, "Renamed", second, false),
            ]));
            harness.step();
            let attached = harness
                .latest
                .workspaces
                .iter()
                .find(|workspace| workspace.name == "work")
                .unwrap();
            assert_eq!(attached.attachment, Attachment::Attached);
            assert_eq!(attached.monitor, MonitorHandle::new(30));
            assert_eq!(harness.latest.windows[&id].workspace, Some(attached.id));
            assert_eq!(harness.windows.frame(id), second);
            assert!(harness.latest.monitors.iter().any(|monitor| {
                monitor.handle == attached.monitor
                    && monitor.cg_display_id == Some(30)
                    && monitor.active_workspace == attached.id
            }));
            harness.shutdown();
        })
        .await;
}
