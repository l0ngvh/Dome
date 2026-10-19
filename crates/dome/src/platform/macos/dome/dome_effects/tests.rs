use std::cell::RefCell;
use std::process::Output;
use std::rc::Rc;

use dome_core::test_harness::{TestEffects, TestOwner};
use dome_core::{Logical, MonitorHandle, PixelRect, ReportedMonitor};

fn primary_monitor() -> ReportedMonitor<Logical> {
    ReportedMonitor {
        handle: MonitorHandle::new(10),
        device_name: "Primary".into(),
        bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
        work_area: PixelRect::new(0, 20, 1200, 780),
        scale: Some(2.0),
        cg_display_id: Some(10),
        gdi_device: None,
    }
}

async fn owner_with_source(source: &str, effects: Rc<RefCell<TestEffects>>) -> TestOwner<Logical> {
    effects
        .borrow_mut()
        .files
        .insert("config.lua".into(), source.into());
    let monitor = primary_monitor();
    let mut owner = TestOwner::new(
        "config.lua".into(),
        "layout.lua".into(),
        vec![monitor.clone()],
        monitor.handle,
        effects,
    )
    .await
    .unwrap();
    owner.start().await;
    owner
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn lua_execute_preserves_output_bytes_exit_code_and_signal() {
    use std::os::unix::process::ExitStatusExt;

    tokio::task::LocalSet::new()
        .run_until(async {
            let effects = Rc::new(RefCell::new(TestEffects::default()));
            let code = effects.borrow_mut().hold_execute();
            code.send(Ok(Output {
                status: std::process::ExitStatus::from_raw(7 << 8),
                stdout: vec![65, 0, 255, 66],
                stderr: vec![69, 0, 254, 82],
            }))
            .unwrap();
            let signal = effects.borrow_mut().hold_execute();
            signal
                .send(Ok(Output {
                    status: std::process::ExitStatus::from_raw(15),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                }))
                .unwrap();
            let mut owner = owner_with_source(
                r#"return { keymaps = { main = { x = function(actions)
                    local output = actions.execute('controlled-code'):await()
                    assert(output.stdout == string.char(65, 0, 255, 66))
                    assert(output.stderr == string.char(69, 0, 254, 82))
                    assert(output.status.code == 7 and output.status.signal == nil)
                    local signaled = actions.execute('controlled-signal'):await()
                    assert(signaled.status.code == nil and signaled.status.signal == 15)
                    actions.focus_workspace('command-finished')
                end } } }"#,
                effects.clone(),
            )
            .await;

            owner
                .handle()
                .run_binding("main".into(), "x".parse().unwrap());
            let updates = owner.step().await;
            let state = &updates.last().unwrap().state;
            assert!(state.workspaces.iter().any(|workspace| {
                workspace.id == state.focused_workspace && workspace.name == "command-finished"
            }));
            assert_eq!(
                effects.borrow().executed,
                ["controlled-code", "controlled-signal"]
            );
            owner.stop().await;
        })
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn lua_execute_invalid_command_is_catchable_and_later_valid_action_continues() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let effects = Rc::new(RefCell::new(TestEffects::default()));
            let invalid = effects.borrow_mut().hold_execute();
            invalid
                .send(Err(anyhow::anyhow!("CString command contains a NUL byte")))
                .unwrap();
            let valid = effects.borrow_mut().hold_execute();
            valid
                .send(Ok(Output {
                    status: std::process::ExitStatus::default(),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                }))
                .unwrap();
            let mut owner = owner_with_source(
                r#"return { keymaps = { main = { x = function(actions)
                    local ok, failure = pcall(function()
                        actions.execute(string.char(0)):await()
                    end)
                    assert(not ok and string.find(tostring(failure), 'CString command'))
                    assert(actions.execute('valid'):await().status.code == 0)
                    actions.focus_workspace('after-command')
                end } } }"#,
                effects.clone(),
            )
            .await;

            owner
                .handle()
                .run_binding("main".into(), "x".parse().unwrap());
            let updates = owner.step().await;
            let state = &updates.last().unwrap().state;
            assert!(state.workspaces.iter().any(|workspace| {
                workspace.id == state.focused_workspace && workspace.name == "after-command"
            }));
            assert_eq!(effects.borrow().executed, ["\0", "valid"]);
            owner.stop().await;
        })
        .await;
}
