use super::*;
use crate::action::{IpcMessage, Query, ToggleTarget};
use dome_ipc::response::Response;
use interprocess::local_socket::{
    GenericFilePath, ListenerOptions, Name, ToFsName, tokio::Stream, traits::tokio::Stream as _,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Pipe {
    name: Name<'static>,
    serving: tokio::task::JoinHandle<()>,
}

impl Pipe {
    fn new(application: &mut ApplicationFixture) -> Self {
        let suffix = application
            .directory
            .path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        let name = format!(r"\\.\pipe\dome-application-{}-{suffix}", std::process::id())
            .to_fs_name::<GenericFilePath>()
            .unwrap();
        let listener = ListenerOptions::new()
            .name(name.clone())
            .create_tokio()
            .unwrap();
        let ipc_receiver = application
            .ipc_update_receiver
            .take()
            .expect("IPC receiver already taken");
        let ipc_core_handle = application.ipc_core_handle.clone();
        let (_stop_sender, stop) = crate::ipc::tests::test_stop();
        let serving = tokio::spawn(crate::ipc::run_ipc(
            listener,
            ipc_receiver,
            ipc_core_handle,
            stop,
        ));
        Self { name, serving }
    }

    async fn connect(&self) -> Stream {
        Stream::connect(self.name.clone()).await.unwrap()
    }

    async fn bytes(&self, bytes: &[u8]) -> Vec<u8> {
        let mut client = self.connect().await;
        client.write_all(bytes).await.unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        response
    }

    async fn message(&self, message: &IpcMessage) -> Vec<u8> {
        let mut bytes = serde_json::to_vec(message).unwrap();
        bytes.push(b'\n');
        self.bytes(&bytes).await
    }

    async fn query(&self, query: Query) -> serde_json::Value {
        let response = self.message(&IpcMessage::Query { query }).await;
        assert_eq!(response.last(), Some(&b'\n'));
        serde_json::from_slice::<Response>(&response)
            .unwrap()
            .into_data()
    }

    async fn wait_for_query(
        &self,
        query: Query,
        effect: &str,
        observed: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let response = self.query(query.clone()).await;
                if observed(&response) {
                    return response;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("did not observe {effect}"))
    }

    async fn stop(&mut self) {
        self.serving.abort();
        assert!((&mut self.serving).await.unwrap_err().is_cancelled());
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn named_pipe_isolates_invalid_and_incomplete_clients_from_queries_and_actions() {
    tokio::time::resume();
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.workspace("home").await;
        let id = application.window("socket window").await;
        let mut pipe = Pipe::new(&mut application);
        let mut incomplete = pipe.connect().await;
        incomplete.write_all(b"{\"type\":").await.unwrap();
        let baseline = pipe
            .wait_for_query(Query::Workspaces, "initial IPC workspace state", |value| {
                value
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|workspace| workspace["name"] == "home" && workspace["is_focused"] == true)
            })
            .await;
        assert!(!baseline.as_array().unwrap().is_empty());
        for invalid in [
            b"not json\n".to_vec(),
            b"\n".to_vec(),
            vec![0xff, b'\n'],
            b"{\"type\":\"unknown\"}\n".to_vec(),
            vec![b'x'; 64 * 1024 + 1],
        ] {
            assert!(pipe.bytes(&invalid).await.is_empty());
            assert_eq!(pipe.query(Query::Workspaces).await, baseline);
            assert_eq!(application.windows.frame(id), AREA);
        }
        assert!(
            pipe.message(&IpcMessage::Action {
                action: workspace_action("away")
            })
            .await
            .is_empty()
        );
        application
            .wait_for(
                "IPC workspace action hides native window",
                |application, _| {
                    application.windows.frame(id).x()
                        == crate::platform::windows::window_server::handle::OFFSCREEN_POS
                },
            )
            .await;
        assert_eq!(
            application.windows.frame(id).x(),
            crate::platform::windows::window_server::handle::OFFSCREEN_POS
        );
        let workspaces = pipe
            .wait_for_query(
                Query::Workspaces,
                "IPC workspace action publication",
                |value| {
                    value.as_array().unwrap().iter().any(|workspace| {
                        workspace["name"] == "away" && workspace["is_focused"] == true
                    })
                },
            )
            .await;
        assert!(
            workspaces
                .as_array()
                .unwrap()
                .iter()
                .any(|workspace| workspace["name"] == "away" && workspace["is_focused"] == true)
        );
        assert!(
            pipe.message(&IpcMessage::Action {
                action: workspace_action("home")
            })
            .await
            .is_empty()
        );
        application.wait_for_frame(id, AREA).await;
        assert_eq!(application.windows.frame(id), AREA);
        let monitors = pipe.query(Query::Monitors).await;
        assert!(!monitors.as_array().unwrap().is_empty());
        application.minimize(id).await;
        let minimized = pipe
            .wait_for_query(
                Query::MinimizedWindows,
                "IPC minimized window publication",
                |value| !value.as_array().unwrap().is_empty(),
            )
            .await;
        assert!(!minimized.as_array().unwrap().is_empty());
        drop(incomplete);
        pipe.stop().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn named_pipe_save_change_apply_restores_real_layout_file_geometry_and_survives_invalid_file()
{
    tokio::time::resume();
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        application.workspace("home").await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        let before = [
            application.windows.frame(first),
            application.windows.frame(second),
        ];
        let mut pipe = Pipe::new(&mut application);
        assert!(pipe.message(&IpcMessage::SaveLayout).await.is_empty());
        let path = application.directory.path().join("layout.lua");
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("first") && saved.contains("second"));
        assert!(
            pipe.message(&IpcMessage::Action {
                action: Action::Toggle {
                    target: ToggleTarget::Direction
                }
            })
            .await
            .is_empty()
        );
        application
            .wait_for(
                "IPC direction action changes native geometry",
                |application, _| {
                    [
                        application.windows.frame(first),
                        application.windows.frame(second),
                    ] != before
                },
            )
            .await;
        assert_ne!(
            [
                application.windows.frame(first),
                application.windows.frame(second)
            ],
            before
        );
        assert!(pipe.message(&IpcMessage::ApplyLayout).await.is_empty());
        application
            .wait_for(
                "applied layout restores both native frames",
                |application, _| {
                    [
                        application.windows.frame(first),
                        application.windows.frame(second),
                    ] == before
                },
            )
            .await;
        assert_eq!(
            [
                application.windows.frame(first),
                application.windows.frame(second)
            ],
            before
        );
        std::fs::write(&path, "this is not Lua").unwrap();
        assert!(pipe.message(&IpcMessage::ApplyLayout).await.is_empty());
        assert_eq!(
            [
                application.windows.frame(first),
                application.windows.frame(second)
            ],
            before
        );
        let workspaces = pipe.query(Query::Workspaces).await;
        assert!(!workspaces.as_array().unwrap().is_empty());
        std::fs::write(&path, saved).unwrap();
        assert!(pipe.message(&IpcMessage::ApplyLayout).await.is_empty());
        assert_eq!(
            [
                application.windows.frame(first),
                application.windows.frame(second)
            ],
            before
        );
        pipe.stop().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn windows_command_result_reaches_lua_with_exact_bytes_status_and_catchable_spawn_error() {
    tokio::time::resume();
    bounded(async {
        let mut application = ApplicationFixture::new(
            r#"return { border_size = 0, keymaps = { main = { x = function(a)
                local result = a.execute([=[powershell.exe -NoLogo -NoProfile -NonInteractive -Command "[Console]::OpenStandardOutput().Write([byte[]](65,0,255),0,3); [Console]::OpenStandardError().Write([byte[]](66,128,0),0,3); exit 7"]=]):await()
                assert(result.stdout == string.char(65, 0, 255))
                assert(result.stderr == string.char(66, 128, 0))
                assert(result.status.code == 7 and result.status.signal == nil)
                local ok = pcall(function() a.execute('invalid\0command'):await() end)
                assert(not ok)
                local continued = a.execute('exit /b 0'):await()
                assert(continued.status.code == 0)
                a.focus_workspace('continued')
            end } } }"#,
            "return {}",
        )
        .await;
        application.workspace("home").await;
        let id = application.window("command window").await;
        application.core_handle.run_binding(
            "main".to_owned(),
            "x".parse().unwrap(),
        );
        application.wait_for("Lua command continuation and native hide", |application, inputs| {
            inputs.workspaces.iter().any(|workspace| {
                workspace.name == "continued" && workspace.is_focused
            }) && application.windows.frame(id).x()
                == crate::platform::windows::window_server::handle::OFFSCREEN_POS
        }).await;
        assert_eq!(
            application.windows.frame(id).x(),
            crate::platform::windows::window_server::handle::OFFSCREEN_POS
        );
        application.workspace("home").await;
        application.wait_for_frame(id, AREA).await;
        assert_eq!(application.windows.frame(id), AREA);
    })
    .await;
}
