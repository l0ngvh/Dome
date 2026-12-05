use crate::tests::fixtures::{TestDome, window_in};
use crate::{
    DisplayMode, FractionalLength, LimitObservation, LimitUpdate, Logical, MonitorHandle,
    MonitorLayout, Physical, PixelRect, PublishedState, ReportedMonitor, SizeLimits, UnitKind,
    WindowHandle,
};

fn fullscreen_entry<U: UnitKind>(
    state: &PublishedState<U>,
    window: WindowHandle,
) -> (PixelRect<U>, SizeLimits<U>) {
    assert_eq!(
        state.windows[&window].display_mode,
        Some(DisplayMode::Fullscreen)
    );
    let layout = state
        .monitors
        .iter()
        .map(|monitor| &monitor.layout)
        .find(|layout| matches!(layout, MonitorLayout::Fullscreen { window: covering, .. } if *covering == window))
        .expect("fullscreen window reserves its monitor");
    match layout {
        MonitorLayout::Fullscreen {
            rectangle, limits, ..
        } => (*rectangle, *limits),
        MonitorLayout::Tiled { .. } => unreachable!(),
    }
}

fn start<U: UnitKind>() -> (TestDome<U>, WindowHandle) {
    let work_area = PixelRect::new(0, 0, 100, 80);
    let mut dome = TestDome::boot("return {}", None, work_area);
    let window = dome.open(window_in("fullscreen", work_area));
    dome.set_fullscreen(window);
    (dome, window)
}

fn ordinary_limits_fit<U: UnitKind + PartialEq>() {
    let (mut dome, window) = start::<U>();
    assert_eq!(
        fullscreen_entry(&dome.published_state(), window),
        (
            PixelRect::new(0, 0, 100, 80),
            crate::core::test_harness::no_size_limits()
        )
    );

    let observation = LimitObservation {
        min_width: LimitUpdate::Set(FractionalLength::new(20.0)),
        min_height: LimitUpdate::Set(FractionalLength::new(10.0)),
        max_width: LimitUpdate::Set(FractionalLength::new(79.6)),
        max_height: LimitUpdate::Set(FractionalLength::new(60.4)),
    };
    dome.set_constraint(window, observation);
    let state = dome.published_state();
    let (rectangle, limits) = fullscreen_entry(&state, window);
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
    assert_eq!(state.monitors[0].work_area, PixelRect::new(0, 0, 100, 80));

    dome.set_constraint(
        window,
        LimitObservation {
            min_width: LimitUpdate::Set(FractionalLength::new(120.0)),
            min_height: LimitUpdate::Set(FractionalLength::new(90.0)),
            ..Default::default()
        },
    );
    let (rectangle, limits) = fullscreen_entry(&dome.published_state(), window);
    assert_eq!(rectangle, PixelRect::new(0, 0, 100, 80));
    assert_eq!(limits.min_width, Some(FractionalLength::new(120.0)));
    assert_eq!(limits.max_width, limits.min_width);
    assert_eq!(limits.min_height, Some(FractionalLength::new(90.0)));
    assert_eq!(limits.max_height, limits.min_height);

    dome.set_constraint(window, observation);
    assert_eq!(
        fullscreen_entry(&dome.published_state(), window).0,
        PixelRect::new(10, 10, 80, 60)
    );
    dome.set_constraint(
        window,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(15.0)),
            max_height: LimitUpdate::Set(FractionalLength::new(5.0)),
            ..Default::default()
        },
    );
    let (rectangle, limits) = fullscreen_entry(&dome.published_state(), window);
    assert_eq!(rectangle, PixelRect::new(42, 37, 15, 5));
    assert_eq!(limits.min_width, Some(FractionalLength::new(15.0)));
    assert_eq!(limits.min_height, Some(FractionalLength::new(5.0)));

    dome.set_constraint(
        window,
        LimitObservation {
            min_width: LimitUpdate::Cleared,
            min_height: LimitUpdate::Cleared,
            max_width: LimitUpdate::Cleared,
            max_height: LimitUpdate::Cleared,
        },
    );
    assert_eq!(
        fullscreen_entry(&dome.published_state(), window),
        (
            PixelRect::new(0, 0, 100, 80),
            crate::core::test_harness::no_size_limits()
        )
    );
}

#[test]
fn logical_fullscreen_fits_and_publishes_effective_ordinary_limits() {
    ordinary_limits_fit::<Logical>();
}

#[test]
fn physical_fullscreen_fits_and_publishes_effective_ordinary_limits() {
    ordinary_limits_fit::<Physical>();
}

#[test]
fn constraint_changes_are_published_even_when_the_rectangle_does_not_change() {
    let (mut dome, window) = start::<Logical>();
    let before = fullscreen_entry(&dome.published_state(), window);
    let observation = LimitObservation {
        min_width: LimitUpdate::Set(FractionalLength::new(10.0)),
        max_width: LimitUpdate::Set(FractionalLength::new(200.0)),
        ..Default::default()
    };
    dome.set_constraint(window, observation);
    let changed = fullscreen_entry(&dome.published_state(), window);
    assert_eq!(changed.0, before.0);
    assert_ne!(changed.1, before.1);
    assert_eq!(changed.1.min_width, Some(FractionalLength::new(10.0)));
    assert_eq!(changed.1.max_width, Some(FractionalLength::new(200.0)));

    dome.set_constraint(window, observation);
    dome.set_title(window, "unrelated publication");
    assert_eq!(fullscreen_entry(&dome.published_state(), window), changed);
    dome.set_constraint(window, LimitObservation::default());
    assert_eq!(fullscreen_entry(&dome.published_state(), window), changed);
    dome.unset_fullscreen(window);
    assert_eq!(
        dome.published_state().windows[&window].display_mode,
        Some(DisplayMode::Tiling)
    );
    dome.set_fullscreen(window);
    assert_eq!(fullscreen_entry(&dome.published_state(), window), changed);
}

