use std::time::Duration;

use crate::WindowHandle;
use crate::action::{Action, FocusTarget};
use crate::tests::fixtures::{TestDome, window};

#[test]
fn common_focus_during_guard_requires_new_observation_after_expiry() {
    let mut dome = TestDome::new("return {}");
    let first = dome.open_focused(window("first"));
    let second = dome.open_focused(window("second"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });

    let third = dome.open_focused(window("third"));
    dome.focus(second);
    let guarded = dome.publish(dome.now());
    assert_eq!(guarded.state.selected_window, Some(first));
    assert!(guarded.state.windows[&second].urgent);
    assert!(guarded.state.windows[&third].urgent);

    dome.advance_time(Duration::from_millis(499));
    dome.focus(second);
    let before_expiry = dome.publish(dome.now());
    assert_eq!(before_expiry.state.selected_window, Some(first));
    assert!(before_expiry.state.windows[&second].urgent);

    dome.advance_time(Duration::from_millis(1));
    let expired = dome.publish(dome.now());
    assert_eq!(expired.state.selected_window, Some(first));
    assert!(expired.state.windows[&second].urgent);
    assert!(expired.state.windows[&third].urgent);

    dome.focus(second);
    let adopted = dome.publish(dome.now());
    assert_eq!(adopted.state.selected_window, Some(second));
    assert!(!adopted.state.windows[&second].urgent);
    assert!(adopted.state.windows[&third].urgent);

    dome.focus(third);
    let next_observation = dome.publish(dome.now());
    assert_eq!(next_observation.state.selected_window, Some(third));
    assert!(!next_observation.state.windows[&third].urgent);
}

#[test]
fn lua_selection_after_time_advance_guards_common_focus_before_and_after_reload() {
    let config = "return { keymaps = { main = {
        h = function(a) a.focus_left() end,
    } } }";
    let mut dome = TestDome::new(config);
    let first = dome.open_focused(window("first"));
    let second = dome.open_focused(window("second"));

    for reload in [false, true] {
        dome.advance_time(Duration::from_secs(1));
        if reload {
            assert!(dome.reload(config).is_some());
        }
        dome.press("main", "h");
        dome.focus(second);
        let guarded = dome.publish(dome.now());
        assert_eq!(guarded.state.selected_window, Some(first));
        assert!(guarded.state.windows[&second].urgent);

        dome.advance_time(Duration::from_millis(499));
        dome.focus(second);
        let before_expiry = dome.publish(dome.now());
        assert_eq!(before_expiry.state.selected_window, Some(first));
        assert!(before_expiry.state.windows[&second].urgent);

        dome.advance_time(Duration::from_millis(1));
        dome.focus(second);
        let adopted = dome.publish(dome.now());
        assert_eq!(adopted.state.selected_window, Some(second));
        assert!(!adopted.state.windows[&second].urgent);
    }
}

#[test]
fn focus_during_guard_marks_urgent_and_keeps_selection() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));

    let action_time = dome.now();
    dome.run_action_at(
        Action::Focus {
            target: FocusTarget::Left,
        },
        action_time,
    );

    let published = dome.publish(action_time);
    assert_eq!(published.state.selected_window, Some(w0));

    let during_guard = action_time + Duration::from_millis(100);
    dome.focus_at(w1, during_guard);

    let published = dome.publish(during_guard);
    assert_eq!(
        published.state.selected_window,
        Some(w0),
        "selection stays on the action target during the guard"
    );
    assert!(
        published.state.windows[&w1].urgent,
        "the conflicting window is marked urgent"
    );
    assert!(
        !published.state.windows[&w0].urgent,
        "the selected window is not urgent"
    );
}

#[test]
fn focus_after_guard_adopts_and_clears_urgency() {
    let mut dome = TestDome::new("return {}");
    let _w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));

    let action_time = dome.now();
    dome.run_action_at(
        Action::Focus {
            target: FocusTarget::Left,
        },
        action_time,
    );

    let during_guard = action_time + Duration::from_millis(100);
    dome.focus_at(w1, during_guard);

    let after_guard = action_time + Duration::from_millis(600);
    dome.focus_at(w1, after_guard);

    let published = dome.publish(after_guard);
    assert_eq!(
        published.state.selected_window,
        Some(w1),
        "the reported window is adopted after the guard expires"
    );
    assert!(
        !published.state.windows[&w1].urgent,
        "urgency is cleared on adoption"
    );
}

