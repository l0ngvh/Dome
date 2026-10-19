use insta::assert_snapshot;

use crate::action::{Action, FocusTarget, MonitorTarget, MoveTarget};
use crate::publication::Attachment;
use crate::tests::fixtures::saved_layout::SavedLayout;
use crate::tests::fixtures::{TestDome, monitor, window};

#[test]
fn focus_monitor_accepts_unique_name_and_native_selectors() {
    insta::allow_duplicates! {
        for selector in ["Panel with spaces", "42", r"\\.\DISPLAY2"] {
            let mut dome = TestDome::new("return {}");
            dome.add_monitor(
                monitor("Panel with spaces", [100, 0, 20, 6])
                    .cg_display_id(42)
                    .gdi_device(r"\\.\DISPLAY2"),
            );
            dome.run_action(Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Right,
                },
            });
            dome.open_focused(window("away"));
            dome.run_action(Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Left,
                },
            });
            dome.open_focused(window("home"));
            dome.run_action(Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Name(selector.into()),
                },
            });
            assert_snapshot!(dome.snapshot(), @r"
            focused away on Panel with spaces
            workspaces: 0 on primary (visible), 0 on Panel with spaces (focused)
            primary 0,0 100x20 border 1
              home 1,1 98x18
            Panel with spaces 100,0 20x6 border 1 cg_display_id 42 gdi_device \\.\DISPLAY2
              away 101,1 18x4 highlighted
                                                                                                                
             +------------------------------------------------------------------------------------------------+ 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                              home                                              | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             +------------------------------------------------------------------------------------------------+ 
                                                                                                                

                                
             ****************** 
             *      away      * 
             *                * 
             ******************
            ");
        }
    }
}

#[test]
fn move_to_monitor_accepts_unique_name_and_native_selectors() {
    insta::allow_duplicates! {
        for selector in ["Panel with spaces", "42", r"\\.\DISPLAY2"] {
            let mut dome = TestDome::new("return {}");
            dome.add_monitor(
                monitor("Panel with spaces", [100, 0, 20, 6])
                    .cg_display_id(42)
                    .gdi_device(r"\\.\DISPLAY2"),
            );
            dome.open_focused(window("moving"));
            dome.run_action(Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Name(selector.into()),
                },
            });
            assert_snapshot!(dome.snapshot(), @r"
            focused none on primary
            workspaces: 0 on primary (focused), 0 on Panel with spaces (visible)
            primary 0,0 100x20 border 1
            Panel with spaces 100,0 20x6 border 1 cg_display_id 42 gdi_device \\.\DISPLAY2
              moving 101,1 18x4
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                

                                
             +----------------+ 
             |     moving     | 
             |                | 
             +----------------+
            ");
            dome.run_action(Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Right,
                },
            });
            assert_snapshot!(dome.snapshot(), @r"
            focused moving on Panel with spaces
            workspaces: 0 on primary (visible), 0 on Panel with spaces (focused)
            primary 0,0 100x20 border 1
            Panel with spaces 100,0 20x6 border 1 cg_display_id 42 gdi_device \\.\DISPLAY2
              moving 101,1 18x4 highlighted
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                

                                
             ****************** 
             *     moving     * 
             *                * 
             ******************
            ");
        }
    }
}

#[test]
fn focus_workspace_accepts_unique_name_and_native_selectors() {
    insta::allow_duplicates! {
        for selector in ["Panel with spaces", "42", r"\\.\DISPLAY2"] {
            let mut dome = TestDome::new("return {}");
            dome.add_monitor(
                monitor("Panel with spaces", [100, 0, 20, 6])
                    .cg_display_id(42)
                    .gdi_device(r"\\.\DISPLAY2"),
            );
            dome.open_focused(window("home"));
            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "editing space".into(),
                    monitor: Some(selector.into()),
                },
            });
            let state = dome.publish(dome.now()).state;
            let focused = state
                .workspaces
                .iter()
                .find(|workspace| workspace.id == state.focused_workspace)
                .unwrap();
            assert_eq!(focused.name, "editing space", "{selector}");
            assert_eq!(
                state
                    .monitors
                    .iter()
                    .find(|monitor| monitor.handle == focused.monitor)
                    .unwrap()
                    .unique_name,
                "Panel with spaces",
                "{selector}"
            );
            assert_snapshot!(dome.snapshot(), @r"
            focused none on Panel with spaces
            workspaces: 0 on primary (visible), editing space on Panel with spaces (focused)
            primary 0,0 100x20 border 1
              home 1,1 98x18
            Panel with spaces 100,0 20x6 border 1 cg_display_id 42 gdi_device \\.\DISPLAY2
                                                                                                                
             +------------------------------------------------------------------------------------------------+ 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                              home                                              | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             |                                                                                                | 
             +------------------------------------------------------------------------------------------------+
            ");
        }
    }
}

