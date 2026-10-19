pub(crate) mod fixtures;

use crate::action::{Action, FocusTarget, MonitorTarget, MoveTarget};
use crate::publication::{Attachment, CompositorCommand};
use crate::tests::fixtures::test_dome::{TestDome, window_in};
use crate::{FractionalLength, Logical, MonitorHandle, PixelRect, ReportedMonitor, WindowHandle};
use crate::{LimitObservation, LimitUpdate};

#[test]
fn initial_topology_selects_primary_and_exposes_every_monitor() {
    let mut east = reported("east", 100, 21);
    east.cg_display_id = Some(21);
    east.gdi_device = Some("DISPLAY21".into());
    let mut dome = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![east, reported("primary", 0, 22), reported("west", -100, 23)],
        MonitorHandle::new(22),
    )
    .unwrap();
    let state = dome.published_state();
    assert_eq!(state.focused_monitor, MonitorHandle::new(22));
    assert_eq!(state.monitors.len(), 3);
    for (name, x, display_id, device) in [
        ("east", 100, Some(21), Some("DISPLAY21")),
        ("primary", 0, None, None),
        ("west", -100, None, None),
    ] {
        let monitor = state
            .monitors
            .iter()
            .find(|monitor| monitor.unique_name == name)
            .unwrap();
        assert_eq!(monitor.work_area.x().value(), x);
        assert_eq!(monitor.cg_display_id, display_id);
        assert_eq!(monitor.gdi_device.as_deref(), device);
    }
    assert_eq!(
        state
            .monitors
            .iter()
            .map(|monitor| (monitor.handle, monitor.work_area))
            .collect::<Vec<_>>(),
        [
            (MonitorHandle::new(21), PixelRect::new(100, 0, 100, 80)),
            (MonitorHandle::new(22), PixelRect::new(0, 0, 100, 80)),
            (MonitorHandle::new(23), PixelRect::new(-100, 0, 100, 80)),
        ]
    );
    let workspaces = &state.workspaces;
    assert_eq!(workspaces.len(), 3);
    assert!(workspaces.iter().all(|workspace| {
        workspace.name == "0"
            && state
                .monitors
                .iter()
                .any(|monitor| monitor.active_workspace == workspace.id)
            && workspace.attachment == Attachment::Attached
    }));
    assert_eq!(
        workspaces
            .iter()
            .find(|workspace| workspace.id == state.focused_workspace)
            .unwrap()
            .monitor,
        MonitorHandle::new(22)
    );
    dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    for (name, title, x) in [("east", "window 2", 100), ("west", "window 3", -100)] {
        dome.run_action(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name(name.into()),
            },
        });
        dome.published_state();
        dome.open_focused(window_in(title, PixelRect::new(x, 0, 100, 80)));
    }
    let state = dome.published_state();
    for (monitor, window) in state.monitors.iter().zip([1, 0, 2]) {
        assert_eq!(
            tiling_windows(active_workspace(&state, monitor)),
            [WindowHandle::new(window)]
        );
    }
}

#[test]
fn initial_duplicate_names_load_default_and_named_saved_workspaces() {
    let layout = r#"
        return {
            ["same #1"] = {
                ["0"] = { layout = "partition_tree", tree = { title = "window 1" } },
                code = { layout = "partition_tree", tree = { title = "window 3" } },
            },
            ["same #2"] = {
                ["0"] = { layout = "partition_tree", tree = { title = "window 2" } },
                code = { layout = "partition_tree", tree = { title = "window 4" } },
            },
            same = { ["0"] = { layout = "partition_tree", tree = { title = "window 5" } } },
        }
    "#;
    let mut dome = TestDome::try_boot_with_topology(
        "return {}",
        Some(layout),
        vec![reported("same", 100, 31), reported("same", 0, 32)],
        MonitorHandle::new(31),
    )
    .unwrap();
    assert_eq!(dome.monitor_names(), ["same #2", "same #1"]);
    for (window, handle, workspace) in
        [(1, 32, "0"), (2, 31, "0"), (3, 32, "code"), (4, 31, "code")]
    {
        let selected = dome.open_focused(window_in(
            &format!("window {window}"),
            PixelRect::new(0, 0, 100, 80),
        ));
        let state = dome.published_state();
        assert_eq!(state.focused_monitor, MonitorHandle::new(handle));
        assert_eq!(state.selected_window, Some(selected));
        assert_eq!(
            state
                .workspaces
                .iter()
                .find(|workspace| workspace.id == state.focused_workspace)
                .unwrap()
                .name,
            workspace
        );
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("same #1".into()),
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    let selected = dome.open_focused(window_in("window 5", PixelRect::new(0, 0, 100, 80)));
    let state = dome.published_state();
    assert_eq!(state.focused_monitor, MonitorHandle::new(32));
    assert_eq!(state.selected_window, Some(selected));
}

#[test]
fn monitor_batch_placements_keep_caller_handles_and_initial_primary() {
    let primary = MonitorHandle::new(132);
    let mut dome = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![reported("primary", 0, 132)],
        primary,
    )
    .unwrap();
    dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    let assigned = [MonitorHandle::new(100), primary, MonitorHandle::new(102)];
    dome.apply_reported_monitors(
        vec![
            reported("east", 100, 100),
            reported("primary", 0, 132),
            reported("west", -100, 102),
        ],
        primary,
    );
    let state = dome.published_state();
    for (id, x) in assigned.into_iter().zip([100, 0, -100]) {
        let monitor = state
            .monitors
            .iter()
            .find(|monitor| monitor.handle == id)
            .unwrap();
        assert_eq!(monitor.work_area, PixelRect::new(x, 0, 100, 80));
    }
    assert_eq!(state.focused_monitor, primary);
    assert!(has_layout_entry(&state, WindowHandle::new(0)));
    dome.apply_reported_monitors(
        vec![
            reported("west", -200, 102),
            reported("east", 200, 100),
            reported("primary", 0, 132),
        ],
        primary,
    );
    let state = dome.published_state();
    for (id, x) in [assigned[2], assigned[0], primary]
        .into_iter()
        .zip([-200, 200, 0])
    {
        let monitor = state
            .monitors
            .iter()
            .find(|monitor| monitor.handle == id)
            .unwrap();
        assert_eq!(monitor.work_area, PixelRect::new(x, 0, 100, 80));
    }
    assert_eq!(state.workspaces.len(), 3);
}

