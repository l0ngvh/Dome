use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use interprocess::local_socket::{ListenerOptions, tokio::Listener, traits::tokio::Listener as _};

use dome_core::UnitKind;
use dome_core::publication::PublishedState;
use dome_ipc::DomeClient;
use dome_ipc::action::{
    IpcMessage, MinimizedWindow, MonitorDetails, MonitorFrame, Query, WorkspaceInfo, WorkspaceState,
};
use dome_ipc::response::Response;
use dome_ipc::socket::socket_name;

use crate::platform::startup::stop_requested;

const RPC_MAX_REQUEST_BYTES: usize = 64 * 1024;

pub(crate) async fn run_ipc<U: UnitKind>(
    listener: Listener,
    core_handle: dome_core::CoreHandle<U>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let mut connections = tokio::task::JoinSet::new();
    let mut accepting = true;
    loop {
        tokio::select! {
            biased;
            () = stop_requested(&mut stop) => break,
            accepted = listener.accept(), if accepting => {
                match accepted {
                    Ok(stream) => {
                        let conn_core_handle = core_handle.clone();
                        connections.spawn(async move {
                            if let Err(error) = handle_connection(stream, conn_core_handle).await {
                                if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                                    matches!(error.kind(), std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted)
                                }) {
                                    tracing::debug!(%error, "IPC response not delivered");
                                } else {
                                    tracing::warn!(%error, "IPC response failed");
                                }
                            }
                        });
                    }
                    Err(error) => {
                        tracing::error!(%error, "IPC listener failed");
                        accepting = false;
                    }
                }
            }
            Some(result) = connections.join_next() => {
                if let Err(error) = result
                    && !error.is_cancelled()
                {
                    tracing::warn!(%error, "IPC connection task failed");
                }
            }
        }
    }
    connections.abort_all();
    while let Some(result) = connections.join_next().await {
        if let Err(error) = result
            && !error.is_cancelled()
        {
            tracing::warn!(%error, "IPC connection task failed during shutdown");
        }
    }
    tracing::info!("IPC server stopped");
}

pub(crate) fn bind_server() -> anyhow::Result<Listener> {
    #[cfg(unix)]
    prepare_socket_directory(dome_ipc::socket::socket_path().parent().unwrap())?;
    let name = socket_name();
    let listener = match ListenerOptions::new().name(name.clone()).create_tokio() {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if DomeClient.ping() {
                anyhow::bail!("dome is already running");
            }
            #[cfg(unix)]
            std::fs::remove_file(dome_ipc::socket::socket_path())?;
            ListenerOptions::new().name(name).create_tokio()?
        }
        Err(e) => return Err(e.into()),
    };
    tracing::info!("IPC server listening");
    Ok(listener)
}

async fn handle_connection<U: UnitKind, S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    core_handle: dome_core::CoreHandle<U>,
) -> anyhow::Result<()> {
    let Some(message) = read_request(&mut stream).await else {
        return Ok(());
    };
    match message {
        IpcMessage::Query { query } => {
            let state = core_handle.published_state().await?;
            let value = IpcState::from_published(&state).query(query);
            write_response(&mut stream, Response::ok(value)).await?;
        }
        IpcMessage::Action { action } => core_handle.handle_action(action),
    }
    Ok(())
}

#[derive(Default)]
struct IpcState {
    workspaces: Vec<WorkspaceInfo>,
    monitors: Vec<MonitorDetails>,
    minimized_windows: Vec<MinimizedWindow>,
}

