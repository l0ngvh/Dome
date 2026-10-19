use crate::config::PreferredLayouts;

pub struct Configuration<U: crate::UnitKind = crate::Logical> {
    pub directory: ConfigDirectory,
    pub runtime: LuaRuntime<U>,
    pub config: Config,
    pub layouts: PreferredLayouts,
}

impl<U: crate::UnitKind> Configuration<U> {
    pub async fn new(source: &str, layout: Option<&str>) -> Self {
        super::logging::initialize();
        let directory = ConfigDirectory::create();
        let path = directory.write("config.lua", &config_source(source));
        let path = path.to_str().expect("UTF-8 path").to_owned();
        let (runtime, config) = LuaRuntime::load(
            path.clone(),
            directory
                .path("layout.lua")
                .to_str()
                .expect("UTF-8 path")
                .to_owned(),
            std::fs::read_to_string(&path).map_err(Into::into),
        )
        .await
        .expect("the test Lua VM should build");
        let layouts = if let Some(layout) = layout {
            let path = directory.write("layout.lua", layout);
            PreferredLayouts::load_or_default(
                path.to_str().expect("UTF-8 path"),
                std::fs::read_to_string(&path).map_err(Into::into),
            )
        } else {
            PreferredLayouts::default()
        };
        Self {
            directory,
            runtime,
            config,
            layouts,
        }
    }
}

use crate::config::Config;
use crate::config::LuaRuntime;
use crate::tests::fixtures::directory::ConfigDirectory;
use std::path::Path;

pub struct LoadedConfig {
    pub config: Config,
    pub keymaps: Vec<String>,
}

pub fn load_config(source: &str) -> LoadedConfig {
    try_load_config(source).expect("the test config should load")
}

pub fn try_load_config(source: &str) -> anyhow::Result<LoadedConfig> {
    let directory = ConfigDirectory::create();
    load_path(&directory.write("config.lua", source))
}

pub fn load_missing_config() -> anyhow::Result<LoadedConfig> {
    let directory = ConfigDirectory::create();
    load_path(&directory.path("config.lua"))
}

fn load_path(path: &Path) -> anyhow::Result<LoadedConfig> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let source = std::fs::read_to_string(path).map_err(Into::into);
        let (lua, config) = LuaRuntime::<crate::Logical>::load(
            path.to_str().unwrap().to_owned(),
            path.with_file_name("layout.lua")
                .to_str()
                .unwrap()
                .to_owned(),
            source,
        )
        .await?;
        let mut keymaps: Vec<String> = lua
            .published_keymaps()
            .into_iter()
            .flat_map(|(mode, bindings)| {
                bindings
                    .into_iter()
                    .map(move |keystroke| format!("{mode} {keystroke}"))
            })
            .collect();
        keymaps.sort();
        Ok(LoadedConfig { config, keymaps })
    })
}

const BASE_SETTINGS: &str = "{
    border_size = 1,
    minimum_width = 1,
    minimum_height = 1,
    partition_tree = { tab_bar_height = 2, automatic_tiling = false },
}";

pub fn config_source(chunk: &str) -> String {
    format!(
        "local test = (function() {chunk}
end)()
local config = {BASE_SETTINGS}
for key, value in pairs(test) do
    if type(value) == 'table' and type(config[key]) == 'table' then
        for inner_key, inner_value in pairs(value) do
            config[key][inner_key] = inner_value
        end
    else
        config[key] = value
    end
end
return config"
    )
}
