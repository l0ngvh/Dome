use std::collections::BTreeSet;
use std::path::Path;

use super::Hub;
use super::node::WorkspaceId;
use crate::core::PaneDisplay;
use crate::core::master::PaneConfig;
use crate::core::{
    ColumnConfig, PreferredLayouts, PreferredTiling, PreferredWorkspace, SizeConstraint, SplitMode,
    TreeLayoutNode, WindowMatcher,
};

impl<U: crate::UnitKind> Hub<U> {
    /// Returns the in-memory layouts with each monitor that has a live workspace
    /// rewritten from the live state. A monitor with no live workspace keeps its
    /// entries, so a file written on the laptop still carries the desktop's layout.
    pub(super) fn capture_live_layouts(&self) -> PreferredLayouts {
        let mut layouts = self.access.preferred_layouts.clone();
        let ws_ids: Vec<WorkspaceId> = self.access.workspaces.sorted_ids();
        // Clearing first is what drops a workspace that no longer exists.
        let live_monitors: BTreeSet<String> = ws_ids
            .iter()
            .map(|&ws_id| self.access.origin_monitor_name(ws_id))
            .collect();
        for monitor in &live_monitors {
            layouts.clear_monitor(monitor);
        }
        for ws_id in ws_ids {
            let monitor = self.access.origin_monitor_name(ws_id);
            let name = &self.access.workspaces.get(ws_id).name;
            let entry = self.export_workspace(ws_id);
            layouts.insert(&monitor, name, entry);
        }
        layouts
    }
}

impl PreferredLayouts {
    pub fn save(&self, layout_path: &Path) -> anyhow::Result<()> {
        let rendered = render_layout(self);

        use std::io::Write;

        let directory = layout_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(rendered.as_bytes())?;
        // Regeneration removes user comments, so retain the prior file.
        if layout_path.exists() {
            let mut previous = std::fs::File::open(layout_path)?;
            let mut backup = tempfile::NamedTempFile::new_in(directory)?;
            std::io::copy(&mut previous, &mut backup)?;
            backup.persist(layout_path.with_extension("lua.bak"))?;
        }
        file.persist(layout_path)?;
        Ok(())
    }
}

/// Regenerates the whole layout file from the in-memory layout as a Lua table
/// literal. The leading annotation lets LuaLS check the file against
/// dome.meta.lua.
fn render_layout(layouts: &PreferredLayouts) -> String {
    let mut out = String::new();
    out.push_str("---@type dome.Layout\n");
    out.push_str("return {\n");
    for (monitor, entries) in layouts.monitors() {
        out.push_str(&format!("{}[{}] = {{\n", indent(1), lua_str(monitor)));
        for (name, ws) in entries.workspaces() {
            emit_workspace(&mut out, name, ws, 2);
        }
        out.push_str(&format!("{}}},\n", indent(1)));
    }
    out.push_str("}\n");
    out
}

