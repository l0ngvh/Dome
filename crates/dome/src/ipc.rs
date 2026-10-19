use std::sync::{Arc, Mutex};

use futures::StreamExt;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use interprocess::local_socket::{
    ListenerOptions,
    tokio::{Listener, Stream},
    traits::tokio::Listener as _,
};

use dome_core::UnitKind;
use dome_core::publication::{DomeUpdate, PublishedState};
use dome_ipc::DomeClient;
use dome_ipc::action::{
    IpcMessage, MinimizedWindow, MonitorDetails, MonitorFrame, Query, WorkspaceInfo, WorkspaceState,
};
use dome_ipc::response::Response;
use dome_ipc::socket::socket_name;

use crate::platform::startup::OwnerStop;

const RPC_MAX_REQUEST_BYTES: usize = 64 * 1024;

pub(crate) async fn run_ipc<U: UnitKind>(
    listener: Listener,
    mut updates: impl futures::Stream<Item = DomeUpdate<U>> + Unpin + Send + 'static,
    core_handle: dome_core::CoreHandle<U>,
    stop: OwnerStop,
) {
    let state = Arc::new(Mutex::new(IpcState::default()));

    let mut connections = tokio::task::JoinSet::new();
    let mut stop_receiver = stop.requested.clone();
    let mut accepting = true;
    let mut watching_stop = true;
    loop {
        if watching_stop && *stop_receiver.borrow() {
            break;
        }
        tokio::select! {
            biased;
            result = stop_receiver.changed(), if watching_stop => {
                match result {
                    Ok(()) if *stop_receiver.borrow_and_update() => break,
                    Err(_) => watching_stop = false,
                    _ => {}
                }
            }
            accepted = listener.accept(), if accepting => {
                match accepted {
                    Ok(stream) => {
                        let conn_state = state.clone();
                        let conn_core_handle = core_handle.clone();
                        connections.spawn(async move {
                            if let Err(error) = handle_connection(stream, conn_state, conn_core_handle).await {
                                if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                                    matches!(error.kind(), std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted)
                                }) {
                                    tracing::debug!(operation = "write_ipc_response", reason = "peer_disconnected", %error, "IPC response not delivered");
                                } else {
                                    tracing::warn!(operation = "write_ipc_response", %error, "IPC response failed");
                                }
                            }
                        });
                    }
                    Err(error) => {
                        tracing::error!(operation = "accept_ipc_connection", result = "accepting_stopped", %error, "IPC listener failed");
                        accepting = false;
                    }
                }
            }
            update = updates.next() => {
                match update {
                    Some(update) => {
                        *state.lock().expect("IPC state lock poisoned") =
                            IpcState::from_published(&update.state);
                    }
                    None => break,
                }
            }
            Some(result) = connections.join_next() => {
                if let Err(error) = result
                    && !error.is_cancelled()
                {
                    tracing::warn!(operation = "handle_ipc_connection", %error, "IPC connection task failed");
                }
            }
        }
    }
    connections.abort_all();
    while let Some(result) = connections.join_next().await {
        if let Err(error) = result
            && !error.is_cancelled()
        {
            tracing::warn!(operation = "stop_ipc", %error, "IPC connection task failed during shutdown");
        }
    }
    tracing::info!(operation = "stop_ipc", "IPC server stopped");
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
    tracing::info!(operation = "bind_ipc", "IPC server listening");
    Ok(listener)
}

