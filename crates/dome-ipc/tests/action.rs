use dome_ipc::action::*;

#[test]
fn serde_wire_format() {
    let cases = vec![
        (
            Action::Focus {
                target: FocusTarget::Up,
            },
            r#"{"type":"focus","target":"up"}"#,
        ),
        (
            Action::Move {
                target: MoveTarget::Workspace {
                    name: "1".into(),
                    monitor: None,
                },
            },
            r#"{"type":"move","target":{"workspace":{"name":"1","monitor":null}}}"#,
        ),
        (
            Action::Toggle {
                target: ToggleTarget::Float,
            },
            r#"{"type":"toggle","target":"float"}"#,
        ),
        (
            Action::Master {
                target: MasterTarget::More,
            },
            r#"{"type":"master","target":"more"}"#,
        ),
        (Action::Grow, r#"{"type":"grow"}"#),
        (Action::Shrink, r#"{"type":"shrink"}"#),
        (
            Action::Execute {
                command: "open -a Terminal".into(),
            },
            r#"{"type":"execute","command":"open -a Terminal"}"#,
        ),
        (Action::Exit, r#"{"type":"exit"}"#),
        (Action::Close, r#"{"type":"close"}"#),
        (
            Action::UnminimizeWindow {
                id: serde_json::from_value(serde_json::json!(7)).unwrap(),
            },
            r#"{"type":"unminimize_window","id":7}"#,
        ),
        (
            Action::Mode {
                name: "resize".into(),
            },
            r#"{"type":"mode","name":"resize"}"#,
        ),
        (
            Action::Focus {
                target: FocusTarget::Tab {
                    direction: TabDirection::Next,
                },
            },
            r#"{"type":"focus","target":{"tab":{"direction":"next"}}}"#,
        ),
    ];
    for (action, expected) in &cases {
        let json = serde_json::to_string(action).unwrap();
        assert_eq!(&json, expected, "serialize {action:?}");
        let round_trip: Action = serde_json::from_str(expected).unwrap();
        assert_eq!(
            &serde_json::to_string(&round_trip).unwrap(),
            expected,
            "round-trip {action:?}"
        );
    }
}

#[test]
fn ipc_message_serde() {
    let cases = vec![
        (
            IpcMessage::Action {
                action: Action::Exit,
            },
            r#"{"type":"action","action":{"type":"exit"}}"#,
        ),
        (
            IpcMessage::Action {
                action: Action::Focus {
                    target: FocusTarget::Up,
                },
            },
            r#"{"type":"action","action":{"type":"focus","target":"up"}}"#,
        ),
        (
            IpcMessage::Query {
                query: Query::Workspaces,
            },
            r#"{"type":"query","query":{"type":"workspaces"}}"#,
        ),
        (
            IpcMessage::Query {
                query: Query::MinimizedWindows,
            },
            r#"{"type":"query","query":{"type":"minimized_windows"}}"#,
        ),
        (
            IpcMessage::Query {
                query: Query::Monitors,
            },
            r#"{"type":"query","query":{"type":"monitors"}}"#,
        ),
        (IpcMessage::SaveLayout, r#"{"type":"save_layout"}"#),
        (IpcMessage::ApplyLayout, r#"{"type":"apply_layout"}"#),
    ];
    for (msg, expected) in &cases {
        let json = serde_json::to_string(msg).unwrap();
        assert_eq!(&json, expected, "serialize {msg:?}");
        let round_trip: IpcMessage = serde_json::from_str(expected).unwrap();
        assert_eq!(
            &serde_json::to_string(&round_trip).unwrap(),
            expected,
            "round-trip {msg:?}"
        );
    }
}

#[test]
fn old_master_ratio_wire_targets_are_rejected() {
    for json in [
        r#"{"type":"master","target":"grow"}"#,
        r#"{"type":"master","target":"shrink"}"#,
    ] {
        assert!(
            serde_json::from_str::<Action>(json).is_err(),
            "{json} still deserializes"
        );
    }
}

#[test]
fn serialize_workspace_preserves_external_keys_and_state_values() {
    for (state, value, cg_display_id, gdi_device) in [
        (
            WorkspaceState::Attached,
            "attached",
            Some(42),
            Some(r"\\.\DISPLAY2"),
        ),
        (WorkspaceState::Parked, "parked", None, None),
    ] {
        let workspace = WorkspaceInfo {
            name: "editor".into(),
            monitor: "Left".into(),
            state,
            cg_display_id,
            gdi_device: gdi_device.map(str::to_owned),
            is_focused: true,
            is_visible: false,
        };
        let expected = serde_json::json!({
            "name": "editor", "monitor": "Left", "state": value,
            "cg_display_id": cg_display_id, "gdi_device": gdi_device,
            "is_focused": true, "is_visible": false,
        });
        assert_eq!(serde_json::to_value(&workspace).unwrap(), expected);
        assert_eq!(
            serde_json::from_value::<WorkspaceInfo>(expected).unwrap(),
            workspace
        );
    }
}

#[test]
fn minimized_window_wire_format() {
    let id: WindowHandle = serde_json::from_value(serde_json::json!(7)).unwrap();
    let cases = vec![
        (
            MinimizedWindow {
                id,
                title: "draft.md".into(),
                app_name: Some("Zed".into()),
                bundle_id: Some("dev.zed.Zed".into()),
                executable_path: None,
            },
            r#"{"id":7,"title":"draft.md","app_name":"Zed","bundle_id":"dev.zed.Zed","executable_path":null}"#,
        ),
        (
            MinimizedWindow {
                id,
                title: "foo".into(),
                app_name: None,
                bundle_id: None,
                executable_path: Some("C:\\Windows\\System32\\notepad.exe".into()),
            },
            r#"{"id":7,"title":"foo","app_name":null,"bundle_id":null,"executable_path":"C:\\Windows\\System32\\notepad.exe"}"#,
        ),
        (
            MinimizedWindow {
                id,
                title: "foo".into(),
                app_name: None,
                bundle_id: None,
                executable_path: None,
            },
            r#"{"id":7,"title":"foo","app_name":null,"bundle_id":null,"executable_path":null}"#,
        ),
    ];
    for (window, expected) in &cases {
        let json = serde_json::to_string(window).unwrap();
        assert_eq!(&json, expected, "serialize {window:?}");
        let round_trip: MinimizedWindow = serde_json::from_str(expected).unwrap();
        let re_json = serde_json::to_string(&round_trip).unwrap();
        assert_eq!(&re_json, expected, "round-trip {window:?}");
    }
}
