//! Lua-only tests: the real LuaRuntime runs bindings against a target that
//! records each call, so no Core is involved.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::process::Output;
use std::rc::Rc;

use futures::FutureExt;
use futures::future::LocalBoxFuture;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::action::{
    Action, FocusTarget, MasterTarget, MonitorTarget, MoveTarget, TabDirection, ToggleTarget,
};
use crate::config::{ActionTarget, Keystroke, LuaRuntime};
use crate::core::TilingAction;

#[derive(Debug, PartialEq)]
enum Call {
    Tiling(TilingAction),
    Close,
    Exit,
    SwitchMode(String),
    Execute(String),
}

/// Records every call a binding makes. Each command stays running until the
/// test finishes it.
#[derive(Default)]
struct RecordingTarget {
    calls: RefCell<Vec<Call>>,
    running: RefCell<Vec<(String, oneshot::Sender<anyhow::Result<Output>>)>>,
}

impl RecordingTarget {
    fn record(&self, call: Call) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }

    fn take_calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.calls.borrow_mut())
    }

    fn finish(&self, command: &str) {
        let mut running = self.running.borrow_mut();
        let index = running
            .iter()
            .position(|(running, _)| running == command)
            .expect("the command is running");
        let (_, finish) = running.remove(index);
        let output = Output {
            status: std::process::ExitStatus::default(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        finish
            .send(Ok(output))
            .expect("the binding awaits the command");
    }
}

impl ActionTarget for RecordingTarget {
    fn handle_tiling_action(&self, action: TilingAction, _now: Instant) -> anyhow::Result<()> {
        self.record(Call::Tiling(action))
    }

    fn close(&self) -> anyhow::Result<()> {
        self.record(Call::Close)
    }

    fn exit(&self) -> anyhow::Result<()> {
        self.record(Call::Exit)
    }

    fn switch_mode(&self, name: &str) -> anyhow::Result<()> {
        self.record(Call::SwitchMode(name.to_owned()))
    }

    fn execute(
        &self,
        command: &str,
    ) -> anyhow::Result<LocalBoxFuture<'static, anyhow::Result<Output>>> {
        self.record(Call::Execute(command.to_owned()))?;
        let (finish, finished) = oneshot::channel();
        self.running.borrow_mut().push((command.to_owned(), finish));
        Ok(Box::pin(async move {
            finished
                .await
                .map_err(|_| anyhow::anyhow!("the test dropped the command"))?
        }))
    }
}

fn bound(config: &str) -> (LuaRuntime, Rc<RecordingTarget>) {
    let (mut runtime, _) = futures::executor::block_on(LuaRuntime::load(
        "config.lua".to_owned(),
        "layout.lua".to_owned(),
        Ok(config.to_owned()),
    ))
    .expect("the test config loads");
    let target = Rc::new(RecordingTarget::default());
    runtime
        .bind_actions(target.clone())
        .expect("the actions bind");
    (runtime, target)
}

fn keystroke(text: &str) -> Keystroke {
    text.parse().expect("the test keystroke parses")
}

fn tiling(action: &Action) -> Call {
    Call::Tiling(TilingAction::from_action(action).expect("the test names a tiling action"))
}

#[test]
fn each_tiling_verb_calls_its_typed_action() {
    for (call, command) in verbs() {
        let (runtime, target) = bound(&format!(
            "return {{ keymaps = {{ main = {{ x = function(a) a.{call} end }} }} }}"
        ));
        let finished = runtime
            .run_binding("main", &keystroke("x"))
            .now_or_never()
            .expect("the binding never awaits");
        assert!(finished.is_ok(), "{call}: {finished:?}");
        assert_eq!(target.take_calls(), [tiling(&command)], "{call}");
    }
}