#[test]
fn primary_role_moves_to_fresh_identity_with_layout_and_parked_workspaces() {
    let old_primary = MonitorHandle::new(132);
    let mut dome = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![reported("primary", 0, 132), reported("east", 100, 107)],
        old_primary,
    )
    .unwrap();
    let first = dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("east".into()),
        },
    });
    dome.published_state();
    let second = dome.open_focused(window_in("window 2", PixelRect::new(100, 0, 100, 80)));
    let fresh_primary = MonitorHandle::new(108);
    dome.apply_reported_monitors(vec![reported("east", 0, 108)], fresh_primary);
    let state = dome.published_state();
    assert_eq!(state.focused_monitor, fresh_primary);
    assert_eq!(state.selected_window, Some(first));
    assert_eq!(state.workspaces.len(), 2);
    assert!(state.workspaces.iter().any(|workspace| workspace.attachment
        == Attachment::Parked {
            origin: "east".into()
        }));

    let returned = MonitorHandle::new(110);
    dome.apply_reported_monitors(
        vec![reported("primary", 0, 108), reported("east", 100, 110)],
        fresh_primary,
    );
    let state = dome.published_state();
    let east = state
        .monitors
        .iter()
        .find(|monitor| monitor.handle == returned)
        .unwrap();
    assert_eq!(tiling_windows(active_workspace(&state, east)), [second]);
    assert!(
        state
            .workspaces
            .iter()
            .all(|workspace| workspace.attachment == Attachment::Attached)
    );
}

#[test]
fn monitor_batch_names_use_the_complete_desired_set() {
    let primary = MonitorHandle::new(132);
    let first = MonitorHandle::new(111);
    let mut dome = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![
            reported("same", 100, 111),
            reported("primary", 0, 132),
            reported("same", 100, 113),
        ],
        primary,
    )
    .unwrap();
    let names = dome.monitor_names();
    assert_eq!(names.len(), 3);
    for name in ["primary", "same #1", "same #2"] {
        assert!(names.iter().any(|actual| actual == name));
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("same #2".into()),
        },
    });
    dome.published_state();
    let window = dome.open_focused(window_in("window 1", PixelRect::new(100, 0, 100, 80)));
    dome.apply_reported_monitors(
        vec![reported("primary", 0, 132), reported("same", 100, 111)],
        primary,
    );
    assert!(dome.published_state().workspaces.iter().any(|workspace| {
        workspace.attachment
            == Attachment::Parked {
                origin: "same #2".into(),
            }
    }));
    dome.apply_reported_monitors(
        vec![
            reported("same", 100, 116),
            reported("same", 100, first.get()),
            reported("primary", 0, primary.get()),
        ],
        primary,
    );
    let state = dome.published_state();
    assert!(
        state
            .workspaces
            .iter()
            .all(|workspace| workspace.attachment == Attachment::Attached)
    );
    assert!(has_layout_entry(&state, window));
}

#[test]
fn explicit_layout_failures_leave_live_frames_untouched() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    dome.open_focused(window_in("window 2", PixelRect::new(0, 0, 100, 80)));
    let original = published_frames(&dome.published_state());

    let missing = dome.try_apply_current_layout().unwrap_err();
    assert!(missing.to_string().contains("layout.lua"), "{missing}");
    assert_eq!(published_frames(&dome.published_state()), original);

    let invalid = dome
        .try_apply_layout("error('invalid layout')")
        .unwrap_err();
    assert!(invalid.to_string().contains("layout.lua"), "{invalid}");
    assert_eq!(published_frames(&dome.published_state()), original);

    dome.effects()
        .borrow_mut()
        .save_completions
        .push_back(Box::pin(async { Err(anyhow::anyhow!("save failed")) }));
    assert_eq!(
        dome.try_save_layout().unwrap_err().to_string(),
        "save failed"
    );
    assert_eq!(published_frames(&dome.published_state()), original);
}

