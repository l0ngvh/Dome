use crate::action::Action;
use crate::publication::{CompositorCommand, DisplayMode, WorkspaceEntry};
use crate::tests::fixtures::test_dome::WindowsTestMetadata;
use crate::tests::fixtures::{TestDome, window};

fn track(dome: &mut TestDome, title: &str) -> crate::WindowHandle {
    let handle = dome.reserve_window_handle(title);
    dome.track_window(handle, title);
    handle
}

fn changed_mode_config(title: &str, method: &str) -> String {
    format!(
        "return {{ on_window_state_changed = function(window) if window.title == '{title}' then window.{method}() end end }}"
    )
}

fn display_mode(dome: &mut TestDome, handle: crate::WindowHandle) -> Option<DisplayMode> {
    dome.publish(dome.now())
        .state
        .windows
        .get(&handle)
        .and_then(|window| window.display_mode)
}

fn is_published_float(dome: &mut TestDome, handle: crate::WindowHandle) -> bool {
    let state = dome.publish(dome.now()).state;
    let workspace = state.windows[&handle].workspace.unwrap();
    let workspace = state
        .workspaces
        .iter()
        .find(|candidate| candidate.id == workspace)
        .unwrap();
    dome.workspace_layout(workspace.monitor, &workspace.name)
        .iter()
        .any(|(candidate, entry)| {
            *candidate == handle && matches!(entry, WorkspaceEntry::Float { .. })
        })
}

#[test]
fn tracking_is_unmanaged_until_attributes_complete_once() {
    let mut dome = TestDome::new("return {}");
    let handle = track(&mut dome, "pending");
    dome.set_title(handle, "updated before completion");
    dome.set_role_and_subrole(handle, Some("AXWindow"), Some("AXStandardWindow"));
    dome.set_constraint(
        handle,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(30.0)),
            ..Default::default()
        },
    );
    dome.focus(handle);
    let pending = dome.publish(dome.now());
    assert_eq!(pending.state.selected_window, Some(handle));
    assert!(!pending.state.windows.contains_key(&handle));

    dome.complete_window_attributes(handle, "completed", false);
    dome.complete_window_attributes(handle, "duplicate", true);
    let completed = dome.publish(dome.now());
    assert_eq!(completed.state.selected_window, Some(handle));
    assert_eq!(
        completed.state.windows[&handle].display_mode,
        Some(DisplayMode::Tiling)
    );
    assert_eq!(
        completed.state.windows[&handle].metadata.title(),
        Some("updated before completion")
    );
}

#[test]
fn detected_default_fullscreens_an_initially_fullscreen_window() {
    let mut dome = TestDome::new("return {}");
    let handle = track(&mut dome, "fullscreen");

    dome.complete_window_attributes(handle, "fullscreen", true);

    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Fullscreen),
        "the detected default preserves initial fullscreen evidence when no saved slot matches"
    );
}

#[test]
fn watched_updates_before_detection_do_not_start_changed_hook() {
    let config = r#"return {
        on_window_state_changed = function(window)
            if window.title == 'float me' then
                window.float()
            end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = track(&mut dome, "pending");

    dome.set_title(handle, "float me");
    dome.complete_window_attributes(handle, "completion title", false);
    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Tiling),
        "a pending watched update must not start the changed hook"
    );

    dome.set_title(handle, "reset");
    dome.publish(dome.now());
    dome.set_title(handle, "float me");
    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Float),
        "the same watched update starts the changed hook after detection"
    );
}

#[test]
fn selected_pending_window_follows_saved_slot_to_its_workspace() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = {
            dev = { layout = "partition_tree", tree = { { title = "pending" } } },
        } }"#,
    );
    let initial_workspace = dome.publish(dome.now()).state.focused_workspace;
    let handle = track(&mut dome, "pending");
    dome.focus(handle);
    dome.complete_window_attributes(handle, "pending", false);

    let completed = dome.publish(dome.now());
    assert_eq!(completed.state.selected_window, Some(handle));
    assert_ne!(completed.state.focused_workspace, initial_workspace);
    assert_eq!(
        completed.state.windows[&handle].workspace,
        Some(completed.state.focused_workspace)
    );
}

#[test]
fn saved_float_slot_is_not_replaced_by_detected_default() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = {
            dev = { layout = "partition_tree", float = { { title = "slotted" } } },
        } }"#,
    );
    let handle = track(&mut dome, "slotted");
    dome.complete_window_attributes(handle, "slotted", false);

    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Float),
        "the detected default leaves a saved slot's mode unchanged"
    );
}

