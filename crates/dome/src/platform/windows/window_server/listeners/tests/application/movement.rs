use super::*;
use dome_core::MonitorHandle;

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_float_movement_updates_retained_renderer_geometry() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("float").await;
        application
            .action(Action::Toggle {
                target: crate::action::ToggleTarget::Float,
            })
            .await;
        application.settle().await;
        application
            .native_event(NativeEvent::MoveSizeStart(id))
            .await;
        for frame in [
            PixelRect::new(200, 170, 400, 300),
            PixelRect::new(250, 200, 420, 310),
        ] {
            application.windows.external_move(id, frame);
            application
                .native_event(NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: Instant::now() - Duration::from_secs(60),
                })
                .await;
            let drawing = application
                .wait_for("native float movement presentation", |_, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|reported| reported.frame == frame)
                })
                .await;
            assert_eq!(drawing.reported_frames[&id].frame, frame);
            assert_eq!(application.tick().await.reported_frames[&id].frame, frame);
            assert_eq!(application.windows.frame(id), frame);
        }
        let final_frame = application.windows.frame(id);
        application
            .native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        assert_eq!(
            application.tick().await.reported_frames[&id].frame,
            final_frame
        );
        assert_eq!(application.windows.frame(id), final_frame);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn requested_placement_suppresses_movement_gates_without_blocking_the_next_layout() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.window("first").await;
        let id = application.window("second").await;
        application
            .native_event(NativeEvent::MoveSizeStart(id))
            .await;
        let external = PixelRect::new(200, 180, 410, 310);
        application.windows.external_move(id, external);
        application
            .native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        let drawing = application
            .wait_for("movement frame presentation", |_, inputs| {
                inputs
                    .reported_frames
                    .get(&id)
                    .is_some_and(|reported| reported.frame == external)
            })
            .await;
        assert_eq!(drawing.reported_frames[&id].frame, external);
        application
            .action(Action::Toggle {
                target: crate::action::ToggleTarget::Direction,
            })
            .await;
        let expected = tiling_frame(&application, id);
        application.wait_for_frame(id, expected).await;
        assert_eq!(
            application.windows.frame(id),
            tiling_frame(&application, id)
        );
        assert_ne!(application.windows.frame(id), external);
        application
            .native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn movement_stop_timer_releases_pending_layout_even_when_placement_read_fails() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let id = application.window("second").await;
        application.settle().await;
        let previous_first = application.windows.frame(first);
        let previous_destination = tiling_frame(&application, id);
        let external = PixelRect::new(230, 210, 380, 320);
        application.windows.external_move(id, external);
        application
            .native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        let drawing = application
            .wait_for("movement frame presentation", |_, inputs| {
                inputs
                    .reported_frames
                    .get(&id)
                    .is_some_and(|reported| reported.frame == external)
            })
            .await;
        assert_eq!(drawing.reported_frames[&id].frame, external);
        application
            .action(Action::Toggle {
                target: crate::action::ToggleTarget::Direction,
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
        elapse_native_time(Duration::from_millis(110)).await;
        application.tick().await;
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
async fn drag_safety_timer_releases_pending_layout_without_a_drag_end_event() {
    tokio::time::timeout(
        Duration::from_secs(70),
        tokio::task::LocalSet::new().run_until(async {
            let mut application = ApplicationFixture::basic().await;
            let first = application.window("first").await;
            let id = application.window("second").await;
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
                    target: crate::action::ToggleTarget::Direction,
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
            tokio::time::advance(Duration::from_secs(60)).await;
            let expected = tiling_frame(&application, id);
            application.wait_for_frame(id, expected).await;
            assert_eq!(
                application.windows.frame(id),
                tiling_frame(&application, id)
            );
            assert_ne!(application.windows.frame(id), external);
        }),
    )
    .await
    .expect("drag safety test timed out");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hidden_borderless_fullscreen_movement_to_another_monitor_preserves_external_frame() {
    bounded(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut application = ApplicationFixture::with_monitors(
            "return { border_size = 0 }",
            "return {}",
            vec![
                display(1, "primary", AREA, 1.0),
                display(2, "secondary", secondary, 1.0),
            ],
            MonitorHandle::new(1),
        )
        .await;
        application.workspace("home").await;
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

        application.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        application.windows.external_move(id, secondary);
        application.windows.set_monitor(id, MonitorHandle::new(2));
        application
            .window_server
            .consume_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            });
        application
            .core_handle
            .handle_action(workspace_action("home"));
        let drawing = application
            .wait_for(
                "restored fullscreen on secondary monitor",
                |application, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|reported| reported.frame == secondary)
                        && application
                            .scene
                            .logical()
                            .unwrap()
                            .windows
                            .get(&id)
                            .map(|window| window.display_mode)
                            == Some(dome_core::DisplayMode::Fullscreen)
                        && !application.windows.minimized(id)
                },
            )
            .await;
        assert_eq!(drawing.reported_frames[&id].frame, secondary);
        assert_eq!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .get(&id)
                .map(|window| window.display_mode),
            Some(dome_core::DisplayMode::Fullscreen)
        );
        assert!(!application.windows.minimized(id));
        assert_eq!(application.windows.frame(id), secondary);
        application.tick().await;
        assert_eq!(application.windows.frame(id), secondary);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn restored_fullscreen_preserves_external_frame() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("tile").await;
        let fullscreen = PixelRect::new(-10, -10, 1620, 1020);
        application.windows.external_move(id, fullscreen);
        application
            .native_event(NativeEvent::WindowRestored { hwnd_id: id })
            .await;
        let drawing = application
            .wait_for(
                "restored fullscreen presentation and restriction",
                |application, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|reported| reported.frame == fullscreen)
                        && application
                            .scene
                            .logical()
                            .unwrap()
                            .windows
                            .get(&id)
                            .map(|window| window.display_mode)
                            == Some(dome_core::DisplayMode::Fullscreen)
                },
            )
            .await;
        assert_eq!(drawing.reported_frames[&id].frame, fullscreen);
        assert_eq!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .get(&id)
                .map(|window| window.display_mode),
            Some(dome_core::DisplayMode::Fullscreen)
        );
        assert_eq!(application.windows.frame(id), fullscreen);
        application.tick().await;
        assert_eq!(application.windows.frame(id), fullscreen);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn minimized_movement_clears_reports_until_native_restore() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("tile").await;
        let visible =
            crate::platform::windows::overlays::scene::render_inputs(&application.scene).unwrap();
        assert!(visible.reported_frames.contains_key(&id));
        assert!(
            visible
                .overlays
                .borders
                .iter()
                .any(|border| border.id == id)
        );
        assert!(!application.scene.logical().unwrap().windows[&id].minimized);
        application.windows.show_cmd(id, ShowCmd::Minimize).unwrap();
        application
            .native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: Instant::now(),
            })
            .await;
        let drawing = application
            .wait_for(
                "logical minimization and native presentation removal",
                |application, inputs| {
                    application.scene.logical().unwrap().windows[&id].minimized
                        && !inputs.reported_frames.contains_key(&id)
                        && inputs.overlays.borders.is_empty()
                },
            )
            .await;
        assert!(!drawing.reported_frames.contains_key(&id));
        assert!(drawing.overlays.borders.is_empty());
        assert!(drawing.overlays.retained_borders.contains(&id));
        application.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        application.windows.external_move(id, INITIAL);
        application
            .native_event(NativeEvent::WindowRestored { hwnd_id: id })
            .await;
        let restored = application
            .wait_for("native restore presentation", |application, inputs| {
                !application.scene.logical().unwrap().windows[&id].minimized
                    && inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|reported| reported.frame == INITIAL)
                    && !inputs.overlays.borders.is_empty()
            })
            .await;
        assert_eq!(restored.reported_frames[&id].frame, INITIAL);
        assert!(!restored.overlays.borders.is_empty());
    })
    .await;
}
