use std::cell::Cell;
use std::rc::Rc;

use crate::WindowMode;
use crate::core::{AttributeValue, WindowHookFields, WindowHookPlatformFields, WindowId};
#[cfg(test)]
use crate::{WindowMatcher, pattern_matches};
#[cfg(test)]
use std::collections::BTreeSet;

#[cfg(test)]
const META_LUA: &str = include_str!("../../../../../resources/dome.meta.lua");

pub(crate) type ModeCallback = Rc<dyn Fn(Option<WindowMode>) -> Result<(), String>>;

pub(crate) struct HookWorkspace {
    pub(crate) name: String,
    pub(crate) monitor: String,
}

pub(crate) struct HookWindowSnapshot {
    pub(crate) fields: WindowHookFields,
    pub(crate) mode: &'static str,
    pub(crate) workspace: Option<HookWorkspace>,
    pub(crate) is_fullscreen: bool,
    pub(crate) limits: [Option<f64>; 4],
}

pub(crate) struct HookWindow {
    snapshot: HookWindowSnapshot,
    active: Rc<Cell<bool>>,
    #[allow(dead_code)]
    window_id: WindowId,
    mode_callback: ModeCallback,
}

impl HookWindow {
    pub(crate) fn new(
        snapshot: HookWindowSnapshot,
        active: Rc<Cell<bool>>,
        window_id: WindowId,
        mode_callback: ModeCallback,
    ) -> Self {
        Self {
            snapshot,
            active,
            window_id,
            mode_callback,
        }
    }

    fn lua_index(&self, lua: &mlua::Lua, key: &str) -> mlua::Result<mlua::Value> {
        match key {
            "is_fullscreen" => Ok(mlua::Value::Boolean(self.snapshot.is_fullscreen)),
            "mode" => Ok(mlua::Value::String(lua.create_string(self.snapshot.mode)?)),
            "workspace" => match &self.snapshot.workspace {
                Some(workspace) => {
                    let table = lua.create_table()?;
                    table.set("name", workspace.name.clone())?;
                    table.set("monitor", workspace.monitor.clone())?;
                    table.set_readonly(true);
                    Ok(mlua::Value::Table(table))
                }
                None => Ok(mlua::Value::Nil),
            },
            "minimum_size" => size_value(lua, self.snapshot.limits[0], self.snapshot.limits[1]),
            "maximum_size" => size_value(lua, self.snapshot.limits[2], self.snapshot.limits[3]),
            "title" => optional_string(lua, self.snapshot.fields.title.as_deref()),
            "application" => optional_string(lua, self.snapshot.fields.application.as_deref()),
            "bundle_id" => self.macos_field(|f| match f {
                WindowHookPlatformFields::Macos { bundle_id, .. } => {
                    optional_string(lua, bundle_id.as_deref())
                }
                _ => unreachable!(),
            }),
            "role" => self.macos_field(|f| match f {
                WindowHookPlatformFields::Macos { role, .. } => role_value(lua, role),
                _ => unreachable!(),
            }),
            "subrole" => self.macos_field(|f| match f {
                WindowHookPlatformFields::Macos { subrole, .. } => role_value(lua, subrole),
                _ => unreachable!(),
            }),
            "position_settable" => self.macos_field(|f| match f {
                WindowHookPlatformFields::Macos {
                    position_settable, ..
                } => optional_boolean(*position_settable),
                _ => unreachable!(),
            }),
            "size_settable" => self.macos_field(|f| match f {
                WindowHookPlatformFields::Macos { size_settable, .. } => {
                    optional_boolean(*size_settable)
                }
                _ => unreachable!(),
            }),
            "main_settable" => self.macos_field(|f| match f {
                WindowHookPlatformFields::Macos { main_settable, .. } => {
                    optional_boolean(*main_settable)
                }
                _ => unreachable!(),
            }),
            "process" => self.windows_field(|f| match f {
                WindowHookPlatformFields::Windows { process, .. } => {
                    Ok(mlua::Value::String(lua.create_string(process)?))
                }
                _ => unreachable!(),
            }),
            "process_path" => self.windows_field(|f| match f {
                WindowHookPlatformFields::Windows { process_path, .. } => {
                    optional_string(lua, process_path.as_deref())
                }
                _ => unreachable!(),
            }),
            "class" => self.windows_field(|f| match f {
                WindowHookPlatformFields::Windows { class, .. } => {
                    optional_string(lua, class.as_deref())
                }
                _ => unreachable!(),
            }),
            "aumid" => self.windows_field(|f| match f {
                WindowHookPlatformFields::Windows { aumid, .. } => {
                    optional_string(lua, aumid.as_deref())
                }
                _ => unreachable!(),
            }),
            "style" => self.windows_field(|f| match f {
                WindowHookPlatformFields::Windows { style, .. } => Ok(mlua::Value::UserData(
                    lua.create_userdata(StyleFlags(*style))?,
                )),
                _ => unreachable!(),
            }),
            "ex_style" => self.windows_field(|f| match f {
                WindowHookPlatformFields::Windows { ex_style, .. } => Ok(mlua::Value::UserData(
                    lua.create_userdata(StyleFlags(*ex_style))?,
                )),
                _ => unreachable!(),
            }),
            "is_owned" => self.windows_field(|f| match f {
                WindowHookPlatformFields::Windows { is_owned, .. } => {
                    Ok(mlua::Value::Boolean(*is_owned))
                }
                _ => unreachable!(),
            }),
            "tile" => self.mode_method_value(lua, Some(WindowMode::Tiling)),
            "float" => self.mode_method_value(lua, Some(WindowMode::Float)),
            "fullscreen" => self.mode_method_value(lua, Some(WindowMode::Fullscreen)),
            "unmanage" => self.mode_method_value(lua, None),
            other => Err(mlua::Error::runtime(format!(
                "unknown window field '{other}'"
            ))),
        }
    }