#[test]
fn unmanaging_slotted_window_releases_slot_after_snapshot_reports_saved_placement() {
    let config = r#"local detection_count = 0
    return {
        on_window_detected = function(window)
            detection_count = detection_count + 1
            if detection_count == 1
                and window.mode == 'float'
                and window.workspace.name == 'dev'
                and window.workspace.monitor == 'primary'
            then
                window.unmanage()
            end
        end,
    }"#;
    let layout = r#"return { primary = {
        dev = { layout = "partition_tree", float = { { title = "slotted" } } },
    } }"#;
    let mut dome = TestDome::with_layout(config, layout);

    let first = dome.reserve_window_handle("first slotted window");
    dome.track_window(first, "slotted");
    dome.complete_window_attributes(first, "slotted", false);
    assert!(
        !dome.publish(dome.now()).state.windows.contains_key(&first),
        "the hook sees the saved placement snapshot and unmanages its window"
    );

    let second = dome.reserve_window_handle("second slotted window");
    dome.track_window(second, "slotted");
    dome.complete_window_attributes(second, "slotted", false);
    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&second].display_mode,
        Some(DisplayMode::Float),
        "the successor claims the float slot released by the first window"
    );
}

#[test]
fn unmanaged_minimize_restore_keeps_lifetime_and_accepts_fresh_limits() {
    let config = r#"return {
        on_window_state_changed = function(window)
            if window.minimum_size ~= nil and window.minimum_size.width == 30 then
                window.float()
            end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = track(&mut dome, "pending");
    dome.minimize(handle);
    dome.unminimize(handle);
    dome.complete_window_attributes(handle, "pending", false);
    dome.set_constraint(
        handle,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(30.0)),
            ..Default::default()
        },
    );
    dome.complete_window_attributes(handle, "duplicate", true);
    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Float),
        "the fresh limit reaches the changed hook and duplicate completion does not rerun detection"
    );
}

#[test]
fn changed_hook_unmanage_survives_minimize_and_restore() {
    let config = r#"return {
        on_window_state_changed = function(window)
            if window.title == 'release' then
                window.unmanage()
            end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = track(&mut dome, "managed");
    dome.complete_window_attributes(handle, "managed", false);
    dome.focus(handle);
    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Tiling)
    );

    dome.set_title(handle, "release");
    let unmanaged = dome.publish(dome.now());
    assert_eq!(unmanaged.state.selected_window, Some(handle));
    assert!(
        !unmanaged.state.windows.contains_key(&handle),
        "an unmanaged lifetime is absent from managed publication"
    );

    dome.minimize(handle);
    let minimized = dome.publish(dome.now());
    assert_eq!(minimized.state.selected_window, None);
    dome.unminimize(handle);
    let restored = dome.publish(dome.now());
    assert_eq!(restored.state.selected_window, None);
    assert!(
        !restored.state.windows.contains_key(&handle),
        "restore must not reattach an unmanaged lifetime"
    );

    dome.focus(handle);
    dome.set_title(handle, "still tracked");
    assert_eq!(dome.publish(dome.now()).state.selected_window, Some(handle));
}

#[test]
fn changing_the_selected_managed_window_mode_preserves_selection() {
    let config = r#"return {
        on_window_state_changed = function(window)
            if window.title == 'float selected' then
                window.float()
            end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let selected = track(&mut dome, "selected");
    dome.complete_window_attributes(selected, "selected", false);
    let successor = track(&mut dome, "successor");
    dome.complete_window_attributes(successor, "successor", false);
    dome.focus(selected);
    assert_eq!(
        dome.publish(dome.now()).state.selected_window,
        Some(selected)
    );

    dome.set_title(selected, "float selected");
    let changed = dome.publish(dome.now());
    assert_eq!(changed.state.selected_window, Some(selected));
    assert_eq!(
        changed.state.windows[&selected].display_mode,
        Some(DisplayMode::Float)
    );
}

#[test]
fn changed_hook_attaches_background_window_without_taking_selection() {
    let config = r#"return {
        on_window_detected = function(window)
            if window.title == 'background' then
                window.unmanage()
            end
        end,
        on_window_state_changed = function(window)
            if window.title == 'attach background' then
                window.tile()
            end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let selected = track(&mut dome, "selected");
    dome.complete_window_attributes(selected, "selected", false);
    dome.focus(selected);
    let background = track(&mut dome, "background");
    dome.complete_window_attributes(background, "background", false);

    let before = dome.publish(dome.now());
    assert_eq!(before.state.selected_window, Some(selected));
    assert!(!before.state.windows.contains_key(&background));

    dome.set_title(background, "attach background");
    let changed = dome.publish(dome.now());
    assert_eq!(
        changed.state.selected_window,
        Some(selected),
        "a changed hook must not select an unselected background window that it attaches"
    );
    assert_eq!(
        changed.state.windows[&background].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[test]
fn changed_hook_managed_mode_updates_minimized_unmanaged_resume() {
    let config = r#"return {
        on_window_state_changed = function(window)
            if window.title == 'release' then
                window.unmanage()
            elseif window.title == 'float after restore' then
                window.float()
            end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = track(&mut dome, "pending");
    dome.complete_window_attributes(handle, "pending", false);
    dome.minimize(handle);
    dome.set_title(handle, "release");
    dome.publish(dome.now());
    dome.set_title(handle, "float after restore");

    let minimized = dome.publish(dome.now());
    assert!(minimized.state.windows[&handle].minimized);
    assert_eq!(minimized.state.windows[&handle].workspace, None);

    dome.unminimize(handle);
    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Float),
        "restore applies the mode stored by the minimized hook call"
    );
}

