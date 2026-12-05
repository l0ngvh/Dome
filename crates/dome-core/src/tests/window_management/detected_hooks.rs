use crate::action::{Action, FocusTarget, MonitorTarget};
use crate::publication::DisplayMode;
use crate::tests::fixtures::test_dome::NonStandardRoleMetadata;
use crate::tests::fixtures::{TestDome, monitor, window};
use crate::{
    AttributeValue, WindowAttributes, WindowHookFields, WindowHookPlatformFields, WindowMatcher,
    WindowMetadata,
};

#[derive(Clone, Debug)]
struct HookMetadata {
    title: Option<String>,
    application: Option<String>,
    bundle_id: Option<String>,
    process: Option<String>,
    class: Option<String>,
    aumid: Option<String>,
    platform: WindowHookPlatformFields,
}

impl std::fmt::Display for HookMetadata {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.title.as_deref().unwrap_or(""))
    }
}

impl WindowMetadata for HookMetadata {
    fn app_name(&self) -> Option<String> {
        self.application.clone()
    }

    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }

    fn clone_box(&self) -> Box<dyn WindowMetadata> {
        Box::new(self.clone())
    }

    fn matches_window_matcher(&self, matcher: &WindowMatcher) -> bool {
        let values = [
            (matcher.app.as_deref(), self.application.as_deref()),
            (matcher.bundle_id.as_deref(), self.bundle_id.as_deref()),
            (matcher.title.as_deref(), self.title.as_deref()),
            (matcher.process.as_deref(), self.process.as_deref()),
            (matcher.class.as_deref(), self.class.as_deref()),
            (matcher.aumid.as_deref(), self.aumid.as_deref()),
        ];
        let mut specified = false;
        for (pattern, value) in values {
            let Some(pattern) = pattern else { continue };
            specified = true;
            if !value.is_some_and(|value| crate::pattern_matches(pattern, value)) {
                return false;
            }
        }
        specified
    }

    fn to_window_matcher(&self) -> WindowMatcher {
        WindowMatcher {
            app: self.application.clone(),
            bundle_id: self.bundle_id.clone(),
            title: self.title.clone(),
            process: self.process.clone(),
            class: self.class.clone(),
            aumid: self.aumid.clone(),
        }
    }

    fn hook_fields(&self) -> WindowHookFields {
        WindowHookFields {
            title: self.title.clone(),
            application: self.application.clone(),
            platform: Some(self.platform.clone()),
        }
    }
}

fn macos_metadata(role: Option<&str>, subrole: Option<&str>) -> HookMetadata {
    HookMetadata {
        title: Some("ordinary".to_owned()),
        application: Some("Ordinary".to_owned()),
        bundle_id: Some("example.ordinary".to_owned()),
        process: None,
        class: None,
        aumid: None,
        platform: WindowHookPlatformFields::Macos {
            bundle_id: Some("example.ordinary".to_owned()),
            role: role.map_or(AttributeValue::Absent, |value| {
                AttributeValue::Value(value.to_owned())
            }),
            subrole: subrole.map_or(AttributeValue::Absent, |value| {
                AttributeValue::Value(value.to_owned())
            }),
            position_settable: Some(true),
            size_settable: Some(true),
            main_settable: Some(true),
        },
    }
}

fn windows_metadata(style: u32, ex_style: u32, is_owned: bool) -> HookMetadata {
    HookMetadata {
        title: Some("ordinary".to_owned()),
        application: Some("Ordinary".to_owned()),
        bundle_id: None,
        process: Some("ordinary.exe".to_owned()),
        class: Some("OrdinaryWindow".to_owned()),
        aumid: Some("example.ordinary".to_owned()),
        platform: WindowHookPlatformFields::Windows {
            process: "ordinary.exe".to_owned(),
            process_path: Some("C:\\ordinary.exe".to_owned()),
            class: Some("OrdinaryWindow".to_owned()),
            aumid: Some("example.ordinary".to_owned()),
            style,
            ex_style,
            is_owned,
        },
    }
}