    fn macos_field(
        &self,
        f: impl FnOnce(&WindowHookPlatformFields) -> mlua::Result<mlua::Value>,
    ) -> mlua::Result<mlua::Value> {
        match &self.snapshot.fields.platform {
            Some(fields @ WindowHookPlatformFields::Macos { .. }) => f(fields),
            Some(WindowHookPlatformFields::Windows { .. }) | None => Err(mlua::Error::runtime(
                "this field is macOS-only (guard with dome.os == 'macos')",
            )),
        }
    }

    fn windows_field(
        &self,
        f: impl FnOnce(&WindowHookPlatformFields) -> mlua::Result<mlua::Value>,
    ) -> mlua::Result<mlua::Value> {
        match &self.snapshot.fields.platform {
            Some(fields @ WindowHookPlatformFields::Windows { .. }) => f(fields),
            Some(WindowHookPlatformFields::Macos { .. }) | None => Err(mlua::Error::runtime(
                "this field is Windows-only (guard with dome.os == 'windows')",
            )),
        }
    }

    fn mode_method_value(
        &self,
        lua: &mlua::Lua,
        mode: Option<WindowMode>,
    ) -> mlua::Result<mlua::Value> {
        let cb = self.mode_callback.clone();
        let active = self.active.clone();
        Ok(mlua::Value::Function(lua.create_function(
            move |_, _args: mlua::MultiValue| {
                if !active.get() {
                    return Err(mlua::Error::runtime("hook invocation has ended"));
                }
                (cb)(mode).map_err(mlua::Error::runtime)
            },
        )?))
    }
}

impl mlua::UserData for HookWindow {
    fn add_methods<M: mlua::UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(mlua::MetaMethod::Index, |lua, this, key: mlua::String| {
            this.lua_index(lua, &key.to_str()?)
        });
        methods.add_meta_method(
            mlua::MetaMethod::NewIndex,
            |_, _, (key, _): (mlua::String, mlua::Value)| -> mlua::Result<()> {
                Err(mlua::Error::runtime(format!(
                    "window fields are read-only (attempted to set '{}')",
                    key.to_str()?
                )))
            },
        );
    }
}

