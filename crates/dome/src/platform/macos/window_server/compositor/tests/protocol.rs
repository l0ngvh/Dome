use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dome_core::{CoreHandle, Dome, DomeUpdate, Logical, WindowHandle, WorkspaceEntry};
use dome_ipc::action::{IpcMessage, Query};
use dome_ipc::response::Response;
use futures::{StreamExt, stream::BoxStream};
use interprocess::local_socket::{Name, tokio::Stream, traits::tokio::Stream as _};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{
    AREA, INITIAL, NoKeymaps, PROCESS_ID, native_window_server, observed_window, primary_monitor,
};
use crate::action::{Action, FocusTarget, ToggleTarget};
use crate::config::LogLevel;
use crate::logging::Logger;
use crate::platform::macos::EventSender;
use crate::platform::macos::appkit::{DesktopShellCommand, SimulatedNativeServices};
use crate::platform::macos::dispatcher::Dispatcher;
use crate::platform::macos::dome::{compositor::tests::CoreCompositor, platform_operations};
use crate::platform::macos::overlays::scene::overlay_placements;
use crate::platform::macos::window_server::SimulatedWindowServer;
use crate::platform::overlay_scene::OverlayScene;
use crate::platform::startup::{BackgroundCommand, OwnerStop};

const LIMIT: Duration = Duration::from_secs(10);

struct NoLogReload;
impl Logger for NoLogReload {
    fn set_level(&self, _: LogLevel) {}
}

async fn protocol_core(
    directory: &tempfile::TempDir,
    source: &str,
) -> (
    Dome<Logical>,
    CoreHandle<Logical>,
    tokio::sync::mpsc::UnboundedReceiver<BackgroundCommand>,
) {
    let path = directory.path().join("config.lua");
    let layout = directory.path().join("layout.lua");
    let directory_literal = serde_json::to_string(directory.path().to_str().unwrap()).unwrap();
    std::fs::write(&path, format!(
        "local test_directory = {directory_literal}\nlocal config = (function() {source} end)()\nconfig.border_size = 0\nconfig.minimum_width = 1\nconfig.minimum_height = 1\nconfig.partition_tree = {{ automatic_tiling = true, tab_bar_height = 1 }}\nreturn config"
    )).unwrap();
    let (commands, receiver) = EventSender::channel();
    let mut operations = platform_operations(
        Arc::new(Dispatcher::new()),
        commands,
        Rc::new(NoLogReload),
        None,
    );
    operations.sync_login_item = Box::new(|_| {});
    let (core, handle) = Dome::new(
        path.to_str().unwrap().into(),
        layout.to_str().unwrap().into(),
        vec![primary_monitor()],
        primary_monitor().handle,
        operations,
        Box::new(NoKeymaps),
    )
    .await
    .unwrap();
    (core, handle, receiver)
}

async fn exchange(name: &Name<'_>, bytes: &[u8]) -> Vec<u8> {
    let mut stream = Stream::connect(name.clone()).await.unwrap();
    stream.write_all(bytes).await.unwrap();
    let mut received = Vec::new();
    stream.read_to_end(&mut received).await.unwrap();
    received
}

async fn message(name: &Name<'_>, message: IpcMessage) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(&message).unwrap();
    bytes.push(b'\n');
    exchange(name, &bytes).await
}

async fn query(name: &Name<'_>, query: Query) -> serde_json::Value {
    let bytes = message(name, IpcMessage::Query { query }).await;
    assert_eq!(bytes.last(), Some(&b'\n'));
    serde_json::from_slice::<Response>(&bytes)
        .unwrap()
        .into_data()
}

fn start_ipc(
    updates: BoxStream<'static, DomeUpdate<Logical>>,
    handle: CoreHandle<Logical>,
) -> (
    Name<'static>,
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
) {
    let (listener, name) = crate::ipc::tests::listener();
    let (stop, requested) = tokio::sync::watch::channel(false);
    let serving = tokio::spawn(crate::ipc::run_ipc(
        listener,
        updates,
        handle,
        OwnerStop { requested },
    ));
    (name, stop, serving)
}

fn workspace(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.into(),
            monitor: None,
        },
    }
}

