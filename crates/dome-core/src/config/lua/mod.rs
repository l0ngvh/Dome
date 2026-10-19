use crate::state::DomeState;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Weak;

use futures::future::LocalBoxFuture;

use super::{Config, Keystroke, LoadedConfig, LogLevel, ModalKeymaps};
use crate::{PreferredLayouts, ReservedArea};

mod actions;
pub(crate) mod deserializer;
mod globals;
mod task;

pub(crate) use globals::new_vm;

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

pub struct PlatformOperations {
    pub read_file: Box<ReadFile>,
    pub save_layout: Box<SaveLayout>,
    /// Submits the command before returning. Dropping the future does not cancel submission.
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

pub(crate) struct LuaRuntime<U: crate::UnitKind> {
    lua: mlua::Lua,
    keymaps: ModalKeymaps,
    reserved_area: mlua::Function,
    config_path: String,
    layout_path: String,
    actions: Option<mlua::Table>,
    dome: Weak<RefCell<DomeState<U>>>,
    platform_operations: Option<PlatformOperations>,
}

impl<U: crate::UnitKind> LuaRuntime<U> {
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

    pub(crate) fn bind_actions(&mut self, owner: Weak<RefCell<DomeState<U>>>) -> mlua::Result<()> {
        let actions = actions::build_actions(&self.lua, owner.clone())?;
        self.dome = owner;
        self.actions = Some(actions);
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

    pub(crate) fn dome(&self) -> Weak<RefCell<DomeState<U>>> {
        self.dome.clone()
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
                dome: Weak::new(),
                platform_operations: None,
            },
            loaded.config,
        )
    }
}

struct Binding {
    // Function and Table carry weak VM handles. Invocation owns the VM until cancellation or completion.
    lua: mlua::Lua,
    function: mlua::Function,
    actions: mlua::Table,
}

#[cfg(test)]
mod tests {
    use crate::state::DomeState;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use tokio::sync::oneshot;
    use tokio::task::LocalSet;

    use super::task::Task;
    use super::{LoadedConfig, LuaRuntime, new_vm};
    use crate::action::{Action, FocusTarget};
    use crate::tests::fixtures::effects::RecordingEffects;
    use crate::tests::fixtures::keymap::RecordingKeymap;
    use crate::tests::fixtures::test_dome::TestMetadata;
    use crate::{Logical, PixelRect, PreferredLayouts, ReportedMonitor, WindowHandle};

    struct Gate {
        entered: oneshot::Receiver<()>,
        release: oneshot::Sender<()>,
    }

    struct Fixture {
        owner: Rc<RefCell<DomeState<Logical>>>,
        effects: Rc<RefCell<RecordingEffects>>,
        keymaps: Rc<RefCell<RecordingKeymap>>,
        gate: Gate,
    }