#[test]
fn minimized_window_accepts_fresh_watched_fields() {
    let config = r#"return {
        on_window_state_changed = function(window)
            if window.title == 'minimized title'
                and window.subrole == AXDialog
                and window.maximum_size ~= nil
                and window.maximum_size.width == 30
            then
                window.float()
            end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = track(&mut dome, "pending");
    dome.complete_window_attributes(handle, "pending", false);
    dome.minimize(handle);
    dome.set_title(handle, "minimized title");
    dome.set_role_and_subrole(handle, Some("AXWindow"), Some("AXDialog"));
    dome.set_constraint(
        handle,
        crate::LimitObservation {
            max_width: crate::LimitUpdate::Set(crate::FractionalLength::new(30.0)),
            ..Default::default()
        },
    );
    dome.unminimize(handle);

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&handle].metadata.title(),
        Some("minimized title")
    );
    assert_eq!(
        published.state.windows[&handle].display_mode,
        Some(DisplayMode::Float),
        "the changed hook observes the fresh title, role and limit from the minimized lifetime"
    );
}

#[test]
fn fullscreen_facts_are_separate_from_native_mode_transitions() {
    let mut dome = TestDome::new("return {}");
    let unmanaged = track(&mut dome, "pending");
    dome.observe_fullscreen(unmanaged, true);
    dome.set_fullscreen(unmanaged);
    dome.unset_fullscreen(unmanaged);
    assert!(
        !dome
            .publish(dome.now())
            .state
            .windows
            .contains_key(&unmanaged),
        "native fullscreen reports do not attach a pre-detection window"
    );

    let managed = track(&mut dome, "managed");
    dome.complete_window_attributes(managed, "managed", false);
    dome.observe_fullscreen(managed, true);
    assert_eq!(
        dome.publish(dome.now()).state.windows[&managed].display_mode,
        Some(DisplayMode::Tiling),
        "a fact-only fullscreen observation does not change mode"
    );

    dome.set_fullscreen(managed);
    assert_eq!(
        dome.publish(dome.now()).state.windows[&managed].display_mode,
        Some(DisplayMode::Fullscreen)
    );
    dome.unset_fullscreen(managed);
    assert_eq!(
        dome.publish(dome.now()).state.windows[&managed].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[test]
fn retirement_clears_every_membership_and_releases_saved_slots() {
    for membership in ["pending", "unmanaged", "attached", "minimized"] {
        let config = "return { on_window_detected = function(window) if window.title == 'unmanaged' then window.unmanage() end end }";
        let mut dome = TestDome::new(config);
        let handle = track(&mut dome, membership);
        if membership != "pending" {
            dome.complete_window_attributes(handle, membership, false);
        }
        if membership == "minimized" {
            dome.minimize(handle);
        }
        dome.focus(handle);
        dome.close(handle);
        let retired = dome.publish(dome.now()).state;
        assert_ne!(retired.selected_window, Some(handle), "{membership}");
        assert!(!retired.windows.contains_key(&handle), "{membership}");
        dome.set_title(handle, "late");
        dome.complete_window_attributes(handle, "late", false);
        assert!(!dome.publish(dome.now()).state.windows.contains_key(&handle));
    }

    let layout = r#"return { primary = { dev = {
        layout = 'partition_tree', float = { { title = 'slot' } },
    } } }"#;
    let mut dome = TestDome::with_layout("return {}", layout);
    let first = track(&mut dome, "slot");
    dome.complete_window_attributes(first, "slot", false);
    dome.close(first);
    let successor = dome.reserve_window_handle("successor slot holder");
    dome.track_window(successor, "slot");
    dome.complete_window_attributes(successor, "slot", false);
    assert_eq!(display_mode(&mut dome, successor), Some(DisplayMode::Float));

    let mut dome = TestDome::with_layout("return {}", layout);
    let minimized = track(&mut dome, "slot");
    dome.complete_window_attributes(minimized, "slot", false);
    dome.minimize(minimized);
    dome.close(minimized);
    let successor = dome.reserve_window_handle("successor after minimized retirement");
    dome.track_window(successor, "slot");
    dome.complete_window_attributes(successor, "slot", false);
    assert_eq!(display_mode(&mut dome, successor), Some(DisplayMode::Float));
}

