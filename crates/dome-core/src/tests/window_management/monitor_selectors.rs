use crate::action::{Action, FocusTarget, MonitorTarget, MoveTarget};
use crate::publication::Attachment;
use crate::tests::fixtures::{TestDome, monitor, window};

#[test]
fn focus_monitor_accepts_unique_name_and_native_selectors() {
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
        let snapshot = dome.snapshot();
        assert!(
            snapshot.starts_with("focused away on Panel with spaces\n"),
            "{selector}: {snapshot}"
        );
        assert!(
            snapshot.contains("away 101,1 18x4 highlighted"),
            "{snapshot}"
        );
    }
}

#[test]
fn move_to_monitor_accepts_unique_name_and_native_selectors() {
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
        let snapshot = dome.snapshot();
        assert!(
            snapshot.starts_with("focused none on primary\n"),
            "{selector}: {snapshot}"
        );
        assert!(snapshot.contains("moving 101,1 18x4"), "{snapshot}");
        dome.run_action(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Right,
            },
        });
        let snapshot = dome.snapshot();
        assert!(
            snapshot.starts_with("focused moving on Panel with spaces\n"),
            "{snapshot}"
        );
    }
}

#[test]
fn focus_workspace_accepts_unique_name_and_native_selectors() {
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
        let snapshot = dome.snapshot();
        assert!(
            snapshot.starts_with("focused none on Panel with spaces\n"),
            "{snapshot}"
        );
        assert!(snapshot.contains("home 1,1 98x18"), "{snapshot}");
    }
}

#[test]
fn move_to_workspace_accepts_unique_name_and_native_selectors() {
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
        let snapshot = dome.snapshot();
        assert!(
            snapshot.starts_with("focused none on primary\n"),
            "{snapshot}"
        );
        assert!(!snapshot.contains("moving"), "{snapshot}");
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "editing space".into(),
                monitor: Some("Panel with spaces".into()),
            },
        });
        let snapshot = dome.snapshot();
        assert!(
            snapshot.starts_with("focused moving on Panel with spaces\n"),
            "{snapshot}"
        );
        assert!(
            snapshot.contains("moving 101,1 18x4 highlighted"),
            "{snapshot}"
        );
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
    let snapshot = dome.snapshot();
    assert!(
        snapshot.starts_with("focused home on primary\n"),
        "{snapshot}"
    );
    assert!(
        snapshot.contains("away") && snapshot.contains("home"),
        "{snapshot}"
    );
}

#[test]
fn move_and_focus_monitor_through_lua_accept_native_selectors() {
    for selector in ["42", r"\\.\DISPLAY2"] {
        let mut dome = TestDome::new(&format!(
            "return {{ keymaps = {{ main = {{
                m = function(actions) actions.move_to_monitor([=[{selector}]=]) end,
                f = function(actions) actions.focus_monitor([=[{selector}]=]) end,
            }} }} }}"
        ));
        dome.add_monitor(
            monitor("Panel with spaces", [100, 0, 20, 6])
                .cg_display_id(42)
                .gdi_device(r"\\.\DISPLAY2"),
        );
        dome.open_focused(window("moving"));
        dome.press("main", "m");
        let moved = dome.snapshot();
        assert!(
            moved.starts_with("focused none on primary\n"),
            "{selector}: {moved}"
        );
        assert!(moved.contains("moving 101,1 18x4"), "{moved}");
        dome.press("main", "f");
        let focused = dome.snapshot();
        assert!(
            focused.starts_with("focused moving on Panel with spaces\n"),
            "{selector}: {focused}"
        );
    }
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
    let captured = crate::PreferredLayouts::from_lua("layout.lua", &dome.save_layout()).unwrap();
    assert!(captured.workspace("Panel with spaces", "named").is_some());
    assert!(captured.workspace("Panel with spaces", "cg_only").is_none());
    assert!(
        captured
            .workspace("Panel with spaces", "gdi_only")
            .is_none()
    );
}

#[test]
fn focus_and_move_workspace_prefer_connected_native_identity_over_parked_origin_name() {
    let mut dome = TestDome::new("return {}");
    let external = dome.add_monitor(monitor("42", [100, 0, 20, 6]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Right,
        },
    });
    dome.open_focused(window("parked"));
    dome.remove_monitor(external);
    dome.add_monitor(monitor("Connected panel", [100, 0, 20, 6]).cg_display_id(42));
    dome.open_focused(window("moving"));
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "0".into(),
            monitor: Some("42".into()),
        },
    });
    let moved = dome.snapshot();
    assert!(moved.contains("moving 101,1 18x4"), "{moved}");
    assert!(!moved.contains("  parked "), "{moved}");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: Some("42".into()),
        },
    });
    let snapshot = dome.snapshot();
    assert!(
        snapshot.starts_with("focused moving on Connected panel\n"),
        "{snapshot}"
    );
    let state = dome.publish(dome.now()).state;
    assert!(state.workspaces.iter().any(|workspace| {
        workspace.attachment
            == Attachment::Parked {
                origin: "42".into(),
            }
            && !state
                .monitors
                .iter()
                .any(|monitor| monitor.active_workspace == workspace.id)
    }));
}

#[test]
fn focus_and_move_when_name_and_native_identity_collide_use_monitor_query_order() {
    for action in [
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name("42".into()),
            },
        },
        Action::Focus {
            target: FocusTarget::Workspace {
                name: "work".into(),
                monitor: Some("42".into()),
            },
        },
        Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Name("42".into()),
            },
        },
        Action::Move {
            target: MoveTarget::Workspace {
                name: "0".into(),
                monitor: Some("42".into()),
            },
        },
    ] {
        let mut dome = TestDome::new("return {}");
        dome.update_monitor(
            crate::MonitorHandle::new(0),
            monitor("42", [100, 0, 20, 6]),
            None,
        );
        dome.add_monitor(monitor("Left panel", [0, 0, 20, 6]).cg_display_id(42));
        let names = dome.monitor_names();
        assert_eq!(names.len(), 2);
        assert!(names.iter().any(|name| name == "Left panel"));
        assert!(names.iter().any(|name| name == "42"));
        dome.open_focused(window("moving"));
        dome.run_action(action.clone());
        let snapshot = dome.snapshot();
        match action {
            Action::Focus { .. } => assert!(
                snapshot.starts_with("focused none on Left panel\n"),
                "{snapshot}"
            ),
            Action::Move { .. } => {
                assert!(snapshot.starts_with("focused none on 42\n"), "{snapshot}");
                assert!(snapshot.contains("moving 1,1 18x4"), "{snapshot}");
            }
            _ => unreachable!(),
        }
    }
}
