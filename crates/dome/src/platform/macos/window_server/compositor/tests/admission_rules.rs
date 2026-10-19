use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dome_core::{DisplayMode, Dome, PlatformOperations, WindowHandle};
use futures::StreamExt;

use super::{
    AREA, INITIAL, NoKeymaps, PROCESS_ID, configured_core, native_window_server, observed_window,
    primary_monitor,
};
use crate::action::{Action, FocusTarget};
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dome::compositor::tests::CoreCompositor;
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::{SimulatedWindowServer, WindowNotification};
use crate::platform::overlay_scene::{NativeAppearanceUpdate, OverlayScene};

#[tokio::test(flavor = "current_thread")]
async fn acquired_native_metadata_requires_exact_ignore_rule_match() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            for mismatch in [None, Some("app"), Some("bundle"), Some("title")] {
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
                let (core, handle) = configured_core("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 }, ignore = {{ app = 'Editor', bundle_id = 'test.editor', title = 'Document 41' }} }", vec![primary_monitor()]).await;
                let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
                let mut observation = observed_window(id, INITIAL);
                match mismatch {
                    Some("app") => observation.metadata.app_name = Some("Editor Preview".into()),
                    Some("bundle") => observation.metadata.bundle_id = Some("test.editor.preview".into()),
                    Some("title") => observation.metadata.title = Some("Document 410".into()),
                    None => {}, _ => unreachable!(),
                }
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observation, Rc::new(windows.clone()));
                loop {
                    if matches!(coordination.presentations.recv().await.unwrap(), DesktopShellCommand::NativePresentation(NativeAppearanceUpdate::Registered { window, .. }) if window == id) { break; }
                }
                coordination.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "barrier".into(), monitor: None } });
                let state = loop {
                    let state = coordination.publications.next().await.unwrap().state;
                    if state.workspaces.iter().any(|workspace| workspace.id == state.focused_workspace && workspace.name == "barrier") { break state; }
                };
                assert_eq!(state.windows.contains_key(&id), mismatch.is_some());
                coordination.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "0".into(), monitor: None } });
                let expected = if mismatch.is_some() { AREA } else { INITIAL };
                while windows.frame(id) != expected { tokio::time::sleep(Duration::from_millis(5)).await; }
                assert!(server.contains_window(id));
                assert!(windows.exists(id));
                coordination.shutdown().await;
            }
        }).await.expect("native admission and exact rule matching");
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn applied_workspace_float_rules_route_exact_metadata_and_publish_highlighted_scene() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let first = WindowHandle::new(41);
            let second = WindowHandle::new(42);
            let windows = SimulatedWindowServer::new(&[(first, INITIAL), (second, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let layout = Rc::new(RefCell::new(None::<String>));
            let files = layout.clone();
            let monitor = primary_monitor();
            let (core, handle) = Dome::new("rules-config.lua".into(), "rules-layout.lua".into(), vec![monitor.clone()], monitor.handle, PlatformOperations {
                read_file: Box::new(move |path| {
                    let result = if path == "rules-config.lua" { Ok("return { border_size = 0, minimum_width = 1, minimum_height = 1, partition_tree = { automatic_tiling = true, tab_bar_height = 1 } }".into()) }
                    else { files.borrow().clone().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into()) };
                    Box::pin(async move { result })
                }),
                save_layout: Box::new(|_, _| panic!("unexpected save")), execute: Box::new(|_, _| panic!("unexpected execute")), launch_completion: Box::new(|_, _| panic!("unexpected launch")),
                set_log_level: Box::new(|_| {}), sync_login_item: Box::new(|_| {}), exit: Box::new(|| panic!("unexpected exit")),
            }, Box::new(NoKeymaps)).await.unwrap();
            let mut coordination = CoreCompositor::start(core, handle, server.clone(), notifications, 1);
            *layout.borrow_mut() = Some("return { Primary = { archive = { layout = 'partition_tree', float = {{ app = 'Editor', bundle_id = 'test.editor', title = 'Document 41' }} } } }".into());
            coordination.core_handle.apply_layout().await.unwrap();
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(first, INITIAL), Rc::new(windows.clone()));
            loop {
                let state = coordination.publications.next().await.unwrap().state;
                if state.windows.contains_key(&first) {
                    assert_eq!(state.windows[&first].display_mode, DisplayMode::Float);
                    assert!(state.workspaces.iter().any(|workspace| workspace.name == "archive" && workspace.members.contains(&first)));
                    break;
                }
            }
            coordination.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "0".into(), monitor: None } });
            loop {
                let state = coordination.publications.next().await.unwrap().state;
                if state.workspaces.iter().any(|workspace| workspace.id == state.focused_workspace && workspace.name == "0") { break; }
            }
            server.acquire_window(observed_window(second, INITIAL), Rc::new(windows.clone()));
            while windows.frame(second) != AREA || windows.frame(first).x().value() != 1199 { tokio::time::sleep(Duration::from_millis(5)).await; }
            coordination.core_handle.handle_action(Action::Focus { target: FocusTarget::Workspace { name: "archive".into(), monitor: None } });
            tokio::time::timeout(Duration::from_secs(2), async {
                while windows.frame(second).x().value() != 1199 { tokio::time::sleep(Duration::from_millis(5)).await; }
            }).await.unwrap_or_else(|_| panic!("archive restoration timed out: first={:?}, second={:?}", windows.frame(first), windows.frame(second)));
            tokio::time::sleep(Duration::from_millis(510)).await;
            server.state.borrow().notifications.send(WindowNotification::Focus { id: first, minimized: false, trace: dome_core::core_handle::FocusTrace::new("workspace_rule", None) }).unwrap();
            let mut scene = OverlayScene::new();
            let started = Instant::now();
            loop {
                tokio::select! {
                    update = coordination.publications.next() => scene.replace_logical_state(update.unwrap().state),
                    command = coordination.presentations.recv() => {
                        if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
                    },
                    () = tokio::time::sleep(Duration::from_millis(5)) => {},
                }
                assert!(started.elapsed() < Duration::from_secs(2), "float highlight timed out: frames={:?}, appearances={:?}, workspaces={:?}, selected={:?}", [windows.frame(first), windows.frame(second)], [scene.native_appearance(&first), scene.native_appearance(&second)], scene.logical().map(|state| state.workspaces.iter().map(|workspace| (&workspace.name, &workspace.layout)).collect::<Vec<_>>()), scene.logical().and_then(|state| state.selected_window));
                let Some(state) = scene.logical() else { continue };
                if overlay_placements(state, &scene).borders.iter().any(|window| window.id == first && window.is_highlighted)
                    && windows.frame(first).x().value() < 1199 && windows.frame(second).x().value() == 1199 { break; }
            }
            assert!(!windows.minimized(first));
            assert!(!windows.minimized(second));
            coordination.shutdown().await;
        }).await.expect("workspace float rule publication and native scene");
    }).await;
}
