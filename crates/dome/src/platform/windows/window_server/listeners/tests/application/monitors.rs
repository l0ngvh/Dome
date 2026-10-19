use super::*;
use crate::action::ToggleTarget;
use dome_core::{LimitUpdate, MonitorHandle};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unknown_monitor_observation_preserves_float_presentation_and_constraint_updates() {
    bounded(async {
        for placement_changed in [false, true] {
            for observed_monitor in [MonitorHandle::new(99), MonitorHandle::new(1)] {
                let mut application = ApplicationFixture::new(
                    "return { border_size = 0, layout = 'master' }",
                    "return {}",
                )
                .await;
                let id = application.window("float").await;
                application.focus(id).await;
                application
                    .action(Action::Toggle {
                        target: ToggleTarget::Float,
                    })
                    .await;
                application.windows.external_move(id, INITIAL);
                application
                    .placement(id, INITIAL, MonitorHandle::new(1))
                    .await;
                let floating = application
                    .wait_for(
                        "initial floating placement observation",
                        |application, inputs| {
                            inputs
                                .reported_frames
                                .get(&id)
                                .is_some_and(|reported| reported.frame == INITIAL)
                                && application.windows.frame(id) == INITIAL
                                && application.scene.logical().unwrap().windows[&id].display_mode
                                    == dome_core::DisplayMode::Float
                        },
                    )
                    .await;
                let original = floating.reported_frames[&id].frame;
                assert_eq!(original, INITIAL);
                let moved = PixelRect::new(250, 300, 550, 450);
                application.windows.external_move(id, moved);
                let constraints = LimitObservation {
                    max_width: LimitUpdate::Set(FractionalLength::new(400.0)),
                    ..LimitObservation::default()
                };
                let notification = if placement_changed {
                    WindowNotification::PlacementChanged {
                        window_id: id,
                        read_started_at: Instant::now(),
                        placement: Some(PlacementObservation::Visible {
                            rect: moved,
                            monitor: observed_monitor,
                            corner_radius: FractionalLength::new(8.0),
                        }),
                        constraints: Some(constraints),
                    }
                } else {
                    let (mut window, _) = observation(id, "float", moved);
                    window.constraints = constraints;
                    window.corner_radius = FractionalLength::new(8.0);
                    WindowNotification::WindowObserved {
                        window,
                        rect: moved,
                        monitor: observed_monitor,
                        dragged_at: Some(Instant::now()),
                        read_started_at: Instant::now(),
                    }
                };
                application
                    .notifications
                    .send(WindowNotification::ImmediateMovementObserved(
                        crate::platform::windows::window_server::MovementObservation {
                            id,
                            read_started_at: Instant::now(),
                            rect: Some(moved),
                            monitor: Some(observed_monitor),
                            minimized: Some(false),
                        },
                    ))
                    .unwrap();
                application.notify(notification).await;
                let drawing = application
                    .wait_for(
                        "observed radius and monitor-dependent geometry",
                        |application, inputs| {
                            inputs.overlays.borders.iter().any(|border| {
                                border.id == id
                                    && border.corner_radius == FractionalLength::new(8.0)
                            }) && inputs
                                .reported_frames
                                .get(&id)
                                .is_some_and(|frame| frame.frame == moved)
                                && application.scene.logical().unwrap().windows[&id].display_mode
                                    == dome_core::DisplayMode::Float
                                && application.windows.frame(id) == moved
                        },
                    )
                    .await;
                let border = &drawing
                    .overlays
                    .borders
                    .iter()
                    .find(|window| window.id == id)
                    .unwrap();
                assert_eq!(border.corner_radius, FractionalLength::new(8.0));
                if observed_monitor == MonitorHandle::new(99) {
                    assert_eq!(drawing.reported_frames[&id].frame, moved);
                    let _tiled = application
                        .action(Action::Toggle {
                            target: ToggleTarget::Float,
                        })
                        .await;
                    application
                        .wait_for("constraint-limited native tile width", |application, _| {
                            application.windows.frame(id).width().value() == 400
                                && tiling_frame(application, id).width().value() == 400
                        })
                        .await;
                    assert_eq!(tiling_frame(&application, id).width().value(), 400);
                    assert_eq!(application.windows.frame(id).width().value(), 400);
                } else {
                    assert_eq!(drawing.reported_frames[&id].frame, moved);
                    assert_eq!(application.windows.frame(id), moved);
                }
            }
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn update_core_system_area_reclassifies_and_restores_hidden_borderless_window() {
    bounded(async {
        let mut application = ApplicationFixture::new(
            "return { border_size = 0, reserved_area = function() return { top = 100 } end }",
            "return {}",
        )
        .await;
        let id = application.windows.spawn(AREA);
        application.admit(observation(id, "borderless", AREA)).await;
        application.wait_for_admission(id).await;
        application.workspace("away").await;
        application
            .wait_for("hidden borderless window minimizes", |application, _| {
                application.windows.minimized(id)
            })
            .await;
        assert!(application.windows.minimized(id));
        let expanded = PixelRect::new(0, 0, 1800, 1100);
        application.core_handle.apply_monitors(
            vec![(&display(1, "primary", expanded, 1.0)).into()],
            MonitorHandle::new(1),
        );
        application
            .wait_for("expanded Core system work area", |application, _| {
                application.scene.logical().unwrap().monitors[0].system_work_area == expanded
            })
            .await;
        application
            .notifications
            .send(WindowNotification::ImmediateMovementObserved(
                crate::platform::windows::window_server::MovementObservation {
                    id,
                    read_started_at: Instant::now(),
                    rect: Some(AREA),
                    monitor: Some(MonitorHandle::new(1)),
                    minimized: Some(false),
                },
            ))
            .unwrap();
        application
            .notifications
            .send(WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: Instant::now(),
                placement: Some(PlacementObservation::Visible {
                    rect: AREA,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            })
            .unwrap();
        application.workspace("0").await;
        application
            .wait_for(
                "reclassified and restored borderless window",
                |application, _| {
                    application
                        .scene
                        .logical()
                        .unwrap()
                        .windows
                        .get(&id)
                        .map(|window| window.display_mode)
                        == Some(dome_core::DisplayMode::Tiling)
                        && !application.windows.minimized(id)
                        && application.windows.frame(id) == PixelRect::new(0, 100, 1800, 1000)
                },
            )
            .await;
        assert_eq!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .get(&id)
                .map(|window| window.display_mode),
            Some(dome_core::DisplayMode::Tiling)
        );
        assert!(!application.windows.minimized(id));
        assert_eq!(
            application.windows.frame(id),
            PixelRect::new(0, 100, 1800, 1000)
        );
        assert_eq!(
            application.windows.frame(id),
            tiling_frame(&application, id)
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn topology_change_requests_constraints_and_evaluates_margins() {
    bounded(async {
        let secondary_area = PixelRect::new(1600, 0, 1200, 900);
        let mut application = ApplicationFixture::with_monitors(
            r#"
            local top = 0
            return {
                border_size = 0,
                reserved_area = function() return { top = top } end,
                keymaps = { main = { r = function(a) top = 40; a.focus_workspace('margins-ready') end } },
            }
        "#,
            "return {}",
            vec![
                display(2, "secondary", secondary_area, 1.0),
                display(1, "primary", AREA, 1.0),
            ],
            MonitorHandle::new(1),
        )
        .await;
        application.window("primary").await;
        application
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".into(),
                    monitor: Some("secondary".into()),
                },
            })
            .await;
        let secondary = application.windows.spawn(INITIAL);
        application
            .notify(WindowNotification::WindowObserved {
                window: observation(secondary, "secondary", INITIAL).0,
                rect: INITIAL,
                monitor: MonitorHandle::new(2),
                dragged_at: None,
                read_started_at: Instant::now(),
            })
            .await;
        application.wait_for_frame(secondary, secondary_area).await;
        assert_eq!(application.windows.frame(secondary), secondary_area);
        application.core_handle.run_binding("main".to_owned(), "r".parse().unwrap());
        application.wait_for("margin binding completion", |_, inputs| {
            inputs.workspaces.iter().any(|workspace| workspace.name == "margins-ready" && workspace.is_focused)
        }).await;
        application.workspace("0").await;
        let previous_batches = application.windows.constraint_requests.borrow().len();
        let updated_area = PixelRect::new(1600, 0, 1200, 850);
        application
            .monitors(vec![
                display(2, "secondary", updated_area, 1.0),
                display(1, "primary", AREA, 1.0),
            ])
            .await;
        {
            let batches = application.windows.constraint_requests.borrow();
            assert!(
                batches.len() > previous_batches,
                "constraint refresh after topology change"
            );
        }
        let expected = PixelRect::new(1600, 40, 1200, 810);
        application.wait_for_frame(secondary, expected).await;
        assert_eq!(application.windows.frame(secondary), expected);
    })
    .await;
}
