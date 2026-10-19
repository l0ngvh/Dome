use crate::action::{Action, FocusTarget, MasterTarget, MoveTarget, TabDirection, ToggleTarget};
use insta::assert_snapshot;

use crate::core::{FractionalLength, LimitObservation, LimitUpdate};
use crate::tests::fixtures::{TestDome, window};

const FLOAT_AND_FULLSCREEN_RULES: &str = r#"return { primary = { ["0"] = {
    layout = "partition_tree",
    float = { { title = "f0" }, { title = "f1" } },
    fullscreen = { { title = "fs0" }, { title = "fs1" } },
} } }"#;

#[test]
fn open_on_empty_workspace_fills_work_area() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    assert_snapshot!(dome.snapshot(), @"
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
}

#[test]
fn open_on_occupied_workspace_takes_even_share_right_of_focus() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 34,1 32x18
      w2 68,1 31x18 highlighted spawn=right
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |              w0             |  |              w1              |  *              w2             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");

    dome.focus(w1);
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 23x18
      w1 26,1 23x18
      w2 76,1 23x18
      w3 51,1 23x18 highlighted spawn=right
                                                                                                        
     +---------------------+  +---------------------+  ***********************  +---------------------+ 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |          w0         |  |          w1         |  *          w3         *  |          w2         | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     +---------------------+  +---------------------+  ***********************  +---------------------+
    ");
}

#[test]
fn open_after_toggle_spawn_wraps_focused_window_in_new_container() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 98x8 highlighted spawn=bottom
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 48x8
      w2 51,11 48x8 highlighted spawn=right
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 48x8
      w2 51,11 48x3
      w3 51,16 48x3 highlighted spawn=bottom
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                      w2                      | 
     |                                              |  +----------------------------------------------+ 
     |                      w1                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                      w3                      * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn open_with_container_highlighted_appends_along_its_split() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5
      w2 51,8 48x4
      w3 51,14 48x5 highlighted spawn=bottom
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                      w3                      * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 34,1 32x18
      w2 68,1 31x18 highlighted spawn=right
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |              w0             |  |              w1              |  *              w2             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");
}

#[test]
fn open_with_container_highlighted_across_its_split_goes_beside_it() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 34,1 32x8
      w2 34,11 32x8
      w3 68,1 31x18 highlighted spawn=right
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |              w1              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  +------------------------------+  *                             * 
     |              w0             |                                    *              w3             * 
     |                             |                                    *                             * 
     |                             |  +------------------------------+  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |              w2              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 51,1 48x8
      w2 1,11 98x8 highlighted spawn=bottom
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w2                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn open_with_tabbed_container_highlighted_splits_beside_it() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 48x16
      w2 51,1 48x18 highlighted spawn=right
      container 0,0 50x20 tabbed active=1 titles=[w0, w1]
    +------------------------------------------------+                                                  
    |          w0            |        [w1]           | ************************************************ 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                      w1                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x6
      w2 1,11 98x8 highlighted spawn=bottom
      container 0,0 100x10 tabbed active=1 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                     [w1]                       |
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                               w1                                               | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w2                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn open_inside_tab_splits_tab_with_its_window() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 48x16
      w2 51,3 48x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                  [Container]                   |
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 31x16
      w2 34,3 32x16
      w3 68,3 31x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                  [Container]                   |
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |              w1             |  |              w2              |  *              w3             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");
}

#[test]
fn open_with_automatic_tiling_spawns_along_longer_side() {
    let mut dome = TestDome::new("return { partition_tree = { automatic_tiling = true } }");
    for title in ["w0", "w1", "w2", "w3", "w4", "w5"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w5 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 15x18
      w1 18,1 14x18
      w2 34,1 15x18
      w3 51,1 15x18
      w4 68,1 14x18
      w5 84,1 15x18 highlighted spawn=bottom
                                                                                                        
     +-------------+  +------------+  +-------------+  +-------------+  +------------+  *************** 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |      w0     |  |     w1     |  |      w2     |  |      w3     |  |     w4     |  *      w5     * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     +-------------+  +------------+  +-------------+  +-------------+  +------------+  ***************
    ");
    dome.open_focused(window("w6"));
    assert_snapshot!(dome.snapshot(), @"
    focused w6 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 15x18
      w1 18,1 14x18
      w2 34,1 15x18
      w3 51,1 15x18
      w4 68,1 14x18
      w5 84,1 15x8
      w6 84,11 15x8 highlighted spawn=right
                                                                                                        
     +-------------+  +------------+  +-------------+  +-------------+  +------------+  +-------------+ 
     |             |  |            |  |             |  |             |  |            |  |             | 
     |             |  |            |  |             |  |             |  |            |  |             | 
     |             |  |            |  |             |  |             |  |            |  |      w5     | 
     |             |  |            |  |             |  |             |  |            |  |             | 
     |             |  |            |  |             |  |             |  |            |  |             | 
     |             |  |            |  |             |  |             |  |            |  |             | 
     |             |  |            |  |             |  |             |  |            |  +-------------+ 
     |      w0     |  |     w1     |  |      w2     |  |      w3     |  |     w4     |                  
     |             |  |            |  |             |  |             |  |            |                  
     |             |  |            |  |             |  |             |  |            |  *************** 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *      w6     * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     |             |  |            |  |             |  |             |  |            |  *             * 
     +-------------+  +------------+  +-------------+  +-------------+  +------------+  ***************
    ");
}

#[test]
fn open_after_rotating_with_automatic_tiling_uses_new_longer_side() {
    let mut dome = TestDome::new("return { partition_tree = { automatic_tiling = true } }");
    for title in ["w0", "w1", "w2", "w3", "w4", "w5"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Direction,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w5 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x1
      w1 1,4 98x2
      w2 1,8 98x1
      w3 1,11 98x1
      w4 1,14 98x2
      w5 1,18 98x1 highlighted spawn=right
                                                                                                        
     +-----------------------------------------------w0-----------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w1-----------------------------------------------+ 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w2-----------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w3-----------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w4-----------------------------------------------+ 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     **************************************************************************************************
    ");
    dome.open_focused(window("w6"));
    assert_snapshot!(dome.snapshot(), @"
    focused w6 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x1
      w1 1,4 98x2
      w2 1,8 98x1
      w3 1,11 98x1
      w4 1,14 98x2
      w5 1,18 48x1
      w6 51,18 48x1 highlighted spawn=right
                                                                                                        
     +-----------------------------------------------w0-----------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w1-----------------------------------------------+ 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w2-----------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w3-----------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------------------------w4-----------------------------------------------+ 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +----------------------w5----------------------+  ************************************************
    ");
}

#[test]
fn run_ignored_or_targetless_verb_changes_nothing() {
    let mut dome = TestDome::new("return {}");
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
    ");
    for verb in [
        Action::Toggle {
            target: ToggleTarget::Spawn,
        },
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
        Action::Toggle {
            target: ToggleTarget::Layout,
        },
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
        Action::Move {
            target: MoveTarget::Left,
        },
    ] {
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?} on empty workspace");
    }

    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float highlighted
                                                                                                        
                                                                                                        
                                                                                                        
              ****************************************                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                  f0                  *                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                                      *                                                  
              ****************************************
    ");
    for verb in [
        Action::Toggle {
            target: ToggleTarget::Spawn,
        },
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
        Action::Toggle {
            target: ToggleTarget::Layout,
        },
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
        Action::Move {
            target: MoveTarget::Left,
        },
    ] {
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?} on float-only workspace");
    }

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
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
    for verb in [
        Action::Focus {
            target: FocusTarget::Left,
        },
        Action::Focus {
            target: FocusTarget::Right,
        },
        Action::Focus {
            target: FocusTarget::Up,
        },
        Action::Focus {
            target: FocusTarget::Down,
        },
        Action::Move {
            target: MoveTarget::Left,
        },
        Action::Move {
            target: MoveTarget::Right,
        },
        Action::Move {
            target: MoveTarget::Up,
        },
        Action::Move {
            target: MoveTarget::Down,
        },
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
        Action::Toggle {
            target: ToggleTarget::Layout,
        },
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Prev,
            },
        },
    ] {
        dome.run_action(verb.clone());
        assert_eq!(
            dome.snapshot(),
            before,
            "{verb:?} on single-window workspace"
        );
    }

    let float_over_tabs = || {
        let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
        dome.open_focused(window("w0"));
        dome.open_focused(window("w1"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Spawn,
        });
        dome.open_focused(window("w2"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Layout,
        });
        let float = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
        (dome, float)
    };
    let (mut dome, float) = float_over_tabs();
    dome.close(float);
    let tiling_focus = dome.snapshot();
    assert_snapshot!(tiling_focus, @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,3 48x16 highlighted spawn=bottom
      container 50,0 50x20 tabbed active=1 titles=[w1, w2]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |          w1            |        [w2]           |
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    for verb in [
        Action::Focus {
            target: FocusTarget::Left,
        },
        Action::Focus {
            target: FocusTarget::Right,
        },
        Action::Focus {
            target: FocusTarget::Up,
        },
        Action::Focus {
            target: FocusTarget::Down,
        },
        Action::Move {
            target: MoveTarget::Left,
        },
        Action::Move {
            target: MoveTarget::Right,
        },
        Action::Move {
            target: MoveTarget::Up,
        },
        Action::Move {
            target: MoveTarget::Down,
        },
        Action::Toggle {
            target: ToggleTarget::Spawn,
        },
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
        Action::Toggle {
            target: ToggleTarget::Layout,
        },
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
    ] {
        let (mut dome, float) = float_over_tabs();
        let before = dome.snapshot();
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?} under focused float");
        dome.close(float);
        assert_eq!(
            dome.snapshot(),
            tiling_focus,
            "{verb:?} moved hidden tiling focus"
        );
    }

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    for verb in [
        Action::Grow,
        Action::Shrink,
        Action::Master {
            target: MasterTarget::More,
        },
        Action::Master {
            target: MasterTarget::Fewer,
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Prev,
            },
        },
    ] {
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?} on two-window split");
    }
}

#[test]
fn toggle_layout_on_split_tabs_it_with_focus_on_active_tab() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w1);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, w1, w2]
    +--------------------------------------------------------------------------------------------------+
    |              w0                |            [w1]               |              w2                 |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x7 highlighted
      w2 1,12 98x7 highlighted
      container 0,0 100x20 tabbed active=1 titles=[w0, Container] highlighted spawn=right
    ****************************************************************************************************
    *                       w0                        |                  [Container]                   *
    *                                                                                                  *
    ****************************************************************************************************
    **                                                                                                **
    **                                                                                                **
    **                                               w1                                               **
    **                                                                                                **
    **                                                                                                **
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    ****************************************************************************************************
    **                                                                                                **
    **                                                                                                **
    **                                               w2                                               **
    **                                                                                                **
    **                                                                                                **
    ****************************************************************************************************
    ****************************************************************************************************
    ");
}