#[test]
fn reload_preserves_layout_path_and_apply_owner() {
    let mut dome = TestDome::new("return {}");
    dome.save_layout();
    assert_eq!(
        dome.effects().borrow().file_reads,
        ["config.lua", "layout.lua"]
    );
    assert!(dome.reload("return {}"));
    assert_eq!(
        dome.effects().borrow().file_reads,
        ["config.lua", "layout.lua", "config.lua"]
    );
    dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    dome.open_focused(window_in("window 2", PixelRect::new(0, 0, 100, 80)));
    let before = published_frames(&dome.published_state());
    dome.apply_layout(
        r#"return { primary = { ["0"] = { layout = "partition_tree", tree = { split = "vertical", children = { { title = "window 1" }, { title = "window 2" } } } } } }"#,
    );
    assert_ne!(published_frames(&dome.published_state()), before);
    assert_eq!(
        dome.effects().borrow().file_reads,
        ["config.lua", "layout.lua", "config.lua", "layout.lua"]
    );
}

#[test]
fn launch_completion_reports_ready_success_and_error() {
    for succeeds in [false, true] {
        let mut dome = TestDome::new("return {}");
        dome.effects()
            .borrow_mut()
            .launch_completions
            .push_back(Box::pin(async move {
                if succeeds {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!("launch failed"))
                }
            }));
        let result = dome.launch_completion("launch-only");
        let effects = dome.effects().borrow();
        assert_eq!(effects.launched, ["launch-only"]);
        assert!(effects.executed.is_empty());
        if succeeds {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().to_string(), "launch failed");
        }
    }
}

#[test]
fn action_effects_are_immediate_and_propagate_errors() {
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Grow);
    let window = dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    dome.run_action(Action::Close);
    let launch = dome
        .handle()
        .handle_action_with_completion(Action::Execute {
            command: "launch-only".to_owned(),
        });
    drop(launch);
    dome.run_action(Action::Execute {
        command: "captured-and-dropped".to_owned(),
    });
    dome.run_action(Action::Exit);
    let update = dome.publish(dome.now());
    assert_eq!(update.commands, [CompositorCommand::Close(window)]);
    let effects = dome.effects().borrow();
    assert_eq!(effects.launched, ["launch-only"]);
    assert_eq!(effects.executed, ["captured-and-dropped"]);
    assert!(effects.exited);
}

#[test]
fn admission_and_readmission_use_handles_and_stale_observations_do_nothing() {
    let mut dome = TestDome::new("return { ignore = { { title = 'ignored' } } }");
    let handle = WindowHandle::new(isize::MAX);
    let frame = PixelRect::<Logical>::new(0, 0, 100, 80);
    dome.open_as(handle, window_in("ignored", frame));
    dome.set_corner_radius(handle, FractionalLength::new(12.0));
    assert!(!dome.published_state().windows.contains_key(&handle));

    dome.open_as(handle, window_in("first", frame));
    assert_eq!(dome.published_state().selected_window, None);
    dome.focus(handle);
    dome.minimize(handle);
    let state = dome.published_state();
    assert!(state.windows[&handle].minimized);
    assert_eq!(state.windows[&handle].metadata.title(), Some("first"));

    dome.close(handle);
    dome.close(handle);
    dome.set_corner_radius(handle, FractionalLength::new(12.0));
    dome.focus(handle);
    dome.set_title(handle, "stale");
    dome.set_constraint(handle, LimitObservation::default());
    dome.minimize(handle);
    dome.unminimize(handle);
    dome.set_fullscreen(handle);
    dome.unset_fullscreen(handle);
    dome.run_action(Action::UnminimizeWindow { id: handle });
    assert!(!dome.published_state().windows.contains_key(&handle));

    dome.open_as(handle, window_in("replacement", frame));
    let state = dome.published_state();
    let [(_, crate::WorkspaceEntry::Tiling { corner_radius, .. })] =
        active_workspace(&state, &state.monitors[0])
            .layout
            .as_slice()
    else {
        panic!("one tiling entry expected");
    };
    assert_eq!(*corner_radius, FractionalLength::ZERO);
    dome.minimize(handle);
    let state = dome.published_state();
    assert!(state.windows[&handle].minimized);
    assert_eq!(state.windows[&handle].metadata.title(), Some("replacement"));
    dome.run_action(Action::UnminimizeWindow { id: handle });
    assert_eq!(
        dome.publish(dome.now()).commands,
        [CompositorCommand::Restore(handle)]
    );
}