    impl Fixture {
        async fn new(source: &str) -> Self {
            let lua = new_vm().unwrap();
            let gate = install_gate(&lua);
            let source = crate::tests::fixtures::configuration::config_source(source);
            let loaded = LoadedConfig::load(&lua, "config.lua", Ok(source))
                .await
                .unwrap();
            let (runtime, config) = LuaRuntime::from_loaded(
                lua,
                loaded,
                "config.lua".to_owned(),
                "chosen-layout.lua".to_owned(),
            );
            let effects = Rc::new(RefCell::new(RecordingEffects::default()));
            let keymaps = Rc::new(RefCell::new(RecordingKeymap::default()));
            let mut runtime_with_operations = runtime;
            runtime_with_operations
                .set_platform_operations(RecordingEffects::platform_operations(effects.clone()));
            let owner = DomeState::new(
                runtime_with_operations,
                config,
                vec![primary()],
                crate::MonitorHandle::new(1),
                PreferredLayouts::default(),
                Box::new(keymaps.clone()),
            )
            .await
            .unwrap();
            for id in 1..=3 {
                owner.borrow_mut().insert_window(
                    WindowHandle::new(id),
                    Box::new(TestMetadata {
                        title: Some(format!("window {id}")),
                        process: None,
                    }),
                    PixelRect::new(0, 0, 100, 80),
                    crate::FractionalLength::ZERO,
                );
                owner.borrow_mut().window_focused(
                    WindowHandle::new(id),
                    tokio::time::Instant::now().into_std(),
                );
            }
            Self {
                owner,
                effects,
                keymaps,
                gate,
            }
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn lua_selection_and_observations_share_advanced_processing_time() {
        guarded(async {
            let fixture = Fixture::new(
                "return { keymaps = { main = { x = function(a) a.focus_left() end } } }",
            )
            .await;
            let second = WindowHandle::new(2);
            let third = WindowHandle::new(3);
            for _ in 0..2 {
                tokio::time::advance(Duration::from_secs(1)).await;
                let invocation = fixture
                    .owner
                    .borrow()
                    .run_binding("main", &"x".parse().unwrap());
                invocation.await.unwrap();
                assert_eq!(
                    fixture
                        .owner
                        .borrow_mut()
                        .take_update()
                        .state
                        .selected_window,
                    Some(second)
                );
                fixture
                    .owner
                    .borrow_mut()
                    .window_focused(third, tokio::time::Instant::now().into_std());
                assert_eq!(
                    fixture
                        .owner
                        .borrow_mut()
                        .take_update()
                        .state
                        .selected_window,
                    Some(second)
                );

                tokio::time::advance(Duration::from_millis(499)).await;
                fixture
                    .owner
                    .borrow_mut()
                    .window_focused(third, tokio::time::Instant::now().into_std());
                assert_eq!(
                    fixture
                        .owner
                        .borrow_mut()
                        .take_update()
                        .state
                        .selected_window,
                    Some(second)
                );
                tokio::time::advance(Duration::from_millis(1)).await;
                assert_eq!(
                    fixture
                        .owner
                        .borrow_mut()
                        .take_update()
                        .state
                        .selected_window,
                    Some(second)
                );
                fixture
                    .owner
                    .borrow_mut()
                    .window_focused(third, tokio::time::Instant::now().into_std());
                assert_eq!(
                    fixture
                        .owner
                        .borrow_mut()
                        .take_update()
                        .state
                        .selected_window,
                    Some(third)
                );
            }
        })
        .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn suspended_old_binding_survives_reload() {
        guarded(async {
        let fixture = Fixture::new("local value = 'old'\nreturn { keymaps = { main = { x = function(a) a.focus_left() test_gate() a.execute(value) a.focus_left() end } } }").await;
        let invocation = fixture.owner.borrow().run_binding("main", &"x".parse().unwrap());
        let task = tokio::task::spawn_local(invocation);
        fixture.gate.entered.await.unwrap();
        assert_eq!(fixture.owner.borrow_mut().take_update().state.selected_window, Some(WindowHandle::new(2)));
        let source = crate::tests::fixtures::configuration::config_source("local value = 'new'\nreturn { keymaps = { main = { x = function(a) a.execute(value) a.focus_right() end } } }");
        fixture.effects.borrow_mut().file_sources.push_back(Box::pin(async { Ok(source) }));
        let reloading = fixture.owner.borrow().reload();
        reloading.await.unwrap();
        fixture.gate.release.send(()).unwrap();
        task.await.unwrap().unwrap();
        assert_eq!(fixture.effects.borrow().executed, ["old"]);
        assert_eq!(fixture.owner.borrow_mut().take_update().state.selected_window, Some(WindowHandle::new(1)));
        let next = fixture.owner.borrow().run_binding("main", &"x".parse().unwrap());
        next.await.unwrap();
        assert_eq!(fixture.effects.borrow().executed, ["old", "new"]);
        assert_eq!(fixture.owner.borrow_mut().take_update().state.selected_window, Some(WindowHandle::new(2)));
    }).await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn broken_reload_does_not_change_installed_globals_or_keymaps() {
        guarded(async {
        let fixture = Fixture::new("value = 'installed'\nreturn { keymaps = { main = { x = function(a) a.execute(value) end } } }").await;
        let published = fixture.keymaps.borrow().published();
        fixture.effects.borrow_mut().file_sources.push_back(Box::pin(async { Ok("value = 'candidate'\nerror('broken')".to_owned()) }));
        let reloading = fixture.owner.borrow().reload();
        assert!(reloading.await.is_err());
        assert!(fixture.effects.borrow().configuration_effects.is_empty());
        assert_eq!(fixture.keymaps.borrow().published(), published);
        let invocation = fixture.owner.borrow().run_binding("main", &"x".parse().unwrap());
        invocation.await.unwrap();
        assert_eq!(fixture.effects.borrow().executed, ["installed"]);
    }).await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn mutation_before_lua_error_remains_applied() {
        guarded(async {
        let fixture = Fixture::new("return { keymaps = { main = { x = function(a) a.focus_left() error('after mutation') end } } }").await;
        let invocation = fixture.owner.borrow().run_binding("main", &"x".parse().unwrap());
        assert!(invocation.await.is_err());
        assert_eq!(fixture.owner.borrow_mut().take_update().state.selected_window, Some(WindowHandle::new(2)));
    }).await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn missing_binding_is_successful_without_effects() {
        guarded(async {
            let fixture = Fixture::new("return { keymaps = {} }").await;
            let invocation = fixture
                .owner
                .borrow()
                .run_binding("missing", &"x".parse().unwrap());
            invocation.await.unwrap();
            assert!(fixture.effects.borrow().executed.is_empty());
            fixture
                .owner
                .borrow_mut()
                .handle_action(
                    &Action::Focus {
                        target: FocusTarget::Left,
                    },
                    tokio::time::Instant::now().into_std(),
                )
                .unwrap();
            assert_eq!(
                fixture
                    .owner
                    .borrow_mut()
                    .take_update()
                    .state
                    .selected_window,
                Some(WindowHandle::new(2))
            );
        })
        .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn lua_execute_and_exit_submit_effects_immediately() {
        guarded(async {
        let fixture = Fixture::new(
            "return { keymaps = { main = { x = function(a) a.execute('captured') a.exit() end } } }",
        ).await;
        let invocation = fixture.owner.borrow().run_binding("main", &"x".parse().unwrap());
        invocation.await.unwrap();
        assert_eq!(fixture.effects.borrow().executed, ["captured"]);
        assert!(fixture.effects.borrow().launched.is_empty());
        assert!(fixture.effects.borrow().exited);
    }).await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn captured_commands_release_old_vm_after_cancellation() {
        guarded(async {
        let source = crate::tests::fixtures::configuration::config_source(
            "return { keymaps = { main = { x = function(a) a.execute('pending-old-command'):await() end } } }",
        );
        let (runtime, config) = LuaRuntime::load("config.lua".to_owned(), "chosen-layout.lua".to_owned(), Ok(source))
            .await
            .unwrap();
        let old_vm = runtime.lua.weak();
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let (sender, completion) = futures::channel::oneshot::channel();
        effects.borrow_mut().completions.push_back(completion);
        let mut runtime_with_operations = runtime;
        runtime_with_operations.set_platform_operations(
            RecordingEffects::platform_operations(effects.clone()),
        );
        let owner = DomeState::new(
            runtime_with_operations,
            config,
            vec![primary()],
            crate::MonitorHandle::new(1),
            PreferredLayouts::default(),
            Box::new(Rc::new(RefCell::new(RecordingKeymap::default()))),
        )
        .await
        .unwrap();
        let mut invocation = owner.borrow().run_binding("main", &"x".parse().unwrap());
        std::future::poll_fn(|context| {
            assert!(invocation.as_mut().poll(context).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        assert_eq!(effects.borrow().executed, ["pending-old-command"]);
        let source = crate::tests::fixtures::configuration::config_source(
            "return { keymaps = { main = { x = function(a) a.execute('new-command') end } } }",
        );
        effects.borrow_mut().file_sources.push_back(Box::pin(async { Ok(source) }));
        let reloading = owner.borrow().reload();
        reloading.await.unwrap();
        assert!(old_vm.try_upgrade().is_some());
        drop(invocation);
        assert!(old_vm.try_upgrade().is_none());
        drop(sender);
        let invocation = owner.borrow().run_binding("main", &"x".parse().unwrap());
        invocation.await.unwrap();
        assert_eq!(effects.borrow().executed, ["pending-old-command", "new-command"]);
    })
    .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn captured_commands_closed_completion_is_catchable_and_consumes_task() {
        guarded(async {
        let fixture = Fixture::new(
            "return { keymaps = { main = { x = function(a) local task = a.execute('closed') local ok = pcall(function() task:await() end) assert(not ok) local again, message = pcall(function() task:await() end) assert(not again and string.find(tostring(message), 'task already awaited')) a.focus_left() end } } }",
        )
        .await;
        let (sender, completion) = futures::channel::oneshot::channel();
        drop(sender);
        fixture.effects.borrow_mut().completions.push_back(completion);
        let invocation = fixture.owner.borrow().run_binding("main", &"x".parse().unwrap());
        invocation.await.unwrap();
        assert_eq!(fixture.effects.borrow().executed, ["closed"]);
        assert_eq!(fixture.owner.borrow_mut().take_update().state.selected_window, Some(WindowHandle::new(2)));
    })
    .await;
    }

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

    #[tokio::test(flavor = "current_thread", start_paused = true)]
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

    #[tokio::test(flavor = "current_thread", start_paused = true)]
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

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn configuration_has_no_executable_helper_or_global_execute() {
        let lua = new_vm().unwrap();
        lua.load("assert(dome.executable == nil) assert(execute == nil)")
            .exec()
            .unwrap();
    }

    async fn guarded(test: impl Future<Output = ()>) {
        let local = LocalSet::new();
        tokio::time::timeout(Duration::from_secs(5), local.run_until(test))
            .await
            .expect("async core test timed out");
    }

    fn install_gate(lua: &mlua::Lua) -> Gate {
        let (entered, entered_receiver) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let held = RefCell::new(Some((entered, released)));
        let callback = lua
            .create_async_function(move |_, ()| {
                let (entered, released) = held.borrow_mut().take().expect("gate used once");
                async move {
                    entered.send(()).expect("gate observer exists");
                    released
                        .await
                        .map_err(|_| mlua::Error::runtime("gate canceled"))
                }
            })
            .unwrap();
        lua.globals().set("test_gate", callback).unwrap();
        Gate {
            entered: entered_receiver,
            release,
        }
    }

    fn primary() -> ReportedMonitor<Logical> {
        ReportedMonitor {
            handle: crate::MonitorHandle::new(1),
            device_name: "primary".to_owned(),
            bounds: PixelRect::new(0, 0, 100, 80).to_dimension(),
            work_area: PixelRect::new(0, 0, 100, 80),
            scale: Some(1.0),
            cg_display_id: None,
            gdi_device: None,
        }
    }
}