/// Emits `s` as a Lua short-string literal, escaping the characters that would
/// otherwise break the literal or the file. Control characters use a decimal
/// escape so an odd window title cannot produce invalid Lua.
fn lua_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                // Lua reads up to three digits after a decimal escape, so an
                // unpadded one merges with a digit that follows it in the title.
                out.push_str(&format!("\\{:03}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn indent(level: usize) -> String {
    "  ".repeat(level)
}

fn matcher_inline(matcher: &WindowMatcher) -> String {
    let mut fields: Vec<String> = Vec::new();
    let mut push = |key: &str, value: &Option<String>| {
        if let Some(v) = value {
            fields.push(format!("{key} = {}", lua_str(v)));
        }
    };
    push("app", &matcher.app);
    push("bundle_id", &matcher.bundle_id);
    push("title", &matcher.title);
    push("process", &matcher.process);
    push("class", &matcher.class);
    push("aumid", &matcher.aumid);
    if fields.is_empty() {
        "{}".to_string()
    } else {
        format!("{{ {} }}", fields.join(", "))
    }
}

/// `level` is the indent of the value's closing brace, so nested children sit
/// one level deeper.
fn emit_tree(node: &TreeLayoutNode, level: usize) -> String {
    match node {
        TreeLayoutNode::Leaf(matcher) => matcher_inline(matcher),
        TreeLayoutNode::Container { split, children } => {
            let child_pad = indent(level + 1);
            let close_pad = indent(level);
            let mut items = String::new();
            for child in children {
                items.push_str(&child_pad);
                items.push_str(&emit_tree(child, level + 1));
                items.push_str(",\n");
            }
            let array = format!("{{\n{items}{close_pad}}}");
            match split {
                None => array,
                Some(split) => format!(
                    "{{ split = {}, children = {array} }}",
                    lua_str(split_str(*split))
                ),
            }
        }
    }
}

fn emit_matcher_list(matchers: &[WindowMatcher], level: usize) -> String {
    let child_pad = indent(level + 1);
    let close_pad = indent(level);
    let mut items = String::new();
    for matcher in matchers {
        items.push_str(&child_pad);
        items.push_str(&matcher_inline(matcher));
        items.push_str(",\n");
    }
    format!("{{\n{items}{close_pad}}}")
}

fn emit_pane(pane: &PaneConfig, level: usize) -> String {
    let array = emit_matcher_list(&pane.children, level);
    match pane.display {
        PaneDisplay::Tiling => format!("{{ display = \"tiling\", children = {array} }}"),
        PaneDisplay::Tabbed => format!("{{ display = \"tabbed\", children = {array} }}"),
    }
}

fn emit_column_list(columns: &[ColumnConfig], level: usize) -> String {
    let child_pad = indent(level + 1);
    let close_pad = indent(level);
    let mut items = String::new();
    for column in columns {
        items.push_str(&child_pad);
        items.push_str(&emit_column(column, level + 1));
        items.push_str(",\n");
    }
    format!("{{\n{items}{close_pad}}}")
}

fn emit_column(column: &ColumnConfig, level: usize) -> String {
    if let (None, [matcher]) = (column.width, column.children.as_slice()) {
        return matcher_inline(matcher);
    }
    let children = emit_matcher_list(&column.children, level);
    match column.width {
        Some(width) => format!("{{ width = {}, children = {children} }}", emit_width(width)),
        None => format!("{{ children = {children} }}"),
    }
}

/// The text `SizeConstraint::from_lua_value` reads back.
fn emit_width(width: SizeConstraint) -> String {
    match width {
        SizeConstraint::Pixels(_) => width.describe(),
        SizeConstraint::Percent(_) => lua_str(&width.describe()),
    }
}

fn split_str(split: SplitMode) -> &'static str {
    match split {
        SplitMode::Horizontal => "horizontal",
        SplitMode::Vertical => "vertical",
        SplitMode::Tabbed => "tabbed",
    }
}

/// `level` is the indent of the entry's own key, so its fields sit one level
/// deeper.
fn emit_workspace(out: &mut String, name: &str, ws: &PreferredWorkspace, level: usize) {
    let element = indent(level);
    let field = indent(level + 1);
    let nested = level + 1;
    out.push_str(&element);
    out.push_str(&format!("[{}] = {{\n", lua_str(name)));
    match &ws.tiling {
        PreferredTiling::PartitionTree { tree } => {
            out.push_str(&format!("{field}layout = \"partition_tree\",\n"));
            if let Some(tree) = tree {
                out.push_str(&format!("{field}tree = {},\n", emit_tree(tree, nested)));
            }
        }
        PreferredTiling::Master(master) => {
            out.push_str(&format!("{field}layout = \"master\",\n"));
            if let Some(ratio) = master.master_ratio {
                out.push_str(&format!("{field}master_ratio = {ratio},\n"));
            }
            if let Some(count) = master.master_count {
                out.push_str(&format!("{field}master_count = {count},\n"));
            }
            if !master.master.children.is_empty() {
                out.push_str(&format!(
                    "{field}master = {},\n",
                    emit_pane(&master.master, nested)
                ));
            }
            if !master.secondary.children.is_empty() {
                out.push_str(&format!(
                    "{field}secondary = {},\n",
                    emit_pane(&master.secondary, nested)
                ));
            }
        }
        PreferredTiling::Scrolling(scrolling) => {
            out.push_str(&format!("{field}layout = \"scrolling\",\n"));
            if let Some(width) = scrolling.column_width {
                out.push_str(&format!("{field}column_width = {},\n", emit_width(width)));
            }
            if !scrolling.columns.is_empty() {
                out.push_str(&format!(
                    "{field}columns = {},\n",
                    emit_column_list(&scrolling.columns, nested)
                ));
            }
        }
    }
    emit_display_lists(out, &field, nested, &ws.float, &ws.fullscreen);
    out.push_str(&element);
    out.push_str("},\n");
}

fn emit_display_lists(
    out: &mut String,
    field: &str,
    level: usize,
    float: &[WindowMatcher],
    fullscreen: &[WindowMatcher],
) {
    if !float.is_empty() {
        out.push_str(&format!(
            "{field}float = {},\n",
            emit_matcher_list(float, level)
        ));
    }
    if !fullscreen.is_empty() {
        out.push_str(&format!(
            "{field}fullscreen = {},\n",
            emit_matcher_list(fullscreen, level)
        ));
    }
}