pub(crate) fn should_detected_default_unmanage(
    fields: &WindowHookFields,
    is_fullscreen: bool,
    is_root: Option<bool>,
    elevated: Option<bool>,
    native_fullscreen: Option<bool>,
    bundled_match: impl BundledMatch,
) -> bool {
    if bundled_match.matches(fields) {
        return true;
    }

    match &fields.platform {
        Some(WindowHookPlatformFields::Macos {
            role,
            subrole,
            position_settable,
            size_settable,
            main_settable,
            ..
        }) => {
            if !matches!(role, AttributeValue::Value(value) if value == "AXWindow") {
                return true;
            }
            if !matches!(subrole, AttributeValue::Value(value) if value == "AXStandardWindow") {
                return true;
            }
            if is_root == Some(false)
                || *size_settable == Some(false)
                || *main_settable == Some(false)
                || (*position_settable == Some(false) && native_fullscreen != Some(true))
            {
                return true;
            }
            false
        }
        Some(WindowHookPlatformFields::Windows {
            style,
            ex_style,
            is_owned,
            ..
        }) => {
            const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
            const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
            const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
            const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;
            const WS_EX_APPWINDOW: u32 = 0x0004_0000;
            const WS_POPUP: u32 = 0x8000_0000;
            const WS_CAPTION: u32 = 0x00C0_0000;

            if ex_style & WS_EX_TOOLWINDOW != 0 && ex_style & WS_EX_APPWINDOW == 0 {
                return true;
            }
            if elevated == Some(true) || is_root == Some(false) {
                return true;
            }
            if ex_style & WS_EX_NOACTIVATE != 0 {
                return true;
            }
            if ex_style & WS_EX_TRANSPARENT != 0 {
                return true;
            }
            if ex_style & WS_EX_DLGMODALFRAME != 0 {
                return true;
            }
            if ex_style & WS_EX_APPWINDOW == 0
                && style & WS_POPUP != 0
                && style & WS_CAPTION != WS_CAPTION
                && !is_fullscreen
            {
                return true;
            }
            if *is_owned && ex_style & WS_EX_APPWINDOW == 0 {
                return true;
            }
            false
        }
        None => false,
    }
}

pub(crate) fn should_changed_default_unmanage(fields: &WindowHookFields) -> bool {
    match &fields.platform {
        Some(WindowHookPlatformFields::Windows { process, .. }) => {
            process.eq_ignore_ascii_case("zebar.exe")
                && fields
                    .title
                    .as_deref()
                    .is_some_and(|title| title.starts_with("Zebar -"))
        }
        Some(WindowHookPlatformFields::Macos { .. }) | None => false,
    }
}

pub(crate) trait BundledMatch {
    fn matches(&self, fields: &WindowHookFields) -> bool;
}

impl BundledMatch for bool {
    fn matches(&self, _fields: &WindowHookFields) -> bool {
        *self
    }
}

pub(super) fn register_constants(lua: &mlua::Lua) -> mlua::Result<()> {
    let globals = lua.globals();

    for name in APPLE_ROLE_CONSTANTS {
        globals.set(*name, lua.create_string(name)?)?;
    }
    for name in APPLE_SUBROLE_CONSTANTS {
        globals.set(*name, lua.create_string(name)?)?;
    }

    for &(name, value) in WIN32_WS_CONSTANTS {
        globals.set(name, value as i64)?;
    }
    for &(name, value) in WIN32_WS_EX_CONSTANTS {
        globals.set(name, value as i64)?;
    }

    Ok(())
}

struct StyleFlags(u32);

impl mlua::UserData for StyleFlags {
    fn add_methods<M: mlua::UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("has", |_, this, args: mlua::MultiValue| {
            let mut args = args.into_iter();
            let Some(mask) = args.next() else {
                return Err(mlua::Error::runtime(
                    "style:has requires one integer flag value",
                ));
            };
            if args.next().is_some() {
                return Err(mlua::Error::runtime(
                    "style:has requires one integer flag value",
                ));
            }
            let bit = match mask {
                mlua::Value::Integer(n) => u32::try_from(n).ok().filter(|bit| *bit != 0),
                mlua::Value::Number(n)
                    if n.is_finite() && n.fract() == 0.0 && n >= 1.0 && n <= u32::MAX as f64 =>
                {
                    Some(n as u32)
                }
                _ => None,
            }
            .ok_or_else(|| {
                mlua::Error::runtime("style:has requires a nonzero 32-bit integer flag value")
            })?;
            Ok(this.0 & bit == bit)
        });
        methods.add_meta_method(mlua::MetaMethod::ToString, |_, this, ()| {
            Ok(format!("0x{:08X}", this.0))
        });
    }
}

