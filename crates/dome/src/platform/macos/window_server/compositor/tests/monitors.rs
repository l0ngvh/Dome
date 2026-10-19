use std::rc::Rc;
use std::time::Duration;

use dome_core::{Logical, MonitorHandle, PixelRect, ReportedMonitor, WindowHandle, WorkspaceEntry};

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::MonitorObservation;
use crate::platform::macos::window_server::acquire_observed_window;
use crate::platform::macos::window_server::{
    AppObservation, SimulatedWindowServer, WindowNotification,
};

const MASTER: &str = "return { layout = 'master', border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }";

fn monitor(id: u32, area: PixelRect<Logical>, primary: bool) -> MonitorObservation {
    let name = if id == 10 { "Primary" } else { "Secondary" };
    MonitorObservation::simulated(id, name, area, primary)
}

fn secondary_monitor() -> ReportedMonitor<Logical> {
    let mut monitor = primary_monitor();
    monitor.handle = MonitorHandle::new(20);
    monitor.device_name = "Secondary".into();
    monitor.bounds = PixelRect::new(1200, 0, 1200, 800).to_dimension();
    monitor.work_area = PixelRect::new(1200, 20, 1200, 780);
    monitor.cg_display_id = Some(20);
    monitor
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: Some("Primary".into()),
        },
    }
}

async fn admit_tiled(harness: &mut CompositorHarness, id: WindowHandle) {
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    acquire_observed_window(
        &harness.server,
        observed_window(id, harness.windows.frame(id)),
        Rc::new(harness.windows.clone()),
    );
    harness.deliver_notifications();
    harness.step();
}

fn observed_inventory(harness: &CompositorHarness, id: WindowHandle) -> WindowNotification {
    let observation = observed_window(id, harness.windows.frame(id));
    WindowNotification::AppWindows(AppObservation::new(
        PROCESS_ID,
        vec![observation.clone()],
        [(id, observation)].into(),
        [id].into(),
        harness.now(),
    ))
}

async fn observe_constraint(harness: &mut CompositorHarness, id: WindowHandle) {
    harness.advance(Duration::from_millis(210));
    harness.notification(observed_inventory(harness, id));
    harness.step();
}

async fn round_trip(harness: &mut CompositorHarness, id: WindowHandle) {
    harness.handle().handle_action(workspace("other"));
    harness.step();
    assert!(harness.windows.frame(id).x().value() >= AREA.right().value() - 1);
    harness.handle().handle_action(workspace("0"));
    harness.step();
    assert!(!harness.windows.minimized(id));
}

fn published_tiling_width(harness: &CompositorHarness, id: WindowHandle) -> u32 {
    harness
        .latest
        .monitors
        .iter()
        .flat_map(|monitor| super::tiled_windows(&monitor.layout))
        .find_map(|(window, entry)| match entry {
            WorkspaceEntry::Tiling { rectangle, .. } if *window == id => {
                Some(rectangle.width().value())
            }
            _ => None,
        })
        .expect("tiled window")
}

