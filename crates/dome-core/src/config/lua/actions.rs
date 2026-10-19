use std::cell::RefCell;
use std::process::Output;
use std::rc::{Rc, Weak};

use tokio::time::Instant;

use crate::action::{
    Action, FocusTarget, MasterTarget, MonitorTarget, MoveTarget, TabDirection, ToggleTarget,
};
use crate::core::{Hub, TilingAction};
use crate::dome::PublicationRequester;

pub(super) fn build_actions<U: crate::UnitKind>(
    lua: &mlua::Lua,
    owner: Weak<RefCell<Hub<U>>>,
    publication_requester: PublicationRequester<U>,
) -> mlua::Result<mlua::Table> {
    let actions = lua.create_table()?;
    for (name, descriptor) in LUA_TILING_ACTIONS {
        let owner = owner.clone();
        let publication_requester = publication_requester.clone();
        match descriptor {
            TilingActionDescriptor::Fixed(action) => {
                let action = tiling_action(&action);
                actions.set(
                    name,
                    lua.create_function(move |lua, ()| {
                        mutate(lua, &owner, &publication_requester, |hub| {
                            hub.handle_tiling_action(action.clone(), Instant::now());
                        })
                    })?,
                )?;
            }
            TilingActionDescriptor::Named(make) => {
                actions.set(
                    name,
                    lua.create_function(move |lua, name: String| {
                        let action = tiling_action(&make(name));
                        mutate(lua, &owner, &publication_requester, |hub| {
                            hub.handle_tiling_action(action, Instant::now());
                        })
                    })?,
                )?;
            }
        }
    }
    let close_owner = owner.clone();
    let close_publication_requester = publication_requester.clone();
    actions.set(
        "close",
        lua.create_function(move |lua, ()| {
            mutate(
                lua,
                &close_owner,
                &close_publication_requester,
                Hub::close_focused_window,
            )
        })?,
    )?;
    let exit_owner = owner.clone();
    actions.set(
        "exit",
        lua.create_function(move |lua, ()| read(lua, &exit_owner, Hub::exit))?,
    )?;
    let mode_owner = owner.clone();
    let mode_publication_requester = publication_requester.clone();
    actions.set(
        "mode",
        lua.create_function(move |lua, name: String| {
            mutate(lua, &mode_owner, &mode_publication_requester, |hub| {
                hub.switch_mode(&name)
            })
        })?,
    )?;
    let save_owner = owner.clone();
    actions.set(
        "save_layout",
        lua.create_function(move |lua, ()| {
            let completion = read(lua, &save_owner, Hub::save_layout)?;
            lua.create_userdata(super::task::Task::new(async move {
                completion.await.map_err(mlua::Error::external)
            }))
        })?,
    )?;
    let apply_owner = owner.clone();
    actions.set(
        "apply_layout",
        lua.create_function(move |lua, ()| {
            let continuation = read(lua, &apply_owner, |hub| {
                hub.begin_apply_layout(apply_owner.clone())
            })?;
            let completion = tokio::task::spawn_local(continuation);
            lua.create_userdata(super::task::Task::new(async move {
                completion
                    .await
                    .map_err(mlua::Error::external)?
                    .map_err(mlua::Error::external)
            }))
        })?,
    )?;
    actions.set(
        "execute",
        lua.create_function(move |lua, command: String| {
            let running_owner = owner
                .upgrade()
                .ok_or_else(|| mlua::Error::runtime("Dome has stopped"))?;
            let hub = running_owner
                .try_borrow()
                .map_err(|error| super::caller_error(lua, &error.to_string()))?;
            let completion = hub.execute(&command);
            drop(hub);
            lua.create_userdata(super::task::Task::new(async move {
                let output = completion.await.map_err(mlua::Error::external)?;
                Ok(CommandOutput(output))
            }))
        })?,
    )?;
    Ok(actions)
}

fn running<U: crate::UnitKind>(
    lua: &mlua::Lua,
    owner: &Weak<RefCell<Hub<U>>>,
) -> mlua::Result<Rc<RefCell<Hub<U>>>> {
    owner
        .upgrade()
        .ok_or_else(|| super::caller_error(lua, "Dome has stopped"))
}

