use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Weak;

use futures::future::LocalBoxFuture;

use super::{Config, Keystroke, LoadedConfig, ModalKeymaps};
use crate::core::Hub;
use crate::dome::PublicationRequester;
use crate::geometry::ReservedArea;

mod actions;
pub(crate) mod deserializer;
mod globals;
mod task;

pub(super) use globals::new_vm;

pub(crate) struct LuaRuntime {
    lua: mlua::Lua,
    keymaps: ModalKeymaps,
    reserved_area: mlua::Function,
    actions: Option<mlua::Table>,
}

impl LuaRuntime {
    pub(crate) fn load(
        config_path: String,
        source: anyhow::Result<String>,
    ) -> LocalBoxFuture<'static, anyhow::Result<(Self, Config)>> {
        Box::pin(async move {
            let lua = new_vm().map_err(|error| anyhow::anyhow!("{error}"))?;
            let loaded = LoadedConfig::load(&lua, &config_path, source).await?;
            Ok(Self::from_loaded(lua, loaded))
        })
    }

    pub(crate) fn bind_actions<U: crate::UnitKind>(
        &mut self,
        owner: Weak<RefCell<Hub<U>>>,
        publication_requester: PublicationRequester<U>,
    ) -> mlua::Result<()> {
        self.actions = Some(actions::build_actions(
            &self.lua,
            owner,
            publication_requester,
        )?);
        Ok(())
    }

    pub(crate) fn published_keymaps(&self) -> HashMap<String, HashSet<Keystroke>> {
        self.keymaps.bound_keystrokes()
    }

    pub(crate) fn run_binding(
        &self,
        keymap: &str,
        keystroke: &Keystroke,
    ) -> LocalBoxFuture<'static, mlua::Result<()>> {
        let binding = self
            .keymaps
            .modes
            .get(keymap)
            .and_then(|mode| mode.get(keystroke))
            .map(|function| Binding {
                lua: self.lua.clone(),
                function: function.clone(),
                actions: self.actions.clone().expect("installed runtime has actions"),
            });
        Box::pin(async move {
            let Some(binding) = binding else {
                return Ok(());
            };
            let result = binding
                .function
                .call_async::<()>(binding.actions.clone())
                .await;
            drop(binding.lua);
            result
        })
    }

    pub(crate) fn evaluate_reserved_areas(
        &self,
        names: Vec<String>,
    ) -> LocalBoxFuture<'static, Vec<(String, ReservedArea)>> {
        let lua = self.lua.clone();
        let function = self.reserved_area.clone();
        Box::pin(async move {
            let mut margins = Vec::with_capacity(names.len());
            for name in names {
                let returned = match lua.create_table().and_then(|table| {
                    table.set("name", name.clone())?;
                    Ok(table)
                }) {
                    Ok(table) => function.call_async::<mlua::Value>(table).await,
                    Err(error) => Err(error),
                };
                let margin = match returned {
                    Ok(mlua::Value::Nil) => ReservedArea::ZERO,
                    Ok(value) => {
                        deserializer::LoadContext::new()
                            .read("reserved_area", &value, || ReservedArea::ZERO)
                    }
                    Err(error) => {
                        tracing::warn!(monitor_name = %name, %error, "Reserved area callback failed, using default");
                        ReservedArea::ZERO
                    }
                };
                margins.push((name, margin));
            }
            drop(function);
            drop(lua);
            margins
        })
    }

    fn from_loaded(lua: mlua::Lua, loaded: LoadedConfig) -> (Self, Config) {
        (
            Self {
                lua,
                keymaps: loaded.keymaps,
                reserved_area: loaded.reserved_area,
                actions: None,
            },
            loaded.config,
        )
    }
}

pub(super) fn evaluate<T: deserializer::FromLuaValue>(
    lua: &mlua::Lua,
    name: &str,
    src: &str,
) -> mlua::Result<T> {
    let value: mlua::Value = lua.load(src).set_name(name).eval()?;
    T::from_lua_value(&value, &mut deserializer::LoadContext::new())
}

