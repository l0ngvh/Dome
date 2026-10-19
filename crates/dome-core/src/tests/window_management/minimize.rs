use crate::action::{Action, FocusTarget, ToggleTarget};
use insta::assert_snapshot;

use crate::core::{FractionalLength, LimitObservation, LimitUpdate};
use crate::tests::fixtures::{TestDome, window};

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
    assert_snapshot!(dome.snapshot(), @r#"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    minimized: w1 "w1"
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w2 67,0 33x20 float highlighted
                                                                       *********************************
     +-----------------------------------------------------------------*                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                               w0                *               w2              *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     +-----------------------------------------------------------------*                               *
                                                                       *********************************
    "#);
    dome.minimize(w2);
    let minimized_float = dome.snapshot();
    assert_snapshot!(minimized_float, @r#"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    minimized: w1 "w1", w2 "w2"
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
                                                                                                        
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
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    minimized: w2 "w2", w3 "w3"
    primary 0,0 100x20 border 1
      w1 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w1                                               | 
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
    dome.unminimize(w3);
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    minimized: w2 "w2"
    primary 0,0 100x20 border 1
      w1 1,1 98x18
      w3 75,0 25x20 float
                                                                               +-----------------------+
     +-------------------------------------------------------------------------|                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                               w1                        |           w3          |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     |                                                                         |                       |
     +-------------------------------------------------------------------------|                       |
                                                                               +-----------------------+
    "#);
    dome.unminimize(w2);
    let fullscreen = dome.snapshot();
    assert_snapshot!(fullscreen, @r#"
    focused none on primary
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
    "#);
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
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.minimize(w1);

    dome.close(w1);
    let closed = dome.snapshot();
    assert_snapshot!(closed, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
                                                                                                        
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
fn restoration_keeps_prior_constraint_and_discards_minimized_constraint_report() {
    let mut dome = TestDome::new("return { layout = 'master' }");
    dome.open_focused(window("w0"));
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
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w1 65,1 20x18
                                                                                                        
     ************************************************                +------------------+               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                      w0                      *                |        w1        |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     *                                              *                |                  |               
     ************************************************                +------------------+
    ");
}

#[test]
fn minimize_lists_windows_and_discards_minimized_title_report() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));

    dome.minimize(w2);
    dome.minimize(w0);
    dome.set_title(w2, "renamed");
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    minimized: w0 "w0", w2 "w2"
    primary 0,0 100x20 border 1
      w1 1,1 98x18 highlighted spawn=right
                                                                                                        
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
fn restoration_preserves_published_selection_and_command_target_in_every_mode() {
    use crate::CompositorCommand;
    use crate::publication::{DisplayMode, WorkspaceEntry};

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
                let now = dome.now();
                let restored = open_in_mode(&mut dome, "restored", restored_mode);
                dome.minimize(restored);
                let minimized = dome.publish(now);
                assert!(minimized.state.windows[&restored].minimized);
                assert_eq!(
                    minimized.state.windows[&restored].display_mode,
                    restored_mode
                );
                assert_eq!(minimized.state.selected_window, None);

                let selected = selected_mode.map(|mode| open_in_mode(&mut dome, "selected", mode));
                let before = dome.publish(now);
                assert_eq!(before.state.selected_window, selected);
                dome.unminimize(restored);
                let after = dome.publish(now);
                assert_eq!(
                    after.state.selected_window, selected,
                    "{strategy} restoring {restored_mode:?} with {selected_mode:?} selected"
                );
                let workspace = after
                    .state
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == after.state.focused_workspace)
                    .unwrap();
                assert_eq!(workspace.selected_window, selected);
                assert!(workspace.members.contains(&restored));
                assert!(!after.state.windows[&restored].minimized);
                assert_eq!(after.state.windows[&restored].workspace, Some(workspace.id));
                assert_eq!(after.state.windows[&restored].display_mode, restored_mode);
                let coverage = if restored_mode == DisplayMode::Fullscreen {
                    Some(restored)
                } else {
                    before.state.workspaces[0].fullscreen
                };
                assert_eq!(workspace.fullscreen, coverage);
                if let (Some(selected), Some(selected_mode)) = (selected, selected_mode) {
                    assert_eq!(after.state.windows[&selected].display_mode, selected_mode);
                    if selected_mode == DisplayMode::Float && coverage.is_none() {
                        assert!(workspace.layout.iter().any(|(handle, layout)| *handle
                            == selected
                            && matches!(
                                layout,
                                WorkspaceEntry::Float {
                                    is_highlighted: true,
                                    ..
                                }
                            )));
                    }
                }
                dome.run_action(Action::Close);
                let closed = dome.publish(dome.now());
                assert_eq!(
                    closed.commands,
                    selected
                        .into_iter()
                        .map(CompositorCommand::Close)
                        .collect::<Vec<_>>()
                );
                assert!(closed.state.windows.contains_key(&restored));
                assert_eq!(closed.state.selected_window, selected);
                if selected_mode != Some(DisplayMode::Tiling) {
                    dome.run_action(Action::Focus {
                        target: FocusTarget::Right,
                    });
                    assert_eq!(dome.publish(now).state.selected_window, selected);
                }

                dome.focus(restored);
                let adopted = dome.publish(now);
                assert_eq!(adopted.state.selected_window, Some(restored));
                assert_eq!(adopted.state.workspaces[0].selected_window, Some(restored));
                assert_eq!(adopted.state.workspaces[0].fullscreen, coverage);
                dome.run_action(Action::Close);
                let closed = dome.publish(dome.now());
                assert_eq!(closed.commands, vec![CompositorCommand::Close(restored)]);
                assert!(closed.state.windows.contains_key(&restored));
                dome.close(restored);
                let destroyed = dome.publish(now);
                assert!(!destroyed.state.windows.contains_key(&restored));
                assert!(destroyed.state.workspaces.iter().all(|workspace| {
                    !workspace.members.contains(&restored)
                        && workspace
                            .layout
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
            let now = dome.now();
            let restored = open_in_mode(&mut dome, "restored", restored_mode);
            dome.minimize(restored);
            let left = dome.open_focused(window("left"));
            let right = dome.open_focused(window("right"));
            dome.focus(left);
            dome.unminimize(restored);
            assert_eq!(dome.publish(now).state.selected_window, Some(left));
            dome.run_action(Action::Focus {
                target: FocusTarget::Right,
            });
            let navigated = dome.publish(now);
            assert_eq!(
                navigated.state.selected_window,
                Some(right),
                "{strategy} {restored_mode:?}"
            );
            assert_eq!(
                navigated.state.windows[&restored].display_mode,
                restored_mode
            );
            if restored_mode == DisplayMode::Fullscreen {
                assert_eq!(navigated.state.workspaces[0].fullscreen, Some(restored));
            }
        }
    }
}

#[test]
fn restoration_publishes_registry_modes_on_current_workspace_without_selection() {
    use crate::publication::DisplayMode;

    for strategy in ["partition_tree", "master", "scrolling"] {
        let mut dome = TestDome::new(&format!("return {{ layout = '{strategy}' }}"));
        let now = dome.now();
        let original = dome.open_focused(window("original"));
        let tiling = open_in_mode(&mut dome, "tiling", DisplayMode::Tiling);
        let floating = open_in_mode(&mut dome, "floating", DisplayMode::Float);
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
        let destination = dome.publish(now).state.focused_workspace;
        for (handle, mode) in [
            (tiling, DisplayMode::Tiling),
            (floating, DisplayMode::Float),
            (fullscreen, DisplayMode::Fullscreen),
        ] {
            dome.unminimize(handle);
            let restored = dome.publish(now);
            assert_eq!(restored.state.selected_window, None, "{strategy} {mode:?}");
            assert_eq!(restored.state.windows[&handle].workspace, Some(destination));
            assert_eq!(restored.state.windows[&handle].display_mode, mode);
        }
        let covered = dome.publish(now);
        for (handle, mode) in [
            (original, DisplayMode::Tiling),
            (tiling, DisplayMode::Tiling),
            (floating, DisplayMode::Float),
            (fullscreen, DisplayMode::Fullscreen),
        ] {
            assert_eq!(covered.state.windows[&handle].display_mode, mode);
        }
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "0".into(),
                monitor: None,
            },
        });
        let switched = dome.publish(now);
        assert_ne!(switched.state.focused_workspace, destination);
        assert_eq!(switched.state.selected_window, Some(original));
        let before_duplicate = dome.snapshot();
        dome.unminimize(original);
        assert_eq!(dome.snapshot(), before_duplicate);
        let hidden = dome.publish(now);
        let hidden_workspace = hidden
            .state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == destination)
            .expect("occupied workspace remains published without a selection");
        assert_eq!(hidden_workspace.members, vec![tiling, floating, fullscreen]);
        assert_eq!(hidden_workspace.selected_window, None);
        for (handle, mode) in [
            (tiling, DisplayMode::Tiling),
            (floating, DisplayMode::Float),
            (fullscreen, DisplayMode::Fullscreen),
        ] {
            assert_eq!(hidden.state.windows[&handle].workspace, Some(destination));
            assert_eq!(hidden.state.windows[&handle].display_mode, mode);
        }
        dome.advance_time(std::time::Duration::from_millis(500));
        dome.focus(floating);
        let adopted = dome.publish(dome.now());
        assert_eq!(adopted.state.focused_workspace, destination);
        assert_eq!(adopted.state.selected_window, Some(floating));
        let workspace = adopted
            .state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == destination)
            .unwrap();
        assert_eq!(workspace.fullscreen, Some(fullscreen));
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