#[test]
fn immediate_window_effects_validate_membership_without_changing_it() {
    let mut dome = TestDome::new("return {}");
    let id = WindowHandle::new(1);
    let restore = Action::UnminimizeWindow { id };
    dome.run_action(Action::Close);
    dome.run_action(restore.clone());
    assert!(dome.publish(dome.now()).commands.is_empty());

    dome.open_as(id, window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    dome.focus(id);
    dome.run_action(restore.clone());
    dome.run_action(Action::Close);
    let update = dome.publish(dome.now());
    assert_eq!(update.commands, [CompositorCommand::Close(id)]);
    assert!(has_layout_entry(&update.state, id));

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "other".into(),
            monitor: None,
        },
    });
    dome.run_action(restore.clone());
    assert!(
        !dome
            .publish(dome.now())
            .commands
            .iter()
            .any(|command| matches!(command, CompositorCommand::Restore(_)))
    );

    dome.minimize(id);
    dome.publish(dome.now());
    dome.run_action(restore.clone());
    dome.run_action(restore.clone());
    assert_eq!(
        dome.publish(dome.now())
            .commands
            .iter()
            .filter(|command| matches!(command, CompositorCommand::Restore(_)))
            .count(),
        2
    );
    assert!(dome.published_state().windows[&id].minimized);

    dome.unminimize(id);
    dome.run_action(restore.clone());
    assert!(dome.publish(dome.now()).commands.is_empty());
    dome.minimize(id);
    dome.close(id);
    dome.run_action(restore);
    let update = dome.publish(dome.now());
    assert!(update.commands.is_empty());
    assert!(
        update
            .state
            .windows
            .values()
            .all(|window| !window.minimized)
    );
}

#[test]
fn tab_targets_survive_sibling_removal_and_reject_a_different_parent() {
    let mut dome = TestDome::new("return {}");
    for id in 1..=4 {
        dome.open_as(
            WindowHandle::new(id),
            window_in(&format!("window {id}"), PixelRect::new(0, 0, 100, 80)),
        );
        dome.focus(WindowHandle::new(id));
    }
    dome.run_action(Action::Toggle {
        target: crate::action::ToggleTarget::Layout,
    });
    let state = dome.published_state();
    let container = &active_workspace(&state, &state.monitors[0]).containers[0];
    let container_id = container.id;
    let target = container.tabs[2].child;
    assert_eq!(target, crate::Child::Window(WindowHandle::new(3)));
    dome.close(WindowHandle::new(1));
    dome.click_tab(container_id, target);
    assert_eq!(
        dome.published_state().selected_window,
        Some(WindowHandle::new(3))
    );
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "other".into(),
            monitor: None,
        },
    });
    let before = dome.published_state();
    assert!(
        active_workspace(&before, &before.monitors[0])
            .containers
            .iter()
            .any(|current| current.id == container_id)
    );
    dome.click_tab(container_id, target);
    dome.click_tab(container_id, crate::Child::Window(WindowHandle::new(1)));
    assert_eq!(
        dome.published_state().selected_window,
        before.selected_window
    );
}

#[test]
fn corner_radius_follows_windows_through_minimization_and_display_modes() {
    for layout in ["partition_tree", "master", "scrolling"] {
        let mut dome = TestDome::new(&format!("return {{ layout = '{layout}' }}"));
        let handle = dome
            .open_focused(window_in("rounded", PixelRect::new(0, 0, 100, 80)).corner_radius(8.0));
        for radius in [8.0, 4.0] {
            if radius == 4.0 {
                dome.set_corner_radius(handle, FractionalLength::new(radius));
            }
            let state = dome.published_state();
            let [(id, crate::WorkspaceEntry::Tiling { corner_radius, .. })] =
                active_workspace(&state, &state.monitors[0])
                    .layout
                    .as_slice()
            else {
                panic!("one tiling entry expected for {layout}");
            };
            assert_eq!(*id, handle);
            assert_eq!(*corner_radius, FractionalLength::new(radius));
        }
        dome.minimize(handle);
        dome.set_corner_radius(handle, FractionalLength::ZERO);
        assert!(!has_layout_entry(&dome.published_state(), handle));
        assert!(dome.published_state().windows[&handle].minimized);
        dome.unminimize(handle);
        let state = dome.published_state();
        let [(_, crate::WorkspaceEntry::Tiling { corner_radius, .. })] =
            active_workspace(&state, &state.monitors[0])
                .layout
                .as_slice()
        else {
            panic!("one tiling entry expected for {layout}");
        };
        assert_eq!(*corner_radius, FractionalLength::new(4.0));
        dome.focus(handle);
        dome.run_action(Action::Toggle {
            target: crate::action::ToggleTarget::Float,
        });
        let state = dome.published_state();
        let [(id, crate::WorkspaceEntry::Float { corner_radius, .. })] =
            active_workspace(&state, &state.monitors[0])
                .layout
                .as_slice()
        else {
            panic!("one float entry expected for {layout}");
        };
        assert_eq!((*id, *corner_radius), (handle, FractionalLength::new(4.0)));
        dome.set_corner_radius(handle, FractionalLength::new(3.0));
        let state = dome.published_state();
        let [(_, crate::WorkspaceEntry::Float { corner_radius, .. })] =
            active_workspace(&state, &state.monitors[0])
                .layout
                .as_slice()
        else {
            panic!("one float entry expected for {layout}");
        };
        assert_eq!(*corner_radius, FractionalLength::new(3.0));
    }
}