#[test]
fn post_detection_attachment_does_not_rematch_a_saved_slot() {
    let config = r#"return {
        on_window_detected = function(window)
            if window.title == 'candidate slot' then window.unmanage() end
        end,
        on_window_state_changed = function(window)
            if window.title == 'candidate slot' and window.minimum_size ~= nil then window.tile() end
        end,
    }"#;
    let layout = r#"return { primary = { dev = {
        layout = 'partition_tree', tree = { { title = '/slot/' } },
    } } }"#;
    let mut dome = TestDome::with_layout(config, layout);
    let anchor = track(&mut dome, "anchor");
    dome.complete_window_attributes(anchor, "anchor", false);
    let slot_holder = dome.reserve_window_handle("initial slot holder");
    dome.track_window(slot_holder, "slot");
    dome.complete_window_attributes(slot_holder, "slot", false);
    let selected = dome.reserve_window_handle("selected slot matcher");
    dome.track_window(selected, "candidate slot");
    dome.complete_window_attributes(selected, "candidate slot", false);
    let background = dome.reserve_window_handle("background slot matcher");
    dome.track_window(background, "candidate slot");
    dome.complete_window_attributes(background, "candidate slot", false);
    dome.close(slot_holder);
    dome.publish(dome.now());

    dome.focus(selected);
    dome.set_constraint(
        selected,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(10.0)),
            ..Default::default()
        },
    );
    let selected_attached = dome.publish(dome.now()).state;
    assert_eq!(selected_attached.selected_window, Some(selected));
    assert_eq!(
        selected_attached.windows[&selected].workspace,
        Some(selected_attached.focused_workspace)
    );
    let focused_workspace = selected_attached
        .workspaces
        .iter()
        .find(|workspace| workspace.id == selected_attached.focused_workspace)
        .unwrap();
    assert!(matches!(
        dome.workspace_layout(focused_workspace.monitor, &focused_workspace.name)
            .iter()
            .find(|(handle, _)| *handle == selected)
            .map(|(_, entry)| entry),
        Some(WorkspaceEntry::Tiling {
            is_highlighted: true,
            ..
        })
    ));

    dome.focus(anchor);
    dome.set_constraint(
        background,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(10.0)),
            ..Default::default()
        },
    );
    let background_attached = dome.publish(dome.now()).state;
    assert_eq!(background_attached.selected_window, Some(anchor));
    assert_eq!(
        background_attached.windows[&background].workspace,
        Some(background_attached.focused_workspace)
    );

    let successor = dome.reserve_window_handle("untouched slot claimant");
    dome.track_window(successor, "slot");
    dome.complete_window_attributes(successor, "slot", false);
    let state = dome.publish(dome.now()).state;
    let successor_workspace = state.windows[&successor].workspace.unwrap();
    let successor_workspace = state
        .workspaces
        .iter()
        .find(|workspace| workspace.id == successor_workspace)
        .unwrap();
    assert_eq!(successor_workspace.name, "dev");
    assert_eq!(
        state.windows[&successor].display_mode,
        Some(DisplayMode::Tiling)
    );
    assert_ne!(
        state.windows[&successor].workspace,
        state.windows[&selected].workspace
    );
}

#[test]
fn background_unmanage_preserves_selection_and_removes_publication() {
    let config = changed_mode_config("release", "unmanage");
    let mut dome = TestDome::new(&config);
    let selected = track(&mut dome, "selected");
    dome.complete_window_attributes(selected, "selected", false);
    let background = track(&mut dome, "background");
    dome.complete_window_attributes(background, "background", false);
    dome.focus(selected);

    dome.set_title(background, "release");
    let state = dome.publish(dome.now()).state;
    assert_eq!(state.selected_window, Some(selected));
    assert!(!state.windows.contains_key(&background));
}

#[test]
fn selected_unmanage_keeps_close_target() {
    let config = changed_mode_config("release", "unmanage");
    let mut dome = TestDome::new(&config);
    let handle = track(&mut dome, "target");
    dome.complete_window_attributes(handle, "target", false);
    dome.focus(handle);
    dome.set_title(handle, "release");
    assert_eq!(dome.publish(dome.now()).state.selected_window, Some(handle));
    dome.run_action(Action::Close);
    assert!(
        dome.publish(dome.now())
            .commands
            .contains(&CompositorCommand::Close(handle))
    );
}

