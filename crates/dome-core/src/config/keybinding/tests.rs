//! Keymap loading tests: a Lua config goes in and the published bindings come
//! out. No binding runs and no Core is involved.

use crate::config::{Keystroke, LuaRuntime, Modifiers};
use crate::core::Length;
use crate::tests::fixtures::configuration::{load_config, try_load_config};

#[test]
fn load_keymaps_table_replaces_bundled_and_absent_or_non_table_keeps_bundled() {
    let bundled = load_config("return dome.defaults()").keymaps;
    assert!(!bundled.is_empty());
    assert_eq!(load_config("return {}").keymaps, bundled);
    let loaded = load_config("return { keymaps = 5, border_size = 7 }");
    assert_eq!(loaded.keymaps, bundled);
    assert_eq!(loaded.config.tiling.border_size, Length::new(7));
    let loaded = load_config(
        "return { keymaps = { main = { ['meta+h'] = function(a) a.focus_left() end } } }",
    );
    assert_eq!(loaded.keymaps, ["main meta+h"]);
}

/// Unlike `load_config`, keeps modes that bind no keystroke.
fn published_modes(source: &str) -> Vec<String> {
    let (runtime, _) = futures::executor::block_on(LuaRuntime::load(
        "config.lua".to_owned(),
        "layout.lua".to_owned(),
        Ok(source.to_owned()),
    ))
    .expect("the test config loads");
    let mut modes: Vec<String> = runtime.published_keymaps().into_keys().collect();
    modes.sort();
    modes
}

#[test]
fn load_keymaps_with_several_modes_publishes_each_mode() {
    let source = "return { keymaps = {
            main = {
                ['meta+h'] = function(a) a.focus_left() end,
                ['meta+r'] = function(a) a.mode('resize') end,
            },
            resize = {
                h = function(a) a.focus_left() end,
                escape = function(a) a.mode('main') end,
            },
            disabled = {},
        } }";
    assert_eq!(
        load_config(source).keymaps,
        ["main meta+h", "main meta+r", "resize escape", "resize h"]
    );
    assert_eq!(published_modes(source), ["disabled", "main", "resize"]);
    let empty = "return { keymaps = { main = {}, resize = {} } }";
    assert!(load_config(empty).keymaps.is_empty());
    assert_eq!(published_modes(empty), ["main", "resize"]);
}

#[test]
fn load_unusable_binding_drops_it_and_keeps_rest() {
    let loaded = load_config(
        "return { keymaps = {
            main = {
                ['meta+a'] = function(a) a.focus_left() end,
                ['unkmod+h'] = function(a) a.focus_left() end,
                ['meta+b'] = 'focus left',
                [''] = function(a) a.close() end,
            },
            resize = 5,
            [''] = { h = function(a) a.focus_left() end },
            [false] = { h = function(a) a.focus_left() end },
        } }",
    );
    assert_eq!(loaded.keymaps, ["main meta+a"]);
}

const SPELLINGS: [(&str, &str); 35] = [
    ("tostring(Meta + 'h')", "meta+h"),
    ("tostring(Meta) .. '+h'", "meta+h"),
    ("Meta + 'h'", "meta+h"),
    ("Cmd + 'h'", "meta+h"),
    ("Win + 'h'", "meta+h"),
    ("'cmd+h'", "meta+h"),
    ("'Meta+H'", "meta+h"),
    ("Option + 'a'", "alt+a"),
    ("Opt + 'a'", "alt+a"),
    ("'option+a'", "alt+a"),
    ("Control + 'c'", "ctrl+c"),
    ("'control+c'", "ctrl+c"),
    ("(Ctrl + Meta) + 'y'", "meta+ctrl+y"),
    ("(Cmd + Control) + 'y'", "meta+ctrl+y"),
    ("Meta + Alt + Ctrl + Shift + 'x'", "meta+ctrl+alt+shift+x"),
    ("Space", "space"),
    ("Meta + Space", "meta+space"),
    ("Meta + 'space'", "meta+space"),
    ("'meta+space'", "meta+space"),
    ("Enter", "return"),
    ("Return", "return"),
    ("'enter'", "return"),
    ("Meta + 'enter'", "meta+return"),
    ("'Meta+Enter'", "meta+return"),
    ("Meta + Shift + Enter", "meta+shift+return"),
    ("Esc", "escape"),
    ("Escape", "escape"),
    ("Tab", "tab"),
    ("Backspace", "backspace"),
    ("Up", "up"),
    ("Down", "down"),
    ("Left", "left"),
    ("Right", "right"),
    ("Ctrl + Left", "ctrl+left"),
    ("'ctrl+left'", "ctrl+left"),
];

