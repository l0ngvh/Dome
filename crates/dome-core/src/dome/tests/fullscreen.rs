use super::{boot, insert, monitor};
use crate::tests::fixtures::owner::TestOwner;
use crate::{
    CoreHandle, DisplayMode, DomeUpdate, FractionalLength, LimitObservation, LimitUpdate, Logical,
    MonitorHandle, Physical, PixelRect, SizeLimits, UnitKind, WindowHandle, WorkspaceEntry,
};
use std::rc::Rc;

fn fullscreen_entry<U: UnitKind>(
    update: &DomeUpdate<U>,
    window: WindowHandle,
) -> (PixelRect<U>, SizeLimits<U>) {
    assert_eq!(
        update.state.windows[&window].display_mode,
        DisplayMode::Fullscreen
    );
    let workspace = update
        .state
        .workspaces
        .iter()
        .find(|workspace| workspace.fullscreen == Some(window))
        .expect("fullscreen window reserves its workspace");
    let entry = workspace
        .layout
        .iter()
        .find(|(handle, _)| *handle == window)
        .unwrap();
    match &entry.1 {
        WorkspaceEntry::Fullscreen { rectangle, limits } => (*rectangle, *limits),
        other => panic!("expected fullscreen entry, got {other:?}"),
    }
}

async fn start<U: UnitKind>(source: &str) -> (TestOwner<U>, CoreHandle<U>, WindowHandle) {
    let (core, handle) = boot::<U>(source, Rc::default()).await;
    let mut running = TestOwner::new(core, handle.clone());
    running.publications().await;
    let window = insert(&handle, 1, "fullscreen");
    handle.set_fullscreen(window, false);
    running.poll_pending().await;
    (running, handle, window)
}