async fn handle_connection<U: UnitKind>(
    mut stream: Stream,
    state: Arc<Mutex<IpcState>>,
    core_handle: dome_core::CoreHandle<U>,
) -> anyhow::Result<()> {
    let Some(message) = read_request(&mut stream).await else {
        return Ok(());
    };
    match message {
        IpcMessage::Query { query } => {
            let value = {
                let guard = state.lock().expect("IPC state lock poisoned");
                guard.query(query)
            };
            write_response(stream, Response::ok(value)).await?;
        }
        IpcMessage::SaveLayout => {
            let _ = core_handle.save_layout().await;
        }
        IpcMessage::ApplyLayout => {
            let _ = core_handle.apply_layout().await;
        }
        IpcMessage::Action { action } => {
            let _ = core_handle.handle_action_with_completion(action).await;
        }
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
            .filter(|workspace| {
                state
                    .monitors
                    .iter()
                    .any(|monitor| monitor.active_workspace == workspace.id)
                    || !workspace.members.is_empty()
            })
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

async fn read_request(stream: &mut Stream) -> Option<IpcMessage> {
    let line = match read_request_line(stream).await {
        Ok(line) => line,
        Err(error) => {
            if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                )
            }) {
                tracing::debug!(operation = "read_ipc_request", reason = "peer_disconnected", %error, "IPC request abandoned");
            } else {
                tracing::warn!(operation = "read_ipc_request", %error, "Invalid IPC request");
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
            tracing::warn!(operation = "decode_ipc_request", %error, "Invalid IPC request");
            None
        }
    }
}