#[test]
fn toggle_layout_on_tabbed_container_restores_alternating_split() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Tab {
            direction: TabDirection::Prev,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w4"));
    assert_snapshot!(dome.snapshot(), @"
    focused w4 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 48x16
      w4 51,3 48x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, Container, Container]
    +--------------------------------------------------------------------------------------------------+
    |              w0                |         [Container]           |           Container             |
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w4                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18 highlighted
      w1 34,1 32x8 highlighted
      w2 68,1 31x8 highlighted
      w3 68,11 31x8 highlighted
      w4 34,11 32x8 highlighted
      container 0,0 100x20 highlighted spawn=right
    ****************************************************************************************************
    ********************************  ********************************  ********************************
    **                             *  *                              *  *                             **
    **                             *  *                              *  *                             **
    **                             *  *              w1              *  *              w2             **
    **                             *  *                              *  *                             **
    **                             *  *                              *  *                             **
    **                             *  *                              *  *                             **
    **                             *  ********************************  ********************************
    **              w0             *                                                                   *
    **                             *                                                                   *
    **                             *  ********************************  ********************************
    **                             *  *                              *  *                             **
    **                             *  *                              *  *                             **
    **                             *  *              w4              *  *              w3             **
    **                             *  *                              *  *                             **
    **                             *  *                              *  *                             **
    **                             *  *                              *  *                             **
    ********************************  ********************************  ********************************
    ****************************************************************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Direction,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w2 1,13 98x6 highlighted spawn=bottom
      container 0,10 100x10 tabbed active=1 titles=[w1, w2]
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
    +--------------------------------------------------------------------------------------------------+
    |                       w1                        |                     [w2]                       |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                               w2                                               * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 48x8
      w2 51,11 48x8 highlighted spawn=bottom
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn toggle_layout_on_nested_container_keeps_its_share_of_parent() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w1);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w2 68,1 31x18
      w3 34,3 32x16 highlighted spawn=bottom
      container 33,0 34x20 tabbed active=1 titles=[w1, w3]
                                     +--------------------------------+                                 
     +-----------------------------+ |      w1        |    [w3]       | +-----------------------------+ 
     |                             |                                    |                             | 
     |                             |  ********************************  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |              w0             |  *                              *  |              w2             | 
     |                             |  *              w3              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
    ");
}

#[test]
fn focus_tab_next_and_prev_cycle_active_tab_and_wrap() {
    insta::allow_duplicates! {
        for highlight_container in [false, true] {
            let mut settings = insta::Settings::clone_current();
            settings.set_snapshot_suffix(format!("highlight_container={highlight_container}"));
            let _settings = settings.bind_to_scope();
            let mut dome = TestDome::new("return {}");
            dome.open_focused(window("w0"));
            dome.open_focused(window("w1"));
            dome.open_focused(window("w2"));
            dome.run_action(Action::Toggle { target: ToggleTarget::Layout });
            if highlight_container {
                dome.run_action(Action::Focus { target: FocusTarget::Parent });
            }
            dome.run_action(Action::Focus { target: FocusTarget::Tab { direction: TabDirection::Next } });
            assert_snapshot!(dome.snapshot(), @"
            focused w0 on primary
            workspaces: 0 on primary (focused)
            primary 0,0 100x20 border 1
              w0 1,3 98x16 highlighted spawn=right
              container 0,0 100x20 tabbed active=0 titles=[w0, w1, w2]
            +--------------------------------------------------------------------------------------------------+
            |             [w0]               |             w1                |              w2                 |
                                                                                                                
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
            ");
            dome.run_action(Action::Focus { target: FocusTarget::Tab { direction: TabDirection::Next } });
            assert_snapshot!(dome.snapshot(), @"
            focused w1 on primary
            workspaces: 0 on primary (focused)
            primary 0,0 100x20 border 1
              w1 1,3 98x16 highlighted spawn=right
              container 0,0 100x20 tabbed active=1 titles=[w0, w1, w2]
            +--------------------------------------------------------------------------------------------------+
            |              w0                |            [w1]               |              w2                 |
                                                                                                                
             ************************************************************************************************** 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                               w1                                               * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             **************************************************************************************************
            ");
            dome.run_action(Action::Focus { target: FocusTarget::Tab { direction: TabDirection::Prev } });
            assert_snapshot!(dome.snapshot(), @"
            focused w0 on primary
            workspaces: 0 on primary (focused)
            primary 0,0 100x20 border 1
              w0 1,3 98x16 highlighted spawn=right
              container 0,0 100x20 tabbed active=0 titles=[w0, w1, w2]
            +--------------------------------------------------------------------------------------------------+
            |             [w0]               |             w1                |              w2                 |
                                                                                                                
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
            ");
            dome.run_action(Action::Focus { target: FocusTarget::Tab { direction: TabDirection::Prev } });
            assert_snapshot!(dome.snapshot(), @"
            focused w2 on primary
            workspaces: 0 on primary (focused)
            primary 0,0 100x20 border 1
              w2 1,3 98x16 highlighted spawn=right
              container 0,0 100x20 tabbed active=2 titles=[w0, w1, w2]
            +--------------------------------------------------------------------------------------------------+
            |              w0                |             w1                |             [w2]                |
                                                                                                                
             ************************************************************************************************** 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                               w2                                               * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             *                                                                                                * 
             **************************************************************************************************
            ");
        }
    }
}

#[test]
fn focus_tab_onto_nested_container_focuses_its_last_focused_window() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    let w2 = dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.focus(w2);
    dome.run_action(Action::Focus {
        target: FocusTarget::Tab {
            direction: TabDirection::Prev,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Tab {
            direction: TabDirection::Next,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 31x16
      w2 34,3 32x16 highlighted spawn=right
      w3 68,3 31x16
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                  [Container]                   |
                                                                                                        
     +-----------------------------+  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |              w1             |  *              w2              *  |              w3             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
    ");
}

#[test]
fn focus_on_hidden_tab_window_activates_its_tab() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.focus(w0);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=0 titles=[w0, w1, w2]
    +--------------------------------------------------------------------------------------------------+
    |             [w0]               |             w1                |              w2                 |
                                                                                                        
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
    ");
}

#[test]
fn close_active_tab_window_activates_tab_before_it() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    let w3 = dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.focus(w0);
    dome.close(w3);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted spawn=right
      w2 51,3 48x16
      container 50,0 50x20 tabbed active=1 titles=[w1, w2]
                                                      +------------------------------------------------+
     ************************************************ |          w1            |        [w2]           |
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w0                      *  |                                              | 
     *                                              *  |                      w2                      | 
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
fn close_inactive_tab_window_keeps_active_tab() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    let w3 = dome.open_focused(window("w3"));
    dome.focus(w1);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.close(w0);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=0 titles=[w1, w2, w3]
    +--------------------------------------------------------------------------------------------------+
    |             [w1]               |             w2                |              w3                 |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    dome.close(w3);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=0 titles=[w1, w2]
    +--------------------------------------------------------------------------------------------------+
    |                      [w1]                       |                      w2                        |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn click_tab_activates_tab_and_ignores_missing_child() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.click_tab_index(dome.tab_container(&["w0", "w1", "w2"]), 0);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=0 titles=[w0, w1, w2]
    +--------------------------------------------------------------------------------------------------+
    |             [w0]               |             w1                |              w2                 |
                                                                                                        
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
    ");
    dome.click_tab(
        dome.tab_container(&["w0", "w1", "w2"]),
        crate::Child::Window(crate::WindowHandle::new(isize::MAX)),
    );
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn toggle_layout_with_tab_bar_taller_than_container_places_no_window() {
    let mut dome = TestDome::new("return { partition_tree = { tab_bar_height = 25 } }");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container 0,0 100x20 tabbed active=1 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                       w0                        |                     [w1]                       |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    ");
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                       w0                        |                  [Container]                   |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    ");
}

#[test]
fn open_inside_tab_places_windows_below_tall_tab_bar() {
    let mut dome = TestDome::new("return { partition_tree = { tab_bar_height = 15 } }");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,16 48x3
      w2 51,16 48x3 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                       w0                        |                  [Container]                   |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                      w1                      |  *                      w2                      * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn nested_tab_bars_exhaust_window_and_deeper_container_height() {
    let mut dome = TestDome::new("return { partition_tree = { tab_bar_height = 15 } }");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
      container 0,15 100x5 tabbed active=1 titles=[w1, w2]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                       w0                        |                  [Container]                   |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                       w1                        |                     [w2]                       |
    |                                                 |                                                |
    |                                                 |                                                |
    ");
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
      container 0,15 100x5 tabbed active=1 titles=[w1, Container]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                       w0                        |                  [Container]                   |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    |                                                 |                                                |
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                       w1                        |                  [Container]                   |
    |                                                 |                                                |
    |                                                 |                                                |
    ");
}

#[test]
fn set_constraint_on_partition_tree_window_keeps_even_split() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    for observed in [
        LimitObservation {
            min_width: LimitUpdate::Set(FractionalLength::new(60.0)),
            ..Default::default()
        },
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(20.0)),
            ..Default::default()
        },
        LimitObservation {
            min_height: LimitUpdate::Set(FractionalLength::new(60.0)),
            ..Default::default()
        },
        LimitObservation {
            min_width: LimitUpdate::Cleared,
            max_width: LimitUpdate::Cleared,
            min_height: LimitUpdate::Cleared,
            ..Default::default()
        },
    ] {
        dome.set_constraint(w0, observed);
        assert_eq!(dome.snapshot(), before, "{observed:?}");
    }

    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 98x8 highlighted spawn=bottom
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    for min_height in [
        LimitUpdate::Set(FractionalLength::new(60.0)),
        LimitUpdate::Cleared,
    ] {
        dome.set_constraint(
            w0,
            LimitObservation {
                min_height,
                ..Default::default()
            },
        );
        assert_eq!(
            dome.snapshot(),
            before,
            "vertical split with {min_height:?}"
        );
    }

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                     [w1]                       |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    dome.set_constraint(
        w1,
        LimitObservation {
            min_height: LimitUpdate::Set(FractionalLength::new(60.0)),
            ..Default::default()
        },
    );
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn reload_with_new_tab_bar_height_relays_every_workspace() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.reload("return { partition_tree = { tab_bar_height = 4 } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w3 1,5 98x14 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w2, w3]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                       w2                        |                     [w3]                       |
    |                                                 |                                                |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w3                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      w1 1,5 98x14 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                       w0                        |                     [w1]                       |
    |                                                 |                                                |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn focus_direction_inside_split_moves_highlight_to_neighbour() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted spawn=right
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8 highlighted spawn=bottom
      w1 1,11 98x8
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     ************************************************************************************************** 
                                                                                                        
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w1                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 98x8 highlighted spawn=bottom
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn focus_direction_past_split_end_climbs_to_ancestor_sibling() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 1,11 98x8 highlighted spawn=bottom
      w2 51,1 48x8
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted spawn=right
      w2 51,3 48x7
      w3 51,12 48x7
      container 50,0 50x20 tabbed active=1 titles=[w1, Container]
                                                      +------------------------------------------------+
     ************************************************ |          w1            |     [Container]       |
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w2                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w0                      *  +----------------------------------------------+ 
     *                                              *                                                   
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w3                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
}

#[test]
fn focus_direction_into_container_lands_on_its_last_focused_window() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let w2 = dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.focus(w2);
    dome.focus(w0);
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5
      w2 51,8 48x4 highlighted spawn=bottom
      w3 51,14 48x5
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                      w0                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w3                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
}

#[test]
fn focus_direction_at_workspace_edge_changes_nothing() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    for command in [
        Action::Focus {
            target: FocusTarget::Right,
        },
        Action::Focus {
            target: FocusTarget::Up,
        },
        Action::Focus {
            target: FocusTarget::Down,
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?} at right edge");
    }
    dome.focus(w0);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted spawn=right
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
    for command in [
        Action::Focus {
            target: FocusTarget::Left,
        },
        Action::Focus {
            target: FocusTarget::Up,
        },
        Action::Focus {
            target: FocusTarget::Down,
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?} at left edge");
    }
}

#[test]
fn focus_parent_highlights_nested_visible_leaves_without_descendant_spawn() {
    let mut dome = TestDome::with_layout(
        "return { partition_tree = { automatic_tiling = false, tab_bar_height = 4 } }",
        r#"return { primary = { ["0"] = {
            layout = "partition_tree",
            tree = { split = "horizontal", children = {
                { split = "vertical", children = {
                    { split = "horizontal", children = { { title = "a" }, { title = "b" } } },
                    { split = "tabbed", children = {
                        { split = "horizontal", children = { { title = "c" }, { title = "d" } } },
                        { title = "e" },
                    } },
                } },
                { title = "f" },
            } },
        } } }"#,
    );
    let windows = ["a", "b", "c", "d", "e", "f"].map(|title| dome.open_focused(window(title)));
    dome.focus(windows[2]);
    dome.focus(windows[0]);
    for _ in 0..2 {
        dome.run_action(Action::Focus {
            target: FocusTarget::Parent,
        });
    }
    let selected = dome.snapshot();
    let placement_lines: Vec<_> = selected
        .lines()
        .filter(|line| line.starts_with("  "))
        .collect();
    assert_eq!(
        &placement_lines[..5],
        &[
            "  a 1,1 23x8 highlighted",
            "  b 26,1 23x8 highlighted",
            "  c 1,15 23x4 highlighted",
            "  d 26,15 23x4 highlighted",
            "  f 51,1 48x18",
        ]
    );
    assert_eq!(
        placement_lines
            .iter()
            .filter(|line| line.contains("spawn="))
            .count(),
        1
    );
    assert_eq!(
        placement_lines
            .iter()
            .filter(|line| line.contains("container") && line.contains("highlighted"))
            .count(),
        1
    );
    assert!(selected.starts_with("focused none on primary\n"));
    let grid: Vec<_> = selected.lines().filter(|line| line.len() == 100).collect();
    assert_eq!(grid.len(), 20);
    for row in [1, 8, 15, 18] {
        for columns in [1..24, 26..49] {
            assert!(
                grid[row][columns].chars().all(|cell| cell == '*'),
                "{selected}"
            );
        }
    }
    dome.update_monitor(
        crate::MonitorHandle::new(0),
        crate::tests::fixtures::monitor("primary", [0, 0, 100, 4]),
        None,
    );
    let clipped = dome.snapshot();
    let placement_lines: Vec<_> = clipped
        .lines()
        .filter(|line| line.starts_with("  "))
        .collect();
    assert_eq!(
        &placement_lines[..3],
        &[
            "  a 1,1 23x0 highlighted off-screen",
            "  b 26,1 23x0 highlighted off-screen",
            "  f 51,1 48x2",
        ]
    );
    assert!(!placement_lines.iter().any(|line| line.starts_with("  c ")
        || line.starts_with("  d ")
        || line.starts_with("  e ")));
    assert_eq!(
        placement_lines
            .iter()
            .filter(|line| line.contains("spawn="))
            .count(),
        1
    );
}