#[test]
fn managed_handles_include_hidden_and_minimized_windows_until_removal() {
    let mut dome = TestDome::new("return {}");
    let hidden = dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "other".into(),
            monitor: None,
        },
    });
    let minimized = dome.open_focused(window_in("window 2", PixelRect::new(0, 0, 100, 80)));
    dome.minimize(minimized);
    let state = dome.published_state();
    let mut handles = state.windows.keys().copied().collect::<Vec<_>>();
    handles.sort();
    assert_eq!(handles, [hidden, minimized]);
    assert!(!has_layout_entry(&state, hidden));
    assert!(!has_layout_entry(&state, minimized));
    assert!(!state.windows[&hidden].minimized);
    assert!(state.windows[&minimized].minimized);
    dome.set_fullscreen(hidden);
    dome.set_fullscreen(hidden);
    assert!(dome.published_state().windows.contains_key(&hidden));
    dome.close(hidden);
    dome.close(minimized);
    assert!(dome.published_state().windows.is_empty());
}

#[test]
fn absent_scale_uses_layout_fallback_without_publishing_an_observation() {
    for layout in ["partition_tree", "master", "scrolling"] {
        let (dense, fallback_frames, dense_frames) =
            scale_two_after_absent_scale::<Logical>(layout);
        assert_eq!(dense_frames, fallback_frames, "{layout}");
        assert_eq!(dense.border_thickness, crate::Length::new(4));
        assert_eq!(dense.work_area, PixelRect::new(0, 10, 100, 70));

        let (dense, fallback_frames, dense_frames) =
            scale_two_after_absent_scale::<crate::Physical>(layout);
        assert_ne!(dense_frames, fallback_frames, "{layout}");
        assert_eq!(dense.border_thickness, crate::Length::new(8));
        assert_eq!(dense.work_area, PixelRect::new(0, 20, 100, 60));
    }
}

type ScaleLayoutOutcome<U> = (
    crate::PublishedMonitor<U>,
    Vec<(WindowHandle, PixelRect<U>)>,
    Vec<(WindowHandle, PixelRect<U>)>,
);

fn scale_two_after_absent_scale<U: crate::UnitKind>(layout: &str) -> ScaleLayoutOutcome<U> {
    let config = format!(
        "return {{ layout = '{layout}', border_size = 4, reserved_area = function() return {{ top = 10 }} end }}"
    );
    let rectangle = PixelRect::<U>::new(0, 0, 100, 80);
    let missing = ReportedMonitor {
        handle: MonitorHandle::new(132),
        device_name: "primary".to_owned(),
        bounds: rectangle.to_dimension(),
        work_area: rectangle,
        scale: None,
        cg_display_id: None,
        gdi_device: None,
    };
    let mut dome = TestDome::try_boot_with_topology(
        &config,
        None,
        vec![missing.clone()],
        MonitorHandle::new(132),
    )
    .unwrap();
    dome.open_focused(window_in("window 1", rectangle));
    dome.open_focused(window_in("window 2", rectangle));
    let fallback_state = dome.published_state();
    let fallback_frames = published_frames(&fallback_state);
    assert_eq!(fallback_state.monitors[0].scale, None);
    assert_eq!(
        fallback_state.monitors[0].work_area,
        PixelRect::new(0, 10, 100, 70)
    );
    assert_eq!(
        fallback_state.monitors[0].border_thickness,
        crate::Length::new(4)
    );

    let mut observed = missing.clone();
    observed.scale = Some(1.0);
    dome.apply_reported_monitors(vec![observed.clone()], MonitorHandle::new(132));
    assert_eq!(
        published_frames(&dome.published_state()),
        fallback_frames,
        "{layout}"
    );
    assert_eq!(dome.published_state().monitors[0].scale, Some(1.0));

    observed.scale = Some(2.0);
    dome.apply_reported_monitors(vec![observed], MonitorHandle::new(132));
    let dense_state = dome.published_state();
    let dense = dense_state.monitors[0].clone();
    assert_eq!(dense.scale, Some(2.0));
    let dense_frames = published_frames(&dense_state);

    dome.apply_reported_monitors(vec![missing], MonitorHandle::new(132));
    let fallback_again = dome.published_state();
    assert_eq!(
        published_frames(&fallback_again),
        fallback_frames,
        "{layout}"
    );
    assert_eq!(fallback_again.monitors[0].scale, None);
    (dense, fallback_frames, dense_frames)
}

