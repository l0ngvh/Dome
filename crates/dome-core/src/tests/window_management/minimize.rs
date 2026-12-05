use crate::action::{Action, FocusTarget, ToggleTarget};
use insta::assert_snapshot;

use crate::core::{FractionalLength, LimitObservation, LimitUpdate};
use crate::tests::fixtures::{TestDome, fullscreen_window, shown_layout, tiled_windows, window};

#[test]
fn minimize_in_any_display_mode_moves_window_once_to_minimized_list() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.set_fullscreen(w1);

    dome.minimize(w1);
    dome.focus(w2);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    minimized: w1 "w1"
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w2 float highlighted
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    "#);
    dome.minimize(w2);
    let minimized_float = dome.snapshot();
    assert_snapshot!(minimized_float, @r#"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    minimized: w1 "w1", w2 "w2"
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    "#);
    dome.minimize(w2);
    assert_eq!(dome.snapshot(), minimized_float);
    dome.minimize(w0);
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    minimized: w0 "w0", w1 "w1", w2 "w2"
    primary 0,0 100x20 border 1
    "#);
}

#[test]
fn unminimize_restores_window_to_current_workspace_in_display_mode_it_had() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
    let w3 = dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.set_fullscreen(w2);
    dome.minimize(w1);
    dome.minimize(w2);
    dome.minimize(w3);
    let minimized = dome.snapshot();
    dome.unset_fullscreen(w2);
    assert_eq!(dome.snapshot(), minimized);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });

    dome.unminimize(w1);
    dome.focus(w1);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    minimized: w2 "w2", w3 "w3"
    primary 0,0 100x20 border 1
      w1 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    "#);
    dome.unminimize(w3);
    dome.focus(w1);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    minimized: w2 "w2"
    primary 0,0 100x20 border 1
      w1 1,1 98x18 highlighted
      w3 float
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    "#);
    dome.unminimize(w2);
    dome.focus(w1);
    let fullscreen = dome.snapshot();
    assert_snapshot!(fullscreen, @"
    focused w1 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    let switched = dome.publish(dome.now());
    let workspace = switched
        .state
        .workspaces
        .iter()
        .find(|workspace| workspace.name == "0")
        .unwrap();
    assert_eq!(switched.state.focused_workspace, workspace.id);
    assert_eq!(switched.state.selected_window, Some(w0));
    let before_duplicate = dome.snapshot();
    dome.unminimize(w0);
    assert_eq!(dome.snapshot(), before_duplicate);
}

#[test]
fn close_minimized_window_drops_it_from_minimized_list_for_good() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.minimize(w1);

    dome.close(w1);
    dome.focus(w0);
    let closed = dome.snapshot();
    assert_snapshot!(closed, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    dome.unminimize(w1);
    assert_eq!(dome.snapshot(), closed);
}

#[test]
fn restoration_applies_constraint_report_received_while_minimized() {
    let mut dome = TestDome::new("return { layout = 'master' }");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.set_constraint(
        w1,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(20.0)),
            ..Default::default()
        },
    );
    dome.minimize(w1);
    dome.set_constraint(
        w1,
        LimitObservation {
            max_height: LimitUpdate::Set(FractionalLength::new(10.0)),
            ..Default::default()
        },
    );
    dome.unminimize(w1);
    dome.focus(w0);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w1 65,5 20x10
                                                                                                        
     ************************************************                                                   
     *                                              *                                                   
     *                                              *                                                   
     *                                              *                                                   
     *                                              *                +------------------+               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                      w0                      *                |        w1        |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                +------------------+               
     *                                              *                                                   
     *                                              *                                                   
     *                                              *                                                   
     ************************************************
    ");
}

#[test]
fn minimize_lists_windows_with_latest_title_report() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));

    dome.minimize(w2);
    dome.minimize(w0);
    dome.set_title(w2, "renamed");
    dome.focus(w1);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    minimized: w0 "w0", w2 "renamed"
    primary 0,0 100x20 border 1
      w1 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    "#);
}