#[test]
fn focus_parent_climbs_one_container_and_stops_at_root() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8 highlighted
      w2 51,11 48x8 highlighted
      container 50,0 50x20 highlighted spawn=bottom
                                                      **************************************************
     +----------------------------------------------+ **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w1                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **************************************************
     |                      w0                      | *                                                *
     |                                              | *                                                *
     |                                              | **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w2                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     +----------------------------------------------+ **************************************************
                                                      **************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w1 51,1 48x8 highlighted
      w2 51,11 48x8 highlighted
      container 0,0 100x20 highlighted spawn=right
    ****************************************************************************************************
    *************************************************  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                      w1                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *************************************************
    **                      w0                      *                                                  *
    **                                              *                                                  *
    **                                              *  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                      w2                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    *************************************************  *************************************************
    ****************************************************************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn move_direction_along_split_swaps_with_neighbour() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w0);
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 34,1 32x18 highlighted spawn=right
      w1 1,1 31x18
      w2 68,1 31x18
                                                                                                        
     +-----------------------------+  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |              w1             |  *              w0              *  |              w2             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
    ");

    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,11 98x8 highlighted spawn=bottom
      w1 1,1 98x8
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w1                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn move_direction_out_of_container_lands_beside_it_in_ancestor() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.focus(w1);
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 68,1 31x18 highlighted spawn=right
      w2 34,1 32x18
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |              w0             |  |              w2              |  *              w1             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 68,1 31x18
      w2 34,1 32x18 highlighted spawn=right
                                                                                                        
     +-----------------------------+  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |              w0             |  *              w2              *  |              w1             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w2 68,3 31x16
      w3 34,1 32x18 highlighted spawn=right
      container 67,0 33x20 tabbed active=1 titles=[w1, w2]
                                                                       +-------------------------------+
     +-----------------------------+  ******************************** |      w1       |    [w2]       |
     |                             |  *                              *                                  
     |                             |  *                              *  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |              w0             |  *              w3              *  |                             | 
     |                             |  *                              *  |              w2             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
    ");
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 34,1 32x8
      w2 34,11 32x8
      w3 68,1 31x18 highlighted spawn=right
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |              w1              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  +------------------------------+  *                             * 
     |              w0             |                                    *              w3             * 
     |                             |                                    *                             * 
     |                             |  +------------------------------+  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |              w2              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");
}

#[test]
fn move_direction_without_ancestor_on_axis_wraps_root_in_new_split() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w1);
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 1,11 98x8 highlighted spawn=bottom
      w2 51,1 48x8
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let middle = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(middle);
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,11 48x8
      w1 1,1 98x8 highlighted spawn=bottom
      w2 51,11 48x8
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     ************************************************************************************************** 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
}

#[test]
fn move_container_into_parent_of_same_direction_flips_it() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w4"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5
      w2 51,8 48x4
      w3 51,14 23x5 highlighted
      w4 76,14 23x5 highlighted
      container 50,13 50x7 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              | **************************************************
     |                                              | ************************  ************************
     |                                              | **                     *  *                     **
     |                                              | **          w3         *  *          w4         **
     |                                              | **                     *  *                     **
     +----------------------------------------------+ ************************  ************************
                                                      **************************************************
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 68,1 31x8
      w2 68,11 31x8
      w3 34,1 32x8 highlighted
      w4 34,11 32x8 highlighted
      container 33,0 34x20 highlighted spawn=right
                                     **********************************                                 
     +-----------------------------+ ********************************** +-----------------------------+ 
     |                             | **                              ** |                             | 
     |                             | **                              ** |                             | 
     |                             | **              w3              ** |              w1             | 
     |                             | **                              ** |                             | 
     |                             | **                              ** |                             | 
     |                             | **                              ** |                             | 
     |                             | ********************************** +-----------------------------+ 
     |              w0             | *                                *                                 
     |                             | *                                *                                 
     |                             | ********************************** +-----------------------------+ 
     |                             | **                              ** |                             | 
     |                             | **                              ** |                             | 
     |                             | **              w4              ** |              w2             | 
     |                             | **                              ** |                             | 
     |                             | **                              ** |                             | 
     |                             | **                              ** |                             | 
     +-----------------------------+ ********************************** +-----------------------------+ 
                                     **********************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w4"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Direction,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 31x8
      w2 34,11 32x8
      w3 68,11 31x3 highlighted
      w4 68,16 31x3 highlighted
      container 67,10 33x10 highlighted spawn=right
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                       *********************************
     +-----------------------------+  +------------------------------+ *********************************
     |                             |  |                              | **              w3             **
     |                             |  |                              | *********************************
     |              w1             |  |              w2              | *                               *
     |                             |  |                              | *                               *
     |                             |  |                              | *********************************
     |                             |  |                              | **              w4             **
     +-----------------------------+  +------------------------------+ *********************************
                                                                       *********************************
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x5
      w1 1,14 48x5
      w2 51,14 48x5
      w3 1,8 48x4 highlighted
      w4 51,8 48x4 highlighted
      container 0,7 100x6 highlighted spawn=right
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
    ****************************************************************************************************
    *************************************************  *************************************************
    **                      w3                      *  *                      w4                      **
    **                                              *  *                                              **
    *************************************************  *************************************************
    ****************************************************************************************************
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                      w1                      |  |                      w2                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
}

#[test]
fn toggle_direction_flips_topmost_split_below_tabbed_ancestor() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Direction,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 98x8 highlighted spawn=right
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Direction,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8
      w1 1,11 48x8
      w2 51,11 48x8 highlighted spawn=bottom
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let w2 = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w4"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w5"));
    dome.focus(w2);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,3 23x16 highlighted spawn=right
      w4 76,5 11x14
      w5 89,5 10x14
      container 50,0 50x20 tabbed active=1 titles=[w1, Container]
      container 75,2 25x18 tabbed active=1 titles=[w3, Container]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |          w1            |     [Container]       |
     |                                              |                          +-----------------------+
     |                                              |  *********************** |    w3     [Container] |
     |                                              |  *                     *                          
     |                                              |  *                     *  +---------+  +--------+ 
     |                                              |  *                     *  |         |  |        | 
     |                                              |  *                     *  |         |  |        | 
     |                                              |  *                     *  |         |  |        | 
     |                      w0                      |  *                     *  |         |  |        | 
     |                                              |  *          w2         *  |         |  |        | 
     |                                              |  *                     *  |    w4   |  |   w5   | 
     |                                              |  *                     *  |         |  |        | 
     |                                              |  *                     *  |         |  |        | 
     |                                              |  *                     *  |         |  |        | 
     |                                              |  *                     *  |         |  |        | 
     |                                              |  *                     *  |         |  |        | 
     |                                              |  *                     *  |         |  |        | 
     +----------------------------------------------+  ***********************  +---------+  +--------+
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Direction,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,3 48x7 highlighted spawn=right
      w4 51,14 23x5
      w5 76,14 23x5
      container 50,0 50x20 tabbed active=1 titles=[w1, Container]
      container 50,11 50x9 tabbed active=1 titles=[w3, Container]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |          w1            |     [Container]       |
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  ************************************************ 
     |                                              |                                                   
     |                                              | +------------------------------------------------+
     |                                              | |          w3            |     [Container]       |
     |                                              |                                                   
     |                                              |  +---------------------+  +---------------------+ 
     |                                              |  |                     |  |                     | 
     |                                              |  |          w4         |  |          w5         | 
     |                                              |  |                     |  |                     | 
     +----------------------------------------------+  +---------------------+  +---------------------+
    ");
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Direction,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x8 highlighted
      w1 1,11 98x8 highlighted
      container 0,0 100x20 highlighted spawn=right
    ****************************************************************************************************
    ****************************************************************************************************
    **                                                                                                **
    **                                                                                                **
    **                                               w0                                               **
    **                                                                                                **
    **                                                                                                **
    **                                                                                                **
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    ****************************************************************************************************
    **                                                                                                **
    **                                                                                                **
    **                                               w1                                               **
    **                                                                                                **
    **                                                                                                **
    **                                                                                                **
    ****************************************************************************************************
    ****************************************************************************************************
    ");
}