#[test]
fn minimized_mode_calls_only_change_the_restored_mode() {
    for initial in ["tile", "float", "fullscreen", "unmanage"] {
        for requested in ["tile", "float", "fullscreen"] {
            let config = format!(
                "return {{ on_window_detected = function(window) window.{initial}() end, on_window_state_changed = function(window) if window.title == 'change' then window.{requested}() end end }}"
            );
            let mut dome = TestDome::new(&config);
            let handle = track(&mut dome, "target");
            dome.complete_window_attributes(handle, "target", false);
            dome.minimize(handle);
            dome.set_title(handle, "change");
            let minimized = dome.publish(dome.now()).state;
            assert!(
                minimized
                    .windows
                    .get(&handle)
                    .is_some_and(|window| window.minimized)
            );
            dome.unminimize(handle);
            let expected = match requested {
                "tile" => DisplayMode::Tiling,
                "float" => DisplayMode::Float,
                "fullscreen" => DisplayMode::Fullscreen,
                _ => unreachable!(),
            };
            assert_eq!(
                display_mode(&mut dome, handle),
                Some(expected),
                "{initial}->{requested}"
            );

            dome.minimize(handle);
            let before = dome.publish(dome.now()).state.windows[&handle].clone();
            dome.set_title(handle, "reset");
            dome.publish(dome.now());
            dome.set_title(handle, "change");
            let after = dome.publish(dome.now()).state.windows[&handle].clone();
            assert_eq!(after.workspace, before.workspace);
            assert_eq!(after.display_mode, before.display_mode);
            assert_eq!(after.minimized, before.minimized);
        }
    }
}

#[test]
fn minimized_unmanage_clears_resume_and_releases_saved_slot() {
    let config = changed_mode_config("release", "unmanage");
    let layout = r#"return { primary = { dev = {
        layout = 'partition_tree', float = { { title = 'slot' } },
    } } }"#;
    let mut dome = TestDome::with_layout(&config, layout);
    let first = track(&mut dome, "slot");
    dome.complete_window_attributes(first, "slot", false);
    dome.minimize(first);
    dome.set_title(first, "release");
    dome.unminimize(first);
    assert!(!dome.publish(dome.now()).state.windows.contains_key(&first));

    let successor = dome.reserve_window_handle("successor after minimized unmanage");
    dome.track_window(successor, "slot");
    dome.complete_window_attributes(successor, "slot", false);
    assert_eq!(display_mode(&mut dome, successor), Some(DisplayMode::Float));
}

#[test]
fn attached_mode_transition_matrix_preserves_selected_and_background_focus() {
    let cases = [
        ("tile", "float", "float", DisplayMode::Float),
        ("tile", "fullscreen", "fullscreen", DisplayMode::Fullscreen),
        ("float", "tile", "tile", DisplayMode::Tiling),
        ("float", "fullscreen", "fullscreen", DisplayMode::Fullscreen),
        ("fullscreen", "tile", "tile", DisplayMode::Tiling),
        ("fullscreen", "float", "float", DisplayMode::Float),
    ];

    for strategy in ["partition_tree", "master", "scrolling"] {
        for (source, title, method, expected) in cases {
            for target_selected in [true, false] {
                let config = format!(
                    "return {{ layout = '{strategy}', on_window_detected = function(window) if window.title == 'target' then window.{source}() end end, on_window_state_changed = function(window) if window.title == '{title}' then window.{method}() end end }}"
                );
                let mut dome = TestDome::new(&config);
                let target = track(&mut dome, "target");
                dome.complete_window_attributes(target, "target", false);
                let c = track(&mut dome, "c");
                dome.complete_window_attributes(c, "c", false);
                let b = track(&mut dome, "b");
                dome.complete_window_attributes(b, "b", false);
                let selected = if target_selected {
                    dome.focus(target);
                    dome.focus(c);
                    dome.focus(b);
                    dome.focus(target);
                    target
                } else {
                    dome.focus(c);
                    dome.focus(target);
                    dome.focus(b);
                    b
                };
                dome.publish(dome.now());

                dome.set_title(target, title);
                let state = dome.publish(dome.now()).state;
                assert_eq!(
                    state.selected_window,
                    Some(selected),
                    "{strategy} {source}->{method}, target_selected={target_selected}"
                );
                assert_eq!(
                    state.windows[&target].display_mode,
                    Some(expected),
                    "{strategy} {source}->{method}"
                );

                let close_order = if target_selected {
                    [target, b, c]
                } else {
                    [b, target, c]
                };
                for expected_close in close_order {
                    assert_eq!(
                        dome.publish(dome.now()).state.selected_window,
                        Some(expected_close),
                        "{strategy} {source}->{method}, target_selected={target_selected}: focus history before close"
                    );
                    dome.run_action(Action::Close);
                    let update = dome.publish(dome.now());
                    assert!(
                        update
                            .commands
                            .contains(&CompositorCommand::Close(expected_close))
                    );
                    dome.close(expected_close);
                }
            }
        }
    }
}

