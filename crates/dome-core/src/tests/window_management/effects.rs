use crate::action::Action;
use insta::assert_snapshot;

use crate::tests::fixtures::{TestDome, window};

#[test]
fn run_close_asks_platform_to_close_focused_window_only() {
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Close);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
    ");

    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Close);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    effects: close w0
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w1 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w0                      *  |                      w1                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
}

#[test]
fn run_mode_asks_platform_to_switch_keymap_mode() {
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Mode {
        name: "resize".to_owned(),
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    effects: mode resize
    primary 0,0 100x20 border 1
    ");
}