#[test]
fn full_bounds_survive_work_area_reservation_fullscreen_and_topology_changes() {
    let mut primary = reported("primary", 0, 132);
    primary.bounds.height = FractionalLength::new(900.5);
    primary.bounds.x = crate::FractionalCoordinate::new(-0.25);
    primary.work_area = PixelRect::new(0, 20, 100, 60);
    primary.scale = Some(2.0);
    let secondary = reported("secondary", 100, 133);
    let mut dome = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![primary.clone(), secondary.clone()],
        MonitorHandle::new(132),
    )
    .unwrap();
    let handle = dome.open_focused(window_in("window 1", primary.work_area));
    dome.set_fullscreen(handle);
    let fullscreen = dome.published_state();
    let monitor = fullscreen
        .monitors
        .iter()
        .find(|monitor| monitor.handle == primary.handle)
        .unwrap();
    assert_eq!(monitor.bounds, primary.bounds);
    assert_eq!(monitor.scale, Some(2.0));
    assert_eq!(monitor.work_area, primary.work_area);
    assert_eq!(
        active_workspace(&fullscreen, monitor).fullscreen,
        Some(handle)
    );

    assert!(dome.reload(
        "return { reserved_area = function(monitor) return { top = monitor.name == 'primary' and 1000 or 0 } end }"
    ));
    let empty = dome.published_state();
    assert_eq!(empty.monitors.len(), 2);
    let monitor = empty
        .monitors
        .iter()
        .find(|monitor| monitor.handle == primary.handle)
        .unwrap();
    assert!(monitor.work_area.is_empty());
    assert_eq!(monitor.bounds, primary.bounds);
    assert_eq!(monitor.scale, Some(2.0));

    assert!(dome.reload("return {}"));
    assert_eq!(
        dome.published_state().monitors[0].work_area,
        primary.work_area
    );
    dome.apply_reported_monitors(vec![primary.clone()], primary.handle);
    assert_eq!(dome.published_state().monitors.len(), 1);
    let mut returned = secondary;
    returned.bounds.height = FractionalLength::new(800.25);
    returned.scale = None;
    dome.apply_reported_monitors(vec![primary, returned.clone()], returned.handle);
    let visible = dome.published_state();
    let monitor = visible
        .monitors
        .iter()
        .find(|monitor| monitor.handle == returned.handle)
        .unwrap();
    assert_eq!(monitor.bounds, returned.bounds);
    assert_eq!(monitor.scale, None);
}

#[test]
fn initial_topology_rejects_invalid_observed_scale() {
    let mut invalid = reported("primary", 0, 132);
    invalid.scale = Some(f64::NAN);
    let error =
        TestDome::try_boot_with_topology("return {}", None, vec![invalid], MonitorHandle::new(132))
            .err()
            .expect("invalid scale should be rejected");
    assert!(
        error
            .to_string()
            .contains("observed monitor scale must be finite and positive"),
        "unexpected error: {error}",
    );
}

#[test]
fn initial_topology_rejects_empty_monitor_set() {
    let error = TestDome::<Logical>::try_boot_with_topology(
        "return {}",
        None,
        vec![],
        MonitorHandle::new(1),
    )
    .err()
    .expect("empty set should be rejected");
    assert!(
        error.to_string().contains("empty"),
        "unexpected error: {error}",
    );
}

#[test]
fn initial_topology_rejects_missing_primary() {
    let error = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![reported("only", 0, 132)],
        MonitorHandle::new(999),
    )
    .err()
    .expect("missing primary should be rejected");
    assert!(
        error.to_string().contains("primary handle"),
        "unexpected error: {error}",
    );
}

#[test]
fn initial_topology_rejects_duplicate_handles() {
    let error = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![reported("a", 0, 132), reported("b", 100, 132)],
        MonitorHandle::new(132),
    )
    .err()
    .expect("duplicate handles should be rejected");
    assert!(
        error.to_string().contains("duplicate"),
        "unexpected error: {error}",
    );
}

#[test]
fn invalid_runtime_scale_rejects_the_whole_batch_before_applying_topology() {
    let primary = reported("primary", 0, 132);
    let mut dome =
        TestDome::try_boot_with_topology("return {}", None, vec![primary], MonitorHandle::new(132))
            .unwrap();
    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut invalid = reported("invalid", 100, 133);
        invalid.scale = Some(scale);
        dome.apply_reported_monitors(
            vec![reported("changed", 20, 132), invalid],
            MonitorHandle::new(133),
        );
        assert_eq!(dome.monitor_names(), ["primary"]);
        let visible = dome.published_state();
        assert_eq!(visible.monitors.len(), 1);
        assert_eq!(
            visible.monitors[0].bounds,
            PixelRect::new(0, 0, 100, 80).to_dimension()
        );
        assert_eq!(visible.monitors[0].scale, Some(1.0));
        assert_eq!(visible.focused_monitor, MonitorHandle::new(132));
    }
}