#[test]
fn close_window_shares_freed_space_evenly() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
    dome.close(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.close(w0);
    dome.close(w2);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
    ");
}

#[test]
fn close_window_dissolves_container_left_with_one_child() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w1);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let w3 = dome.open_focused(window("w3"));
    dome.close(w3);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 34,1 32x18 highlighted spawn=bottom
      w2 68,1 31x18
                                                                                                        
     +-----------------------------+  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |              w0             |  *              w1              *  |              w2             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
    ");

    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let w1 = dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.close(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn close_window_promoting_container_keeps_directions_alternating() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.close(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,1 48x8
      w3 51,11 48x8 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w3                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.close(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w2 1,3 48x16
      w3 51,3 48x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, Container]
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                  [Container]                   |
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w2                      |  *                      w3                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.close(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w3 51,3 48x16 highlighted spawn=right
      container 50,0 50x20 tabbed active=1 titles=[w2, w3]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |          w2            |        [w3]           |
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                      w3                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn close_focused_window_focuses_most_recently_focused_survivor() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.focus(w0);
    dome.focus(w2);
    dome.close(w2);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18 highlighted spawn=right
      w1 34,1 32x18
      w3 68,1 31x18
                                                                                                        
     *******************************  +------------------------------+  +-----------------------------+ 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *              w0             *  |              w1              |  |              w3             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *                             *  |                              |  |                             | 
     *******************************  +------------------------------+  +-----------------------------+
    ");
}

#[test]
fn close_focused_window_activates_remembered_survivors_ancestor_tabs() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
            layout = "partition_tree",
            tree = { split = "tabbed", children = {
                { split = "tabbed", children = {
                    { title = "w0" }, { title = "w1" }, { title = "w2" },
                } },
                { split = "tabbed", children = {
                    { title = "w3" }, { title = "w4" }, { title = "w5" },
                } },
            } },
        } } }"#,
    );
    dome.open_focused(window("w0"));
    let remembered = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    let closing = dome.open_focused(window("w4"));
    dome.open_focused(window("w5"));
    dome.focus(remembered);
    dome.focus(closing);
    dome.close(closing);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,5 98x14 highlighted spawn=right
      container 0,0 100x20 tabbed active=0 titles=[Container, Container]
      container 0,2 100x18 tabbed active=1 titles=[w0, w1, w2]
    +--------------------------------------------------------------------------------------------------+
    |                   [Container]                   |                   Container                    |
    +--------------------------------------------------------------------------------------------------+
    |              w0                |            [w1]               |              w2                 |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn close_child_of_highlighted_container_highlights_survivor() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.close(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,1 48x18 highlighted spawn=bottom
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn move_container_to_empty_workspace_keeps_its_windows_together() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      w1 1,1 98x18 highlighted spawn=bottom
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w2 51,1 48x18 highlighted
      container 0,0 100x20 highlighted spawn=right
    ****************************************************************************************************
    *************************************************  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                      w0                      *  *                      w2                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    *************************************************  *************************************************
    ****************************************************************************************************
    ");
}

#[test]
fn move_container_to_workspace_lands_right_of_target_focus() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 51,1 48x8 highlighted
      w2 51,11 48x8 highlighted
      w3 1,1 48x18
      container 50,0 50x20 highlighted spawn=right
                                                      **************************************************
     +----------------------------------------------+ **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w0                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **************************************************
     |                      w3                      | *                                                *
     |                                              | *                                                *
     |                                              | **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w2                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     +----------------------------------------------+ **************************************************
                                                      **************************************************
    ");
}

#[test]
fn move_container_to_workspace_lands_below_target_focus() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,11 48x8 highlighted
      w2 51,11 48x8 highlighted
      w3 1,1 98x8
      container 0,10 100x10 highlighted spawn=bottom
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w3                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
    ****************************************************************************************************
    *************************************************  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                      w0                      *  *                      w2                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    *************************************************  *************************************************
    ****************************************************************************************************
    ");
}

#[test]
fn move_container_to_workspace_lands_inside_active_target_tab() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    dome.open_focused(window("w4"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 51,3 48x7 highlighted
      w2 51,12 48x7 highlighted
      w4 1,3 48x16
      container 0,0 100x20 tabbed active=1 titles=[w3, Container]
      container 50,2 50x18 highlighted spawn=right
    +--------------------------------------------------------------------------------------------------+
    |                       w3                        |                  [Container]                   |
                                                      **************************************************
     +----------------------------------------------+ **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w0                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **************************************************
     |                      w4                      | *                                                *
     |                                              | *                                                *
     |                                              | **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w2                      **
     |                                              | **                                              **
     |                                              | **                                              **
     +----------------------------------------------+ **************************************************
                                                      **************************************************
    ");
}

#[test]
fn move_container_to_workspace_lands_beside_retained_tiling_focus() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    let w3 = dome.open_focused(window("w3"));
    dome.open_focused(window("w4"));
    let w5 = dome.open_focused(window("w5"));
    dome.focus(w3);
    dome.focus(w5);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 34,1 32x8 highlighted
      w2 34,11 32x8 highlighted
      w3 1,1 31x18
      w4 68,1 31x18
      w5 67,0 33x20 float
      container 33,0 34x20 highlighted spawn=right
                                     **********************************+-------------------------------+
     +-----------------------------+ **********************************|                               |
     |                             | **                              **|                               |
     |                             | **                              **|                               |
     |                             | **              w0              **|                               |
     |                             | **                              **|                               |
     |                             | **                              **|                               |
     |                             | **                              **|                               |
     |                             | **********************************|                               |
     |              w3             | *                                *|               w5              |
     |                             | *                                *|                               |
     |                             | **********************************|                               |
     |                             | **                              **|                               |
     |                             | **                              **|                               |
     |                             | **              w2              **|                               |
     |                             | **                              **|                               |
     |                             | **                              **|                               |
     |                             | **                              **|                               |
     +-----------------------------+ **********************************|                               |
                                     **********************************+-------------------------------+
    ");
}

#[test]
fn move_window_to_workspace_with_automatic_tiling_splits_with_next_window() {
    let mut dome = TestDome::new("return { partition_tree = { automatic_tiling = true } }");
    dome.open_focused(window("w17"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w18"));
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w19"));
    assert_snapshot!(dome.snapshot(), @"
    focused w19 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w18 1,1 48x18
      w19 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w18                     |  *                      w19                     * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn move_preferred_root_to_workspace_releases_container_for_free_source_leaves() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
            layout = "partition_tree",
            tree = { split = "horizontal", children = {
                { title = "a" }, { title = "b" }, { title = "c" }, { title = "d" },
            } },
        } } }"#,
    );
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("d"));
    dome.open_focused(window("c"));
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      c 1,1 48x18 highlighted spawn=right
      d 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       c                      *  |                       d                      | 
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
fn move_preferred_nested_container_to_workspace_releases_it_for_free_source_leaves() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
            layout = "partition_tree",
            tree = { split = "horizontal", children = {
                { split = "vertical", children = {
                    { title = "a" }, { title = "b" }, { title = "c" }, { title = "d" },
                } },
                { title = "e" },
            } },
        } } }"#,
    );
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.open_focused(window("e"));
    dome.focus(a);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("d"));
    dome.open_focused(window("c"));
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      c 1,1 48x8 highlighted spawn=bottom
      d 1,11 48x8
      e 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       c                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  |                                              | 
                                                       |                       e                      | 
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                       d                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
}

#[test]
fn move_nested_container_to_workspace_keeps_directions_alternating() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w2 51,1 48x8 highlighted
      w3 51,11 48x8 highlighted
      container 0,0 100x20 highlighted spawn=right
    ****************************************************************************************************
    *************************************************  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                      w2                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *************************************************
    **                      w0                      *                                                  *
    **                                              *                                                  *
    **                                              *  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                      w3                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    *************************************************  *************************************************
    ****************************************************************************************************
    ");
}

#[test]
fn move_scrolling_column_to_tree_workspace_keeps_its_windows_together() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["1"] = { layout = "scrolling" } } }"#,
    );
    dome.open_focused(window("w0"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8 highlighted
      w2 51,11 48x8 highlighted
      container 50,0 50x20 highlighted spawn=right
                                                      **************************************************
     +----------------------------------------------+ **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w1                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **************************************************
     |                      w0                      | *                                                *
     |                                              | *                                                *
     |                                              | **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                      w2                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     +----------------------------------------------+ **************************************************
                                                      **************************************************
    ");

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 31x18
      w1 34,1 32x8
      w2 34,11 32x8
      w3 68,1 31x18 highlighted spawn=right
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |              w1              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  +------------------------------+  *                             * 
     |              w0             |                                    *              w3             * 
     |                             |                                    *                             * 
     |                             |  +------------------------------+  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |              w2              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");
}

#[test]
fn open_matched_window_takes_its_layout_position() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            { { title = "a" }, { title = "b" } },
            { title = "c" },
            { { title = "d" }, { title = "e" } },
        },
    } } }"#,
    );
    dome.open_focused(window("d"));
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x18 highlighted spawn=right
      d 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       a                      *  |                       d                      | 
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
    dome.open_focused(window("c"));
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 31x18
      c 34,1 32x18 highlighted spawn=right
      d 68,1 31x18
                                                                                                        
     +-----------------------------+  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |               a             |  *               c              *  |               d             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
    ");
    dome.open_focused(window("b"));
    dome.open_focused(window("e"));
    assert_snapshot!(dome.snapshot(), @"
    focused e on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 31x8
      b 1,11 31x8
      c 34,1 32x18
      d 68,1 31x8
      e 68,11 31x8 highlighted spawn=right
                                                                                                        
     +-----------------------------+  +------------------------------+  +-----------------------------+ 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |               a             |  |                              |  |               d             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     +-----------------------------+  |                              |  +-----------------------------+ 
                                      |               c              |                                  
                                      |                              |                                  
     +-----------------------------+  |                              |  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |               b             |  |                              |  *               e             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
            layout = "partition_tree", tree = {
                { title = "a" }, { title = "b" }, { title = "c" },
            },
        } } }"#,
    );
    let first = dome.open_focused(window("a"));
    dome.open_focused(window("c"));
    dome.focus(first);
    dome.open_focused(window("unslotted"));
    dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 23x18
      b 51,1 23x18 highlighted spawn=right
      c 76,1 23x18
      unslotted 26,1 23x18
                                                                                                        
     +---------------------+  +---------------------+  ***********************  +---------------------+ 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |           a         |  |       unslotted     |  *           b         *  |           c         | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     |                     |  |                     |  *                     *  |                     | 
     +---------------------+  +---------------------+  ***********************  +---------------------+
    ");

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
            layout = "partition_tree", tree = {
                { { { title = "a" }, { title = "b" } }, { title = "c" } },
                { title = "d" },
            },
        } } }"#,
    );
    dome.open_focused(window("a"));
    dome.open_focused(window("d"));
    dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x8
      b 1,11 48x8 highlighted spawn=right
      d 51,1 48x18
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                       a                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                       d                      | 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       b                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
}