async fn write_response(mut stream: Stream, response: Response) -> anyhow::Result<()> {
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

async fn read_request_line(
    stream: &mut interprocess::local_socket::tokio::Stream,
) -> anyhow::Result<String> {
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
    use dome_ipc::action::Action;
    use interprocess::local_socket::{GenericFilePath, Name, ToFsName, traits::tokio::Stream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;
    use tokio::sync::mpsc;

    #[tokio::test(flavor = "current_thread")]
    async fn closed_unrequested_watch_keeps_serving_queries() {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (listener, name) = listener();
            let (core_handle, mut owner) = test_core_handle().await;
            let updates = owner.subscribe();
            let (stop, requested) = tokio::sync::watch::channel(false);
            drop(stop);
            let task = tokio::spawn(run_ipc(
                listener,
                updates,
                core_handle,
                OwnerStop { requested },
            ));

            assert_eq!(
                query_response(name, Query::Workspaces).await,
                Response::ok(serde_json::json!([]))
            );
            drop(owner);
            task.await.unwrap();
        })
        .await
        .expect("IPC owner stopped serving after the unrequested watch closed");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stop_before_first_publication_does_not_wait_for_publisher() {
        for already_stopped in [false, true] {
            let (listener, _name) = listener();
            let (core_handle, mut owner) = test_core_handle().await;
            let updates = owner.subscribe();
            let (stop, requested) = tokio::sync::watch::channel(already_stopped);
            let mut running = Box::pin(run_ipc(
                listener,
                updates,
                core_handle.clone(),
                OwnerStop { requested },
            ));
            if !already_stopped {
                assert!(futures::poll!(&mut running).is_pending());
                stop.send_replace(true);
            }
            tokio::time::timeout(Duration::from_secs(2), running)
                .await
                .expect("IPC owner waited for a publication after stop");
        }
    }

    const QUERY_REQUEST: &[u8] = b"{\"type\":\"query\",\"query\":{\"type\":\"workspaces\"}}\n";

    async fn query_response(name: Name<'static>, query: Query) -> Response {
        let mut client = interprocess::local_socket::tokio::Stream::connect(name)
            .await
            .unwrap();
        let mut request = serde_json::to_vec(&IpcMessage::Query { query }).unwrap();
        request.push(b'\n');
        client.write_all(&request).await.unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        serde_json::from_slice(&response).unwrap()
    }

    async fn connection_pair() -> (super::Stream, super::Stream) {
        let (listener, name) = listener();
        let (client, stream) = tokio::join!(
            interprocess::local_socket::tokio::Stream::connect(name),
            listener.accept(),
        );
        (stream.unwrap(), client.unwrap())
    }

    pub(crate) fn listener() -> (super::Listener, Name<'static>) {
        let name = socket_path().to_fs_name::<GenericFilePath>().unwrap();
        let listener = ListenerOptions::new()
            .name(name.clone())
            .create_tokio()
            .unwrap();
        (listener, name)
    }

    pub(crate) fn test_stop() -> (
        tokio::sync::watch::Sender<bool>,
        crate::platform::startup::OwnerStop,
    ) {
        let (sender, receiver) = tokio::sync::watch::channel(false);
        (
            sender,
            crate::platform::startup::OwnerStop {
                requested: receiver,
            },
        )
    }

    async fn test_core_handle() -> (
        dome_core::CoreHandle<dome_core::Logical>,
        dome_core::Dome<dome_core::Logical>,
    ) {
        let (owner, handle) = test_core(test_operations()).await;
        (handle, owner)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_ipc_stops_when_publication_closes() {
        tokio::time::timeout(Duration::from_secs(5), async {
            let directory = tempfile::tempdir().unwrap();
            let socket_path = directory.path().join("ipc.sock");
            let name = socket_path.clone().to_fs_name::<GenericFilePath>().unwrap();
            let listener = ListenerOptions::new().name(name).create_tokio().unwrap();

            let (core_handle, mut owner) = test_core_handle().await;
            let update_receiver = owner.subscribe();
            drop(owner);

            let (_stop_sender, stop) = test_stop();
            let task = tokio::spawn(run_ipc(listener, update_receiver, core_handle, stop));

            tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .expect("IPC owner did not stop when publication closed")
                .expect("IPC owner panicked");
        })
        .await
        .expect("test stalled");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn coordinated_stop_terminates_server_after_completed_query() {
        tokio::time::timeout(Duration::from_secs(5), async {
            let directory = tempfile::tempdir().unwrap();
            let sock = directory.path().join("ipc.sock");
            let name = sock.to_fs_name::<GenericFilePath>().unwrap();
            let listener = ListenerOptions::new()
                .name(name.clone())
                .create_tokio()
                .unwrap();

            let (core_handle, mut owner) = test_core_handle().await;
            let update_receiver = owner.subscribe();

            let (stop_sender, stop) = test_stop();
            let task = tokio::spawn(run_ipc(listener, update_receiver, core_handle, stop));

            let mut client = interprocess::local_socket::tokio::Stream::connect(name)
                .await
                .unwrap();
            client.write_all(QUERY_REQUEST).await.unwrap();
            let mut response = Vec::new();
            tokio::time::timeout(Duration::from_secs(2), client.read_to_end(&mut response))
                .await
                .expect("query timed out")
                .unwrap();
            assert!(!response.is_empty());

            stop_sender.send(true).unwrap();

            tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .expect("IPC owner did not stop on coordinated stop")
                .expect("IPC owner panicked");
        })
        .await
        .expect("test stalled");
    }

    #[cfg(unix)]
    #[test]
    fn prepare_socket_directory_in_shared_parent_restricts_access() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

        let parent = tempfile::tempdir().unwrap();
        std::fs::set_permissions(parent.path(), std::fs::Permissions::from_mode(0o1777)).unwrap();
        let directory = parent.path().join("dome");
        super::prepare_socket_directory(&directory).unwrap();
        let metadata = std::fs::symlink_metadata(&directory).unwrap();
        assert_eq!(metadata.mode() & 0o777, 0o700);
        assert_eq!(metadata.uid(), unsafe { libc::geteuid() });
        super::prepare_socket_directory(&directory).unwrap();

        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(super::prepare_socket_directory(&directory).is_err());
        let link = parent.path().join("link");
        symlink(&directory, &link).unwrap();
        assert!(super::prepare_socket_directory(&link).is_err());

        std::fs::set_permissions(parent.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(super::prepare_socket_directory(&parent.path().join("unsafe")).is_err());
        assert!(!parent.path().join("unsafe").exists());
    }

    #[tokio::test]
    async fn invalid_requests_close_without_response() {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (core_handle, _owner) = test_core_handle().await;
            let state = Arc::new(Mutex::new(IpcState::default()));
            let mut oversized_line = vec![b'x'; RPC_MAX_REQUEST_BYTES];
            oversized_line.push(b'\n');
            for bytes in [
                b"not json\n".to_vec(),
                vec![0xff, b'\n'],
                oversized_line,
                vec![b'x'; RPC_MAX_REQUEST_BYTES + 1],
                b"  \n".to_vec(),
            ] {
                let (stream, mut client) = connection_pair().await;
                let (result, response) = tokio::join!(
                    handle_connection(stream, state.clone(), core_handle.clone()),
                    async {
                        client.write_all(&bytes).await.unwrap();
                        let mut response = Vec::new();
                        client.read_to_end(&mut response).await.unwrap();
                        response
                    },
                );
                result.unwrap();
                assert!(response.is_empty());
            }
        })
        .await
        .expect("invalid request handler did not close the connection");
    }

    #[tokio::test]
    async fn query_and_response_preserve_newline_framing() {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (mut stream, mut client) = connection_pair().await;
            let expected = Response::ok(serde_json::json!([]));
            let ((), bytes) = tokio::join!(
                async {
                    assert!(matches!(
                        read_request(&mut stream).await,
                        Some(IpcMessage::Query {
                            query: Query::Workspaces
                        })
                    ));
                    write_response(stream, expected.clone()).await.unwrap();
                },
                async {
                    client.write_all(QUERY_REQUEST).await.unwrap();
                    let mut response = Vec::new();
                    client.read_to_end(&mut response).await.unwrap();
                    response
                },
            );
            assert_eq!(bytes.last(), Some(&b'\n'));
            assert_eq!(
                serde_json::from_slice::<Response>(&bytes).unwrap(),
                expected
            );
        })
        .await
        .expect("query exchange stalled");
    }

    #[tokio::test]
    async fn request_limit_accepts_boundary_and_rejects_unterminated_extra_byte() {
        tokio::time::timeout(Duration::from_secs(5), async {
            for length in [RPC_MAX_REQUEST_BYTES, RPC_MAX_REQUEST_BYTES + 1] {
                let (mut stream, mut client) = connection_pair().await;
                let mut bytes = vec![b' '; length];
                if length == RPC_MAX_REQUEST_BYTES {
                    bytes[length - 1] = b'\n';
                }
                let (result, ()) = tokio::join!(read_request_line(&mut stream), async {
                    client.write_all(&bytes).await.unwrap();
                });
                if length == RPC_MAX_REQUEST_BYTES {
                    assert_eq!(result.unwrap().len(), length);
                } else {
                    assert!(result.unwrap_err().to_string().contains("exceeds"));
                }
            }
        })
        .await
        .expect("bounded request read stalled");
    }

    fn socket_path() -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        let process = std::process::id();
        #[cfg(unix)]
        {
            std::env::temp_dir().join(format!("dome-ipc-test-{process}-{number}.sock"))
        }
        #[cfg(windows)]
        {
            PathBuf::from(format!(r"\\.\pipe\dome-ipc-test-{process}-{number}"))
        }
    }

    fn test_operations() -> dome_core::PlatformOperations {
        dome_core::PlatformOperations {
            read_file: Box::new(|_| panic!("unexpected host call in IPC test")),
            save_layout: Box::new(|_, _| panic!("unexpected host call in IPC test")),
            execute: Box::new(|_, _| panic!("unexpected host call in IPC test")),
            launch_completion: Box::new(|_, _| panic!("unexpected host call in IPC test")),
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
        use crate::platform::keymap::{KeymapPublisher, KeymapView};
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
        let (keymaps, _keymap_receiver) = std::sync::mpsc::channel();
        Dome::new(
            "ipc-test.lua".to_owned(),
            "unused.json".to_owned(),
            monitors,
            dome_core::MonitorHandle::new(1),
            operations,
            Box::new(KeymapPublisher::new(KeymapView::new(), keymaps)),
        )
        .await
        .unwrap()
    }

    async fn published_update() -> DomeUpdate<dome_core::Logical> {
        tokio::task::LocalSet::new()
            .run_until(async {
                let mut running = start_core(test_operations()).await;
                let publication = running.updates.next().await.expect("Core publication");
                running.handle.request_stop();
                running.task.await.unwrap();
                publication
            })
            .await
    }

    #[tokio::test]
    async fn queries_start_empty_and_follow_publications() {
        tokio::time::timeout(Duration::from_secs(5), async {
            let (listener, name) = listener();
            let (publisher, updates) =
                futures::channel::mpsc::unbounded::<DomeUpdate<dome_core::Logical>>();
            let (core_handle, _owner) = test_core_handle().await;
            let (_stop_sender, stop) = test_stop();
            let task = tokio::spawn(run_ipc(listener, updates, core_handle, stop));

            for query in [Query::Workspaces, Query::Monitors, Query::MinimizedWindows] {
                assert_eq!(
                    query_response(name.clone(), query).await,
                    Response::ok(serde_json::json!([]))
                );
            }

            let mut update = published_update().await;
            update.state.monitors.clear();
            update.state.workspaces.truncate(1);
            let workspace = &mut update.state.workspaces[0];
            update.state.focused_workspace = workspace.id;
            workspace.name = "parked".into();
            workspace.attachment = dome_core::Attachment::Parked {
                origin: "Disconnected".into(),
            };
            workspace.members = vec![dome_core::WindowHandle::new(42)];
            let mut replacement = update.clone();
            replacement.state.workspaces.clear();
            publisher.unbounded_send(update).unwrap();
            let expected = Response::ok(serde_json::json!([{
                "name": "parked",
                "monitor": "Disconnected",
                "cg_display_id": null,
                "gdi_device": null,
                "state": "parked",
                "is_focused": true,
                "is_visible": false
            }]));
            loop {
                let response = query_response(name.clone(), Query::Workspaces).await;
                if response != Response::ok(serde_json::json!([])) {
                    assert_eq!(response, expected);
                    break;
                }
                tokio::task::yield_now().await;
            }

            publisher.unbounded_send(replacement).unwrap();
            loop {
                let response = query_response(name.clone(), Query::Workspaces).await;
                if response != expected {
                    assert_eq!(response, Response::ok(serde_json::json!([])));
                    break;
                }
                tokio::task::yield_now().await;
            }

            drop(publisher);
            task.await.unwrap();
        })
        .await
        .expect("IPC queries did not follow publications");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn workspaces_query_returns_only_visible_or_occupied() {
        let mut state = published_update().await.state;
        state.monitors.truncate(1);
        let monitor = &mut state.monitors[0];
        monitor.active_workspace = state.workspaces[0].id;
        state.focused_workspace = state.workspaces[0].id;
        for (workspace, name) in state
            .workspaces
            .iter_mut()
            .zip(["visible", "occupied", "empty"])
        {
            workspace.name = name.into();
            workspace.monitor = monitor.handle;
        }
        state.workspaces[1].members = vec![dome_core::WindowHandle::new(42)];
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
    async fn workspaces_query_includes_parked_occupied_with_null_native_identifiers() {
        let mut state = published_update().await.state;
        state.monitors.truncate(1);
        state.monitors[0].active_workspace = state.workspaces[2].id;
        state.focused_workspace = state.workspaces[2].id;
        state.workspaces.truncate(2);
        for (workspace, (name, origin)) in state.workspaces.iter_mut().zip([
            ("parked-occupied", "Disconnected"),
            ("parked-empty", "Gone"),
        ]) {
            workspace.name = name.into();
            workspace.attachment = dome_core::Attachment::Parked {
                origin: origin.into(),
            };
        }
        state.workspaces[0].members = vec![dome_core::WindowHandle::new(99)];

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

    #[derive(Debug)]
    enum HostCall {
        Launch(String),
        Save(String, dome_core::PreferredLayouts),
        Read(String),
    }

    struct HostRequest {
        call: HostCall,
        result: tokio::sync::oneshot::Sender<anyhow::Result<String>>,
    }

    fn host_request(
        requests: &mpsc::UnboundedSender<HostRequest>,
        call: HostCall,
    ) -> futures::future::LocalBoxFuture<'static, anyhow::Result<String>> {
        let (result, receiver) = tokio::sync::oneshot::channel();
        requests.send(HostRequest { call, result }).unwrap();
        Box::pin(async move { receiver.await.expect("host result was not supplied") })
    }

    fn controlled_host() -> (
        dome_core::PlatformOperations,
        mpsc::UnboundedReceiver<HostRequest>,
    ) {
        let (requests, receiver) = mpsc::unbounded_channel();
        let reading = requests.clone();
        let saving = requests.clone();
        let mut host = test_operations();
        host.read_file = Box::new(move |path| host_request(&reading, HostCall::Read(path)));
        host.save_layout = Box::new(move |path, layouts| {
            let result = host_request(&saving, HostCall::Save(path, layouts));
            Box::pin(async move { result.await.map(|_| ()) })
        });
        host.launch_completion = Box::new(move |command, _| {
            let result = host_request(&requests, HostCall::Launch(command.to_owned()));
            Box::pin(async move { result.await.map(|_| ()) })
        });
        (host, receiver)
    }

    struct RunningCore {
        handle: dome_core::CoreHandle<dome_core::Logical>,
        updates: futures::stream::BoxStream<'static, DomeUpdate<dome_core::Logical>>,
        publications: futures::stream::BoxStream<'static, DomeUpdate<dome_core::Logical>>,
        task: tokio::task::JoinHandle<()>,
    }

    async fn start_core(operations: dome_core::PlatformOperations) -> RunningCore {
        let (mut owner, handle) = test_core(operations).await;
        let updates = owner.subscribe().boxed();
        let publications = owner.subscribe().boxed();
        let task = tokio::task::spawn_local(owner.run());
        RunningCore {
            handle,
            updates,
            publications,
            task,
        }
    }

    async fn send_command(name: Name<'static>, message: &IpcMessage) -> super::Stream {
        let mut client = interprocess::local_socket::tokio::Stream::connect(name)
            .await
            .unwrap();
        let mut bytes = serde_json::to_vec(message).unwrap();
        bytes.push(b'\n');
        client.write_all(&bytes).await.unwrap();
        client
    }

    async fn assert_connection_pending(client: &mut super::Stream) {
        let mut byte = [0];
        assert!(
            tokio::time::timeout(Duration::from_millis(25), client.read(&mut byte))
                .await
                .is_err(),
            "connection closed or responded before its host operation completed"
        );
    }

    async fn assert_empty_close(client: &mut super::Stream) {
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert!(response.is_empty(), "command produced a wire response");
    }

    async fn completion_case(message: IpcMessage, failure: bool) {
        let (host, mut requests) = controlled_host();
        let (stop, owner_stop) = test_stop();
        let running = start_core(host).await;
        let mut publications = running.publications;
        let initial = publications.next().await.unwrap().state;
        let (listener, name) = listener();
        let server = tokio::spawn(run_ipc(
            listener,
            running.updates,
            running.handle.clone(),
            owner_stop,
        ));
        let mut client = send_command(name, &message).await;
        let request = requests.recv().await.expect("Core did not call the host");
        match (&message, &request.call) {
            (
                IpcMessage::Action {
                    action: Action::Execute { command },
                },
                HostCall::Launch(actual),
            ) => {
                assert_eq!(actual, command);
            }
            (IpcMessage::SaveLayout, HostCall::Save(path, layouts)) => {
                assert_eq!(path, "unused.json");
                assert_eq!(layouts.entries().count(), initial.workspaces.len());
                for workspace in &initial.workspaces {
                    let monitor = initial
                        .monitors
                        .iter()
                        .find(|monitor| monitor.handle == workspace.monitor)
                        .unwrap();
                    assert!(
                        layouts
                            .workspace(&monitor.unique_name, &workspace.name)
                            .is_some()
                    );
                }
            }
            (IpcMessage::ApplyLayout, HostCall::Read(path)) => {
                assert_eq!(path, "unused.json");
            }
            _ => panic!("unexpected host call {:?} for {message:?}", request.call),
        }
        assert_connection_pending(&mut client).await;
        request
            .result
            .send(if failure {
                Err(anyhow::anyhow!("controlled host failure"))
            } else {
                Ok("return {}".to_owned())
            })
            .unwrap();
        assert_empty_close(&mut client).await;
        stop.send_replace(true);
        running.handle.request_stop();
        running.task.await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn action_connection_waits_for_real_launch_success_or_failure() {
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                for failure in [false, true] {
                    completion_case(
                        IpcMessage::Action {
                            action: Action::Execute {
                                command: "controlled-launch".into(),
                            },
                        },
                        failure,
                    )
                    .await;
                }
            }),
        )
        .await
        .expect("action completion stalled");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn save_layout_connection_waits_for_real_save_success_or_failure() {
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                for failure in [false, true] {
                    completion_case(IpcMessage::SaveLayout, failure).await;
                }
            }),
        )
        .await
        .expect("save completion stalled");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn apply_layout_connection_waits_for_real_read_success_or_failure() {
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                for failure in [false, true] {
                    completion_case(IpcMessage::ApplyLayout, failure).await;
                }
            }),
        )
        .await
        .expect("apply completion stalled");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn synchronous_action_completes_after_its_host_effect() {
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                let exits = std::rc::Rc::new(std::cell::Cell::new(0));
                let observed_exits = exits.clone();
                let mut host = test_operations();
                host.exit = Box::new(move || observed_exits.set(observed_exits.get() + 1));
                let (stop, owner_stop) = test_stop();
                let running = start_core(host).await;
                let (listener, name) = listener();
                let server = tokio::spawn(run_ipc(
                    listener,
                    running.updates,
                    running.handle.clone(),
                    owner_stop,
                ));
                let mut client = send_command(
                    name,
                    &IpcMessage::Action {
                        action: Action::Exit,
                    },
                )
                .await;
                assert_empty_close(&mut client).await;
                assert_eq!(exits.get(), 1, "completion preceded the action's effect");
                stop.send_replace(true);
                running.handle.request_stop();
                running.task.await.unwrap();
                server.await.unwrap();
            }),
        )
        .await
        .expect("synchronous action stalled");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn pending_request_does_not_serialize_completions_or_block_publication_queries() {
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                let (host, mut requests) = controlled_host();
                let (stop, owner_stop) = test_stop();
                let mut running = start_core(host).await;
                let (listener, name) = listener();
                let server = tokio::spawn(run_ipc(
                    listener,
                    running.updates,
                    running.handle.clone(),
                    owner_stop,
                ));
                let mut first = send_command(
                    name.clone(),
                    &IpcMessage::Action {
                        action: Action::Execute {
                            command: "first".into(),
                        },
                    },
                )
                .await;
                let first_request = requests.recv().await.unwrap();
                assert!(
                    matches!(&first_request.call, HostCall::Launch(command) if command == "first")
                );
                let mut second = send_command(
                    name.clone(),
                    &IpcMessage::Action {
                        action: Action::Execute {
                            command: "second".into(),
                        },
                    },
                )
                .await;
                let second_request = requests.recv().await.unwrap();
                assert!(
                    matches!(&second_request.call, HostCall::Launch(command) if command == "second")
                );
                second_request.result.send(Ok(String::new())).unwrap();
                assert_empty_close(&mut second).await;
                assert_connection_pending(&mut first).await;

                let initial = loop {
                    let response = query_response(name.clone(), Query::Workspaces).await;
                    let workspaces = response.into_data();
                    if !workspaces.as_array().unwrap().is_empty() {
                        break workspaces;
                    }
                    tokio::task::yield_now().await;
                };
                let workspace_name = "focused-while-launch-pending";
                assert!(
                    initial
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|workspace| workspace["name"] != workspace_name)
                );
                let mut focus = send_command(
                    name.clone(),
                    &IpcMessage::Action {
                        action: Action::Focus {
                            target: dome_ipc::action::FocusTarget::Workspace {
                                name: workspace_name.into(),
                                monitor: None,
                            },
                        },
                    },
                )
                .await;
                assert_empty_close(&mut focus).await;
                let publication = loop {
                    let publication = running.publications.next().await.unwrap();
                    if publication.state.workspaces.iter().any(|workspace| {
                        workspace.name == workspace_name
                            && workspace.id == publication.state.focused_workspace
                    }) {
                        break publication;
                    }
                };
                let expected =
                    IpcState::from_published(&publication.state).query(Query::Workspaces);
                assert_ne!(expected, initial);
                loop {
                    let response = query_response(name.clone(), Query::Workspaces).await;
                    let workspaces = response.into_data();
                    if workspaces != initial {
                        assert_eq!(workspaces, expected);
                        let focused = workspaces
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|workspace| workspace["name"] == workspace_name)
                            .expect("new workspace was not visible over IPC");
                        assert_eq!(focused["is_focused"], true);
                        assert_eq!(focused["is_visible"], true);
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                assert_connection_pending(&mut first).await;
                first_request.result.send(Ok(String::new())).unwrap();
                assert_empty_close(&mut first).await;
                stop.send_replace(true);
                running.handle.request_stop();
                running.task.await.unwrap();
                server.await.unwrap();
            }),
        )
        .await
        .expect("pending host operation blocked another request or publication");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn coordinated_stop_during_pending_connection_cancels_it() {
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                let (host, mut requests) = controlled_host();
                let (stop, owner_stop) = test_stop();
                let running = start_core(host).await;
                let (listener, name) = listener();
                let server = tokio::spawn(run_ipc(
                    listener,
                    running.updates,
                    running.handle.clone(),
                    owner_stop,
                ));
                let mut client = send_command(name, &IpcMessage::SaveLayout).await;
                let request = requests.recv().await.unwrap();
                assert!(matches!(request.call, HostCall::Save(_, _)));
                assert_connection_pending(&mut client).await;
                stop.send_replace(true);
                running.handle.request_stop();
                running.task.await.unwrap();
                server.await.unwrap();
                assert_empty_close(&mut client).await;
                request.result.send(Ok(String::new())).unwrap();
            }),
        )
        .await
        .expect("owners waited for a pending host operation during stop");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn queued_completion_is_dropped_when_core_owner_stops() {
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                let (host, mut requests) = controlled_host();
                let (owner, handle) = test_core(host).await;
                handle.request_stop();
                let queued_action = handle.handle_action_with_completion(Action::Execute {
                    command: "never-launched".into(),
                });
                let queued_save = handle.save_layout();
                let queued_apply = handle.apply_layout();
                let (stream, mut client) = connection_pair().await;
                let connection = tokio::spawn(handle_connection(stream, Arc::default(), handle));
                client
                    .write_all(b"{\"type\":\"action\",\"action\":{\"type\":\"execute\",\"command\":\"never-launched\"}}\n")
                    .await
                    .unwrap();
                assert_connection_pending(&mut client).await;
                owner.run().await;
                for result in [queued_action.await, queued_save.await, queued_apply.await] {
                    assert_eq!(result.unwrap_err().to_string(), "application stopped");
                }
                assert_empty_close(&mut client).await;
                connection.await.unwrap().unwrap();
                assert!(
                    requests.try_recv().is_err(),
                    "stopped Core executed queued work"
                );
            }),
        )
        .await
        .expect("Core stop did not drop queued completions");
    }
}