#[test]
fn invalid_runtime_topology_logs_rejection_without_partial_mutation() {
    let original_primary = MonitorHandle::new(132);
    let mut dome = TestDome::try_boot_with_topology(
        "return {}",
        None,
        vec![reported("primary", 0, 132)],
        original_primary,
    )
    .unwrap();
    let original_names = dome.monitor_names();

    dome.apply_reported_monitors(vec![], original_primary);
    assert_eq!(dome.monitor_names(), original_names);
    assert_eq!(dome.published_state().focused_monitor, original_primary);

    dome.apply_reported_monitors(vec![reported("changed", 20, 132)], MonitorHandle::new(999));
    assert_eq!(dome.monitor_names(), original_names);
    assert_eq!(dome.published_state().focused_monitor, original_primary);

    dome.apply_reported_monitors(
        vec![reported("left", 0, 50), reported("right", 100, 50)],
        MonitorHandle::new(50),
    );
    assert_eq!(dome.monitor_names(), original_names);
    assert_eq!(dome.published_state().focused_monitor, original_primary);
}

#[test]
fn reserved_area_completion_does_not_clear_limits() {
    let primary = reported("primary", 0, 132);
    let mut dome = TestDome::try_boot_with_topology(
        "return { reserved_area = function() return { top = 10 } end }",
        None,
        vec![primary.clone()],
        MonitorHandle::new(132),
    )
    .unwrap();
    let handle = dome.open_focused(window_in("window 1", primary.work_area));
    dome.set_constraint(
        handle,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(50.0)),
            ..Default::default()
        },
    );
    dome.set_fullscreen(handle);

    let state = dome.published_state();
    let new_work_area = state.monitors[0].work_area;
    let entry = state
        .workspaces
        .iter()
        .flat_map(|workspace| &workspace.layout)
        .find_map(|(candidate, entry)| (*candidate == handle).then_some(entry))
        .expect("window should be published in fullscreen layout");
    let crate::publication::WorkspaceEntry::Fullscreen { rectangle, .. } = entry else {
        panic!("expected fullscreen entry, got {entry:?}");
    };
    assert!(
        rectangle.width() < new_work_area.width(),
        "reserved area must not clear learned limits"
    );
}

fn active_workspace<'a, U>(
    state: &'a crate::PublishedState<U>,
    monitor: &crate::PublishedMonitor<U>,
) -> &'a crate::PublishedWorkspace<U> {
    state
        .workspaces
        .iter()
        .find(|workspace| workspace.id == monitor.active_workspace)
        .expect("a monitor's active workspace should be published")
}

fn tiling_windows<U>(workspace: &crate::PublishedWorkspace<U>) -> Vec<WindowHandle> {
    workspace
        .layout
        .iter()
        .filter(|(_, entry)| matches!(entry, crate::WorkspaceEntry::Tiling { .. }))
        .map(|(id, _)| *id)
        .collect()
}

fn has_layout_entry<U>(state: &crate::PublishedState<U>, window: WindowHandle) -> bool {
    state
        .workspaces
        .iter()
        .any(|workspace| workspace.layout.iter().any(|(id, _)| *id == window))
}

fn published_frames<U: crate::UnitKind>(
    state: &crate::PublishedState<U>,
) -> Vec<(WindowHandle, PixelRect<U>)> {
    let mut frames: Vec<_> = active_workspace(state, &state.monitors[0])
        .layout
        .iter()
        .filter_map(|(id, entry)| match entry {
            crate::WorkspaceEntry::Tiling { rectangle, .. } => Some((*id, *rectangle)),
            _ => None,
        })
        .collect();
    frames.sort_by_key(|(id, _)| *id);
    frames
}

fn reported(name: &str, x: i32, handle: isize) -> ReportedMonitor<Logical> {
    ReportedMonitor {
        handle: MonitorHandle::new(handle),
        device_name: name.to_owned(),
        bounds: PixelRect::<Logical>::new(x, 0, 100, 80).to_dimension(),
        work_area: PixelRect::<Logical>::new(x, 0, 100, 80),
        scale: Some(1.0),
        cg_display_id: None,
        gdi_device: None,
    }
}