fn detect(
    dome: &mut TestDome,
    label: &str,
    metadata: HookMetadata,
    is_fullscreen: bool,
    is_root: Option<bool>,
    elevated: Option<bool>,
    native_fullscreen: Option<bool>,
) -> crate::WindowHandle {
    let handle = dome.reserve_window_handle(label);
    dome.track_window(handle, metadata.title.as_deref().unwrap_or(""));
    dome.handle().complete_window_attributes(
        handle,
        WindowAttributes {
            metadata: Box::new(metadata),
            is_fullscreen,
            is_root,
            elevated,
            native_fullscreen,
        },
    );
    handle
}

fn assert_mode(dome: &mut TestDome, handle: crate::WindowHandle, expected: Option<DisplayMode>) {
    let state = dome.publish(dome.now()).state;
    assert_eq!(
        state
            .windows
            .get(&handle)
            .and_then(|window| window.display_mode),
        expected
    );
}

fn mode(dome: &mut TestDome, handle: crate::WindowHandle) -> Option<DisplayMode> {
    dome.publish(dome.now())
        .state
        .windows
        .get(&handle)
        .and_then(|window| window.display_mode)
}

fn hook_config(body: &str) -> String {
    format!("return {{ on_window_detected = function(window) {body} end }}")
}

#[test]
fn detected_hook_unmanage_produces_unmanaged_window() {
    let mut dome = TestDome::new(&hook_config("window.unmanage()"));
    let id = dome.open_hooked_focused(window("target"));

    let published = dome.publish(dome.now());
    assert!(
        !published.state.windows.contains_key(&id),
        "on_window_detected calling unmanage() omits the window from managed publication"
    );
}

#[test]
fn detected_hook_float_produces_floating_window() {
    let mut dome = TestDome::new(&hook_config("window.float()"));
    let id = dome.open_hooked_focused(window("target"));

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&id].display_mode,
        Some(DisplayMode::Float)
    );
}

#[test]
fn detected_hook_fullscreen_produces_fullscreen_window() {
    let mut dome = TestDome::new(&hook_config("window.fullscreen()"));
    let id = dome.open_hooked_focused(window("target"));

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&id].display_mode,
        Some(DisplayMode::Fullscreen)
    );
}

#[test]
fn detected_hook_tile_produces_tiling_window() {
    let mut dome = TestDome::new(&hook_config("window.tile()"));
    let id = dome.open_hooked_focused(window("target"));

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&id].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[test]
fn detected_hook_error_keeps_completed_mode_calls() {
    let mut dome = TestDome::new(&hook_config(
        "window.float(); error('deliberate test error')",
    ));
    let id = dome.open_hooked_focused(window("target"));

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&id].display_mode,
        Some(DisplayMode::Float),
        "a configured-hook failure keeps mode calls completed before the error (R47)"
    );
}

#[test]
fn no_hook_config_tiles_by_default() {
    let mut dome = TestDome::new("return {}");
    let id = dome.open_focused(window("standard"));

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&id].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[test]
fn detected_hook_snapshot_precedes_default_placement() {
    let mut dome = TestDome::new(&hook_config(
        "if window.mode == 'unmanaged' and window.workspace == nil then window.float() else window.fullscreen() end",
    ));
    let id = dome.open_hooked_focused(window("target"));

    assert_eq!(
        dome.publish(dome.now()).state.windows[&id].display_mode,
        Some(DisplayMode::Float),
        "an unplaced detection snapshot stays unmanaged even though the default tiles before the configured function"
    );
}

#[test]
fn detected_hook_reads_title_and_branches() {
    let config = r#"return { on_window_detected = function(window)
        if window.title == 'special' then
            window.float()
        end
    end }"#;
    let mut dome = TestDome::new(config);

    let special = dome.open_hooked_focused(window("special"));
    let normal = dome.open_hooked_focused(window("normal"));

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&special].display_mode,
        Some(DisplayMode::Float)
    );
    assert_eq!(
        published.state.windows[&normal].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[test]
fn detected_hook_rejects_invalid_reads_and_writes_and_keeps_snapshot_frozen() {
    let config = r#"return { on_window_detected = function(window)
        local rejected = 0
        if not pcall(function() return window.titel end) then rejected = rejected + 1 end
        if not pcall(function() return window.process end) then rejected = rejected + 1 end
        if not pcall(function() window.title = 'replacement' end) then rejected = rejected + 1 end
        window.float()
        if window.mode == 'unmanaged' then rejected = rejected + 1 end
        if rejected == 4 then window.fullscreen() end
    end }"#;
    let mut dome = TestDome::new(config);
    let handle = dome.open_hooked_focused(window("target"));

    assert_eq!(
        dome.publish(dome.now()).state.windows[&handle].display_mode,
        Some(DisplayMode::Fullscreen),
        "unknown and foreign-platform reads and field writes raise while mode remains frozen"
    );
}