#[test]
fn selected_container_cleanup_keeps_one_target_in_the_requested_collection() {
    let cases = [
        (
            "partition_tree",
            r#"return { primary = { ['0'] = { layout = 'partition_tree', tree = {
                split = 'horizontal', children = {
                    { split = 'vertical', children = { { title = 'target' }, { title = 'sibling' } } },
                    { title = 'outside' },
                },
            } } } }"#,
        ),
        (
            "scrolling",
            r#"return { primary = { ['0'] = { layout = 'scrolling', columns = {
                { title = 'target' },
                { title = 'sibling' },
                { title = 'outside' },
            } } } }"#,
        ),
    ];

    for (strategy, layout) in cases {
        let config = format!(
            "return {{ layout = '{strategy}', on_window_state_changed = function(window) if window.title == 'float target' then window.float() end end }}"
        );
        let mut dome = TestDome::with_layout(&config, layout);
        let target = track(&mut dome, "target");
        dome.complete_window_attributes(target, "target", false);
        let sibling = track(&mut dome, "sibling");
        dome.complete_window_attributes(sibling, "sibling", false);
        let outside = track(&mut dome, "outside");
        dome.complete_window_attributes(outside, "outside", false);
        dome.focus(target);
        dome.run_action(Action::Focus {
            target: crate::action::FocusTarget::Parent,
        });
        assert_eq!(
            dome.publish(dome.now()).state.selected_window,
            None,
            "{strategy}: the target's container must be selected before cleanup"
        );

        dome.set_title(target, "float target");
        let layout = dome.workspace_layout(crate::MonitorHandle::new(0), "0");
        assert_eq!(
            layout
                .iter()
                .filter(|(candidate, _)| *candidate == target)
                .count(),
            1,
            "{strategy}: ordinary selected-container cleanup must leave one target"
        );
        assert!(matches!(
            layout
                .iter()
                .find(|(candidate, _)| *candidate == target)
                .map(|(_, entry)| entry),
            Some(WorkspaceEntry::Float { .. })
        ));
    }
}

#[test]
fn attached_same_mode_calls_preserve_complete_publication() {
    for strategy in ["partition_tree", "master", "scrolling"] {
        for (initial, repeated) in [
            ("tile", "tile"),
            ("float", "float"),
            ("fullscreen", "fullscreen"),
        ] {
            let config = if initial == "float" {
                format!(
                    "return {{ layout = '{strategy}', on_window_state_changed = function(window) if window.title == 'first float' or window.title == 'repeat' then window.float() end end }}"
                )
            } else {
                format!(
                    "return {{ layout = '{strategy}', on_window_detected = function(window) window.{initial}() end, on_window_state_changed = function(window) if window.title == 'repeat' then window.{repeated}() end end }}"
                )
            };
            let mut dome = TestDome::new(&config);
            let handle = dome.reserve_window_handle("same-mode target");
            if initial == "float" {
                dome.track_window_with_border_box(
                    handle,
                    "target",
                    Some(crate::PixelRect::new(500, 500, 40, 20)),
                );
            } else {
                dome.track_window(handle, "target");
            }
            dome.complete_window_attributes(handle, "target", false);
            if initial == "float" {
                dome.set_title(handle, "first float");
                assert!(
                    is_published_float(&mut dome, handle),
                    "{strategy}: the first float must publish using the current tile box"
                );
            }
            if initial == "tile" {
                let sibling = track(&mut dome, "sibling");
                dome.complete_window_attributes(sibling, "sibling", false);
                dome.focus(handle);
                let default_layout = dome
                    .shown_layout(crate::MonitorHandle::new(0), "0")
                    .expect("the default tile arrangement is shown");
                dome.run_action(Action::Move {
                    target: crate::action::MoveTarget::Right,
                });
                assert_ne!(
                    dome.shown_layout(crate::MonitorHandle::new(0), "0"),
                    Some(default_layout),
                    "{strategy}: tile same-mode setup must leave the default arrangement"
                );
            }
            let before_state = dome.publish(dome.now()).state;
            let before_monitors = before_state.monitors.clone();
            let before_workspaces = before_state.workspaces.clone();
            let before_window = before_state.windows[&handle].clone();
            let workspace = before_workspaces
                .iter()
                .find(|workspace| workspace.id == before_window.workspace.unwrap())
                .unwrap();
            let workspace_monitor = workspace.monitor;
            let workspace_name = workspace.name.clone();
            let before_layout = dome
                .shown_layout(workspace_monitor, &workspace_name)
                .expect("the same-mode target's workspace is shown");
            dome.set_title(handle, "repeat");
            let after_state = dome.publish(dome.now()).state;
            assert_eq!(
                after_state.monitors, before_monitors,
                "{strategy} {initial}"
            );
            assert_eq!(
                after_state.workspaces, before_workspaces,
                "{strategy} {initial}"
            );
            assert_eq!(after_state.selected_window, before_state.selected_window);
            assert_eq!(
                after_state.windows[&handle].workspace,
                before_window.workspace
            );
            assert_eq!(
                after_state.windows[&handle].display_mode,
                before_window.display_mode
            );
            assert_eq!(
                after_state.windows[&handle].minimized,
                before_window.minimized
            );
            assert_eq!(after_state.windows[&handle].urgent, before_window.urgent);
            assert_eq!(
                dome.shown_layout(workspace_monitor, &workspace_name),
                Some(before_layout),
                "{strategy} {initial}: the complete visible layout changed"
            );
            if initial == "float" {
                assert!(
                    is_published_float(&mut dome, handle),
                    "{strategy}: the repeated float call removed published float membership"
                );
            }
        }
    }
}

