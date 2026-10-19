use crate::action::{
    Action, FocusTarget, MasterTarget, MonitorTarget, MoveTarget, TabDirection, ToggleTarget,
};
use insta::assert_snapshot;

use crate::core::{FractionalLength, LimitObservation, LimitUpdate};

use crate::tests::fixtures::{TestDome, monitor, monitor_in, window, window_in};
use crate::{Physical, PixelRect};

const MASTER: &str = "return { layout = 'master' }";

fn layout(entry: &str) -> String {
    format!("return {{ primary = {{ ['0'] = {{ layout = 'master', {entry} }} }} }}")
}

#[test]
fn load_master_ratio_below_half_preserves_pane_split() {
    for mut dome in [
        TestDome::new("return { layout = 'master', master = { master_ratio = 0.499999999 } }"),
        TestDome::with_layout(MASTER, &layout("master_ratio = 0.499999999")),
    ] {
        dome.open_focused(window("w0"));
        dome.open_focused(window("w1"));
        let snapshot = dome.snapshot();
        assert!(snapshot.contains("  w0 1,1 47x18"), "{snapshot}");
        assert!(snapshot.contains("  w1 50,1 49x18"), "{snapshot}");
    }
}

#[test]
fn open_first_window_fills_work_area() {
    let mut dome = TestDome::new(MASTER);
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
fn open_second_window_splits_panes_at_master_ratio() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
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

    let mut dome = TestDome::new("return { layout = 'master', master = { master_ratio = 0.7 } }");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 68x18
      w1 71,1 28x18 highlighted
                                                                                                        
     +------------------------------------------------------------------+  **************************** 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                w0                                |  *            w1            * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     |                                                                  |  *                          * 
     +------------------------------------------------------------------+  ****************************
    ");
}