#[test]
fn restoration_preserves_mode_workspace_and_coverage_in_every_mode() {
    use crate::CompositorCommand;
    use crate::publication::DisplayMode;

    for strategy in ["partition_tree", "master", "scrolling"] {
        for restored_mode in [
            DisplayMode::Tiling,
            DisplayMode::Float,
            DisplayMode::Fullscreen,
        ] {
            for selected_mode in [
                None,
                Some(DisplayMode::Tiling),
                Some(DisplayMode::Float),
                Some(DisplayMode::Fullscreen),
            ] {
                let mut dome = TestDome::new(&format!("return {{ layout = '{strategy}' }}"));
                let restored = open_in_mode(&mut dome, "restored", restored_mode);
                dome.minimize(restored);
                let minimized = dome.publish(dome.now());
                assert!(minimized.state.windows[&restored].minimized);
                assert_eq!(
                    minimized.state.windows[&restored].display_mode,
                    Some(restored_mode)
                );
                assert_eq!(minimized.state.selected_window, None);
                dome.advance_time(std::time::Duration::from_millis(500));

                let selected = selected_mode.map(|mode| open_in_mode(&mut dome, "selected", mode));
                let before = dome.publish(dome.now());
                assert_eq!(
                    before.state.selected_window, selected,
                    "{strategy} opening {selected_mode:?} after minimizing {restored_mode:?}"
                );
                dome.unminimize(restored);
                let after = dome.publish(dome.now());
                let workspace = after
                    .state
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == after.state.focused_workspace)
                    .unwrap();
                assert!(!after.state.windows[&restored].minimized);
                assert_eq!(after.state.windows[&restored].workspace, Some(workspace.id));
                assert_eq!(
                    after.state.windows[&restored].display_mode,
                    Some(restored_mode)
                );
                let coverage = if restored_mode == DisplayMode::Fullscreen {
                    Some(restored)
                } else {
                    fullscreen_window(&before.state.monitors[0].layout)
                };
                assert_eq!(
                    shown_layout(&after.state, workspace.id).and_then(fullscreen_window),
                    coverage
                );
                if let (Some(selected), Some(selected_mode)) = (selected, selected_mode) {
                    assert_eq!(
                        after.state.windows[&selected].display_mode,
                        Some(selected_mode)
                    );
                }
                dome.run_action(Action::Close);
                let closed = dome.publish(dome.now());
                assert!(closed.state.windows.contains_key(&restored));

                dome.advance_time(std::time::Duration::from_millis(500));
                dome.observe_focus(restored);
                let adopted = dome.publish(dome.now());
                assert_eq!(adopted.state.selected_window, Some(restored));
                assert_eq!(
                    fullscreen_window(&adopted.state.monitors[0].layout),
                    coverage
                );
                dome.run_action(Action::Close);
                let closed = dome.publish(dome.now());
                assert_eq!(closed.commands, vec![CompositorCommand::Close(restored)]);
                assert!(closed.state.windows.contains_key(&restored));
                dome.close(restored);
                let destroyed = dome.publish(dome.now());
                assert!(!destroyed.state.windows.contains_key(&restored));
                assert!(destroyed.state.monitors.iter().all(|monitor| {
                    fullscreen_window(&monitor.layout) != Some(restored)
                        && tiled_windows(&monitor.layout)
                            .iter()
                            .all(|(handle, _)| *handle != restored)
                }));
            }
        }
    }
}

#[test]
fn restoration_keeps_tiling_navigation_origin_under_float_and_fullscreen_coverage() {
    use crate::publication::DisplayMode;

    for strategy in ["partition_tree", "master", "scrolling"] {
        for restored_mode in [DisplayMode::Float, DisplayMode::Fullscreen] {
            let mut dome = TestDome::new(&format!("return {{ layout = '{strategy}' }}"));
            let restored = open_in_mode(&mut dome, "restored", restored_mode);
            dome.minimize(restored);
            let left = dome.open_focused(window("left"));
            let right = dome.open_focused(window("right"));
            dome.focus(left);
            dome.unminimize(restored);
            dome.focus(left);
            dome.run_action(Action::Focus {
                target: FocusTarget::Right,
            });
            let navigated = dome.publish(dome.now());
            assert_eq!(
                navigated.state.selected_window,
                Some(right),
                "{strategy} {restored_mode:?}"
            );
            assert_eq!(
                navigated.state.windows[&restored].display_mode,
                Some(restored_mode)
            );
            if restored_mode == DisplayMode::Fullscreen {
                assert_eq!(
                    fullscreen_window(&navigated.state.monitors[0].layout),
                    Some(restored)
                );
            }
        }
    }
}