/// Builds an error located at the config line that called the running Rust
/// function, which Lua's `error` gives at level 2.
pub(super) fn caller_error(lua: &mlua::Lua, message: &str) -> mlua::Error {
    let raised = lua
        .globals()
        .get::<mlua::Function>("error")
        .and_then(|error| error.call::<()>((message, 2)));
    match raised {
        Err(error) => error,
        Ok(()) => mlua::Error::runtime(message),
    }
}

struct Binding {
    // Keeps the Lua VM alive, because `mlua::Function` and `mlua::Table` hold only weak
    // references to the VM.
    lua: mlua::Lua,
    function: mlua::Function,
    actions: mlua::Table,
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use tokio::sync::oneshot;

    use super::new_vm;
    use super::task::Task;

    struct DeferredText {
        conversions: Rc<Cell<usize>>,
        result: mlua::Result<String>,
    }

    impl mlua::IntoLua for DeferredText {
        fn into_lua(self, lua: &mlua::Lua) -> mlua::Result<mlua::Value> {
            self.conversions.set(self.conversions.get() + 1);
            self.result?.into_lua(lua)
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn generic_task_defers_conversion_and_rejects_pending_and_completed_reawaits() {
        let lua = new_vm().unwrap();
        let conversions = Rc::new(Cell::new(0));
        let result = DeferredText {
            conversions: conversions.clone(),
            result: Ok("ready".to_owned()),
        };
        let (release, released) = oneshot::channel();
        let task = Task::new(async move {
            released.await.map_err(mlua::Error::external)?;
            Ok(result)
        });
        lua.globals().set("task", task).unwrap();
        assert_eq!(conversions.get(), 0);
        let mut invocation = Box::pin(lua.load("return task:await()").eval_async::<String>());
        std::future::poll_fn(|context| {
            assert!(invocation.as_mut().poll(context).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        assert_eq!(conversions.get(), 0);
        let reject_repeated_await = lua
            .load(
                "local ok, message = pcall(function() task:await() end) \
                 assert(not ok and string.find(tostring(message), 'task already awaited'))",
            )
            .into_function()
            .unwrap();
        reject_repeated_await.call_async::<()>(()).await.unwrap();
        release.send(()).unwrap();
        assert_eq!(invocation.await.unwrap(), "ready");
        assert_eq!(conversions.get(), 1);
        reject_repeated_await.call_async::<()>(()).await.unwrap();
        assert_eq!(conversions.get(), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn generic_task_operation_and_conversion_errors_are_catchable() {
        let lua = new_vm().unwrap();
        let conversions = Rc::new(Cell::new(0));
        let result = DeferredText {
            conversions: conversions.clone(),
            result: Err(mlua::Error::runtime("conversion failed")),
        };
        for (completion, message, expected_conversions) in [
            (
                Err(mlua::Error::external(anyhow::anyhow!("operation failed"))),
                "operation failed",
                0,
            ),
            (Ok(result), "conversion failed", 1),
        ] {
            lua.globals()
                .set("task", Task::new(async move { completion }))
                .unwrap();
            let (success, error) = lua
                .load("return pcall(function() return task:await() end)")
                .eval_async::<(bool, mlua::Value)>()
                .await
                .unwrap();
            assert!(!success);
            assert!(error.to_string().unwrap().contains(message));
            assert_eq!(conversions.get(), expected_conversions);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn unit_task_yields_nil_and_rejects_reawait() {
        let lua = new_vm().unwrap();
        lua.globals()
            .set("task", Task::new(async { Ok(()) }))
            .unwrap();
        lua.load(
            "assert(task:await() == nil) \n             local ok, message = pcall(function() task:await() end) \n             assert(not ok and string.find(tostring(message), 'task already awaited'))",
        )
        .exec_async()
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "current_thread")]
    async fn configuration_has_no_executable_helper_or_global_execute() {
        let lua = new_vm().unwrap();
        lua.load("assert(dome.executable == nil) assert(execute == nil)")
            .exec()
            .unwrap();
    }
}
