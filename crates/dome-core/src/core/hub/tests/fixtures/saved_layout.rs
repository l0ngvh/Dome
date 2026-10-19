/// A saved layout file read back through Lua, so tests inspect only what the
/// save wrote.
pub(crate) struct SavedLayout {
    monitors: mlua::Table,
    _lua: mlua::Lua,
}

impl SavedLayout {
    pub(crate) fn parse(source: &str) -> Self {
        let lua = mlua::Lua::new();
        let monitors = lua
            .load(source)
            .set_name("layout.lua")
            .eval()
            .expect("the saved layout should evaluate to a table");
        Self {
            monitors,
            _lua: lua,
        }
    }

    pub(crate) fn has_workspace(&self, monitor: &str, workspace: &str) -> bool {
        self.workspace(monitor, workspace).is_some()
    }

    /// Titles of the matchers in the workspace's `list` field, such as `float`
    /// or `fullscreen`, in file order. A missing list reads as empty.
    pub(crate) fn titles(&self, monitor: &str, workspace: &str, list: &str) -> Vec<String> {
        let workspace = self
            .workspace(monitor, workspace)
            .unwrap_or_else(|| panic!("the saved layout should have {monitor} {workspace}"));
        let Some(matchers) = workspace
            .get::<Option<mlua::Table>>(list)
            .expect("a saved matcher list should be a table")
        else {
            return Vec::new();
        };
        matchers
            .sequence_values::<mlua::Table>()
            .map(|matcher| {
                matcher
                    .expect("a saved matcher should be a table")
                    .get::<String>("title")
                    .expect("a saved matcher should match by title")
            })
            .collect()
    }

    fn workspace(&self, monitor: &str, workspace: &str) -> Option<mlua::Table> {
        self.monitors
            .get::<Option<mlua::Table>>(monitor)
            .expect("a saved monitor entry should be a table")?
            .get::<Option<mlua::Table>>(workspace)
            .expect("a saved workspace entry should be a table")
    }
}