#[test]
fn open_third_window_stacks_secondary_pane_evenly() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8 highlighted
                                                                                                        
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
fn master_more_past_window_count_stacks_all_in_master() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    for _ in 0..4 {
        dome.run_action(Action::Master {
            target: MasterTarget::More,
        });
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x5
      w1 1,8 98x4
      w2 1,14 98x5 highlighted
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                               w1                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                               w2                                               * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn grow_and_shrink_resize_focused_pane_and_collapse_at_bounds() {
    let mut dome = TestDome::new(MASTER);
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 43x18
      w1 46,1 53x18 highlighted
                                                                                                        
     +-----------------------------------------+  ***************************************************** 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                    w0                   |  *                         w1                        * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     |                                         |  *                                                   * 
     +-----------------------------------------+  *****************************************************
    ");
    dome.run_action(Action::Shrink);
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
    dome.focus(first);
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 53x18 highlighted
      w1 56,1 43x18
                                                                                                        
     *****************************************************  +-----------------------------------------+ 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                         w0                        *  |                    w1                   | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *****************************************************  +-----------------------------------------+
    ");
    for _ in 0..12 {
        dome.run_action(Action::Shrink);
    }
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w1                                               | 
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
    for _ in 0..21 {
        dome.run_action(Action::Grow);
    }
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
fn master_more_promotes_top_secondary_window() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 1,11 48x8
      w2 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                      w2                      * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn master_more_skips_secondary_slot_holders() {
    let mut dome = TestDome::with_layout(MASTER, &layout("secondary = { { title = 'w1' } }"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 51,1 48x18
      w2 1,11 48x8 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                      w1                      | 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w2                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("secondary = { { title = 'w1' }, { title = 'w2' } }"),
    );
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    let before = dome.snapshot();
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    assert_eq!(dome.snapshot(), before);

    let mut dome = TestDome::with_layout(MASTER, &layout("master = { { title = 'w0' } }"));
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.focus(first);
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    dome.run_action(Action::Master {
        target: MasterTarget::More,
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
fn master_fewer_moves_last_master_window_to_top_of_secondary() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    dome.run_action(Action::Master {
        target: MasterTarget::Fewer,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8 highlighted
                                                                                                        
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
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { { title = 'w0' }, { title = 'w1' } }, master_count = 2"),
    );
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Master {
        target: MasterTarget::Fewer,
    });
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

    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let before = dome.snapshot();
    dome.run_action(Action::Master {
        target: MasterTarget::Fewer,
    });
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn master_more_changes_only_focused_workspace() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w2 1,1 98x8
      w3 1,11 98x8 highlighted
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                               w2                                               | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                               w3                                               * 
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
fn reload_reserved_area_change_fits_panes_to_new_work_area() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.reload("return { layout = 'master', reserved_area = function() return { top = 2 } end }");
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,2 100x18 border 1
      w0 1,3 48x16
      w1 51,3 48x7
      w2 51,12 48x7 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |                                                   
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
fn load_layout_master_ratio_and_count_size_panes_unless_out_of_range() {
    let mut dome = TestDome::with_layout(MASTER, &layout("master_ratio = 0.6, master_count = 2"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 58x8
      w1 1,11 58x8
      w2 61,1 38x18 highlighted
                                                                                                        
     +--------------------------------------------------------+  ************************************** 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                           w0                           |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     +--------------------------------------------------------+  *                                    * 
                                                                 *                 w2                 * 
                                                                 *                                    * 
     +--------------------------------------------------------+  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                           w1                           |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     +--------------------------------------------------------+  **************************************
    ");

    let mut dome = TestDome::with_layout(MASTER, &layout("master_ratio = 1.5, master_count = 0"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8 highlighted
                                                                                                        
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
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::with_layout(MASTER, &layout("master_ratio = 0"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 98x8
      w2 1,11 98x8 highlighted
                                                                                                        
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
     *                                               w2                                               * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     **************************************************************************************************
    ");

    let mut dome = TestDome::with_layout(MASTER, &layout("master_ratio = 1"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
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
fn open_master_match_into_full_master_evicts_last_window_without_tiling_slot() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { { title = 'w2' } }, master_count = 2"),
    );
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 51,1 48x18
      w2 1,11 48x8 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                      w1                      | 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w2                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("float = { { title = 'w0' } }, master = { { title = 'w1' } }"),
    );
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 51,1 48x18
      w1 1,1 48x18 highlighted
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w1                      *  |                      w0                      | 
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
fn open_master_match_into_master_of_slot_holders_raises_master_count() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout(
            "master = { { title = 'w0' }, { title = 'w1' } }, secondary = { { title = 'w3' } }",
        ),
    );
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 1,11 48x8
      w2 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                      w2                      * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { { title = 'w0' }, { title = 'w1' } }"),
    );
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 1,11 48x8
      w2 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                      w2                      * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn open_unmatched_window_with_master_room_joins_master() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { { title = 'w0' } }, master_count = 2"),
    );
    dome.open_focused(window("w0"));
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
}

#[test]
fn open_matched_windows_keep_matcher_order_within_each_pane() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout(
            "master = { { title = 'w1' }, { title = 'w0' } }, secondary = { { title = 'w3' }, { title = 'w2' } }, master_count = 2",
        ),
    );
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,11 48x8
      w1 1,1 48x8
      w2 51,11 48x8
      w3 51,1 48x8 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w3                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************ 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { { title = 'w1' } }, master_count = 2"),
    );
    dome.open_focused(window("w0"));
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
}

#[test]
fn open_window_whose_slots_are_held_takes_unmatched_placement() {
    let mut dome = TestDome::with_layout(MASTER, &layout("secondary = { { title = '/^t/' } }"));
    dome.open_focused(window("t0"));
    dome.open_focused(window("t1"));
    assert_snapshot!(dome.snapshot(), @"
    focused t1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      t0 51,1 48x18
      t1 1,1 48x18 highlighted
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      t1                      *  |                      t0                      | 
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

    let mut dome = TestDome::with_layout(
        MASTER,
        "return { primary = { ['1'] = { layout = 'master', master = { { title = 't0' } }, secondary = { { title = '/^t[13]$/' } }, master_count = 2 } } }",
    );
    dome.open_focused(window("t0"));
    let second = dome.open_focused(window("t1"));
    dome.open_focused(window("t2"));
    dome.run_action(Action::Master {
        target: MasterTarget::Fewer,
    });
    dome.close(second);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("t3"));
    assert_snapshot!(dome.snapshot(), @"
    focused t3 on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      t0 1,1 48x18
      t2 51,1 48x8
      t3 51,11 48x8 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      t2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                      t0                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      t3                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn open_match_after_move_lands_before_first_later_slot_holder() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("secondary = { { title = 'w1' }, { title = 'w2' }, { title = 'w3' } }"),
    );
    for title in ["w0", "w1", "w3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,14 48x5
      w2 51,1 48x5 highlighted
      w3 51,8 48x4
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |  |                      w3                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout(
            "master = { { title = 'w0' }, { title = 'w1' }, { title = 'w2' } }, master_count = 3",
        ),
    );
    dome.open_focused(window("w0"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,14 98x5
      w1 1,1 98x5 highlighted
      w2 1,8 98x4
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                               w1                                               * 
     *                                                                                                * 
     ************************************************************************************************** 
                                                                                                        
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                               w2                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+
    ");
}

#[test]
fn open_match_before_reordered_later_holders_uses_pane_order() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("secondary = { { title = 'w1' }, { title = 'w2' }, { title = 'w3' } }"),
    );
    for title in ["w0", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5 highlighted
      w2 51,14 48x5
      w3 51,8 48x4
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |  |                      w3                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w2                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
}

#[test]
fn move_slot_holders_across_panes_keeps_both_slots_held() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { { title = '/^a/' } }, secondary = { { title = '/^b/' } }"),
    );
    let first = dome.open_focused(window("a0"));
    dome.open_focused(window("b1"));
    dome.focus(first);
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    dome.open_focused(window("a2"));
    dome.open_focused(window("b3"));
    assert_snapshot!(dome.snapshot(), @"
    focused b3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a0 51,1 48x5
      a2 51,8 48x4
      b1 1,1 48x18
      b3 51,14 48x5 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      a0                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      b1                      |  |                      a2                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                      b3                      * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn click_restored_master_tab_without_prior_selection_selects_close_target() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { display = 'tabbed' }, master_count = 2"),
    );
    let first = dome.open_focused(window("first"));
    let second = dome.open_focused(window("second"));
    dome.minimize(first);
    dome.minimize(second);
    let now = dome.now();
    let minimized = dome.publish(now);
    assert_eq!(minimized.state.selected_window, None);
    for handle in [first, second] {
        assert!(minimized.state.windows[&handle].minimized);
    }
    dome.unminimize(first);
    dome.unminimize(second);
    let restored = dome.publish(now);
    assert_eq!(restored.state.selected_window, None);
    let workspace = &restored.state.workspaces[0];
    assert_eq!(workspace.selected_window, None);
    assert_eq!(workspace.fullscreen, None);
    assert_eq!(workspace.members, vec![first, second]);
    for handle in [first, second] {
        assert!(!restored.state.windows[&handle].minimized);
    }
    let container = workspace
        .containers
        .iter()
        .find(|container| container.is_tabbed)
        .expect("restored master pane has visible tabs");
    assert_eq!(container.tabs.len(), 2);
    let target_index = 1 - container.active_tab_index;
    let target = container.tabs[target_index].child;
    let crate::Child::Window(clicked) = target else {
        panic!("master tabs contain windows");
    };
    assert!([first, second].contains(&clicked));
    dome.click_tab(container.id, target);
    let selected = dome.publish(now);
    assert_eq!(selected.state.selected_window, Some(clicked));
    assert_eq!(selected.state.workspaces[0].selected_window, Some(clicked));
    let selected_container = selected.state.workspaces[0]
        .containers
        .iter()
        .find(|current| current.id == container.id)
        .expect("clicked master pane remains published");
    assert_eq!(selected_container.active_tab_index, target_index);
    assert_eq!(selected_container.tabs[target_index].child, target);
    dome.run_action(Action::Close);
    let compositor = dome.publish(dome.now());
    assert_eq!(
        compositor.commands,
        vec![crate::CompositorCommand::Close(clicked)]
    );
    assert_eq!(compositor.state.selected_window, Some(clicked));
    assert_eq!(compositor.state.workspaces[0].members, vec![first, second]);
}

#[test]
fn open_windows_into_layout_tabbed_pane_shows_tab_bar() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("master = { display = 'tabbed' }, master_count = 2"),
    );
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 48x16
      w2 51,1 48x18 highlighted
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

    let mut dome = TestDome::with_layout(MASTER, &layout("secondary = { display = 'tabbed' }"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,3 48x16 highlighted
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

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout(
            "master = { display = 'tabbed' }, secondary = { display = 'tabbed' }, master_count = 2",
        ),
    );
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 48x16
      w3 51,3 48x16 highlighted
      container 0,0 50x20 tabbed active=1 titles=[w0, w1]
      container 50,0 50x20 tabbed active=1 titles=[w2, w3]
    +------------------------------------------------++------------------------------------------------+
    |          w0            |        [w1]           ||          w2            |        [w3]           |
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w3                      * 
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
fn apply_layout_rematches_master_and_replaces_keyboard_master_count() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    dome.apply_layout(&layout("master = { { title = 'w2' } }"));
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("  w2 1,1 48x18"), "{snapshot}");
    let mut secondary_positions = Vec::new();
    for title in ["w0", "w1"] {
        let line = snapshot
            .lines()
            .find(|line| line.starts_with(&format!("  {title} ")))
            .unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        assert_eq!(fields[2], "48x8", "{snapshot}");
        secondary_positions.push(fields[1]);
    }
    secondary_positions.sort_unstable();
    assert_eq!(secondary_positions, ["51,1", "51,11"], "{snapshot}");
    assert!(!snapshot.contains(" float"), "{snapshot}");

    dome.apply_layout(&layout("master_count = 3"));
    let snapshot = dome.snapshot();
    let mut master_rectangles = Vec::new();
    for title in ["w0", "w1", "w2"] {
        let line = snapshot
            .lines()
            .find(|line| line.starts_with(&format!("  {title} ")))
            .unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        master_rectangles.push((fields[1], fields[2]));
    }
    master_rectangles.sort_unstable();
    assert_eq!(
        master_rectangles,
        [("1,1", "98x5"), ("1,14", "98x5"), ("1,8", "98x4")],
        "{snapshot}"
    );
    assert!(!snapshot.contains(" float"), "{snapshot}");
}

#[test]
fn save_layout_writes_each_window_as_own_matcher_in_its_pane() {
    let mut dome = TestDome::new(MASTER);
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "master",
        },
      },
    }
    "#);

    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "master",
          master = {
            { title = "w0" },
          },
        },
      },
    }
    "#);

    let mut dome = TestDome::with_layout(MASTER, &layout("secondary = { { title = 'w1' } }"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "master",
          master = {
            { title = "w0" },
          },
          secondary = {
            { title = "w1" },
            { title = "w2" },
          },
        },
      },
    }
    "#);

    let mut dome = TestDome::with_layout(MASTER, &layout("master = { { title = '/^w/' } }"));
    dome.open_focused(window("w0"));
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "master",
          master = {
            { title = "w0" },
          },
        },
      },
    }
    "#);
}

