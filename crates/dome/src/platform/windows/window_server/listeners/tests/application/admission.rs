use super::*;
use crate::platform::windows::window_server::handle::OFFSCREEN_POS;
use windows::Win32::UI::WindowsAndMessaging::{
    WS_CHILD, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn admit_with_ineligible_state_leaves_geometry_and_managed_queries_unchanged() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        for condition in 0..14 {
            let id = application.windows.spawn(INITIAL);
            let (mut window, mut original) = observation(id, "candidate", INITIAL);
            match condition {
                0 => window.state.visible = false,
                1 => window.state.minimized = true,
                2 => window.state.cloaked = true,
                3 => window.state.is_root = false,
                4 => window.state.style = WS_CHILD.0,
                5 => window.state.extended_style = WS_EX_TOOLWINDOW.0,
                6 => window.state.extended_style = WS_EX_NOACTIVATE.0,
                7 => window.state.extended_style = WS_EX_TRANSPARENT.0,
                8 => window.state.extended_style = WS_EX_DLGMODALFRAME.0,
                9 => original = PixelRect::new(90, 70, 0, 240),
                10 => original = PixelRect::new(90, 70, 300, 0),
                11 => window.state.style = WS_POPUP.0,
                12 => window.metadata.title = Some("OleMainThreadWndName".to_owned()),
                13 => window.metadata.title = Some("Program Manager".to_owned()),
                _ => unreachable!(),
            }
            application.windows.external_move(id, original);
            let inputs = application.admit((window, original)).await;
            assert!(
                !application
                    .scene
                    .logical()
                    .unwrap()
                    .windows
                    .contains_key(&id),
                "condition {condition}"
            );
            assert!(
                !inputs.overlays.retained_borders.contains(&id),
                "condition {condition}"
            );
            assert_eq!(
                application.windows.frame(id),
                original,
                "condition {condition}"
            );
        }
        for style in [0, WS_POPUP.0 | WS_THICKFRAME.0] {
            let id = application.windows.spawn(INITIAL);
            let (mut window, rect) = observation(id, "application", INITIAL);
            window.state.extended_style = WS_EX_APPWINDOW.0;
            window.state.style = style;
            application.admit((window, rect)).await;
            application.wait_for_admission(id).await;
            assert!(
                application
                    .scene
                    .logical()
                    .unwrap()
                    .windows
                    .contains_key(&id)
            );
            assert_eq!(
                application.windows.frame(id),
                tiling_frame(&application, id)
            );
            assert_ne!(application.windows.frame(id), INITIAL);
        }
        let popup = application.windows.spawn(AREA);
        let (mut window, rect) = observation(popup, "full work area popup", AREA);
        window.state.style = WS_POPUP.0;
        application.admit((window, rect)).await;
        let inputs = application.wait_for_admission(popup).await;
        assert!(inputs.overlays.borders.is_empty());
        assert!(inputs.taskbar[&popup]);
        assert_eq!(application.windows.frame(popup), AREA);
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn admit_with_windows_metadata_near_misses_keeps_only_exact_ignore_match_unmanaged() {
    bounded(async {
        let mut application = ApplicationFixture::new(
            "return { border_size = 0, ignore = {{ process = 'editor.exe', class = 'EditorWindow', aumid = 'Example.Editor!Main', app = 'Editor', title = 'document' }} }",
            "return {}",
        ).await;
        let metadata = WindowMetadata {
            title: Some("document".to_owned()),
            process: "editor.exe".to_owned(),
            process_path: None,
            class: Some("EditorWindow".to_owned()),
            aumid: Some("Example.Editor!Main".to_owned()),
            app_name: Some("Editor".to_owned()),
        };
        let mut ignored = None;
        for difference in 0..6 {
            let id = application.windows.spawn(INITIAL);
            let (mut window, rect) = observation(id, "document", INITIAL);
            window.metadata = metadata.clone();
            match difference {
                0 => {},
                1 => window.metadata.process = "other.exe".to_owned(),
                2 => window.metadata.class = None,
                3 => window.metadata.aumid = Some("Example.Editor!Other".to_owned()),
                4 => window.metadata.app_name = None,
                5 => window.metadata.title = Some("another document".to_owned()),
                _ => unreachable!(),
            }
            application.admit((window, rect)).await;
            if difference == 0 {
                ignored = Some(id);
            } else {
                let inputs = application.wait_for_admission(id).await;
                assert!(inputs.overlays.retained_borders.contains(&id), "metadata difference {difference}");
                assert_eq!(application.windows.frame(id), tiling_frame(&application, id));
                assert_ne!(application.windows.frame(id), INITIAL);
                let ignored = ignored.expect("exact match precedes near misses in notification order");
                assert!(!inputs.overlays.retained_borders.contains(&ignored));
                assert!(!application.scene.logical().unwrap().windows.contains_key(&ignored));
                assert_eq!(application.windows.frame(ignored), INITIAL);
            }
        }
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn admit_with_preferred_metadata_slot_selects_workspace_and_near_miss_stays_current() {
    bounded(async {
        let mut application = ApplicationFixture::new(
            "return { border_size = 0 }",
            "return { primary = { work = { layout = 'partition_tree', tree = { process = 'editor.exe', class = 'EditorWindow', aumid = 'Example.Editor!Main' } } } }",
        ).await;
        let metadata = WindowMetadata {
            title: Some("document".to_owned()),
            process: "editor.exe".to_owned(),
            process_path: None,
            class: Some("EditorWindow".to_owned()),
            aumid: Some("Example.Editor!Main".to_owned()),
            app_name: Some("Editor".to_owned()),
        };
        application.workspace("home").await;
        let near = application.windows.spawn(INITIAL);
        let (mut window, rect) = observation(near, "document", INITIAL);
        window.metadata = metadata.clone();
        window.metadata.aumid = None;
        application.admit((window, rect)).await;
        application.wait_for_admission(near).await;
        assert!(crate::platform::windows::dome::layout::workspaces_from_published(application.scene.logical().unwrap()).iter().any(|workspace| workspace.name == "home" && workspace.is_focused));
        let matched = application.windows.spawn(INITIAL);
        let (mut window, rect) = observation(matched, "document", INITIAL);
        window.metadata = metadata.clone();
        application.admit((window, rect)).await;
        application.wait_for_admission(matched).await;
        application.wait_for("preferred workspace hides near match", |application, _| {
            application.windows.frame(near).x() == OFFSCREEN_POS
        }).await;
        assert!(crate::platform::windows::dome::layout::workspaces_from_published(application.scene.logical().unwrap()).iter().any(|workspace| workspace.name == "work" && workspace.is_focused));
        assert_eq!(application.windows.frame(near).x(), OFFSCREEN_POS);
        assert_eq!(application.windows.frame(matched), AREA);
        application.workspace("home").await;
        application.wait_for("home restores near match and hides preferred match", |application, _| {
            application.windows.frame(near) == AREA
                && application.windows.frame(matched).x() == OFFSCREEN_POS
        }).await;
        assert_eq!(application.windows.frame(near), AREA);
        assert_eq!(application.windows.frame(matched).x(), OFFSCREEN_POS);
    }).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn removal_allows_native_handle_readmission_with_replacement_metadata() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        let split = application.windows.frame(second);
        let native = first;
        application.windows.close(first).unwrap();
        let pending_removal = application.tick().await;
        assert!(pending_removal.overlays.retained_borders.contains(&first));
        assert_eq!(application.windows.frame(second), split);
        application
            .notify(WindowNotification::WindowRemoved(first))
            .await;
        application.wait_for_removal(first).await;
        let removed = application.wait_for_frame(second, AREA).await;
        assert!(!removed.overlays.retained_borders.contains(&first));
        assert_ne!(application.windows.frame(second), split);
        assert_eq!(application.windows.frame(second), AREA);

        assert!(!application.windows.exists(first));
        let replacement = application.windows.spawn_native(native, INITIAL);
        assert_eq!(replacement, first);
        application
            .admit(observation(replacement, "replacement", INITIAL))
            .await;
        let readmitted = application.wait_for_admission(replacement).await;
        application
            .wait_for("readmission splits surviving window", |application, _| {
                application.windows.frame(second) != AREA
            })
            .await;
        assert!(readmitted.overlays.retained_borders.contains(&replacement));
        assert_ne!(application.windows.frame(replacement), INITIAL);
        assert_ne!(application.windows.frame(second), AREA);

        application.minimize(replacement).await;
        let entries = application
            .scene
            .logical()
            .unwrap()
            .windows
            .iter()
            .filter(|(_, window)| window.minimized)
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        assert_eq!(*entries[0].0, replacement);
        assert_eq!(
            entries[0].1.metadata.title().unwrap_or_default(),
            "replacement"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn title_notifications_preserve_absent_read_and_publish_empty_or_changed_metadata() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.windows.spawn(INITIAL);
        let (mut window, rect) = observation(id, "original", INITIAL);
        window.metadata.app_name = Some("Editor".to_owned());
        window.metadata.process_path = Some(r"C:\Apps\editor.exe".to_owned());
        application.admit((window, rect)).await;
        application.wait_for_admission(id).await;
        application.minimize(id).await;
        for (title, expected) in [
            (None, "original"),
            (Some(""), ""),
            (Some("renamed"), "renamed"),
        ] {
            application
                .notify(WindowNotification::TitleChanged {
                    window_id: id,
                    title: title.map(str::to_owned),
                })
                .await;
            application
                .wait_for("minimized title publication", |application, _| {
                    application.scene.logical().is_some_and(|logical| {
                        logical
                            .windows
                            .get(&id)
                            .is_some_and(|window| window.metadata.title() == Some(expected))
                    })
                })
                .await;
            let entries = application
                .scene
                .logical()
                .unwrap()
                .windows
                .iter()
                .filter(|(_, window)| window.minimized)
                .collect::<Vec<_>>();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].1.metadata.title().unwrap_or_default(), expected);
            assert_eq!(entries[0].1.metadata.app_name().as_deref(), Some("Editor"));
            assert_eq!(
                entries[0].1.metadata.executable_path().as_deref(),
                Some(r"C:\Apps\editor.exe")
            );
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn retirement_removes_taskbar_entry_and_retires_registry_core_and_presentation() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("retiring").await;
        assert!(application.window_server.contains_window(id));
        assert!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&id)
        );
        application.windows.take_submissions();

        application
            .notify(WindowNotification::WindowRemoved(id))
            .await;
        let removed = application.wait_for_removal(id).await;

        let submissions = application.windows.take_submissions();
        assert!(
            submissions
                .iter()
                .any(|(w, op)| *w == Some(id) && *op == "remove_tab"),
            "remove_tab must be called during retirement: {submissions:?}"
        );
        assert!(
            !application.window_server.contains_window(id),
            "forget_window must release the handle from the registry"
        );
        assert!(
            !application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&id),
            "Core must have processed WindowRemoved"
        );
        assert!(
            !removed.overlays.retained_borders.contains(&id),
            "presentation must retire the window border"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn retirement_of_destroyed_window_still_cleans_up_compositor_records() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("destroyed").await;
        assert!(
            application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&id)
        );
        application.windows.close(id).unwrap();
        application.windows.take_submissions();

        application
            .notify(WindowNotification::WindowRemoved(id))
            .await;
        let removed = application.wait_for_removal(id).await;

        assert!(
            !application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&id),
            "Core must receive Removed after native destruction"
        );
        assert!(
            !removed.overlays.retained_borders.contains(&id),
            "presentation must retire after native destruction"
        );
    })
    .await;
}
