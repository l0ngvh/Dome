use std::rc::Rc;
use std::time::Duration;

use dome_core::{
    DisplayMode, FractionalLength, LimitObservation, LimitUpdate, Logical, PixelRect,
    PublishedState, SizeLimits, WindowHandle, WorkspaceEntry,
};
use tokio::time::Instant;

use super::{AREA, CompositorHarness, INITIAL, PROCESS_ID, observed_window, primary_monitor};
use crate::action::{Action, ToggleTarget};
use crate::platform::macos::window_server::{
    AppObservation, MovementObservation, SimulatedWindowServer, WindowNotification,
};

fn window_id() -> WindowHandle {
    WindowHandle::new(41)
}
const CENTERED: PixelRect<Logical> = PixelRect::new(50, 45, 1100, 730);
const SMALLER: PixelRect<Logical> = PixelRect::new(7, 31, 1100, 730);

fn fullscreen_entry(state: &PublishedState<Logical>) -> (PixelRect<Logical>, SizeLimits<Logical>) {
    state
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.layout)
        .find_map(|(id, entry)| match entry {
            WorkspaceEntry::Fullscreen { rectangle, limits } if *id == window_id() => {
                Some((*rectangle, *limits))
            }
            _ => None,
        })
        .expect("published fullscreen entry")
}

fn settled(rectangle: PixelRect<Logical>) -> WindowNotification {
    let window = observed_window(window_id(), rectangle);
    WindowNotification::PostMovementGeometryObserved {
        app: AppObservation::new(
            PROCESS_ID,
            vec![window.clone()],
            [(window_id(), window)].into(),
            [window_id()].into(),
            Instant::now(),
        ),
    }
}

fn maximum_limits(width: f64, height: f64) -> LimitObservation<Logical> {
    LimitObservation {
        max_width: LimitUpdate::Set(FractionalLength::new(width)),
        max_height: LimitUpdate::Set(FractionalLength::new(height)),
        ..LimitObservation::default()
    }
}

async fn report_maximum_limits(harness: &mut CompositorHarness, width: f64, height: f64) {
    harness
        .handle()
        .set_window_constraint(window_id(), maximum_limits(width, height));
    harness.step().await;
}

