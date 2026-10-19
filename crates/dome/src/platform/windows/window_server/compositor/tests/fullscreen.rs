use super::*;
use crate::action::ToggleTarget;

const SMALLER: PixelRect<Physical> = PixelRect::new(40, 60, 900, 640);
const CENTERED: PixelRect<Physical> = PixelRect::new(350, 180, 900, 640);

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn fullscreen_limits_change_and_mode_cycle_restart_submission_after_local_centering() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.set_maximum_size(id, (900, 640));
        owner.windows.take_placements();
        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await
            .expect("enter fullscreen");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().windows[&id].display_mode == DisplayMode::Fullscreen {
                break;
            }
        }
        assert!(owner.windows.take_placements().contains(&(id, AREA)));

        owner.windows.external_move(id, SMALLER);
        let observed_at = post_deadline(&owner, id);
        deliver_visible_mismatch_at(&mut owner, id, SMALLER, observed_at, observed_at);
        owner.compositor.submit_eligible_geometry(observed_at);
        assert_eq!(owner.windows.take_placements(), vec![(id, CENTERED)]);
        assert_eq!(owner.windows.frame(id), CENTERED);

        let baseline = owner.scene.logical().unwrap().clone();
        let workspace = baseline
            .workspaces
            .iter()
            .find(|workspace| Some(workspace.id) == baseline.windows[&id].workspace)
            .unwrap();
        let (_, entry) = workspace
            .layout
            .iter()
            .find(|(window, _)| *window == id)
            .unwrap();
        assert_eq!(
            *entry,
            WorkspaceEntry::Fullscreen {
                rectangle: AREA,
                limits: SizeLimits::none(),
            }
        );

        let minimum_width = FractionalLength::new(100.0);
        owner.compositor.notification(
            WindowNotification::ConstraintsChanged {
                window_id: id,
                constraints: LimitObservation {
                    min_width: LimitUpdate::Set(minimum_width),
                    ..Default::default()
                },
            },
            observed_at,
        );
        let mut limits_changed = false;
        loop {
            owner
                .receive_publication(|scene| {
                    let state = scene.logical().unwrap();
                    assert_eq!(state.windows[&id].display_mode, DisplayMode::Fullscreen);
                    assert_eq!(state.windows[&id].workspace, Some(workspace.id));
                    assert_eq!(state.monitors, baseline.monitors);
                    let current_workspace = state
                        .workspaces
                        .iter()
                        .find(|current| current.id == workspace.id)
                        .unwrap();
                    assert_eq!(current_workspace.monitor, workspace.monitor);
                    let (_, entry) = current_workspace
                        .layout
                        .iter()
                        .find(|(window, _)| *window == id)
                        .unwrap();
                    let WorkspaceEntry::Fullscreen { rectangle, limits } = entry else {
                        panic!("window must remain fullscreen");
                    };
                    assert_eq!(*rectangle, AREA);
                    limits_changed = limits.min_width == Some(minimum_width);
                })
                .await;
            if limits_changed {
                break;
            }
        }
        assert_eq!(owner.windows.take_placements(), vec![(id, AREA)]);
        assert_eq!(owner.windows.frame(id), PixelRect::new(0, 0, 900, 640));

        owner.windows.external_move(id, SMALLER);
        let observed_at = post_deadline(&owner, id);
        deliver_visible_mismatch_at(&mut owner, id, SMALLER, observed_at, observed_at);
        owner.compositor.submit_eligible_geometry(observed_at);
        assert_eq!(owner.windows.take_placements(), vec![(id, CENTERED)]);
        assert_eq!(owner.windows.frame(id), CENTERED);

        for expected_mode in [DisplayMode::Tiling, DisplayMode::Fullscreen] {
            owner
                .compositor
                .core_handle
                .handle_action_with_completion(Action::Toggle {
                    target: ToggleTarget::Fullscreen,
                })
                .await
                .expect("toggle fullscreen");
            loop {
                owner.receive_publication(|_| {}).await;
                if owner.scene.logical().unwrap().windows[&id].display_mode == expected_mode {
                    break;
                }
            }
            assert!(owner.windows.take_placements().contains(&(id, AREA)));
        }

        owner.windows.external_move(id, SMALLER);
        let observed_at = post_deadline(&owner, id);
        deliver_visible_mismatch_at(&mut owner, id, SMALLER, observed_at, observed_at);
        owner.compositor.submit_eligible_geometry(observed_at);
        assert_eq!(owner.windows.take_placements(), vec![(id, CENTERED)]);
        assert_eq!(owner.windows.frame(id), CENTERED);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn fullscreen_centering_waits_for_submission_suppression_and_drag_end() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.set_maximum_size(id, (900, 640));
        owner.windows.take_placements();
        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await
            .expect("enter fullscreen");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().windows[&id].display_mode == DisplayMode::Fullscreen {
                break;
            }
        }
        assert!(owner.windows.take_placements().contains(&(id, AREA)));

        owner.windows.external_move(id, SMALLER);
        let during_suppression = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("fullscreen submission suppression")
            - Duration::from_millis(1);
        deliver_visible_mismatch_at(
            &mut owner,
            id,
            SMALLER,
            during_suppression,
            during_suppression,
        );
        owner
            .compositor
            .submit_eligible_geometry(during_suppression);
        assert!(owner.windows.take_placements().is_empty());

        let observed_at = post_deadline(&owner, id);
        owner.reconcile_at(
            WindowNotification::MovementStarted {
                window_id: id,
                dragging: true,
            },
            observed_at,
        );
        deliver_visible_mismatch_at(&mut owner, id, SMALLER, observed_at, observed_at);
        owner.compositor.submit_eligible_geometry(observed_at);
        assert!(owner.windows.take_placements().is_empty());

        owner.reconcile_at(WindowNotification::DragEnded { window_id: id }, observed_at);
        deliver_visible_mismatch_at(&mut owner, id, SMALLER, observed_at, observed_at);
        owner.compositor.submit_eligible_geometry(observed_at);
        assert_eq!(owner.windows.take_placements(), vec![(id, CENTERED)]);
        assert_eq!(owner.windows.frame(id), CENTERED);
    })
    .await;
}