#[tokio::test(flavor = "current_thread")]
async fn monitor_change_pauses_learning_until_its_virtual_deadline() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness =
                CompositorHarness::start(MASTER, vec![primary_monitor()], windows).await;
            harness.windows.maximum_width(id, Some(400));
            admit_tiled(&mut harness, id).await;
            assert_eq!(harness.windows.frame(id).width().value(), 400);

            harness.display_read(Ok(vec![monitor(10, AREA, true)]));
            harness.step();
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 1200);

            harness.advance(Duration::from_secs(10));
            harness.step();
            harness.windows.maximum_width(id, Some(500));
            round_trip(&mut harness, id).await;
            assert_eq!(harness.windows.frame(id).width().value(), 500);
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 500);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn later_success_replaces_the_monitor_change_deadline() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness =
                CompositorHarness::start(MASTER, vec![primary_monitor()], windows).await;
            admit_tiled(&mut harness, id).await;
            harness.display_read(Ok(vec![monitor(10, AREA, true)]));
            harness.step();
            harness.advance(Duration::from_secs(9));
            harness.step();
            harness.display_read(Ok(vec![monitor(10, AREA, false)]));
            harness.step();
            harness.advance(Duration::from_secs(1));
            harness.step();

            harness.windows.maximum_width(id, Some(400));
            round_trip(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 1200);

            harness.advance(Duration::from_secs(9));
            harness.step();
            harness.windows.maximum_width(id, Some(600));
            round_trip(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 600);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn empty_and_failed_monitor_reads_do_not_begin_or_extend_a_pause() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for result in [Ok(Vec::new()), Err(anyhow::anyhow!("enumeration failed"))] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let mut harness =
                    CompositorHarness::start(MASTER, vec![primary_monitor()], windows).await;
                admit_tiled(&mut harness, id).await;
                harness.display_read(Ok(vec![monitor(10, AREA, true)]));
                harness.step();
                harness.advance(Duration::from_secs(9));
                harness.step();
                harness.display_read(result);
                harness.step();

                harness.windows.maximum_width(id, Some(400));
                round_trip(&mut harness, id).await;
                observe_constraint(&mut harness, id).await;
                harness.windows.maximum_width(id, None);
                round_trip(&mut harness, id).await;
                assert_eq!(published_tiling_width(&harness, id), 1200);

                harness.advance(Duration::from_secs(1));
                harness.step();
                harness.windows.maximum_width(id, Some(600));
                round_trip(&mut harness, id).await;
                observe_constraint(&mut harness, id).await;
                harness.windows.maximum_width(id, None);
                round_trip(&mut harness, id).await;
                assert_eq!(published_tiling_width(&harness, id), 600);
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn crossing_uses_full_bounds_above_system_area_and_no_overlap_still_learns() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for (initial, expected_before_deadline) in [
                (PixelRect::new(1300, 10, 300, 40), 1200),
                (PixelRect::new(3000, 10, 300, 40), 400),
            ] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, initial)]);
                let mut primary = primary_monitor();
                primary.work_area = PixelRect::new(0, 100, 1200, 700);
                let mut secondary = secondary_monitor();
                secondary.work_area = PixelRect::new(1200, 100, 1200, 700);
                let mut harness =
                    CompositorHarness::start(MASTER, vec![primary, secondary], windows).await;
                harness.windows.maximum_width(id, Some(400));
                admit_tiled(&mut harness, id).await;
                observe_constraint(&mut harness, id).await;
                harness.windows.maximum_width(id, None);
                round_trip(&mut harness, id).await;
                assert_eq!(
                    published_tiling_width(&harness, id),
                    expected_before_deadline
                );

                if initial.x().value() == 1300 {
                    harness.windows.maximum_width(id, Some(500));
                    round_trip(&mut harness, id).await;
                    harness.advance(Duration::from_secs(5));
                    harness.step();
                    observe_constraint(&mut harness, id).await;
                    harness.windows.maximum_width(id, None);
                    round_trip(&mut harness, id).await;
                    assert_eq!(published_tiling_width(&harness, id), 500);
                }
                harness.shutdown();
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_second_eligible_observation_does_not_replace_the_consumed_constraint() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness =
                CompositorHarness::start(MASTER, vec![primary_monitor()], windows).await;
            harness.windows.maximum_width(id, Some(400));
            admit_tiled(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 400);

            harness
                .windows
                .move_externally(id, PixelRect::new(0, 20, 300, 780));
            harness.notification(observed_inventory(&harness, id));
            harness.step();
            assert_eq!(published_tiling_width(&harness, id), 400);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn initial_multiple_monitors_wait_for_explicit_native_readiness() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start_initially_paused(
                MASTER,
                vec![primary_monitor(), secondary_monitor()],
                windows,
            )
            .await;
            harness.windows.maximum_width(id, Some(400));
            admit_tiled(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 1200);

            harness.advance(Duration::from_secs(11));
            harness.step();
            harness.windows.maximum_width(id, Some(500));
            round_trip(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 1200);

            harness.finish_initial_learning_pause();
            harness.windows.maximum_width(id, Some(600));
            round_trip(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 600);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn monitor_change_clears_learned_limits_and_permits_relearning() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness =
                CompositorHarness::start(MASTER, vec![primary_monitor()], windows).await;
            harness.windows.maximum_width(id, Some(400));
            admit_tiled(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 400);

            let changed = PixelRect::new(0, 20, 1200, 760);
            harness.display_read(Ok(vec![monitor(10, changed, true)]));
            harness.step();
            assert_eq!(harness.latest.monitors[0].work_area, changed);
            harness.advance(Duration::from_secs(10));
            harness.step();
            harness.windows.maximum_width(id, Some(600));
            round_trip(&mut harness, id).await;
            observe_constraint(&mut harness, id).await;
            harness.windows.maximum_width(id, None);
            round_trip(&mut harness, id).await;
            assert_eq!(published_tiling_width(&harness, id), 600);
            harness.shutdown();
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn reserved_margins_change_layout_without_changing_parking_bounds() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let mut harness = CompositorHarness::start(
                "return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 }, reserved_area = function() return { top = 100, bottom = 50 } end }",
                vec![primary_monitor()],
                windows,
            )
            .await;
            admit_tiled(&mut harness, id).await;
            assert_eq!(harness.windows.frame(id), PixelRect::new(0, 120, 1200, 630));
            harness.handle().handle_action(workspace("other"));
            harness.step();
            assert_eq!(
                harness.windows.frame(id),
                PixelRect::new(1199, 799, 1200, 630)
            );
            assert!(!harness.windows.minimized(id));
            harness.handle().handle_action(workspace("0"));
            harness.step();
            assert_eq!(harness.windows.frame(id), PixelRect::new(0, 120, 1200, 630));
            harness.shutdown();
        })
        .await;
}