#[tokio::test(flavor = "current_thread")]
async fn incomplete_and_invalid_clients_leave_queries_and_window_actions_usable() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(LIMIT, async {
                let directory = tempfile::tempdir().unwrap();
                let (mut core, handle, _commands) = protocol_core(&directory, "return {}").await;
                let updates = core.subscribe().boxed();
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
                let (server, notifications) =
                    native_window_server(&windows, SimulatedNativeServices::new());
                let mut coordination =
                    CoreCompositor::start(core, handle.clone(), server.clone(), notifications, 1);
                server.state.borrow_mut().apps.insert(PROCESS_ID, true);
                server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
                loop {
                    let update = coordination.publications.next().await.unwrap();
                    if update.state.windows.contains_key(&id) {
                        break;
                    }
                }
                handle.window_focused(id, false);
                handle
                    .handle_action_with_completion(workspace("0"))
                    .await
                    .unwrap();
                while windows.frame(id) != AREA {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let (name, ipc_stop, serving) = start_ipc(updates, handle.clone());
                let before = loop {
                    let state = query(&name, Query::Workspaces).await;
                    if !state.as_array().unwrap().is_empty() {
                        break state;
                    }
                    tokio::task::yield_now().await;
                };
                let mut incomplete = Stream::connect(name.clone()).await.unwrap();
                incomplete.write_all(b"{\"type\":").await.unwrap();
                assert_eq!(query(&name, Query::Workspaces).await, before);
                for invalid in [
                    b"not-json\n".to_vec(),
                    b" \n".to_vec(),
                    vec![0xff, b'\n'],
                    vec![b'x'; 64 * 1024 + 1],
                ] {
                    assert!(exchange(&name, &invalid).await.is_empty());
                    assert_eq!(query(&name, Query::Workspaces).await, before);
                    assert!(windows.exists(id));
                }
                assert!(
                    message(
                        &name,
                        IpcMessage::Action {
                            action: workspace("ipc")
                        }
                    )
                    .await
                    .is_empty()
                );
                loop {
                    let state = query(&name, Query::Workspaces).await;
                    if state
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|row| row["name"] == "ipc" && row["is_focused"] == true)
                        && windows.frame(id).x().value() == AREA.right().value() - 1
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                assert!(
                    message(
                        &name,
                        IpcMessage::Action {
                            action: workspace("0")
                        }
                    )
                    .await
                    .is_empty()
                );
                while windows.frame(id) != AREA {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                windows.take_submissions();
                windows.accept_commands(id, false);
                assert!(
                    message(
                        &name,
                        IpcMessage::Action {
                            action: Action::Close
                        }
                    )
                    .await
                    .is_empty()
                );
                loop {
                    if windows
                        .take_submissions()
                        .iter()
                        .any(|&(window, operation)| window == id && operation == "close")
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                assert!(windows.exists(id));
                windows.accept_commands(id, true);
                assert!(
                    message(
                        &name,
                        IpcMessage::Action {
                            action: Action::Close
                        }
                    )
                    .await
                    .is_empty()
                );
                while windows.exists(id) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                handle
                    .handle_action_with_completion(workspace("after-close"))
                    .await
                    .unwrap();
                loop {
                    let update = coordination.publications.next().await.unwrap();
                    if update.state.workspaces.iter().any(|workspace| {
                        workspace.id == update.state.focused_workspace
                            && workspace.name == "after-close"
                    }) {
                        assert!(update.state.windows.contains_key(&id));
                        break;
                    }
                }
                drop(incomplete);
                coordination.shutdown().await;
                ipc_stop.send_replace(true);
                serving.await.unwrap();
            })
            .await
            .expect("IPC resilience and window actions timed out");
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn ipc_save_change_apply_round_trip_restores_geometry_from_real_layout_file() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(LIMIT, async {
            let directory = tempfile::tempdir().unwrap();
            let (mut core, handle, _commands) = protocol_core(&directory, "return { layout = 'master', master = { master_ratio = 0.6 } }").await;
            let updates = core.subscribe().boxed();
            let ids = [WindowHandle::new(41), WindowHandle::new(42)];
            let windows = SimulatedWindowServer::new(&ids.map(|id| (id, INITIAL)));
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let mut coordination = CoreCompositor::start(core, handle.clone(), server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            for id in ids { server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone())); }
            let mut state = coordination.publications.next().await.unwrap().state;
            loop {
                let placed = ids.iter().all(|id| state.workspaces.iter().flat_map(|workspace| &workspace.layout).any(|(window, entry)| window == id && matches!(entry, WorkspaceEntry::Tiling { rectangle, .. } if windows.frame(*id) == *rectangle)));
                if placed { break; }
                tokio::select! {
                    update = coordination.publications.next() => state = update.unwrap().state,
                    _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
            }
            handle.window_focused(ids[0], false);
            handle.handle_action_with_completion(workspace("0")).await.unwrap();
            let saved = ids.map(|id| windows.frame(id));
            let (name, ipc_stop, serving) = start_ipc(updates, handle);
            assert!(message(&name, IpcMessage::SaveLayout).await.is_empty());
            let path = directory.path().join("layout.lua");
            let source = std::fs::read_to_string(&path).unwrap();
            assert!(!source.is_empty());
            assert!(message(&name, IpcMessage::Action { action: Action::Grow }).await.is_empty());
            while ids.map(|id| windows.frame(id)) == saved { tokio::time::sleep(Duration::from_millis(5)).await; }
            assert!(message(&name, IpcMessage::ApplyLayout).await.is_empty());
            while ids.map(|id| windows.frame(id)) != saved { tokio::time::sleep(Duration::from_millis(5)).await; }
            assert_eq!(std::fs::read_to_string(path).unwrap(), source);
            coordination.shutdown().await;
            ipc_stop.send_replace(true);
            serving.await.unwrap();
        }).await.expect("IPC layout persistence round trip timed out");
    }).await;
}

