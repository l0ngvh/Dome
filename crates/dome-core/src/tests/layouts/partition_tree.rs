use crate::action::{Action, FocusTarget, MasterTarget, MoveTarget, TabDirection, ToggleTarget};
use insta::assert_snapshot;

use crate::core::{FractionalLength, LimitObservation, LimitUpdate};
use crate::tests::fixtures::saved_layout::SavedLayout;
use crate::tests::fixtures::{
    TestDome, fullscreen_window, is_float, shown_layout, tabbed_containers, tiled_windows,
    tiling_rectangle, window,
};
use crate::{MonitorHandle, PixelRect};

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
      w0 1,1 98x18 highlighted
                                                                                                        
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
      w1 51,1 48x18 highlighted
                                                                                                        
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
      w2 68,1 31x18 highlighted
                                                                                                        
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
      w3 51,1 23x18 highlighted
                                                                                                        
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
      w1 1,11 98x8 highlighted
                                                                                                        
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
      w2 51,11 48x8 highlighted
                                                                                                        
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
      w3 51,16 48x3 highlighted
                                                                                                        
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
      w3 51,14 48x5 highlighted
                                                                                                        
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
      w2 68,1 31x18 highlighted
                                                                                                        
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
      w3 68,1 31x18 highlighted
                                                                                                        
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
      w2 1,11 98x8 highlighted
                                                                                                        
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
      w2 51,1 48x18 highlighted
      container tabbed active=1 titles=[w0, w1]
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
      w2 1,11 98x8 highlighted
      container tabbed active=1 titles=[w0, w1]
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
      w2 51,3 48x16 highlighted
      container tabbed active=1 titles=[w0, Container]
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
      w3 68,3 31x16 highlighted
      container tabbed active=1 titles=[w0, Container]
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
      w5 84,1 15x18 highlighted
                                                                                                        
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
      w6 84,11 15x8 highlighted
                                                                                                        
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
      w5 1,18 98x1 highlighted
                                                                                                        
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
      w6 51,18 48x1 highlighted
                                                                                                        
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
      f0 float highlighted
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
      w0 1,1 98x18 highlighted
                                                                                                        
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
        dome.advance_time(std::time::Duration::from_millis(500));
        dome.open_focused(window("w1"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Spawn,
        });
        dome.open_focused(window("w2"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Layout,
        });
        dome.advance_time(std::time::Duration::from_millis(500));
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
      w2 51,3 48x16 highlighted
      container tabbed active=1 titles=[w1, w2]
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted
                                                                                                        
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
      w1 1,3 98x16 highlighted
      container tabbed active=1 titles=[w0, w1, w2]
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
      container tabbed active=1 titles=[w0, Container] highlighted
    +--------------------------------------------------------------------------------------------------+
    |                       w0                        |                  [Container]                   |
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     *                                                                                                * 
     ************************************************************************************************** 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w2                                               * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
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
      w4 51,3 48x16 highlighted
      container tabbed active=1 titles=[w0, Container, Container]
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
                                                                                                        
     *******************************  ********************************  ******************************* 
     *                             *  *                              *  *                             * 
     *                             *  *                              *  *                             * 
     *                             *  *              w1              *  *              w2             * 
     *                             *  *                              *  *                             * 
     *                             *  *                              *  *                             * 
     *                             *  *                              *  *                             * 
     *                             *  ********************************  ******************************* 
     *              w0             *                                                                    
     *                             *                                                                    
     *                             *  ********************************  ******************************* 
     *                             *  *                              *  *                             * 
     *                             *  *                              *  *                             * 
     *                             *  *              w4              *  *              w3             * 
     *                             *  *                              *  *                             * 
     *                             *  *                              *  *                             * 
     *                             *  *                              *  *                             * 
     *******************************  ********************************  *******************************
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
      w2 1,13 98x6 highlighted
      container tabbed active=1 titles=[w1, w2]
                                                                                                        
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
      w2 51,11 48x8 highlighted
                                                                                                        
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
      w3 34,3 32x16 highlighted
      container tabbed active=1 titles=[w1, w3]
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
              w0 1,3 98x16 highlighted
              container tabbed active=0 titles=[w0, w1, w2]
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
              w1 1,3 98x16 highlighted
              container tabbed active=1 titles=[w0, w1, w2]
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
              w0 1,3 98x16 highlighted
              container tabbed active=0 titles=[w0, w1, w2]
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
              w2 1,3 98x16 highlighted
              container tabbed active=2 titles=[w0, w1, w2]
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
      w2 34,3 32x16 highlighted
      w3 68,3 31x16
      container tabbed active=1 titles=[w0, Container]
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
      w0 1,3 98x16 highlighted
      container tabbed active=0 titles=[w0, w1, w2]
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
    dome.focus(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted
      container tabbed active=0 titles=[w1, w2, w3]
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
    dome.focus(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted
      container tabbed active=0 titles=[w1, w2]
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    let container = dome.tab_container(&["w0", "w1", "w2"]);
    dome.click_tab_index(container, 0);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 98x16 highlighted
      container tabbed active=0 titles=[w0, w1, w2]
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
    let container = dome.tab_container(&["w0", "w1", "w2"]);
    dome.click_tab(
        container,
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
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container tabbed active=1 titles=[w0, w1]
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
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container tabbed active=1 titles=[w0, Container]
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
      w2 51,16 48x3 highlighted
      container tabbed active=1 titles=[w0, Container]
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
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container tabbed active=1 titles=[w0, Container]
      container tabbed active=1 titles=[w1, w2]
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
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      container tabbed active=1 titles=[w0, Container]
      container tabbed active=1 titles=[w1, Container]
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
      w1 51,1 48x18 highlighted
                                                                                                        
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
      w1 1,11 98x8 highlighted
                                                                                                        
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
      w1 1,3 98x16 highlighted
      container tabbed active=1 titles=[w0, w1]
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
      w3 1,5 98x14 highlighted
      container tabbed active=1 titles=[w2, w3]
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
      w1 1,5 98x14 highlighted
      container tabbed active=1 titles=[w0, w1]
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted
                                                                                                        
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
      w0 1,1 98x8 highlighted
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
      w1 1,11 98x8 highlighted
                                                                                                        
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
      w1 1,11 98x8 highlighted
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
      w0 1,1 48x18 highlighted
      w2 51,3 48x7
      w3 51,12 48x7
      container tabbed active=1 titles=[w1, Container]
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
      w2 51,8 48x4 highlighted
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted
                                                                                                        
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(w0);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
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
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 23x8 highlighted
      b 26,1 23x8 highlighted
      c 1,15 23x4 highlighted
      d 26,15 23x4 highlighted
      f 51,1 48x18
      container tabbed active=0 titles=[Container, e]
                                                                                                        
     ***********************  ***********************  +----------------------------------------------+ 
     *                     *  *                     *  |                                              | 
     *                     *  *                     *  |                                              | 
     *           a         *  *           b         *  |                                              | 
     *                     *  *                     *  |                                              | 
     *                     *  *                     *  |                                              | 
     *                     *  *                     *  |                                              | 
     ***********************  ***********************  |                                              | 
                                                       |                       f                      | 
    +------------------------------------------------+ |                                              | 
    |                        |                       | |                                              | 
    |      [Container]       |          e            | |                                              | 
    |                        |                       | |                                              | 
                                                       |                                              | 
     ***********************  ***********************  |                                              | 
     *           c         *  *           d         *  |                                              | 
     *                     *  *                     *  |                                              | 
     ***********************  ***********************  +----------------------------------------------+
    ");
    dome.update_monitor(
        crate::MonitorHandle::new(0),
        crate::tests::fixtures::monitor("primary", [0, 0, 100, 4]),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x4 border 1
      a 1,1 23x0 highlighted off-screen
      b 26,1 23x0 highlighted off-screen
      f 51,1 48x2
      container tabbed active=0 titles=[Container, e]
                                                                                                        
                                                       +-----------------------f----------------------+ 
    +------------------------------------------------+ +----------------------------------------------+ 
    |      [Container]       |          e            |
    ");
}

#[test]
fn focus_parent_climbs_one_container_and_stops_at_root() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let descendant = dome.open_focused(window("w2"));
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
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                      w0                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.observe_focus(descendant);
    let guarded = dome.published_state();
    assert!(guarded.windows[&descendant].urgent);

    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w1 51,1 48x8 highlighted
      w2 51,11 48x8 highlighted
                                                                                                        
     ************************************************  ************************************************ 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                      w1                      * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  ************************************************ 
     *                      w0                      *                                                   
     *                                              *                                                   
     *                                              *  ************************************************ 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                      w2                      * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     ************************************************  ************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    assert_eq!(dome.snapshot(), before);
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 51,1 48x3
      w2 51,6 48x3
      w3 1,11 98x8 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                      w1                      | 
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                      w2                      | 
     +----------------------------------------------+  +----------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w3                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");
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
      w0 34,1 32x18 highlighted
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
      w0 1,11 98x8 highlighted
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
      w1 68,1 31x18 highlighted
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
      w2 34,1 32x18 highlighted
                                                                                                        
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
      w3 34,1 32x18 highlighted
      container tabbed active=1 titles=[w1, w2]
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
      w3 68,1 31x18 highlighted
                                                                                                        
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
      w1 1,11 98x8 highlighted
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
      w1 51,1 48x18 highlighted
                                                                                                        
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
      w1 1,1 98x8 highlighted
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
     |                                              |  ***********************  *********************** 
     |                                              |  *                     *  *                     * 
     |                                              |  *          w3         *  *          w4         * 
     |                                              |  *                     *  *                     * 
     +----------------------------------------------+  ***********************  ***********************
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
                                                                                                        
     +-----------------------------+  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *              w3              *  |              w1             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  ********************************  +-----------------------------+ 
     |              w0             |                                                                    
     |                             |                                                                    
     |                             |  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *              w4              *  |              w2             | 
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
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *              w3             * 
     |                             |  |                              |  ******************************* 
     |              w1             |  |              w2              |                                  
     |                             |  |                              |                                  
     |                             |  |                              |  ******************************* 
     |                             |  |                              |  *              w4             * 
     +-----------------------------+  +------------------------------+  *******************************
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
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************  ************************************************ 
     *                      w3                      *  *                      w4                      * 
     *                                              *  *                                              * 
     ************************************************  ************************************************ 
                                                                                                        
                                                                                                        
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
      w1 1,11 98x8 highlighted
                                                                                                        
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
      w2 51,11 48x8 highlighted
                                                                                                        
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
      w2 51,3 23x16 highlighted
      w4 76,5 11x14
      w5 89,5 10x14
      container tabbed active=1 titles=[w1, Container]
      container tabbed active=1 titles=[w3, Container]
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
      w2 51,3 48x7 highlighted
      w4 51,14 23x5
      w5 76,14 23x5
      container tabbed active=1 titles=[w1, Container]
      container tabbed active=1 titles=[w3, Container]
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
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w0                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     ************************************************************************************************** 
                                                                                                        
                                                                                                        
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
      w2 51,1 48x18 highlighted
                                                                                                        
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
      w1 34,1 32x18 highlighted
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
      w2 51,1 48x18 highlighted
                                                                                                        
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
      w3 51,11 48x8 highlighted
                                                                                                        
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
      w3 51,3 48x16 highlighted
      container tabbed active=1 titles=[w0, Container]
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
      w3 51,3 48x16 highlighted
      container tabbed active=1 titles=[w2, w3]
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
fn move_container_to_empty_workspace_keeps_its_windows_together() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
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
      w1 1,1 98x18 highlighted
                                                                                                        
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
                                                                                                        
     ************************************************  ************************************************ 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                      w0                      *  *                      w2                      * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     ************************************************  ************************************************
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
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w0                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                      w3                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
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
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w3                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************  ************************************************ 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                      w0                      *  *                      w2                      * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     ************************************************  ************************************************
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
      container tabbed active=1 titles=[w3, Container]
    +--------------------------------------------------------------------------------------------------+
    |                       w3                        |                  [Container]                   |
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w0                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                      w4                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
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
      w5 float
                                                                                                        
     +-----------------------------+  ********************************  +-----------------------------+ 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *              w0              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  ********************************  |                             | 
     |              w3             |                                    |              w4             | 
     |                             |                                    |                             | 
     |                             |  ********************************  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *              w2              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     |                             |  *                              *  |                             | 
     +-----------------------------+  ********************************  +-----------------------------+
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
      w19 51,1 48x18 highlighted
                                                                                                        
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
    dome.advance_time(std::time::Duration::from_millis(500));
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("c"));
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      c 1,1 48x18 highlighted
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("b"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("e"));
    dome.advance_time(std::time::Duration::from_millis(500));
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("c"));
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      c 1,1 48x8 highlighted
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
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
                                                                                                        
     ************************************************  ************************************************ 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                      w2                      * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  ************************************************ 
     *                      w0                      *                                                   
     *                                              *                                                   
     *                                              *  ************************************************ 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                      w3                      * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     ************************************************  ************************************************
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
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                      w0                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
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
      w3 68,1 31x18 highlighted
                                                                                                        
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
      a 1,1 48x18 highlighted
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
      c 34,1 32x18 highlighted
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
      e 68,11 31x8 highlighted
                                                                                                        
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
      b 51,1 23x18 highlighted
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
      b 1,11 48x8 highlighted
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
      d 51,1 48x8 highlighted
                                                                                                        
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
      d 51,11 48x8 highlighted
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
      b 68,1 31x18 highlighted
                                                                                                        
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
      a2 51,1 48x18 highlighted
                                                                                                        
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
      a 1,1 48x18 highlighted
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
      a 1,1 48x18 highlighted
      b float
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
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    let c = dome.open_focused(window("c"));
    dome.apply_layout(
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            split = "vertical", children = { { title = "c" }, { title = "a" }, { title = "b" } },
        },
    } } }"#,
    );
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert_eq!(layout.len(), 3, "{layout:?}");
    assert_eq!(tiling_rectangle(&layout, c), PixelRect::new(1, 1, 98, 5));
    assert_eq!(tiling_rectangle(&layout, a), PixelRect::new(1, 8, 98, 4));
    assert_eq!(tiling_rectangle(&layout, b), PixelRect::new(1, 14, 98, 5));

    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let w2 = dome.open_focused(window("w2"));
    dome.apply_layout("return {}");
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert_eq!(layout.len(), 3, "{layout:?}");
    let mut rectangles = [w0, w1, w2].map(|window| tiling_rectangle(&layout, window));
    rectangles.sort_by_key(|rectangle| rectangle.x().value());
    assert_eq!(
        rectangles,
        [
            PixelRect::new(1, 1, 31, 18),
            PixelRect::new(34, 1, 32, 18),
            PixelRect::new(68, 1, 31, 18),
        ]
    );

    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.apply_layout("return {}");
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert_eq!(layout.len(), 2, "{layout:?}");
    let mut rectangles = [w0, w1].map(|window| tiling_rectangle(&layout, window));
    rectangles.sort_by_key(|rectangle| rectangle.x().value());
    assert_eq!(
        rectangles,
        [PixelRect::new(1, 1, 48, 18), PixelRect::new(51, 1, 48, 18)]
    );
}

