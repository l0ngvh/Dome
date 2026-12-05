use std::time::Duration;

use crate::WindowHandle;
use crate::action::{Action, FocusTarget, MonitorTarget, MoveTarget, ToggleTarget};
use crate::publication::CompositorCommand;
use crate::tests::fixtures::{TestDome, monitor, window};

/// Open a window that the detected default unmanages, without focusing it.
/// Returns the handle of the unmanaged window.
fn open_unmanaged(dome: &mut TestDome, title: &str) -> WindowHandle {
    let handle = dome.reserve_window_handle(title);
    dome.track_window(handle, title);
    handle
}

#[test]
fn unmanaged_window_becomes_selected_on_focus_adoption_after_guard() {
    let mut dome = TestDome::new("return {}");
    let managed = dome.open_focused(window("managed"));
    let unmanaged = open_unmanaged(&mut dome, "unmanaged");

    // Unmanaged windows are tracked privately and omitted from managed publication.
    let published = dome.publish(dome.now());
    assert!(
        !published.state.windows.contains_key(&unmanaged),
        "unmanaged window is absent from managed publication"
    );
    assert_eq!(published.state.selected_window, Some(managed));

    // Trigger a Dome action to start the focus guard, then report focus on the
    // unmanaged window after the guard expires.
    dome.advance_time(Duration::from_secs(1));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.advance_time(Duration::from_millis(500));
    dome.observe_focus(unmanaged);
    let adopted = dome.publish(dome.now());
    assert_eq!(
        adopted.state.selected_window,
        Some(unmanaged),
        "unmanaged window becomes selection after guard expires"
    );
}

#[test]
fn workspace_and_monitor_focus_clear_unmanaged_selection() {
    let mut dome = TestDome::new("return {}");
    let managed = dome.open_focused(window("managed"));
    let unmanaged = open_unmanaged(&mut dome, "unmanaged");
    dome.focus(unmanaged);
    assert_eq!(
        dome.publish(dome.now()).state.selected_window,
        Some(unmanaged)
    );

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_eq!(
        dome.publish(dome.now()).state.selected_window,
        Some(managed)
    );

    dome.focus(unmanaged);
    dome.add_monitor(monitor("secondary", [100, 0, 100, 20]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("secondary".into()),
        },
    });
    assert_ne!(
        dome.publish(dome.now()).state.selected_window,
        Some(unmanaged)
    );
}

#[test]
fn accepted_tab_click_replaces_unmanaged_selection_even_when_strategy_focus_is_unchanged() {
    for layout in ["partition_tree", "master"] {
        let mut dome = TestDome::new(&format!(
            "return {{ layout = '{layout}', master = {{ master_count = 3 }} }}"
        ));
        let managed = dome.open_focused(window("managed"));
        dome.open_focused(window("tab mate"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Layout,
        });
        let container = dome.tab_container(&["managed", "tab mate"]);
        let unmanaged = open_unmanaged(&mut dome, "unmanaged");
        dome.focus(unmanaged);
        assert_eq!(
            dome.publish(dome.now()).state.selected_window,
            Some(unmanaged),
            "{layout}"
        );

        dome.click_tab(container, crate::Child::Window(managed));
        assert_eq!(
            dome.publish(dome.now()).state.selected_window,
            Some(managed),
            "{layout}: an accepted click on the strategy-focused tab replaces unmanaged selection"
        );
    }
}

#[test]
fn close_targets_unmanaged_selected_window() {
    let mut dome = TestDome::new("return {}");
    let _managed = dome.open_focused(window("managed"));
    let unmanaged = open_unmanaged(&mut dome, "unmanaged");

    // Adopt focus on the unmanaged window (no guard active, immediate adoption).
    dome.focus(unmanaged);
    let published = dome.publish(dome.now());
    assert_eq!(published.state.selected_window, Some(unmanaged));

    // Run Close and verify the compositor command targets the unmanaged window.
    dome.run_action(Action::Close);
    let update = dome.publish(dome.now());
    assert!(
        update
            .commands
            .contains(&CompositorCommand::Close(unmanaged)),
        "Close targets the unmanaged selected window, got {:?}",
        update.commands
    );
}

