use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dome_core::{Dome, Logical, MonitorHandle, PixelRect, ReportedMonitor};
use futures::StreamExt;

use super::platform_operations;
use crate::config::LogLevel;
use crate::logging::Logger;
use crate::platform::keymap::{KeymapPublisher, KeymapView};
use crate::platform::macos::EventSender;
use crate::platform::macos::dispatcher::Dispatcher;

struct NoLogReload;
impl Logger for NoLogReload {
    fn set_level(&self, _: LogLevel) {}
}

#[tokio::test(flavor = "current_thread")]
async fn lua_execute_preserves_output_bytes_exit_code_and_signal() {
    tokio::task::LocalSet::new()
        .run_until(async {
            tokio::time::timeout(Duration::from_secs(10), async {
                let directory = tempfile::tempdir().unwrap();
                let config = directory.path().join("config.lua");
                std::fs::write(&config, r#"return { keymaps = { main = { x = function(actions)
                    local output = actions.execute([[printf 'A\000\377B'; printf 'E\000\376R' >&2; exit 7]]):await()
                    assert(output.stdout == string.char(65, 0, 255, 66))
                    assert(output.stderr == string.char(69, 0, 254, 82))
                    assert(output.status.code == 7 and output.status.signal == nil)
                    local signal = actions.execute('kill -TERM $$'):await()
                    assert(signal.status.code == nil and signal.status.signal == 15)
                    actions.focus_workspace('command-finished')
                end } } }"#).unwrap();
                let (commands, _command_receiver) = EventSender::channel();
                let mut operations = platform_operations(
                    Arc::new(Dispatcher::new()),
                    commands,
                    Rc::new(NoLogReload),
                    None,
                );
                operations.sync_login_item = Box::new(|_| {});
                let monitor = MonitorHandle::new(10);
                let (keymaps, _keymap_receiver) = std::sync::mpsc::channel();
                let (mut core, handle) = Dome::<Logical>::new(
                    config.to_str().unwrap().into(),
                    directory.path().join("layout.lua").to_str().unwrap().into(),
                    vec![ReportedMonitor {
                        handle: monitor,
                        device_name: "Primary".into(),
                        bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
                        work_area: PixelRect::new(0, 20, 1200, 780),
                        scale: Some(2.0),
                        cg_display_id: Some(10),
                        gdi_device: None,
                    }],
                    monitor,
                    operations,
                    Box::new(KeymapPublisher::new(KeymapView::new(), keymaps)),
                ).await.unwrap();
                let mut publications = core.subscribe().boxed();
                let running = tokio::task::spawn_local(core.run());
                handle.run_binding("main".into(), "x".parse().unwrap());
                loop {
                    let update = publications.next().await.unwrap();
                    if update.state.workspaces.iter().any(|workspace| {
                        workspace.id == update.state.focused_workspace
                            && workspace.name == "command-finished"
                    }) {
                        break;
                    }
                }
                handle.request_stop();
                running.await.unwrap();
            })
            .await
            .expect("Lua byte, status and signal assertions did not complete");
        })
        .await;
}