#[cfg(test)]
impl<const N: usize> BundledMatch for &[WindowMatcher; N] {
    fn matches(&self, fields: &WindowHookFields) -> bool {
        self.iter()
            .any(|matcher| fields_match_matcher(fields, matcher))
    }
}

#[cfg(test)]
fn fields_match_matcher(fields: &WindowHookFields, matcher: &WindowMatcher) -> bool {
    match &fields.platform {
        Some(WindowHookPlatformFields::Macos { bundle_id, .. }) => {
            if matcher.process.is_some() || matcher.class.is_some() || matcher.aumid.is_some() {
                return false;
            }
            check_optional_pattern(&matcher.app, fields.application.as_deref())
                && check_optional_pattern(&matcher.bundle_id, bundle_id.as_deref())
                && check_optional_pattern(&matcher.title, fields.title.as_deref())
        }
        Some(WindowHookPlatformFields::Windows {
            process,
            class,
            aumid,
            ..
        }) => {
            if matcher.bundle_id.is_some() {
                return false;
            }
            check_optional_pattern(&matcher.app, fields.application.as_deref())
                && check_optional_pattern(&matcher.title, fields.title.as_deref())
                && check_optional_pattern(&matcher.process, Some(process.as_str()))
                && check_optional_pattern(&matcher.class, class.as_deref())
                && check_optional_pattern(&matcher.aumid, aumid.as_deref())
        }
        None => {
            if matcher.bundle_id.is_some()
                || matcher.process.is_some()
                || matcher.class.is_some()
                || matcher.aumid.is_some()
            {
                return false;
            }
            check_optional_pattern(&matcher.app, fields.application.as_deref())
                && check_optional_pattern(&matcher.title, fields.title.as_deref())
        }
    }
}

#[cfg(test)]
fn check_optional_pattern(pattern: &Option<String>, value: Option<&str>) -> bool {
    match pattern {
        None => true,
        Some(pattern) => value.is_some_and(|v| pattern_matches(pattern, v)),
    }
}

fn optional_string(lua: &mlua::Lua, value: Option<&str>) -> mlua::Result<mlua::Value> {
    match value {
        Some(s) => Ok(mlua::Value::String(lua.create_string(s)?)),
        None => Ok(mlua::Value::Nil),
    }
}

fn optional_boolean(value: Option<bool>) -> mlua::Result<mlua::Value> {
    Ok(value.map_or(mlua::Value::Nil, mlua::Value::Boolean))
}

fn size_value(
    lua: &mlua::Lua,
    width: Option<f64>,
    height: Option<f64>,
) -> mlua::Result<mlua::Value> {
    if width.is_none() && height.is_none() {
        return Ok(mlua::Value::Nil);
    }
    let size = lua.create_table()?;
    size.set("width", width)?;
    size.set("height", height)?;
    size.set_readonly(true);
    Ok(mlua::Value::Table(size))
}

#[derive(Clone, Copy)]
struct NoRole;

impl mlua::UserData for NoRole {
    fn add_methods<M: mlua::UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(mlua::MetaMethod::ToString, |_, _, ()| Ok("<none>"));
    }
}

fn role_value(lua: &mlua::Lua, value: &AttributeValue<String>) -> mlua::Result<mlua::Value> {
    match value {
        AttributeValue::Value(value) => Ok(mlua::Value::String(lua.create_string(value)?)),
        AttributeValue::Absent => Ok(mlua::Value::UserData(lua.create_userdata(NoRole)?)),
    }
}

const APPLE_ROLE_CONSTANTS: &[&str] = &[
    "AXApplication",
    "AXBrowser",
    "AXBusyIndicator",
    "AXButton",
    "AXCell",
    "AXCheckBox",
    "AXColorWell",
    "AXColumn",
    "AXComboBox",
    "AXDateField",
    "AXDisclosureTriangle",
    "AXDockItem",
    "AXDrawer",
    "AXGrid",
    "AXGroup",
    "AXGrowArea",
    "AXHeading",
    "AXHandle",
    "AXHelpTag",
    "AXImage",
    "AXIncrementor",
    "AXLayoutArea",
    "AXLayoutItem",
    "AXLevelIndicator",
    "AXList",
    "AXMatte",
    "AXMenu",
    "AXMenuBar",
    "AXMenuBarItem",
    "AXMenuButton",
    "AXMenuItem",
    "AXOutline",
    "AXPopover",
    "AXPopUpButton",
    "AXProgressIndicator",
    "AXRadioButton",
    "AXRadioGroup",
    "AXRelevanceIndicator",
    "AXRow",
    "AXRuler",
    "AXRulerMarker",
    "AXScrollArea",
    "AXScrollBar",
    "AXSheet",
    "AXSlider",
    "AXSplitGroup",
    "AXSplitter",
    "AXStaticText",
    "AXSystemWide",
    "AXTabGroup",
    "AXTable",
    "AXTextArea",
    "AXTextField",
    "AXTimeField",
    "AXToolbar",
    "AXUnknown",
    "AXValueIndicator",
    "AXWindow",
];