#[test]
fn open_matched_window_after_manual_move_joins_nearest_held_leaf() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            { { title = "a" }, { title = "b" } },
            { { title = "c" }, { title = "d" } },
        },
    } } }"#,
    );
    dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
    dome.close(b);
    dome.open_focused(window("d"));
    assert_snapshot!(dome.snapshot(), @"
    focused d on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x8
      c 1,11 98x8
      d 51,1 48x8 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                       a                      |  *                       d                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************ 
                                                                                                        
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                c                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            { { title = "a" }, { title = "b" } },
            { title = "c" }, { title = "d" },
        },
    } } }"#,
    );
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.open_focused(window("x"));
    let y = dome.open_focused(window("y"));
    dome.open_focused(window("c"));
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
    dome.close(a);
    dome.close(b);
    dome.close(y);
    dome.open_focused(window("d"));
    assert_snapshot!(dome.snapshot(), @"
    focused d on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      c 1,11 48x8
      d 51,11 48x8 highlighted spawn=right
      x 1,1 98x8
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                x                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                       c                      |  *                       d                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn open_window_without_free_matching_leaf_follows_spawn_direction() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = { title = "a" },
    } } }"#,
    );
    dome.open_focused(window("a").label("a1"));
    dome.open_focused(window("a").label("a2"));
    dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a1 1,1 31x18
      a2 34,1 32x18
      b 68,1 31x18 highlighted spawn=right
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |              a1             |  |              a2              |  *               b             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            split = "vertical", children = { { title = "a" } },
        },
    } } }"#,
    );
    dome.open_focused(window("a").label("a1"));
    dome.open_focused(window("a").label("a2"));
    assert_snapshot!(dome.snapshot(), @"
    focused a2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a1 1,1 48x18
      a2 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      a1                      |  *                      a2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn open_matched_window_skips_holder_no_longer_tiling_on_its_leaf() {
    let setup = || {
        let mut dome = TestDome::with_layout(
            "return {}",
            r#"return { primary = { ["0"] = {
            layout = "partition_tree", tree = { { title = "a" }, { title = "b" }, { title = "c" } },
        } } }"#,
        );
        let b = dome.open_focused(window("b"));
        dome.open_focused(window("c"));
        dome.focus(b);
        dome
    };
    let mut dome = setup();
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      a 1,1 48x18 highlighted spawn=right
      c 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       a                      *  |                       c                      | 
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

    let mut dome = setup();
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x18 highlighted spawn=right
      b 0,0 50x20 float
      c 51,1 48x18
    +------------------------------------------------+                                                  
    |                                                | +----------------------------------------------+ 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                        b                       | |                       c                      | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | |                                              | 
    |                                                | +----------------------------------------------+ 
    +------------------------------------------------+
    ");
}

#[test]
fn save_layout_writes_live_tree_with_window_titles() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            split = "tabbed", children = { { title = "term" }, { title = "editor" } },
        },
    } } }"#,
    );
    let term = dome.open_focused(window("term"));
    dome.set_title(term, "shell");
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
          tree = { split = "horizontal", children = {
            { title = "shell" },
            { split = "vertical", children = {
              { title = "w1" },
              { split = "tabbed", children = {
                { title = "w2" },
                { title = "w3" },
              } },
            } },
          } },
        },
      },
    }
    "#);
}

#[test]
fn apply_layout_places_matched_windows_and_splits_unmatched_windows() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    dome.apply_layout(
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            split = "vertical", children = { { title = "c" }, { title = "a" }, { title = "b" } },
        },
    } } }"#,
    );
    let snapshot = dome.snapshot();
    for placement in ["  c 1,1 98x5", "  a 1,8 98x4", "  b 1,14 98x5"] {
        assert!(snapshot.contains(placement), "{snapshot}");
    }
    assert!(!snapshot.contains(" float"), "{snapshot}");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.apply_layout("return {}");
    let snapshot = dome.snapshot();
    let mut rectangles = Vec::new();
    for title in ["w0", "w1", "w2"] {
        let line = snapshot
            .lines()
            .find(|line| line.starts_with(&format!("  {title} ")))
            .unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        rectangles.push((fields[1], fields[2]));
    }
    rectangles.sort_unstable();
    assert_eq!(
        rectangles,
        [("1,1", "31x18"), ("34,1", "32x18"), ("68,1", "31x18")],
        "{snapshot}"
    );
    assert!(!snapshot.contains(" float"), "{snapshot}");

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.apply_layout("return {}");
    let snapshot = dome.snapshot();
    let mut positions = Vec::new();
    for title in ["w0", "w1"] {
        let line = snapshot
            .lines()
            .find(|line| line.starts_with(&format!("  {title} ")))
            .unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        assert_eq!(fields[2], "48x18", "{snapshot}");
        positions.push(fields[1]);
    }
    positions.sort_unstable();
    assert_eq!(positions, ["1,1", "51,1"], "{snapshot}");
    assert!(!snapshot.contains(" float"), "{snapshot}");
}

#[test]
fn apply_layout_switching_master_to_tree_places_migrated_windows_in_declared_slots() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = { layout = "master" } } }"#,
    );
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.apply_layout(
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            split = "vertical", children = { { title = "w0" }, { title = "w1" }, { title = "w2" } },
        },
    } } }"#,
    );
    let snapshot = dome.snapshot();
    for placement in ["  w0 1,1 98x5", "  w1 1,8 98x4", "  w2 1,14 98x5"] {
        assert!(snapshot.contains(placement), "{snapshot}");
    }
    assert!(!snapshot.contains(" float"), "{snapshot}");

    dome.close(w0);
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("  w1 1,1 98x8"), "{snapshot}");
    assert!(snapshot.contains("  w2 1,11 98x8"), "{snapshot}");
    assert!(!snapshot.contains("  w0 "), "{snapshot}");
    assert!(!snapshot.contains(" float"), "{snapshot}");

    dome.close(w1);
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("  w2 1,1 98x18"), "{snapshot}");
    assert!(!snapshot.contains("  w1 "), "{snapshot}");
    assert!(!snapshot.contains(" float"), "{snapshot}");
}

#[test]
fn open_on_tree_layout_places_windows_by_declared_split() {
    let setup = |tree: &str| {
        let mut dome = TestDome::with_layout(
            "return {}",
            &format!(
                r#"return {{ primary = {{ ["0"] = {{
            layout = "partition_tree", {tree}
        }} }} }}"#
            ),
        );
        dome.open_focused(window("b"));
        dome.open_focused(window("a"));
        dome
    };
    let mut dome = setup(r#"tree = { { title = "a" }, { title = "b" } }"#);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x18 highlighted spawn=right
      b 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       a                      *  |                       b                      | 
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
    let mut dome =
        setup(r#"tree = { split = "vertical", children = { { title = "a" }, { title = "b" } } }"#);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 98x8 highlighted spawn=bottom
      b 1,11 98x8
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                a                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     ************************************************************************************************** 
                                                                                                        
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                b                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
    let mut dome =
        setup(r#"tree = { split = "tabbed", children = { { title = "a" }, { title = "b" } } }"#);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=0 titles=[a, b]
    +--------------------------------------------------------------------------------------------------+
    |                       [a]                       |                       b                        |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                a                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
    let mut dome =
        setup(r#"tree = { split = "diagonal", children = { { title = "a" }, { title = "b" } } }"#);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x18 highlighted spawn=right
      b 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       a                      *  |                       b                      | 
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
    let mut dome = setup("");
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 51,1 48x18 highlighted spawn=right
      b 1,1 48x18
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                       b                      |  *                       a                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    insta::allow_duplicates! {
        for malformed in ["42", r#"{ split = "vertical" }"#] {
            let mut dome = setup(&format!(
                r#"tree = {{ {malformed}, {{ title = "a" }}, {{ title = "b" }} }}"#
            ));
            assert_snapshot!(dome.snapshot(), @"
            focused a on primary
            workspaces: 0 on primary (focused)
            primary 0,0 100x20 border 1
              a 1,1 48x18 highlighted spawn=right
              b 51,1 48x18
                                                                                                                
             ************************************************  +----------------------------------------------+ 
             *                                              *  |                                              | 
             *                                              *  |                                              | 
             *                                              *  |                                              | 
             *                                              *  |                                              | 
             *                                              *  |                                              | 
             *                                              *  |                                              | 
             *                                              *  |                                              | 
             *                       a                      *  |                       b                      | 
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
    }
}

#[test]
fn open_window_matching_fullscreen_rule_covers_monitor() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    dome.open_focused(window("fs0"));
    assert_snapshot!(dome.snapshot(), @"
    focused fs0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs0                                               |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn open_window_matching_float_rule_floats_at_reported_frame() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float highlighted
                                                                                                        
                                                                                                        
                                                                                                        
              ****************************************                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                  f0                  *                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                                      *                                                  
              ****************************************
    ");

    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |        ****************************************                                                | 
     |        *                                      *                                                | 
     |        *                                      *                                                | 
     |        *                                      *                                                | 
     |        *                  f0                  *                                                | 
     |        *                                      *                                                | 
     |        *                                      *0                                               | 
     |        *                                      *                                                | 
     |        *                                      *                                                | 
     |        ****************************************                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn open_overlapping_mode_matches_consumes_each_eligible_slot_before_tiling_fallback() {
    for (prefix, count) in [("both", 2), ("all", 3)] {
        for open_fallback in [false, true] {
            let mut dome = TestDome::with_layout(
                "return {}",
                r#"return { primary = { ["0"] = {
                    layout = "partition_tree", tree = { { title = "/^both/" }, { title = "/^all/" } },
                    float = { { title = "/^both/" }, { title = "/^all/" } },
                    fullscreen = { { title = "/^all/" } },
                } } }"#,
            );
            let titles: Vec<_> = (0..count).map(|index| format!("{prefix}{index}")).collect();
            let windows: Vec<_> = titles
                .iter()
                .map(|title| dome.open_focused(window(title).frame([10, 3, 40, 10])))
                .collect();
            let layouts = dome.capture_live_layouts();
            let workspace = layouts.workspace("primary", "0").unwrap();
            assert_eq!(workspace.float.len(), 1);
            assert_eq!(workspace.fullscreen.len(), count - 2);
            let floating = workspace.float[0].title.as_deref().unwrap();
            let fullscreen = workspace
                .fullscreen
                .first()
                .map(|matcher| matcher.title.as_deref().unwrap());
            let tiled: Vec<_> = titles
                .iter()
                .filter(|title| title.as_str() != floating && Some(title.as_str()) != fullscreen)
                .collect();
            assert_eq!(tiled.len(), 1);
            let mut placed = vec![tiled[0].as_str(), floating];
            placed.extend(fullscreen);
            placed.sort();
            assert_eq!(placed, titles);

            let fallback = format!("{prefix}{count}");
            if open_fallback {
                dome.open_focused(window(&fallback).frame([10, 3, 40, 10]));
                let layouts = dome.capture_live_layouts();
                let after = layouts.workspace("primary", "0").unwrap();
                assert_eq!(after.float, workspace.float);
                assert_eq!(after.fullscreen, workspace.fullscreen);
            }
            if let Some(title) = fullscreen {
                let snapshot = dome.snapshot();
                assert!(
                    snapshot
                        .lines()
                        .any(|line| line
                            == format!("primary 0,0 100x20 border 1 fullscreen {title}")),
                    "{snapshot}"
                );
                let index = titles
                    .iter()
                    .position(|candidate| candidate == title)
                    .unwrap();
                dome.close(windows[index]);
            }
            let snapshot = dome.snapshot();
            let placements: Vec<Vec<_>> = snapshot
                .lines()
                .filter_map(|line| line.strip_prefix("  "))
                .filter(|line| !line.starts_with(' '))
                .map(|line| line.split_whitespace().collect())
                .collect();
            assert_eq!(
                placements.len(),
                if open_fallback { 3 } else { 2 },
                "{snapshot}"
            );
            let floating_placement = placements
                .iter()
                .find(|fields| fields[0] == floating)
                .unwrap();
            assert_eq!(
                &floating_placement[..4],
                &[floating, "10,3", "40x10", "float"],
                "{snapshot}"
            );
            let mut rectangles = Vec::new();
            for title in
                std::iter::once(tiled[0].as_str()).chain(open_fallback.then_some(fallback.as_str()))
            {
                let placement = placements.iter().find(|fields| fields[0] == title).unwrap();
                assert!(!placement.contains(&"float"), "{snapshot}");
                rectangles.push((placement[1], placement[2]));
            }
            rectangles.sort();
            let expected = if open_fallback {
                vec![("1,1", "48x18"), ("51,1", "48x18")]
            } else {
                vec![("1,1", "98x18")]
            };
            assert_eq!(rectangles, expected, "{snapshot}");
        }
    }
}

#[test]
fn save_layout_writes_floats_and_fullscreens_from_live_titles() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", float = { { title = "f0" } }, fullscreen = { { title = "fs0" } },
    } } }"#,
    );
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.focus(w2);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.focus(w1);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    let f0 = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    let fs0 = dome.open_focused(window("fs0"));
    dome.set_title(f0, "notes");
    dome.set_title(fs0, "video");
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
          tree = { title = "w0" },
          float = {
            { title = "w2" },
            { title = "notes" },
          },
          fullscreen = {
            { title = "w1" },
            { title = "video" },
          },
        },
      },
    }
    "#);
}