#[test]
fn awaited_execute_holds_later_actions_until_the_command_finishes() {
    let (runtime, target) = bound(
        "return { keymaps = { main = { x = function(a)
            a.focus_left()
            a.execute('build'):await()
            a.focus_right()
        end } } }",
    );
    let mut binding = runtime.run_binding("main", &keystroke("x"));
    assert!(binding.as_mut().now_or_never().is_none());
    let focus_left = tiling(&Action::Focus {
        target: FocusTarget::Left,
    });
    assert_eq!(
        target.take_calls(),
        [focus_left, Call::Execute("build".to_owned())]
    );

    target.finish("build");
    let finished = binding
        .as_mut()
        .now_or_never()
        .expect("the binding finishes after the command");
    assert!(finished.is_ok(), "{finished:?}");
    let focus_right = tiling(&Action::Focus {
        target: FocusTarget::Right,
    });
    assert_eq!(target.take_calls(), [focus_right]);
}

#[test]
fn close_exit_and_mode_reach_the_target() {
    let (runtime, target) = bound(
        "return { keymaps = { main = { x = function(a)
            a.close()
            a.mode('resize')
            a.exit()
        end } } }",
    );
    let finished = runtime
        .run_binding("main", &keystroke("x"))
        .now_or_never()
        .expect("the binding never awaits");
    assert!(finished.is_ok(), "{finished:?}");
    assert_eq!(
        target.take_calls(),
        [
            Call::Close,
            Call::SwitchMode("resize".to_owned()),
            Call::Exit
        ]
    );
}

/// Runs a binding that never awaits and fails the test on a Lua error.
fn run(runtime: &LuaRuntime, mode: &str, text: &str) {
    let finished = runtime
        .run_binding(mode, &keystroke(text))
        .now_or_never()
        .expect("the binding never awaits");
    assert!(finished.is_ok(), "{mode} {text}: {finished:?}");
}

#[test]
fn same_key_in_two_modes_runs_each_modes_binding() {
    let (runtime, target) = bound(
        "return { keymaps = {
            main = { x = function(a) a.execute('main command') end },
            resize = { x = function(a) a.execute('resize command') end },
        } }",
    );
    run(&runtime, "main", "x");
    run(&runtime, "resize", "x");
    assert_eq!(
        target.take_calls(),
        [
            Call::Execute("main command".to_owned()),
            Call::Execute("resize command".to_owned()),
        ]
    );
}

#[test]
fn edited_defaults_run_only_the_edited_bindings() {
    let (runtime, target) = bound(
        "local config = dome.defaults()
        config.keymaps.main[Meta + 'x'] = function(a) a.execute('added') end
        config.keymaps.main[Alt + 'h'] = function(a) a.execute('replaced') end
        config.keymaps.main[Alt + 'l'] = nil
        return { keymaps = config.keymaps }",
    );
    run(&runtime, "main", "alt+l");
    run(&runtime, "main", "alt+h");
    run(&runtime, "main", "meta+x");
    assert_eq!(
        target.take_calls(),
        [
            Call::Execute("replaced".to_owned()),
            Call::Execute("added".to_owned()),
        ]
    );
}

#[test]
fn binding_reads_value_captured_from_returned_table() {
    let (runtime, target) = bound(
        "local config = { terminal = 'wt' }
        config.keymaps = { main = { x = function(a) a.execute(config.terminal) end } }
        return config",
    );
    run(&runtime, "main", "x");
    assert_eq!(target.take_calls(), [Call::Execute("wt".to_owned())]);
}

#[test]
fn actions_kept_from_an_earlier_binding_still_reach_the_target() {
    let (runtime, target) = bound(
        "local retained
        return { keymaps = { main = {
            s = function(actions) retained = actions end,
            x = function() retained.focus_left() end,
        } } }",
    );
    run(&runtime, "main", "s");
    run(&runtime, "main", "x");
    let focus_left = tiling(&Action::Focus {
        target: FocusTarget::Left,
    });
    assert_eq!(target.take_calls(), [focus_left]);
}

const META_LUA: &str = include_str!("../../../../../../resources/dome.meta.lua");