#[test]
fn macos_hook_snapshot_keeps_every_value_frozen_across_a_real_await() {
    let config = r#"local saved_actions
return {
    keymaps = { main = { x = function(actions) saved_actions = actions end } },
    on_window_detected = function(window)
        saved_actions.execute('held'):await()
        local rejected = 0
        if not pcall(function() return window.process end) then rejected = rejected + 1 end
        if not pcall(function() return window.titel end) then rejected = rejected + 1 end
        if not pcall(function() window.title = 'written' end) then rejected = rejected + 1 end
        if window.title == 'before'
            and window.application == 'Before App'
            and window.bundle_id == 'example.before'
            and window.role == AXWindow
            and window.subrole == AXStandardWindow
            and window.position_settable == true
            and window.size_settable == true
            and window.main_settable == true
            and window.is_fullscreen == false
            and window.mode == 'unmanaged'
            and window.workspace == nil
            and window.minimum_size.width == 10
            and window.minimum_size.height == 20
            and window.maximum_size.width == 30
            and window.maximum_size.height == 40
            and rejected == 3
        then
            window.float()
        end
    end,
}"#;
    let mut dome = TestDome::new(config);
    dome.press("main", "x");
    dome.publish(dome.now());
    let release = dome.hold_execute();

    let mut metadata = macos_metadata(Some("AXWindow"), Some("AXStandardWindow"));
    metadata.title = Some("before".into());
    metadata.application = Some("Before App".into());
    metadata.bundle_id = Some("example.before".into());
    if let WindowHookPlatformFields::Macos { bundle_id, .. } = &mut metadata.platform {
        *bundle_id = Some("example.before".into());
    }
    let handle = dome.reserve_window_handle("frozen macOS snapshot");
    dome.track_window(handle, "before");
    dome.set_constraint(
        handle,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(10.0)),
            min_height: crate::LimitUpdate::Set(crate::FractionalLength::new(20.0)),
            max_width: crate::LimitUpdate::Set(crate::FractionalLength::new(30.0)),
            max_height: crate::LimitUpdate::Set(crate::FractionalLength::new(40.0)),
        },
    );
    dome.handle().complete_window_attributes(
        handle,
        WindowAttributes {
            metadata: Box::new(metadata),
            is_fullscreen: false,
            is_root: Some(true),
            elevated: None,
            native_fullscreen: Some(false),
        },
    );
    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Tiling));

    dome.set_title(handle, "after");
    dome.observe_fullscreen(handle, true);
    dome.set_constraint(
        handle,
        crate::LimitObservation {
            min_width: crate::LimitUpdate::Set(crate::FractionalLength::new(100.0)),
            ..Default::default()
        },
    );
    dome.publish(dome.now());
    release
        .send(Ok(std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        }))
        .unwrap();

    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Float));
}