const APPLE_SUBROLE_CONSTANTS: &[&str] = &[
    "AXCloseButton",
    "AXContentList",
    "AXDecrementArrow",
    "AXDecrementPage",
    "AXDefinitionList",
    "AXDescriptionList",
    "AXDialog",
    "AXFloatingWindow",
    "AXFullScreenButton",
    "AXIncrementArrow",
    "AXIncrementPage",
    "AXMinimizeButton",
    "AXOutlineRow",
    "AXRatingIndicator",
    "AXSearchField",
    "AXSecureTextField",
    "AXSortButton",
    "AXStandardWindow",
    "AXSwitch",
    "AXDecorative",
    "AXSystemDialog",
    "AXSystemFloatingWindow",
    "AXTableRow",
    "AXTimeline",
    "AXToggle",
    "AXToolbarButton",
    "AXUnknown",
    "AXZoomButton",
    "AXApplicationDockItem",
    "AXDocumentDockItem",
    "AXFolderDockItem",
    "AXMinimizedWindowDockItem",
    "AXURLDockItem",
    "AXDockExtraDockItem",
    "AXTrashDockItem",
    "AXSeparatorDockItem",
    "AXProcessSwitcherList",
];

#[rustfmt::skip]
const WIN32_WS_CONSTANTS: &[(&str, u32)] = &[
    ("WS_POPUP",            0x8000_0000),
    ("WS_CHILD",            0x4000_0000),
    ("WS_MINIMIZE",         0x2000_0000),
    ("WS_VISIBLE",          0x1000_0000),
    ("WS_DISABLED",         0x0800_0000),
    ("WS_CLIPSIBLINGS",     0x0400_0000),
    ("WS_CLIPCHILDREN",     0x0200_0000),
    ("WS_MAXIMIZE",         0x0100_0000),
    ("WS_CAPTION",          0x00C0_0000),
    ("WS_BORDER",           0x0080_0000),
    ("WS_DLGFRAME",         0x0040_0000),
    ("WS_VSCROLL",          0x0020_0000),
    ("WS_HSCROLL",          0x0010_0000),
    ("WS_SYSMENU",          0x0008_0000),
    ("WS_THICKFRAME",       0x0004_0000),
    ("WS_GROUP",            0x0002_0000),
    ("WS_TABSTOP",          0x0001_0000),
    ("WS_MINIMIZEBOX",      0x0002_0000),
    ("WS_MAXIMIZEBOX",      0x0001_0000),
    ("WS_ICONIC",           0x2000_0000),
    ("WS_SIZEBOX",          0x0004_0000),
    ("WS_CHILDWINDOW",      0x4000_0000),
    ("WS_OVERLAPPEDWINDOW", 0x00CF_0000),
    ("WS_POPUPWINDOW",      0x8088_0000),
    ("WS_TILEDWINDOW",      0x00CF_0000),
];

