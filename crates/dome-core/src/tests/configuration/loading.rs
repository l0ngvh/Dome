use crate::tests::fixtures::configuration::{load_missing_config, try_load_config};
use crate::tests::fixtures::{TestDome, monitor, window};
use insta::assert_snapshot;

#[test]
fn boot_with_missing_empty_or_broken_layout_file_loads_no_layout() {
    let mut missing = TestDome::new("return {}");
    missing.open_focused(window("w0"));
    let expected = missing.snapshot();
    assert_snapshot!(expected, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    for layout in [
        "return {}",
        "return { primary = { ['0'] = { layout = 'scrolling' } }",
    ] {
        let mut dome = TestDome::with_layout("return {}", layout);
        dome.open_focused(window("w0"));
        assert_eq!(dome.snapshot(), expected, "{layout}");
    }
}

#[test]
fn reload_broken_config_keeps_last_good_bindings_and_reserved_area() {
    let mut dome = TestDome::new(
        "return {
            keymaps = { main = { ['meta+c'] = function(a) a.execute('kept') end } },
            reserved_area = function() return { top = 2 } end,
        }",
    );
    dome.open_focused(window("w0"));
    assert!(dome.reload("this is not lua {{{").is_none());
    dome.press("main", "meta+c");
    dome.add_monitor(monitor("DELL", [100, 0, 100, 20]));
    assert_snapshot!(dome.snapshot(), @r#"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    effects: execute "kept"
    primary 0,2 100x18 border 1
      w0 1,3 98x16 highlighted spawn=right
    DELL 100,2 100x18 border 1
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    "#);
}

#[test]
fn load_missing_broken_or_non_table_config_fails() {
    let error = load_missing_config()
        .err()
        .expect("missing source must fail");
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound,
    );
    for source in [
        "return { border_size = 7, start_at_login = true",
        "local config = { border_size = 7, start_at_login = true } return 42",
        "local config = { border_size = 7, start_at_login = true }",
        "dome.log_info('valid prefix', setmetatable({}, {
            __tostring = function() error('cannot stringify') end,
        })) return { border_size = 7 }",
        "dome.log_warn(setmetatable({}, {
            __tostring = function() error({}) end,
        })) return { border_size = 7 }",
    ] {
        assert!(try_load_config(source).is_err(), "{source}");
    }
}
