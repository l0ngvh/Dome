use std::time::Duration;

use crate::WindowHandle;
use crate::action::{Action, FocusTarget, MonitorTarget};
use crate::tests::fixtures::{TestDome, tabbed_containers, window};

fn guarded_common_focus() -> (TestDome, WindowHandle, WindowHandle, tokio::time::Instant) {
    let mut dome = TestDome::new("return {}");
    let first = dome.open_focused(window("first"));
    let second = dome.open_focused(window("second"));
    dome.advance_time(Duration::from_millis(500));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let third = dome.open(window("third"));
    dome.observe_focus(third);
    dome.observe_focus(second);
    let guard_started_at = dome.now();
    let guarded = dome.publish(guard_started_at);
    assert_eq!(guarded.state.selected_window, Some(first));
    assert!(guarded.state.windows[&second].urgent);
    assert!(guarded.state.windows[&third].urgent);
    (dome, first, second, guard_started_at)
}

#[test]
fn common_focus_during_guard_requires_new_observation_after_expiry() {
    let (mut before_expiry, first, second, guard_started_at) = guarded_common_focus();
    let near_expiry = guard_started_at + Duration::from_millis(499);
    before_expiry.focus_at(second, near_expiry);
    let guarded = before_expiry.publish(near_expiry);
    assert_eq!(guarded.state.selected_window, Some(first));
    assert!(guarded.state.windows[&second].urgent);

    // Use a fresh TestDome so earlier assertion steps cannot advance past the
    // exact deadline before the focus observation is submitted.
    let (mut at_expiry, _first, second, guard_started_at) = guarded_common_focus();
    let deadline = guard_started_at + Duration::from_millis(500);
    at_expiry.focus_at(second, deadline);
    let adopted = at_expiry.publish(deadline);
    assert_eq!(adopted.state.selected_window, Some(second));
    assert!(!adopted.state.windows[&second].urgent);
}

#[test]
fn focus_during_guard_marks_urgent_and_keeps_selection() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.advance_time(Duration::from_millis(500));

    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let action_time = dome.now();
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
    dome.advance_time(Duration::from_millis(500));

    dome.publish(dome.now());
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

    dome.publish(dome.now());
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

    dome.publish(dome.now());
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
fn focus_report_that_restores_first_window_is_non_arming_adoption() {
    let mut dome = TestDome::new("return {}");
    let restored = dome.open_focused(window("restored"));
    dome.advance_time(Duration::from_millis(500));
    dome.minimize(restored);
    dome.publish(dome.now());
    dome.advance_time(Duration::from_millis(500));

    dome.observe_focus_after_restore(restored);
    let restored_state = dome.publish(dome.now());
    assert_eq!(restored_state.state.selected_window, Some(restored));

    let other = dome.open(window("other"));
    dome.observe_focus(other);
    let adopted = dome.publish(dome.now());
    assert_eq!(
        adopted.state.selected_window,
        Some(other),
        "restoration by the accepted focus report must not start a new guard"
    );
}

#[test]
fn focus_for_already_selected_window_is_ignored() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));

    dome.publish(dome.now());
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
    dome.advance_time(Duration::from_millis(500));
    let w1 = dome.open_focused(window("w1"));

    dome.minimize(w1);
    dome.publish(dome.now());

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
    dome.observe_focus(absent);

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

    dome.advance_time(Duration::from_millis(500));
    dome.observe_focus(w1);

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.selected_window,
        Some(w1),
        "focus is adopted when no guard is active"
    );
}

#[test]
fn unresolved_focus_requests_do_not_arm_the_guard() {
    let requests = [
        Action::Focus {
            target: FocusTarget::Left,
        },
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name("missing".into()),
            },
        },
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Left,
            },
        },
    ];

    for request in requests {
        let mut dome = TestDome::new("return {}");
        let selected = dome.open_focused(window("selected"));
        let adopted = dome.open(window("adopted"));
        dome.advance_time(Duration::from_millis(500));

        dome.run_action(request);
        dome.observe_focus(adopted);
        let published = dome.publish(dome.now());
        assert_eq!(published.state.selected_window, Some(adopted));
        assert!(!published.state.windows[&adopted].urgent);
        assert!(!published.state.windows[&selected].urgent);
    }
}

#[test]
fn naming_current_workspace_arms_guard() {
    let mut dome = TestDome::new("return {}");
    let selected = dome.open_focused(window("selected"));
    let conflicting = dome.open(window("conflicting"));
    dome.advance_time(Duration::from_millis(500));

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.observe_focus(conflicting);
    let published = dome.publish(dome.now());
    assert_eq!(published.state.selected_window, Some(selected));
    assert!(published.state.windows[&conflicting].urgent);
}

#[test]
fn cross_workspace_adoption_does_not_arm_guard() {
    let mut dome = TestDome::new("return {}");
    let first = dome.open_focused(window("first"));
    let adopted = dome.open_focused(window("adopted"));
    dome.run_action(Action::Move {
        target: crate::action::MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let next = dome.open_focused(window("next"));
    dome.run_action(Action::Move {
        target: crate::action::MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_eq!(dome.publish(dome.now()).state.selected_window, Some(first));
    dome.advance_time(Duration::from_millis(500));

    dome.observe_focus(adopted);
    assert_eq!(
        dome.publish(dome.now()).state.selected_window,
        Some(adopted)
    );

    dome.observe_focus(next);
    let published = dome.publish(dome.now());
    assert_eq!(published.state.selected_window, Some(next));
    assert!(!published.state.windows[&next].urgent);
}

#[test]
fn tab_selection_starts_guard() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.advance_time(Duration::from_millis(500));

    dome.run_action(Action::Toggle {
        target: crate::action::ToggleTarget::Layout,
    });

    let placements = dome.publish(dome.now()).state;
    let container = placements
        .monitors
        .iter()
        .flat_map(|monitor| tabbed_containers(&monitor.layout))
        .next()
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
