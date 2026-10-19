use super::*;
use crate::action::ToggleTarget;
use crate::platform::windows::window_server::handle::OFFSCREEN_POS;
use dome_core::WorkspaceEntry;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn constraint_change_limits_native_geometry_to_the_tiling_frame() {
    bounded(async {
        let mut application =
            ApplicationFixture::new("return { border_size = 0, layout = 'master' }", "return {}")
                .await;
        let first = application.window("master").await;
        application.window("secondary").await;
        assert!(application.windows.frame(first).width() > dome_core::Length::new(400));
        let constraints = LimitObservation {
            max_width: dome_core::LimitUpdate::Set(FractionalLength::new(400.0)),
            ..LimitObservation::default()
        };
        application
            .notify(WindowNotification::ConstraintsChanged {
                window_id: first,
                constraints,
            })
            .await;
        application
            .wait_for("constraint-limited native geometry", |application, _| {
                application.windows.frame(first).width() <= dome_core::Length::new(400)
                    && application.windows.frame(first) == tiling_frame(application, first)
            })
            .await;
        let frame = application.windows.frame(first);
        assert!(frame.width() <= dome_core::Length::new(400));
        assert_eq!(frame, tiling_frame(&application, first));
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn close_submission_retains_logical_window_until_observed_retirement() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("closing").await;
        application.action(Action::Close).await;
        application
            .wait_for("native close submission", |application, _| {
                !application.windows.exists(id)
            })
            .await;
        assert!(!application.windows.exists(id));
        assert!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&id)
        );

        application.action(Action::Close).await;
        assert!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&id)
        );
        assert!(application.window_server.read_placement(id).await.is_err());
        application
            .native_event(NativeEvent::WindowDestroyed(id))
            .await;
        application.wait_for_removal(id).await;
        assert!(
            !application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&id)
        );
        assert!(application.window_server.read_placement(id).await.is_err());
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn fullscreen_toggle_expands_native_frame_and_restores_tiled_geometry() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.window("first").await;
        let id = application.window("selected").await;
        let tiled = application.windows.frame(id);
        assert_ne!(tiled, AREA);
        application
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        application.wait_for_frame(id, AREA).await;
        assert_eq!(application.windows.frame(id), AREA);
        application
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        application.wait_for_frame(id, tiled).await;
        assert_eq!(application.windows.frame(id), tiled);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn workspace_switch_parks_tiles_and_restores_geometry_on_return() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.workspace("home").await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        let frames = [
            application.windows.frame(first),
            application.windows.frame(second),
        ];
        application.workspace("away").await;
        let away = application
            .wait_for(
                "workspace switch parks both native tiles",
                |application, _| {
                    [first, second]
                        .into_iter()
                        .all(|id| application.windows.frame(id).x() == OFFSCREEN_POS)
                },
            )
            .await;
        assert!(
            away.workspaces
                .iter()
                .any(|workspace| workspace.name == "away" && workspace.is_focused)
        );
        for (id, original) in [first, second].into_iter().zip(frames) {
            let parked = application.windows.frame(id);
            assert_eq!(parked.x(), OFFSCREEN_POS);
            assert_eq!(parked.size(), original.size());
            assert!(!application.windows.minimized(id));
        }
        application.workspace("home").await;
        application
            .wait_for(
                "workspace return restores both native tiles",
                |application, _| {
                    application.windows.frame(first) == frames[0]
                        && application.windows.frame(second) == frames[1]
                },
            )
            .await;
        assert_eq!(application.windows.frame(first), frames[0]);
        assert_eq!(application.windows.frame(second), frames[1]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn close_retains_window_until_removal_and_restore_retains_minimized_until_observation() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        let second_frame = application.windows.frame(second);
        elapse_native_time(Duration::from_millis(510)).await;
        application.focus(first).await;
        application
            .wait_for("native focus selects close target", |application, _| {
                application
                    .scene
                    .logical()
                    .is_some_and(|logical| logical.selected_window == Some(first))
            })
            .await;

        application.action(Action::Close).await;
        let pending_removal = application
            .wait_for(
                "close reaches native window without logical removal",
                |application, inputs| {
                    !application.windows.exists(first)
                        && inputs.overlays.retained_borders.contains(&first)
                        && inputs.overlays.retained_borders.contains(&second)
                },
            )
            .await;
        assert!(!application.windows.exists(first));
        assert!(pending_removal.overlays.retained_borders.contains(&first));
        assert!(pending_removal.overlays.retained_borders.contains(&second));
        assert_eq!(application.windows.frame(second), second_frame);

        application
            .native_event(NativeEvent::WindowDestroyed(first))
            .await;
        let inputs = application
            .wait_for(
                "observed removal retires rendering and expands survivor",
                |application, inputs| {
                    !inputs.overlays.retained_borders.contains(&first)
                        && application.windows.frame(second) == AREA
                },
            )
            .await;
        assert!(!inputs.overlays.retained_borders.contains(&first));
        assert_eq!(application.windows.frame(second), AREA);

        application.minimize(second).await;
        assert_eq!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .iter()
                .filter(|(_, window)| window.minimized)
                .collect::<Vec<_>>()
                .len(),
            1
        );
        application
            .action(Action::UnminimizeWindow { id: second })
            .await;
        application
            .wait_for(
                "native restore before minimized observation",
                |application, _| !application.windows.minimized(second),
            )
            .await;
        assert_eq!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .iter()
                .filter(|(_, window)| window.minimized)
                .collect::<Vec<_>>()
                .len(),
            1
        );

        application
            .placement(second, AREA, dome_core::MonitorHandle::new(1))
            .await;
        application
            .wait_for("placement clears logical minimization", |application, _| {
                application.scene.logical().is_some_and(|logical| {
                    logical
                        .windows
                        .get(&second)
                        .is_some_and(|window| !window.minimized)
                })
            })
            .await;
        assert!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .iter()
                .filter(|(_, window)| window.minimized)
                .collect::<Vec<_>>()
                .is_empty()
        );
        assert_eq!(application.windows.frame(second), AREA);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unminimize_action_and_core_focus_request_retain_minimized_until_placement_observation() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("minimized").await;
        for request_focus in [false, true] {
            application.minimize(id).await;
            let entries = application
                .scene
                .logical()
                .unwrap()
                .windows
                .iter()
                .filter(|(_, window)| window.minimized)
                .collect::<Vec<_>>();
            assert_eq!(entries.len(), 1);
            assert_eq!(*entries[0].0, id);

            if request_focus {
                application.core_handle.set_focus(id);
            } else {
                application.action(Action::UnminimizeWindow { id }).await;
            }
            application
                .wait_for("unminimize submits native restore", |application, _| {
                    !application.windows.minimized(id)
                })
                .await;
            assert_eq!(
                application
                    .scene
                    .logical()
                    .unwrap()
                    .windows
                    .iter()
                    .filter(|(_, window)| window.minimized)
                    .collect::<Vec<_>>()
                    .len(),
                1
            );

            application
                .placement(id, AREA, dome_core::MonitorHandle::new(1))
                .await;
            application
                .wait_for("placement clears logical minimization", |application, _| {
                    application.scene.logical().is_some_and(|logical| {
                        logical
                            .windows
                            .get(&id)
                            .is_some_and(|window| !window.minimized)
                    })
                })
                .await;
            assert!(
                application
                    .scene
                    .logical()
                    .unwrap()
                    .windows
                    .iter()
                    .filter(|(_, window)| window.minimized)
                    .collect::<Vec<_>>()
                    .is_empty()
            );
            assert_eq!(application.windows.frame(id), AREA);
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn core_focus_request_selects_target_window() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        application.windows.activate(second).unwrap();
        application.focus(second).await;
        application
            .wait_for("native focus selects second window", |application, _| {
                application
                    .scene
                    .logical()
                    .is_some_and(|logical| logical.selected_window == Some(second))
            })
            .await;
        assert_eq!(
            application.scene.logical().unwrap().selected_window,
            Some(second)
        );

        application.core_handle.set_focus(first);
        application
            .wait_for(
                "Core focus request selection publication",
                |application, _| {
                    application
                        .scene
                        .logical()
                        .is_some_and(|logical| logical.selected_window == Some(first))
                },
            )
            .await;

        assert_eq!(
            application.scene.logical().unwrap().selected_window,
            Some(first)
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn borderless_workspace_switch_minimizes_and_return_restores_without_ordinary_resize() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.workspace("home").await;
        let id = application.windows.spawn(AREA);
        application.admit(observation(id, "borderless", AREA)).await;
        application.wait_for_admission(id).await;
        application.action(Action::Grow).await;
        assert_eq!(application.windows.frame(id), AREA);
        application.workspace("away").await;
        let away = application
            .wait_for("borderless workspace hide", |application, inputs| {
                application.windows.minimized(id) && inputs.taskbar.get(&id) == Some(&false)
            })
            .await;
        assert!(application.windows.minimized(id));
        assert!(!away.taskbar[&id]);
        assert!(away.overlays.retained_borders.contains(&id));
        assert_eq!(application.windows.frame(id), AREA);
        application.workspace("home").await;
        let home = application
            .wait_for("borderless workspace restore", |application, inputs| {
                !application.windows.minimized(id) && inputs.taskbar.get(&id) == Some(&true)
            })
            .await;
        assert!(home.taskbar[&id]);
        assert!(!application.windows.minimized(id));
        assert_eq!(application.windows.frame(id), AREA);
        application.windows.external_move(id, INITIAL);
        application
            .placement(id, INITIAL, dome_core::MonitorHandle::new(1))
            .await;
        let inputs = application
            .wait_for(
                "borderless exit restores tiling and border",
                |application, inputs| {
                    application
                        .scene
                        .logical()
                        .unwrap()
                        .windows
                        .get(&id)
                        .map(|window| window.display_mode)
                        == Some(dome_core::DisplayMode::Tiling)
                        && application.windows.frame(id) == tiling_frame(application, id)
                        && !inputs.overlays.borders.is_empty()
                },
            )
            .await;
        assert_eq!(
            application.windows.frame(id),
            tiling_frame(&application, id)
        );
        assert!(!inputs.overlays.borders.is_empty());
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn float_movement_updates_native_presentation_until_tiling_action_replaces_geometry() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.window("tile").await;
        let id = application.window("float").await;
        application
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        let external = PixelRect::new(210, 140, 480, 330);
        application.windows.external_move(id, external);
        application
            .placement(id, external, dome_core::MonitorHandle::new(1))
            .await;
        application
            .wait_for(
                "floating placement observation and topmost band",
                |application, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|reported| reported.frame == external)
                        && application.windows.frame(id) == external
                        && application.scene.logical().unwrap().windows[&id].display_mode
                            == dome_core::DisplayMode::Float
                        && application.windows.bands().0.contains(&id)
                },
            )
            .await;
        assert_eq!(application.windows.frame(id), external);
        assert!(application.windows.bands().0.contains(&id));
        application.settle().await;
        application
            .native_event(NativeEvent::MoveSizeStart(id))
            .await;
        let dragged = PixelRect::new(240, 180, 460, 310);
        application.windows.external_move(id, dragged);
        application
            .native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        application
            .native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        application
            .wait_for(
                "dragged float placement observation",
                |application, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|reported| reported.frame == dragged)
                        && application.windows.frame(id) == dragged
                        && application.scene.logical().unwrap().windows[&id].display_mode
                            == dome_core::DisplayMode::Float
                },
            )
            .await;
        assert_eq!(application.windows.frame(id), dragged);
        let _tiled = application
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        application
            .wait_for(
                "tiling action applies frame and native band",
                |application, _| {
                    application.scene.logical().unwrap().windows[&id].display_mode
                        == dome_core::DisplayMode::Tiling
                        && application.windows.frame(id) == tiling_frame(application, id)
                        && !application.windows.bands().0.contains(&id)
                        && application.windows.bands().1.contains(&id)
                },
            )
            .await;
        assert_eq!(
            application.windows.frame(id),
            tiling_frame(&application, id)
        );
        assert_ne!(application.windows.frame(id), dragged);
        assert!(!application.windows.bands().0.contains(&id));
        assert!(application.windows.bands().1.contains(&id));
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn tiling_drag_defers_changed_layout_until_native_drag_end_even_when_read_fails() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let id = application.window("dragged").await;
        application.settle().await;
        let previous_first = application.windows.frame(first);
        let previous_destination = tiling_frame(&application, id);
        application
            .native_event(NativeEvent::MoveSizeStart(id))
            .await;
        let external = PixelRect::new(230, 210, 380, 320);
        application.windows.external_move(id, external);
        application
            .native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        application
            .wait_for(
                "drag movement presentation before layout action",
                |_, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|reported| reported.frame == external)
                },
            )
            .await;
        application
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        application
            .wait_for("changed layout reaches native sibling", |application, _| {
                application.windows.frame(first) != previous_first
                    && application.windows.frame(first) == tiling_frame(application, first)
                    && tiling_frame(application, id) != previous_destination
            })
            .await;
        assert_ne!(tiling_frame(&application, id), external);
        assert_eq!(application.windows.frame(id), external);
        application.windows.set_readable(id, false);
        application
            .native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        let expected = tiling_frame(&application, id);
        application.wait_for_frame(id, expected).await;
        assert_eq!(
            application.windows.frame(id),
            tiling_frame(&application, id)
        );
        assert_ne!(application.windows.frame(id), external);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn scrolling_focus_changes_native_and_offscreen_roles_while_float_uses_topmost_band() {
    bounded(async {
        let mut application = ApplicationFixture::new(
            "return { border_size = 0, layout = 'scrolling', scrolling = { column_width = '75%' } }",
            "return {}",
        ).await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        let third = application.window("third").await;
        for focused in [second, first, third] {
            application.focus(focused).await;
            let inputs = application.wait_for("scrolling focus publication and native placement", |application, inputs| {
                let state = application.scene.logical().unwrap();
                let workspace = state.workspaces.iter().find(|workspace| workspace.id == state.monitors[0].active_workspace).unwrap();
                state.selected_window == Some(focused)
                    && !inputs.overlays.thumbnails.contains_key(&focused)
                    && workspace.layout.iter().all(|(id, entry)| {
                        let WorkspaceEntry::Tiling { rectangle, visible_rectangle, .. } = entry else { return false };
                        let actual = application.windows.frame(*id);
                        if *id == focused || rectangle == visible_rectangle {
                            actual == *rectangle
                        } else {
                            actual.x() == OFFSCREEN_POS && actual.size() == rectangle.size()
                        }
                    })
            }).await;
            let state = application.scene.logical().unwrap();
            let workspace = state.workspaces.iter().find(|workspace| workspace.id == state.monitors[0].active_workspace).unwrap();
            assert!(!inputs.overlays.thumbnails.contains_key(&focused));
            assert!(workspace.layout.iter().any(|(_, entry)| matches!(entry,
                WorkspaceEntry::Tiling { rectangle, visible_rectangle, .. }
                    if rectangle != visible_rectangle && !visible_rectangle.is_empty()
            )));
            for (id, entry) in &workspace.layout {
                let WorkspaceEntry::Tiling { rectangle, visible_rectangle, .. } = entry else { panic!("scrolling tile") };
                assert!(inputs.taskbar[id]);
                let actual = application.windows.frame(*id);
                if *id == focused || rectangle == visible_rectangle {
                    assert_eq!(actual, *rectangle);
                } else {
                    assert_eq!(actual.x(), OFFSCREEN_POS);
                    assert_eq!(actual.size(), rectangle.size());
                }
                assert!(!application.windows.bands().0.contains(id));
            }
        }
        application.action(Action::Toggle { target: ToggleTarget::Float }).await;
        let inputs = application.wait_for("floating focus native frame and topmost band", |application, inputs| {
            inputs.overlays.borders.iter().any(|window| window.id == third)
                && application.windows.frame(third) == tiling_frame(application, third)
                && application.windows.bands().0.contains(&third)
        }).await;
        assert!(inputs.overlays.borders.iter().any(|window| window.id == third));
        assert_eq!(application.windows.frame(third), tiling_frame(&application, third));
        assert!(application.windows.bands().0.contains(&third));
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn workspace_hide_fallback_minimize_preserves_membership_and_restores_on_return() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.workspace("home").await;
        let id = application.window("resists parking").await;
        let frame = application.windows.frame(id);

        application.windows.resist_geometry(id, true);

        application.workspace("away").await;

        application
            .wait_for(
                "workspace hide escalates to native minimize after resisted parking",
                |application, _| application.windows.minimized(id),
            )
            .await;

        application
            .notify(WindowNotification::WindowMinimized {
                window_id: id,
                observed_at: Instant::now(),
            })
            .await;

        elapse_native_time(Duration::from_millis(220)).await;
        application.tick().await;

        let state = application.scene.logical().expect("Core publication");
        assert!(
            state.windows.contains_key(&id),
            "window must remain in Core after fallback hide"
        );
        assert!(
            !state.windows[&id].minimized,
            "fallback hide-by-minimizing must not report as logically minimized"
        );
        let home_workspace = state
            .workspaces
            .iter()
            .find(|workspace| workspace.name == "home")
            .expect("home workspace");
        assert!(
            home_workspace
                .layout
                .iter()
                .any(|(window, _)| *window == id),
            "window must remain in home workspace layout"
        );

        application.windows.resist_geometry(id, false);

        application.workspace("home").await;

        application.wait_for_frame(id, frame).await;

        assert!(!application.windows.minimized(id));
        assert_eq!(application.windows.frame(id), frame);

        let state = application.scene.logical().expect("Core publication");
        assert!(
            !state.windows[&id].minimized,
            "window must not be logically minimized after return"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ordinary_minimize_then_restore_to_different_workspace() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.workspace("home").await;
        let id = application.window("will minimize").await;

        application.minimize(id).await;

        let state = application.scene.logical().expect("Core publication");
        assert!(
            state.windows[&id].minimized,
            "window must be logically minimized after minimize"
        );
        assert!(
            !state
                .workspaces
                .iter()
                .any(|ws| ws.layout.iter().any(|(w, _)| *w == id)),
            "logically minimized window must have no workspace layout entry"
        );

        application.workspace("away").await;

        application.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        application
            .placement(id, AREA, dome_core::MonitorHandle::new(1))
            .await;

        application
            .wait_for(
                "logically restored window in away workspace",
                |application, _| {
                    let state = application.scene.logical().unwrap();
                    !state.windows[&id].minimized
                        && state
                            .workspaces
                            .iter()
                            .any(|ws| ws.name == "away" && ws.layout.iter().any(|(w, _)| *w == id))
                },
            )
            .await;

        assert!(!application.windows.minimized(id));
    })
    .await;
}