#[test]
fn save_and_apply_layout_restores_tabbed_pane_geometry() {
    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 2 } }");
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.focus(first);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 98x16 highlighted
      container 0,0 100x20 tabbed active=0 titles=[w0, w1]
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
    let saved = dome.save_layout();
    assert_snapshot!(saved, @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "master",
          master = { display = "tabbed", children = {
            { title = "w0" },
            { title = "w1" },
          } },
        },
      },
    }
    "#);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_ne!(dome.snapshot(), before);
    dome.apply_layout(&saved);
    let restored = dome.snapshot();
    assert!(
        restored.contains("container 0,0 100x20 tabbed"),
        "{restored}"
    );
    assert!(restored.contains("titles=[w0, w1]"), "{restored}");
    dome.focus(first);
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn save_layout_writes_floats_and_fullscreens_from_live_metadata() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("float = { { title = '/^f/' } }, fullscreen = { { title = '/^g/' } }"),
    );
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.open_focused(window("f2"));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.open_focused(window("g4"));
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "master",
          master = {
            { title = "w1" },
          },
          float = {
            { title = "w0" },
            { title = "f2" },
          },
          fullscreen = {
            { title = "w3" },
            { title = "g4" },
          },
        },
      },
    }
    "#);
}

#[test]
fn open_window_matching_float_matcher_floats_at_reported_rect() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f0' } }"));
    dome.open_focused(window("f0").frame([10, 2, 30, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *             f0             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
    dome.open_focused(window("w0"));
    dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 10,2 30x8 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |        ******************************                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *             f1             *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        ******************************         w0                                               | 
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
fn open_window_matching_fullscreen_matcher_covers_monitor() {
    let mut dome = TestDome::with_layout(MASTER, &layout("fullscreen = { { title = 'g1' } }"));
    dome.open_focused(window("w0"));
    dome.open_focused(window("g1"));
    assert_snapshot!(dome.snapshot(), @"
    focused g1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen g1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                g1                                                |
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
fn focus_left_and_right_cross_panes_to_last_focused_window() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    let last = dome.open_focused(window("w3"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18 highlighted
      w1 51,1 48x5
      w2 51,8 48x4
      w3 51,14 48x5
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                      w1                      | 
     *                                              *  |                                              | 
     *                                              *  +----------------------------------------------+ 
     *                                              *                                                   
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                      w0                      *  |                      w2                      | 
     *                                              *  |                                              | 
     *                                              *  +----------------------------------------------+ 
     *                                              *                                                   
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                      w3                      | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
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
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5
      w2 51,14 48x5
      w3 51,8 48x4 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                      w0                      |  *                      w3                      * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w2                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.close(last);
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8 highlighted
                                                                                                        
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
fn focus_up_and_down_cycle_within_pane_and_wrap() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5 highlighted
      w2 51,8 48x4
      w3 51,14 48x5
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w3                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let before = dome.snapshot();
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn close_focused_window_focuses_most_recently_focused_survivor() {
    let mut dome = TestDome::new(MASTER);
    let first = dome.open_focused(window("w0"));
    let second = dome.open_focused(window("w1"));
    let third = dome.open_focused(window("w2"));
    let last = dome.open_focused(window("w3"));
    dome.focus(second);
    dome.focus(last);
    dome.close(last);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8 highlighted
      w2 51,11 48x8
                                                                                                        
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
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.focus(first);
    dome.focus(third);
    dome.close(third);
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
fn move_scrolling_column_to_master_workspace_places_its_windows_in_secondary_pane() {
    let mut dome = TestDome::with_layout(
        MASTER,
        "return { primary = { ['1'] = { layout = 'scrolling' } } }",
    );
    dome.open_focused(window("w0"));
    dome.open_focused(window("w4"));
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
    let w2 = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    dome.focus(w2);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    let source = dome.snapshot();
    assert!(
        source.contains("workspaces: 0 on primary, 1 on primary (focused)"),
        "{source}"
    );
    assert!(source.starts_with("focused w3 on primary"), "{source}");
    assert!(source.contains("  w3 26,1 48x18"), "{source}");
    assert!(!source.contains(" float"), "{source}");
    assert_eq!(
        source
            .lines()
            .filter(|line| line.starts_with("  w"))
            .count(),
        1,
        "{source}"
    );

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    let destination = dome.snapshot();
    assert!(
        destination.contains("workspaces: 0 on primary (focused), 1 on primary"),
        "{destination}"
    );
    let focused = destination
        .lines()
        .next()
        .unwrap()
        .strip_prefix("focused ")
        .and_then(|line| line.strip_suffix(" on primary"))
        .expect("destination has a focused window");
    assert!(["w0", "w1", "w2", "w4"].contains(&focused), "{destination}");
    let focused_placement = destination
        .lines()
        .find(|line| line.starts_with(&format!("  {focused} ")))
        .expect("focused destination window is visible");
    assert!(focused_placement.contains(" highlighted"), "{destination}");
    assert!(destination.contains("  w0 1,1 48x18"), "{destination}");
    let mut secondary_rectangles = ["w1", "w2", "w4"].map(|title| {
        let line = destination
            .lines()
            .find(|line| line.starts_with(&format!("  {title} ")))
            .expect("window in destination secondary pane");
        let mut fields = line.split_whitespace().skip(1);
        (fields.next().unwrap(), fields.next().unwrap())
    });
    secondary_rectangles.sort();
    assert_eq!(
        secondary_rectangles,
        [("51,1", "48x5"), ("51,14", "48x5"), ("51,8", "48x4")],
        "{destination}"
    );
    assert_eq!(
        destination
            .lines()
            .filter(|line| line.starts_with("  w"))
            .count(),
        4,
        "{destination}"
    );
    assert!(!destination.contains(" float"), "{destination}");
}

#[test]
fn move_left_and_right_swap_across_panes() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    let second = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(second);
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 51,11 48x8
      w1 1,1 48x18 highlighted
      w2 51,1 48x8
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w2                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  +----------------------------------------------+ 
     *                      w1                      *                                                   
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w0                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 51,1 48x8
      w1 51,11 48x8 highlighted
      w2 1,1 48x18
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      w0                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                      w2                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn move_up_and_down_swap_within_pane_and_wrap() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x5
      w2 51,14 48x5
      w3 51,8 48x4 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                      w0                      |  *                      w3                      * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w2                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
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
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,14 48x5
      w2 51,8 48x4
      w3 51,1 48x5 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                      w3                      * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w0                      |  |                      w2                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w1                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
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
}

#[test]
fn move_left_with_master_room_promotes_without_swap() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("secondary = { { title = 'w1' } }, master_count = 2"),
    );
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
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
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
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
fn close_window_refills_master_from_top_of_secondary() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let last = dome.open_focused(window("w2"));
    dome.close(last);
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

    let mut dome = TestDome::new(MASTER);
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.close(first);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 48x18
      w2 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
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
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::with_layout(MASTER, &layout("secondary = { { title = 'w1' } }"));
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.close(first);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 51,1 48x18
      w2 1,1 48x18 highlighted
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w2                      *  |                      w1                      | 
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

    let mut dome = TestDome::new(MASTER);
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(first);
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      w1 1,1 48x18
      w2 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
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
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 2 } }");
    let first = dome.open_focused(window("w0"));
    for title in ["w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.close(first);
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 48x8
      w2 1,11 48x8
      w3 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                      w3                      * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w2                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
}

#[test]
fn run_ignored_or_targetless_verb_changes_nothing() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    for verb in [
        Action::Toggle {
            target: ToggleTarget::Spawn,
        },
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
        Action::Focus {
            target: FocusTarget::Parent,
        },
    ] {
        let before = dome.snapshot();
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?}");
    }

    let mut dome = TestDome::new(MASTER);
    for action in [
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
    ] {
        let before = dome.snapshot();
        dome.run_action(action.clone());
        assert_eq!(dome.snapshot(), before, "{action:?}");
    }
    for verb in [
        Action::Grow,
        Action::Shrink,
        Action::Master {
            target: MasterTarget::More,
        },
        Action::Master {
            target: MasterTarget::Fewer,
        },
    ] {
        let before = dome.snapshot();
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?}");
    }
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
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

    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    for action in [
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
    ] {
        let before = dome.snapshot();
        dome.run_action(action.clone());
        assert_eq!(dome.snapshot(), before, "{action:?}");
    }

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f0' } }"));
    dome.open_focused(window("f0"));
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 0,0 100x20 float highlighted
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                f0                                                *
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
    for action in [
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
    ] {
        let before = dome.snapshot();
        dome.run_action(action.clone());
        assert_eq!(dome.snapshot(), before, "{action:?}");
    }
    for verb in [
        Action::Grow,
        Action::Shrink,
        Action::Master {
            target: MasterTarget::More,
        },
        Action::Master {
            target: MasterTarget::Fewer,
        },
    ] {
        let before = dome.snapshot();
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?}");
    }

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f3' } }"));
    dome.open_focused(window("w0"));
    let second = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(second);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.open_focused(window("f3"));
    for action in [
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
    ] {
        let before = dome.snapshot();
        dome.run_action(action.clone());
        assert_eq!(dome.snapshot(), before, "{action:?}");
    }
    for verb in [
        Action::Toggle {
            target: ToggleTarget::Layout,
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
        Action::Grow,
        Action::Shrink,
    ] {
        let before = dome.snapshot();
        dome.run_action(verb.clone());
        assert_eq!(dome.snapshot(), before, "{verb:?}");
    }
}

#[test]
fn master_more_and_fewer_while_float_has_focus_change_master_count() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f3' } }"));
    for title in ["w0", "w1", "w2", "f3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f3 0,0 100x20 float highlighted
      w0 1,1 48x8
      w1 1,11 48x8
      w2 51,1 48x18
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                f3                                                *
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
    dome.run_action(Action::Master {
        target: MasterTarget::Fewer,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f3 0,0 100x20 float highlighted
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                f3                                                *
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
fn run_layout_verb_while_fullscreen_has_focus_changes_nothing() {
    let setup = || {
        let mut dome = TestDome::with_layout(MASTER, &layout("fullscreen = { { title = 'g3' } }"));
        dome.open_focused(window("w0"));
        let second = dome.open_focused(window("w1"));
        let third = dome.open_focused(window("w2"));
        dome.focus(second);
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Layout,
        });
        let tabs = dome.tab_container(&["w1", "w2"]);
        let fullscreen = dome.open_focused(window("g3"));
        (dome, fullscreen, (tabs, crate::Child::Window(third)))
    };
    let (mut control, fullscreen, _) = setup();
    control.close(fullscreen);
    let expected = control.snapshot();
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
            target: ToggleTarget::Layout,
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
        Action::Grow,
        Action::Shrink,
        Action::Master {
            target: MasterTarget::More,
        },
    ] {
        let (mut dome, fullscreen, _) = setup();
        dome.run_action(verb.clone());
        dome.close(fullscreen);
        assert_eq!(dome.snapshot(), expected, "{verb:?}");
    }
    let (mut dome, fullscreen, tabs) = setup();
    dome.click_tab(tabs.0, tabs.1);
    dome.close(fullscreen);
    assert_eq!(dome.snapshot(), expected);

    let setup_fewer = || {
        let mut dome = TestDome::with_layout(
            MASTER,
            &layout("master_count = 2, fullscreen = { { title = 'g3' } }"),
        );
        for title in ["w0", "w1", "w2"] {
            dome.open_focused(window(title));
        }
        let fullscreen = dome.open_focused(window("g3"));
        (dome, fullscreen)
    };
    let (mut control, fullscreen) = setup_fewer();
    control.close(fullscreen);
    let expected = control.snapshot();
    let (mut dome, fullscreen) = setup_fewer();
    dome.run_action(Action::Master {
        target: MasterTarget::Fewer,
    });
    dome.close(fullscreen);
    assert_eq!(dome.snapshot(), expected, "master fewer");
}

#[test]
fn click_tab_activates_tab_and_focuses_its_window() {
    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 2 } }");
    let first = dome.open_focused(window("first"));
    dome.open_focused(window("second"));
    dome.open_focused(window("secondary"));
    dome.focus(first);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.click_tab_index(dome.tab_container(&["first", "second"]), 1);
    assert_snapshot!(dome.snapshot(), @"
    focused second on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      second 1,3 48x16 highlighted
      secondary 51,1 48x18
      container 0,0 50x20 tabbed active=1 titles=[first, second]
    +------------------------------------------------+                                                  
    |         first          |      [second]         | +----------------------------------------------+ 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                   secondary                  | 
     *                    second                    *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");

    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.click_tab_index(dome.tab_container(&["w1", "w2"]), 0);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,3 48x16 highlighted
      container 50,0 50x20 tabbed active=0 titles=[w1, w2]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |         [w1]           |         w2            |
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    let before = dome.snapshot();
    dome.click_tab(
        dome.tab_container(&["w1", "w2"]),
        crate::Child::Window(crate::WindowHandle::new(isize::MAX)),
    );
    assert_eq!(dome.snapshot(), before);

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f3' } }"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.open_focused(window("f3"));
    dome.click_tab_index(dome.tab_container(&["w1", "w2"]), 0);
    assert_snapshot!(dome.snapshot(), @"
    focused f3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f3 0,0 100x20 float highlighted
      w0 1,1 48x18
      w1 51,3 48x16
      container 50,0 50x20 tabbed active=0 titles=[w1, w2]
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                f3                                                *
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
fn click_tab_after_pane_loses_tabs_keeps_focus() {
    for singleton in [false, true] {
        let mut dome = TestDome::new(MASTER);
        let master = dome.open_focused(window("master"));
        let first = dome.open_focused(window("first"));
        let second = dome.open_focused(window("second"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Layout,
        });
        let tabs = dome.tab_container(&["first", "second"]);
        if singleton {
            dome.close(second);
        } else {
            dome.run_action(Action::Toggle {
                target: ToggleTarget::Layout,
            });
        }
        dome.focus(master);
        let before = dome.snapshot();
        dome.click_tab(tabs, crate::Child::Window(first));
        assert_eq!(dome.snapshot(), before);
    }
}

#[test]
fn set_minimum_height_past_screen_scrolls_pane_to_focused_window() {
    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 3 } }");
    let windows: Vec<_> = (0..6)
        .map(|index| dome.open_focused(window(&format!("w{index}"))))
        .collect();
    for &id in &windows[..3] {
        dome.set_constraint(
            id,
            LimitObservation {
                min_height: LimitUpdate::Set(FractionalLength::new(12.0)),
                ..Default::default()
            },
        );
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,-7 48x12 off-screen
      w2 1,7 48x12 highlighted
      w3 51,1 48x5
      w4 51,8 48x4
      w5 51,14 48x5
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                      w1                      |  |                                              | 
     |                                              |  |                      w3                      | 
     +----------------------------------------------+  |                                              | 
                                                       +----------------------------------------------+ 
                                                                                                        
     ************************************************                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                      w4                      | 
     *                                              *  |                                              | 
     *                                              *  +----------------------------------------------+ 
     *                      w2                      *                                                   
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                      w5                      | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
    for &id in &windows[3..] {
        dome.set_constraint(
            id,
            LimitObservation {
                min_height: LimitUpdate::Set(FractionalLength::new(12.0)),
                ..Default::default()
            },
        );
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w5 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,-7 48x12 off-screen
      w2 1,7 48x12
      w4 51,-7 48x12 off-screen
      w5 51,7 48x12 highlighted
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w1                      |  |                      w4                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+ 
                                                                                                        
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w2                      |  *                      w5                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w6"));
    assert_snapshot!(dome.snapshot(), @"
    focused w6 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,-7 48x12 off-screen
      w2 1,7 48x12
      w4 51,-8 48x12 off-screen
      w5 51,6 48x12
      w6 51,20 48x0 highlighted off-screen
     |                                              |  |                                              | 
     |                                              |  |                      w4                      | 
     |                      w1                      |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     +----------------------------------------------+                                                   
                                                                                                        
                                                       +----------------------------------------------+ 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      w5                      | 
     |                      w2                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     +----------------------------------------------+
    ");
}

#[test]
fn move_or_close_window_out_of_scrolled_pane_clamps_its_scroll() {
    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 3 } }");
    let windows: Vec<_> = (0..6)
        .map(|index| dome.open_focused(window(&format!("w{index}"))))
        .collect();
    for &id in &windows {
        dome.set_constraint(
            id,
            LimitObservation {
                min_height: LimitUpdate::Set(FractionalLength::new(12.0)),
                ..Default::default()
            },
        );
    }
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w5 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x12
      w1 1,15 48x12 off-screen
      w4 51,-7 48x12 off-screen
      w5 51,7 48x12 highlighted
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                      w4                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                      w0                      |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                      w5                      * 
                                                       *                                              * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |
    ");

    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 3 } }");
    let windows: Vec<_> = (0..6)
        .map(|index| dome.open_focused(window(&format!("w{index}"))))
        .collect();
    for &id in &windows {
        dome.set_constraint(
            id,
            LimitObservation {
                min_height: LimitUpdate::Set(FractionalLength::new(12.0)),
                ..Default::default()
            },
        );
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.run_action(Action::Master {
        target: MasterTarget::Fewer,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,-7 48x12 off-screen
      w1 1,7 48x12
      w2 51,1 48x12 highlighted
      w3 51,15 48x12 off-screen
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                      w0                      |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                                              * 
                                                       *                      w2                      * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                      w3                      | 
     +----------------------------------------------+  |                                              | 
                                                       |                                              |
    ");

    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 3 } }");
    let windows: Vec<_> = (0..6)
        .map(|index| dome.open_focused(window(&format!("w{index}"))))
        .collect();
    for &id in &windows {
        dome.set_constraint(
            id,
            LimitObservation {
                min_height: LimitUpdate::Set(FractionalLength::new(12.0)),
                ..Default::default()
            },
        );
    }
    dome.close(windows[5]);
    assert_snapshot!(dome.snapshot(), @"
    focused w4 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x12
      w1 1,15 48x12 off-screen
      w3 51,-7 48x12 off-screen
      w4 51,7 48x12 highlighted
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                      w3                      | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                                              |                                                   
     |                      w0                      |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                      w4                      * 
                                                       *                                              * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |
    ");
}

#[test]
fn reload_smaller_minimum_height_clamps_pane_scroll() {
    let mut dome = TestDome::new(
        "return { layout = 'master', minimum_height = 12, master = { master_count = 3 } }",
    );
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.reload("return { layout = 'master', minimum_height = 1, master = { master_count = 3 } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x5
      w1 1,8 98x4
      w2 1,14 98x5 highlighted
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                               w0                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                               w1                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                               w2                                               * 
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn set_size_limits_center_capped_window_and_ignore_minimum_width() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("master"));
    let secondary = dome.open_focused(window("secondary"));
    dome.set_constraint(
        secondary,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(20.0)),
            ..Default::default()
        },
    );
    dome.set_constraint(
        secondary,
        LimitObservation {
            min_width: LimitUpdate::Set(FractionalLength::new(30.0)),
            ..Default::default()
        },
    );
    dome.set_constraint(
        secondary,
        LimitObservation {
            min_width: LimitUpdate::Cleared,
            ..Default::default()
        },
    );
    assert_snapshot!(dome.snapshot(), @"
    focused secondary on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      master 1,1 48x18
      secondary 60,1 30x18 highlighted
                                                                                                        
     +----------------------------------------------+           ******************************          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                    master                    |           *          secondary         *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     +----------------------------------------------+           ******************************
    ");

    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("master"));
    let first = dome.open_focused(window("first"));
    let second = dome.open_focused(window("second"));
    for window in [first, second] {
        dome.set_constraint(
            window,
            LimitObservation {
                max_height: LimitUpdate::Set(FractionalLength::new(12.0)),
                ..Default::default()
            },
        );
    }
    assert_snapshot!(dome.snapshot(), @"
    focused second on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      first 51,1 48x8
      master 1,1 48x18
      second 51,11 48x8 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                     first                    | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                    master                    |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                    second                    * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new(MASTER);
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.set_constraint(
        w0,
        LimitObservation {
            min_width: LimitUpdate::Set(FractionalLength::new(80.0)),
            ..Default::default()
        },
    );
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

    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.set_constraint(
        w1,
        LimitObservation {
            max_height: LimitUpdate::Set(FractionalLength::new(6.0)),
            ..Default::default()
        },
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,7 48x6 highlighted
                                                                                                        
     +----------------------------------------------+                                                   
     |                                              |                                                   
     |                                              |                                                   
     |                                              |                                                   
     |                                              |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w1                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  ************************************************ 
     |                                              |                                                   
     |                                              |                                                   
     |                                              |                                                   
     |                                              |                                                   
     |                                              |                                                   
     +----------------------------------------------+
    ");

    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.set_constraint(
        w1,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(30.0)),
            ..Default::default()
        },
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 60,1 30x18 highlighted
                                                                                                        
     +----------------------------------------------+           ******************************          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                      w0                      |           *             w1             *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     |                                              |           *                            *          
     +----------------------------------------------+           ******************************
    ");

    let mut dome = TestDome::new(MASTER);
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.set_constraint(
        w0,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(30.0)),
            ..Default::default()
        },
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 10,1 30x18
      w1 51,1 48x18 highlighted
                                                                                                        
              +----------------------------+           ************************************************ 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |             w0             |           *                      w1                      * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              |                            |           *                                              * 
              +----------------------------+           ************************************************
    ");

    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 2 } }");
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.set_constraint(
        w0,
        LimitObservation {
            min_width: LimitUpdate::Set(FractionalLength::new(80.0)),
            ..Default::default()
        },
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 48x16 highlighted
      w2 51,1 48x18
      container 0,0 50x20 tabbed active=0 titles=[w0, w1]
    +------------------------------------------------+                                                  
    |         [w0]           |         w1            | +----------------------------------------------+ 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w2                      | 
     *                      w0                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");

    let mut dome = TestDome::new("return { layout = 'master', maximum_width = '50%' }");
    dome.open_focused(window("w0"));
    dome.reload("return { layout = 'master', maximum_width = '50%', reserved_area = function() return { left = 40 } end }");
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 40,0 60x20 border 1
      w0 56,1 28x18 highlighted
                                                                
                    ****************************                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *            w0            *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    *                          *                
                    ****************************
    ");
    {
        let work_area = PixelRect::<Physical>::new(0, 0, 100, 20);
        let mut dome = TestDome::<Physical>::boot(
            "return { layout = 'master', maximum_width = 30 }",
            None,
            work_area,
        );
        dome.open_focused(window_in("w0", work_area));
        dome.update_monitor(
            crate::MonitorHandle::new(0),
            monitor_in("primary", [0, 0, 100, 20]).scale(2.0),
            None,
        );
        assert_snapshot!(dome.snapshot(), @"
        focused w0 on primary
        workspaces: 0 on primary (focused)
        primary 0,0 100x20 border 2
          w0 22,2 56x16 highlighted
                                                                                                            
                                                                                                            
                              ********************************************************                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                          w0                          *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              *                                                      *                      
                              ********************************************************
        ");
    }
}

#[test]
fn toggle_float_on_scrolled_tile_floats_at_its_shown_rect() {
    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 4 } }");
    let windows: Vec<_> = (0..4)
        .map(|index| dome.open_focused(window(&format!("w{index}"))))
        .collect();
    for id in windows {
        dome.set_constraint(
            id,
            LimitObservation {
                min_height: LimitUpdate::Set(FractionalLength::new(12.0)),
                ..Default::default()
            },
        );
    }
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,-7 98x12 off-screen
      w2 1,7 98x12
      w3 0,6 100x14 float highlighted
     |                                                                                                | 
     |                                                                                                | 
     |                                               w1                                               | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        
    ****************************************************************************************************
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                                                                  *
    *                                                w3                                                *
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
fn toggle_layout_tabs_focused_pane_and_back() {
    let mut dome = TestDome::new("return { layout = 'master', master = { master_count = 2 } }");
    let w0 = dome.open_focused(window("w0"));
    for title in ["w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 1,11 48x8
      w3 51,3 48x16 highlighted
      container 50,0 50x20 tabbed active=1 titles=[w2, w3]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |          w2            |        [w3]           |
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                      w0                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                                              * 
                                                       *                      w3                      * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.focus(w0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,3 48x16 highlighted
      w3 51,3 48x16
      container 0,0 50x20 tabbed active=0 titles=[w0, w1]
      container 50,0 50x20 tabbed active=1 titles=[w2, w3]
    +------------------------------------------------++------------------------------------------------+
    |         [w0]           |         w1            ||          w2            |        [w3]           |
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w0                      *  |                      w3                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8 highlighted
      w1 1,11 48x8
      w3 51,3 48x16
      container 50,0 50x20 tabbed active=1 titles=[w2, w3]
                                                      +------------------------------------------------+
     ************************************************ |          w2            |        [w3]           |
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                      w0                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  |                                              | 
                                                       |                                              | 
                                                       |                      w3                      | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w1                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");

    let mut dome = TestDome::new(MASTER);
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
      w0 1,1 48x18
      w2 51,3 48x16 highlighted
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
}

#[test]
fn focus_tab_next_and_prev_cycle_active_tab_and_wrap() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Tab {
            direction: TabDirection::Next,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,3 48x16 highlighted
      container 50,0 50x20 tabbed active=0 titles=[w1, w2, w3]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |     [w1]       |     w2        |     w3        |
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                      w1                      * 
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
        target: FocusTarget::Tab {
            direction: TabDirection::Prev,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w3 51,3 48x16 highlighted
      container 50,0 50x20 tabbed active=2 titles=[w1, w2, w3]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |      w1        |     w2        |    [w3]       |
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Tab {
            direction: TabDirection::Prev,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w2 51,3 48x16 highlighted
      container 50,0 50x20 tabbed active=1 titles=[w1, w2, w3]
                                                      +------------------------------------------------+
     +----------------------------------------------+ |      w1        |    [w2]       |     w3        |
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let before = dome.snapshot();
    dome.run_action(Action::Focus {
        target: FocusTarget::Tab {
            direction: TabDirection::Next,
        },
    });
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn open_second_tab_with_tab_bar_taller_than_screen_cuts_bar_to_screen() {
    let mut dome = TestDome::with_layout(
        "return { layout = 'master', partition_tree = { tab_bar_height = 30 } }",
        &layout("master = { display = 'tabbed' }, master_count = 2"),
    );
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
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
}

#[test]
fn update_monitor_scale_scales_tab_bar_height() {
    let work_area = PixelRect::<Physical>::new(0, 0, 100, 20);
    let mut dome = TestDome::<Physical>::boot(
        MASTER,
        Some(&layout("master = { display = 'tabbed' }, master_count = 2")),
        work_area,
    );
    dome.open_focused(window_in("w0", work_area));
    dome.open_focused(window_in("w1", work_area));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,3 98x16 highlighted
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
        monitor_in("primary", [0, 0, 100, 20]).scale(2.0),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 2
      w1 2,6 96x12 highlighted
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
}

#[test]
fn reload_master_count_and_ratio_reach_untuned_workspace() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.reload("return { layout = 'master', master = { master_count = 3 } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x5
      w1 1,8 48x4
      w2 1,14 48x5
      w3 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                                              * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                      w1                      |  *                      w3                      * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                                              * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                      w2                      |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.reload(MASTER);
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
    dome.reload("return { layout = 'master', master = { master_ratio = 0.7 } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 68x18
      w1 71,1 28x5
      w2 71,8 28x4
      w3 71,14 28x5 highlighted
                                                                                                        
     +------------------------------------------------------------------+  +--------------------------+ 
     |                                                                  |  |                          | 
     |                                                                  |  |            w1            | 
     |                                                                  |  |                          | 
     |                                                                  |  +--------------------------+ 
     |                                                                  |                               
     |                                                                  |                               
     |                                                                  |  +--------------------------+ 
     |                                w0                                |  |            w2            | 
     |                                                                  |  |                          | 
     |                                                                  |  +--------------------------+ 
     |                                                                  |                               
     |                                                                  |                               
     |                                                                  |  **************************** 
     |                                                                  |  *                          * 
     |                                                                  |  *            w3            * 
     |                                                                  |  *                          * 
     +------------------------------------------------------------------+  ****************************
    ");
}

#[test]
fn reload_keeps_keyboard_tuned_ratio_and_count() {
    let mut dome = TestDome::new(MASTER);
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Master {
        target: MasterTarget::More,
    });
    dome.reload("return { layout = 'master', master = { master_count = 3 } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x8
      w1 1,11 48x8
      w2 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  *                                              * 
                                                       *                      w2                      * 
                                                       *                                              * 
     +----------------------------------------------+  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    dome.focus(w0);
    dome.run_action(Action::Grow);
    dome.reload("return { layout = 'master', master = { master_ratio = 0.7 } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 53x8 highlighted
      w1 1,11 53x8
      w2 56,1 43x18
                                                                                                        
     *****************************************************  +-----------------------------------------+ 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                         w0                        *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *                                                   *  |                                         | 
     *****************************************************  |                                         | 
                                                            |                    w2                   | 
                                                            |                                         | 
     +---------------------------------------------------+  |                                         | 
     |                                                   |  |                                         | 
     |                                                   |  |                                         | 
     |                         w1                        |  |                                         | 
     |                                                   |  |                                         | 
     |                                                   |  |                                         | 
     |                                                   |  |                                         | 
     +---------------------------------------------------+  +-----------------------------------------+
    ");
}

#[test]
fn reload_keeps_layout_master_count_and_ratio_overrides() {
    let mut dome = TestDome::with_layout(MASTER, &layout("master_ratio = 0.6, master_count = 2"));
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.reload("return { layout = 'master', master = { master_count = 3, master_ratio = 0.7 } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 58x8
      w1 1,11 58x8
      w2 61,1 38x18 highlighted
                                                                                                        
     +--------------------------------------------------------+  ************************************** 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                           w0                           |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     +--------------------------------------------------------+  *                                    * 
                                                                 *                 w2                 * 
                                                                 *                                    * 
     +--------------------------------------------------------+  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                           w1                           |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     |                                                        |  *                                    * 
     +--------------------------------------------------------+  **************************************
    ");
}

#[test]
fn toggle_float_floats_tile_at_its_rect_and_back_keeps_focus() {
    let mut dome = TestDome::new(MASTER);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18
      w2 50,10 50x10 float highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w0                      |  |                      w1                      | 
     |                                              | **************************************************
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                       w2                       *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     +----------------------------------------------+ *                                                *
                                                      **************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8 highlighted
                                                                                                        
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
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    let mut dome = TestDome::new(MASTER);
    dome.add_monitor(monitor("external", [150, 0, 100, 20]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("external".into()),
        },
    });
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on external
    workspaces: 0 on primary (visible), 0 on external (focused)
    primary 0,0 100x20 border 1
    external 150,0 100x20 border 1
      w0 151,1 98x18
      w1 200,0 50x20 float highlighted
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        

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
}

#[test]
fn open_float_narrower_than_its_borders_gets_no_placement() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
    dome.open_focused(window("w0"));
    dome.open_focused(window("f1").frame([10, 2, 2, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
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
fn toggle_fullscreen_covers_monitor_and_toggling_back_tiles() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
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

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
    dome.open_focused(window("w0"));
    dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen f1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                f1                                                |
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
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 51,1 48x18 highlighted
      w0 1,1 48x18
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      f1                      * 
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
fn set_fullscreen_on_tile_or_float_covers_monitor() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    let tile = dome.open_focused(window("w1"));
    dome.set_fullscreen(tile);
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

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
    dome.open_focused(window("w0"));
    let float = dome.open_focused(window("f1"));
    dome.set_fullscreen(float);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen f1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                f1                                                |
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
fn set_fullscreen_on_fullscreen_window_keeps_its_place_in_stack() {
    let mut dome = TestDome::new(MASTER);
    let first = dome.open_focused(window("w0"));
    let second = dome.open_focused(window("w1"));
    dome.set_fullscreen(first);
    dome.set_fullscreen(second);
    let before = dome.snapshot();
    dome.set_fullscreen(first);
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn unset_fullscreen_tiles_window_and_ignores_non_fullscreen() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f3' } }"));
    dome.open_focused(window("w0"));
    let tile = dome.open_focused(window("w1"));
    let fullscreen = dome.open(window("w2"));
    dome.set_fullscreen(fullscreen);
    dome.focus(fullscreen);
    dome.unset_fullscreen(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x8
      w2 51,11 48x8 highlighted
                                                                                                        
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
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w2                      * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************
    ");
    let before = dome.snapshot();
    dome.unset_fullscreen(tile);
    assert_eq!(dome.snapshot(), before);
    let float = dome.open_focused(window("f3"));
    let before = dome.snapshot();
    dome.unset_fullscreen(float);
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn set_fullscreen_on_two_windows_shows_only_topmost() {
    let mut dome = TestDome::new(MASTER);
    let first = dome.open_focused(window("w0"));
    let second = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.set_fullscreen(first);
    dome.set_fullscreen(second);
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
}

#[test]
fn toggle_float_on_fullscreen_window_changes_nothing() {
    let mut dome = TestDome::new(MASTER);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    let before = dome.snapshot();
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn open_window_under_fullscreen_keeps_fullscreen_covering_and_focused() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f2' } }"));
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
    dome.open(window("f2").frame([10, 2, 30, 8]));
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
fn focus_window_moves_highlight_between_tiles_and_floats() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f2' } }"));
    let left = dome.open_focused(window("w0"));
    let right = dome.open_focused(window("w1"));
    let float = dome.open_focused(window("f2").frame([10, 2, 30, 8]));
    dome.focus(left);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f2 10,2 30x8 float
      w0 1,1 48x18 highlighted
      w1 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *        +----------------------------+        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |             f2             |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        +----------------------------+        *  |                      w1                      | 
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
    focused f2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f2 10,2 30x8 float highlighted
      w0 1,1 48x18
      w1 51,1 48x18
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |        ******************************        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *             f2             *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        ******************************        |  |                      w1                      | 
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
    dome.focus(right);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f2 10,2 30x8 float
      w0 1,1 48x18
      w1 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |        +----------------------------+        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |             f2             |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        +----------------------------+        |  *                      w1                      * 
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
fn focus_float_raises_it_above_other_floats() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("float = { { title = '/^f/' }, { title = '/^f/' } }"),
    );
    dome.open_focused(window("w0"));
    let first = dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    dome.open_focused(window("f2").frame([20, 4, 30, 8]));
    dome.focus(first);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 10,2 30x8 float highlighted
      f2 20,4 30x8 float
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |        ******************************                                                          | 
     |        *                            *                                                          | 
     |        *                            *---------+                                                | 
     |        *             f1             *         |                                                | 
     |        *                            *         |                                                | 
     |        *                            *         |                                                | 
     |        *                            *         |                                                | 
     |        ******************************         |0                                               | 
     |                  |                            |                                                | 
     |                  +----------------------------+                                                | 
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
fn select_covered_fullscreen_window_preserves_topmost_coverage() {
    let mut dome = TestDome::new(MASTER);
    let first = dome.open_focused(window("w0"));
    let second = dome.open_focused(window("w1"));
    dome.set_fullscreen(first);
    dome.set_fullscreen(second);
    dome.focus(first);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(first));
    assert_eq!(selected.state.workspaces[0].selected_window, Some(first));
    assert_eq!(selected.state.workspaces[0].fullscreen, Some(second));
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
}

#[test]
fn select_tile_under_fullscreen_preserves_coverage_until_fullscreen_closes() {
    let mut dome = TestDome::with_layout(MASTER, &layout("fullscreen = { { title = 'g3' } }"));
    let first = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    let fullscreen = dome.open_focused(window("g3"));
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
      w0 1,1 48x18 highlighted
      w1 51,1 48x8
      w2 51,11 48x8
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w1                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  +----------------------------------------------+ 
     *                      w0                      *                                                   
     *                                              *                                                   
     *                                              *  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w2                      | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
}

#[test]
fn toggle_or_close_topmost_fullscreen_reveals_fullscreen_below() {
    for close in [false, true] {
        let mut dome = TestDome::new(MASTER);
        dome.open_focused(window("w0"));
        let covered = dome.open_focused(window("w1"));
        let topmost = dome.open_focused(window("w2"));
        dome.set_fullscreen(covered);
        dome.set_fullscreen(topmost);
        if close {
            dome.close(topmost);
        } else {
            dome.run_action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            });
        }
        insta::allow_duplicates! {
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
    }
}

#[test]
fn unset_or_close_covered_window_keeps_topmost_focused() {
    for close in [false, true] {
        let mut dome = TestDome::new(MASTER);
        dome.open_focused(window("w0"));
        let covered = dome.open_focused(window("w1"));
        let topmost = dome.open_focused(window("w2"));
        dome.set_fullscreen(covered);
        dome.set_fullscreen(topmost);
        if close {
            dome.close(covered);
        } else {
            dome.unset_fullscreen(covered);
        }
        insta::allow_duplicates! {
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
        }
    }

    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("float = { { title = '/^f/' }, { title = '/^f/' } }"),
    );
    dome.open_focused(window("w0"));
    let covered = dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    dome.open_focused(window("f2").frame([20, 4, 30, 8]));
    dome.close(covered);
    assert_snapshot!(dome.snapshot(), @"
    focused f2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f2 20,4 30x8 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                  ******************************                                                | 
     |                  *                            *                                                | 
     |                  *                            *                                                | 
     |                  *             f2             *                                                | 
     |                  *                            *                                                | 
     |                  *                            *0                                               | 
     |                  *                            *                                                | 
     |                  ******************************                                                | 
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
fn remove_last_fullscreen_without_tiles_focuses_float() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f0' } }"));
    dome.open_focused(window("f0").frame([10, 2, 30, 8]));
    let fullscreen = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f0 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *             f0             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f0' } }"));
    dome.open_focused(window("f0").frame([10, 2, 30, 8]));
    let fullscreen = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.minimize(fullscreen);
    assert_snapshot!(dome.snapshot(), @r#"
    focused f0 on primary
    workspaces: 0 on primary (focused)
    minimized: w1 "w1"
    primary 0,0 100x20 border 1
      f0 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *             f0             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    "#);

    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f0' } }"));
    dome.open_focused(window("f0").frame([10, 2, 30, 8]));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f0 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      f0 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *             f0             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");
}

#[test]
fn close_only_fullscreen_focuses_tile_over_float() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
    dome.open_focused(window("w0"));
    dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    let fullscreen = dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 10,2 30x8 float
      w0 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *        +----------------------------+                                                          * 
     *        |                            |                                                          * 
     *        |                            |                                                          * 
     *        |             f1             |                                                          * 
     *        |                            |                                                          * 
     *        |                            |                                                          * 
     *        |                            |                                                          * 
     *        +----------------------------+         w0                                               * 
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
fn toggle_fullscreen_after_selecting_float_enters_float_fullscreen() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
    dome.open_focused(window("w0"));
    let float = dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.focus(float);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @r#"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen f1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                f1                                                |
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
fn close_app_fullscreen_window_returns_focus_to_float() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f2' } }"));
    dome.open_focused(window("w0"));
    let fullscreen = dome.open_focused(window("w1"));
    dome.open_focused(window("f2").frame([10, 2, 30, 8]));
    dome.set_fullscreen(fullscreen);
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused f2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f2 10,2 30x8 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |        ******************************                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *             f2             *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        ******************************         w0                                               | 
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
fn close_focused_float_focuses_next_float_else_tile() {
    let mut dome = TestDome::with_layout(
        MASTER,
        &layout("float = { { title = '/^f/' }, { title = '/^f/' } }"),
    );
    dome.open_focused(window("w0"));
    let first = dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    let second = dome.open_focused(window("f2").frame([20, 4, 30, 8]));
    dome.close(second);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 10,2 30x8 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |        ******************************                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *             f1             *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        ******************************         w0                                               | 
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
    dome.close(first);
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
fn close_last_tile_focuses_float() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
    let tile = dome.open_focused(window("w0"));
    dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    dome.focus(tile);
    dome.close(tile);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *             f1             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");
}

#[test]
fn minimize_last_tile_leaves_float_focused() {
    for focus_tile in [true, false] {
        let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f1' } }"));
        let tile = dome.open_focused(window("w0"));
        dome.open_focused(window("f1").frame([10, 2, 30, 8]));
        if focus_tile {
            dome.focus(tile);
        }
        dome.minimize(tile);
        insta::allow_duplicates! {
            assert_snapshot!(dome.snapshot(), @r#"
            focused f1 on primary
            workspaces: 0 on primary (focused)
            minimized: w0 "w0"
            primary 0,0 100x20 border 1
              f1 10,2 30x8 float highlighted
                                                                                                                
                                                                                                                
                      ******************************                                                            
                      *                            *                                                            
                      *                            *                                                            
                      *             f1             *                                                            
                      *                            *                                                            
                      *                            *                                                            
                      *                            *                                                            
                      ******************************
            "#);
        }
    }
}

#[test]
fn move_fullscreen_onto_workspace_with_focused_float_clears_float_focus() {
    let mut dome = TestDome::new(MASTER);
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
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted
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
fn unminimize_fullscreen_window_preserves_float_selection() {
    let mut dome = TestDome::with_layout(MASTER, &layout("float = { { title = 'f2' } }"));
    dome.open_focused(window("w0"));
    let fullscreen = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.minimize(fullscreen);
    let floating = dome.open_focused(window("f2").frame([10, 2, 30, 8]));
    dome.unminimize(fullscreen);
    let restored = dome.publish(dome.now());
    assert_eq!(restored.state.selected_window, Some(floating));
    assert_eq!(
        restored.state.windows[&floating].display_mode,
        crate::publication::DisplayMode::Float
    );
    assert_eq!(restored.state.workspaces[0].fullscreen, Some(fullscreen));
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused f2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f2 10,2 30x8 float highlighted
      w0 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |        ******************************                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *             f2             *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        *                            *                                                          | 
     |        ******************************         w0                                               | 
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
    let both_modes = layout(
        "float = { { title = 'f1' }, { title = 'f2' } },
         fullscreen = { { title = 'g3' }, { title = 'g4' } }",
    );
    let mut dome = TestDome::with_layout(MASTER, &both_modes);
    dome.open_focused(window("w0"));
    dome.open_focused(window("f1").frame([10, 2, 30, 8]));
    dome.open_focused(window("f2").frame([20, 6, 30, 8]));
    let g3 = dome.open_focused(window("g3"));
    let g4 = dome.open_focused(window("g4"));
    dome.apply_layout(&both_modes);
    let snapshot = dome.snapshot();
    let (visible, covered, covered_label) = if snapshot.contains("border 1 fullscreen g3") {
        (g3, g4, "g4")
    } else {
        assert!(snapshot.contains("border 1 fullscreen g4"), "{snapshot}");
        (g4, g3, "g3")
    };
    dome.close(visible);
    let snapshot = dome.snapshot();
    assert!(
        snapshot.contains(&format!("border 1 fullscreen {covered_label}")),
        "{snapshot}"
    );
    dome.close(covered);
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("  f1 10,2 30x8 float"), "{snapshot}");
    assert!(snapshot.contains("  f2 20,6 30x8 float"), "{snapshot}");
    let tile = snapshot
        .lines()
        .find(|line| line.starts_with("  w0 "))
        .expect("retained tile");
    assert!(tile.starts_with("  w0 1,1 98x18"), "{snapshot}");
    assert!(!tile.contains(" float"), "{snapshot}");
}