#[test]
fn toggle_float_floats_window_at_its_tile_then_tiles_it_back() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w1 50,0 50x20 float highlighted
                                                      **************************************************
     +------------------------------------------------*                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                               w*                       w1                       *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     +------------------------------------------------*                                                *
                                                      **************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    let nested = dome.snapshot();
    assert_snapshot!(nested, @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5
      w2 51,8 48x4
      w3 51,14 48x5 highlighted spawn=bottom
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                      w3                      * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8
      w3 50,13 50x7 float highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              | **************************************************
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                       w3                       *
     |                                              | *                                                *
     +----------------------------------------------+ *                                                *
                                                      **************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_eq!(dome.snapshot(), nested);
}

#[test]
fn open_float_within_twice_border_size_is_not_placed() {
    let mut dome = TestDome::with_layout("return { border_size = 2 }", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("f0").frame([10, 3, 4, 4]));
    dome.open_focused(window("f1").frame([30, 6, 5, 5]));
    let placed = dome.snapshot();
    assert_snapshot!(placed, @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 2
      f1 30,6 5x5 float highlighted
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                  *****                                                                 
                                  *   *                                                                 
                                  * f1*                                                                 
                                  *   *                                                                 
                                  *****
    ");

    for exhausted_frame in [[10, 3, 4, 10], [10, 3, 10, 4]] {
        let mut dome =
            TestDome::with_layout("return { border_size = 2 }", FLOAT_AND_FULLSCREEN_RULES);
        dome.open_focused(window("f0").frame(exhausted_frame));
        dome.open_focused(window("f1").frame([30, 6, 5, 5]));
        assert_eq!(dome.snapshot(), placed, "{exhausted_frame:?}");
    }
}

#[test]
fn toggle_float_or_fullscreen_with_container_highlighted_changes_nothing() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w1 51,1 48x18 highlighted
      container 0,0 100x20 highlighted spawn=right
    ****************************************************************************************************
    *************************************************  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                      w0                      *  *                      w1                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    *************************************************  *************************************************
    ****************************************************************************************************
    ");
    for verb in [
        Action::Toggle {
            target: ToggleTarget::Float,
        },
        Action::Toggle {
            target: ToggleTarget::Fullscreen,
        },
    ] {
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?}");
    }
}

#[test]
fn click_tab_while_float_focused_retains_float_focus() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.click_tab_index(dome.tab_container(&["w0", "w1"]), 0);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 98x16
      w2 0,2 100x18 float highlighted
      container 0,0 100x20 tabbed active=0 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                      [w0]                       |                      w1                        |
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                w2                                                *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    ****************************************************************************************************
    ");
}

#[test]
fn focus_moves_highlight_between_tiling_and_float() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    let first = dome.open_focused(window("w0"));
    let second = dome.open_focused(window("w1"));
    let float = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    dome.focus(first);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float
      w0 1,1 48x18 highlighted spawn=right
      w1 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *        +--------------------------------------+ |                                              | 
     *        |                                      | |                                              | 
     *        |                                      | |                                              | 
     *        |                                      | |                                              | 
     *        |                  f0                  | |                                              | 
     *        |                                      | |                                              | 
     *        |                                      | |                      w1                      | 
     *        |                                      | |                                              | 
     *        |                                      | |                                              | 
     *        +--------------------------------------+ |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
    dome.focus(float);
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float highlighted
      w0 1,1 48x18
      w1 51,1 48x18
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |        **************************************** |                                              | 
     |        *                                      * |                                              | 
     |        *                                      * |                                              | 
     |        *                                      * |                                              | 
     |        *                  f0                  * |                                              | 
     |        *                                      * |                                              | 
     |        *                                      * |                      w1                      | 
     |        *                                      * |                                              | 
     |        *                                      * |                                              | 
     |        **************************************** |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.focus(second);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |        +--------------------------------------+ *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                  f0                  | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                      w1                      * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        +--------------------------------------+ *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn focus_on_float_raises_it_above_other_floats() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    let first = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    dome.open_focused(window("f1").frame([30, 6, 40, 10]));
    dome.focus(first);
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float highlighted
      f1 30,6 40x10 float
                                                                                                        
                                                                                                        
                                                                                                        
              ****************************************                                                  
              *                                      *                                                  
              *                                      *                                                  
              *                                      *-------------------+                              
              *                  f0                  *                   |                              
              *                                      *                   |                              
              *                                      *                   |                              
              *                                      *1                  |                              
              *                                      *                   |                              
              ****************************************                   |                              
                                  |                                      |                              
                                  |                                      |                              
                                  +--------------------------------------+
    ");
}

#[test]
fn close_focused_float_focuses_next_float_then_tiling() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let first = dome.open_focused(window("w1"));
    let second = dome.open_focused(window("w2"));
    dome.focus(first);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.focus(second);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.close(second);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w1 33,0 34x20 float highlighted
                                     **********************************                                 
     +-------------------------------*                                *-------------------------------+ 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *               w1               *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     |                               *                                *                               | 
     +-------------------------------*                                *-------------------------------+ 
                                     **********************************
    ");
    dome.close(first);
    assert_snapshot!(dome.snapshot(), @"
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

    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    let retained = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(retained);
    let tiling = dome.snapshot();
    let first = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    let second = dome.open_focused(window("f1").frame([30, 6, 40, 10]));
    dome.close(second);
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float highlighted
      w0 1,1 31x18
      w1 34,1 32x18
      w2 68,1 31x18
                                                                                                        
     +-----------------------------+  +------------------------------+  +-----------------------------+ 
     |                             |  |                              |  |                             | 
     |        ****************************************               |  |                             | 
     |        *                                      *               |  |                             | 
     |        *                                      *               |  |                             | 
     |        *                                      *               |  |                             | 
     |        *                  f0                  *               |  |                             | 
     |        *                                      *               |  |                             | 
     |        *                                      *1              |  |              w2             | 
     |        *                                      *               |  |                             | 
     |        *                                      *               |  |                             | 
     |        ****************************************               |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     +-----------------------------+  +------------------------------+  +-----------------------------+
    ");
    dome.close(first);
    assert_eq!(dome.snapshot(), tiling);
}

#[test]
fn close_or_minimize_last_tiling_window_focuses_float() {
    let setup = || {
        let mut dome = TestDome::new("return {}");
        let tiling = dome.open_focused(window("w0"));
        dome.open_focused(window("w1"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Float,
        });
        (dome, tiling)
    };
    let (mut dome, tiling) = setup();
    dome.focus(tiling);
    dome.close(tiling);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 50,0 50x20 float highlighted
                                                      **************************************************
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                       w1                       *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      **************************************************
    ");
    let (mut dome, tiling) = setup();
    dome.focus(tiling);
    dome.minimize(tiling);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    minimized: w0 "w0"
    primary 0,0 100x20 border 1
      w1 50,0 50x20 float highlighted
                                                      **************************************************
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                       w1                       *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      **************************************************
    "#);
    let (mut dome, tiling) = setup();
    dome.minimize(tiling);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    minimized: w0 "w0"
    primary 0,0 100x20 border 1
      w1 50,0 50x20 float highlighted
                                                      **************************************************
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                       w1                       *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      *                                                *
                                                      **************************************************
    "#);
}

