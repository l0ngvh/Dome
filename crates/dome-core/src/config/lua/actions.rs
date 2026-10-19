use std::cell::RefCell;
use std::process::Output;
use std::rc::Weak;

use crate::UnitKind;
use crate::action::{
    Action, FocusTarget, MasterTarget, MonitorTarget, MoveTarget, TabDirection, ToggleTarget,
};
use crate::state::DomeState;

pub(super) fn build_actions<U: UnitKind>(
    lua: &mlua::Lua,
    owner: Weak<RefCell<DomeState<U>>>,
) -> mlua::Result<mlua::Table> {
    let actions = lua.create_table()?;
    for (name, action) in NO_ARG {
        let owner = owner.clone();
        actions.set(
            name,
            lua.create_function(move |lua, ()| {
                mutate(lua, &owner, |core| {
                    core.handle_action(&action, tokio::time::Instant::now().into_std())
                })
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
        let owner = owner.clone();
        actions.set(
            name,
            lua.create_function(move |lua, name: String| {
                mutate(lua, &owner, |core| {
                    core.handle_action(&make(name), tokio::time::Instant::now().into_std())
                })
            })?,
        )?;
    }
    for (name, action) in [("close", Action::Close), ("exit", Action::Exit)] {
        let owner = owner.clone();
        actions.set(
            name,
            lua.create_function(move |lua, ()| {
                mutate(lua, &owner, |core| {
                    core.handle_action(&action, tokio::time::Instant::now().into_std())
                })
            })?,
        )?;
    }
    let mode_owner = owner.clone();
    actions.set(
        "mode",
        lua.create_function(move |lua, name: String| {
            mutate(lua, &mode_owner, |core| {
                core.handle_action(
                    &Action::Mode { name },
                    tokio::time::Instant::now().into_std(),
                )
            })
        })?,
    )?;
    actions.set(
        "execute",
        lua.create_function(move |lua, command: String| {
            let completion = {
                let owner = owner
                    .upgrade()
                    .ok_or_else(|| mlua::Error::runtime("Dome has stopped"))?;
                owner.borrow().execute(&command)
            };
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

fn mutate<U: UnitKind>(
    lua: &mlua::Lua,
    owner: &Weak<RefCell<DomeState<U>>>,
    operation: impl FnOnce(&mut DomeState<U>) -> anyhow::Result<()>,
) -> mlua::Result<()> {
    let result = {
        let owner = owner
            .upgrade()
            .ok_or_else(|| mlua::Error::runtime("Dome has stopped"))?;
        let mut core = owner.borrow_mut();
        operation(&mut core)
    };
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