#[test]
fn apply_layout_switching_master_to_tree_places_migrated_windows_in_declared_slots() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = { layout = "master" } } }"#,
    );
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
    dome.apply_layout(
        r#"return { primary = { ["0"] = {
        layout = "partition_tree", tree = {
            split = "vertical", children = { { title = "w0" }, { title = "w1" }, { title = "w2" } },
        },
    } } }"#,
    );
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert_eq!(layout.len(), 3, "{layout:?}");
    assert_eq!(tiling_rectangle(&layout, w0), PixelRect::new(1, 1, 98, 5));
    assert_eq!(tiling_rectangle(&layout, w1), PixelRect::new(1, 8, 98, 4));
    assert_eq!(tiling_rectangle(&layout, w2), PixelRect::new(1, 14, 98, 5));

    dome.close(w0);
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert_eq!(layout.len(), 2, "{layout:?}");
    assert_eq!(tiling_rectangle(&layout, w1), PixelRect::new(1, 1, 98, 8));
    assert_eq!(tiling_rectangle(&layout, w2), PixelRect::new(1, 11, 98, 8));

    dome.close(w1);
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert_eq!(layout.len(), 1, "{layout:?}");
    assert_eq!(tiling_rectangle(&layout, w2), PixelRect::new(1, 1, 98, 18));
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
      a 1,1 48x18 highlighted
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
      a 1,1 98x8 highlighted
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
      a 1,3 98x16 highlighted
      container tabbed active=0 titles=[a, b]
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
      a 1,1 48x18 highlighted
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
      a 51,1 48x18 highlighted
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
              a 1,1 48x18 highlighted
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
fn open_window_matching_float_rule_floats_without_resizing_tiles() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 float highlighted
    ");

    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    dome.open_focused(window("f0").frame([10, 3, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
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
            let layouts = SavedLayout::parse(&dome.save_layout());
            let float = layouts.titles("primary", "0", "float");
            let fullscreen_titles = layouts.titles("primary", "0", "fullscreen");
            assert_eq!(float.len(), 1);
            assert_eq!(fullscreen_titles.len(), count - 2);
            let floating = float[0].as_str();
            let fullscreen = fullscreen_titles.first().map(String::as_str);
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
            let fallback_window =
                open_fallback.then(|| dome.open_focused(window(&fallback).frame([10, 3, 40, 10])));
            if open_fallback {
                let after = SavedLayout::parse(&dome.save_layout());
                assert_eq!(after.titles("primary", "0", "float"), float);
                assert_eq!(
                    after.titles("primary", "0", "fullscreen"),
                    fullscreen_titles
                );
            }
            let handle_of = |title: &str| {
                windows[titles
                    .iter()
                    .position(|candidate| candidate == title)
                    .unwrap()]
            };
            if let Some(title) = fullscreen {
                assert_eq!(workspace_fullscreen(&mut dome), Some(handle_of(title)));
                dome.close(handle_of(title));
            }
            let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
            assert_eq!(
                layout.len(),
                if open_fallback { 3 } else { 2 },
                "{layout:?}"
            );
            assert!(is_float(&layout, handle_of(floating)), "{layout:?}");
            let mut rectangles: Vec<_> = std::iter::once(handle_of(tiled[0].as_str()))
                .chain(fallback_window)
                .map(|window| tiling_rectangle(&layout, window))
                .collect();
            rectangles.sort_by_key(|rectangle| rectangle.x().value());
            let expected = if open_fallback {
                vec![PixelRect::new(1, 1, 48, 18), PixelRect::new(51, 1, 48, 18)]
            } else {
                vec![PixelRect::new(1, 1, 98, 18)]
            };
            assert_eq!(rectangles, expected);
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
fn toggle_float_floats_window_then_tiles_it_back_in_place() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w1 float highlighted
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted
                                                                                                        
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    let nested = dome.snapshot();
    assert_snapshot!(nested, @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5
      w2 51,8 48x4
      w3 51,14 48x5 highlighted
                                                                                                        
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
      w3 float highlighted
                                                                                                        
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
     |                                              |  |                                              | 
     |                                              |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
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
      f1 float highlighted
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
                                                                                                        
     ************************************************  ************************************************ 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                      w0                      *  *                      w1                      * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     *                                              *  *                                              * 
     ************************************************  ************************************************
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
fn click_tab_while_float_focused_selects_tab_target() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    let container = dome.tab_container(&["w0", "w1"]);
    dome.click_tab_index(container, 0);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 98x16 highlighted
      w2 float
      container tabbed active=0 titles=[w0, w1]
    +--------------------------------------------------------------------------------------------------+
    |                      [w0]                       |                      w1                        |
                                                                                                        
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
      f0 float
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
    dome.focus(float);
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 float highlighted
      w0 1,1 48x18
      w1 51,1 48x18
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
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
      f0 float
      w0 1,1 48x18
      w1 51,1 48x18 highlighted
                                                                                                        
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
      f0 float highlighted
      f1 float
    ");
}

#[test]
fn close_or_minimize_last_tiling_window_leaves_float_alone_on_workspace() {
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
      w1 float highlighted
    ");
    let (mut dome, tiling) = setup();
    dome.focus(tiling);
    dome.minimize(tiling);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    minimized: w0 "w0"
    primary 0,0 100x20 border 1
      w1 float highlighted
    "#);
    let (mut dome, tiling) = setup();
    dome.minimize(tiling);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    minimized: w0 "w0"
    primary 0,0 100x20 border 1
      w1 float highlighted
    "#);
}

#[test]
fn run_tiling_verb_under_fullscreen_changes_nothing() {
    let mut dome = TestDome::with_layout("return {}", FLOAT_AND_FULLSCREEN_RULES);
    dome.open_focused(window("w0"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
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
      w2 51,3 48x16 highlighted
      container tabbed active=1 titles=[w1, w2]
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
    dome.advance_time(std::time::Duration::from_millis(500));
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
    dome.advance_time(std::time::Duration::from_millis(500));
    let first = dome.open_focused(window("w1"));
    dome.advance_time(std::time::Duration::from_millis(500));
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(first);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(first));
    assert_eq!(
        fullscreen_window(&selected.state.monitors[0].layout),
        Some(second)
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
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
        (dome, first, second)
    };
    let (mut dome, first, _) = setup();
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.focus(first);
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
    let (mut dome, first, second) = setup();
    dome.close(second);
    dome.focus(first);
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
    dome.focus(second);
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
      w1 51,1 48x18 highlighted
                                                                                                        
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
    let (mut dome, first, second) = setup();
    dome.close(first);
    dome.focus(second);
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
    let second = dome.open_focused(window("f1").frame([30, 6, 40, 10]));
    dome.close(first);
    dome.focus(second);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn close_minimize_or_move_last_fullscreen_without_tiling_leaves_float_alone_on_workspace() {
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
      w0 float highlighted
    ");
    let (mut dome, fullscreen) = setup();
    dome.minimize(fullscreen);
    assert_snapshot!(dome.snapshot(), @r#"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    minimized: w1 "w1"
    primary 0,0 100x20 border 1
      w0 float highlighted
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
      w0 float highlighted
    ");
}

#[test]
fn toggle_fullscreen_after_selecting_float_enters_float_fullscreen() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.advance_time(std::time::Duration::from_millis(500));
    let float = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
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
      f0 float
      w0 1,1 48x18
      w1 51,1 48x18 highlighted
                                                                                                        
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
      f0 68,1 31x18 highlighted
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
fn select_window_under_fullscreen_preserves_coverage_until_fullscreen_closes() {
    let mut dome = TestDome::new("return {}");
    let first = dome.open_focused(window("w0"));
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.advance_time(std::time::Duration::from_millis(500));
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(first);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(first));
    assert!(matches!(
        &selected.state.monitors[0].layout,
        crate::MonitorLayout::Fullscreen { window, rectangle, .. }
            if *window == fullscreen && *rectangle == crate::PixelRect::new(0, 0, 100, 20)
    ));
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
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
fn unminimize_fullscreen_window_covers_float_without_changing_its_mode() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.advance_time(std::time::Duration::from_millis(500));
    let fullscreen = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.minimize(fullscreen);
    dome.advance_time(std::time::Duration::from_millis(500));
    let floating = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.unminimize(fullscreen);
    let restored = dome.publish(dome.now());
    assert_eq!(
        restored.state.windows[&floating].display_mode,
        Some(crate::publication::DisplayMode::Float)
    );
    assert_eq!(
        fullscreen_window(&restored.state.monitors[0].layout),
        Some(fullscreen)
    );
    dome.focus(floating);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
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
    dome.close(fullscreen);
    dome.focus(floating);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
      w2 float highlighted
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn apply_layout_retains_windows_in_declared_display_modes() {
    let mut dome = TestDome::new("return {}");
    let tiling = dome.open_focused(window("w0"));
    let first = dome.open_focused(window("w1"));
    let second = dome.open_focused(window("w2"));
    let floating = dome.open_focused(window("w3"));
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
    let visible =
        workspace_fullscreen(&mut dome).expect("a fullscreen slot holder covers the workspace");
    assert!([first, second].contains(&visible));
    let covered = if visible == first { second } else { first };
    dome.close(visible);
    assert_eq!(workspace_fullscreen(&mut dome), Some(covered));
    dome.close(covered);
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert!(is_float(&layout, floating), "{layout:?}");
    assert_eq!(
        tiling_rectangle(&layout, tiling),
        PixelRect::new(1, 1, 98, 18)
    );
}

fn workspace_fullscreen(dome: &mut TestDome) -> Option<crate::WindowHandle> {
    let state = dome.publish(dome.now()).state;
    let workspace = state
        .workspaces
        .iter()
        .find(|workspace| workspace.name == "0")
        .unwrap();
    shown_layout(&state, workspace.id).and_then(fullscreen_window)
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
      f0 float
      w0 1,1 48x18
      w2 51,1 48x18 highlighted
                                                                                                        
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
    let (mut dome, float) = setup();
    let tiling = dome.open_focused(window("w2"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 float
      w0 1,1 48x18
      w2 51,1 48x18 highlighted
                                                                                                        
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
    dome.unset_fullscreen(tiling);
    assert_eq!(dome.snapshot(), before);
    dome.unset_fullscreen(float);
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn update_monitor_scale_scales_tab_bar_height() {
    use crate::tests::fixtures::{monitor_in, window_in};
    use crate::{Physical, PixelRect};

    let work_area = PixelRect::<Physical>::new(0, 0, 100, 20);
    let mut dome = TestDome::<Physical>::boot("return {}", None, work_area);
    dome.open_focused(window_in("w0", work_area));
    dome.open_focused(window_in("w1", work_area));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted
      container tabbed active=1 titles=[w0, w1]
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
        monitor_in("primary", [0, 0, 100, 20]).scale(2.0),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 2
      w1 2,6 96x12 highlighted
      container tabbed active=1 titles=[w0, w1]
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

    let mut dome = TestDome::<Physical>::boot(
        "return { partition_tree = { tab_bar_height = 1 } }",
        None,
        work_area,
    );
    dome.open_focused(window_in("w0", work_area));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let middle = dome.open_focused(window_in("w1", work_area));
    dome.open_focused(window_in("w2", work_area));
    dome.focus(middle);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window_in("w3", work_area));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.update_monitor(
        crate::MonitorHandle::new(0),
        monitor_in("primary", [0, 0, 100, 20]).scale(1.5),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 2
      w0 2,2 96x3
      w2 2,15 96x3
      w3 2,10 96x1 highlighted
      container tabbed active=1 titles=[w1, w3]
                                                                                                        
                                                                                                        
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

        let first_update = dome.publish(dome.now());

        dome.update_monitor(
            crate::MonitorHandle::new(0),
            monitor_in::<U>("primary", [0, 0, 100, 40]).scale(2.0),
            None,
        );

        let second_update = dome.publish(dome.now());

        (first_update, second_update)
    }

    fn border_and_tab_bar<U: UnitKind>(update: &DomeUpdate<U>) -> (Length<U>, Length<U>) {
        let monitor = &update.state.monitors[0];
        let tab_bar_height = tabbed_containers(&monitor.layout)
            .first()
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
    dome.advance_time(std::time::Duration::from_millis(500));
    let w2 = dome.open_focused(window("w2"));

    let update = dome.publish(dome.now());

    let ws = &update.state.workspaces[0];
    let members: Vec<_> = update
        .state
        .windows
        .iter()
        .filter(|(_, window)| window.workspace == Some(ws.id))
        .map(|(handle, _)| *handle)
        .collect();
    assert_eq!(members.len(), 2, "workspace has two members");
    assert!(members.contains(&w1));
    assert!(members.contains(&w2));
    assert_eq!(update.state.focused_workspace, ws.id);
    assert_eq!(
        update.state.selected_window,
        Some(w2),
        "last focused window is selected"
    );

    let layout = tiled_windows(&update.state.monitors[0].layout);
    assert_eq!(layout.len(), 2, "two layout entries");
    for (handle, layout) in layout {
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
    let layout_handles: Vec<_> = layout.iter().map(|(h, _)| *h).collect();
    assert!(layout_handles.contains(&w1));
    assert!(layout_handles.contains(&w2));

    let pw1 = &update.state.windows[&w1];
    assert_eq!(pw1.display_mode, Some(DisplayMode::Tiling));
    assert!(!pw1.minimized);

    let pw2 = &update.state.windows[&w2];
    assert_eq!(pw2.display_mode, Some(DisplayMode::Tiling));
    assert!(!pw2.minimized);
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
    assert_eq!(pw.display_mode, Some(DisplayMode::Float));

    let (_, layout) = tiled_windows(&update.state.monitors[0].layout)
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

    for monitor in &update.state.monitors {
        assert!(
            !tiled_windows(&monitor.layout).iter().any(|(h, _)| *h == w2),
            "minimized window must not appear in layout"
        );
    }

    let ws = &update.state.workspaces[0];
    let members: Vec<_> = update
        .state
        .windows
        .iter()
        .filter(|(_, window)| window.workspace == Some(ws.id))
        .map(|(handle, _)| *handle)
        .collect();
    assert_eq!(members, vec![w1]);
    let layout = tiled_windows(&update.state.monitors[0].layout);
    assert_eq!(layout.len(), 1);
    assert_eq!(layout[0].0, w1);
    assert_eq!(
        update.state.windows[&w1].display_mode,
        Some(DisplayMode::Tiling)
    );
}

#[test]
fn open_two_tiled_windows_publishes_layout() {
    use crate::PixelRect;

    let mut dome = TestDome::with_primary_work_area(
        "return { partition_tree = { automatic_tiling = false } }",
        PixelRect::new(0, 0, 200, 100),
    );
    let w1 = dome.open_focused(window("left"));
    let w2 = dome.open_focused(window("right"));

    let update = dome.publish(dome.now());
    let layout = tiled_windows(&update.state.monitors[0].layout);

    assert_eq!(layout.len(), 2);
    let handles: Vec<_> = layout.iter().map(|(h, _)| *h).collect();
    assert!(handles.contains(&w1));
    assert!(handles.contains(&w2));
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
        Some(DisplayMode::Float),
        "matched window is float"
    );
    let layout_entry = tiled_windows(&update.state.monitors[0].layout)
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
    assert!(
        shown_layout(&update.state, active_ws.id)
            .is_some_and(|layout| !tiled_windows(layout).is_empty()),
        "active workspace has layout"
    );
    assert_eq!(update.state.windows[&w2].workspace, Some(active_ws.id));

    let inactive = update.state.windows[&w1]
        .workspace
        .expect("w1 stays on its workspace");
    assert_ne!(inactive, update.state.focused_workspace);
    assert!(
        update.state.workspaces.iter().any(|ws| ws.id == inactive),
        "inactive workspace with w1 present"
    );
    assert!(
        shown_layout(&update.state, inactive).is_none(),
        "inactive workspace has no executable layout"
    );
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
        Some(DisplayMode::Tiling),
        "minimized tiling window retains Tiling mode"
    );
    assert_eq!(pt.workspace, None);

    let pf = &update.state.windows[&floating];
    assert!(pf.minimized);
    assert_eq!(
        pf.display_mode,
        Some(DisplayMode::Float),
        "minimized float window retains Float mode"
    );
    assert_eq!(pf.workspace, None);
}
