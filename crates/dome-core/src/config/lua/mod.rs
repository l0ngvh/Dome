use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use tokio::time::Instant;

use super::{Config, Keystroke, LoadedConfig, LogLevel, ModalKeymaps};
use crate::PreferredLayouts;
use crate::core::TilingAction;
use crate::geometry::ReservedArea;

mod actions;
pub(crate) mod deserializer;
mod globals;
pub(crate) mod hooks;
mod task;

pub(super) use globals::new_vm;

pub struct PlatformOperations {
    pub read_file: Box<ReadFile>,
    pub save_layout: Box<SaveLayout>,
    /// Runs a command with the given environment variables and returns a future of
    /// its output. The function submits the command before it returns, and dropping
    /// the future does not cancel the submission.
    pub execute: Box<Execute>,
    pub launch_completion: Box<LaunchCompletion>,
    pub set_log_level: Box<dyn Fn(LogLevel)>,
    pub sync_login_item: Box<dyn Fn(bool)>,
    pub exit: Box<dyn Fn()>,
}

pub trait KeymapEffects {
    fn switch_mode(&mut self, name: &str);
    fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>);
}

pub(crate) trait ActionTarget {
    /// `now` is the time the action takes effect. The change is applied before
    /// the method returns.
    fn handle_tiling_action(&self, action: TilingAction, now: Instant) -> anyhow::Result<()>;
    /// Core has acted on the request by the time this method returns.
    fn close(&self) -> anyhow::Result<()>;
    /// Core has acted on the request by the time this method returns.
    fn exit(&self) -> anyhow::Result<()>;
    /// Core has acted on the request by the time this method returns.
    fn switch_mode(&self, name: &str) -> anyhow::Result<()>;
    /// The outer error means Core has stopped.
    fn execute(
        &self,
        command: &str,
    ) -> anyhow::Result<LocalBoxFuture<'static, anyhow::Result<std::process::Output>>>;
}

pub(crate) struct LuaRuntime {
    lua: mlua::Lua,
    keymaps: ModalKeymaps,
    reserved_area: mlua::Function,
    config_path: String,
    layout_path: String,
    actions: Option<mlua::Table>,
    platform_operations: Option<PlatformOperations>,
    on_window_detected: Option<mlua::Function>,
    on_window_state_changed: Option<mlua::Function>,
}

impl LuaRuntime {
    pub(crate) fn load(
        config_path: String,
        layout_path: String,
        source: anyhow::Result<String>,
    ) -> LocalBoxFuture<'static, anyhow::Result<(Self, Config)>> {
        Box::pin(async move {
            let lua = new_vm().map_err(|error| anyhow::anyhow!("{error}"))?;
            let loaded = LoadedConfig::load(&lua, &config_path, source).await?;
            Ok(Self::from_loaded(lua, loaded, config_path, layout_path))
        })
    }

    pub(crate) fn bind_actions(&mut self, target: Rc<dyn ActionTarget>) -> mlua::Result<()> {
        self.actions = Some(actions::build_actions(&self.lua, target)?);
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
                        tracing::warn!(operation = "evaluate_reserved_area", monitor = %name, %error, "Reserved area callback failed, using default");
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

    pub(crate) fn config_path(&self) -> &str {
        &self.config_path
    }

    pub(crate) fn layout_path(&self) -> &str {
        &self.layout_path
    }

    pub(crate) fn set_platform_operations(&mut self, operations: PlatformOperations) {
        self.platform_operations = Some(operations);
    }

    pub(crate) fn platform_operations(&self) -> &PlatformOperations {
        self.platform_operations
            .as_ref()
            .expect("platform operations installed")
    }

    pub(crate) fn take_platform_operations(&mut self) -> PlatformOperations {
        self.platform_operations
            .take()
            .expect("platform operations installed")
    }

    pub(crate) fn lua_vm(&self) -> &mlua::Lua {
        &self.lua
    }

    pub(crate) fn on_window_detected(&self) -> Option<&mlua::Function> {
        self.on_window_detected.as_ref()
    }

    pub(crate) fn on_window_state_changed(&self) -> Option<&mlua::Function> {
        self.on_window_state_changed.as_ref()
    }

    fn from_loaded(
        lua: mlua::Lua,
        loaded: LoadedConfig,
        config_path: String,
        layout_path: String,
    ) -> (Self, Config) {
        (
            Self {
                lua,
                keymaps: loaded.keymaps,
                reserved_area: loaded.reserved_area,
                config_path,
                layout_path,
                actions: None,
                platform_operations: None,
                on_window_detected: loaded.on_window_detected,
                on_window_state_changed: loaded.on_window_state_changed,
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

// Lua's error level 2 names the config line that made the call.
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

type ReadFile = dyn Fn(String) -> LocalBoxFuture<'static, anyhow::Result<String>>;
type SaveLayout = dyn Fn(String, PreferredLayouts) -> LocalBoxFuture<'static, anyhow::Result<()>>;
type Execute = dyn Fn(
    &str,
    &HashMap<String, String>,
) -> LocalBoxFuture<'static, anyhow::Result<std::process::Output>>;
type LaunchCompletion =
    dyn Fn(&str, &HashMap<String, String>) -> LocalBoxFuture<'static, anyhow::Result<()>>;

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
    async fn configuration_has_no_executable_helper_or_global_execute() {
        let lua = new_vm().unwrap();
        lua.load("assert(dome.executable == nil) assert(execute == nil)")
            .exec()
            .unwrap();
    }
}