#[test]
fn raw_open_focused_respects_guard_and_expiry_requires_a_new_observation() {
    let mut dome = TestDome::new("return {}");
    let first = dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    let second = dome.open_focused(window_in("window 2", PixelRect::new(0, 0, 100, 80)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_eq!(dome.published_state().selected_window, Some(first));
    let third = dome.open_focused(window_in("window 3", PixelRect::new(0, 0, 100, 80)));
    dome.focus(second);
    let guarded = dome.published_state();
    assert_eq!(guarded.selected_window, Some(first));
    assert!(guarded.windows[&second].urgent);
    assert!(guarded.windows[&third].urgent);
    dome.advance_time(std::time::Duration::from_millis(400));
    dome.focus(second);
    let before = dome.published_state();
    assert_eq!(before.selected_window, Some(first));
    assert!(before.windows[&second].urgent);
    dome.advance_time(std::time::Duration::from_millis(100));
    let expired = dome.published_state();
    assert_eq!(expired.selected_window, Some(first));
    assert!(expired.windows[&second].urgent);
    dome.focus(second);
    let adopted = dome.published_state();
    assert_eq!(adopted.selected_window, Some(second));
    assert!(!adopted.windows[&second].urgent);
    dome.focus(third);
    let next = dome.published_state();
    assert_eq!(next.selected_window, Some(third));
    assert!(!next.windows[&third].urgent);
}

#[test]
fn missing_monitor_and_window_focus_targets_preserve_selection() {
    let mut dome = TestDome::new("return {}");
    let window = dome.open_focused(window_in("window 1", PixelRect::new(0, 0, 100, 80)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("missing".into()),
        },
    });
    dome.focus(WindowHandle::new(99));
    assert_eq!(dome.published_state().selected_window, Some(window));
}

#[test]
fn fullscreen_covered_tab_click_preserves_selection_through_reveal() {
    for layout in ["partition_tree", "master"] {
        let (mut dome, container) = tabbed_focus_fixture(layout);
        dome.set_fullscreen(WindowHandle::new(3));
        let covered = dome.published_state();
        assert_eq!(covered.selected_window, Some(WindowHandle::new(1)));
        assert_eq!(covered.workspaces[0].fullscreen, Some(WindowHandle::new(3)));
        dome.click_tab(container, crate::Child::Window(WindowHandle::new(2)));
        let discarded = dome.published_state();
        assert_eq!(
            discarded.selected_window,
            Some(WindowHandle::new(1)),
            "{layout}"
        );
        assert_eq!(
            discarded.workspaces[0].selected_window,
            Some(WindowHandle::new(1))
        );
        assert!(discarded.workspaces[0].containers.is_empty());
        dome.close(WindowHandle::new(3));
        let revealed = dome.published_state();
        let tabs = revealed.workspaces[0]
            .containers
            .iter()
            .find(|current| current.id == container)
            .unwrap();
        assert_eq!(
            tabs.tabs[tabs.active_tab_index].child,
            crate::Child::Window(WindowHandle::new(1))
        );
    }
}

#[test]
fn untabbed_layout_rejects_tab_click_without_changing_selection() {
    for layout in ["partition_tree", "master"] {
        let (mut dome, container) = tabbed_focus_fixture(layout);
        dome.run_action(Action::Toggle {
            target: crate::action::ToggleTarget::Layout,
        });
        let state = dome.published_state();
        let workspace = active_workspace(&state, &state.monitors[0]);
        assert!(
            workspace
                .containers
                .iter()
                .all(|current| !current.is_tabbed)
        );
        assert!(tiling_windows(workspace).contains(&WindowHandle::new(2)));
        dome.click_tab(container, crate::Child::Window(WindowHandle::new(2)));
        assert_eq!(
            dome.published_state().selected_window,
            Some(WindowHandle::new(1)),
            "{layout}"
        );
    }
}

#[test]
fn singleton_master_tab_click_keeps_remaining_window_selected() {
    let (mut dome, container) = tabbed_focus_fixture("master");
    dome.close(WindowHandle::new(1));
    dome.close(WindowHandle::new(3));
    assert_eq!(
        dome.published_state().selected_window,
        Some(WindowHandle::new(2))
    );
    dome.click_tab(container, crate::Child::Window(WindowHandle::new(2)));
    assert_eq!(
        dome.published_state().selected_window,
        Some(WindowHandle::new(2))
    );
}

#[test]
fn selected_tab_click_preserves_selection() {
    for layout in ["partition_tree", "master"] {
        let (mut dome, container) = tabbed_focus_fixture(layout);
        dome.click_tab(container, crate::Child::Window(WindowHandle::new(1)));
        assert_eq!(
            dome.published_state().selected_window,
            Some(WindowHandle::new(1)),
            "{layout}"
        );
    }
}

fn tabbed_focus_fixture(layout: &str) -> (TestDome, crate::ContainerId) {
    let mut dome = TestDome::new(&format!(
        "return {{ layout = '{layout}', master = {{ master_count = 3 }} }}"
    ));
    for id in 1..=3 {
        dome.open_as(
            WindowHandle::new(id),
            window_in(&format!("window {id}"), PixelRect::new(0, 0, 100, 80)),
        );
        dome.focus(WindowHandle::new(id));
    }
    dome.focus(WindowHandle::new(1));
    dome.run_action(Action::Toggle {
        target: crate::action::ToggleTarget::Layout,
    });
    let state = dome.published_state();
    let container = active_workspace(&state, &state.monitors[0])
        .containers
        .iter()
        .find(|container| container.is_tabbed)
        .unwrap()
        .id;
    (dome, container)
}
