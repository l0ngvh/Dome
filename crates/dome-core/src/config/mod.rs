use std::collections::HashMap;

use anyhow::anyhow;

use crate::core::{TilingConfig, WindowMatcher};
use crate::font::FontConfig;
use crate::theme::Flavor;
use lua::deserializer::{LoadContext, string_enum};

pub(crate) mod defaults;
mod keybinding;
pub(crate) mod lua;
mod overrides;
mod preferred_layout;

pub use crate::core::PreferredLayouts;
use keybinding::ModalKeymaps;
pub use keybinding::{BASE_MODE, Keystroke, Modifiers};
pub(crate) use lua::{ActionTarget, LuaRuntime};
pub use lua::{KeymapEffects, PlatformOperations};

#[derive(Debug, Clone)]
pub struct Appearance {
    pub theme: Flavor,
    pub font: FontConfig,
}

#[derive(Debug, Clone, Copy)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Trace => "trace",
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        }
    }
}

#[cfg(target_os = "macos")]
const BUNDLED_DETECTED_UNMANAGE: &str = include_str!("../../../../resources/ignore/macos.lua");

#[cfg(target_os = "windows")]
const BUNDLED_DETECTED_UNMANAGE: &str = include_str!("../../../../resources/ignore/windows.lua");

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const BUNDLED_DETECTED_UNMANAGE: &str = "return {}";

#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub(crate) tiling: TilingConfig,
    pub(crate) appearance: Appearance,
    pub(crate) log_level: LogLevel,
    pub(crate) start_at_login: bool,
    /// Variables the `execute` action adds to its child process
    pub(crate) env: HashMap<String, String>,
}

impl Config {
    pub(crate) fn bundled_detected_unmanage() -> Vec<WindowMatcher> {
        let vm = lua::new_vm().expect("the bundled Lua VM must build");
        lua::evaluate(
            &vm,
            "bundled detected unmanage rules",
            BUNDLED_DETECTED_UNMANAGE,
        )
        .expect("bundled detected unmanage rules must be valid Lua window matchers")
    }
}

struct LoadedConfig {
    config: Config,
    keymaps: ModalKeymaps,
    reserved_area: mlua::Function,
    on_window_detected: Option<mlua::Function>,
    on_window_state_changed: Option<mlua::Function>,
}

impl LoadedConfig {
    async fn load(
        lua: &mlua::Lua,
        path: &str,
        source: anyhow::Result<String>,
    ) -> anyhow::Result<Self> {
        Self::from_lua(lua, path, &source?)
            .await
            .map_err(|error| anyhow!("{error}"))
    }

    async fn from_lua(lua: &mlua::Lua, path: &str, source: &str) -> mlua::Result<Self> {
        let user: mlua::Value = lua.load(source).set_name(path).eval_async().await?;
        let defaults: mlua::Value = lua
            .load(defaults::BUNDLED_SOURCE)
            .set_name("default.lua")
            .eval_async()
            .await?;
        let loaded = overrides::read_config(&user, &defaults, &mut LoadContext::new())?;
        Ok(loaded)
    }
}

string_enum!(
    LogLevel,
    "a log level",
    "trace" => LogLevel::Trace,
    "debug" => LogLevel::Debug,
    "info" => LogLevel::Info,
    "warn" => LogLevel::Warn,
    "error" => LogLevel::Error,
);
