use crate::action::{
    Action, FocusTarget, MasterTarget, MonitorTarget, MoveTarget, TabDirection, ToggleTarget,
};
use insta::assert_snapshot;

use crate::Logical;
use crate::core::{FractionalLength, LimitObservation, LimitUpdate};
use crate::tests::fixtures::{TestDome, monitor, window};

const SCROLLING: &str = "return { layout = 'scrolling' }";
const SCROLLING_20_PERCENT: &str =
    "return { layout = 'scrolling', scrolling = { column_width = '20%' } }";
const SCROLLING_40_PERCENT: &str =
    "return { layout = 'scrolling', scrolling = { column_width = '40%' } }";
const FLOAT_FRAME: [i32; 4] = [10, 2, 30, 8];
const OVERLAPPING_FLOAT_FRAME: [i32; 4] = [20, 6, 30, 8];

fn display_modes_layout() -> String {
    workspace_0_layout(
        "float = { { title = 'f' }, { title = 'f1' }, { title = 'f2' } },
         fullscreen = { { title = 'fs' }, { title = 'fs1' }, { title = 'fs2' } }",
    )
}

fn workspace_0_layout(body: &str) -> String {
    format!("return {{ primary = {{ ['0'] = {{ layout = 'scrolling', {body} }} }} }}")
}

fn limit(value: Option<f64>) -> LimitUpdate<Logical> {
    value.map_or(LimitUpdate::Cleared, |value| {
        LimitUpdate::Set(FractionalLength::new(value))
    })
}

fn minimum_width(width: Option<f64>) -> LimitObservation<Logical> {
    LimitObservation {
        min_width: limit(width),
        ..LimitObservation::default()
    }
}

fn maximum_width(width: Option<f64>) -> LimitObservation<Logical> {
    LimitObservation {
        max_width: limit(width),
        ..LimitObservation::default()
    }
}

fn minimum_height(height: Option<f64>) -> LimitObservation<Logical> {
    LimitObservation {
        min_height: limit(height),
        ..LimitObservation::default()
    }
}

fn maximum_height(height: Option<f64>) -> LimitObservation<Logical> {
    LimitObservation {
        max_height: limit(height),
        ..LimitObservation::default()
    }
}