#[test]
fn reserved_allocation_centers_known_limits_without_changing_monitor_bounds() {
    let work_area = PixelRect::<Logical>::new(0, 0, 100, 80);
    let mut dome = TestDome::boot(
        "return { reserved_area = function() return { top = 10, left = 20 } end }",
        None,
        work_area,
    );
    let window = dome.open(window_in("fullscreen", work_area));
    dome.set_fullscreen(window);
    dome.set_constraint(
        window,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(60.0)),
            max_height: LimitUpdate::Set(FractionalLength::new(50.0)),
            ..Default::default()
        },
    );
    let state = dome.published_state();
    assert_eq!(
        fullscreen_entry(&state, window).0,
        PixelRect::new(30, 20, 60, 50)
    );
    assert_eq!(state.monitors[0].work_area, PixelRect::new(20, 10, 80, 70));
    assert_eq!(
        state.monitors[0].bounds,
        PixelRect::new(0, 0, 100, 80).to_dimension()
    );
}

#[test]
fn topology_geometry_changes_clear_ordinary_limits_including_minimized_windows() {
    for change in ["bounds", "work_area", "scale", "added_monitor", "minimized"] {
        let (mut dome, window) = start::<Logical>();
        dome.set_constraint(
            window,
            LimitObservation {
                min_width: LimitUpdate::Set(FractionalLength::new(20.0)),
                max_width: LimitUpdate::Set(FractionalLength::new(80.0)),
                max_height: LimitUpdate::Set(FractionalLength::new(60.0)),
                ..Default::default()
            },
        );
        assert_eq!(
            fullscreen_entry(&dome.published_state(), window).0,
            PixelRect::new(10, 10, 80, 60)
        );
        if change == "minimized" {
            dome.minimize(window);
            assert!(dome.published_state().windows[&window].minimized);
        }
        let mut primary = reported::<Logical>("primary", 0);
        let mut monitors = Vec::new();
        match change {
            "bounds" | "minimized" => {
                primary.work_area = PixelRect::new(-20, 30, 200, 100);
                primary.bounds = primary.work_area.to_dimension();
            }
            "work_area" => primary.work_area = PixelRect::new(0, 20, 100, 60),
            "scale" => primary.scale = Some(2.0),
            "added_monitor" => monitors.push(reported("secondary", 1)),
            _ => unreachable!(),
        }
        let allocation = primary.work_area;
        monitors.insert(0, primary);
        dome.apply_reported_monitors(monitors, MonitorHandle::new(0));
        if change == "minimized" {
            dome.set_fullscreen_after_restore(window);
        }
        let state = dome.published_state();
        assert_eq!(
            fullscreen_entry(&state, window),
            (allocation, crate::core::test_harness::no_size_limits()),
            "{change}"
        );
        assert_eq!(state.monitors[0].work_area, allocation, "{change}");
    }
}

#[test]
fn identical_topology_metadata_and_primary_changes_preserve_ordinary_limits() {
    let (mut dome, window) = start::<Logical>();
    let primary = reported::<Logical>("primary", 0);
    let secondary = reported::<Logical>("secondary", 1);
    dome.apply_reported_monitors(vec![primary.clone(), secondary.clone()], primary.handle);
    dome.set_constraint(
        window,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(80.0)),
            max_height: LimitUpdate::Set(FractionalLength::new(60.0)),
            ..Default::default()
        },
    );
    let expected = fullscreen_entry(&dome.published_state(), window);
    assert_eq!(expected.0, PixelRect::new(10, 10, 80, 60));
    dome.apply_reported_monitors(vec![primary.clone(), secondary.clone()], primary.handle);
    assert_eq!(fullscreen_entry(&dome.published_state(), window), expected);
    let mut renamed = primary;
    renamed.device_name = "renamed".into();
    renamed.cg_display_id = Some(99);
    dome.apply_reported_monitors(vec![renamed.clone(), secondary.clone()], renamed.handle);
    assert_eq!(fullscreen_entry(&dome.published_state(), window), expected);
    dome.apply_reported_monitors(vec![renamed, secondary.clone()], secondary.handle);
    assert_eq!(fullscreen_entry(&dome.published_state(), window), expected);
}

fn reported<U: UnitKind>(name: &str, id: isize) -> ReportedMonitor<U> {
    let rectangle = PixelRect::new(0, 0, 100, 80);
    ReportedMonitor {
        handle: MonitorHandle::new(id),
        device_name: name.into(),
        bounds: rectangle.to_dimension(),
        work_area: rectangle,
        scale: Some(1.0),
        cg_display_id: None,
        gdi_device: None,
    }
}