#[test]
fn fullscreen_to_tiling_keeps_another_fullscreen_window() {
    for strategy in ["partition_tree", "master", "scrolling"] {
        let config = format!(
            "return {{ layout = '{strategy}', on_window_detected = function(window) window.fullscreen() end, on_window_state_changed = function(window) if window.title == 'tile target' then window.tile() end end }}"
        );
        let mut dome = TestDome::new(&config);
        let other = track(&mut dome, "other fullscreen");
        dome.complete_window_attributes(other, "other fullscreen", false);
        let target = track(&mut dome, "target fullscreen");
        dome.complete_window_attributes(target, "target fullscreen", false);
        dome.focus(target);
        dome.set_title(target, "tile target");
        let state = dome.publish(dome.now()).state;
        assert_eq!(state.selected_window, Some(target));
        assert_eq!(
            state.windows[&target].display_mode,
            Some(DisplayMode::Tiling)
        );
        assert_eq!(
            display_mode(&mut dome, other),
            Some(DisplayMode::Fullscreen)
        );
    }
}

#[test]
fn fullscreen_to_float_uses_work_area_without_first_sight_geometry() {
    let config = changed_mode_config("float", "float");
    let mut dome = TestDome::new(&config);
    let handle = dome.reserve_window_handle("no first-sight box");
    dome.track_window_with_border_box(handle, "target", None);
    dome.complete_window_attributes(handle, "target", true);

    dome.set_title(handle, "float");
    assert_eq!(display_mode(&mut dome, handle), Some(DisplayMode::Float));
    assert!(
        is_published_float(&mut dome, handle),
        "the work-area fallback is visible as a published float"
    );
}

#[test]
fn fullscreen_to_float_with_offscreen_first_sight_is_not_published() {
    let config = changed_mode_config("float", "float");
    let mut dome = TestDome::new(&config);
    let handle = dome.reserve_window_handle("offscreen first sight");
    dome.track_window_with_border_box(
        handle,
        "target",
        Some(crate::PixelRect::new(500, 500, 40, 20)),
    );
    dome.complete_window_attributes(handle, "target", true);
    dome.set_title(handle, "float");

    assert_eq!(display_mode(&mut dome, handle), Some(DisplayMode::Float));
    assert!(!is_published_float(&mut dome, handle));
}

#[test]
fn tiled_to_float_uses_the_onscreen_tile_box() {
    let config = changed_mode_config("float", "float");
    let mut dome = TestDome::new(&config);
    let handle = dome.reserve_window_handle("offscreen tiled first sight");
    dome.track_window_with_border_box(
        handle,
        "target",
        Some(crate::PixelRect::new(500, 500, 40, 20)),
    );
    dome.complete_window_attributes(handle, "target", false);
    dome.set_title(handle, "float");

    assert!(
        is_published_float(&mut dome, handle),
        "tile-to-float must recover the current onscreen tile rather than first sight"
    );
}

#[test]
fn fullscreen_to_float_does_not_reuse_retired_lifetime_geometry() {
    let config = changed_mode_config("float", "float");
    let mut dome = TestDome::new(&config);
    let handle = dome.reserve_window_handle("reused native handle");
    dome.track_window_with_border_box(handle, "first", Some(crate::PixelRect::new(0, 0, 40, 20)));
    dome.complete_window_attributes(handle, "first", true);
    dome.close(handle);
    dome.publish(dome.now());

    dome.track_window_with_border_box(
        handle,
        "second",
        Some(crate::PixelRect::new(500, 500, 40, 20)),
    );
    dome.complete_window_attributes(handle, "second", true);
    dome.set_title(handle, "float");

    let state = dome.publish(dome.now()).state;
    assert_eq!(
        state.windows[&handle].display_mode,
        Some(DisplayMode::Float)
    );
    let workspace = state.windows[&handle].workspace.unwrap();
    let layout = dome.workspace_layout(
        crate::MonitorHandle::new(0),
        &state
            .workspaces
            .iter()
            .find(|candidate| candidate.id == workspace)
            .unwrap()
            .name,
    );
    assert!(
        !layout.iter().any(|(candidate, entry)| *candidate == handle
            && matches!(entry, crate::publication::WorkspaceEntry::Float { .. })),
        "the replacement must use its offscreen first-sight geometry rather than the retired lifetime's box"
    );
}