#[test]
fn restoration_publishes_registry_modes_on_current_workspace() {
    use crate::publication::DisplayMode;

    for strategy in ["partition_tree", "master", "scrolling"] {
        let mut dome = TestDome::new(&format!("return {{ layout = '{strategy}' }}"));
        let original = dome.open_focused(window("original"));
        dome.advance_time(std::time::Duration::from_millis(500));
        let tiling = open_in_mode(&mut dome, "tiling", DisplayMode::Tiling);
        dome.advance_time(std::time::Duration::from_millis(500));
        let floating = open_in_mode(&mut dome, "floating", DisplayMode::Float);
        dome.advance_time(std::time::Duration::from_millis(500));
        let fullscreen = open_in_mode(&mut dome, "fullscreen", DisplayMode::Fullscreen);
        for handle in [tiling, floating, fullscreen] {
            dome.minimize(handle);
        }
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "1".into(),
                monitor: None,
            },
        });
        let destination = dome.publish(dome.now()).state.focused_workspace;
        for (handle, mode) in [
            (tiling, DisplayMode::Tiling),
            (floating, DisplayMode::Float),
            (fullscreen, DisplayMode::Fullscreen),
        ] {
            dome.unminimize(handle);
            let restored = dome.publish(dome.now());
            assert_eq!(restored.state.windows[&handle].workspace, Some(destination));
            assert_eq!(restored.state.windows[&handle].display_mode, Some(mode));
        }
        let covered = dome.publish(dome.now());
        for (handle, mode) in [
            (original, DisplayMode::Tiling),
            (tiling, DisplayMode::Tiling),
            (floating, DisplayMode::Float),
            (fullscreen, DisplayMode::Fullscreen),
        ] {
            assert_eq!(covered.state.windows[&handle].display_mode, Some(mode));
        }
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "0".into(),
                monitor: None,
            },
        });
        let switched = dome.publish(dome.now());
        assert_ne!(switched.state.focused_workspace, destination);
        assert_eq!(switched.state.selected_window, Some(original));
        let before_duplicate = dome.snapshot();
        dome.unminimize(original);
        assert_eq!(dome.snapshot(), before_duplicate);
        let hidden = dome.publish(dome.now());
        assert!(
            hidden
                .state
                .workspaces
                .iter()
                .any(|workspace| workspace.id == destination),
            "occupied workspace remains published"
        );
        for (handle, mode) in [
            (tiling, DisplayMode::Tiling),
            (floating, DisplayMode::Float),
            (fullscreen, DisplayMode::Fullscreen),
        ] {
            assert_eq!(hidden.state.windows[&handle].workspace, Some(destination));
            assert_eq!(hidden.state.windows[&handle].display_mode, Some(mode));
        }
        dome.advance_time(std::time::Duration::from_millis(500));
        dome.observe_focus(floating);
        let adopted = dome.publish(dome.now());
        assert_eq!(adopted.state.focused_workspace, destination);
        assert_eq!(adopted.state.selected_window, Some(floating));
        let workspace = adopted
            .state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == destination)
            .unwrap();
        assert_eq!(
            shown_layout(&adopted.state, workspace.id).and_then(fullscreen_window),
            Some(fullscreen)
        );

        dome.observe_focus(fullscreen);
        let second_adoption = dome.publish(dome.now());
        assert_eq!(second_adoption.state.selected_window, Some(fullscreen));
        assert!(!second_adoption.state.windows[&fullscreen].urgent);
    }
}

fn open_in_mode(
    dome: &mut TestDome,
    title: &str,
    mode: crate::publication::DisplayMode,
) -> crate::WindowHandle {
    use crate::publication::DisplayMode;
    let handle = dome.open_focused(window(title));
    match mode {
        DisplayMode::Tiling => {}
        DisplayMode::Float => dome.run_action(Action::Toggle {
            target: ToggleTarget::Float,
        }),
        DisplayMode::Fullscreen => dome.run_action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        }),
    }
    handle
}