impl IpcState {
    fn from_published<U: UnitKind>(state: &PublishedState<U>) -> Self {
        let workspaces = state
            .workspaces
            .iter()
            .map(|workspace| {
                let (monitor_name, cg_display_id, gdi_device, workspace_state) =
                    match &workspace.attachment {
                        dome_core::Attachment::Attached => {
                            let monitor = state
                                .monitors
                                .iter()
                                .find(|monitor| monitor.handle == workspace.monitor)
                                .expect("workspace monitor exists in publication");
                            (
                                monitor.unique_name.clone(),
                                monitor.cg_display_id,
                                monitor.gdi_device.clone(),
                                WorkspaceState::Attached,
                            )
                        }
                        dome_core::Attachment::Parked { origin } => {
                            (origin.clone(), None, None, WorkspaceState::Parked)
                        }
                    };
                WorkspaceInfo {
                    name: workspace.name.clone(),
                    monitor: monitor_name,
                    cg_display_id,
                    gdi_device,
                    state: workspace_state,
                    is_focused: workspace.id == state.focused_workspace,
                    is_visible: state
                        .monitors
                        .iter()
                        .any(|monitor| monitor.active_workspace == workspace.id),
                }
            })
            .collect();
        let mut monitors: Vec<&dome_core::PublishedMonitor<U>> = state.monitors.iter().collect();
        monitors.sort_by_key(|monitor| {
            (
                monitor.system_work_area.x().value(),
                monitor.system_work_area.y().value(),
            )
        });
        let monitors = monitors
            .into_iter()
            .map(|monitor| MonitorDetails {
                device_name: monitor.device_name.clone(),
                unique_name: monitor.unique_name.clone(),
                cg_display_id: monitor.cg_display_id,
                gdi_device: monitor.gdi_device.clone(),
                work_area: MonitorFrame {
                    x: monitor.work_area.x().value(),
                    y: monitor.work_area.y().value(),
                    width: monitor
                        .work_area
                        .width()
                        .value()
                        .try_into()
                        .expect("monitor width out of range"),
                    height: monitor
                        .work_area
                        .height()
                        .value()
                        .try_into()
                        .expect("monitor height out of range"),
                },
            })
            .collect();
        let minimized_windows = state
            .windows
            .iter()
            .filter(|(_, window)| window.minimized)
            .map(|(&handle, window)| MinimizedWindow {
                id: handle,
                title: window
                    .metadata
                    .title()
                    .map(str::to_owned)
                    .unwrap_or_default(),
                app_name: window.metadata.app_name(),
                bundle_id: window.metadata.bundle_id(),
                executable_path: window.metadata.executable_path(),
            })
            .collect();
        Self {
            workspaces,
            monitors,
            minimized_windows,
        }
    }

    fn query(&self, query: Query) -> serde_json::Value {
        match query {
            Query::Workspaces => serde_json::to_value(&self.workspaces),
            Query::Monitors => serde_json::to_value(&self.monitors),
            Query::MinimizedWindows => serde_json::to_value(&self.minimized_windows),
        }
        .expect("query values are infallibly serializable")
    }
}

async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> Option<IpcMessage> {
    let line = match read_request_line(stream).await {
        Ok(line) => line,
        Err(error) => {
            if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                )
            }) {
                tracing::debug!(%error, "IPC request abandoned");
            } else {
                tracing::warn!(%error, "IPC request read failed");
            }
            return None;
        }
    };
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    match serde_json::from_str(trimmed) {
        Ok(message) => Some(message),
        Err(error) => {
            tracing::warn!(%error, "IPC request decode failed");
            None
        }
    }
}

async fn write_response<S: AsyncWrite + Unpin>(
    stream: &mut S,
    response: Response,
) -> anyhow::Result<()> {
    let mut json = serde_json::to_vec(&response)?;
    json.push(b'\n');
    stream.write_all(&json).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(unix)]
fn prepare_socket_directory(directory: &std::path::Path) -> anyhow::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

    let parent_path = directory.parent().expect("socket directory has parent");
    let parent_directory = std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(parent_path)?;
    let parent = parent_directory.metadata()?;
    let user = unsafe { libc::geteuid() };
    anyhow::ensure!(
        parent.is_dir()
            && (parent.uid() == 0 || parent.uid() == user)
            && (parent.mode() & 0o022 == 0 || parent.mode() & 0o1000 != 0),
        "IPC parent directory must be trusted and protect entries from other users"
    );
    match std::fs::DirBuilder::new().mode(0o700).create(directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let child_directory = std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(directory)?;
    let metadata = child_directory.metadata()?;
    anyhow::ensure!(
        metadata.is_dir() && metadata.uid() == user && metadata.mode() & 0o777 == 0o700,
        "IPC directory must be owned by the current user with mode 0700: {}",
        directory.display()
    );
    Ok(())
}

