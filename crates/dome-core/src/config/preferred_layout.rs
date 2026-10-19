use anyhow::anyhow;

use crate::core::PreferredLayouts;

use super::lua;

impl PreferredLayouts {
    pub(crate) fn load_or_default(path: &str, source: anyhow::Result<String>) -> Self {
        match source.and_then(|source| Self::from_lua(path, &source)) {
            Ok(layouts) => layouts,
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) =>
            {
                tracing::info!(%path, "Layout file not found, using defaults");
                Self::default()
            }
            Err(e) => {
                tracing::warn!(%path, error = %format!("{e:#}"), "Layout load failed, using defaults");
                Self::default()
            }
        }
    }

    pub(crate) fn from_lua(path: &str, src: &str) -> anyhow::Result<Self> {
        // A layout file reads no `dome` global and holds no function that would
        // need this VM to outlive the load, so a plain VM is enough.
        let vm = mlua::Lua::new();
        lua::evaluate(&vm, path, src).map_err(|e| anyhow!("{path}: {e}"))
    }
}