#[test]
fn windows_hook_snapshot_exposes_every_platform_field_and_flag_error_after_await() {
    let config = r#"local saved_actions
return {
    keymaps = { main = { x = function(actions) saved_actions = actions end } },
    on_window_detected = function(window)
        saved_actions.execute('held'):await()
        local bad_zero = not pcall(function() return window.style:has(0) end)
        local bad_range = not pcall(function() return window.style:has(0x100000000) end)
        local foreign = not pcall(function() return window.bundle_id end)
        if window.title == 'Windows title'
            and window.application == 'Windows App'
            and window.process == 'sample.exe'
            and window.process_path == 'C:\\sample.exe'
            and window.class == 'SampleClass'
            and window.aumid == 'sample.aumid'
            and window.style:has(WS_POPUP)
            and window.ex_style:has(WS_EX_APPWINDOW)
            and window.is_owned == true
            and window.minimum_size == nil
            and window.maximum_size == nil
            and bad_zero and bad_range and foreign
        then
            window.fullscreen()
        end
    end,
}"#;
    let mut dome = TestDome::new(config);
    dome.press("main", "x");
    dome.publish(dome.now());
    let release = dome.hold_execute();

    let mut metadata = windows_metadata(0x8000_0000, 0x0004_0000, true);
    metadata.title = Some("Windows title".into());
    metadata.application = Some("Windows App".into());
    metadata.process = Some("sample.exe".into());
    metadata.class = Some("SampleClass".into());
    metadata.aumid = Some("sample.aumid".into());
    metadata.platform = WindowHookPlatformFields::Windows {
        process: "sample.exe".into(),
        process_path: Some("C:\\sample.exe".into()),
        class: Some("SampleClass".into()),
        aumid: Some("sample.aumid".into()),
        style: 0x8000_0000,
        ex_style: 0x0004_0000,
        is_owned: true,
    };
    let handle = detect(
        &mut dome,
        "frozen Windows snapshot",
        metadata,
        false,
        Some(true),
        None,
        None,
    );
    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Tiling));
    dome.set_title(handle, "changed while held");
    dome.publish(dome.now());
    release
        .send(Ok(std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        }))
        .unwrap();

    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Fullscreen));
}

#[test]
fn held_hook_keeps_workspace_origin_frozen_after_its_workspace_is_parked() {
    let config = r#"local saved_actions
return {
    keymaps = { main = { x = function(actions) saved_actions = actions end } },
    on_window_detected = function(window)
        saved_actions.execute('held'):await()
        if window.workspace.name == 'dev' and window.workspace.monitor == 'second' then
            window.float()
        end
    end,
}"#;
    let mut dome = TestDome::with_layout(
        config,
        "return { second = { dev = { layout = 'partition_tree', tree = { { title = 'parked while hook waits' } } } } }",
    );
    let secondary = dome.add_monitor(monitor("second", [100, 0, 100, 20]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("second".into()),
        },
    });
    dome.press("main", "x");
    dome.publish(dome.now());
    let release = dome.hold_execute();
    let handle = dome.open_hooked_focused(window("parked while hook waits"));
    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Tiling));

    dome.remove_monitor(secondary);
    release
        .send(Ok(std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        }))
        .unwrap();

    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Float));
}

#[test]
fn completed_hook_window_reports_that_its_invocation_ended() {
    let config = r#"local saved
return {
    on_window_detected = function(window)
        if saved == nil then saved = window end
    end,
    on_window_state_changed = function(window)
        local ok, message = pcall(saved.float)
        if not ok and string.find(tostring(message), 'hook invocation has ended', 1, true) then
            window.fullscreen()
        end
    end,
}"#;
    let mut dome = TestDome::new(config);
    let handle = dome.open_hooked_focused(window("completed invocation"));
    dome.set_title(handle, "changed after completion");
    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Fullscreen));
}

#[test]
fn held_hook_reports_retirement_and_cannot_mutate_a_reused_handle() {
    let config = r#"local saved_actions
return {
    keymaps = { main = { x = function(actions) saved_actions = actions end } },
    on_window_detected = function(window)
        if window.title == 'predecessor' then
            saved_actions.execute('held'):await()
            local ok, message = pcall(window.float)
            if not ok and string.find(tostring(message), 'window no longer exists', 1, true) then
                saved_actions.execute('retired identity'):await()
            end
        end
    end,
}"#;
    let mut dome = TestDome::new(config);
    dome.press("main", "x");
    dome.publish(dome.now());
    let release = dome.hold_execute();
    let handle = dome.open_hooked_focused(window("predecessor"));
    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Tiling));

    dome.close(handle);
    dome.publish(dome.now());
    dome.open_as(handle, window("successor"));
    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Tiling));
    release
        .send(Ok(std::process::Output {
            status: std::process::ExitStatus::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        }))
        .unwrap();

    let snapshot = dome.snapshot().to_string();
    assert!(
        snapshot.contains("execute \"retired identity\""),
        "{snapshot}"
    );
    assert_eq!(mode(&mut dome, handle), Some(DisplayMode::Tiling));
}