async fn read_request_line<S: AsyncRead + Unpin>(stream: &mut S) -> anyhow::Result<String> {
    let mut reader = BufReader::new(stream).take((RPC_MAX_REQUEST_BYTES + 1) as u64);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    anyhow::ensure!(
        line.len() <= RPC_MAX_REQUEST_BYTES,
        "RPC request exceeds {RPC_MAX_REQUEST_BYTES} bytes"
    );
    Ok(line)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use dome_core::DomeUpdate;
    use futures::StreamExt;

    fn test_operations() -> dome_core::PlatformOperations {
        dome_core::PlatformOperations {
            read_file: Box::new(|_| panic!("unexpected host call in IPC test")),
            save_layout: Box::new(|_, _| panic!("unexpected host call in IPC test")),
            execute: Box::new(|_, _| panic!("unexpected host call in IPC test")),
            launch: Box::new(|_, _| panic!("unexpected host call in IPC test")),
            set_log_level: Box::new(|_| {}),
            sync_login_item: Box::new(|_| {}),
            exit: Box::new(|| panic!("unexpected host call in IPC test")),
        }
    }

    async fn test_core(
        mut operations: dome_core::PlatformOperations,
    ) -> (
        dome_core::Dome<dome_core::Logical>,
        dome_core::CoreHandle<dome_core::Logical>,
    ) {
        use dome_core::{Dome, Logical, ReportedMonitor};

        let runtime_read = operations.read_file;
        let initial_reads = std::cell::Cell::new(0);
        operations.read_file = Box::new(move |path| {
            let read = initial_reads.get();
            initial_reads.set(read + 1);
            match read {
                0 => {
                    assert_eq!(path, "ipc-test.lua");
                    Box::pin(async { Ok("return {}".to_owned()) })
                }
                1 => {
                    assert_eq!(path, "unused.json");
                    Box::pin(async { Ok("return {}".to_owned()) })
                }
                _ => runtime_read(path),
            }
        });
        let monitors = (1..=3)
            .map(|number| ReportedMonitor::<Logical> {
                handle: dome_core::MonitorHandle::new(number),
                device_name: format!("screen-{number}"),
                bounds: dome_core::PixelRect::new(0, 0, 1920, 1080).to_dimension(),
                work_area: dome_core::PixelRect::new(0, 25, 1920, 1055),
                scale: Some(2.0),
                cg_display_id: Some(number as u32),
                gdi_device: None,
            })
            .collect();
        Dome::new(
            "ipc-test.lua".to_owned(),
            "unused.json".to_owned(),
            monitors,
            dome_core::MonitorHandle::new(1),
            operations,
            Box::new(std::rc::Rc::new(std::cell::RefCell::new(
                dome_core::test_harness::RecordingKeymap::<dome_core::Logical>::default(),
            ))),
        )
        .await
        .unwrap()
    }

    async fn published_update() -> DomeUpdate<dome_core::Logical> {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (mut core, handle) = test_core(test_operations()).await;
                let mut updates = core.subscribe();
                let task = tokio::task::spawn_local(core.run());
                let publication = updates.next().await.expect("Core publication");
                handle.request_stop();
                task.await.unwrap();
                publication
            })
            .await
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_connection_orders_command_before_query_and_closes_after_core_stops() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (core, handle) = test_core(test_operations()).await;
                let owner = tokio::task::spawn_local(core.run());

                let (mut command_client, command_server) = tokio::io::duplex(4096);
                let command = IpcMessage::Action {
                    action: dome_ipc::action::Action::Focus {
                        target: dome_ipc::action::FocusTarget::Workspace {
                            name: "1".to_owned(),
                            monitor: None,
                        },
                    },
                };
                command_client
                    .write_all(format!("{}\n", serde_json::to_string(&command).unwrap()).as_bytes())
                    .await
                    .unwrap();
                command_client.shutdown().await.unwrap();
                handle_connection(command_server, handle.clone())
                    .await
                    .unwrap();

                let (mut query_client, query_server) = tokio::io::duplex(4096);
                let query = IpcMessage::Query {
                    query: Query::Workspaces,
                };
                query_client
                    .write_all(format!("{}\n", serde_json::to_string(&query).unwrap()).as_bytes())
                    .await
                    .unwrap();
                query_client.shutdown().await.unwrap();
                handle_connection(query_server, handle.clone())
                    .await
                    .unwrap();
                let mut response = Vec::new();
                query_client.read_to_end(&mut response).await.unwrap();
                let response: Response = serde_json::from_slice(&response).unwrap();
                let Response::Ok { data } = response;
                let workspaces: Vec<WorkspaceInfo> = serde_json::from_value(data).unwrap();
                assert!(
                    workspaces
                        .iter()
                        .any(|workspace| { workspace.name == "1" && workspace.is_focused })
                );

                handle.request_stop();
                owner.await.unwrap();

                let (mut stopped_client, stopped_server) = tokio::io::duplex(4096);
                stopped_client
                    .write_all(format!("{}\n", serde_json::to_string(&query).unwrap()).as_bytes())
                    .await
                    .unwrap();
                stopped_client.shutdown().await.unwrap();
                assert!(
                    handle_connection(stopped_server, handle).await.is_err(),
                    "a query after Core stops should fail"
                );
                let mut stale_response = Vec::new();
                stopped_client
                    .read_to_end(&mut stale_response)
                    .await
                    .unwrap();
                assert!(stale_response.is_empty());
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn workspaces_query_returns_each_published_workspace() {
        let mut state = published_update().await.state;
        state.monitors.truncate(1);
        state.workspaces.truncate(2);
        let monitor = &mut state.monitors[0];
        monitor.active_workspace = state.workspaces[0].id;
        state.focused_workspace = state.workspaces[0].id;
        for (workspace, name) in state.workspaces.iter_mut().zip(["visible", "occupied"]) {
            workspace.name = name.into();
            workspace.monitor = monitor.handle;
        }
        monitor.unique_name = "primary".into();
        monitor.cg_display_id = Some(73);
        monitor.gdi_device = Some(r"\\.\DISPLAY5".into());

        let value = IpcState::from_published(&state).query(Query::Workspaces);
        let workspaces: Vec<WorkspaceInfo> = serde_json::from_value(value).unwrap();
        let names: Vec<&str> = workspaces.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, vec!["visible", "occupied"]);
        for workspace in &workspaces {
            assert_eq!(workspace.monitor, "primary");
            assert_eq!(workspace.state, WorkspaceState::Attached);
            assert_eq!(workspace.cg_display_id, Some(73));
            assert_eq!(workspace.gdi_device.as_deref(), Some(r"\\.\DISPLAY5"));
        }
        assert!(workspaces[0].is_focused);
        assert!(workspaces[0].is_visible);
        assert!(!workspaces[1].is_focused);
        assert!(!workspaces[1].is_visible);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn workspaces_query_includes_parked_workspace_with_null_native_identifiers() {
        let mut state = published_update().await.state;
        state.monitors.truncate(1);
        state.monitors[0].active_workspace = state.workspaces[2].id;
        state.focused_workspace = state.workspaces[2].id;
        state.workspaces.truncate(1);
        for (workspace, (name, origin)) in state
            .workspaces
            .iter_mut()
            .zip([("parked-occupied", "Disconnected")])
        {
            workspace.name = name.into();
            workspace.attachment = dome_core::Attachment::Parked {
                origin: origin.into(),
            };
        }

        let value = IpcState::from_published(&state).query(Query::Workspaces);
        let workspaces: Vec<WorkspaceInfo> = serde_json::from_value(value).unwrap();
        assert_eq!(workspaces.len(), 1);
        assert_eq!(workspaces[0].name, "parked-occupied");
        assert_eq!(workspaces[0].monitor, "Disconnected");
        assert_eq!(workspaces[0].state, WorkspaceState::Parked);
        assert_eq!(workspaces[0].cg_display_id, None);
        assert_eq!(workspaces[0].gdi_device, None);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn monitors_query_sorts_by_system_work_area_and_returns_adjusted_details() {
        let mut state = published_update().await.state;
        state.monitors[0].unique_name = "right".into();
        state.monitors[0].device_name = "screen-right".into();
        state.monitors[0].cg_display_id = Some(10);
        state.monitors[0].gdi_device = Some("DISPLAY2".into());
        state.monitors[0].bounds = dome_core::PixelRect::new(1920, 0, 1920, 1080).to_dimension();
        state.monitors[0].system_work_area = dome_core::PixelRect::new(1920, 0, 1920, 1055);
        state.monitors[0].work_area = dome_core::PixelRect::new(1920, 0, 1920, 1055);
        state.monitors[1].unique_name = "left-bottom".into();
        state.monitors[1].device_name = "screen-left-bottom".into();
        state.monitors[1].cg_display_id = None;
        state.monitors[1].gdi_device = None;
        state.monitors[1].bounds = dome_core::PixelRect::new(0, 1080, 1920, 1080).to_dimension();
        state.monitors[1].system_work_area = dome_core::PixelRect::new(0, 1080, 1920, 1055);
        state.monitors[1].work_area = dome_core::PixelRect::new(0, 1080, 1920, 1055);
        state.monitors[2].unique_name = "left-top".into();
        state.monitors[2].device_name = "screen-left-top".into();
        state.monitors[2].cg_display_id = None;
        state.monitors[2].gdi_device = None;
        state.monitors[2].bounds = dome_core::PixelRect::new(0, 0, 1920, 1080).to_dimension();
        state.monitors[2].system_work_area = dome_core::PixelRect::new(0, 0, 1920, 1055);
        state.monitors[2].work_area = dome_core::PixelRect::new(100, 50, 1820, 1005);

        let value = IpcState::from_published(&state).query(Query::Monitors);
        let monitors: Vec<MonitorDetails> = serde_json::from_value(value).unwrap();
        assert_eq!(monitors.len(), 3);
        assert_eq!(monitors[0].unique_name, "left-top");
        assert_eq!(monitors[0].device_name, "screen-left-top");
        assert_eq!(monitors[0].cg_display_id, None);
        assert_eq!(monitors[0].gdi_device, None);
        assert_eq!(
            monitors[0].work_area,
            MonitorFrame {
                x: 100,
                y: 50,
                width: 1820,
                height: 1005
            }
        );
        assert_eq!(monitors[1].unique_name, "left-bottom");
        assert_eq!(monitors[1].device_name, "screen-left-bottom");
        assert_eq!(monitors[1].cg_display_id, None);
        assert_eq!(monitors[1].gdi_device, None);
        assert_eq!(
            monitors[1].work_area,
            MonitorFrame {
                x: 0,
                y: 1080,
                width: 1920,
                height: 1055
            }
        );
        assert_eq!(monitors[2].unique_name, "right");
        assert_eq!(monitors[2].device_name, "screen-right");
        assert_eq!(monitors[2].cg_display_id, Some(10));
        assert_eq!(monitors[2].gdi_device, Some("DISPLAY2".into()));
        assert_eq!(
            monitors[2].work_area,
            MonitorFrame {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1055
            }
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn minimized_windows_query_returns_only_minimized_from_publication() {
        let mut state = published_update().await.state;
        let visible_handle = dome_core::WindowHandle::new(1);
        let minimized_handle = dome_core::WindowHandle::new(2);
        state.windows.insert(
            visible_handle,
            dome_core::ManagedWindow {
                metadata: Box::new(IpcTestMetadata {
                    title: Some("Visible".into()),
                    app_name: Some("App1".into()),
                }),
                workspace: Some(state.workspaces[0].id),
                display_mode: dome_core::DisplayMode::Tiling,
                minimized: false,
                urgent: false,
            },
        );
        state.windows.insert(
            minimized_handle,
            dome_core::ManagedWindow {
                metadata: Box::new(IpcTestMetadata {
                    title: Some("Minimized".into()),
                    app_name: Some("App2".into()),
                }),
                workspace: Some(state.workspaces[0].id),
                display_mode: dome_core::DisplayMode::Tiling,
                minimized: true,
                urgent: false,
            },
        );

        let value = IpcState::from_published(&state).query(Query::MinimizedWindows);
        let minimized: Vec<MinimizedWindow> = serde_json::from_value(value).unwrap();
        assert_eq!(minimized.len(), 1);
        assert_eq!(minimized[0].id, minimized_handle);
        assert_eq!(minimized[0].title, "Minimized");
        assert_eq!(minimized[0].app_name, Some("App2".into()));
    }

    #[derive(Debug, Clone)]
    struct IpcTestMetadata {
        title: Option<String>,
        app_name: Option<String>,
    }

    impl std::fmt::Display for IpcTestMetadata {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{}", self.title.as_deref().unwrap_or("untitled"))
        }
    }

    impl dome_core::WindowMetadata for IpcTestMetadata {
        fn app_name(&self) -> Option<String> {
            self.app_name.clone()
        }
        fn title(&self) -> Option<&str> {
            self.title.as_deref()
        }
        fn set_title(&mut self, title: String) {
            self.title = Some(title);
        }
        fn clone_box(&self) -> Box<dyn dome_core::WindowMetadata> {
            Box::new(self.clone())
        }
        fn matches_window_matcher(&self, _matcher: &dome_core::WindowMatcher) -> bool {
            false
        }
        fn to_window_matcher(&self) -> dome_core::WindowMatcher {
            dome_core::WindowMatcher::default()
        }
    }
}