#[test]
fn open_on_scrolling_workspace_adds_column_right_of_focus() {
    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.open_focused(window("w1"));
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w3 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w0                      |  *                      w3                      * 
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
fn open_or_close_in_row_narrower_than_work_area_keeps_row_centered() {
    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 31,1 18x18
      w1 51,1 18x18 highlighted spawn=right
                                                                                                        
                                   +----------------+  ******************                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |       w0       |  *       w1       *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  ******************
    ");
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 21,1 18x18
      w1 41,1 18x18
      w2 61,1 18x18 highlighted spawn=right
                                                                                                        
                         +----------------+  +----------------+  ******************                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |       w0       |  |       w1       |  *       w2       *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         |                |  |                |  *                *                     
                         +----------------+  +----------------+  ******************
    ");
    dome.close(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 31,1 18x18
      w2 51,1 18x18 highlighted spawn=right
                                                                                                        
                                   +----------------+  ******************                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |       w0       |  *       w2       *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  ******************
    ");
}

#[test]
fn open_past_work_area_edge_scrolls_focused_column_into_view() {
    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 48x18
      w2 51,1 48x18 highlighted spawn=right
                                                                                                        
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

    let mut dome = TestDome::new(SCROLLING_40_PERCENT);
    for title in ["w0", "w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 -19,1 38x18 off-screen
      w2 21,1 38x18
      w3 61,1 38x18 highlighted spawn=right
                                                                                                        
    ------------------+  +------------------------------------+  ************************************** 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
             w1       |  |                 w2                 |  *                 w3                 * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
    ------------------+  +------------------------------------+  **************************************
    ");
}

#[test]
fn toggle_spawn_switches_next_window_between_stack_and_column() {
    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x18 highlighted spawn=bottom
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x8
      w1 26,11 48x8 highlighted spawn=bottom
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                                              |                          
                              |                      w0                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                      w1                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.open_focused(window("w2"));
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x5
      w1 26,8 48x4
      w2 26,14 48x5 highlighted spawn=bottom
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                      w0                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                      w1                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                      w2                      *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x5
      w1 1,8 48x4
      w2 1,14 48x5
      w3 51,1 48x18 highlighted spawn=right
                                                                                                        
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
    dome.focus(w0);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x5 highlighted spawn=bottom
      w1 1,8 48x4
      w2 1,14 48x5
      w3 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                      w0                      *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  |                                              | 
                                                       |                                              | 
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                      w1                      |  |                      w3                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                                              | 
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                                              | 
     |                      w2                      |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
}

#[test]
fn open_or_move_in_follows_spawn_direction_unless_column_matcher_is_free() {
    let layout = workspace_0_layout(
        "columns = { { title = 'a' }, { title = 'b' } }, float = { { title = 'f' } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let a = dome.open_focused(window("a"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x18
      b 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                       a                      |  *                       b                      * 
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
    dome.focus(a);
    dome.open_focused(window("a").label("second-a"));
    assert_snapshot!(dome.snapshot(), @"
    focused second-a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x8
      b 51,1 48x18
      second-a 1,11 48x8 highlighted spawn=bottom
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                       a                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                       b                      | 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                   second-a                   *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x8
      b 51,1 48x18
      f 10,2 30x8 float highlighted
      second-a 1,11 48x8
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |        ******************************        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *              f             *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     +--------*                            *--------+  |                                              | 
              ******************************           |                       b                      | 
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                   second-a                   |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.open_focused(window("u"));
    assert_snapshot!(dome.snapshot(), @"
    focused u on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x5
      b 51,1 48x18
      f 10,2 30x8 float
      second-a 1,8 48x4
      u 1,14 48x5 highlighted spawn=bottom
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |        +----------------------------+        |  |                                              | 
     |        |                            |        |  |                                              | 
     |        |                            |        |  |                                              | 
     +--------|              f             |--------+  |                                              | 
              |                            |           |                                              | 
              |                            |           |                                              | 
     +--------|                            |--------+  |                                              | 
     |        +----------------------------+        |  |                       b                      | 
     |                                              |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                                              | 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                       u                      *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("m"));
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
    focused m on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x3
      b 51,1 48x18
      f 10,2 30x8 float
      m 1,16 48x3 highlighted spawn=bottom
      second-a 1,6 48x3
      u 1,11 48x3
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |        +----------------------------+        |  |                                              | 
     +--------|                            |--------+  |                                              | 
              |                            |           |                                              | 
              |              f             |           |                                              | 
     +--------|                            |--------+  |                                              | 
     |        |                            |        |  |                                              | 
     +--------|                            |--------+  |                                              | 
              +----------------------------+           |                       b                      | 
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                       u                      |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                                              | 
                                                       |                                              | 
     ************************************************  |                                              | 
     *                       m                      *  |                                              | 
     ************************************************  +----------------------------------------------+
    ");
}

#[test]
fn open_into_stack_shares_column_height_in_matcher_order() {
    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' }, { title = 'c' } } } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      b 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       b                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x8 highlighted spawn=right
      b 26,11 48x8
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                       a                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                                              |                          
                              |                       b                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    dome.open_focused(window("c"));
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x5
      b 26,8 48x4
      c 26,14 48x5 highlighted spawn=right
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                       b                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                       c                      *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn set_constraint_with_minimum_height_in_stack_keeps_minimum_and_scrolls_to_focus() {
    let layout =
        workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }");
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.set_constraint(a, minimum_height(Some(12.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x12
      b 26,15 48x4 highlighted spawn=right
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                       b                      *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.set_constraint(b, minimum_height(Some(12.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,-7 48x12 off-screen
      b 26,7 48x12 highlighted spawn=right
                              |                                              |                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       b                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.focus(a);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x12 highlighted spawn=right
      b 26,15 48x12 off-screen
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       a                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       b                      |                          
                              |                                              |                          
                              |                                              |
    ");
}

#[test]
fn set_constraint_with_maximum_height_centers_stack_in_column() {
    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, maximum_height(Some(10.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,5 48x10 highlighted spawn=right
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");

    let layout =
        workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }");
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.set_constraint(a, maximum_height(Some(5.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,3 48x5
      b 26,10 48x8 highlighted spawn=right
                                                                                                        
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                       b                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn set_constraint_with_minimum_width_widens_column_to_largest_minimum() {
    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(60.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 20,1 60x18 highlighted spawn=right
                                                                                                        
                        ************************************************************                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                            w0                            *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        ************************************************************
    ");
    dome.set_constraint(w0, minimum_width(Some(150.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 150x18 highlighted spawn=right off-screen
                                                                                                        
     ***************************************************************************************************
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                w0                                                
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     *                                                                                                  
     ***************************************************************************************************
    ");

    let layout =
        workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }");
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.set_constraint(b, minimum_width(Some(60.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 20,1 60x8
      b 20,11 60x8 highlighted spawn=right
                                                                                                        
                        +----------------------------------------------------------+                    
                        |                                                          |                    
                        |                                                          |                    
                        |                             a                            |                    
                        |                                                          |                    
                        |                                                          |                    
                        |                                                          |                    
                        +----------------------------------------------------------+                    
                                                                                                        
                                                                                                        
                        ************************************************************                    
                        *                                                          *                    
                        *                                                          *                    
                        *                             b                            *                    
                        *                                                          *                    
                        *                                                          *                    
                        *                                                          *                    
                        ************************************************************
    ");
}

#[test]
fn set_constraint_with_maximum_width_narrows_column_unless_minimum_is_larger() {
    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.set_constraint(w0, maximum_width(Some(20.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 15,1 20x18
      w1 37,1 48x18 highlighted spawn=right
                                                                                                        
                   +------------------+  ************************************************               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |        w0        |  *                      w1                      *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   |                  |  *                                              *               
                   +------------------+  ************************************************
    ");

    let layout =
        workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }");
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.set_constraint(a, maximum_width(Some(20.0)));
    dome.set_constraint(b, maximum_width(Some(30.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 40,1 20x8
      b 40,11 20x8 highlighted spawn=right
                                                                                                        
                                            +------------------+                                        
                                            |                  |                                        
                                            |                  |                                        
                                            |         a        |                                        
                                            |                  |                                        
                                            |                  |                                        
                                            |                  |                                        
                                            +------------------+                                        
                                                                                                        
                                                                                                        
                                            ********************                                        
                                            *                  *                                        
                                            *                  *                                        
                                            *         b        *                                        
                                            *                  *                                        
                                            *                  *                                        
                                            *                  *                                        
                                            ********************
    ");
    dome.set_constraint(a, maximum_width(None));
    dome.set_constraint(a, minimum_width(Some(40.0)));
    dome.set_constraint(b, maximum_width(Some(20.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 30,1 40x8
      b 40,11 20x8 highlighted spawn=right
                                                                                                        
                                  +--------------------------------------+                              
                                  |                                      |                              
                                  |                                      |                              
                                  |                   a                  |                              
                                  |                                      |                              
                                  |                                      |                              
                                  |                                      |                              
                                  +--------------------------------------+                              
                                                                                                        
                                                                                                        
                                            ********************                                        
                                            *                  *                                        
                                            *                  *                                        
                                            *         b        *                                        
                                            *                  *                                        
                                            *                  *                                        
                                            *                  *                                        
                                            ********************
    ");
}

#[test]
fn set_constraint_with_minimum_height_past_work_area_extends_window_below_screen() {
    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_height(Some(30.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x30 highlighted spawn=right off-screen
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *
    ");
}

#[test]
fn update_monitor_with_narrower_work_area_rescales_percentage_columns() {
    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.update_monitor(
        crate::MonitorHandle::new(0),
        monitor("primary", [0, 0, 60, 20]),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 60x20 border 1
      w0 1,1 28x18
      w1 31,1 28x18 highlighted spawn=right
                                                                
     +--------------------------+  **************************** 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |            w0            |  *            w1            * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     +--------------------------+  ****************************
    ");
}

#[test]
fn focus_left_or_right_moves_to_neighbor_column_and_stops_at_row_edge() {
    let mut dome = TestDome::new(SCROLLING);
    for title in ["w0", "w1", "w2"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 48x18 highlighted spawn=right
      w2 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      w1                      *  |                      w2                      | 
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
        target: FocusTarget::Left,
    });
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 48x18
      w2 51,1 48x18 highlighted spawn=right
                                                                                                        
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

    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' } } }, { title = 'c' } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    let c = dome.open_focused(window("c"));
    dome.focus(b);
    dome.focus(c);
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x8
      b 1,11 48x8 highlighted spawn=right
      c 51,1 48x18
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                       a                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  |                                              | 
                                                       |                       c                      | 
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
fn focus_up_or_down_moves_within_stack_and_scrolls_window_into_view() {
    let mut dome = TestDome::new(SCROLLING);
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
    for command in [
        Action::Focus {
            target: FocusTarget::Up,
        },
        Action::Focus {
            target: FocusTarget::Down,
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
    }

    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' }, { title = 'c' } } } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    for title in ["a", "b", "c"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x5
      b 26,8 48x4 highlighted spawn=right
      c 26,14 48x5
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                       b                      *                          
                              *                                              *                          
                              ************************************************                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       c                      |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x5 highlighted spawn=right
      b 26,8 48x4
      c 26,14 48x5
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                       a                      *                          
                              *                                              *                          
                              ************************************************                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                       b                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       c                      |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x5
      b 26,8 48x4
      c 26,14 48x5 highlighted spawn=right
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                       b                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                       c                      *                          
                              *                                              *                          
                              ************************************************
    ");

    let layout =
        workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }");
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.set_constraint(a, minimum_height(Some(12.0)));
    dome.set_constraint(b, minimum_height(Some(12.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x12 highlighted spawn=right
      b 26,15 48x12 off-screen
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       a                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       b                      |                          
                              |                                              |                          
                              |                                              |
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,-7 48x12 off-screen
      b 26,7 48x12 highlighted spawn=right
                              |                                              |                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       b                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn move_left_or_right_swaps_columns_or_takes_stacked_window_out() {
    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 51,1 48x18
      w1 1,1 48x18 highlighted spawn=right
                                                                                                        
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
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    assert_eq!(dome.snapshot(), before);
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

    let layout =
        workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }");
    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 31,1 18x18
      b 51,1 18x18 highlighted spawn=right
                                                                                                        
                                   +----------------+  ******************                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |        a       |  *        b       *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  ******************
    ");

    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 51,1 18x18
      b 31,1 18x18 highlighted spawn=right
                                                                                                        
                                   ******************  +----------------+                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *        b       *  |        a       |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   ******************  +----------------+
    ");
}

#[test]
fn move_up_or_down_reorders_stack_and_stops_at_column_edge() {
    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' }, { title = 'c' } } } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    for title in ["a", "b", "c"] {
        dome.open_focused(window(title));
    }
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x5
      b 26,14 48x5
      c 26,8 48x4 highlighted spawn=right
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                       c                      *                          
                              *                                              *                          
                              ************************************************                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       b                      |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,8 48x4
      b 26,14 48x5
      c 26,1 48x5 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                       c                      *                          
                              *                                              *                          
                              ************************************************                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       b                      |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Up,
    });
    assert_eq!(dome.snapshot(), before);
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x5
      b 26,8 48x4
      c 26,14 48x5 highlighted spawn=right
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              +----------------------------------------------+                          
                              |                       b                      |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                       c                      *                          
                              *                                              *                          
                              ************************************************
    ");

    let mut dome = TestDome::new(SCROLLING);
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
    for command in [
        Action::Move {
            target: MoveTarget::Up,
        },
        Action::Move {
            target: MoveTarget::Down,
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
    }
}

#[test]
fn focus_toward_hidden_part_reveals_it_before_moving_focus() {
    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_height(Some(30.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,-11 48x30 highlighted spawn=right off-screen
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_eq!(dome.snapshot(), before);
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x30 highlighted spawn=right off-screen
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *
    ");

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_height(Some(50.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,-19 48x50 highlighted spawn=right off-screen
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,-31 48x50 highlighted spawn=right off-screen
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    assert_eq!(dome.snapshot(), before);
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,-11 48x50 highlighted spawn=right off-screen
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Up,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x50 highlighted spawn=right off-screen
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *
    ");

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(150.0)));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -101,1 150x18 highlighted spawn=right off-screen
      w1 51,1 48x18
                                                                                                        
    *************************************************  +----------------------------------------------+ 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                            w0                      *  |                      w1                      | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
    *************************************************  +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -1,1 150x18 highlighted spawn=right off-screen
                                                                                                        
    ****************************************************************************************************
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                     w0                                                 
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
    ****************************************************************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -51,1 150x18 highlighted spawn=right off-screen
                                                                                                        
    *************************************************************************************************** 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                     w0                                               * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
    ***************************************************************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -101,1 150x18 off-screen
      w1 51,1 48x18 highlighted spawn=right
                                                                                                        
    ------------------------------------------------+  ************************************************ 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                            w0                      |  *                      w1                      * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
                                                    |  *                                              * 
    ------------------------------------------------+  ************************************************
    ");
}

#[test]
fn focus_on_column_out_of_view_scrolls_least_distance_to_show_it() {
    let mut dome = TestDome::new(SCROLLING_40_PERCENT);
    let w0 = dome.open_focused(window("w0"));
    for title in ["w1", "w2", "w3"] {
        dome.open_focused(window(title));
    }
    dome.focus(w0);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 38x18 highlighted spawn=right
      w1 41,1 38x18
      w2 81,1 38x18 off-screen
                                                                                                        
     **************************************  +------------------------------------+  +------------------
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                 w0                 *  |                 w1                 |  |        w2        
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     *                                    *  |                                    |  |                  
     **************************************  +------------------------------------+  +------------------
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -19,1 38x18 off-screen
      w1 21,1 38x18
      w2 61,1 38x18 highlighted spawn=right
                                                                                                        
    ------------------+  +------------------------------------+  ************************************** 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
             w0       |  |                 w1                 |  *                 w2                 * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
                      |  |                                    |  *                                    * 
    ------------------+  +------------------------------------+  **************************************
    ");

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(150.0)));
    let w1 = dome.open_focused(window("w1"));
    dome.set_constraint(w1, minimum_width(Some(98.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 1,1 98x18 highlighted spawn=right
                                                                                                        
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
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -51,1 150x18 highlighted spawn=right off-screen
                                                                                                        
    *************************************************************************************************** 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                     w0                                               * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
    ***************************************************************************************************
    ");

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(150.0)));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -101,1 150x18 highlighted spawn=right off-screen
      w1 51,1 48x18
                                                                                                        
    *************************************************  +----------------------------------------------+ 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                            w0                      *  |                      w1                      | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
                                                    *  |                                              | 
    *************************************************  +----------------------------------------------+
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -51,1 150x18 highlighted spawn=right off-screen
                                                                                                        
    *************************************************************************************************** 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                     w0                                               * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
                                                                                                      * 
    ***************************************************************************************************
    ");
    dome.set_constraint(w1, LimitObservation::default());
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn close_or_narrow_column_clamps_scroll_offsets() {
    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
    dome.close(w2);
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

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(150.0)));
    dome.open_focused(window("w1"));
    dome.set_constraint(w0, minimum_width(None));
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

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(150.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    dome.close(w0);
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w1 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w1                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_height(Some(30.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    dome.set_constraint(w0, minimum_height(None));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.set_constraint(w0, minimum_height(Some(30.0)));
    dome.set_constraint(w1, minimum_height(Some(30.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x30 highlighted spawn=right off-screen
      w1 51,-11 48x30 off-screen
                                                       |                                              | 
     ************************************************  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                      w1                      | 
     *                      w0                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  +----------------------------------------------+ 
     *                                              *
    ");
}

#[test]
fn close_focused_window_focuses_window_taking_its_place() {
    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w0);
    dome.focus(w1);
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

    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' }, { title = 'c' } } } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    let c = dome.open_focused(window("c"));
    dome.focus(a);
    dome.focus(b);
    dome.close(b);
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x8
      c 26,11 48x8 highlighted spawn=right
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                                              |                          
                              |                       a                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                       c                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.close(c);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       a                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn focus_parent_highlights_visible_column_children_without_clipped_child() {
    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' }, { title = 'c' } } } }",
    );
    let mut dome = TestDome::with_layout(
        "return { layout = 'scrolling', minimum_height = 10, scrolling = { column_width = 120 } }",
        &layout,
    );
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    dome.focus(a);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    let selected = dome.snapshot();
    assert!(selected.starts_with("focused none on primary\n"));
    let placements: Vec<_> = selected
        .lines()
        .filter(|line| line.starts_with("  "))
        .collect();
    assert_eq!(placements.len(), 3, "{selected}");
    assert!(placements[0].starts_with("  a ") && placements[0].ends_with("highlighted off-screen"));
    assert!(placements[1].starts_with("  b ") && placements[1].ends_with("highlighted off-screen"));
    assert!(
        placements[2].starts_with("  container ")
            && placements[2].ends_with("highlighted spawn=bottom")
    );
    assert!(!placements.iter().any(|line| line.starts_with("  c ")));
}

#[test]
fn focus_parent_selects_column_and_blocks_window_verbs() {
    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' } } }, { title = 'c' } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    dome.focus(b);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    let selected = dome.snapshot();
    assert_snapshot!(selected, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x8 highlighted
      b 1,11 48x8 highlighted
      c 51,1 48x18
      container 0,0 50x20 highlighted spawn=bottom
    **************************************************                                                  
    ************************************************** +----------------------------------------------+ 
    **                                              ** |                                              | 
    **                                              ** |                                              | 
    **                       a                      ** |                                              | 
    **                                              ** |                                              | 
    **                                              ** |                                              | 
    **                                              ** |                                              | 
    ************************************************** |                                              | 
    *                                                * |                       c                      | 
    *                                                * |                                              | 
    ************************************************** |                                              | 
    **                                              ** |                                              | 
    **                                              ** |                                              | 
    **                       b                      ** |                                              | 
    **                                              ** |                                              | 
    **                                              ** |                                              | 
    **                                              ** |                                              | 
    ************************************************** +----------------------------------------------+ 
    **************************************************
    ");
    for command in [
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Focus {
            target: FocusTarget::Up,
        },
        Action::Focus {
            target: FocusTarget::Down,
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
            target: ToggleTarget::Float,
        },
        Action::Toggle {
            target: ToggleTarget::Fullscreen,
        },
        Action::Close,
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), selected, "{command:?}");
    }
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(a);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 48x8 highlighted spawn=right
      b 1,11 48x8
      c 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       a                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  |                                              | 
                                                       |                       c                      | 
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                       b                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
    dome.run_action(Action::Close);
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    effects: close a
    primary 0,0 100x20 border 1
      a 1,1 48x8 highlighted spawn=right
      b 1,11 48x8
      c 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                       a                      *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     ************************************************  |                                              | 
                                                       |                       c                      | 
                                                       |                                              | 
     +----------------------------------------------+  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                       b                      |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     +----------------------------------------------+  +----------------------------------------------+
    ");
}

#[test]
fn move_focus_or_resize_on_selected_column_acts_on_whole_column() {
    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' } } }, { title = 'c' } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    dome.focus(b);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    let at_right = dome.snapshot();
    assert_snapshot!(at_right, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 51,1 18x8 highlighted
      b 51,11 18x8 highlighted
      c 31,1 18x18
      container 50,0 20x20 highlighted spawn=bottom
                                                      ********************                              
                                   +----------------+ ********************                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **        a       **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | ********************                              
                                   |        c       | *                  *                              
                                   |                | *                  *                              
                                   |                | ********************                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **        b       **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   +----------------+ ********************                              
                                                      ********************
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    assert_eq!(dome.snapshot(), at_right);
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    let at_left = dome.snapshot();
    assert_snapshot!(at_left, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 31,1 18x8 highlighted
      b 31,11 18x8 highlighted
      c 51,1 18x18
      container 30,0 20x20 highlighted spawn=bottom
                                  ********************                                                  
                                  ******************** +----------------+                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **        a       ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  ******************** |                |                               
                                  *                  * |        c       |                               
                                  *                  * |                |                               
                                  ******************** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **        b       ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  ******************** +----------------+                               
                                  ********************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_eq!(dome.snapshot(), at_left);
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 29,1 23x8 highlighted
      b 29,11 23x8 highlighted
      c 54,1 18x18
      container 28,0 25x20 highlighted spawn=bottom
                                *************************                                               
                                ************************* +----------------+                            
                                **                     ** |                |                            
                                **                     ** |                |                            
                                **           a         ** |                |                            
                                **                     ** |                |                            
                                **                     ** |                |                            
                                **                     ** |                |                            
                                ************************* |                |                            
                                *                       * |        c       |                            
                                *                       * |                |                            
                                ************************* |                |                            
                                **                     ** |                |                            
                                **                     ** |                |                            
                                **           b         ** |                |                            
                                **                     ** |                |                            
                                **                     ** |                |                            
                                **                     ** |                |                            
                                ************************* +----------------+                            
                                *************************
    ");
    dome.run_action(Action::Shrink);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 31,1 18x8 highlighted
      b 31,11 18x8 highlighted
      c 51,1 18x18
      container 30,0 20x20 highlighted spawn=bottom
                                  ********************                                                  
                                  ******************** +----------------+                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **        a       ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  ******************** |                |                               
                                  *                  * |        c       |                               
                                  *                  * |                |                               
                                  ******************** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **        b       ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  **                ** |                |                               
                                  ******************** +----------------+                               
                                  ********************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 31,1 18x8
      b 31,11 18x8
      c 51,1 18x18 highlighted spawn=right
                                                                                                        
                                   +----------------+  ******************                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |        a       |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  *                *                               
                                                       *        c       *                               
                                                       *                *                               
                                   +----------------+  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |        b       |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  ******************
    ");

    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    dome.focus(b);
    dome.set_constraint(a, minimum_width(Some(150.0)));
    dome.set_constraint(b, maximum_width(Some(20.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    let revealed = dome.snapshot();
    assert_snapshot!(revealed, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 150x8 highlighted off-screen
      b 66,11 20x8 highlighted
      container 0,0 152x20 highlighted spawn=bottom
    ****************************************************************************************************
    ****************************************************************************************************
    **                                                                                                  
    **                                                                                                  
    **                                                 a                                                
    **                                                                                                  
    **                                                                                                  
    **                                                                                                  
    ****************************************************************************************************
    *                                                                                                   
    *                                                                                                   
    *                                                                 ********************              
    *                                                                 *                  *              
    *                                                                 *                  *              
    *                                                                 *         b        *              
    *                                                                 *                  *              
    *                                                                 *                  *              
    *                                                                 *                  *              
    *                                                                 ********************              
    ****************************************************************************************************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    assert_eq!(dome.snapshot(), revealed);
}

#[test]
fn open_while_column_is_selected_joins_bottom_of_column() {
    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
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
      w0 41,1 18x5
      w1 41,8 18x4
      w2 41,14 18x5 highlighted spawn=bottom
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |       w0       |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             +----------------+                                         
                                             |       w1       |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *       w2       *                                         
                                             *                *                                         
                                             ******************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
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
      w0 41,1 18x5
      w1 41,8 18x4
      w2 41,14 18x5 highlighted spawn=right
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |       w0       |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             +----------------+                                         
                                             |       w1       |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *       w2       *                                         
                                             *                *                                         
                                             ******************
    ");

    let layout = workspace_0_layout("columns = { { title = 'a' }, { title = 'b' } }");
    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("b"));
    dome.open_focused(window("u"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 21,1 18x18 highlighted spawn=right
      b 41,1 18x18
      u 61,1 18x18
                                                                                                        
                         ******************  +----------------+  +----------------+                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *        a       *  |        b       |  |        u       |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         *                *  |                |  |                |                     
                         ******************  +----------------+  +----------------+
    ");

    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' } } }, { title = 'c' } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    let c = dome.open_focused(window("c"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.focus(a);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(c);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x5
      b 41,8 18x4
      c 41,14 18x5 highlighted spawn=right
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |        a       |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             +----------------+                                         
                                             |        b       |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *        c       *                                         
                                             *                *                                         
                                             ******************
    ");
}

#[test]
fn focus_float_or_close_window_keeps_column_selection_until_column_empties() {
    let layout = workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' } } }, { title = 'c' } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    let c = dome.open_focused(window("c"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.focus(b);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(c);
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x8
      b 41,11 18x8
      c 50,0 20x20 float highlighted
                                                      ********************                              
                                             +--------*                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             +--------*                  *                              
                                                      *         c        *                              
                                                      *                  *                              
                                             +--------*                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             |        *                  *                              
                                             +--------*                  *                              
                                                      ********************
    ");
    dome.close(c);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x8 highlighted
      b 41,11 18x8 highlighted
      container 40,0 20x20 highlighted spawn=bottom
                                            ********************                                        
                                            ********************                                        
                                            **                **                                        
                                            **                **                                        
                                            **        a       **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            ********************                                        
                                            *                  *                                        
                                            *                  *                                        
                                            ********************                                        
                                            **                **                                        
                                            **                **                                        
                                            **        b       **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            ********************                                        
                                            ********************
    ");
    dome.close(b);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x18 highlighted
      container 40,0 20x20 highlighted spawn=bottom
                                            ********************                                        
                                            ********************                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **        a       **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            **                **                                        
                                            ********************                                        
                                            ********************
    ");

    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    let c = dome.open_focused(window("c"));
    dome.focus(c);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });
    dome.close(c);
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x8
      b 41,11 18x8 highlighted spawn=right
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |                |                                         
                                             |        a       |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *        b       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************
    ");
}

#[test]
fn move_tree_container_to_scrolling_workspace_flattens_into_new_column_beside_target_focus() {
    let mut dome = TestDome::with_layout(
        "return { scrolling = { column_width = '20%' } }",
        "return { primary = { ['1'] = { layout = 'scrolling' } } }",
    );
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let w4 = dome.open_focused(window("w4"));
    dome.open_focused(window("w5"));
    dome.focus(w4);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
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
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 1 on primary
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
      w1 41,1 18x5 highlighted
      w2 41,8 18x4 highlighted
      w3 41,14 18x5 highlighted
      w4 21,1 18x18
      w5 61,1 18x18
      container 40,0 20x20 highlighted spawn=bottom
                                            ********************                                        
                         +----------------+ ******************** +----------------+                     
                         |                | **                ** |                |                     
                         |                | **       w1       ** |                |                     
                         |                | **                ** |                |                     
                         |                | ******************** |                |                     
                         |                | *                  * |                |                     
                         |                | *                  * |                |                     
                         |                | ******************** |                |                     
                         |       w4       | **       w2       ** |       w5       |                     
                         |                | **                ** |                |                     
                         |                | ******************** |                |                     
                         |                | *                  * |                |                     
                         |                | *                  * |                |                     
                         |                | ******************** |                |                     
                         |                | **                ** |                |                     
                         |                | **       w3       ** |                |                     
                         |                | **                ** |                |                     
                         +----------------+ ******************** +----------------+                     
                                            ********************
    ");
}

#[test]
fn move_workspace_with_column_selected_takes_column_whole() {
    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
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
    dome.run_action(Action::Grow);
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
    focused w3 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      w3 41,1 18x18 highlighted spawn=right
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *       w3       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************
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
      w0 31,1 18x18
      w1 51,1 18x8 highlighted
      w2 51,11 18x8 highlighted
      container 50,0 20x20 highlighted spawn=bottom
                                                      ********************                              
                                   +----------------+ ********************                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **       w1       **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | ********************                              
                                   |       w0       | *                  *                              
                                   |                | *                  *                              
                                   |                | ********************                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **       w2       **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   |                | **                **                              
                                   +----------------+ ********************                              
                                                      ********************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.focus(w0);
    dome.focus(w1);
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
    focused w2 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      w0 31,1 18x18
      w2 51,1 18x18 highlighted spawn=right
                                                                                                        
                                   +----------------+  ******************                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |       w0       |  *       w2       *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  ******************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let w0 = dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.focus(w0);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("a"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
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
      a 41,1 18x8 highlighted
      b 41,11 18x8 highlighted
      w0 21,1 18x18
      w1 61,1 18x18
      container 40,0 20x20 highlighted spawn=bottom
                                            ********************                                        
                         +----------------+ ******************** +----------------+                     
                         |                | **                ** |                |                     
                         |                | **                ** |                |                     
                         |                | **        a       ** |                |                     
                         |                | **                ** |                |                     
                         |                | **                ** |                |                     
                         |                | **                ** |                |                     
                         |                | ******************** |                |                     
                         |       w0       | *                  * |       w1       |                     
                         |                | *                  * |                |                     
                         |                | ******************** |                |                     
                         |                | **                ** |                |                     
                         |                | **                ** |                |                     
                         |                | **        b       ** |                |                     
                         |                | **                ** |                |                     
                         |                | **                ** |                |                     
                         |                | **                ** |                |                     
                         +----------------+ ******************** +----------------+                     
                                            ********************
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Left,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Right,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x8 highlighted spawn=right
      b 41,11 18x8
      w0 21,1 18x18
      w1 61,1 18x18
                                                                                                        
                         +----------------+  ******************  +----------------+                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *        a       *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  ******************  |                |                     
                         |       w0       |                      |       w1       |                     
                         |                |                      |                |                     
                         |                |  +----------------+  |                |                     
                         |                |  |                |  |                |                     
                         |                |  |                |  |                |                     
                         |                |  |        b       |  |                |                     
                         |                |  |                |  |                |                     
                         |                |  |                |  |                |                     
                         |                |  |                |  |                |                     
                         +----------------+  +----------------+  +----------------+
    ");

    let mut dome = TestDome::with_layout(
        "return { scrolling = { column_width = '20%' } }",
        "return { primary = { ['1'] = { layout = 'scrolling' } } }",
    );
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
      w0 41,1 18x5 highlighted
      w1 41,8 18x4 highlighted
      w2 41,14 18x5 highlighted
      container 40,0 20x20 highlighted spawn=bottom
                                            ********************                                        
                                            ********************                                        
                                            **                **                                        
                                            **       w0       **                                        
                                            **                **                                        
                                            ********************                                        
                                            *                  *                                        
                                            *                  *                                        
                                            ********************                                        
                                            **       w1       **                                        
                                            **                **                                        
                                            ********************                                        
                                            *                  *                                        
                                            *                  *                                        
                                            ********************                                        
                                            **                **                                        
                                            **       w2       **                                        
                                            **                **                                        
                                            ********************                                        
                                            ********************
    ");
}

#[test]
fn grow_or_shrink_resizes_focused_column_by_five_percent_within_bounds() {
    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 18x18
      w1 46,1 28x18 highlighted spawn=right
                                                                                                        
                              +----------------+  ****************************                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |       w0       |  *            w1            *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              +----------------+  ****************************
    ");
    for _ in 0..4 {
        dome.run_action(Action::Shrink);
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 36,1 18x18
      w1 56,1 8x18 highlighted spawn=right
                                                                                                        
                                        +----------------+  ********                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |       w0       |  *  w1  *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        +----------------+  ********
    ");

    let mut dome =
        TestDome::new("return { layout = 'scrolling', scrolling = { column_width = '90%' } }");
    dome.open_focused(window("w0"));
    for _ in 0..3 {
        dome.run_action(Action::Grow);
    }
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

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, maximum_width(Some(38.0)));
    for _ in 0..5 {
        dome.run_action(Action::Grow);
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 31,1 38x18 highlighted spawn=right
                                                                                                        
                                   **************************************                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                 w0                 *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   **************************************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(13.0)));
    for _ in 0..3 {
        dome.run_action(Action::Shrink);
    }
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 44,1 13x18 highlighted spawn=right
                                                                                                        
                                                *************                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *     w0    *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *           *                                           
                                                *************
    ");

    let mut dome = TestDome::new(
        "return { layout = 'scrolling', minimum_width = 0, scrolling = { column_width = '20%' } }",
    );
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    for _ in 0..5 {
        dome.run_action(Action::Shrink);
    }
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 41,1 18x18
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |       w0       |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             +----------------+
    ");
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 36,1 18x18
      w1 56,1 8x18 highlighted spawn=right
                                                                                                        
                                        +----------------+  ********                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |       w0       |  *  w1  *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        |                |  *      *                                    
                                        +----------------+  ********
    ");

    let mut dome =
        TestDome::new("return { layout = 'scrolling', scrolling = { column_width = '80%' } }");
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, maximum_width(Some(43.0)));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 29,1 43x18 highlighted spawn=right
                                                                                                        
                                 *******************************************                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                    w0                   *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *                                         *                            
                                 *******************************************
    ");
    dome.run_action(Action::Shrink);
    dome.run_action(Action::Shrink);
    dome.set_constraint(w0, maximum_width(None));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 34,1 33x18 highlighted spawn=right
                                                                                                        
                                      *********************************                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *               w0              *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *                               *                                 
                                      *********************************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_width(Some(148.0)));
    dome.run_action(Action::Grow);
    dome.set_constraint(w0, minimum_width(None));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 41,1 18x18 highlighted spawn=right
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *       w0       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.open_focused(window("w0"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("w1"));
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 36,1 28x8
      w1 36,11 28x8 highlighted spawn=bottom
                                                                                                        
                                        +--------------------------+                                    
                                        |                          |                                    
                                        |                          |                                    
                                        |            w0            |                                    
                                        |                          |                                    
                                        |                          |                                    
                                        |                          |                                    
                                        +--------------------------+                                    
                                                                                                        
                                                                                                        
                                        ****************************                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *            w1            *                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *                          *                                    
                                        ****************************
    ");

    let mut dome = TestDome::new(SCROLLING_40_PERCENT);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 -29,1 38x18 off-screen
      w1 11,1 38x18
      w2 51,1 48x18 highlighted spawn=right
                                                                                                        
    --------+  +------------------------------------+  ************************************************ 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
        w0  |  |                 w1                 |  *                      w2                      * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
            |  |                                    |  *                                              * 
    --------+  +------------------------------------+  ************************************************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.open_focused(window("w0"));
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "scrolling",
          columns = {
            { width = "30%", children = {
              { title = "w0" },
            } },
          },
        },
      },
    }
    "#);

    let layout = workspace_0_layout("float = { { title = 'f' } }");
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    dome.open_focused(window("w0"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
      w0 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
              ******************************                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *              f             *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              ******************************         w0                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    for command in [Action::Grow, Action::Shrink] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
    }

    let mut dome =
        TestDome::new("return { layout = 'scrolling', scrolling = { column_width = 60 } }");
    dome.add_monitor(monitor("empty", [100, 0, 0, 20]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("empty".into()),
        },
    });
    dome.open_focused(window("w0"));
    dome.run_action(Action::Shrink);
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["empty"] = {
        ["0"] = {
          layout = "scrolling",
          columns = {
            { width = 60, children = {
              { title = "w0" },
            } },
          },
        },
      },
      ["primary"] = {
        ["0"] = {
          layout = "scrolling",
        },
      },
    }
    "#);
}

#[test]
fn reload_with_new_column_width_resizes_columns_on_workspaces_layout_does_not_name() {
    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    dome.reload(SCROLLING_40_PERCENT);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 11,1 38x18
      w1 51,1 38x18 highlighted spawn=right
                                                                                                        
               +------------------------------------+  **************************************           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                 w0                 |  *                 w1                 *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               +------------------------------------+  **************************************
    ");

    let mut dome = TestDome::new(SCROLLING_20_PERCENT);
    dome.open_focused(window("w0"));
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    dome.reload(SCROLLING_20_PERCENT);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 41,1 18x18 highlighted spawn=right
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *       w0       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************
    ");

    let layout = workspace_0_layout("columns = { { title = 'a' } }");
    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("a"));
    dome.open_focused(window("u"));
    dome.run_action(Action::Grow);
    dome.run_action(Action::Grow);
    dome.reload(SCROLLING_40_PERCENT);
    assert_snapshot!(dome.snapshot(), @"
    focused u on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 18x18
      u 46,1 28x18 highlighted spawn=right
                                                                                                        
                              +----------------+  ****************************                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |        a       |  *             u            *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              |                |  *                          *                          
                              +----------------+  ****************************
    ");

    let layout =
        workspace_0_layout("columns = { { width = '40%', children = { { title = 'a' } } } }");
    let mut dome = TestDome::with_layout(SCROLLING_20_PERCENT, &layout);
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 31,1 38x18 highlighted spawn=right
                                                                                                        
                                   **************************************                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                  a                 *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   *                                    *                               
                                   **************************************
    ");
    dome.apply_layout("return {}");
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x18 highlighted spawn=right
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *        a       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************
    ");
    dome.reload("return { layout = 'scrolling', scrolling = { column_width = '30%' } }");
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 36,1 28x18 highlighted spawn=right
                                                                                                        
                                        ****************************                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *                          *                                    
                                        *             a            *                                    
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
}

#[test]
fn run_verb_without_scrolling_meaning_changes_nothing() {
    let mut dome = TestDome::new(SCROLLING);
    let first = dome.open_focused(window("w0"));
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
        Action::Toggle {
            target: ToggleTarget::Direction,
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
        Action::Master {
            target: MasterTarget::More,
        },
        Action::Master {
            target: MasterTarget::Fewer,
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
    }
    dome.click_tab(dome.column_container(first), crate::Child::Window(first));
    assert_eq!(dome.snapshot(), before);

    let mut dome = TestDome::new(SCROLLING);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
    ");
    for command in [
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
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Grow,
        Action::Shrink,
        Action::Toggle {
            target: ToggleTarget::Float,
        },
        Action::Toggle {
            target: ToggleTarget::Fullscreen,
        },
        Action::Toggle {
            target: ToggleTarget::Direction,
        },
        Action::Toggle {
            target: ToggleTarget::Layout,
        },
        Action::Focus {
            target: FocusTarget::Tab {
                direction: TabDirection::Next,
            },
        },
        Action::Master {
            target: MasterTarget::More,
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
    }

    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                      w0                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    for command in [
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
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
    }

    let layout = workspace_0_layout("float = { { title = 'f' } }");
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");
    for command in [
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
        Action::Focus {
            target: FocusTarget::Parent,
        },
        Action::Grow,
        Action::Shrink,
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
    }
}

#[test]
fn run_tiling_verb_while_fullscreen_has_focus_changes_nothing() {
    let setup = || {
        let mut dome = TestDome::with_layout(
            SCROLLING,
            &workspace_0_layout("fullscreen = { { title = 'w1' } }"),
        );
        dome.open_focused(window("w0"));
        let right = dome.open_focused(window("w2"));
        dome.focus(right);
        let fullscreen = dome.open_focused(window("w1"));
        (dome, fullscreen)
    };
    let (mut control, fullscreen) = setup();
    let before = control.snapshot();
    control.close(fullscreen);
    let revealed = control.snapshot();
    assert!(revealed.contains("  w0 1,1 48x18"), "{revealed}");
    assert!(
        revealed.contains("  w2 51,1 48x18 highlighted"),
        "{revealed}"
    );
    assert_snapshot!(before, @"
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
    for command in [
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
        Action::Grow,
        Action::Shrink,
    ] {
        let (mut dome, fullscreen) = setup();
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before, "{command:?}");
        dome.close(fullscreen);
        assert_eq!(dome.snapshot(), revealed, "revealed after {command:?}");
    }
}

#[test]
fn toggle_float_floats_window_at_shown_tile_rect_with_focus() {
    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 26,1 48x18
      w1 50,0 50x20 float highlighted
                                                      **************************************************
                              +-----------------------*                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                      w*                       w1                       *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              +-----------------------*                                                *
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

    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18
      w2 50,0 50x20 float highlighted
                                                      **************************************************
     +----------------------------------------------+ *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                      w0                      | *                       w2                       *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     |                                              | *                                                *
     +----------------------------------------------+ *                                                *
                                                      **************************************************
    ");

    let mut dome = TestDome::new(SCROLLING);
    let w0 = dome.open_focused(window("w0"));
    dome.set_constraint(w0, minimum_height(Some(30.0)));
    dome.run_action(Action::Focus {
        target: FocusTarget::Down,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      w0 25,-12 50x32 float highlighted
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                       w0                       *                         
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

    let mut dome = TestDome::with_layout(
        SCROLLING,
        &workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }"),
    );
    let a = dome.open_focused(window("a"));
    let b = dome.open_focused(window("b"));
    dome.set_constraint(a, minimum_height(Some(12.0)));
    dome.set_constraint(b, minimum_height(Some(12.0)));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x18
      b 25,6 50x14 float highlighted
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                             **************************************************                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                        b                       *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             *                                                *                         
                             **************************************************
    ");
    let mut dome = TestDome::new(SCROLLING);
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
      w0 176,1 48x18
      w1 200,0 50x20 float highlighted
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        

                                                      **************************************************
                              +-----------------------*                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                      w*                       w1                       *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              |                       *                                                *
                              +-----------------------*                                                *
                                                      **************************************************
    ");
}

#[test]
fn open_float_whose_border_fills_frame_places_nothing() {
    let mut dome = TestDome::with_layout(
        "return { layout = 'scrolling', border_size = 4 }",
        &workspace_0_layout("float = { { title = 'f' }, { title = 'g' } }"),
    );
    dome.open_focused(window("f").frame([10, 2, 8, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 4
    ");
    dome.open_focused(window("g").frame([40, 2, 10, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused g on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 4
      g 40,2 10x10 float highlighted
                                                                                                        
                                                                                                        
                                            **********                                                  
                                            *        *                                                  
                                            *        *                                                  
                                            *        *                                                  
                                            *    g   *                                                  
                                            *        *                                                  
                                            *        *                                                  
                                            *        *                                                  
                                            *        *                                                  
                                            **********
    ");
}

#[test]
fn set_fullscreen_on_tiling_or_float_covers_monitor() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let t0 = dome.open_focused(window("t0"));
    dome.open_focused(window("t1"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.set_fullscreen(t0);
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen t0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                t0                                                |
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

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t0"));
    dome.open_focused(window("t1"));
    let f = dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.set_fullscreen(f);
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen f
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                 f                                                |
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
fn unset_fullscreen_tiles_window_by_spawn_rules_and_ignores_others() {
    let mut dome = TestDome::new(SCROLLING);
    let t0 = dome.open_focused(window("t0"));
    let t1 = dome.open_focused(window("t1"));
    dome.focus(t0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.set_fullscreen(t1);
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen t1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                t1                                                |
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
    dome.unset_fullscreen(t1);
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused t1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      t0 26,1 48x8
      t1 26,11 48x8 highlighted spawn=bottom
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                                              |                          
                              |                      t0                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+                          
                                                                                                        
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                      t1                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
    dome.unset_fullscreen(t0);
    assert_eq!(dome.snapshot(), before);

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let f = dome.open_focused(window("f").frame(FLOAT_FRAME));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
      t 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
              ******************************                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *              f             *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              ******************************          t                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    dome.unset_fullscreen(f);
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn set_fullscreen_on_two_windows_shows_only_topmost() {
    let mut dome = TestDome::new(SCROLLING);
    let t0 = dome.open_focused(window("t0"));
    let t1 = dome.open_focused(window("t1"));
    dome.open_focused(window("t2"));
    dome.set_fullscreen(t0);
    dome.set_fullscreen(t1);
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen t1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                t1                                                |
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
fn set_fullscreen_on_fullscreen_window_changes_nothing_visible() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let fs1 = dome.open_focused(window("fs1"));
    let fs2 = dome.open_focused(window("fs2"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused fs2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs2                                               |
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
    dome.set_fullscreen(fs1);
    assert_eq!(dome.snapshot(), before);
    dome.set_fullscreen(fs2);
    assert_eq!(dome.snapshot(), before);
    dome.close(fs2);
    assert_snapshot!(dome.snapshot(), @"
    focused fs1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs1                                               |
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
fn toggle_fullscreen_covers_monitor_and_toggling_back_tiles_by_spawn_rules() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let t0 = dome.open_focused(window("t0"));
    dome.open_focused(window("t1"));
    let f = dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.focus(t0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused t0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen t0
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                t0                                                |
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
    dome.focus(f);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(f));
    assert_eq!(
        selected.state.windows[&f].display_mode,
        crate::publication::DisplayMode::Float
    );
    let workspace = &selected.state.workspaces[0];
    assert_eq!(workspace.selected_window, Some(f));
    assert_eq!(workspace.fullscreen, Some(t0));
    assert!(workspace.containers.is_empty());
    assert!(matches!(
        workspace.layout.as_slice(),
        [(handle, crate::publication::WorkspaceEntry::Fullscreen { rectangle, .. })]
            if *handle == t0 && *rectangle == crate::PixelRect::new(0, 0, 100, 20)
    ));
    dome.focus(t0);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused t0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float
      t0 51,1 48x18 highlighted spawn=right
      t1 1,1 48x18
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |        +----------------------------+        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |              f             |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        +----------------------------+        |  *                      t0                      * 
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
    dome.focus(f);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen f
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                 f                                                |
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
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 51,1 48x18 highlighted spawn=right
      t0 1,1 48x18
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      t0                      |  *                       f                      * 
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
fn open_while_fullscreen_has_focus_keeps_fullscreen_covering_and_focused() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let fullscreen = dome.open_focused(window("fs"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused fs on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
    dome.open(window("u"));
    assert_eq!(dome.snapshot(), before);
    dome.open(window("f").frame(FLOAT_FRAME));
    assert_eq!(dome.snapshot(), before);
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused t on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float
      t 1,1 48x18 highlighted spawn=right
      u 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *        +----------------------------+        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |              f             |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        +----------------------------+        *  |                       u                      | 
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
fn focus_window_moves_highlight_between_tiling_and_float() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let t0 = dome.open_focused(window("t0"));
    let t1 = dome.open_focused(window("t1"));
    let f = dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.focus(t0);
    assert_snapshot!(dome.snapshot(), @"
    focused t0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float
      t0 1,1 48x18 highlighted spawn=right
      t1 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *        +----------------------------+        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |              f             |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        |                            |        *  |                                              | 
     *        +----------------------------+        *  |                      t1                      | 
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
    dome.focus(f);
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
      t0 1,1 48x18
      t1 51,1 48x18
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |        ******************************        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *              f             *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        *                            *        |  |                                              | 
     |        ******************************        |  |                      t1                      | 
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
    dome.focus(t1);
    assert_snapshot!(dome.snapshot(), @"
    focused t1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float
      t0 1,1 48x18
      t1 51,1 48x18 highlighted spawn=right
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |        +----------------------------+        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |              f             |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        |                            |        |  *                                              * 
     |        +----------------------------+        |  *                      t1                      * 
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
fn focus_covered_float_raises_it_above_other_floats() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let f1 = dome.open_focused(window("f1").frame(FLOAT_FRAME));
    dome.open_focused(window("f2").frame(OVERLAPPING_FLOAT_FRAME));
    dome.focus(f1);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 10,2 30x8 float highlighted
      f2 20,6 30x8 float
      t 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
              ******************************                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *             f1             *                                 |                          
              *                            *---------+                       |                          
              *                            *         |                       |                          
              *                            *         |                       |                          
              ******************************         |t                      |                          
                        |                            |                       |                          
                        |                            |                       |                          
                        |                            |                       |                          
                        +----------------------------+                       |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
}

#[test]
fn select_covered_fullscreen_window_preserves_topmost_coverage() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let first = dome.open_focused(window("fs1"));
    let second = dome.open_focused(window("fs2"));
    dome.focus(first);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(first));
    assert_eq!(selected.state.workspaces[0].selected_window, Some(first));
    assert_eq!(selected.state.workspaces[0].fullscreen, Some(second));
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs2                                               |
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
fn select_tile_under_fullscreen_preserves_coverage_and_reveals_tile_after_close() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let t0 = dome.open_focused(window("t0"));
    dome.open_focused(window("t1"));
    dome.open_focused(window("t2"));
    let fs = dome.open_focused(window("fs"));
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused fs on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
    dome.focus(t0);
    let selected = dome.publish(dome.now());
    assert_eq!(selected.state.selected_window, Some(t0));
    let workspace = &selected.state.workspaces[0];
    assert_eq!(workspace.selected_window, Some(t0));
    assert_eq!(workspace.fullscreen, Some(fs));
    assert!(workspace.containers.is_empty());
    assert!(matches!(
        workspace.layout.as_slice(),
        [(handle, crate::publication::WorkspaceEntry::Fullscreen { rectangle, .. })]
            if *handle == fs && *rectangle == crate::PixelRect::new(0, 0, 100, 20)
    ));
    dome.close(fs);
    assert_snapshot!(dome.snapshot(), @"
    focused t0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      t0 1,1 48x18 highlighted spawn=right
      t1 51,1 48x18
                                                                                                        
     ************************************************  +----------------------------------------------+ 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                                              *  |                                              | 
     *                      t0                      *  |                      t1                      | 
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
fn toggle_or_close_topmost_fullscreen_window_shows_one_below() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let fs1 = dome.open_focused(window("fs1"));
    dome.open_focused(window("fs2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @"
    focused fs1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs1                                               |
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
    dome.close(fs1);
    assert_snapshot!(dome.snapshot(), @"
    focused fs2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      fs2 51,1 48x18 highlighted spawn=right
      t 1,1 48x18
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                       t                      |  *                      fs2                     * 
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

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    dome.open_focused(window("fs1"));
    let fs2 = dome.open_focused(window("fs2"));
    dome.close(fs2);
    assert_snapshot!(dome.snapshot(), @"
    focused fs1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs1
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs1                                               |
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
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let fs1 = dome.open_focused(window("fs1"));
    let fs2 = dome.open_focused(window("fs2"));
    dome.unset_fullscreen(fs1);
    assert_snapshot!(dome.snapshot(), @"
    focused fs2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs2                                               |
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
    dome.close(fs2);
    assert_snapshot!(dome.snapshot(), @"
    focused fs1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      fs1 51,1 48x18 highlighted spawn=right
      t 1,1 48x18
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                       t                      |  *                      fs1                     * 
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

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let f1 = dome.open_focused(window("f1").frame(FLOAT_FRAME));
    dome.open_focused(window("f2").frame(OVERLAPPING_FLOAT_FRAME));
    dome.close(f1);
    assert_snapshot!(dome.snapshot(), @"
    focused f2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f2 20,6 30x8 float highlighted
      t 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                        ******************************                       |                          
                        *                            *                       |                          
                        *                            *                       |                          
                        *             f2             *t                      |                          
                        *                            *                       |                          
                        *                            *                       |                          
                        *                            *                       |                          
                        ******************************                       |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let fs1 = dome.open_focused(window("fs1"));
    dome.open_focused(window("fs2"));
    dome.close(fs1);
    assert_snapshot!(dome.snapshot(), @"
    focused fs2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs2
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs2                                               |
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
fn close_minimize_or_move_last_fullscreen_without_tiling_window_focuses_float() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    let fs = dome.open_focused(window("fs"));
    dome.close(fs);
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    let fs = dome.open_focused(window("fs"));
    dome.minimize(fs);
    assert_snapshot!(dome.snapshot(), @r#"
    focused f on primary
    workspaces: 0 on primary (focused)
    minimized: fs "fs"
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    "#);

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.open_focused(window("fs"));
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");
}

#[test]
fn close_only_fullscreen_window_focuses_tiling_window_over_float() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    let fs = dome.open_focused(window("fs"));
    dome.close(fs);
    assert_snapshot!(dome.snapshot(), @"
    focused t on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float
      t 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
              +----------------------------+                                 *                          
              |                            |                                 *                          
              |                            |                                 *                          
              |              f             |                                 *                          
              |                            |                                 *                          
              |                            |                                 *                          
              |                            |                                 *                          
              +----------------------------+          t                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn toggle_fullscreen_after_selecting_float_enters_float_fullscreen() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let f = dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.open_focused(window("fs"));
    dome.focus(f);
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.snapshot(), @r#"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen f
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                 f                                                |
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
fn close_window_app_made_fullscreen_returns_focus_to_float() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t0"));
    let t1 = dome.open_focused(window("t1"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.set_fullscreen(t1);
    dome.close(t1);
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
      t0 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
              ******************************                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *              f             *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              ******************************         t0                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
}

#[test]
fn close_focused_float_focuses_next_float_then_tiling_window() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let f1 = dome.open_focused(window("f1").frame(FLOAT_FRAME));
    let f2 = dome.open_focused(window("f2").frame(OVERLAPPING_FLOAT_FRAME));
    dome.close(f2);
    assert_snapshot!(dome.snapshot(), @"
    focused f1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f1 10,2 30x8 float highlighted
      t 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
              ******************************                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *             f1             *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              ******************************          t                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
    dome.close(f1);
    assert_snapshot!(dome.snapshot(), @"
    focused t on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      t 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       t                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn close_last_tiling_window_focuses_float() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let t = dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.focus(t);
    dome.close(t);
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");
}

#[test]
fn minimize_last_tiling_window_leaves_float_focused() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let t = dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.focus(t);
    dome.minimize(t);
    assert_snapshot!(dome.snapshot(), @r#"
    focused f on primary
    workspaces: 0 on primary (focused)
    minimized: t "t"
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    "#);

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    let t = dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.minimize(t);
    assert_snapshot!(dome.snapshot(), @r#"
    focused f on primary
    workspaces: 0 on primary (focused)
    minimized: t "t"
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    "#);
}

#[test]
fn move_fullscreen_window_to_workspace_clears_float_focus_there() {
    let layout = "return { primary = {
        ['0'] = { layout = 'scrolling', fullscreen = { { title = 'fs' } } },
        ['1'] = { layout = 'scrolling', float = { { title = 'f' } } },
    } }";
    let mut dome = TestDome::with_layout(SCROLLING, layout);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    let fs = dome.open_focused(window("fs"));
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
    focused fs on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
    dome.close(fs);
    assert_snapshot!(dome.snapshot(), @"
    focused t on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float
      t 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
              +----------------------------+                                 *                          
              |                            |                                 *                          
              |                            |                                 *                          
              |              f             |                                 *                          
              |                            |                                 *                          
              |                            |                                 *                          
              |                            |                                 *                          
              +----------------------------+          t                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn move_selected_column_to_workspace_takes_focus_from_float_there() {
    let layout = "return { primary = {
        ['1'] = { layout = 'scrolling', float = { { title = 'f' } } },
    } }";
    let mut dome = TestDome::with_layout(SCROLLING, layout);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("a"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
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
      a 51,1 48x8 highlighted
      b 51,11 48x8 highlighted
      f 10,2 30x8 float
      t 1,1 48x18
      container 50,0 50x20 highlighted spawn=bottom
                                                      **************************************************
     +----------------------------------------------+ **************************************************
     |        +----------------------------+        | **                                              **
     |        |                            |        | **                                              **
     |        |                            |        | **                       a                      **
     |        |              f             |        | **                                              **
     |        |                            |        | **                                              **
     |        |                            |        | **                                              **
     |        |                            |        | **************************************************
     |        +----------------------------+        | *                                                *
     |                                              | *                                                *
     |                                              | **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                       b                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     +----------------------------------------------+ **************************************************
                                                      **************************************************
    ");
}

#[test]
fn move_selected_column_under_fullscreen_window_takes_focus_once_it_closes() {
    let layout = "return { primary = {
        ['1'] = { layout = 'scrolling', fullscreen = { { title = 'fs' } } },
    } }";
    let mut dome = TestDome::with_layout(SCROLLING, layout);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("t"));
    let fs = dome.open_focused(window("fs"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("a"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused fs on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
    dome.close(fs);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      a 51,1 48x8 highlighted
      b 51,11 48x8 highlighted
      t 1,1 48x18
      container 50,0 50x20 highlighted spawn=bottom
                                                      **************************************************
     +----------------------------------------------+ **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                       a                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **************************************************
     |                       t                      | *                                                *
     |                                              | *                                                *
     |                                              | **************************************************
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                       b                      **
     |                                              | **                                              **
     |                                              | **                                              **
     |                                              | **                                              **
     +----------------------------------------------+ **************************************************
                                                      **************************************************
    ");
}

#[test]
fn unminimize_fullscreen_window_preserves_float_selection() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    let f = dome.open_focused(window("f").frame(FLOAT_FRAME));
    let fs = dome.open_focused(window("fs"));
    dome.minimize(fs);
    dome.focus(f);
    dome.unminimize(fs);
    let restored = dome.publish(dome.now());
    assert_eq!(restored.state.selected_window, Some(f));
    assert_eq!(
        restored.state.windows[&f].display_mode,
        crate::publication::DisplayMode::Float
    );
    assert_eq!(restored.state.workspaces[0].fullscreen, Some(fs));
    assert_snapshot!(dome.snapshot(), @r#"
    focused none on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
    dome.close(fs);
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
      t 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
              ******************************                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *              f             *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              ******************************          t                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");
}

#[test]
fn apply_layout_retains_windows_in_declared_display_modes() {
    let layout = display_modes_layout();
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    let t = dome.open_focused(window("t"));
    let f1 = dome.open_focused(window("f1").frame(FLOAT_FRAME));
    let f2 = dome.open_focused(window("f2").frame(OVERLAPPING_FLOAT_FRAME));
    let fs1 = dome.open_focused(window("fs1"));
    let fs2 = dome.open_focused(window("fs2"));
    dome.focus(t);
    dome.apply_layout(&layout);
    let snapshot = dome.snapshot();
    let (visible, covered, covered_label) = if snapshot.contains("border 1 fullscreen fs1") {
        (fs1, fs2, "fs2")
    } else {
        assert!(snapshot.contains("border 1 fullscreen fs2"), "{snapshot}");
        (fs2, fs1, "fs1")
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
        .find(|line| line.starts_with("  t "))
        .expect("retained tile");
    assert!(tile.starts_with("  t 26,1 48x18"), "{snapshot}");
    assert!(!tile.contains(" float"), "{snapshot}");
    dome.close(f2);
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("  f1 10,2 30x8 float"), "{snapshot}");
    assert!(!snapshot.contains("  f2 "), "{snapshot}");
    dome.close(f1);
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("  t 26,1 48x18"), "{snapshot}");
    assert!(!snapshot.contains(" float"), "{snapshot}");
}

#[test]
fn open_matching_window_keeps_column_slot_order_through_moves_and_closes() {
    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout("columns = { { children = { { title = 'a' }, { title = 'b' } } } }"),
    );
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.run_action(Action::Move {
        target: MoveTarget::Right,
    });
    dome.close(a);
    dome.open_focused(window("a").label("new_a"));
    assert_snapshot!(dome.snapshot(), @"
    focused new_a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      b 31,1 18x18
      new_a 51,1 18x18 highlighted spawn=right
                                                                                                        
                                   +----------------+  ******************                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |        b       |  *      new_a     *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  ******************
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout(
            "columns = { { children = { { title = 'a' }, { title = 'b' }, { title = 'c' } } } }",
        ),
    );
    let a = dome.open_focused(window("a"));
    let c = dome.open_focused(window("c"));
    dome.focus(a);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.focus(c);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x5
      b 41,8 18x4 highlighted spawn=right
      c 41,14 18x5
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |        a       |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             ******************                                         
                                             *        b       *                                         
                                             *                *                                         
                                             ******************                                         
                                                                                                        
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |        c       |                                         
                                             |                |                                         
                                             +----------------+
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout("columns = { { title = 'a' }, { title = 'b' } }"),
    );
    let a = dome.open_focused(window("a"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    dome.open_focused(window("u"));
    dome.close(a);
    dome.open_focused(window("b"));
    dome.open_focused(window("a").label("new_a"));
    assert_snapshot!(dome.snapshot(), @"
    focused new_a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      b 51,1 18x18
      new_a 31,11 18x8 highlighted spawn=right
      u 31,1 18x8
                                                                                                        
                                   +----------------+  +----------------+                               
                                   |                |  |                |                               
                                   |                |  |                |                               
                                   |        u       |  |                |                               
                                   |                |  |                |                               
                                   |                |  |                |                               
                                   |                |  |                |                               
                                   +----------------+  |                |                               
                                                       |        b       |                               
                                                       |                |                               
                                   ******************  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *      new_a     *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   *                *  |                |                               
                                   ******************  +----------------+
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout(
            "columns = { { children = { { title = 'a' }, { title = 'c' } } }, { title = 'b' } }",
        ),
    );
    dome.open_focused(window("a"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let b = dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 31,1 18x18
      b 51,1 18x18 highlighted spawn=right
                                                                                                        
                                   +----------------+  ******************                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |        a       |  *        b       *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   |                |  *                *                               
                                   +----------------+  ******************
    ");
    dome.minimize(b);
    let minimized = dome.publish(dome.now());
    assert!(minimized.state.windows[&b].minimized);
    assert_snapshot!(dome.snapshot(), @r#"
    focused a on primary
    workspaces: 0 on primary (focused)
    minimized: b "b"
    primary 0,0 100x20 border 1
      a 41,1 18x18 highlighted spawn=bottom
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *        a       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************
    "#);
    let c = dome.open_focused(window("c"));
    let opened = dome.publish(dome.now());
    assert!(opened.state.windows[&b].minimized);
    assert_eq!(opened.state.windows[&b].workspace, None);
    assert_eq!(opened.state.selected_window, Some(c));
    assert_snapshot!(dome.snapshot(), @r#"
    focused c on primary
    workspaces: 0 on primary (focused)
    minimized: b "b"
    primary 0,0 100x20 border 1
      a 41,1 18x8
      c 41,11 18x8 highlighted spawn=right
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |                |                                         
                                             |        a       |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             +----------------+                                         
                                                                                                        
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *        c       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************
    "#);

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout(
            "columns = { { width = '40%', children = { { title = 't1' }, { title = 't2' } } } }",
        ),
    );
    dome.open_focused(window("t1"));
    dome.open_focused(window("t2"));
    dome.open_focused(window("t1").label("t3"));
    assert_snapshot!(dome.snapshot(), @"
    focused t3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      t1 21,1 38x8
      t2 21,11 38x8
      t3 61,1 18x18 highlighted spawn=right
                                                                                                        
                         +------------------------------------+  ******************                     
                         |                                    |  *                *                     
                         |                                    |  *                *                     
                         |                 t1                 |  *                *                     
                         |                                    |  *                *                     
                         |                                    |  *                *                     
                         |                                    |  *                *                     
                         +------------------------------------+  *                *                     
                                                                 *       t3       *                     
                                                                 *                *                     
                         +------------------------------------+  *                *                     
                         |                                    |  *                *                     
                         |                                    |  *                *                     
                         |                 t2                 |  *                *                     
                         |                                    |  *                *                     
                         |                                    |  *                *                     
                         |                                    |  *                *                     
                         +------------------------------------+  ******************
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout(
            "columns = { { width = '40%', children = { { title = 't1' } } }, { width = '40%', children = { { title = 't2' } } } }",
        ),
    );
    dome.open_focused(window("t1"));
    dome.open_focused(window("t2"));
    assert_snapshot!(dome.snapshot(), @"
    focused t2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      t1 11,1 38x18
      t2 51,1 38x18 highlighted spawn=right
                                                                                                        
               +------------------------------------+  **************************************           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                 t1                 |  *                 t2                 *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               +------------------------------------+  **************************************
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout("columns = { { children = { { title = 't1' }, { title = 't2' } } } }"),
    );
    let first = dome.open_focused(window("t1"));
    dome.open_focused(window("t2"));
    dome.close(first);
    dome.open_focused(window("t1").label("t3"));
    assert_snapshot!(dome.snapshot(), @"
    focused t3 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      t2 41,11 18x8
      t3 41,1 18x8 highlighted spawn=right
                                                                                                        
                                             ******************                                         
                                             *                *                                         
                                             *                *                                         
                                             *       t3       *                                         
                                             *                *                                         
                                             *                *                                         
                                             *                *                                         
                                             ******************                                         
                                                                                                        
                                                                                                        
                                             +----------------+                                         
                                             |                |                                         
                                             |                |                                         
                                             |       t2       |                                         
                                             |                |                                         
                                             |                |                                         
                                             |                |                                         
                                             +----------------+
    ");
}

#[test]
fn open_float_matched_window_floats_at_reported_frame_on_matcher_workspace() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");

    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
      t 26,1 48x18
                                                                                                        
                              +----------------------------------------------+                          
              ******************************                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *              f             *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              *                            *                                 |                          
              ******************************          t                      |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              |                                              |                          
                              +----------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING,
        "return { primary = { ['1'] = { layout = 'scrolling', float = { { title = 'f' } } } } }",
    );
    dome.open_focused(window("t"));
    dome.open_focused(window("f").frame(FLOAT_FRAME));
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      f 10,2 30x8 float highlighted
                                                                                                        
                                                                                                        
              ******************************                                                            
              *                            *                                                            
              *                            *                                                            
              *              f             *                                                            
              *                            *                                                            
              *                            *                                                            
              *                            *                                                            
              ******************************
    ");
}

#[test]
fn open_fullscreen_matched_window_covers_matcher_workspace() {
    let mut dome = TestDome::with_layout(SCROLLING, &display_modes_layout());
    dome.open_focused(window("t"));
    dome.open_focused(window("fs"));
    assert_snapshot!(dome.snapshot(), @"
    focused fs on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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

    let mut dome = TestDome::with_layout(
        SCROLLING,
        "return { primary = { ['1'] = { layout = 'scrolling', fullscreen = { { title = 'fs' } } } } }",
    );
    dome.open_focused(window("t"));
    dome.open_focused(window("fs"));
    assert_snapshot!(dome.snapshot(), @"
    focused fs on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
fn save_layout_writes_floats_and_fullscreens_from_live_titles() {
    let mut dome = TestDome::new(SCROLLING);
    dome.open_focused(window("t"));
    dome.open_focused(window("f"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.open_focused(window("g"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "scrolling",
          columns = {
            { width = "50%", children = {
              { title = "t" },
            } },
          },
          float = {
            { title = "f" },
          },
          fullscreen = {
            { title = "g" },
          },
        },
      },
    }
    "#);

    let mut dome = TestDome::with_layout(
        SCROLLING,
        &workspace_0_layout("float = { { title = '/^f/' } }, fullscreen = { { title = '/^g/' } }"),
    );
    dome.open_focused(window("t"));
    dome.open_focused(window("f1").frame(FLOAT_FRAME));
    dome.open_focused(window("g1"));
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "scrolling",
          columns = {
            { width = "50%", children = {
              { title = "t" },
            } },
          },
          float = {
            { title = "f1" },
          },
          fullscreen = {
            { title = "g1" },
          },
        },
      },
    }
    "#);
}

#[test]
fn open_column_matched_windows_fills_layout_columns_with_their_widths() {
    let layout = workspace_0_layout(
        "columns = { { width = '30%', children = { { title = 'a' } } }, { width = '20%', children = { { title = 'b' } } }, { title = 'c' } }",
    );
    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    assert_snapshot!(dome.snapshot(), @"
    focused c on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 28x18
      b 31,1 18x18
      c 51,1 48x18 highlighted spawn=right
                                                                                                        
     +--------------------------+  +----------------+  ************************************************ 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |             a            |  |        b       |  *                       c                      * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     |                          |  |                |  *                                              * 
     +--------------------------+  +----------------+  ************************************************
    ");

    let mut dome = TestDome::with_layout(SCROLLING, &layout);
    dome.open_focused(window("c"));
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    assert_snapshot!(dome.snapshot(), @"
    focused b on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 28x18
      b 31,1 18x18 highlighted spawn=right
      c 51,1 48x18
                                                                                                        
     +--------------------------+  ******************  +----------------------------------------------+ 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |             a            |  *        b       *  |                       c                      | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     |                          |  *                *  |                                              | 
     +--------------------------+  ******************  +----------------------------------------------+
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout("columns = { { title = 'a' }, { title = 'b' } }"),
    );
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b").label("b1"));
    dome.focus(a);
    dome.open_focused(window("u"));
    assert_snapshot!(dome.snapshot(), @"
    focused u on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 21,1 18x18
      b1 61,1 18x18
      u 41,1 18x18 highlighted spawn=right
                                                                                                        
                         +----------------+  ******************  +----------------+                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |        a       |  *        u       *  |       b1       |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         +----------------+  ******************  +----------------+
    ");
    dome.open_focused(window("b").label("b2"));
    assert_snapshot!(dome.snapshot(), @"
    focused b2 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 11,1 18x18
      b1 71,1 18x18
      b2 51,1 18x18 highlighted spawn=right
      u 31,1 18x18
                                                                                                        
               +----------------+  +----------------+  ******************  +----------------+           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |        a       |  |        u       |  *       b2       *  |       b1       |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               |                |  |                |  *                *  |                |           
               +----------------+  +----------------+  ******************  +----------------+
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING,
        "return { primary = { ['1'] = { layout = 'scrolling', columns = { { title = 'a' } } } } }",
    );
    dome.open_focused(window("t"));
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      a 26,1 48x18 highlighted spawn=right
                                                                                                        
                              ************************************************                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                       a                      *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              *                                              *                          
                              ************************************************
    ");
}

#[test]
fn apply_layout_with_changed_columns_reorders_restacks_and_resizes_open_windows() {
    let reversed = workspace_0_layout("columns = { { title = 'b' }, { title = 'a' } }");
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.apply_layout(&reversed);
    let snapshot = dome.snapshot();
    for placement in ["  a 51,1 48x18", "  b 1,1 48x18"] {
        assert!(snapshot.contains(placement), "{snapshot}");
    }

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout("columns = { { title = 'a' }, { title = 'b' } }"),
    );
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.apply_layout(&reversed);
    let snapshot = dome.snapshot();
    for placement in ["  a 51,1 18x18", "  b 31,1 18x18"] {
        assert!(snapshot.contains(placement), "{snapshot}");
    }
    dome.apply_layout(&workspace_0_layout(
        "columns = { { children = { { title = 'a' }, { title = 'b' } } } }",
    ));
    let snapshot = dome.snapshot();
    for placement in ["  a 41,1 18x8", "  b 41,11 18x8"] {
        assert!(snapshot.contains(placement), "{snapshot}");
    }
    dome.apply_layout(&workspace_0_layout("column_width = '30%', columns = { { title = 'a' }, { width = '10%', children = { { title = 'b' } } } }"));
    let snapshot = dome.snapshot();
    for placement in ["  a 31,1 28x18", "  b 61,1 8x18"] {
        assert!(snapshot.contains(placement), "{snapshot}");
    }
    dome.focus(a);
    dome.open_focused(window("u"));
    assert_snapshot!(dome.snapshot(), @"
    focused u on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 16,1 28x18
      b 76,1 8x18
      u 46,1 28x18 highlighted spawn=right
                                                                                                        
                    +--------------------------+  ****************************  +------+                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |             a            |  *             u            *  |   b  |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    |                          |  *                          *  |      |                
                    +--------------------------+  ****************************  +------+
    ");

    let mut dome = TestDome::new(SCROLLING_40_PERCENT);
    dome.open_focused(window("u0"));
    dome.apply_layout(&workspace_0_layout("column_width = '10%'"));
    dome.open_focused(window("u1"));
    assert_snapshot!(dome.snapshot(), @"
    focused u1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      u0 41,1 8x18
      u1 51,1 8x18 highlighted spawn=right
                                                                                                        
                                             +------+  ********                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |  u0  |  *  u1  *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             |      |  *      *                                         
                                             +------+  ********
    ");
}

#[test]
fn save_layout_writes_live_columns_and_reapplies_declared_geometry() {
    let setup = || {
        let mut dome = TestDome::with_layout(
            SCROLLING,
            &workspace_0_layout(
                "column_width = '30%', columns = { { title = 'a' }, { width = '20%', children = { { title = 'b' }, { title = 'c' } } } }, float = { { title = 'f' } }, fullscreen = { { title = 'fs' } }",
            ),
        );
        dome.open_focused(window("a"));
        dome.open_focused(window("b"));
        dome.open_focused(window("c"));
        dome.open_focused(window("t1"));
        let tiling = dome.open_focused(window("t2"));
        dome.open_focused(window("f").frame(FLOAT_FRAME));
        let fullscreen = dome.open_focused(window("fs"));
        (dome, fullscreen, tiling)
    };
    let (mut dome, fullscreen, tiling) = setup();
    let before = dome.snapshot();
    assert_snapshot!(before, @"
    focused fs on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fs
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                fs                                                |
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
    let saved = dome.save_layout();
    assert_snapshot!(saved, @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "scrolling",
          column_width = "30%",
          columns = {
            { width = "30%", children = {
              { title = "a" },
            } },
            { width = "20%", children = {
              { title = "b" },
              { title = "c" },
            } },
            { width = "30%", children = {
              { title = "t1" },
            } },
            { width = "30%", children = {
              { title = "t2" },
            } },
          },
          float = {
            { title = "f" },
          },
          fullscreen = {
            { title = "fs" },
          },
        },
      },
    }
    "#);
    let (mut control, control_fullscreen, control_tiling) = setup();
    control.close(control_fullscreen);
    control.focus(control_tiling);
    let revealed = control.snapshot();
    for placement in [
        "  a -9,1 28x18",
        "  b 21,1 18x8",
        "  c 21,11 18x8",
        "  t1 41,1 28x18",
        "  t2 71,1 28x18 highlighted",
        "  f 10,2 30x8 float",
    ] {
        assert!(revealed.contains(placement), "{revealed}");
    }
    dome.apply_layout(&saved);
    assert_eq!(dome.save_layout(), saved);
    let snapshot = dome.snapshot();
    assert!(snapshot.contains("border 1 fullscreen fs"), "{snapshot}");
    dome.close(fullscreen);
    dome.focus(tiling);
    assert_eq!(dome.snapshot(), revealed);
}

#[test]
fn open_with_columns_layout_skips_unreadable_entries_and_keeps_rest() {
    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout(
            "columns = { { title = 'a' }, { width = '30%', children = { { title = 'b' }, { title = 'c' } } }, { width = 10, children = { { title = 'd' } } }, { width = '40%', title = 'e' }, { width = 'wide', children = { { title = 'g' } } } }",
        ),
    );
    let a = dome.open_focused(window("a"));
    dome.open_focused(window("b"));
    dome.open_focused(window("c"));
    dome.open_focused(window("d"));
    dome.focus(a);
    dome.open_focused(window("e"));
    dome.open_focused(window("g"));
    assert_snapshot!(dome.snapshot(), @"
    focused g on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 1,1 18x18
      b 41,1 28x8
      c 41,11 28x8
      d 71,1 8x18
      e 21,1 18x18
      g 81,1 18x18 highlighted spawn=right
                                                                                                        
     +----------------+  +----------------+  +--------------------------+  +------+  ****************** 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |             b            |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  +--------------------------+  |      |  *                * 
     |        a       |  |        e       |                                |   d  |  *        g       * 
     |                |  |                |                                |      |  *                * 
     |                |  |                |  +--------------------------+  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |             c            |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     |                |  |                |  |                          |  |      |  *                * 
     +----------------+  +----------------+  +--------------------------+  +------+  ******************
    ");

    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout("columns = { title = 'a' }"),
    );
    let u = dome.open_focused(window("u"));
    dome.open_focused(window("v"));
    dome.focus(u);
    dome.open_focused(window("a"));
    assert_snapshot!(dome.snapshot(), @"
    focused a on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      a 41,1 18x18 highlighted spawn=right
      u 21,1 18x18
      v 61,1 18x18
                                                                                                        
                         +----------------+  ******************  +----------------+                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |        u       |  *        a       *  |        v       |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         |                |  *                *  |                |                     
                         +----------------+  ******************  +----------------+
    ");
}

#[test]
fn opening_matching_column_window_does_not_restore_minimized_window() {
    let mut dome = TestDome::with_layout(
        SCROLLING_20_PERCENT,
        &workspace_0_layout(
            "columns = { { children = { { title = 'a' }, { title = 'c' } } }, { title = 'b' } }",
        ),
    );
    let a = dome.open_focused(window("a"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Spawn,
    });
    let b = dome.open_focused(window("b"));
    dome.minimize(b);
    let c = dome.open_focused(window("c"));
    let opened = dome.publish(dome.now());
    assert_eq!(opened.state.selected_window, Some(c));
    assert!(opened.state.windows[&b].minimized);
    assert_eq!(opened.state.windows[&b].workspace, None);
    let workspace = &opened.state.workspaces[0];
    assert_eq!(workspace.members, vec![a, c]);
    let handles = workspace
        .layout
        .iter()
        .map(|(handle, _)| *handle)
        .collect::<Vec<_>>();
    assert_eq!(handles, vec![a, c]);
    dome.close(c);
    let closed = dome.publish(dome.now());
    assert_eq!(closed.state.selected_window, Some(a));
    assert!(closed.state.windows[&b].minimized);
    assert!(!closed.state.windows.contains_key(&c));
}