#[test]
fn detected_hook_last_mode_call_wins_unmanage_then_tile() {
    let config = r#"return { on_window_detected = function(window)
        window.unmanage()
        window.tile()
    end }"#;
    let mut dome = TestDome::new(config);
    let id = dome.open_hooked_focused(window("target"));

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&id].display_mode,
        Some(DisplayMode::Tiling),
        "tile() after unmanage() readmits the window"
    );
}

#[test]
fn repeated_mode_calls_apply_immediately_and_last_call_wins() {
    let mut dome = TestDome::new(&hook_config(
        "window.float(); window.fullscreen(); window.tile()",
    ));
    let id = dome.open_hooked_focused(window("target"));

    assert_eq!(
        dome.publish(dome.now()).state.windows[&id].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn bundled_macos_matchers_unmanage_and_configured_hook_overrides_each() {
    for bundle_id in [
        "com.apple.dock",
        "com.apple.controlcenter",
        "com.apple.notificationcenterui",
        "com.apple.loginwindow",
    ] {
        let mut metadata = macos_metadata(Some("AXWindow"), Some("AXStandardWindow"));
        metadata.bundle_id = Some(bundle_id.to_owned());
        if let WindowHookPlatformFields::Macos {
            bundle_id: hook_bundle_id,
            ..
        } = &mut metadata.platform
        {
            *hook_bundle_id = Some(bundle_id.to_owned());
        }

        let mut dome = TestDome::new("return {}");
        let handle = detect(
            &mut dome,
            bundle_id,
            metadata.clone(),
            false,
            None,
            None,
            None,
        );
        assert_mode(&mut dome, handle, None);

        let mut dome = TestDome::new(&hook_config("window.tile()"));
        let handle = detect(&mut dome, bundle_id, metadata, false, None, None, None);
        assert_mode(&mut dome, handle, Some(DisplayMode::Tiling));
    }
}

#[cfg(target_os = "windows")]
#[test]
fn bundled_windows_matchers_unmanage_and_configured_hook_overrides_each() {
    enum MatchField {
        Process,
        Title,
        Class,
    }
    let cases = [
        (MatchField::Process, "LockApp.exe"),
        (MatchField::Process, "SearchHost.exe"),
        (MatchField::Process, "StartMenuExperienceHost.exe"),
        (MatchField::Title, "NVIDIA GeForce Overlay"),
        (MatchField::Title, "NVIDIA GeForce Overlay DT"),
        (MatchField::Title, "Program Manager"),
        (MatchField::Title, "SysFader"),
        (MatchField::Title, "AMD:CCC-AEMCapturingWindow"),
        (MatchField::Title, "MSCTFIME UI"),
        (MatchField::Title, "OLEChannelWnd"),
        (MatchField::Class, "Shell_TrayWnd"),
        (MatchField::Class, "Shell_SecondaryTrayWnd"),
        (MatchField::Class, "Progman"),
        (MatchField::Class, "WorkerW"),
        (MatchField::Class, "TaskListThumbnailWnd"),
        (MatchField::Class, "MultitaskingViewFrame"),
        (MatchField::Class, "Xaml_WindowedPopupClass"),
        (MatchField::Class, "TaskManagerWindow"),
        (MatchField::Class, "Windows.UI.Core.CoreWindow"),
        (MatchField::Class, "MessageWindowClass+fixture"),
    ];
    for (field, value) in cases {
        let mut metadata = windows_metadata(0, 0, false);
        match field {
            MatchField::Process => metadata.process = Some(value.to_owned()),
            MatchField::Title => metadata.title = Some(value.to_owned()),
            MatchField::Class => metadata.class = Some(value.to_owned()),
        }
        let WindowHookPlatformFields::Windows { process, class, .. } = &mut metadata.platform
        else {
            unreachable!()
        };
        *process = metadata
            .process
            .clone()
            .unwrap_or_else(|| "ordinary.exe".to_owned());
        *class = metadata.class.clone();

        let mut dome = TestDome::new("return {}");
        let handle = detect(&mut dome, value, metadata.clone(), false, None, None, None);
        assert_mode(&mut dome, handle, None);

        let mut dome = TestDome::new(&hook_config("window.tile()"));
        let handle = detect(&mut dome, value, metadata, false, None, None, None);
        assert_mode(&mut dome, handle, Some(DisplayMode::Tiling));
    }

    let mut zebar = windows_metadata(0, 0, false);
    zebar.process = Some("zebar.exe".to_owned());
    zebar.title = Some("Zebar - fixture".to_owned());
    let WindowHookPlatformFields::Windows { process, .. } = &mut zebar.platform else {
        unreachable!()
    };
    *process = "zebar.exe".to_owned();
    let mut dome = TestDome::new("return {}");
    let handle = detect(&mut dome, "Zebar", zebar.clone(), false, None, None, None);
    assert_mode(&mut dome, handle, None);

    let mut dome = TestDome::new(&hook_config("window.tile()"));
    let handle = detect(&mut dome, "Zebar override", zebar, false, None, None, None);
    assert_mode(&mut dome, handle, Some(DisplayMode::Tiling));
}

#[test]
fn macos_detected_default_covers_role_root_settable_and_native_fullscreen_deltas() {
    let mut cases = vec![
        (
            "non-window role",
            macos_metadata(Some("AXGroup"), Some("AXStandardWindow")),
            Some(true),
            None,
        ),
        (
            "absent role",
            macos_metadata(None, Some("AXStandardWindow")),
            Some(true),
            None,
        ),
        (
            "non-standard subrole",
            macos_metadata(Some("AXWindow"), Some("AXDialog")),
            Some(true),
            None,
        ),
        (
            "absent subrole",
            macos_metadata(Some("AXWindow"), None),
            Some(true),
            None,
        ),
        (
            "non-root",
            macos_metadata(Some("AXWindow"), Some("AXStandardWindow")),
            Some(false),
            None,
        ),
        (
            "native fullscreen non-root",
            macos_metadata(Some("AXWindow"), Some("AXStandardWindow")),
            Some(false),
            Some(true),
        ),
    ];
    for (label, field, native_fullscreen) in [
        ("unsettable position", "position", None),
        ("unsettable size", "size", None),
        ("unsettable main", "main", None),
        ("native fullscreen unsettable size", "size", Some(true)),
        ("native fullscreen unsettable main", "main", Some(true)),
    ] {
        let mut metadata = macos_metadata(Some("AXWindow"), Some("AXStandardWindow"));
        let WindowHookPlatformFields::Macos {
            position_settable,
            size_settable,
            main_settable,
            ..
        } = &mut metadata.platform
        else {
            unreachable!()
        };
        match field {
            "position" => *position_settable = Some(false),
            "size" => *size_settable = Some(false),
            "main" => *main_settable = Some(false),
            _ => unreachable!(),
        }
        cases.push((label, metadata, Some(true), native_fullscreen));
    }

    for (label, metadata, is_root, native_fullscreen) in cases {
        let mut dome = TestDome::new("return {}");
        let handle = detect(
            &mut dome,
            label,
            metadata,
            native_fullscreen == Some(true),
            is_root,
            None,
            native_fullscreen,
        );
        assert_mode(&mut dome, handle, None);
    }

    let mut position_unknown = macos_metadata(Some("AXWindow"), Some("AXStandardWindow"));
    let WindowHookPlatformFields::Macos {
        position_settable, ..
    } = &mut position_unknown.platform
    else {
        unreachable!()
    };
    *position_settable = None;
    let mut dome = TestDome::new("return {}");
    let handle = detect(
        &mut dome,
        "unknown position",
        position_unknown,
        false,
        Some(true),
        None,
        None,
    );
    assert_mode(&mut dome, handle, Some(DisplayMode::Tiling));

    let mut native_fullscreen = macos_metadata(Some("AXWindow"), Some("AXStandardWindow"));
    let WindowHookPlatformFields::Macos {
        position_settable, ..
    } = &mut native_fullscreen.platform
    else {
        unreachable!()
    };
    *position_settable = Some(false);
    let mut dome = TestDome::new("return {}");
    let handle = detect(
        &mut dome,
        "native fullscreen",
        native_fullscreen,
        true,
        Some(true),
        None,
        Some(true),
    );
    assert_mode(&mut dome, handle, Some(DisplayMode::Fullscreen));
}

#[test]
fn configured_hook_overrides_each_macos_default_class() {
    let mut cases = vec![
        (
            "non-window role override",
            macos_metadata(Some("AXGroup"), Some("AXStandardWindow")),
            Some(true),
        ),
        (
            "absent role override",
            macos_metadata(None, Some("AXStandardWindow")),
            Some(true),
        ),
        (
            "non-standard subrole override",
            macos_metadata(Some("AXWindow"), Some("AXDialog")),
            Some(true),
        ),
        (
            "absent subrole override",
            macos_metadata(Some("AXWindow"), None),
            Some(true),
        ),
        (
            "non-root override",
            macos_metadata(Some("AXWindow"), Some("AXStandardWindow")),
            Some(false),
        ),
    ];
    for field in ["position", "size", "main"] {
        let mut metadata = macos_metadata(Some("AXWindow"), Some("AXStandardWindow"));
        let WindowHookPlatformFields::Macos {
            position_settable,
            size_settable,
            main_settable,
            ..
        } = &mut metadata.platform
        else {
            unreachable!()
        };
        match field {
            "position" => *position_settable = Some(false),
            "size" => *size_settable = Some(false),
            "main" => *main_settable = Some(false),
            _ => unreachable!(),
        }
        cases.push((field, metadata, Some(true)));
    }

    for (label, metadata, is_root) in cases {
        let mut dome = TestDome::new(&hook_config("window.tile()"));
        let handle = detect(&mut dome, label, metadata, false, is_root, None, None);
        assert_mode(&mut dome, handle, Some(DisplayMode::Tiling));
    }
}

#[test]
fn windows_detected_default_covers_every_platform_delta() {
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_DLGFRAME: u32 = 0x0040_0000;
    const WS_CAPTION: u32 = WS_BORDER | WS_DLGFRAME;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_APPWINDOW: u32 = 0x0004_0000;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

    let cases = [
        (
            "tool",
            windows_metadata(0, WS_EX_TOOLWINDOW, false),
            Some(true),
            None,
            false,
        ),
        (
            "owned",
            windows_metadata(0, 0, true),
            Some(true),
            None,
            false,
        ),
        (
            "popup",
            windows_metadata(WS_POPUP, 0, false),
            Some(true),
            None,
            false,
        ),
        (
            "border-only popup",
            windows_metadata(WS_POPUP | WS_BORDER, 0, false),
            Some(true),
            None,
            false,
        ),
        (
            "dialog-frame-only popup",
            windows_metadata(WS_POPUP | WS_DLGFRAME, 0, false),
            Some(true),
            None,
            false,
        ),
        (
            "no activate",
            windows_metadata(0, WS_EX_NOACTIVATE, false),
            Some(true),
            None,
            false,
        ),
        (
            "fullscreen no-activate popup",
            windows_metadata(WS_POPUP, WS_EX_NOACTIVATE, false),
            Some(true),
            None,
            true,
        ),
        (
            "transparent",
            windows_metadata(0, WS_EX_TRANSPARENT, false),
            Some(true),
            None,
            false,
        ),
        (
            "modal frame",
            windows_metadata(0, WS_EX_DLGMODALFRAME | WS_EX_APPWINDOW, false),
            Some(true),
            None,
            false,
        ),
        (
            "elevated",
            windows_metadata(0, 0, false),
            Some(true),
            Some(true),
            false,
        ),
        (
            "adopted",
            windows_metadata(0, 0, false),
            Some(false),
            None,
            false,
        ),
    ];
    for (label, metadata, is_root, elevated, is_fullscreen) in cases {
        let mut dome = TestDome::new("return {}");
        let handle = detect(
            &mut dome,
            label,
            metadata,
            is_fullscreen,
            is_root,
            elevated,
            None,
        );
        assert_mode(&mut dome, handle, None);
    }

    for (label, metadata, is_fullscreen) in [
        (
            "app-window tool",
            windows_metadata(0, WS_EX_TOOLWINDOW | WS_EX_APPWINDOW, false),
            false,
        ),
        (
            "app-window owned",
            windows_metadata(0, WS_EX_APPWINDOW, true),
            false,
        ),
        (
            "app-window popup",
            windows_metadata(WS_POPUP, WS_EX_APPWINDOW, false),
            false,
        ),
        (
            "captioned popup",
            windows_metadata(WS_POPUP | WS_CAPTION, 0, false),
            false,
        ),
        (
            "fullscreen popup",
            windows_metadata(WS_POPUP, 0, false),
            true,
        ),
        (
            "empty title",
            {
                let mut metadata = windows_metadata(0, 0, false);
                metadata.title = Some(String::new());
                metadata
            },
            false,
        ),
    ] {
        let mut dome = TestDome::new("return {}");
        let handle = detect(
            &mut dome,
            label,
            metadata,
            is_fullscreen,
            Some(true),
            None,
            None,
        );
        assert_mode(
            &mut dome,
            handle,
            Some(if is_fullscreen {
                DisplayMode::Fullscreen
            } else {
                DisplayMode::Tiling
            }),
        );
    }
}

#[test]
fn configured_hook_overrides_each_windows_default_class() {
    let cases = [
        windows_metadata(0, 0x0000_0080, false),
        windows_metadata(0, 0, true),
        windows_metadata(0x8000_0000, 0, false),
        windows_metadata(0, 0x0800_0000, false),
        windows_metadata(0, 0x0000_0020, false),
        windows_metadata(0, 0x0000_0001, false),
    ];
    for (index, metadata) in cases.into_iter().enumerate() {
        let mut dome = TestDome::new(&hook_config("window.float()"));
        let handle = detect(
            &mut dome,
            &format!("override {index}"),
            metadata,
            false,
            Some(true),
            None,
            None,
        );
        assert_mode(&mut dome, handle, Some(DisplayMode::Float));
    }

    for (label, is_root, elevated) in [
        ("adopted override", Some(false), None),
        ("elevated override", Some(true), Some(true)),
    ] {
        let mut dome = TestDome::new(&hook_config("window.float()"));
        let handle = detect(
            &mut dome,
            label,
            windows_metadata(0, 0, false),
            false,
            is_root,
            elevated,
            None,
        );
        assert_mode(&mut dome, handle, Some(DisplayMode::Float));
    }
}

#[test]
fn detected_default_distinguishes_saved_slot_fullscreen_and_tiling() {
    let layout = r#"return { primary = {
        dev = { layout = "partition_tree", float = { { title = "slotted" } } },
    } }"#;
    let config = r#"return { on_window_detected = function(window)
        if window.title == "slotted" and window.mode ~= "float" then window.unmanage() end
    end }"#;
    let mut dome = TestDome::with_layout(config, layout);
    let slotted = dome.open_hooked(window("slotted"));
    assert_mode(&mut dome, slotted, Some(DisplayMode::Float));

    let mut dome = TestDome::new("return {}");
    let fullscreen = detect(
        &mut dome,
        "fullscreen",
        macos_metadata(Some("AXWindow"), Some("AXStandardWindow")),
        true,
        Some(true),
        None,
        Some(true),
    );
    assert_mode(&mut dome, fullscreen, Some(DisplayMode::Fullscreen));
    let tiling = detect(
        &mut dome,
        "tiling",
        macos_metadata(Some("AXWindow"), Some("AXStandardWindow")),
        false,
        Some(true),
        None,
        None,
    );
    assert_mode(&mut dome, tiling, Some(DisplayMode::Tiling));
}

#[test]
fn detected_hook_user_overrides_detected_default_unmanage() {
    let mut dome = TestDome::new(&hook_config("window.tile()"));

    let id = dome.open_raw_hooked(
        "panel",
        Box::new(NonStandardRoleMetadata {
            title: Some("panel".to_owned()),
        }),
    );
    dome.focus(id);

    let published = dome.publish(dome.now());
    assert_eq!(
        published.state.windows[&id].display_mode,
        Some(DisplayMode::Tiling),
        "user tile() overrides detected default's unmanage for non-AXWindow"
    );
}