#[test]
fn changed_hook_triggers_only_for_watched_fields() {
    let config = r#"return {
        on_window_state_changed = function(window)
            if window.title == 'trigger' then window.float() else window.fullscreen() end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = track(&mut dome, "target");
    dome.complete_window_attributes(handle, "target", false);

    dome.observe_fullscreen(handle, true);
    assert_eq!(display_mode(&mut dome, handle), Some(DisplayMode::Tiling));

    dome.set_constraint(
        handle,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(10.0)),
            ..Default::default()
        },
    );
    assert_eq!(
        display_mode(&mut dome, handle),
        Some(DisplayMode::Fullscreen)
    );
}

#[test]
fn duplicate_completion_with_changed_windows_style_does_not_start_changed_hook() {
    let config = r#"return {
        on_window_state_changed = function(window) window.float() end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = dome.reserve_window_handle("Windows style target");
    dome.track_window(handle, "target");
    dome.handle().complete_window_attributes(
        handle,
        crate::WindowAttributes {
            metadata: Box::new(WindowsTestMetadata {
                title: Some("target".to_owned()),
                process: "test.exe".to_owned(),
                style: 0,
                ex_style: 0,
            }),
            is_fullscreen: false,
            is_root: Some(true),
            elevated: Some(false),
            native_fullscreen: None,
        },
    );
    dome.publish(dome.now());
    dome.handle().complete_window_attributes(
        handle,
        crate::WindowAttributes {
            metadata: Box::new(WindowsTestMetadata {
                title: Some("target".to_owned()),
                process: "test.exe".to_owned(),
                style: 0x8000_0000,
                ex_style: 0,
            }),
            is_fullscreen: false,
            is_root: Some(true),
            elevated: Some(false),
            native_fullscreen: None,
        },
    );

    assert_eq!(
        display_mode(&mut dome, handle),
        Some(DisplayMode::Tiling),
        "a later style value has no changed-trigger ingress"
    );
}

#[test]
fn frame_only_movement_does_not_start_changed_hook() {
    let config = r#"return {
        on_window_state_changed = function(window) window.float() end,
    }"#;
    let work_area = crate::PixelRect::<crate::Physical>::new(0, 0, 100, 20);
    let mut dome = TestDome::<crate::Physical>::boot(config, None, work_area);
    let handle = dome.reserve_window_handle("physical movement target");
    dome.track_window(handle, "target");
    dome.complete_window_attributes(handle, "target", false);
    dome.handle().window_moved(handle, false, None, None);

    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Tiling),
        "a frame-only native movement carries no watched field and starts no changed hook"
    );
}

#[test]
fn watched_title_and_limits_trigger_for_unmanaged_windows() {
    let config = r#"return {
        on_window_detected = function(window) window.unmanage() end,
        on_window_state_changed = function(window)
            if window.title == 'title trigger' then window.float() end
            if window.minimum_size ~= nil then window.fullscreen() end
        end,
    }"#;
    let mut dome = TestDome::new(config);
    let handle = track(&mut dome, "unmanaged");
    dome.complete_window_attributes(handle, "unmanaged", false);
    dome.set_title(handle, "title trigger");
    assert_eq!(display_mode(&mut dome, handle), Some(DisplayMode::Float));

    dome.run_action(Action::Close);
    let second = track(&mut dome, "second unmanaged");
    dome.complete_window_attributes(second, "second unmanaged", false);
    dome.set_constraint(
        second,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(10.0)),
            ..Default::default()
        },
    );
    assert_eq!(
        display_mode(&mut dome, second),
        Some(DisplayMode::Fullscreen)
    );
}

#[test]
fn zebar_changed_default_matches_process_case_insensitively_and_requires_zebar_title() {
    let mut dome = TestDome::new("return {}");
    let zebar = dome.open_raw_hooked(
        "zebar",
        Box::new(WindowsTestMetadata {
            title: Some(String::new()),
            process: "ZeBaR.ExE".to_owned(),
            style: 0,
            ex_style: 0,
        }),
    );
    let control = dome.open_raw_hooked(
        "control",
        Box::new(WindowsTestMetadata {
            title: Some(String::new()),
            process: "other.exe".to_owned(),
            style: 0,
            ex_style: 0,
        }),
    );
    dome.set_title(zebar, "Zebar - bar");
    dome.set_title(control, "Zebar - bar");
    let state = dome.publish(dome.now()).state;
    assert!(!state.windows.contains_key(&zebar));
    assert_eq!(
        state.windows[&control].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[test]
fn retired_handle_rejects_late_completion() {
    let mut dome = TestDome::new("return {}");
    let handle = track(&mut dome, "retired");
    dome.close(handle);
    dome.complete_window_attributes(handle, "late", false);
    assert!(!dome.publish(dome.now()).state.windows.contains_key(&handle));
}

#[test]
fn legacy_insert_still_completes_a_lifetime() {
    let mut dome = TestDome::new("return {}");
    let id = dome.open_focused(window("legacy"));
    assert_eq!(
        dome.publish(dome.now()).state.windows[&id].display_mode,
        Some(DisplayMode::Tiling)
    );
}