#[test]
fn load_keystroke_spellings_parse_one_canonical_keystroke() {
    for (expression, expected) in SPELLINGS {
        let loaded = load_config(&format!(
            "return {{ keymaps = {{ main = {{ [{expression}] = function(a) a.close() end }} }} }}"
        ));
        assert_eq!(loaded.keymaps, [format!("main {expected}")], "{expression}");
    }
    let loaded = load_config(
        "return { keymaps = { main = {
            [Meta + Space] = function(a) a.close() end,
            ['meta+space'] = function(a) a.close() end,
        } } }",
    );
    assert_eq!(loaded.keymaps, ["main meta+space"]);
}

#[test]
fn load_second_dome_defaults_call_returns_fresh_table() {
    let bundled = load_config("return dome.defaults()").keymaps;
    assert!(!bundled.iter().any(|binding| binding == "main meta+x"));
    let loaded = load_config(
        "local config = dome.defaults()
        config.keymaps.main[Meta + 'x'] = function(a) a.close() end
        local second = dome.defaults()
        second.border_size = 7
        return second",
    );
    assert_eq!(loaded.config.tiling.border_size, Length::new(7));
    assert_eq!(loaded.keymaps, bundled);
}

#[test]
fn load_edited_defaults_changes_only_edited_bindings() {
    let mut expected = load_config("return dome.defaults()").keymaps;
    assert!(expected.iter().any(|binding| binding == "main alt+l"));
    expected.retain(|binding| binding != "main alt+l");
    expected.push("main meta+x".to_owned());
    expected.sort();
    let loaded = load_config(
        "local config = dome.defaults()
        config.keymaps.main[Meta + 'x'] = function(a) a.execute('added') end
        config.keymaps.main[Alt + 'h'] = function(a) a.execute('replaced') end
        config.keymaps.main[Alt + 'l'] = nil
        return { keymaps = config.keymaps }",
    );
    assert_eq!(loaded.keymaps, expected);
}

fn alt_swapped_for_meta(binding: &str) -> String {
    let (mode, keystroke) = binding
        .split_once(' ')
        .expect("parsed binding has mode and keystroke");
    let mut keystroke: Keystroke = keystroke.parse().expect("parsed keystroke parses");
    keystroke.modifiers.remove(Modifiers::ALT);
    keystroke.modifiers.insert(Modifiers::META);
    format!("{mode} {keystroke}")
}

#[test]
fn load_with_default_modifier_swaps_modifier_and_rejects_others() {
    let bundled = load_config("return dome.defaults()").keymaps;
    let mut meta: Vec<String> = bundled
        .iter()
        .map(|binding| alt_swapped_for_meta(binding))
        .collect();
    meta.sort();
    for (modifier, expected) in [("Alt", &bundled), ("Meta", &meta), ("Cmd", &meta)] {
        let loaded = load_config(&format!(
            "local config = dome.with_default_modifier({modifier}).defaults()
            config.border_size = 7
            return config"
        ));
        assert_eq!(
            loaded.config.tiling.border_size,
            Length::new(7),
            "{modifier}"
        );
        assert_eq!(&loaded.keymaps, expected, "{modifier}");
    }
    for modifier in ["Ctrl", "Meta + Ctrl", "'meta'"] {
        assert!(
            try_load_config(&format!(
                "local config = dome.with_default_modifier({modifier}).defaults()
            config.border_size = 7
            return config"
            ))
            .is_err(),
            "{modifier}"
        );
    }
}

#[test]
fn load_invalid_key_expression_fails_load() {
    for expression in [
        "Meta + 'h' + 'j'",
        "Space + Meta",
        "'h' + Meta",
        "Meta + 1",
        "Meta + newproxy()",
        "Meta + ''",
    ] {
        assert!(
            try_load_config(&format!(
                "return {{ border_size = 7, keymaps = {{ main = {{
                [{expression}] = function(a) a.close() end,
            }} }} }}"
            ))
            .is_err(),
            "{expression}"
        );
    }
}