#[test]
fn move_to_workspace_accepts_unique_name_and_native_selectors() {
    insta::allow_duplicates! {
        for selector in ["Panel with spaces", "42", r"\\.\DISPLAY2"] {
            let mut dome = TestDome::new("return {}");
            dome.add_monitor(
                monitor("Panel with spaces", [100, 0, 20, 6])
                    .cg_display_id(42)
                    .gdi_device(r"\\.\DISPLAY2"),
            );
            dome.open_focused(window("moving"));
            dome.run_action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "editing space".into(),
                    monitor: Some(selector.into()),
                },
            });
            let state = dome.publish(dome.now()).state;
            let destination = state
                .monitors
                .iter()
                .find(|monitor| monitor.unique_name == "Panel with spaces")
                .unwrap();
            assert!(
                state
                    .workspaces
                    .iter()
                    .any(|workspace| workspace.name == "editing space"
                        && workspace.monitor == destination.handle
                        && workspace.id != destination.active_workspace),
                "{selector}"
            );
            assert_snapshot!(dome.snapshot(), @r"
            focused none on primary
            workspaces: 0 on primary (focused), 0 on Panel with spaces (visible), editing space on Panel with spaces
            primary 0,0 100x20 border 1
            Panel with spaces 100,0 20x6 border 1 cg_display_id 42 gdi_device \\.\DISPLAY2
            ");
            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "editing space".into(),
                    monitor: Some("Panel with spaces".into()),
                },
            });
            assert_snapshot!(dome.snapshot(), @r"
            focused moving on Panel with spaces
            workspaces: 0 on primary (visible), editing space on Panel with spaces (focused)
            primary 0,0 100x20 border 1
            Panel with spaces 100,0 20x6 border 1 cg_display_id 42 gdi_device \\.\DISPLAY2
              moving 101,1 18x4 highlighted
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                
                                                                                                                

                                
             ****************** 
             *     moving     * 
             *                * 
             ******************
            ");
        }
    }
}

#[test]
fn focus_and_move_with_unknown_monitor_selectors_leave_state_unchanged() {
    let mut dome = TestDome::new("return {}");
    dome.add_monitor(
        monitor("Panel with spaces", [100, 0, 20, 6])
            .cg_display_id(42)
            .gdi_device(r"\\.\DISPLAY2"),
    );
    dome.open_focused(window("home"));
    let before = dome.snapshot();
    let workspaces = dome.publish(dome.now()).state.workspaces;
    for selector in ["unknown", "042", " 42", r"\\.\display2"] {
        for action in [
            Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Name(selector.into()),
                },
            },
            Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Name(selector.into()),
                },
            },
            Action::Focus {
                target: FocusTarget::Workspace {
                    name: "missing".into(),
                    monitor: Some(selector.into()),
                },
            },
            Action::Move {
                target: MoveTarget::Workspace {
                    name: "missing".into(),
                    monitor: Some(selector.into()),
                },
            },
        ] {
            dome.run_action(action.clone());
            assert_eq!(dome.snapshot(), before, "{action:?}");
            assert!(
                dome.publish(dome.now()).state.workspaces == workspaces,
                "{action:?}"
            );
        }
    }
}

#[test]
fn focus_and_move_into_parked_workspaces_require_origin_name_not_native_selector() {
    let mut dome = TestDome::new("return {}");
    let external = dome.add_monitor(
        monitor("Panel with spaces", [100, 0, 20, 6])
            .cg_display_id(42)
            .gdi_device(r"\\.\DISPLAY2"),
    );
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Right,
        },
    });
    dome.open_focused(window("away"));
    dome.remove_monitor(external);
    dome.open_focused(window("home"));
    let before = dome.snapshot();
    for selector in ["42", r"\\.\DISPLAY2"] {
        for action in [
            Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Name(selector.into()),
                },
            },
            Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Name(selector.into()),
                },
            },
            Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".into(),
                    monitor: Some(selector.into()),
                },
            },
            Action::Move {
                target: MoveTarget::Workspace {
                    name: "0".into(),
                    monitor: Some(selector.into()),
                },
            },
        ] {
            dome.run_action(action.clone());
            assert_eq!(dome.snapshot(), before, "{action:?}");
        }
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("Panel with spaces".into()),
        },
    });
    assert_eq!(dome.snapshot(), before);
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "0".into(),
            monitor: Some("Panel with spaces".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: Some("Panel with spaces".into()),
        },
    });
    let state = dome.publish(dome.now()).state;
    assert!(state.workspaces.iter().any(|workspace| {
        workspace.attachment
            == Attachment::Parked {
                origin: "Panel with spaces".into(),
            }
            && workspace.id == state.focused_workspace
            && state
                .monitors
                .iter()
                .any(|monitor| monitor.active_workspace == workspace.id)
    }));
    assert_snapshot!(dome.snapshot(), @"
    focused home on primary
    workspaces: 0 parked from Panel with spaces (focused)
    primary 0,0 100x20 border 1
      away 1,1 48x18
      home 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                     away                     |  *                     home                     * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn apply_layout_resolves_monitor_keys_only_by_unique_name() {
    let mut dome = TestDome::new("return {}");
    dome.add_monitor(
        monitor("Panel with spaces", [100, 0, 20, 6])
            .cg_display_id(42)
            .gdi_device(r"\\.\DISPLAY2"),
    );
    dome.apply_layout(
        r#"return {
        ["42"] = { cg_only = { layout = "partition_tree" } },
        [ [=[\\.\DISPLAY2]=] ] = { gdi_only = { layout = "partition_tree" } },
        ["Panel with spaces"] = { named = { layout = "partition_tree" } },
    }"#,
    );
    let captured = SavedLayout::parse(&dome.save_layout());
    assert!(captured.has_workspace("Panel with spaces", "named"));
    assert!(!captured.has_workspace("Panel with spaces", "cg_only"));
    assert!(!captured.has_workspace("Panel with spaces", "gdi_only"));
}