#[tokio::test(flavor = "current_thread")]
async fn lua_execute_invalid_command_is_catchable_and_later_valid_action_continues() {
    tokio::task::LocalSet::new().run_until(async {
        tokio::time::timeout(LIMIT, async {
            let directory = tempfile::tempdir().unwrap();
            let (core, handle, _commands) = protocol_core(&directory, r#"return { keymaps = { main = { x = function(actions)
                local ok, failure = pcall(function() actions.execute(string.char(0)):await() end)
                assert(not ok and string.find(tostring(failure), 'CString command'))
                local output = actions.execute("printf 'continued'"):await()
                assert(output.stdout == 'continued' and output.status.code == 0)
                actions.toggle_float()
                actions.execute('touch ' .. string.format('%q', test_directory .. '/continued')):await()
            end } } }"#).await;
            let id = WindowHandle::new(41);
            let windows = SimulatedWindowServer::new(&[(id, INITIAL)]);
            let (server, notifications) = native_window_server(&windows, SimulatedNativeServices::new());
            let mut coordination = CoreCompositor::start(core, handle.clone(), server.clone(), notifications, 1);
            server.state.borrow_mut().apps.insert(PROCESS_ID, true);
            server.acquire_window(observed_window(id, INITIAL), Rc::new(windows.clone()));
            let mut scene = OverlayScene::new();
            loop {
                let update = coordination.publications.next().await.unwrap();
                let admitted = update.state.windows.contains_key(&id);
                scene.replace_logical_state(update.state);
                if admitted { break; }
            }
            handle.window_focused(id, false);
            handle.handle_action_with_completion(workspace("0")).await.unwrap();
            while windows.frame(id) != AREA { tokio::time::sleep(Duration::from_millis(5)).await; }
            handle.run_binding("main".into(), "x".parse().unwrap());
            while !directory.path().join("continued").exists() { tokio::time::sleep(Duration::from_millis(5)).await; }
            loop {
                let state = scene.logical().unwrap();
                let floated = state.workspaces.iter().any(|workspace| workspace.fullscreen.is_none()
                    && workspace.layout.iter().any(|(window, entry)| *window == id && matches!(entry, WorkspaceEntry::Float { .. }))
                    && !workspace.layout.iter().any(|(window, entry)| *window == id && matches!(entry, WorkspaceEntry::Tiling { .. })));
                let borders = overlay_placements(state, &scene).borders;
                if floated && borders.len() == 1 && borders.iter().any(|window| window.id == id) { break; }
                tokio::select! {
                    update = coordination.publications.next() => scene.replace_logical_state(update.unwrap().state),
                    command = coordination.presentations.recv() => {
                        if let DesktopShellCommand::NativePresentation(update) = command.unwrap() { scene.update_native_appearance(update); }
                    }
                }
            }
            handle.handle_action_with_completion(Action::Toggle { target: ToggleTarget::Float }).await.unwrap();
            handle.handle_action_with_completion(workspace("after-command")).await.unwrap();
            while windows.frame(id).x().value() != AREA.right().value() - 1 { tokio::time::sleep(Duration::from_millis(5)).await; }
            coordination.shutdown().await;
        }).await.expect("catchable Lua command failure and subsequent window action timed out");
    }).await;
}
