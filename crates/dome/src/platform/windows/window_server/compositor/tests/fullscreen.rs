use super::*;
use crate::action::ToggleTarget;

const SMALLER: PixelRect<Physical> = PixelRect::new(40, 60, 700, 500);
const CENTERED: PixelRect<Physical> = PixelRect::new(450, 250, 700, 500);

fn fullscreen_entry(
    fixture: &CoreCompositor,
    id: WindowHandle,
) -> (PixelRect<Physical>, SizeLimits<Physical>) {
    super::fullscreen_placement(fixture.scene.publication().unwrap(), id)
        .expect("published fullscreen entry")
}

async fn enter_limited_fullscreen(fixture: &mut CoreCompositor) -> WindowHandle {
    let id = fixture.admit().await;
    fixture.windows.set_maximum_size(id, (900, 640));
    fixture.windows.take_placements();
    fixture
        .action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        })
        .await;
    assert_eq!(
        fixture.scene.publication().unwrap().windows[&id].display_mode,
        DisplayMode::Fullscreen
    );
    assert!(fixture.windows.take_placements().contains(&(id, AREA)));
    id
}

async fn settle_location(fixture: &mut CoreCompositor, id: WindowHandle) {
    fixture
        .consume_native_event(NativeEvent::LocationChanged {
            hwnd_id: id,
            observed_at: fixture.now,
        })
        .await;
    fixture.deliver_native_notifications().await;
    fixture.receive_publication(|_| {}).await;
    fixture.advance(Duration::from_millis(110));
    fixture.consume_elapsed_native_events().await;
    fixture.deliver_native_notifications().await;
    fixture.receive_publication(|_| {}).await;
}

#[tokio::test(flavor = "current_thread")]
async fn unexplained_smaller_fullscreen_is_centered_without_changing_core_intent() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut fixture).await;
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.windows.external_move(id, SMALLER);
        fixture.windows.take_placements();

        settle_location(&mut fixture, id).await;

        assert_eq!(
            fullscreen_entry(&fixture, id),
            (AREA, dome_core::test_harness::no_size_limits())
        );
        assert_eq!(fixture.windows.frame(id), CENTERED);
        fixture.windows.take_placements();

        for _ in 0..2 {
            settle_location(&mut fixture, id).await;
        }
        assert_eq!(
            fullscreen_entry(&fixture, id),
            (AREA, dome_core::test_harness::no_size_limits())
        );
        assert_eq!(fixture.windows.frame(id), CENTERED);
        assert!(fixture.windows.take_placements().is_empty());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn settled_fullscreen_read_forwards_limits_and_centers_the_native_result() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut fixture).await;
        fixture.windows.set_constraints(
            id,
            LimitObservation {
                max_width: LimitUpdate::Set(FractionalLength::new(900.0)),
                max_height: LimitUpdate::Set(FractionalLength::new(640.0)),
                ..Default::default()
            },
        );
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.windows.external_move(id, SMALLER);
        fixture.windows.take_placements();

        settle_location(&mut fixture, id).await;

        let (rectangle, limits) = fullscreen_entry(&fixture, id);
        assert_eq!(rectangle, CENTERED);
        assert_eq!(limits.max_width, Some(FractionalLength::new(900.0)));
        assert_eq!(limits.max_height, Some(FractionalLength::new(640.0)));
        assert_eq!(fixture.windows.frame(id), CENTERED);
        assert!(
            fixture
                .windows
                .take_placements()
                .iter()
                .all(|(window, frame)| *window != id || *frame == CENTERED)
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn limit_change_and_mode_cycle_restart_submission_after_local_centering() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut fixture).await;
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.windows.external_move(id, SMALLER);
        fixture.windows.take_placements();
        settle_location(&mut fixture, id).await;
        assert_eq!(fixture.windows.frame(id), CENTERED);
        fixture.windows.take_placements();

        let minimum_width = FractionalLength::new(100.0);
        fixture
            .notify(WindowNotification::ConstraintsChanged {
                window_id: id,
                constraints: LimitObservation {
                    min_width: LimitUpdate::Set(minimum_width),
                    ..Default::default()
                },
            })
            .await;
        assert_eq!(
            fullscreen_entry(&fixture, id).1.min_width,
            Some(minimum_width)
        );
        assert!(fixture.windows.take_placements().contains(&(id, AREA)));

        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.windows.external_move(id, SMALLER);
        settle_location(&mut fixture, id).await;
        assert_eq!(fixture.windows.frame(id), CENTERED);
        fixture.windows.take_placements();

        for expected_mode in [DisplayMode::Tiling, DisplayMode::Fullscreen] {
            fixture
                .action(Action::Toggle {
                    target: ToggleTarget::Fullscreen,
                })
                .await;
            assert_eq!(
                fixture.scene.publication().unwrap().windows[&id].display_mode,
                expected_mode
            );
            assert!(fixture.windows.take_placements().contains(&(id, AREA)));
        }

        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.windows.external_move(id, SMALLER);
        settle_location(&mut fixture, id).await;
        assert_eq!(fixture.windows.frame(id), CENTERED);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn fullscreen_centering_waits_for_submission_suppression() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut fixture).await;
        fixture.windows.external_move(id, SMALLER);
        fixture.windows.take_placements();

        fixture
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: fixture.now,
            })
            .await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        fixture.advance(Duration::from_millis(110));
        fixture.consume_elapsed_native_events().await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), SMALLER);
        assert!(fixture.windows.take_placements().is_empty());

        advance_core(&mut fixture, Duration::from_millis(100)).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), CENTERED);
        assert!(fixture.windows.take_placements().contains(&(id, CENTERED)));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn fullscreen_centering_waits_for_drag_end_read_completion() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut fixture).await;
        fixture.windows.set_constraints(
            id,
            LimitObservation {
                max_width: LimitUpdate::Set(FractionalLength::new(900.0)),
                max_height: LimitUpdate::Set(FractionalLength::new(640.0)),
                ..Default::default()
            },
        );
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.windows.external_move(id, SMALLER);
        fixture.windows.take_placements();

        fixture
            .consume_native_event(NativeEvent::MoveSizeStart(id))
            .await;
        fixture.deliver_native_notifications().await;
        fixture
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: fixture.now,
            })
            .await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), SMALLER);
        assert!(fixture.windows.take_placements().is_empty());

        fixture
            .consume_native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: fixture.now,
            })
            .await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;

        assert_eq!(fixture.windows.frame(id), CENTERED);
        let placements = fixture.windows.take_placements();
        assert!(placements.contains(&(id, CENTERED)));
        assert!(
            placements
                .iter()
                .all(|(window, frame)| *window != id || *frame == CENTERED)
        );
        let (rectangle, limits) = fullscreen_entry(&fixture, id);
        assert_eq!(rectangle, CENTERED);
        assert_eq!(limits.max_width, Some(FractionalLength::new(900.0)));
        assert_eq!(limits.max_height, Some(FractionalLength::new(640.0)));
        fixture.shutdown().await;
    })
    .await;
}