async fn running_fullscreen(source: &str) -> CompositorHarness {
    let source = format!(
        "local config = (function() {source} end)()\nconfig.border_size = 0\nconfig.minimum_width = 1\nconfig.minimum_height = 1\nconfig.partition_tree = {{ automatic_tiling = true, tab_bar_height = 1 }}\nreturn config"
    );
    let windows = SimulatedWindowServer::new(&[(window_id(), INITIAL)]);
    let mut harness = CompositorHarness::start(&source, vec![primary_monitor()], windows).await;
    harness
        .server
        .state
        .borrow_mut()
        .apps
        .insert(PROCESS_ID, true);
    harness.server.acquire_window(
        observed_window(window_id(), INITIAL),
        Rc::new(harness.windows.clone()),
    );
    harness.deliver_notifications();
    harness.step().await;
    harness.core.advance(Duration::from_millis(510)).await;
    harness.notification(WindowNotification::Focus {
        id: window_id(),
        minimized: false,
        trace: dome_core::core_handle::FocusTrace::new("fullscreen_test", None),
    });
    harness.step().await;
    harness.handle().handle_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    harness.step().await;
    assert_eq!(
        harness.latest.windows[&window_id()].display_mode,
        DisplayMode::Fullscreen
    );
    assert_eq!(
        harness.windows.frame(window_id()),
        fullscreen_entry(&harness.latest).0
    );
    harness
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unexplained_settled_result_centers_natively_without_changing_core_intent_or_limits() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            assert_eq!(
                fullscreen_entry(&harness.latest),
                (AREA, SizeLimits::none())
            );
            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.move_externally(window_id(), SMALLER);
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), CENTERED);
            harness.step().await;
            assert_eq!(
                fullscreen_entry(&harness.latest),
                (AREA, SizeLimits::none())
            );
            assert_eq!(
                harness.latest.windows[&window_id()].display_mode,
                DisplayMode::Fullscreen
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn centering_preserves_achieved_dimensions_and_needs_no_write_when_already_centered() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for observed in [PixelRect::new(7, 31, 1100, 810), CENTERED] {
                let mut harness = running_fullscreen("return {}").await;
                harness.core.advance(Duration::from_millis(210)).await;
                harness.windows.move_externally(window_id(), observed);
                harness.notification(settled(observed));
                harness.windows.take_submissions();
                harness.clock();
                let expected = if observed.height().value() > AREA.height().value() {
                    PixelRect::new(50, 20, observed.width().value(), observed.height().value())
                } else {
                    CENTERED
                };
                assert_eq!(harness.windows.frame(window_id()), expected);
                if observed == CENTERED {
                    assert!(harness.windows.take_submissions().is_empty());
                }
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unchanged_publications_preserve_local_target_and_retry_budget() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for constrained in [false, true] {
                let mut harness = running_fullscreen("return {}").await;
                if constrained {
                    report_maximum_limits(&mut harness, 1300.0, 900.0).await;
                }
                harness.core.advance(Duration::from_millis(210)).await;
                harness.windows.move_externally(window_id(), SMALLER);
                harness.notification(settled(SMALLER));
                harness.clock();
                assert_eq!(harness.windows.frame(window_id()), CENTERED);
                harness.windows.take_submissions();

                for _ in 0..3 {
                    harness.step().await;
                    assert_eq!(harness.windows.frame(window_id()), CENTERED);
                    assert!(harness.windows.take_submissions().is_empty());
                }
                assert_eq!(
                    harness.latest.windows[&window_id()].display_mode,
                    DisplayMode::Fullscreen
                );
                harness.shutdown().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn duplicate_unexplained_results_use_local_centering_correction() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            for observed in [
                SMALLER,
                PixelRect::new(60, 55, 1100, 730),
                PixelRect::new(61, 58, 1080, 710),
            ] {
                harness.core.advance(Duration::from_millis(210)).await;
                harness.windows.move_externally(window_id(), observed);
                harness.notification(settled(observed));
                harness.clock();
                assert_eq!(harness.windows.frame(window_id()), CENTERED);
                assert_eq!(fullscreen_entry(&harness.latest).0, AREA);
                harness.step().await;
            }
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn exhaustion_preserves_fullscreen_mode_and_allocation() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            let off_center = PixelRect::new(60, 55, 1100, 730);
            for _ in 0..7 {
                harness.core.advance(Duration::from_millis(210)).await;
                harness.windows.move_externally(window_id(), off_center);
                harness.notification(settled(off_center));
                harness.clock();
                harness.step().await;
            }
            assert_eq!(harness.windows.frame(window_id()), off_center);
            assert_eq!(fullscreen_entry(&harness.latest).0, AREA);
            assert_eq!(
                harness.latest.windows[&window_id()].display_mode,
                DisplayMode::Fullscreen
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn published_mode_exit_then_reentry_restarts_fullscreen_sizing() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.move_externally(window_id(), SMALLER);
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), CENTERED);

            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step().await;
            assert_ne!(
                harness.latest.windows[&window_id()].display_mode,
                DisplayMode::Fullscreen
            );
            harness.handle().handle_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
            harness.step().await;
            assert_eq!(
                harness.latest.windows[&window_id()].display_mode,
                DisplayMode::Fullscreen
            );
            assert_eq!(
                harness.windows.frame(window_id()),
                fullscreen_entry(&harness.latest).0
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn changed_allocation_restarts_sizing_when_limits_keep_the_fitted_rectangle_equal() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            report_maximum_limits(&mut harness, 1100.0, 730.0).await;
            assert_eq!(fullscreen_entry(&harness.latest).0, CENTERED);

            harness.core.advance(Duration::from_millis(210)).await;
            let observed = PixelRect::new(57, 56, 1000, 680);
            harness.windows.move_externally(window_id(), observed);
            harness.notification(settled(observed));
            harness.clock();
            assert_eq!(
                harness.windows.frame(window_id()),
                PixelRect::new(100, 70, 1000, 680)
            );

            let mut monitor = primary_monitor();
            monitor.work_area = PixelRect::new(10, 30, 1180, 760);
            harness
                .handle()
                .apply_monitors(vec![monitor.clone()], monitor.handle);
            harness.step().await;
            assert_eq!(fullscreen_entry(&harness.latest).0, monitor.work_area);
            assert_eq!(harness.windows.frame(window_id()), monitor.work_area);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn old_smaller_observation_cannot_replace_a_pending_new_destination() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.move_externally(window_id(), SMALLER);
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), CENTERED);
            harness.step().await;

            harness.core.advance(Duration::from_millis(210)).await;
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            let mut monitor = primary_monitor();
            monitor.work_area = PixelRect::new(50, 20, 1100, 780);
            harness
                .handle()
                .apply_monitors(vec![monitor.clone()], monitor.handle);
            harness.step().await;
            assert_eq!(fullscreen_entry(&harness.latest).0, monitor.work_area);
            assert_eq!(harness.windows.frame(window_id()), CENTERED);

            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), monitor.work_area);
            assert_eq!(fullscreen_entry(&harness.latest).0, monitor.work_area);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn identical_limits_preserve_local_center_while_effective_change_restarts_sizing() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            report_maximum_limits(&mut harness, 1300.0, 900.0).await;
            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.move_externally(window_id(), SMALLER);
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), CENTERED);

            for iteration in 0..3 {
                report_maximum_limits(&mut harness, 1300.0, 900.0).await;
                harness
                    .handle()
                    .set_window_title(window_id(), format!("Constraint publication {iteration}"));
                harness.step().await;
                assert_eq!(harness.windows.frame(window_id()), CENTERED);
            }

            report_maximum_limits(&mut harness, 1250.0, 900.0).await;
            assert_eq!(fullscreen_entry(&harness.latest).0, AREA);
            assert_eq!(harness.windows.frame(window_id()), AREA);
            harness.core.advance(Duration::from_millis(210)).await;
            let smaller = PixelRect::new(7, 31, 1120, 740);
            harness.windows.move_externally(window_id(), smaller);
            harness.notification(settled(smaller));
            harness.clock();
            assert_eq!(
                harness.windows.frame(window_id()),
                PixelRect::new(40, 40, 1120, 740)
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unchanged_monitor_allocation_preserves_local_center_and_changed_allocation_restarts_sizing()
 {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            harness.core.advance(Duration::from_millis(210)).await;
            harness.windows.move_externally(window_id(), SMALLER);
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), CENTERED);

            let mut unchanged = primary_monitor();
            unchanged.device_name = "Primary refreshed".into();
            harness
                .handle()
                .apply_monitors(vec![unchanged.clone()], unchanged.handle);
            harness.step().await;
            assert_eq!(fullscreen_entry(&harness.latest).0, AREA);
            assert_eq!(harness.windows.frame(window_id()), CENTERED);

            let mut changed = primary_monitor();
            changed.work_area = PixelRect::new(20, 20, 1180, 780);
            harness
                .handle()
                .apply_monitors(vec![changed.clone()], changed.handle);
            harness.step().await;
            assert_eq!(fullscreen_entry(&harness.latest).0, changed.work_area);
            assert_eq!(harness.windows.frame(window_id()), changed.work_area);
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppressed_and_movement_blocked_observations_do_not_select_fallback() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            harness.windows.move_externally(window_id(), SMALLER);
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), SMALLER);

            harness.core.advance(Duration::from_millis(210)).await;
            harness.notification(WindowNotification::MovementStarted { pid: PROCESS_ID });
            harness.windows.move_externally(window_id(), SMALLER);
            harness.notification(settled(SMALLER));
            harness.clock();
            assert_eq!(harness.windows.frame(window_id()), SMALLER);
            harness.notification(WindowNotification::MovementStopped { pid: PROCESS_ID });
            harness.clock();
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn fallback_centers_in_the_published_work_area_with_reserved_margins() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen(
                "return { reserved_area = function() return { top = 100, bottom = 50 } end }",
            )
            .await;
            assert_eq!(
                fullscreen_entry(&harness.latest).0,
                PixelRect::new(0, 120, 1200, 630)
            );
            harness.core.advance(Duration::from_millis(210)).await;
            let smaller = PixelRect::new(7, 131, 1100, 580);
            harness.windows.move_externally(window_id(), smaller);
            harness.notification(settled(smaller));
            harness.clock();
            assert_eq!(
                harness.windows.frame(window_id()),
                PixelRect::new(50, 145, 1100, 580)
            );
            harness.shutdown().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn eligible_aligned_smaller_observation_reports_limits_before_core_fits() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let mut harness = running_fullscreen("return {}").await;
            harness.core.advance(Duration::from_millis(210)).await;
            let smaller = PixelRect::new(0, 20, 1100, 730);
            harness.windows.move_externally(window_id(), smaller);
            harness.notification(WindowNotification::ImmediateMovementObserved(
                MovementObservation {
                    id: window_id(),
                    pid: PROCESS_ID,
                    rect: Some(smaller),
                    minimized: Some(false),
                    native_fullscreen: Some(false),
                    corner_radius: None,
                    read_started_at: Instant::now(),
                },
            ));
            harness.step().await;
            let (_, immediate_limits) = fullscreen_entry(&harness.latest);
            assert!(immediate_limits.max_width.is_none());
            assert!(immediate_limits.min_width.is_none());

            for route in ["timed settlement", "untimed settlement", "inventory"] {
                let mut harness = running_fullscreen("return {}").await;
                harness.core.advance(Duration::from_millis(210)).await;
                harness.windows.move_externally(window_id(), smaller);
                let window = observed_window(window_id(), smaller);
                let app = AppObservation::new(
                    PROCESS_ID,
                    vec![window.clone()],
                    [(window_id(), window)].into(),
                    [window_id()].into(),
                    Instant::now(),
                );
                let notification = if route == "inventory" {
                    WindowNotification::AppWindows(app)
                } else {
                    WindowNotification::PostMovementGeometryObserved { app }
                };
                harness.notification(notification);
                harness.step().await;
                let (rectangle, limits) = fullscreen_entry(&harness.latest);
                assert_eq!(rectangle, CENTERED, "{route}");
                assert_eq!(
                    limits.max_width,
                    Some(FractionalLength::new(1100.0)),
                    "{route}"
                );
                assert_eq!(
                    limits.max_height,
                    Some(FractionalLength::new(730.0)),
                    "{route}"
                );
                assert_eq!(harness.windows.frame(window_id()), CENTERED, "{route}");
                harness.shutdown().await;
            }

            assert_eq!(harness.windows.frame(window_id()).width().value(), 1100);
            assert_eq!(
                harness.latest.windows[&window_id()].display_mode,
                DisplayMode::Fullscreen
            );
            harness.shutdown().await;
        })
        .await;
}
