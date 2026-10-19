use std::process::Output;
use std::rc::Rc;

use tokio::time::Instant;

use super::ActionTarget;
use crate::action::{
    Action, FocusTarget, MasterTarget, MonitorTarget, MoveTarget, TabDirection, ToggleTarget,
};
use crate::core::TilingAction;

#[cfg(test)]
mod tests;

pub(super) fn build_actions(
    lua: &mlua::Lua,
    target: Rc<dyn ActionTarget>,
) -> mlua::Result<mlua::Table> {
    // Lua calls these actions during a poll, which carries no time, so each
    // action reads the clock and passes the time to Core.
    let actions = lua.create_table()?;
    for (name, action) in NO_ARG {
        let target = target.clone();
        let action = tiling_action(&action);
        actions.set(
            name,
            lua.create_function(move |lua, ()| {
                applied(
                    lua,
                    target.handle_tiling_action(action.clone(), Instant::now()),
                )
            })?,
        )?;
    }
    for (name, make) in [
        (
            "focus_workspace",
            (|name| Action::Focus {
                target: FocusTarget::Workspace {
                    name,
                    monitor: None,
                },
            }) as fn(String) -> Action,
        ),
        ("move_to_workspace", |name| Action::Move {
            target: MoveTarget::Workspace {
                name,
                monitor: None,
            },
        }),
        ("focus_monitor", |name| Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name(name),
            },
        }),
        ("move_to_monitor", |name| Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Name(name),
            },
        }),
    ] {
        let target = target.clone();
        actions.set(
            name,
            lua.create_function(move |lua, name: String| {
                applied(
                    lua,
                    target.handle_tiling_action(tiling_action(&make(name)), Instant::now()),
                )
            })?,
        )?;
    }
    let close_target = target.clone();
    actions.set(
        "close",
        lua.create_function(move |lua, ()| applied(lua, close_target.close()))?,
    )?;
    let exit_target = target.clone();
    actions.set(
        "exit",
        lua.create_function(move |lua, ()| applied(lua, exit_target.exit()))?,
    )?;
    let mode_target = target.clone();
    actions.set(
        "mode",
        lua.create_function(move |lua, name: String| applied(lua, mode_target.switch_mode(&name)))?,
    )?;
    actions.set(
        "execute",
        lua.create_function(move |lua, command: String| {
            let completion = target
                .execute(&command)
                .map_err(|error| mlua::Error::runtime(error.to_string()))?;
            lua.create_userdata(super::task::Task::new(async move {
                let output = completion.await.map_err(mlua::Error::external)?;
                Ok(CommandOutput(output))
            }))
        })?,
    )?;
    Ok(actions)
}

struct CommandOutput(Output);

impl mlua::IntoLua for CommandOutput {
    fn into_lua(self, lua: &mlua::Lua) -> mlua::Result<mlua::Value> {
        let output = self.0;
        let status = lua.create_table()?;
        status.set("code", output.status.code())?;
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            status.set("signal", output.status.signal())?;
        }
        #[cfg(windows)]
        status.set("signal", mlua::Value::Nil)?;
        let result = lua.create_table()?;
        result.set("stdout", lua.create_string(&output.stdout)?)?;
        result.set("stderr", lua.create_string(&output.stderr)?)?;
        result.set("status", status)?;
        Ok(mlua::Value::Table(result))
    }
}

/// Every entry of [`NO_ARG`] and every action built from a name is a tiling
/// operation.
fn tiling_action(action: &Action) -> TilingAction {
    TilingAction::from_action(action).expect("Lua tiling verbs name tiling actions")
}

// The error names the config line that called the action.
fn applied(lua: &mlua::Lua, result: anyhow::Result<()>) -> mlua::Result<()> {
    result.map_err(|error| super::caller_error(lua, &error.to_string()))
}

/// Each name must be its CLI command name with every hyphen replaced by an
/// underscore.
const NO_ARG: [(&str, Action); 28] = [
    (
        "focus_left",
        Action::Focus {
            target: FocusTarget::Left,
        },
    ),
    (
        "focus_right",
        Action::Focus {
            target: FocusTarget::Right,
        },
    ),
    (
        "focus_up",
        Action::Focus {
            target: FocusTarget::Up,
        },
    ),
    (
        "focus_down",
        Action::Focus {
            target: FocusTarget::Down,
        },
    ),
    (
        "focus_parent",
        Action::Focus {
            target: FocusTarget::Parent,
        },
    ),
    (
        "focus_tab_next",
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
    ),
    (
        "focus_tab_prev",
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Prev,
            },
        },
    ),
    (
        "focus_monitor_left",
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Left,
            },
        },
    ),
    (
        "focus_monitor_right",
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Right,
            },
        },
    ),
    (
        "focus_monitor_up",
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Up,
            },
        },
    ),
    (
        "focus_monitor_down",
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Down,
            },
        },
    ),
    (
        "move_left",
        Action::Move {
            target: MoveTarget::Left,
        },
    ),
    (
        "move_right",
        Action::Move {
            target: MoveTarget::Right,
        },
    ),
    (
        "move_up",
        Action::Move {
            target: MoveTarget::Up,
        },
    ),
    (
        "move_down",
        Action::Move {
            target: MoveTarget::Down,
        },
    ),
    (
        "move_to_monitor_left",
        Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Left,
            },
        },
    ),
    (
        "move_to_monitor_right",
        Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Right,
            },
        },
    ),
    (
        "move_to_monitor_up",
        Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Up,
            },
        },
    ),
    (
        "move_to_monitor_down",
        Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Down,
            },
        },
    ),
    (
        "toggle_split",
        Action::Toggle {
            target: ToggleTarget::Spawn,
        },
    ),
    (
        "rotate",
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
    ),
    (
        "toggle_tabbed",
        Action::Toggle {
            target: ToggleTarget::Layout,
        },
    ),
    (
        "toggle_float",
        Action::Toggle {
            target: ToggleTarget::Float,
        },
    ),
    (
        "toggle_fullscreen",
        Action::Toggle {
            target: ToggleTarget::Fullscreen,
        },
    ),
    ("grow", Action::Grow),
    ("shrink", Action::Shrink),
    (
        "increase_master_count",
        Action::Master {
            target: MasterTarget::More,
        },
    ),
    (
        "decrease_master_count",
        Action::Master {
            target: MasterTarget::Fewer,
        },
    ),
];
