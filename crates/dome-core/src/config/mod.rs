use std::collections::HashMap;

use anyhow::anyhow;

use crate::core::{TilingConfig, WindowMatcher};
use crate::font::FontConfig;
use crate::theme::Flavor;
use lua::deserializer::{LoadContext, string_enum};

mod defaults;
mod keybinding;
pub(crate) mod lua;
mod overrides;
mod preferred_layout;

pub use crate::core::PreferredLayouts;
use keybinding::ModalKeymaps;
pub use keybinding::{BASE_MODE, Keystroke, Modifiers};
pub(crate) use lua::LuaRuntime;
pub use lua::{KeymapEffects, PlatformOperations};

#[cfg(target_os = "macos")]
const BUNDLED_IGNORE: &str = include_str!("../../../../resources/ignore/macos.lua");

#[cfg(target_os = "windows")]
const BUNDLED_IGNORE: &str = include_str!("../../../../resources/ignore/windows.lua");

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const BUNDLED_IGNORE: &str = "return {}";

#[derive(Debug, Clone)]
pub struct Config {
    pub tiling: TilingConfig,
    pub appearance: Appearance,
    pub log_level: LogLevel,
    pub start_at_login: bool,
    /// Variables the `execute` action adds to its child process
    pub env: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct Appearance {
    pub theme: Flavor,
    pub font: FontConfig,
}

impl Config {
    pub fn default_ignore() -> Vec<WindowMatcher> {
        let vm = lua::new_vm().expect("the bundled Lua VM must build");
        lua::evaluate(&vm, "bundled ignore", BUNDLED_IGNORE)
            .expect("bundled ignore rules must be valid Lua window matchers")
    }
}

pub(super) struct LoadedConfig {
    config: Config,
    keymaps: ModalKeymaps,
    reserved_area: mlua::Function,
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
        let mut loaded = overrides::read_config(&user, &defaults, &mut LoadContext::new())?;
        let floor = Config::default_ignore();
        tracing::debug!(
            operation = "load_config",
            count = floor.len(),
            "Applying built-in window-ignore floor"
        );
        loaded.config.tiling.ignore.extend(floor);
        Ok(loaded)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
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