#[test]
fn move_container_to_workspace_with_focused_float_takes_focus() {
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 0,0 100x20 float
      w1 1,1 48x18 highlighted
      w2 51,1 48x18 highlighted
      container 0,0 100x20 highlighted spawn=right
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w0                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn run_tiling_verb_under_fullscreen_changes_nothing() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    let tiling = dome.snapshot();
    assert_snapshot!(tiling, @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,3 48x16 highlighted spawn=bottom
      container 50,0 50x20 tabbed active=1 titles=[w1, w2]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |          w1            |        [w2]           |
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    let tabs = dome.tab_container(&["w1", "w2"]);
    let child = dome.tab_child(tabs, 0);
    let fullscreen = dome.open_focused(window("fs0"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused fs0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs0                                               |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    for verb in [
        Action::Focus {
            target: FocusTarget::Left,
        },
        Action::Move {
            target: MoveTarget::Left,
        },
        Action::Toggle {
            target: ToggleTarget::Spawn,
        },
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
        Action::Toggle {
            target: ToggleTarget::Layout,
        },
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Toggle {
            target: ToggleTarget::Float,
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
    ] {
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?}");
    }
    dome.click_tab(tabs, child);
    assert_eq!(dome.snapshot(), before);
    dome.close(fullscreen);
    assert_eq!(dome.snapshot(), tiling);
}

#[test]
fn select_older_fullscreen_preserves_newer_fullscreen_coverage() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let first = dome.open_focused(window("w1"));
    let second = dome.open_focused(window("w2"));
    dome.set_fullscreen(first);
    dome.set_fullscreen(second);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.focus(first);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(first));
    assert_eq!(selected.state.workspaces[0].selected_window, Some(first));
    assert_eq!(selected.state.workspaces[0].fullscreen, Some(second));
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    "#);
}

#[test]
fn close_or_toggle_off_topmost_fullscreen_reveals_next_fullscreen() {
    let setup = || {
        let mut dome = TestDome::new("return {}");
        dome.open_focused(window("w0"));
        let first = dome.open_focused(window("w1"));
        let second = dome.open_focused(window("w2"));
        dome.set_fullscreen(first);
        dome.set_fullscreen(second);
        (dome, second)
    };
    let (mut dome, _) = setup();
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    let (mut dome, second) = setup();
    dome.close(second);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn close_or_unset_covered_window_keeps_topmost_focused() {
    let setup = || {
        let mut dome = TestDome::new("return {}");
        dome.open_focused(window("w0"));
        let first = dome.open_focused(window("w1"));
        let second = dome.open_focused(window("w2"));
        dome.set_fullscreen(first);
        dome.set_fullscreen(second);
        (dome, first, second)
    };
    let (mut dome, first, second) = setup();
    dome.unset_fullscreen(first);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.close(second);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    let (mut dome, first, _) = setup();
    dome.close(first);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    let first = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    dome.open_focused(window("f1").frame([30, 6, 40, 10]));
    dome.close(first);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 30,6 40x10 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                            ****************************************                            | 
     |                            *                                      *                            | 
     |                            *                                      *                            | 
     |                            *                                      *                            | 
     |                            *                  f1                  *                            | 
     |                            *                                      *                            | 
     |                            *                                      *                            | 
     |                            *                                      *                            | 
     |                            *                                      *                            | 
     |                            ****************************************                            | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn close_minimize_or_move_last_fullscreen_without_tiling_focuses_float() {
    let setup = || {
        let mut dome = TestDome::new("return {}");
        dome.open_focused(window("w0"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Float,
        });
        let fullscreen = dome.open_focused(window("w1"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        });
        (dome, fullscreen)
    };
    let (mut dome, fullscreen) = setup();
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 0,0 100x20 float highlighted
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                w0                                                *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    ****************************************************************************************************
    ");
    let (mut dome, fullscreen) = setup();
    dome.minimize(fullscreen);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    minimized: w1 "w1"
    primary 0,0 100x20 border 1
      w0 0,0 100x20 float highlighted
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                w0                                                *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    ****************************************************************************************************
    "#);
    let (mut dome, _) = setup();
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      w0 0,0 100x20 float highlighted
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                w0                                                *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    ****************************************************************************************************
    ");
}

#[test]
fn close_only_fullscreen_focuses_tiling_over_float() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    let fullscreen = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
      w1 50,0 50x20 float
                                                      +------------------------------------------------+
     *************************************************|                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                               w|                       w1                       |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *************************************************|                                                |
                                                      +------------------------------------------------+
    ");
}

#[test]
fn toggle_fullscreen_after_selecting_float_enters_float_fullscreen() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let float = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.focus(float);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    "#);
}

#[test]
fn close_fullscreen_preserves_prior_float_selection() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let fullscreen = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.set_fullscreen(fullscreen);
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    "#);
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w2 67,0 33x20 float highlighted
                                                                       *********************************
     +-----------------------------------------------------------------*                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                               w0                *               w2              *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     |                                                                 *                               *
     +-----------------------------------------------------------------*                               *
                                                                       *********************************
    ");
}

#[test]
fn set_fullscreen_again_on_fullscreen_window_changes_nothing_visible() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let first = dome.open_focused(window("w1"));
    let second = dome.open_focused(window("w2"));
    dome.set_fullscreen(first);
    dome.set_fullscreen(second);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.set_fullscreen(first);
    assert_eq!(dome.snapshot(), before);
    dome.set_fullscreen(second);
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn toggle_fullscreen_twice_restores_tile_and_tiles_former_float() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    let tiling = dome.open_focused(window("w1"));
    let float = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    dome.focus(tiling);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |        +--------------------------------------+ *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                  f0                  | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                      w1                      * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        +--------------------------------------+ *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.focus(float);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen f0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                f0                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 68,1 31x18 highlighted spawn=right
      w0 1,1 31x18
      w1 34,1 32x18
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |              w0             |  |              w1              |  *              f0             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    ");
}

#[test]
fn move_fullscreen_to_workspace_with_focused_float_takes_focus() {
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    let fullscreen = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
      w1 50,0 50x20 float
                                                      +------------------------------------------------+
     *************************************************|                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                               w|                       w1                       |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *                                                |                                                |
     *************************************************|                                                |
                                                      +------------------------------------------------+
    ");
}

#[test]
fn move_container_to_workspace_under_fullscreen_focuses_it_after_close() {
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let fullscreen = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w0                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 48x18 highlighted
      w2 51,1 48x18 highlighted
      container 0,0 100x20 highlighted spawn=right
    ****************************************************************************************************
    *************************************************  *************************************************
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                      w1                      *  *                      w2                      **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    **                                              *  *                                              **
    *************************************************  *************************************************
    ****************************************************************************************************
    ");
}

#[test]
fn select_window_under_fullscreen_preserves_coverage_until_fullscreen_closes() {
    let mut dome = TestDome::new("return {}");
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let fullscreen = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.focus(first);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(first));
    let workspace = &selected.state.workspaces[0];
    assert_eq!(workspace.selected_window, Some(first));
    assert_eq!(workspace.fullscreen, Some(fullscreen));
    assert!(workspace.containers.is_empty());
    assert!(matches!(
        workspace.layout.as_slice(),
        [(handle, crate::publication::WorkspaceEntry::Fullscreen { rectangle, .. })]
            if *handle == fullscreen && *rectangle == crate::PixelRect::new(0, 0, 100, 20)
    ));
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted spawn=right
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
fn unminimize_fullscreen_window_preserves_float_selection_underneath() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let fullscreen = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.minimize(fullscreen);
    let floating = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.unminimize(fullscreen);
    let restored = dome.publish(dome.now());
    assert_eq!(restored.state.selected_window, Some(floating));
    assert_eq!(
        restored.state.windows[&floating].display_mode,
        crate::publication::DisplayMode::Float
    );
    assert_eq!(restored.state.workspaces[0].fullscreen, Some(fullscreen));
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    "#);
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w2 50,0 50x20 float highlighted
                                                      **************************************************
     +------------------------------------------------*                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                               w*                       w2                       *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     |                                                *                                                *
     +------------------------------------------------*                                                *
                                                      **************************************************
    ");
}

#[test]
fn apply_layout_retains_windows_in_declared_display_modes() {
    let mut dome = TestDome::new("return {}");
    let tiling = dome.open_focused(window("w0"));
    let first = dome.open_focused(window("w1"));
    let second = dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.set_fullscreen(first);
    dome.set_fullscreen(second);
    dome.focus(tiling);
    dome.apply_layout(
        r#"return { primary = { ["0"] = {
        layout = "partition_tree",
        float = { { title = "w3" } },
        fullscreen = { { title = "w1" }, { title = "w2" } },
    } } }"#,
    );
    let snapshot = dome.snapshot();
    let (visible, covered, covered_label) = if snapshot.contains("border 1 fullscreen w1") {
        (first, second, "w2")
    } else {
        assert!(snapshot.contains("border 1 fullscreen w2"), "{snapshot}");
        (second, first, "w1")
    };
    dome.close(visible);
    let snapshot = dome.snapshot();
    assert!(
        snapshot.contains(&format!("border 1 fullscreen {covered_label}")),
        "{snapshot}"
    );
    dome.close(covered);
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("  w3 75,0 25x20 float"), "{snapshot}");
    let tile = snapshot
        .lines()
        .find(|line| line.starts_with("  w0 "))
        .expect("retained tile");
    assert!(tile.starts_with("  w0 1,1 98x18"), "{snapshot}");
    assert!(!tile.contains(" float"), "{snapshot}");
}