async fn ordinary_limits_fit<U: UnitKind + PartialEq>() {
    let (mut running, handle, window) = start::<U>("return {}").await;
    for update in running.publications().await {
        assert_eq!(
            fullscreen_entry(&update, window),
            (PixelRect::new(0, 0, 100, 80), SizeLimits::none())
        );
    }

    let observation = LimitObservation {
        min_width: LimitUpdate::Set(FractionalLength::new(20.0)),
        min_height: LimitUpdate::Set(FractionalLength::new(10.0)),
        max_width: LimitUpdate::Set(FractionalLength::new(79.6)),
        max_height: LimitUpdate::Set(FractionalLength::new(60.4)),
    };
    handle.set_window_constraint(window, observation);
    running.poll_pending().await;
    for update in running.publications().await {
        let (rectangle, limits) = fullscreen_entry(&update, window);
        assert_eq!(rectangle, PixelRect::new(10, 10, 80, 60));
        assert_eq!(
            limits,
            SizeLimits {
                min_width: Some(FractionalLength::new(20.0)),
                min_height: Some(FractionalLength::new(10.0)),
                max_width: Some(FractionalLength::new(79.6)),
                max_height: Some(FractionalLength::new(60.4)),
            }
        );
        assert_eq!(
            update.state.monitors[0].work_area,
            PixelRect::new(0, 0, 100, 80)
        );
    }

    handle.set_window_constraint(
        window,
        LimitObservation {
            min_width: LimitUpdate::Set(FractionalLength::new(120.0)),
            min_height: LimitUpdate::Set(FractionalLength::new(90.0)),
            ..Default::default()
        },
    );
    running.poll_pending().await;
    for update in running.publications().await {
        let (rectangle, limits) = fullscreen_entry(&update, window);
        assert_eq!(rectangle, PixelRect::new(0, 0, 100, 80));
        assert_eq!(limits.min_width, Some(FractionalLength::new(120.0)));
        assert_eq!(limits.max_width, limits.min_width);
        assert_eq!(limits.min_height, Some(FractionalLength::new(90.0)));
        assert_eq!(limits.max_height, limits.min_height);
    }

    handle.set_window_constraint(window, observation);
    running.poll_pending().await;
    for update in running.publications().await {
        assert_eq!(
            fullscreen_entry(&update, window).0,
            PixelRect::new(10, 10, 80, 60)
        );
    }
    handle.set_window_constraint(
        window,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(15.0)),
            max_height: LimitUpdate::Set(FractionalLength::new(5.0)),
            ..Default::default()
        },
    );
    running.poll_pending().await;
    for update in running.publications().await {
        let (rectangle, limits) = fullscreen_entry(&update, window);
        assert_eq!(rectangle, PixelRect::new(42, 37, 15, 5));
        assert_eq!(limits.min_width, Some(FractionalLength::new(15.0)));
        assert_eq!(limits.min_height, Some(FractionalLength::new(5.0)));
    }
    handle.set_window_constraint(
        window,
        LimitObservation {
            min_width: LimitUpdate::Cleared,
            min_height: LimitUpdate::Cleared,
            max_width: LimitUpdate::Cleared,
            max_height: LimitUpdate::Cleared,
        },
    );
    running.poll_pending().await;
    for update in running.publications().await {
        assert_eq!(
            fullscreen_entry(&update, window),
            (PixelRect::new(0, 0, 100, 80), SizeLimits::none())
        );
    }
    running.stop().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn logical_fullscreen_fits_and_publishes_effective_ordinary_limits() {
    ordinary_limits_fit::<Logical>().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn physical_fullscreen_fits_and_publishes_effective_ordinary_limits() {
    ordinary_limits_fit::<Physical>().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn constraint_changes_are_published_even_when_the_rectangle_does_not_change() {
    let (mut running, handle, window) = start::<Logical>("return {}").await;
    let before = fullscreen_entry(&running.publications().await[0], window);
    let observation = LimitObservation {
        min_width: LimitUpdate::Set(FractionalLength::new(10.0)),
        max_width: LimitUpdate::Set(FractionalLength::new(200.0)),
        ..Default::default()
    };
    handle.set_window_constraint(window, observation);
    running.poll_pending().await;
    let changed = fullscreen_entry(&running.publications().await[0], window);
    assert_eq!(changed.0, before.0);
    assert_ne!(changed.1, before.1);
    assert_eq!(changed.1.min_width, Some(FractionalLength::new(10.0)));
    assert_eq!(changed.1.max_width, Some(FractionalLength::new(200.0)));

    handle.set_window_constraint(window, observation);
    handle.set_window_title(window, "unrelated publication".into());
    running.poll_pending().await;
    assert_eq!(
        fullscreen_entry(&running.publications().await[0], window),
        changed
    );
    handle.set_window_constraint(window, LimitObservation::default());
    running.poll_pending().await;
    assert_eq!(
        fullscreen_entry(&running.publications().await[0], window),
        changed
    );
    handle.unset_fullscreen(window);
    running.poll_pending().await;
    assert_eq!(
        running.publications().await[0].state.windows[&window].display_mode,
        DisplayMode::Tiling
    );
    handle.set_fullscreen(window, false);
    running.poll_pending().await;
    assert_eq!(
        fullscreen_entry(&running.publications().await[0], window),
        changed
    );
    running.stop().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn reserved_allocation_centers_known_limits_without_changing_monitor_bounds() {
    let (mut running, handle, window) = start::<Logical>(
        "return { reserved_area = function() return { top = 10, left = 20 } end }",
    )
    .await;
    handle.set_window_constraint(
        window,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(60.0)),
            max_height: LimitUpdate::Set(FractionalLength::new(50.0)),
            ..Default::default()
        },
    );
    running.poll_pending().await;
    for update in running.publications().await {
        assert_eq!(
            fullscreen_entry(&update, window).0,
            PixelRect::new(30, 20, 60, 50)
        );
        assert_eq!(
            update.state.monitors[0].work_area,
            PixelRect::new(20, 10, 80, 70)
        );
        assert_eq!(
            update.state.monitors[0].bounds,
            PixelRect::new(0, 0, 100, 80).to_dimension()
        );
    }
    running.stop().await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn topology_geometry_changes_clear_ordinary_limits_including_minimized_windows() {
    tokio::task::LocalSet::new()
        .run_until(async {
            for change in ["bounds", "work_area", "scale", "added_monitor", "minimized"] {
                let (mut running, handle, window) = start::<Logical>("return {}").await;
                handle.set_window_constraint(
                    window,
                    LimitObservation {
                        min_width: LimitUpdate::Set(FractionalLength::new(20.0)),
                        max_width: LimitUpdate::Set(FractionalLength::new(80.0)),
                        max_height: LimitUpdate::Set(FractionalLength::new(60.0)),
                        ..Default::default()
                    },
                );
                running.poll_pending().await;
                assert_eq!(
                    fullscreen_entry(&running.publications().await[0], window).0,
                    PixelRect::new(10, 10, 80, 60)
                );
                if change == "minimized" {
                    handle.window_minimized(window);
                    running.poll_pending().await;
                    assert!(running.publications().await[0].state.windows[&window].minimized);
                }
                let mut primary = monitor::<Logical>("primary", 0);
                let mut monitors = Vec::new();
                match change {
                    "bounds" | "minimized" => {
                        primary.work_area = PixelRect::new(-20, 30, 200, 100);
                        primary.bounds = primary.work_area.to_dimension();
                    }
                    "work_area" => primary.work_area = PixelRect::new(0, 20, 100, 60),
                    "scale" => primary.scale = Some(2.0),
                    "added_monitor" => monitors.push(monitor("secondary", 1)),
                    _ => unreachable!(),
                }
                let allocation = primary.work_area;
                monitors.insert(0, primary);
                handle.apply_monitors(monitors, MonitorHandle::new(0));
                running.poll_pending().await;
                running.publications().await;
                if change == "minimized" {
                    handle.set_fullscreen(window, true);
                    running.poll_pending().await;
                }
                for update in running.publications().await {
                    assert_eq!(
                        fullscreen_entry(&update, window),
                        (allocation, SizeLimits::none()),
                        "{change}"
                    );
                    assert_eq!(update.state.monitors[0].work_area, allocation, "{change}");
                }
                running.stop().await;
            }
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn identical_topology_metadata_and_primary_changes_preserve_ordinary_limits() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let (mut running, handle, window) = start::<Logical>("return {}").await;
            let primary = monitor::<Logical>("primary", 0);
            let secondary = monitor::<Logical>("secondary", 1);
            handle.apply_monitors(vec![primary.clone(), secondary.clone()], primary.handle);
            running.poll_pending().await;
            running.publications().await;
            handle.set_window_constraint(
                window,
                LimitObservation {
                    max_width: LimitUpdate::Set(FractionalLength::new(80.0)),
                    max_height: LimitUpdate::Set(FractionalLength::new(60.0)),
                    ..Default::default()
                },
            );
            running.poll_pending().await;
            let expected = fullscreen_entry(&running.publications().await[0], window);
            assert_eq!(expected.0, PixelRect::new(10, 10, 80, 60));
            handle.apply_monitors(vec![primary.clone(), secondary.clone()], primary.handle);
            running.poll_pending().await;
            assert_eq!(
                fullscreen_entry(&running.publications().await[0], window),
                expected
            );
            let mut renamed = primary;
            renamed.device_name = "renamed".into();
            renamed.cg_display_id = Some(99);
            handle.apply_monitors(vec![renamed.clone(), secondary.clone()], renamed.handle);
            running.poll_pending().await;
            assert_eq!(
                fullscreen_entry(&running.publications().await[0], window),
                expected
            );
            handle.apply_monitors(vec![renamed, secondary.clone()], secondary.handle);
            running.poll_pending().await;
            assert_eq!(
                fullscreen_entry(&running.publications().await[0], window),
                expected
            );
            running.stop().await;
        })
        .await;
}
