use super::*;
use crate::action::ToggleTarget;

const SMALLER: PixelRect<Physical> = PixelRect::new(40, 60, 700, 500);
const CENTERED: PixelRect<Physical> = PixelRect::new(450, 250, 700, 500);

fn fullscreen_entry(
    owner: &CoreCompositor,
    id: WindowHandle,
) -> (PixelRect<Physical>, SizeLimits<Physical>) {
    owner
        .scene
        .logical()
        .unwrap()
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.layout)
        .find_map(|(window, entry)| match entry {
            WorkspaceEntry::Fullscreen { rectangle, limits } if *window == id => {
                Some((*rectangle, *limits))
            }
            _ => None,
        })
        .expect("published fullscreen entry")
}

async fn enter_limited_fullscreen(owner: &mut CoreCompositor) -> WindowHandle {
    let id = owner.admit().await;
    owner.windows.set_maximum_size(id, (900, 640));
    owner.windows.take_placements();
    owner
        .action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        })
        .await;
    assert_eq!(
        owner.scene.logical().unwrap().windows[&id].display_mode,
        DisplayMode::Fullscreen
    );
    assert!(owner.windows.take_placements().contains(&(id, AREA)));
    id
}

async fn settle_location(owner: &mut CoreCompositor, id: WindowHandle) {
    owner
        .consume_native_event(NativeEvent::LocationChanged {
            hwnd_id: id,
            observed_at: Instant::now(),
        })
        .await;
    owner.deliver_native_notifications().await;
    owner.receive_publication(|_| {}).await;
    owner.core.advance(Duration::from_millis(110)).await;
    owner.consume_elapsed_native_events().await;
    owner.deliver_native_notifications().await;
    owner.receive_publication(|_| {}).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unexplained_smaller_fullscreen_is_centered_without_changing_core_intent() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut owner).await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, SMALLER);
        owner.windows.take_placements();

        settle_location(&mut owner, id).await;

        assert_eq!(fullscreen_entry(&owner, id), (AREA, SizeLimits::none()));
        assert_eq!(owner.windows.frame(id), CENTERED);
        owner.windows.take_placements();

        for _ in 0..2 {
            settle_location(&mut owner, id).await;
        }
        assert_eq!(fullscreen_entry(&owner, id), (AREA, SizeLimits::none()));
        assert_eq!(owner.windows.frame(id), CENTERED);
        assert!(owner.windows.take_placements().is_empty());
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn settled_fullscreen_read_forwards_limits_and_centers_the_native_result() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut owner).await;
        owner.windows.set_constraints(
            id,
            LimitObservation {
                max_width: LimitUpdate::Set(FractionalLength::new(900.0)),
                max_height: LimitUpdate::Set(FractionalLength::new(640.0)),
                ..Default::default()
            },
        );
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, SMALLER);
        owner.windows.take_placements();

        settle_location(&mut owner, id).await;

        let (rectangle, limits) = fullscreen_entry(&owner, id);
        assert_eq!(rectangle, CENTERED);
        assert_eq!(limits.max_width, Some(FractionalLength::new(900.0)));
        assert_eq!(limits.max_height, Some(FractionalLength::new(640.0)));
        assert_eq!(owner.windows.frame(id), CENTERED);
        assert!(
            owner
                .windows
                .take_placements()
                .iter()
                .all(|(window, frame)| *window != id || *frame == CENTERED)
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn limit_change_and_mode_cycle_restart_submission_after_local_centering() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut owner).await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, SMALLER);
        owner.windows.take_placements();
        settle_location(&mut owner, id).await;
        assert_eq!(owner.windows.frame(id), CENTERED);
        owner.windows.take_placements();

        let minimum_width = FractionalLength::new(100.0);
        owner
            .notify(WindowNotification::ConstraintsChanged {
                window_id: id,
                constraints: LimitObservation {
                    min_width: LimitUpdate::Set(minimum_width),
                    ..Default::default()
                },
            })
            .await;
        assert_eq!(
            fullscreen_entry(&owner, id).1.min_width,
            Some(minimum_width)
        );
        assert!(owner.windows.take_placements().contains(&(id, AREA)));

        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, SMALLER);
        settle_location(&mut owner, id).await;
        assert_eq!(owner.windows.frame(id), CENTERED);
        owner.windows.take_placements();

        for expected_mode in [DisplayMode::Tiling, DisplayMode::Fullscreen] {
            owner
                .action(Action::Toggle {
                    target: ToggleTarget::Fullscreen,
                })
                .await;
            assert_eq!(
                owner.scene.logical().unwrap().windows[&id].display_mode,
                expected_mode
            );
            assert!(owner.windows.take_placements().contains(&(id, AREA)));
        }

        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, SMALLER);
        settle_location(&mut owner, id).await;
        assert_eq!(owner.windows.frame(id), CENTERED);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn fullscreen_centering_waits_for_submission_suppression() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut owner).await;
        owner.windows.external_move(id, SMALLER);
        owner.windows.take_placements();

        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        owner.core.advance(Duration::from_millis(110)).await;
        owner.consume_elapsed_native_events().await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), SMALLER);
        assert!(owner.windows.take_placements().is_empty());

        advance_core(&mut owner, Duration::from_millis(100)).await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), CENTERED);
        assert!(owner.windows.take_placements().contains(&(id, CENTERED)));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn fullscreen_centering_waits_for_drag_end_read_completion() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = enter_limited_fullscreen(&mut owner).await;
        owner.windows.set_constraints(
            id,
            LimitObservation {
                max_width: LimitUpdate::Set(FractionalLength::new(900.0)),
                max_height: LimitUpdate::Set(FractionalLength::new(640.0)),
                ..Default::default()
            },
        );
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, SMALLER);
        owner.windows.take_placements();

        owner
            .consume_native_event(NativeEvent::MoveSizeStart(id))
            .await;
        owner.deliver_native_notifications().await;
        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), SMALLER);
        assert!(owner.windows.take_placements().is_empty());

        owner
            .consume_native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;

        assert_eq!(owner.windows.frame(id), CENTERED);
        let placements = owner.windows.take_placements();
        assert!(placements.contains(&(id, CENTERED)));
        assert!(
            placements
                .iter()
                .all(|(window, frame)| *window != id || *frame == CENTERED)
        );
        let (rectangle, limits) = fullscreen_entry(&owner, id);
        assert_eq!(rectangle, CENTERED);
        assert_eq!(limits.max_width, Some(FractionalLength::new(900.0)));
        assert_eq!(limits.max_height, Some(FractionalLength::new(640.0)));
        owner.shutdown().await;
    })
    .await;
}