#[test]
fn open_window_under_fullscreen_keeps_fullscreen_focused() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.open(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w0                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.open(window("f0").frame([10, 3, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w0                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn set_fullscreen_from_tiling_or_float_covers_monitor() {
    let setup = || {
        let mut dome = TestDome::new("return {}");
        dome.open_focused(window("w0"));
        let second = dome.open_focused(window("w1"));
        (dome, second)
    };
    let (mut dome, second) = setup();
    dome.set_fullscreen(second);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    let (mut dome, second) = setup();
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.set_fullscreen(second);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w1                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn unset_fullscreen_tiles_window_and_ignores_window_not_fullscreen() {
    let setup = || {
        let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
        dome.open_focused(window("w0"));
        let float = dome.open_focused(window("f0").frame([10, 3, 40, 10]));
        (dome, float)
    };
    let (mut dome, _) = setup();
    let fullscreen = dome.open(window("w2"));
    dome.set_fullscreen(fullscreen);
    dome.focus(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen w2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                w2                                                |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    +--------------------------------------------------------------------------------------------------+
    ");
    dome.unset_fullscreen(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float
      w0 1,1 48x18
      w2 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |        +--------------------------------------+ *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                  f0                  | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                      w2                      * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        +--------------------------------------+ *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    let (mut dome, float) = setup();
    let tiling = dome.open_focused(window("w2"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,3 40x10 float
      w0 1,1 48x18
      w2 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |        +--------------------------------------+ *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        |                  f0                  | *                                              * 
     |        |                                      | *                                              * 
     |        |                                      | *                      w2                      * 
     |        |                                      | *                                              * 
     |        |                                      | *                                              * 
     |        +--------------------------------------+ *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.unset_fullscreen(tiling);
    assert_eq!(dome.snapshot(), before);
    dome.unset_fullscreen(float);
    assert_eq!(dome.snapshot(), before);
}

#[cfg(target_os = "windows")]
#[test]
fn update_monitor_scale_scales_tab_bar_height() {
    use crate::tests::fixtures::monitor;

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                     [w1]                       |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     ************************************************************************************************** 
                                                                                                        
    ");
    dome.update_monitor(
        crate::MonitorHandle::new(0),
        monitor("primary", [0, 0, 100, 20]).scale(2.0),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 2
      w1 2,6 96x12 highlighted spawn=right
      container 0,0 100x20 tabbed active=1 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                                                 |                                                |
    |                       w0                        |                     [w1]                       |
    |                                                 |                                                |
                                                                                                        
                                                                                                        
      ************************************************************************************************  
      *                                                                                              *  
      *                                                                                              *  
      *                                                                                              *  
      *                                                                                              *  
      *                                              w1                                              *  
      *                                                                                              *  
      *                                                                                              *  
      *                                                                                              *  
      *                                                                                              *  
      *                                                                                              *  
      ************************************************************************************************  
                                                                                                        
                                                                                                        
    ");

    let mut dome = TestDome::new("return { partition_tree = { tab_bar_height = 1 } }");
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let middle = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(middle);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.update_monitor(
        crate::MonitorHandle::new(0),
        monitor("primary", [0, 0, 100, 20]).scale(1.5),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 2
      w0 2,2 96x3
      w2 2,15 96x3
      w3 2,10 96x1 highlighted spawn=right
      container 0,7 100x6 tabbed active=1 titles=[w1, w3]
                                                                                                        
                                                                                                        
      +----------------------------------------------------------------------------------------------+  
      |                                              w0                                              |  
      +----------------------------------------------------------------------------------------------+  
                                                                                                        
                                                                                                        
    +-----------------------w1----------------------------------------------[w3]-----------------------+
                                                                                                        
                                                                                                        
      ************************************************************************************************  
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
      +----------------------------------------------------------------------------------------------+  
      |                                              w2                                              |  
      +----------------------------------------------------------------------------------------------+  
                                                                                                        
                                                                                                        
    ");
}

#[test]
fn apply_scale_doubles_published_border_and_tab_bar_for_physical() {
    use crate::action::ToggleTarget;
    use crate::publication::DomeUpdate;
    use crate::tests::fixtures::{monitor_in, window_in};
    use crate::{Length, Physical, PixelRect, UnitKind};

    fn run_scale_test<U: UnitKind>() -> (DomeUpdate<U>, DomeUpdate<U>) {
        let work_area = PixelRect::<U>::new(0, 0, 100, 40);
        let mut dome = TestDome::<U>::boot(
            "return { border_size = 2, partition_tree = { tab_bar_height = 4, automatic_tiling = false } }",
            None,
            work_area,
        );
        dome.open_focused(window_in("w1", work_area));
        dome.open_focused(window_in("w2", work_area));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Layout,
        });

        let now = dome.now();
        let first_update = dome.publish(now);

        dome.update_monitor(
            crate::MonitorHandle::new(0),
            monitor_in::<U>("primary", [0, 0, 100, 40]).scale(2.0),
            None,
        );

        let second_update = dome.publish(now);

        (first_update, second_update)
    }

    fn border_and_tab_bar<U: UnitKind>(update: &DomeUpdate<U>) -> (Length<U>, Length<U>) {
        let monitor = &update.state.monitors[0];
        let ws = &update.state.workspaces[0];
        let tab_bar_height = ws
            .containers
            .iter()
            .find(|c| c.is_tabbed)
            .map(|c| c.tab_bar_band.height())
            .expect("tabbed container must exist");
        (monitor.border_thickness, tab_bar_height)
    }

    let (logical_first, logical_second) = run_scale_test::<crate::Logical>();
    let (border1, tab1) = border_and_tab_bar(&logical_first);
    assert_eq!(border1, Length::new(2), "Logical border at scale 1");
    assert_eq!(tab1, Length::new(4), "Logical tab bar at scale 1");
    let (border2, tab2) = border_and_tab_bar(&logical_second);
    assert_eq!(border2, Length::new(2), "Logical border at scale 2");
    assert_eq!(tab2, Length::new(4), "Logical tab bar at scale 2");

    let (physical_first, physical_second) = run_scale_test::<Physical>();
    let (border1, tab1) = border_and_tab_bar(&physical_first);
    assert_eq!(border1, Length::new(2), "Physical border at scale 1");
    assert_eq!(tab1, Length::new(4), "Physical tab bar at scale 1");
    let (border2, tab2) = border_and_tab_bar(&physical_second);
    assert_eq!(border2, Length::new(4), "Physical border at scale 2");
    assert_eq!(tab2, Length::new(8), "Physical tab bar at scale 2");
}
#[test]
fn open_and_focus_two_tiled_windows_publishes_members_selection_and_layout() {
    use crate::publication::{DisplayMode, WorkspaceEntry};
    use crate::tests::fixtures::test_dome::{TestDome, window};
    use crate::{Length, PixelRect};

    let mut dome = TestDome::with_primary_work_area(
        "return { partition_tree = { automatic_tiling = false } }",
        PixelRect::new(0, 0, 200, 100),
    );

    let w1 = dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));

    let update = dome.publish(dome.now());

    let ws = &update.state.workspaces[0];
    assert_eq!(ws.members.len(), 2, "workspace has two members");
    assert!(ws.members.contains(&w1));
    assert!(ws.members.contains(&w2));
    assert_eq!(
        ws.selected_window,
        Some(w2),
        "last focused window is selected"
    );

    assert_eq!(ws.layout.len(), 2, "two layout entries");
    for (handle, layout) in &ws.layout {
        match layout {
            WorkspaceEntry::Tiling { rectangle, .. } => {
                assert!(
                    rectangle.width() > Length::new(0),
                    "tiling {handle:?} has nonzero width"
                );
                assert!(
                    rectangle.height() > Length::new(0),
                    "tiling {handle:?} has nonzero height"
                );
            }
            other => panic!("expected Tiling layout for {handle:?}, got {other:?}"),
        }
    }
    let layout_handles: Vec<_> = ws.layout.iter().map(|(h, _)| *h).collect();
    assert!(layout_handles.contains(&w1));
    assert!(layout_handles.contains(&w2));

    let pw1 = &update.state.windows[&w1];
    assert_eq!(pw1.display_mode, DisplayMode::Tiling);
    assert!(!pw1.minimized);
    assert!(pw1.workspace.is_some());

    let pw2 = &update.state.windows[&w2];
    assert_eq!(pw2.display_mode, DisplayMode::Tiling);
    assert!(!pw2.minimized);
    assert!(pw2.workspace.is_some());

    assert_eq!(update.state.selected_window, Some(w2));
}

#[test]
fn toggle_float_publishes_float_display_mode_and_layout() {
    use crate::PixelRect;
    use crate::action::ToggleTarget;
    use crate::publication::{DisplayMode, WorkspaceEntry};
    use crate::tests::fixtures::test_dome::{TestDome, window};

    let mut dome = TestDome::with_primary_work_area(
        "return { partition_tree = { automatic_tiling = false } }",
        PixelRect::new(0, 0, 200, 100),
    );

    let w1 = dome.open_focused(window("float_me"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });

    let update = dome.publish(dome.now());

    let pw = &update.state.windows[&w1];
    assert_eq!(pw.display_mode, DisplayMode::Float);

    let ws = &update.state.workspaces[0];
    let (_, layout) = ws
        .layout
        .iter()
        .find(|(h, _)| *h == w1)
        .expect("w1 in layout");
    assert!(
        matches!(layout, WorkspaceEntry::Float { .. }),
        "expected Float layout, got {layout:?}"
    );
}

#[test]
fn minimize_excludes_window_from_workspace_members_and_layout() {
    use crate::publication::DisplayMode;

    let mut dome = TestDome::new("return {}");
    let w1 = dome.open_focused(window("stay"));
    let w2 = dome.open_focused(window("go_away"));
    dome.minimize(w2);

    let update = dome.publish(dome.now());

    assert!(update.state.windows.contains_key(&w1));
    assert!(update.state.windows.contains_key(&w2));

    let pw2 = &update.state.windows[&w2];
    assert!(pw2.minimized);
    assert_eq!(pw2.workspace, None, "minimized window has no workspace");

    for ws in &update.state.workspaces {
        assert!(
            !ws.layout.iter().any(|(h, _)| *h == w2),
            "minimized window must not appear in layout"
        );
        assert!(
            !ws.members.contains(&w2),
            "minimized window must not appear in workspace members"
        );
    }

    let ws = &update.state.workspaces[0];
    assert_eq!(ws.members, vec![w1]);
    assert_eq!(ws.layout.len(), 1);
    assert_eq!(ws.layout[0].0, w1);
    assert_eq!(update.state.windows[&w1].display_mode, DisplayMode::Tiling);
}

#[test]
fn open_two_tiled_windows_publishes_layout_members_and_sized_containers() {
    use crate::PixelRect;

    let mut dome = TestDome::with_primary_work_area(
        "return { partition_tree = { automatic_tiling = false } }",
        PixelRect::new(0, 0, 200, 100),
    );
    let w1 = dome.open_focused(window("left"));
    let w2 = dome.open_focused(window("right"));

    let update = dome.publish(dome.now());
    let ws = &update.state.workspaces[0];

    assert_eq!(ws.layout.len(), 2);
    let handles: Vec<_> = ws.layout.iter().map(|(h, _)| *h).collect();
    assert!(handles.contains(&w1));
    assert!(handles.contains(&w2));

    assert!(
        !ws.containers.is_empty(),
        "visible workspace has containers"
    );
    for container in &ws.containers {
        assert!(
            container.border_box.width() > crate::Length::new(0),
            "container has nonzero width"
        );
    }
}

#[test]
fn remove_monitor_parks_workspace_with_origin() {
    use crate::publication::Attachment;
    use crate::tests::fixtures::monitor;

    let mut dome = TestDome::new("return {}");
    let secondary = dome.add_monitor(monitor("second", [100, 0, 100, 20]));
    let w = dome.open_focused(window("parked_later"));
    dome.run_action(Action::Move {
        target: MoveTarget::Monitor {
            target: crate::action::MonitorTarget::Right,
        },
    });

    dome.remove_monitor(secondary);
    let update = dome.publish(dome.now());

    let parked_ws = update
        .state
        .workspaces
        .iter()
        .find(|ws| matches!(&ws.attachment, Attachment::Parked { .. }));
    assert!(
        parked_ws.is_some(),
        "a parked workspace should exist after monitor removal"
    );
    if let Some(ws) = parked_ws
        && let Attachment::Parked { origin } = &ws.attachment
    {
        assert_eq!(origin, "second", "parked origin preserves monitor name");
    }

    assert!(update.state.windows.contains_key(&w));
}

#[test]
fn open_float_matched_window_publishes_float_display_mode_and_layout() {
    use crate::publication::{DisplayMode, WorkspaceEntry};

    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    let f = dome.open_focused(window("f0").frame([10, 3, 40, 10]));

    let update = dome.publish(dome.now());

    assert_eq!(
        update.state.windows[&f].display_mode,
        DisplayMode::Float,
        "matched window is float"
    );
    let layout_entry = update.state.workspaces[0]
        .layout
        .iter()
        .find(|(h, _)| *h == f);
    assert!(
        matches!(layout_entry, Some((_, WorkspaceEntry::Float { .. }))),
        "matched window has a float layout entry"
    );
}

#[test]
fn publish_inactive_workspace_has_empty_layout() {
    use crate::publication::Attachment;

    let mut dome = TestDome::new("return {}");
    let w1 = dome.open_focused(window("ws0_window"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let w2 = dome.open_focused(window("ws1_window"));

    let update = dome.publish(dome.now());

    let active_ws = update
        .state
        .workspaces
        .iter()
        .find(|ws| ws.id == update.state.focused_workspace)
        .expect("active workspace present");
    assert!(
        matches!(&active_ws.attachment, Attachment::Attached),
        "active workspace is attached"
    );
    assert!(!active_ws.layout.is_empty(), "active workspace has layout");
    assert!(active_ws.members.contains(&w2));

    let inactive_ws = update
        .state
        .workspaces
        .iter()
        .find(|ws| ws.id != update.state.focused_workspace && ws.members.contains(&w1))
        .expect("inactive workspace with w1 present");
    assert!(
        inactive_ws.layout.is_empty(),
        "inactive workspace has no executable layout"
    );
    assert!(
        inactive_ws.containers.is_empty(),
        "inactive workspace has no containers"
    );
    assert!(inactive_ws.members.contains(&w1));
    assert!(update.state.windows.contains_key(&w1));
}

#[test]
fn publish_minimized_window_retains_prior_display_mode() {
    use crate::publication::DisplayMode;

    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    let tiling = dome.open_focused(window("t0"));
    let floating = dome.open_focused(window("f0").frame([10, 3, 40, 10]));

    dome.minimize(tiling);
    dome.minimize(floating);

    let update = dome.publish(dome.now());

    let pt = &update.state.windows[&tiling];
    assert!(pt.minimized);
    assert_eq!(
        pt.display_mode,
        DisplayMode::Tiling,
        "minimized tiling window retains Tiling mode"
    );
    assert_eq!(pt.workspace, None);

    let pf = &update.state.windows[&floating];
    assert!(pf.minimized);
    assert_eq!(
        pf.display_mode,
        DisplayMode::Float,
        "minimized float window retains Float mode"
    );
    assert_eq!(pf.workspace, None);
}