#[test]
fn strategy_actions_skip_for_unmanaged_selection() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("first managed"));
    dome.open_focused(window("second managed"));
    let unmanaged = open_unmanaged(&mut dome, "unmanaged");

    dome.focus(unmanaged);
    let before = dome.publish(dome.now());
    assert_eq!(before.state.selected_window, Some(unmanaged));
    let workspaces_before = before.state.workspaces.clone();
    let mut windows_before: Vec<_> = before
        .state
        .windows
        .iter()
        .map(|(handle, window)| {
            (
                *handle,
                window.workspace,
                window.display_mode,
                window.minimized,
                window.urgent,
            )
        })
        .collect();
    windows_before.sort_by_key(|(handle, ..)| *handle);

    let actions = [
        Action::Toggle {
            target: ToggleTarget::Float,
        },
        Action::Toggle {
            target: ToggleTarget::Fullscreen,
        },
        Action::Focus {
            target: FocusTarget::Left,
        },
        Action::Move {
            target: MoveTarget::Left,
        },
        Action::Grow,
    ];
    for action in actions {
        dome.run_action(action);
        let after = dome.publish(dome.now());
        let mut windows_after: Vec<_> = after
            .state
            .windows
            .iter()
            .map(|(handle, window)| {
                (
                    *handle,
                    window.workspace,
                    window.display_mode,
                    window.minimized,
                    window.urgent,
                )
            })
            .collect();
        windows_after.sort_by_key(|(handle, ..)| *handle);

        assert_eq!(after.state.selected_window, Some(unmanaged));
        assert_eq!(
            windows_after, windows_before,
            "strategy action changed a managed window while an unmanaged window was selected"
        );
        assert!(
            after.state.workspaces == workspaces_before,
            "strategy action changed the workspace layout while an unmanaged window was selected"
        );
    }
}

#[test]
fn destroying_unmanaged_selected_window_falls_back_to_strategy_cursor() {
    let mut dome = TestDome::new("return {}");
    let managed = dome.open_focused(window("managed"));
    let unmanaged = open_unmanaged(&mut dome, "unmanaged");

    // Adopt focus on the unmanaged window.
    dome.focus(unmanaged);
    let published = dome.publish(dome.now());
    assert_eq!(published.state.selected_window, Some(unmanaged));

    // Destroy the unmanaged window.
    dome.close(unmanaged);
    let after = dome.publish(dome.now());
    assert_eq!(
        after.state.selected_window,
        Some(managed),
        "selection falls back to the managed strategy cursor"
    );
    assert!(
        !after.state.windows.contains_key(&unmanaged),
        "destroyed window removed from published state"
    );
}

#[test]
fn unmanaged_focus_during_guard_marks_urgent_without_replacing_selection() {
    let mut dome = TestDome::new("return {}");
    let first = dome.open_focused(window("first"));
    let _second = dome.open_focused(window("second"));
    let unmanaged = open_unmanaged(&mut dome, "unmanaged");

    // Trigger a focus action to start the guard. Focus moves to first.
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let after_action = dome.publish(dome.now());
    assert_eq!(after_action.state.selected_window, Some(first));

    // Report focus on the unmanaged window during the guard.
    dome.observe_focus(unmanaged);
    let guarded = dome.publish(dome.now());
    assert_eq!(
        guarded.state.selected_window,
        Some(first),
        "selection stays on action target during guard"
    );
    assert!(
        !guarded.state.windows.contains_key(&unmanaged),
        "guarded unmanaged focus does not publish layout membership"
    );

    // After the guard expires, re-report focus and verify adoption.
    dome.advance_time(Duration::from_millis(500));
    dome.observe_focus(unmanaged);
    let adopted = dome.publish(dome.now());
    assert_eq!(
        adopted.state.selected_window,
        Some(unmanaged),
        "unmanaged window adopted after guard expires"
    );
    assert!(
        !adopted.state.windows.contains_key(&unmanaged),
        "selected unmanaged window remains absent from managed publication"
    );
}

#[test]
fn move_to_workspace_skipped_for_unmanaged_selection() {
    let config = "return { keymaps = { main = {
        m = function(a) a.move_to_workspace('second') end,
    } } }";
    let mut dome = TestDome::new(config);
    let managed = dome.open_focused(window("managed"));
    let unmanaged = open_unmanaged(&mut dome, "unmanaged");

    dome.focus(unmanaged);
    let before = dome.publish(dome.now());
    assert_eq!(before.state.selected_window, Some(unmanaged));

    // Attempt to move to workspace via keybinding.
    dome.press("main", "m");
    let after = dome.publish(dome.now());

    // Selection unchanged, managed window still on the original workspace.
    assert_eq!(after.state.selected_window, Some(unmanaged));
    assert!(
        after.state.windows[&managed].display_mode.is_some(),
        "managed window still placed"
    );
    // The workspace "second" should not have been created since the move was skipped.
    assert!(
        !after.state.workspaces.iter().any(|ws| ws.name == "second"),
        "target workspace not created when move is skipped for unmanaged selection"
    );
}
