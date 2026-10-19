use crate::config::Config;
use crate::config::LuaRuntime;

pub struct LoadedConfig {
    pub config: Config,
    pub keymaps: Vec<String>,
}

pub fn load_config(source: &str) -> LoadedConfig {
    try_load_config(source).expect("the test config should load")
}

pub fn try_load_config(source: &str) -> anyhow::Result<LoadedConfig> {
    load_source(Ok(source.to_owned()))
}

pub fn load_missing_config() -> anyhow::Result<LoadedConfig> {
    load_source(Err(anyhow::Error::new(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "test config not found",
    ))))
}

fn load_source(source: anyhow::Result<String>) -> anyhow::Result<LoadedConfig> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (lua, config) = LuaRuntime::<crate::Logical>::load(
            "config.lua".to_owned(),
            "layout.lua".to_owned(),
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