#[rustfmt::skip]
const WIN32_WS_EX_CONSTANTS: &[(&str, u32)] = &[
    ("WS_EX_DLGMODALFRAME",       0x0000_0001),
    ("WS_EX_NOPARENTNOTIFY",      0x0000_0004),
    ("WS_EX_TOPMOST",             0x0000_0008),
    ("WS_EX_ACCEPTFILES",         0x0000_0010),
    ("WS_EX_TRANSPARENT",         0x0000_0020),
    ("WS_EX_MDICHILD",            0x0000_0040),
    ("WS_EX_TOOLWINDOW",          0x0000_0080),
    ("WS_EX_WINDOWEDGE",          0x0000_0100),
    ("WS_EX_CLIENTEDGE",          0x0000_0200),
    ("WS_EX_CONTEXTHELP",         0x0000_0400),
    ("WS_EX_RIGHT",               0x0000_1000),
    ("WS_EX_RTLREADING",          0x0000_2000),
    ("WS_EX_LEFTSCROLLBAR",       0x0000_4000),
    ("WS_EX_CONTROLPARENT",       0x0001_0000),
    ("WS_EX_STATICEDGE",          0x0002_0000),
    ("WS_EX_APPWINDOW",           0x0004_0000),
    ("WS_EX_LAYERED",             0x0008_0000),
    ("WS_EX_NOINHERITLAYOUT",     0x0010_0000),
    ("WS_EX_NOREDIRECTIONBITMAP", 0x0020_0000),
    ("WS_EX_LAYOUTRTL",           0x0040_0000),
    ("WS_EX_COMPOSITED",          0x0200_0000),
    ("WS_EX_NOACTIVATE",          0x0800_0000),
    ("WS_EX_OVERLAPPEDWINDOW",    0x0000_0300),
    ("WS_EX_PALETTEWINDOW",       0x0000_0188),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn macos_fields(role: Option<&str>, subrole: Option<&str>) -> WindowHookFields {
        WindowHookFields {
            title: Some("Test".into()),
            application: Some("App".into()),
            platform: Some(WindowHookPlatformFields::Macos {
                bundle_id: Some("com.test".into()),
                role: role.map_or(AttributeValue::Absent, |value| {
                    AttributeValue::Value(value.to_owned())
                }),
                subrole: subrole.map_or(AttributeValue::Absent, |value| {
                    AttributeValue::Value(value.to_owned())
                }),
                position_settable: Some(true),
                size_settable: Some(true),
                main_settable: Some(true),
            }),
        }
    }

    fn windows_fields(style: u32, ex_style: u32, is_owned: bool) -> WindowHookFields {
        WindowHookFields {
            title: Some("Test".into()),
            application: Some("App".into()),
            platform: Some(WindowHookPlatformFields::Windows {
                process: "test.exe".into(),
                process_path: None,
                class: None,
                aumid: None,
                style,
                ex_style,
                is_owned,
            }),
        }
    }

    #[test]
    fn runtime_constants_match_luals_declarations() {
        let declared = META_LUA
            .lines()
            .filter_map(|line| line.strip_suffix(" = nil"))
            .collect::<BTreeSet<_>>();
        let expected_apple = APPLE_ROLE_CONSTANTS
            .iter()
            .chain(APPLE_SUBROLE_CONSTANTS)
            .copied()
            .collect::<BTreeSet<_>>();
        let declared_apple = declared
            .iter()
            .copied()
            .filter(|name| name.starts_with("AX"))
            .collect::<BTreeSet<_>>();
        assert_eq!(declared_apple, expected_apple);

        let expected_styles = WIN32_WS_CONSTANTS
            .iter()
            .chain(WIN32_WS_EX_CONSTANTS)
            .map(|(name, value)| {
                assert_ne!(*value, 0, "zero-valued style {name} must remain absent");
                *name
            })
            .collect::<BTreeSet<_>>();
        let declared_styles = declared
            .iter()
            .copied()
            .filter(|name| name.starts_with("WS_"))
            .collect::<BTreeSet<_>>();
        assert_eq!(declared_styles, expected_styles);
        assert!(!declared.contains("WS_OVERLAPPED"));
        assert!(!declared.contains("WS_TILED"));
    }

    #[test]
    fn luals_types_and_hook_signatures_use_the_dome_namespace() {
        for line in META_LUA.lines() {
            if let Some(name) = line
                .strip_prefix("---@class ")
                .or_else(|| line.strip_prefix("---@alias "))
                .and_then(|declaration| declaration.split_whitespace().next())
            {
                assert!(name.starts_with("dome."), "unprefixed LuaLS type: {line}");
            }
        }
        assert!(META_LUA.contains("---@field on_window_detected? fun(window: dome.HookWindow)"));
        assert!(
            META_LUA.contains("---@field on_window_state_changed? fun(window: dome.HookWindow)")
        );
    }

    #[test]
    fn missing_role_is_opaque() {
        let lua = mlua::Lua::new();
        let absent = role_value(&lua, &AttributeValue::Absent).unwrap();
        assert!(matches!(absent, mlua::Value::UserData(_)));
        assert_eq!(
            lua.load("return tostring(...)")
                .call::<String>(absent)
                .unwrap(),
            "<none>"
        );
    }

    #[test]
    fn style_has_accepts_registered_32_bit_masks_without_truncation() {
        let lua = mlua::Lua::new();
        register_constants(&lua).unwrap();
        let flags = lua.create_userdata(StyleFlags(0x8000_0000)).unwrap();
        lua.globals().set("flags", flags).unwrap();

        assert!(
            lua.load("return flags:has(WS_POPUP)")
                .eval::<bool>()
                .unwrap()
        );
        assert!(
            !lua.load("return flags:has(WS_POPUPWINDOW)")
                .eval::<bool>()
                .unwrap()
        );
        assert!(lua.load("return flags:has(0)").eval::<bool>().is_err());
        assert!(lua.load("return flags:has(1.5)").eval::<bool>().is_err());
        assert!(
            lua.load("return flags:has(0x100000000)")
                .eval::<bool>()
                .is_err()
        );
        assert!(lua.load("return flags:has(1, 2)").eval::<bool>().is_err());
    }

    #[test]
    fn size_value_is_nil_only_when_both_axes_are_unavailable() {
        let lua = mlua::Lua::new();
        assert!(matches!(
            size_value(&lua, None, None).unwrap(),
            mlua::Value::Nil
        ));
        let mlua::Value::Table(size) = size_value(&lua, Some(40.0), None).unwrap() else {
            panic!("a partially known size must be a table");
        };
        assert_eq!(size.get::<f64>("width").unwrap(), 40.0);
        assert!(size.get::<mlua::Value>("height").unwrap().is_nil());
        assert!(size.is_readonly());
    }

    #[test]
    fn macos_private_default_evidence_is_applied() {
        let mut fields = macos_fields(Some("AXWindow"), Some("AXStandardWindow"));
        let Some(WindowHookPlatformFields::Macos {
            position_settable,
            size_settable,
            main_settable,
            ..
        }) = &mut fields.platform
        else {
            unreachable!()
        };
        *position_settable = Some(false);
        *size_settable = Some(false);
        *main_settable = Some(false);

        assert!(should_detected_default_unmanage(
            &fields,
            false,
            Some(false),
            None,
            Some(false),
            &[]
        ));
        assert!(!should_detected_default_unmanage(
            &macos_fields(Some("AXWindow"), Some("AXStandardWindow")),
            false,
            Some(true),
            None,
            Some(false),
            &[]
        ));
    }

    #[test]
    fn native_fullscreen_waives_only_macos_position_capability() {
        let mut fields = macos_fields(Some("AXWindow"), Some("AXStandardWindow"));
        let Some(WindowHookPlatformFields::Macos {
            position_settable, ..
        }) = &mut fields.platform
        else {
            unreachable!()
        };
        *position_settable = Some(false);

        assert!(!should_detected_default_unmanage(
            &fields,
            true,
            Some(true),
            None,
            Some(true),
            &[]
        ));

        for unavailable_capability in ["size", "main"] {
            let mut fields = macos_fields(Some("AXWindow"), Some("AXStandardWindow"));
            let Some(WindowHookPlatformFields::Macos {
                size_settable,
                main_settable,
                ..
            }) = &mut fields.platform
            else {
                unreachable!()
            };
            match unavailable_capability {
                "size" => *size_settable = Some(false),
                "main" => *main_settable = Some(false),
                _ => unreachable!(),
            }
            assert!(
                should_detected_default_unmanage(&fields, true, Some(true), None, Some(true), &[]),
                "native fullscreen must not waive {unavailable_capability}_settable"
            );
        }

        let fields = macos_fields(Some("AXWindow"), Some("AXStandardWindow"));
        assert!(
            should_detected_default_unmanage(&fields, true, Some(false), None, Some(true), &[]),
            "native fullscreen must not waive non-root status"
        );
    }

    #[test]
    fn windows_private_default_evidence_is_applied() {
        let fields = windows_fields(0, 0, false);
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            Some(false),
            None,
            None,
            &[]
        ));
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            Some(true),
            Some(true),
            None,
            &[]
        ));
    }

    #[test]
    fn macos_standard_window_is_not_unmanaged() {
        let fields = macos_fields(Some("AXWindow"), Some("AXStandardWindow"));
        assert!(!should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn macos_non_axwindow_role_is_unmanaged() {
        let fields = macos_fields(Some("AXGroup"), Some("AXStandardWindow"));
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn macos_non_standard_subrole_is_unmanaged() {
        let fields = macos_fields(Some("AXWindow"), Some("AXDialog"));
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn macos_missing_role_is_unmanaged() {
        let fields = macos_fields(None, Some("AXStandardWindow"));
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_toolwindow_is_unmanaged() {
        let fields = windows_fields(0, 0x0000_0080, false);
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_noactivate_is_unmanaged() {
        let fields = windows_fields(0, 0x0800_0000, false);
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_transparent_is_unmanaged() {
        let fields = windows_fields(0, 0x0000_0020, false);
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_dlgmodalframe_is_unmanaged_even_with_appwindow() {
        for ex_style in [0x0000_0001, 0x0004_0001] {
            let fields = windows_fields(0x8000_0000, ex_style, false);
            assert!(should_detected_default_unmanage(
                &fields,
                false,
                None,
                None,
                None,
                &[]
            ));
        }
    }

    #[test]
    fn windows_frameless_popup_is_unmanaged() {
        // WS_POPUP without WS_CAPTION and not fullscreen.
        let fields = windows_fields(0x8000_0000, 0, false);
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_popup_with_partial_caption_is_unmanaged() {
        for partial_caption in [0x0080_0000, 0x0040_0000] {
            let fields = windows_fields(0x8000_0000 | partial_caption, 0, false);
            assert!(should_detected_default_unmanage(
                &fields,
                false,
                None,
                None,
                None,
                &[]
            ));
        }
    }

    #[test]
    fn windows_frameless_popup_fullscreen_is_not_unmanaged() {
        let fields = windows_fields(0x8000_0000, 0, false);
        assert!(!should_detected_default_unmanage(
            &fields,
            true,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_captioned_popup_is_not_unmanaged() {
        // WS_POPUP | WS_CAPTION.
        let fields = windows_fields(0x80C0_0000, 0, false);
        assert!(!should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_owned_without_appwindow_is_unmanaged() {
        let fields = windows_fields(0, 0, true);
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_owned_with_appwindow_is_not_unmanaged() {
        let fields = windows_fields(0, 0x0004_0000, true);
        assert!(!should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn windows_standard_window_is_not_unmanaged() {
        let fields = windows_fields(0x00CF_0000, 0, false);
        assert!(!should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[]
        ));
    }

    #[test]
    fn changed_default_unmanages_only_named_zebar_bars_on_windows() {
        let mut zebar = windows_fields(0, 0, false);
        let Some(WindowHookPlatformFields::Windows { process, .. }) = &mut zebar.platform else {
            unreachable!()
        };
        *process = "ZEBAR.EXE".into();
        zebar.title = Some("Zebar - dome".into());
        assert!(should_changed_default_unmanage(&zebar));

        zebar.title = Some("Settings - Zebar".into());
        assert!(!should_changed_default_unmanage(&zebar));
        zebar.title = Some(String::new());
        assert!(!should_changed_default_unmanage(&zebar));

        let mut other_process = zebar.clone();
        let Some(WindowHookPlatformFields::Windows { process, .. }) = &mut other_process.platform
        else {
            unreachable!()
        };
        *process = "other.exe".into();
        other_process.title = Some("Zebar - other".into());
        assert!(!should_changed_default_unmanage(&other_process));

        let mut macos = macos_fields(Some("AXWindow"), Some("AXStandardWindow"));
        macos.title = Some("Zebar - macOS".into());
        assert!(!should_changed_default_unmanage(&macos));
    }

    #[test]
    fn bundled_matcher_unmanages_matching_window() {
        let matcher = WindowMatcher {
            title: Some("Test".into()),
            ..Default::default()
        };
        let fields = macos_fields(Some("AXWindow"), Some("AXStandardWindow"));
        assert!(should_detected_default_unmanage(
            &fields,
            false,
            None,
            None,
            None,
            &[matcher]
        ));
    }
}