#[test]
fn actions_table_has_exactly_the_names_the_type_stub_lists() {
    let stub: BTreeSet<&str> = META_LUA
        .lines()
        .skip_while(|line| *line != "---@class dome.Actions")
        .skip(1)
        .take_while(|line| line.starts_with("---@field "))
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    let (runtime, target) = bound(
        "return { keymaps = { main = { x = function(actions)
            local names = {}
            for name in pairs(actions) do
                table.insert(names, name)
            end
            table.sort(names)
            actions.execute(table.concat(names, ','))
        end } } }",
    );
    run(&runtime, "main", "x");
    let expected = stub.into_iter().collect::<Vec<_>>().join(",");
    assert_eq!(target.take_calls(), [Call::Execute(expected)]);
}

fn verbs() -> [(&'static str, Action); 32] {
    [
        (
            "focus_left()",
            Action::Focus {
                target: FocusTarget::Left,
            },
        ),
        (
            "focus_right()",
            Action::Focus {
                target: FocusTarget::Right,
            },
        ),
        (
            "focus_up()",
            Action::Focus {
                target: FocusTarget::Up,
            },
        ),
        (
            "focus_down()",
            Action::Focus {
                target: FocusTarget::Down,
            },
        ),
        (
            "focus_parent()",
            Action::Focus {
                target: FocusTarget::Parent,
            },
        ),
        (
            "focus_tab_next()",
            Action::Focus {
                target: FocusTarget::Tab {
                    direction: TabDirection::Next,
                },
            },
        ),
        (
            "focus_tab_prev()",
            Action::Focus {
                target: FocusTarget::Tab {
                    direction: TabDirection::Prev,
                },
            },
        ),
        (
            "focus_monitor_left()",
            Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Left,
                },
            },
        ),
        (
            "focus_monitor_right()",
            Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Right,
                },
            },
        ),
        (
            "focus_monitor_up()",
            Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Up,
                },
            },
        ),
        (
            "focus_monitor_down()",
            Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Down,
                },
            },
        ),
        (
            "move_left()",
            Action::Move {
                target: MoveTarget::Left,
            },
        ),
        (
            "move_right()",
            Action::Move {
                target: MoveTarget::Right,
            },
        ),
        (
            "move_up()",
            Action::Move {
                target: MoveTarget::Up,
            },
        ),
        (
            "move_down()",
            Action::Move {
                target: MoveTarget::Down,
            },
        ),
        (
            "move_to_monitor_left()",
            Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Left,
                },
            },
        ),
        (
            "move_to_monitor_right()",
            Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Right,
                },
            },
        ),
        (
            "move_to_monitor_up()",
            Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Up,
                },
            },
        ),
        (
            "move_to_monitor_down()",
            Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Down,
                },
            },
        ),
        (
            "toggle_split()",
            Action::Toggle {
                target: ToggleTarget::Spawn,
            },
        ),
        (
            "rotate()",
            Action::Toggle {
                target: ToggleTarget::Direction,
            },
        ),
        (
            "toggle_tabbed()",
            Action::Toggle {
                target: ToggleTarget::Layout,
            },
        ),
        (
            "toggle_float()",
            Action::Toggle {
                target: ToggleTarget::Float,
            },
        ),
        (
            "toggle_fullscreen()",
            Action::Toggle {
                target: ToggleTarget::Fullscreen,
            },
        ),
        ("grow()", Action::Grow),
        ("shrink()", Action::Shrink),
        (
            "increase_master_count()",
            Action::Master {
                target: MasterTarget::More,
            },
        ),
        (
            "decrease_master_count()",
            Action::Master {
                target: MasterTarget::Fewer,
            },
        ),
        (
            "focus_workspace('1')",
            Action::Focus {
                target: FocusTarget::Workspace {
                    name: "1".into(),
                    monitor: None,
                },
            },
        ),
        (
            "move_to_workspace('1')",
            Action::Move {
                target: MoveTarget::Workspace {
                    name: "1".into(),
                    monitor: None,
                },
            },
        ),
        (
            "focus_monitor('east')",
            Action::Focus {
                target: FocusTarget::Monitor {
                    target: MonitorTarget::Name("east".into()),
                },
            },
        ),
        (
            "move_to_monitor('east')",
            Action::Move {
                target: MoveTarget::Monitor {
                    target: MonitorTarget::Name("east".into()),
                },
            },
        ),
    ]
}