#[test]
fn guard_expiry_alone_does_not_clear_urgency() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));

    let action_time = dome.now();
    dome.run_action_at(
        Action::Focus {
            target: FocusTarget::Left,
        },
        action_time,
    );

    let during_guard = action_time + Duration::from_millis(100);
    dome.focus_at(w1, during_guard);

    let after_guard = action_time + Duration::from_millis(600);
    let published = dome.publish(after_guard);
    assert_eq!(
        published.state.selected_window,
        Some(w0),
        "selection unchanged without a new focus observation"
    );
    assert!(
        published.state.windows[&w1].urgent,
        "urgency persists through guard expiry without adoption"
    );
}

#[test]
fn action_selection_change_clears_urgency_of_new_selection() {
    let mut dome = TestDome::new("return {}");
    let _w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));

    let first_action = dome.now();
    dome.run_action_at(
        Action::Focus {
            target: FocusTarget::Left,
        },
        first_action,
    );

    let during_guard = first_action + Duration::from_millis(100);
    dome.focus_at(w1, during_guard);

    let published = dome.publish(during_guard);
    assert!(published.state.windows[&w1].urgent);

    let second_action = first_action + Duration::from_millis(200);
    dome.run_action_at(
        Action::Focus {
            target: FocusTarget::Right,
        },
        second_action,
    );

    let published = dome.publish(second_action);
    assert_eq!(published.state.selected_window, Some(w1));
    assert!(
        !published.state.windows[&w1].urgent,
        "urgency is cleared when the window becomes selected through an action"
    );
}

#[test]
fn focus_for_already_selected_window_is_ignored() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));

    let action_time = dome.now();
    dome.run_action_at(
        Action::Focus {
            target: FocusTarget::Left,
        },
        action_time,
    );

    let during_guard = action_time + Duration::from_millis(100);
    dome.focus_at(w0, during_guard);

    let published = dome.publish(during_guard);
    assert_eq!(published.state.selected_window, Some(w0));
    assert!(
        !published.state.windows[&w0].urgent,
        "already-selected window is neither marked urgent nor re-adopted"
    );
}

#[test]
fn focus_for_minimized_window_is_discarded() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));

    dome.minimize(w1);

    let action_time = dome.now();
    dome.run_action_at(
        Action::Focus {
            target: FocusTarget::Left,
        },
        action_time,
    );

    let during_guard = action_time + Duration::from_millis(100);
    dome.focus_at(w1, during_guard);

    let published = dome.publish(during_guard);
    assert_eq!(
        published.state.selected_window,
        Some(w0),
        "minimized window focus observation is discarded"
    );
    assert!(
        !published.state.windows[&w1].urgent,
        "minimized window is not marked urgent"
    );
}

#[test]
fn focus_for_absent_window_is_discarded() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));

    let absent = WindowHandle::new(999);
    dome.focus_at(absent, dome.now());

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.selected_window,
        Some(w0),
        "absent window focus observation is discarded"
    );
}

#[test]
fn focus_outside_guard_without_preceding_action_adopts_immediately() {
    let mut dome = TestDome::new("return {}");
    let _w0 = dome.open_focused(window("w0"));
    let w1 = dome.open(window("w1"));

    dome.focus_at(w1, dome.now());

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.selected_window,
        Some(w1),
        "focus is adopted when no guard is active"
    );
}

#[test]
fn tab_selection_starts_guard() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));

    dome.run_action(Action::Toggle {
        target: crate::action::ToggleTarget::Layout,
    });

    let placements = dome.publish(dome.now()).state;
    let container = placements
        .workspaces
        .iter()
        .flat_map(|workspace| workspace.containers.iter())
        .find(|container| container.is_tabbed)
        .expect("layout toggle should produce a tabbed container");
    let target_tab = container
        .tabs
        .iter()
        .find(|t| t.child != crate::Child::Window(w1))
        .expect("non-selected tab");

    let tab_time = dome.now();
    dome.click_tab(container.id, target_tab.child);

    let published = dome.publish(tab_time);
    let selected = published.state.selected_window;
    assert_eq!(selected, Some(w0));

    let during_guard = tab_time + Duration::from_millis(100);
    dome.focus_at(w1, during_guard);

    let published = dome.publish(during_guard);
    assert_eq!(
        published.state.selected_window,
        Some(w0),
        "tab click started the guard, so the conflicting observation is rejected"
    );
    assert!(published.state.windows[&w1].urgent);
}