fn mutate<U: crate::UnitKind>(
    lua: &mlua::Lua,
    owner: &Weak<RefCell<Hub<U>>>,
    publication_requester: &PublicationRequester<U>,
    operation: impl FnOnce(&mut Hub<U>),
) -> mlua::Result<()> {
    let owner = running(lua, owner)?;
    let mut hub = owner
        .try_borrow_mut()
        .map_err(|error| super::caller_error(lua, &error.to_string()))?;
    operation(&mut hub);
    drop(hub);
    publication_requester.request();
    Ok(())
}

fn read<U: crate::UnitKind, Value>(
    lua: &mlua::Lua,
    owner: &Weak<RefCell<Hub<U>>>,
    operation: impl FnOnce(&Hub<U>) -> Value,
) -> mlua::Result<Value> {
    let owner = running(lua, owner)?;
    let hub = owner
        .try_borrow()
        .map_err(|error| super::caller_error(lua, &error.to_string()))?;
    Ok(operation(&hub))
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

fn tiling_action(action: &Action) -> TilingAction {
    TilingAction::from_action(action).expect("Lua tiling verbs name tiling actions")
}

enum TilingActionDescriptor {
    Fixed(Action),
    Named(fn(String) -> Action),
}

#[cfg(test)]
mod tests;

/// Each name must be its command-line command name with every hyphen replaced by
/// an underscore.
const LUA_TILING_ACTIONS: [(&str, TilingActionDescriptor); 32] = [
    (
        "focus_left",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Left,
        }),
    ),
    (
        "focus_right",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Right,
        }),
    ),
    (
        "focus_up",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Up,
        }),
    ),
    (
        "focus_down",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Down,
        }),
    ),
    (
        "focus_parent",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Parent,
        }),
    ),
    (
        "focus_tab_next",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        }),
    ),
    (
        "focus_tab_prev",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Prev,
            },
        }),
    ),
    (
        "focus_monitor_left",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Left,
            },
        }),
    ),
    (
        "focus_monitor_right",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Right,
            },
        }),
    ),
    (
        "focus_monitor_up",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Up,
            },
        }),
    ),
    (
        "focus_monitor_down",
        TilingActionDescriptor::Fixed(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Down,
            },
        }),
    ),
    (
        "move_left",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Left,
        }),
    ),
    (
        "move_right",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Right,
        }),
    ),
    (
        "move_up",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Up,
        }),
    ),
    (
        "move_down",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Down,
        }),
    ),
    (
        "move_to_monitor_left",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Left,
            },
        }),
    ),
    (
        "move_to_monitor_right",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Right,
            },
        }),
    ),
    (
        "move_to_monitor_up",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Up,
            },
        }),
    ),
    (
        "move_to_monitor_down",
        TilingActionDescriptor::Fixed(Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Down,
            },
        }),
    ),
    (
        "toggle_split",
        TilingActionDescriptor::Fixed(Action::Toggle {
            target: ToggleTarget::Spawn,
        }),
    ),
    (
        "rotate",
        TilingActionDescriptor::Fixed(Action::Toggle {
            target: ToggleTarget::Direction,
        }),
    ),
    (
        "toggle_tabbed",
        TilingActionDescriptor::Fixed(Action::Toggle {
            target: ToggleTarget::Layout,
        }),
    ),
    (
        "toggle_float",
        TilingActionDescriptor::Fixed(Action::Toggle {
            target: ToggleTarget::Float,
        }),
    ),
    (
        "toggle_fullscreen",
        TilingActionDescriptor::Fixed(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        }),
    ),
    ("grow", TilingActionDescriptor::Fixed(Action::Grow)),
    ("shrink", TilingActionDescriptor::Fixed(Action::Shrink)),
    (
        "increase_master_count",
        TilingActionDescriptor::Fixed(Action::Master {
            target: MasterTarget::More,
        }),
    ),
    (
        "decrease_master_count",
        TilingActionDescriptor::Fixed(Action::Master {
            target: MasterTarget::Fewer,
        }),
    ),
    (
        "focus_workspace",
        TilingActionDescriptor::Named(|name| Action::Focus {
            target: FocusTarget::Workspace {
                name,
                monitor: None,
            },
        }),
    ),
    (
        "move_to_workspace",
        TilingActionDescriptor::Named(|name| Action::Move {
            target: MoveTarget::Workspace {
                name,
                monitor: None,
            },
        }),
    ),
    (
        "focus_monitor",
        TilingActionDescriptor::Named(|name| Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name(name),
            },
        }),
    ),
    (
        "move_to_monitor",
        TilingActionDescriptor::Named(|name| Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Name(name),
            },
        }),
    ),
];
