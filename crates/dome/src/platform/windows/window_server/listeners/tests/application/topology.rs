use super::*;
use crate::action::WorkspaceState;
use crate::platform::windows::window_server::handle::OFFSCREEN_POS;
use dome_core::{Length, LimitUpdate};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn initial_topology_places_windows_with_each_native_monitor_scale() {
    bounded(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut application = ApplicationFixture::with_monitors(
            "return { border_size = 0, reserved_area = function(monitor) return { top = if monitor.name == 'same #1' then 30 else 10 } end }",
            "return {}",
            vec![display(2, "same", secondary, 2.0), display(1, "same", AREA, 1.0)],
            dome_core::MonitorHandle::new(1),
        ).await;
        assert_eq!(application.scene.logical().unwrap().focused_monitor, dome_core::MonitorHandle::new(1));
        let id = application.window("initial topology").await;
        let drawings = application.tick().await;
        assert_eq!(drawings.reported_frames[&id].scale, 1.0);
        assert_eq!(application.scene.logical().unwrap().monitors.iter().find(|monitor| monitor.handle == dome_core::MonitorHandle::new(2)).unwrap().scale, Some(2.0));
        assert_eq!(application.windows.frame(id), PixelRect::new(0, 30, 1600, 970));
        application.action(Action::Move {
            target: crate::action::MoveTarget::Workspace { name: "0".into(), monitor: Some("same #2".into()) },
        }).await;
        let _drawings = application.action(Action::Focus {
            target: FocusTarget::Workspace { name: "0".into(), monitor: Some("same #2".into()) },
        }).await;
        application.wait_for_frame(id, PixelRect::new(1600, 20, 1200, 880)).await;
        assert_eq!(application.windows.frame(id), PixelRect::new(1600, 20, 1200, 880));
        assert_eq!(application.windows.frame(id), tiling_frame(&application, id));
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn monitor_rename_work_area_and_scale_update_queries_and_application_geometry() {
    bounded(async {
        let mut application =
            ApplicationFixture::new("return { border_size = 10 }", "return {}").await;
        let id = application.window("scaled").await;
        let original = application.tick().await;
        let original_frame = application.windows.frame(id);
        application
            .monitors(vec![display(
                1,
                "renamed",
                PixelRect::new(100, 50, 1400, 900),
                2.0,
            )])
            .await;
        let updated = application
            .wait_for(
                "renamed monitor rendering and native geometry",
                |application, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|frame| frame.scale == 2.0)
                        && application.windows.frame(id) == PixelRect::new(120, 70, 1360, 860)
                },
            )
            .await;
        assert_eq!(updated.reported_frames[&id].scale, 2.0);
        assert_eq!(original.reported_frames[&id].scale, 1.0);
        let monitors = &application.scene.logical().unwrap().monitors;
        assert_eq!(monitors.len(), 1);
        assert_eq!(monitors[0].device_name, "renamed");
        assert_eq!(monitors[0].unique_name, "renamed");
        assert_eq!(monitors[0].gdi_device.as_deref(), Some("DISPLAY1"));
        assert_eq!(monitors[0].system_work_area.x().value(), 100);
        assert_eq!(monitors[0].system_work_area.width().value(), 1400);
        assert_eq!(
            application.windows.frame(id),
            PixelRect::new(120, 70, 1360, 860)
        );
        assert_eq!(
            application.windows.frame(id),
            tiling_frame(&application, id)
        );
        assert_ne!(application.windows.frame(id), original_frame);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unavailable_monitor_scale_preserves_backend_placement_without_drawing_scale() {
    bounded(async {
        let mut application =
            ApplicationFixture::new("return { border_size = 10 }", "return {}").await;
        let id = application.window("unreadable scale").await;
        let mut monitor = display(1, "primary", AREA, 2.0);
        application.monitors(vec![monitor.clone()]).await;
        let readable = application
            .wait_for(
                "readable monitor scale and native geometry",
                |application, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|frame| frame.scale == 2.0)
                        && inputs.taskbar.get(&id) == Some(&true)
                        && application.windows.frame(id) == PixelRect::new(20, 20, 1560, 960)
                },
            )
            .await;
        assert_eq!(readable.reported_frames[&id].scale, 2.0);
        assert!(readable.taskbar[&id]);
        assert_eq!(
            application.windows.frame(id),
            PixelRect::new(20, 20, 1560, 960)
        );
        monitor.scale = None;
        application.monitors(vec![monitor.clone()]).await;
        let unreadable = application
            .wait_for(
                "unavailable scale preserves backend placement",
                |application, inputs| {
                    application.windows.frame(id) == PixelRect::new(10, 10, 1580, 980)
                        && inputs.reported_frames.is_empty()
                        && inputs.taskbar.get(&id) == Some(&false)
                },
            )
            .await;
        assert!(unreadable.overlays.borders.is_empty());
        assert!(unreadable.reported_frames.is_empty());
        assert!(!unreadable.taskbar[&id]);
        assert!(unreadable.overlays.retained_borders.contains(&id));
        assert_eq!(
            application.windows.frame(id),
            PixelRect::new(10, 10, 1580, 980)
        );
        assert_eq!(application.scene.logical().unwrap().monitors[0].scale, None);
        monitor.scale = Some(1.5);
        application.monitors(vec![monitor]).await;
        let recovered = application
            .wait_for(
                "recovered drawing scale and native geometry",
                |application, inputs| {
                    inputs
                        .reported_frames
                        .get(&id)
                        .is_some_and(|frame| frame.scale == 1.5)
                        && inputs.taskbar.get(&id) == Some(&true)
                        && application.windows.frame(id) == PixelRect::new(15, 15, 1570, 970)
                },
            )
            .await;
        assert_eq!(recovered.reported_frames[&id].scale, 1.5);
        assert!(recovered.taskbar[&id]);
        assert_eq!(
            application.windows.frame(id),
            PixelRect::new(15, 15, 1570, 970)
        );
        assert_eq!(
            tiling_frame(&application, id),
            application.windows.frame(id)
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn detached_monitor_parks_workspace_and_return_restamps_native_identity_and_geometry() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let secondary_area = PixelRect::new(1600, 0, 1200, 900);
        application
            .monitors(vec![
                display(1, "primary", AREA, 1.0),
                display(2, "secondary", secondary_area, 1.0),
            ])
            .await;
        let previous_identity = application
            .scene
            .logical()
            .unwrap()
            .monitors
            .iter()
            .find(|monitor| monitor.handle != dome_core::MonitorHandle::new(1))
            .unwrap()
            .handle;
        application
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "remote".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let id = application.window("remote window").await;
        assert_eq!(application.windows.frame(id), secondary_area);
        application
            .monitors(vec![display(1, "primary", AREA, 1.0)])
            .await;
        let detached = application
            .wait_for(
                "detached monitor parks native window",
                |application, inputs| {
                    application.windows.frame(id).x() == OFFSCREEN_POS
                        && !inputs.reported_frames.contains_key(&id)
                        && !inputs.overlays.borders.iter().any(|border| border.id == id)
                },
            )
            .await;
        let detached_monitors = &application.scene.logical().unwrap().monitors;
        assert_eq!(detached_monitors.len(), 1);
        assert!(
            !detached_monitors
                .iter()
                .any(|monitor| monitor.handle == previous_identity)
        );
        assert!(!detached.reported_frames.contains_key(&id));
        assert!(
            !detached
                .overlays
                .borders
                .iter()
                .any(|border| border.id == id)
        );
        assert_eq!(application.windows.frame(id).x(), OFFSCREEN_POS);
        let parked = crate::platform::windows::dome::layout::workspaces_from_published(
            application.scene.logical().unwrap(),
        )
        .into_iter()
        .find(|workspace| workspace.name == "remote")
        .unwrap();
        assert_eq!(parked.state, WorkspaceState::Parked);
        assert_eq!(parked.gdi_device, None);
        assert!(!parked.is_visible);
        let returned_area = PixelRect::new(1600, 20, 1300, 880);
        application
            .monitors(vec![
                display(1, "primary", AREA, 1.0),
                display(3, "secondary", returned_area, 1.5),
            ])
            .await;
        let current_identity = application
            .scene
            .logical()
            .unwrap()
            .monitors
            .iter()
            .find(|monitor| monitor.handle != dome_core::MonitorHandle::new(1))
            .unwrap()
            .handle;
        assert_ne!(current_identity, previous_identity);
        let attached = crate::platform::windows::dome::layout::workspaces_from_published(
            application.scene.logical().unwrap(),
        )
        .into_iter()
        .find(|workspace| workspace.name == "remote")
        .unwrap();
        assert_eq!(attached.state, WorkspaceState::Attached);
        assert_eq!(attached.gdi_device.as_deref(), Some("DISPLAY3"));
        application
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "remote".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        application.wait_for_frame(id, returned_area).await;
        assert_eq!(application.windows.frame(id), returned_area);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn monitor_rename_recomputes_reserved_area_and_native_geometry() {
    bounded(async {
        let mut application = ApplicationFixture::new(
            "return { border_size = 0, reserved_area = function(monitor) if monitor.name == 'primary' then return { top = 40 } else return { left = 70 } end end }",
            "return {}",
        ).await;
        let id = application.window("reserved").await;
        assert_eq!(application.windows.frame(id), PixelRect::new(0, 40, 1600, 960));
        application.monitors(vec![display(1, "renamed", AREA, 1.0)]).await;
        application.wait_for_frame(id, PixelRect::new(70, 0, 1530, 1000)).await;
        assert_eq!(application.windows.frame(id), PixelRect::new(70, 0, 1530, 1000));
        assert_eq!(tiling_frame(&application, id), application.windows.frame(id));
        assert_eq!(application.scene.logical().unwrap().monitors[0].unique_name, "renamed");
        application.tick().await;
        assert_eq!(application.windows.frame(id), PixelRect::new(70, 0, 1530, 1000));
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn configuration_reload_changes_published_geometry_and_platform_settings() {
    tokio::time::resume();
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("configuration").await;
        assert_eq!(application.windows.frame(id), AREA);
        assert_eq!(application.requested_log_levels.borrow().len(), 1);
        assert_eq!(*application.requested_start_at_login.borrow(), [false]);
        application.requested_log_levels.borrow_mut().clear();
        application.requested_start_at_login.borrow_mut().clear();
        std::fs::write(
            application.directory.path().join("config.lua"),
            "return { border_size = 12, log_level = 'error', start_at_login = true, reserved_area = function() return { top = 30 } end }",
        ).unwrap();
        application.core_handle.reload();
        application.wait_for_frame(id, PixelRect::new(12, 42, 1576, 946)).await;
        assert_eq!(
            application.requested_log_levels.borrow().iter().map(|level| level.as_str()).collect::<Vec<_>>(),
            ["error"]
        );
        assert_eq!(*application.requested_start_at_login.borrow(), [true]);
        application.wait_for_frame(id, PixelRect::new(12, 42, 1576, 946)).await;
        assert_eq!(
            application.windows.frame(id),
            PixelRect::new(12, 42, 1576, 946)
        );
        assert_eq!(tiling_frame(&application, id), application.windows.frame(id));
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn native_maximum_constraint_limits_master_geometry_until_explicit_clear() {
    bounded(async {
        let mut application =
            ApplicationFixture::new("return { border_size = 0, layout = 'master' }", "return {}")
                .await;
        let first = application.window("master").await;
        let second = application.window("secondary").await;
        application.core_handle.set_focus(first);
        application
            .wait_for("master selected before Grow", |application, _| {
                application.scene.logical().unwrap().selected_window == Some(first)
            })
            .await;
        assert!(application.windows.frame(first).width() > Length::new(400));
        let _constrained = application
            .notify(WindowNotification::ConstraintsChanged {
                window_id: first,
                constraints: LimitObservation {
                    max_width: LimitUpdate::Set(FractionalLength::new(400.0)),
                    ..LimitObservation::default()
                },
            })
            .await;
        application
            .wait_for(
                "maximum constraint limits native geometry",
                |application, _| {
                    application.windows.frame(first).width() <= Length::new(400)
                        && application.windows.frame(first) == tiling_frame(application, first)
                },
            )
            .await;
        assert!(application.windows.frame(first).width() <= Length::new(400));
        assert_eq!(
            application.windows.frame(first),
            tiling_frame(&application, first)
        );
        let previous_second = application.windows.frame(second);
        application.action(Action::Grow).await;
        application
            .wait_for("Grow reaches native secondary pane", |application, _| {
                application.windows.frame(second) != previous_second
                    && application.windows.frame(second) == tiling_frame(application, second)
                    && application.windows.frame(first) == tiling_frame(application, first)
            })
            .await;
        assert_eq!(application.windows.frame(first).width(), Length::new(400));
        application
            .notify(WindowNotification::ConstraintsChanged {
                window_id: first,
                constraints: LimitObservation {
                    max_width: LimitUpdate::Cleared,
                    ..LimitObservation::default()
                },
            })
            .await;
        application
            .wait_for(
                "cleared maximum expands native geometry",
                |application, _| application.windows.frame(first).width() > Length::new(400),
            )
            .await;
        assert!(application.windows.frame(first).width() > Length::new(400));
    })
    .await;
}
