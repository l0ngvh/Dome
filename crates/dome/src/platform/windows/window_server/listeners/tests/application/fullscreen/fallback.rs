use super::*;
use crate::platform::native_control::MAX_PLACEMENT_ATTEMPTS;
use dome_core::{DisplayMode, LimitUpdate, PublishedState, SizeLimits, WorkspaceEntry};

const CENTERED: PixelRect<Physical> = PixelRect::new(350, 180, 900, 640);

fn fullscreen_entry(
    state: &PublishedState<Physical>,
    id: WindowHandle,
) -> (PixelRect<Physical>, SizeLimits<Physical>) {
    state
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.layout)
        .find_map(|(handle, entry)| match entry {
            WorkspaceEntry::Fullscreen { rectangle, limits } if *handle == id => {
                Some((*rectangle, *limits))
            }
            _ => None,
        })
        .expect("published fullscreen entry")
}

async fn enter_fullscreen(application: &mut ApplicationFixture, id: WindowHandle) {
    application
        .action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        })
        .await;
    application
        .wait_for("fullscreen publication", |application, _| {
            application.scene.logical().unwrap().windows[&id].display_mode
                == DisplayMode::Fullscreen
        })
        .await;
}

async fn centered_application() -> (ApplicationFixture, WindowHandle) {
    let mut application = ApplicationFixture::basic().await;
    let id = application.window("smaller fullscreen").await;
    application.windows.set_maximum_size(id, (900, 640));
    enter_fullscreen(&mut application, id).await;
    application
        .wait_for_frame(id, PixelRect::new(0, 0, 900, 640))
        .await;
    application.settle().await;
    application.wait_for_frame(id, CENTERED).await;
    application.settle().await;
    (application, id)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unexplained_smaller_result_is_centered_without_changing_core_intent_or_limits() {
    bounded(async {
        let (mut application, id) = centered_application().await;
        let expected = fullscreen_entry(application.scene.logical().unwrap(), id);
        assert_eq!(expected, (AREA, SizeLimits::none()));
        assert_eq!(application.windows.frame(id), CENTERED);
        application.windows.take_placements();

        application
            .core_handle
            .set_window_title(id, "unchanged placement".into());
        application.tick().await;
        for _ in 0..2 {
            application
                .native_event(NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: Instant::now(),
                })
                .await;
            elapse_native_time(Duration::from_millis(110)).await;
            application.tick().await;
            application.settle().await;
        }
        assert_eq!(
            fullscreen_entry(application.scene.logical().unwrap(), id),
            expected
        );
        assert_eq!(application.windows.frame(id), CENTERED);
        assert!(application.windows.take_placements().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn settled_and_dragged_reads_forward_queried_limits_before_any_local_fallback() {
    bounded(async {
        for dragged in [false, true] {
            let mut application = ApplicationFixture::basic().await;
            let id = application.window("queried maximum").await;
            enter_fullscreen(&mut application, id).await;
            application.wait_for_frame(id, AREA).await;
            application.settle().await;
            application.windows.take_placements();
            application.windows.set_maximum_size(id, (900, 640));
            application.windows.set_constraints(
                id,
                LimitObservation {
                    max_width: LimitUpdate::Set(FractionalLength::new(900.0)),
                    max_height: LimitUpdate::Set(FractionalLength::new(640.0)),
                    ..Default::default()
                },
            );
            if dragged {
                application
                    .native_event(NativeEvent::MoveSizeStart(id))
                    .await;
            }
            let smaller_than_limit = PixelRect::new(40, 60, 700, 500);
            application.windows.external_move(id, smaller_than_limit);
            application
                .native_event(NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: Instant::now(),
                })
                .await;
            if dragged {
                application
                    .native_event(NativeEvent::MoveSizeEnd {
                        hwnd_id: id,
                        observed_at: Instant::now(),
                    })
                    .await;
            } else {
                elapse_native_time(Duration::from_millis(110)).await;
                application.tick().await;
            }
            application
                .wait_for("ordinary maximum reaches Core", |application, _| {
                    fullscreen_entry(application.scene.logical().unwrap(), id)
                        .1
                        .max_width
                        == Some(FractionalLength::new(900.0))
                })
                .await;
            application.wait_for_frame(id, CENTERED).await;
            application.settle().await;
            let (rectangle, limits) = fullscreen_entry(application.scene.logical().unwrap(), id);
            assert_eq!(rectangle, CENTERED);
            assert_eq!(limits.max_height, Some(FractionalLength::new(640.0)));
            let placements = application.windows.take_placements();
            assert!(!placements.is_empty());
            assert!(
                placements
                    .iter()
                    .all(|(window, frame)| *window != id || *frame == CENTERED)
            );

            application
                .native_event(NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: Instant::now(),
                })
                .await;
            elapse_native_time(Duration::from_millis(110)).await;
            application.tick().await;
            application.settle().await;
            assert!(application.windows.take_placements().is_empty());
            assert_eq!(
                application.scene.logical().unwrap().windows[&id].display_mode,
                DisplayMode::Fullscreen
            );
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_centering_retries_stop_without_exiting_fullscreen() {
    bounded(async {
        let (mut application, id) = centered_application().await;
        application.windows.take_placements();
        application.windows.resist_geometry(id, true);
        let displaced = PixelRect::new(70, 80, 800, 600);
        application.windows.external_move(id, displaced);
        application
            .native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        elapse_native_time(Duration::from_millis(110)).await;
        application.tick().await;
        for _ in 0..MAX_PLACEMENT_ATTEMPTS {
            application.settle().await;
        }
        let placements = application.windows.take_placements();
        assert!(!placements.is_empty());
        assert!(placements.len() <= usize::from(MAX_PLACEMENT_ATTEMPTS - 2));
        assert!(
            placements
                .iter()
                .all(|(window, frame)| *window == id && *frame == CENTERED)
        );
        application
            .native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        elapse_native_time(Duration::from_millis(110)).await;
        application.tick().await;
        application.settle().await;
        assert!(application.windows.take_placements().is_empty());
        assert_eq!(application.windows.frame(id), displaced);
        assert_eq!(
            fullscreen_entry(application.scene.logical().unwrap(), id),
            (AREA, SizeLimits::none())
        );
    })
    .await;
}
