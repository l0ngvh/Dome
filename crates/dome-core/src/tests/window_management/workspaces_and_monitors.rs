use crate::action::{Action, FocusTarget, MonitorTarget, MoveTarget, ToggleTarget};

use insta::assert_snapshot;

use crate::tests::fixtures::{TestDome, monitor, window};

#[test]
fn add_monitor_with_coincident_work_area_keeps_windows_separate() {
    let mut dome = TestDome::new("return {}");
    dome.update_monitor(
        crate::MonitorHandle::new(0),
        monitor("primary", [0, 0, 20, 6]),
        None,
    );
    dome.open_focused(window("home"));
    dome.add_monitor(monitor("DELL", [0, 0, 20, 6]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("away"));
    assert_snapshot!(dome.snapshot(), @"
    focused away on DELL
    workspaces: 0 on primary (visible), 0 on DELL (focused)
    primary 0,0 20x6 border 1
      home 1,1 18x4
    DELL 0,0 20x6 border 1
      away 1,1 18x4 highlighted spawn=right
                        
     +----------------+ 
     |      home      | 
     |                | 
     +----------------+ 
                        

                        
     ****************** 
     *      away      * 
     *                * 
     ******************
    ");
}

#[test]
fn update_monitor_with_new_work_area_lays_out_windows_again() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let primary = crate::MonitorHandle::new(0);
    dome.update_monitor(primary, monitor("primary", [0, 0, 60, 10]), None);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 60x10 border 1
      w0 1,1 28x8
      w1 31,1 28x8 highlighted spawn=right
                                                                
     +--------------------------+  **************************** 
     |                          |  *                          * 
     |                          |  *                          * 
     |            w0            |  *            w1            * 
     |                          |  *                          * 
     |                          |  *                          * 
     |                          |  *                          * 
     +--------------------------+  ****************************
    ");
}

#[test]
fn add_or_update_monitor_suffixes_shared_device_names_by_position() {
    let mut dome = TestDome::new("return {}");
    dome.add_monitor(monitor("DELL", [120, 0, 20, 4]));
    let bare_names = dome.snapshot();
    assert_snapshot!(bare_names, @"
    focused none on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1
    DELL 120,0 20x4 border 1
    ");

    let primary = crate::MonitorHandle::new(0);
    dome.update_monitor(primary, monitor("DELL", [0, 0, 100, 20]), None);
    assert_snapshot!(dome.snapshot(), @"
    focused none on DELL #1
    workspaces: 0 on DELL #1 (focused), 0 on DELL #2 (visible)
    DELL #1 0,0 100x20 border 1
    DELL #2 120,0 20x4 border 1
    ");
    dome.update_monitor(primary, monitor("primary", [0, 0, 100, 20]), None);
    assert_eq!(dome.snapshot(), bare_names);

    let dell = dome.add_monitor(monitor("DELL", [100, 0, 20, 4]));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), 0 on DELL #2 (visible), 0 on DELL #1 (visible)
    primary 0,0 100x20 border 1
    DELL #1 100,0 20x4 border 1
    DELL #2 120,0 20x4 border 1
    ");
    dome.update_monitor(dell, monitor("DELL", [140, 0, 20, 4]), None);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), 0 on DELL #1 (visible), 0 on DELL #2 (visible)
    primary 0,0 100x20 border 1
    DELL #1 120,0 20x4 border 1
    DELL #2 140,0 20x4 border 1
    ");
    dome.add_monitor(monitor("ACER", [160, 4, 20, 4]));
    dome.add_monitor(monitor("ACER", [160, 0, 20, 4]));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), 0 on DELL #1 (visible), 0 on DELL #2 (visible), 0 on ACER #2 (visible), 0 on ACER #1 (visible)
    primary 0,0 100x20 border 1
    DELL #1 120,0 20x4 border 1
    DELL #2 140,0 20x4 border 1
    ACER #1 160,0 20x4 border 1
    ACER #2 160,4 20x4 border 1
    ");
}

#[test]
fn add_monitor_under_reserved_area_ranks_and_orders_by_system_work_area() {
    let mut dome = TestDome::new(
        "return { reserved_area = function(monitor)
            if monitor.name == 'DELL #1' then return { left = 10 } end
            return {}
        end }",
    );
    dome.add_monitor(monitor("DELL", [100, 0, 20, 4]));
    dome.add_monitor(monitor("DELL", [100, 4, 20, 4]));
    dome.add_monitor(monitor("LG", [120, 0, 20, 4]));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), 0 on DELL #1 (visible), 0 on DELL #2 (visible), 0 on LG (visible)
    primary 0,0 100x20 border 1
    DELL #1 110,0 10x4 border 1
    DELL #2 100,4 20x4 border 1
    LG 120,0 20x4 border 1
    ");
}

#[test]
fn update_monitor_renaming_primary_carries_its_workspaces_and_parks_displaced_ones() {
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "p".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    let primary = crate::MonitorHandle::new(0);
    dome.update_monitor(primary, monitor("LG", [0, 0, 100, 20]), None);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on LG
    workspaces: p on LG (focused)
    LG 0,0 100x20 border 1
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

    let dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "d".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w2"));
    dome.update_monitor(primary, monitor("DELL", [0, 0, 100, 20]), Some(dell));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on DELL
    workspaces: p on DELL (focused), 0 parked from DELL, d parked from DELL
    DELL 0,0 100x20 border 1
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
fn query_monitors_lists_left_to_right_with_platform_identifiers() {
    let mut dome = TestDome::new("return {}");
    dome.add_monitor(monitor("DELL", [140, 0, 20, 4]).cg_display_id(11));
    dome.add_monitor(monitor("DELL", [100, 0, 20, 4]).cg_display_id(12));
    dome.add_monitor(monitor("DELL", [120, 0, 20, 4]).cg_display_id(13));
    let primary = crate::MonitorHandle::new(0);
    dome.update_monitor(
        primary,
        monitor("primary", [0, 0, 100, 20])
            .cg_display_id(1)
            .gdi_device("DISPLAY1"),
        None,
    );
    dome.update_monitor(
        primary,
        monitor("primary", [0, 0, 100, 20])
            .cg_display_id(1)
            .gdi_device("DISPLAY2"),
        None,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), 0 on DELL #3 (visible), 0 on DELL #1 (visible), 0 on DELL #2 (visible)
    primary 0,0 100x20 border 1 cg_display_id 1 gdi_device DISPLAY2
    DELL #1 100,0 20x4 border 1 cg_display_id 12
    DELL #2 120,0 20x4 border 1 cg_display_id 13
    DELL #3 140,0 20x4 border 1 cg_display_id 11
    ");
}

#[cfg(target_os = "windows")]
#[test]
fn update_monitor_with_only_new_scale_lays_out_windows_again() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    let primary = crate::MonitorHandle::new(0);
    dome.update_monitor(
        primary,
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
}

#[test]
fn move_to_workspace_on_named_monitor_lands_there_or_in_its_parked_workspace() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    let before = dome.snapshot();
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "2".into(),
            monitor: Some("missing".into()),
        },
    });
    assert_eq!(dome.snapshot(), before);
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "2".into(),
            monitor: Some("DELL".into()),
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible), 2 on DELL
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
    DELL 100,0 40x10 border 1
                                                                                                        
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

    dome.remove_monitor(dell);
    let before = dome.snapshot();
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "absent".into(),
            monitor: Some("DELL".into()),
        },
    });
    assert_eq!(dome.snapshot(), before);
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "2".into(),
            monitor: Some("DELL".into()),
        },
    });
    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), 2 on DELL (visible)
    primary 0,0 100x20 border 1
    DELL 100,0 40x10 border 1
      w0 121,1 18x8
      w1 101,1 18x8
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        

                                            
     +----------------+  +----------------+ 
     |                |  |                | 
     |                |  |                | 
     |       w1       |  |       w0       | 
     |                |  |                | 
     |                |  |                | 
     |                |  |                | 
     +----------------+  +----------------+
    ");
}

#[test]
fn remove_monitor_moves_focus_to_primary_only_when_it_held_focus() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let dell = dome.add_monitor(monitor("DELL", [100, 0, 20, 4]));
    dome.add_monitor(monitor("LG", [120, 0, 20, 4]));
    let acer = dome.add_monitor(monitor("ACER", [140, 0, 20, 4]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.remove_monitor(acer);
    assert_snapshot!(dome.snapshot(), @"
    focused none on DELL
    workspaces: 0 on primary (visible), 0 on DELL (focused), 0 on LG (visible)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
    DELL 100,0 20x4 border 1
    LG 120,0 20x4 border 1
                                                                                                        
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

    dome.remove_monitor(dell);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on LG (visible)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
    LG 120,0 20x4 border 1
                                                                                                        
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
fn remove_monitor_parks_its_workspaces_and_hides_their_windows() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "2".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w3"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Left,
        },
    });
    dome.remove_monitor(dell);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 1 parked from DELL, 2 parked from DELL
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
fn add_monitor_after_remove_returns_parked_workspaces_and_shows_occupied_one() {
    for show_parked in [false, true] {
        let mut dome = TestDome::new("return {}");
        dome.open_focused(window("w0"));
        let dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
        dome.run_action(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name("DELL".into()),
            },
        });
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "1".into(),
                monitor: None,
            },
        });
        dome.open_focused(window("w1"));
        dome.open_focused(window("w2"));
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "2".into(),
                monitor: None,
            },
        });
        dome.open_focused(window("w3"));
        dome.run_action(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Left,
            },
        });
        dome.remove_monitor(dell);
        if show_parked {
            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "1".into(),
                    monitor: Some("DELL".into()),
                },
            });
        }
        dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
        insta::allow_duplicates! {
            assert_snapshot!(dome.snapshot(), @"
            focused w0 on primary
            workspaces: 0 on primary (focused), 1 on DELL (visible), 2 on DELL
            primary 0,0 100x20 border 1
              w0 1,1 98x18 highlighted spawn=right
            DELL 100,0 40x10 border 1
              w1 101,1 18x8
              w2 121,1 18x8
                                                                                                                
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
                                                                                                                

                                                    
             +----------------+  +----------------+ 
             |                |  |                | 
             |                |  |                | 
             |       w1       |  |       w2       | 
             |                |  |                | 
             |                |  |                | 
             |                |  |                | 
             +----------------+  +----------------+
            ");
        }
    }
}

#[test]
fn focus_or_move_to_bare_workspace_name_skips_parked_workspace() {
    let mut dome = TestDome::new("return {}");
    let dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Left,
        },
    });
    dome.remove_monitor(dell);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 1 parked from DELL, 1 on primary (focused)
    primary 0,0 100x20 border 1
    ");

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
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
    workspaces: 1 parked from DELL, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w2 1,1 98x18 highlighted spawn=right
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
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
     *                                                                                                * 
     **************************************************************************************************
    ");
}

#[test]
fn focus_workspace_on_unplugged_monitor_shows_its_parked_workspace_on_primary() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.add_monitor(monitor("LG", [140, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("LG".into()),
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.remove_monitor(dell);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: Some("DELL".into()),
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on primary
    workspaces: 0 on primary, 0 parked from DELL (focused), 0 on LG (visible)
    primary 0,0 100x20 border 1
      w2 1,1 48x18
      w3 51,1 48x18 highlighted spawn=right
    LG 140,0 40x10 border 1
      w1 141,1 38x8
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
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
     |                                              |  *                                              * 
     +----------------------------------------------+  ************************************************ 
                                                                                                        

                                            
     +------------------------------------+ 
     |                                    | 
     |                                    | 
     |                 w1                 | 
     |                                    | 
     |                                    | 
     |                                    | 
     +------------------------------------+
    ");

    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("LG".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let visiting = dome.snapshot();
    assert_snapshot!(visiting, @"
    focused none on LG
    workspaces: 0 on primary, 0 parked from DELL (visible), 0 on LG, 1 on LG (focused)
    primary 0,0 100x20 border 1
      w2 1,1 48x18
      w3 51,1 48x18
    LG 140,0 40x10 border 1
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                      w2                      |  |                      w3                      | 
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("primary".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("LG".into()),
        },
    });
    let before_missing = dome.snapshot();
    assert_snapshot!(before_missing, @"
    focused none on LG
    workspaces: 0 on primary (visible), 0 parked from DELL, 0 on LG, 1 on LG (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
    LG 140,0 40x10 border 1
                                                                                                        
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "3".into(),
            monitor: Some("DELL".into()),
        },
    });
    assert_eq!(dome.snapshot(), before_missing);
}

#[test]
fn add_monitor_sharing_device_name_returns_workspaces_parked_under_its_ranked_name() {
    let mut dome = TestDome::new("return {}");
    let first = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "7".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    let second = dome.add_monitor(monitor("DELL", [140, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Right,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.remove_monitor(first);
    let returning = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on DELL #2
    workspaces: 0 on primary (visible), 7 on DELL #1 (visible), 0 on DELL #2 (focused)
    primary 0,0 100x20 border 1
    DELL #1 100,0 40x10 border 1
      w0 101,1 38x8
    DELL #2 140,0 40x10 border 1
      w1 141,1 38x8 highlighted spawn=right
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        

                                            
     +------------------------------------+ 
     |                                    | 
     |                                    | 
     |                 w0                 | 
     |                                    | 
     |                                    | 
     |                                    | 
     +------------------------------------+ 
                                            

                                            
     ************************************** 
     *                                    * 
     *                                    * 
     *                 w1                 * 
     *                                    * 
     *                                    * 
     *                                    * 
     **************************************
    ");

    dome.remove_monitor(returning);
    dome.remove_monitor(second);
    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), 7 parked from DELL #1, 0 on DELL (visible)
    primary 0,0 100x20 border 1
    DELL 100,0 40x10 border 1
      w1 101,1 38x8
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        

                                            
     +------------------------------------+ 
     |                                    | 
     |                                    | 
     |                 w1                 | 
     |                                    | 
     |                                    | 
     |                                    | 
     +------------------------------------+
    ");
}

#[test]
fn add_monitor_gets_own_workspace_zero_and_names_separate_from_other_monitors() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w1"));
    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary, 1 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1
      w1 1,1 98x18 highlighted spawn=right
    DELL 100,0 40x10 border 1
                                                                                                        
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
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w3"));
    assert_snapshot!(dome.snapshot(), @"
    focused w3 on DELL
    workspaces: 0 on primary, 1 on primary (visible), 0 on DELL, 1 on DELL (focused)
    primary 0,0 100x20 border 1
      w1 1,1 98x18
    DELL 100,0 40x10 border 1
      w3 101,1 38x8 highlighted spawn=right
                                                                                                        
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
                                                                                                        

                                            
     ************************************** 
     *                                    * 
     *                                    * 
     *                 w3                 * 
     *                                    * 
     *                                    * 
     *                                    * 
     **************************************
    ");
}

#[test]
fn focus_monitor_by_direction_or_name_changes_focused_monitor() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.add_monitor(monitor("DELL", [100, 0, 20, 4]));
    dome.add_monitor(monitor("LG", [0, 20, 20, 4]));
    let on_primary = dome.snapshot();
    assert_snapshot!(on_primary, @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible), 0 on LG (visible)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
    LG 0,20 20x4 border 1
    DELL 100,0 20x4 border 1
                                                                                                        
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
        target: FocusTarget::Monitor {
            target: MonitorTarget::Right,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on DELL
    workspaces: 0 on primary (visible), 0 on DELL (focused), 0 on LG (visible)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
    LG 0,20 20x4 border 1
    DELL 100,0 20x4 border 1
                                                                                                        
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Left,
        },
    });
    assert_eq!(dome.snapshot(), on_primary);

    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Down,
        },
    });
    let on_lg = dome.snapshot();
    assert_snapshot!(on_lg, @"
    focused none on LG
    workspaces: 0 on primary (visible), 0 on DELL (visible), 0 on LG (focused)
    primary 0,0 100x20 border 1
      w0 1,1 98x18
    LG 0,20 20x4 border 1
    DELL 100,0 20x4 border 1
                                                                                                        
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Up,
        },
    });
    assert_eq!(dome.snapshot(), on_primary);

    for command in [
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name("LG".into()),
            },
        },
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name("LG".into()),
            },
        },
        Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Down,
            },
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), on_lg, "{command:?}");
    }
}

#[test]
fn move_to_monitor_by_direction_or_name_takes_window_and_keeps_focus_on_source() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    let before_move = dome.snapshot();
    for command in [
        Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Left,
            },
        },
        Action::Move {
            target: MoveTarget::Monitor {
                target: MonitorTarget::Name("primary".into()),
            },
        },
    ] {
        dome.run_action(command.clone());
        assert_eq!(dome.snapshot(), before_move, "{command:?}");
    }

    dome.run_action(Action::Move {
        target: MoveTarget::Monitor {
            target: MonitorTarget::Right,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
    DELL 100,0 40x10 border 1
      w1 101,1 38x8
                                                                                                        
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
                                                                                                        

                                            
     +------------------------------------+ 
     |                                    | 
     |                                    | 
     |                 w1                 | 
     |                                    | 
     |                                    | 
     |                                    | 
     +------------------------------------+
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    let empty_primary = dome.snapshot();
    assert_snapshot!(empty_primary, @"
    focused none on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1
    DELL 100,0 40x10 border 1
      w0 121,1 18x8
      w1 101,1 18x8
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        

                                            
     +----------------+  +----------------+ 
     |                |  |                | 
     |                |  |                | 
     |       w1       |  |       w0       | 
     |                |  |                | 
     |                |  |                | 
     |                |  |                | 
     +----------------+  +----------------+
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Monitor {
            target: MonitorTarget::Right,
        },
    });
    assert_eq!(dome.snapshot(), empty_primary);
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on DELL
    workspaces: 0 on primary (visible), 0 on DELL (focused)
    primary 0,0 100x20 border 1
    DELL 100,0 40x10 border 1
      w0 121,1 18x8 highlighted spawn=right
      w1 101,1 18x8
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        
                                                                                                        

                                            
     +----------------+  ****************** 
     |                |  *                * 
     |                |  *                * 
     |       w1       |  *       w0       * 
     |                |  *                * 
     |                |  *                * 
     |                |  *                * 
     +----------------+  ******************
    ");
}

#[test]
fn move_to_monitor_with_container_focused_takes_its_windows_and_leaves_floats() {
    let mut dome = TestDome::new("return {}");
    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.focus(w1);
    dome.run_action(Action::Focus {
        target: FocusTarget::Parent,
    });

    dome.run_action(Action::Move {
        target: MoveTarget::Monitor {
            target: MonitorTarget::Right,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1
      w2 67,0 33x20 float highlighted
    DELL 100,0 40x10 border 1
      w0 101,1 18x8
      w1 121,1 18x8
                                                                       *********************************
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *               w2              *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *                               *
                                                                       *********************************

                                            
     +----------------+  +----------------+ 
     |                |  |                | 
     |                |  |                | 
     |       w0       |  |       w1       | 
     |                |  |                | 
     |                |  |                | 
     |                |  |                | 
     +----------------+  +----------------+
    ");
}

#[test]
fn open_on_monitor_with_empty_work_area_produces_no_visible_placements() {
    let scene = |frame| {
        let mut dome = TestDome::new("return {}");
        dome.add_monitor(monitor("empty", frame));
        dome.run_action(Action::Focus {
            target: FocusTarget::Monitor {
                target: MonitorTarget::Name("empty".into()),
            },
        });
        for title in ["w0", "w1", "w2"] {
            dome.open_focused(window(title));
        }
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Layout,
        });
        dome.open_focused(window("w3"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Float,
        });
        dome.open_focused(window("w4"));
        dome.run_action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        });
        dome.snapshot()
    };
    assert_snapshot!(scene([100, 0, 0, 20]), @"
    focused none on empty
    workspaces: 0 on primary (visible), 0 on empty (focused)
    primary 0,0 100x20 border 1
    empty 100,0 0x20 border 1
    ");
    assert_snapshot!(scene([100, 0, 40, 0]), @"
    focused none on empty
    workspaces: 0 on primary (visible), 0 on empty (focused)
    primary 0,0 100x20 border 1
    empty 100,0 40x0 border 1
    ");
    assert_snapshot!(scene([100, 0, 0, 0]), @"
    focused none on empty
    workspaces: 0 on primary (visible), 0 on empty (focused)
    primary 0,0 100x20 border 1
    empty 100,0 0x0 border 1
    ");
}

#[test]
fn click_tab_switches_tab_on_any_monitor_and_ignores_gone_container() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    let removed_container = dome.tab_container(&["w0", "w1"]);
    dome.close(w1);
    let before_gone_container_click = dome.snapshot();
    dome.click_tab(removed_container, crate::Child::Window(w1));
    assert_eq!(dome.snapshot(), before_gone_container_click);

    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));
    dome.open_focused(window("w3"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Layout,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Left,
        },
    });
    dome.click_tab_index(dome.tab_container(&["w2", "w3"]), 0);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
    DELL 100,0 40x10 border 1
      w2 101,3 38x6
      container 100,0 40x10 tabbed active=0 titles=[w2, w3]
                                                                                                        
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
                                                                                                        

    +--------------------------------------+
    |       [w2]        |       w3         |
                                            
     +------------------------------------+ 
     |                                    | 
     |                 w2                 | 
     |                                    | 
     |                                    | 
     +------------------------------------+
    ");
}

#[test]
fn focus_workspace_shows_its_windows_and_hides_current_ones() {
    let mut dome = TestDome::new("return {}");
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
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w2 1,1 98x18 highlighted spawn=right
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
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
     *                                                                                                * 
     **************************************************************************************************
    ");

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    let on_zero = dome.snapshot();
    assert_snapshot!(on_zero, @"
    focused w1 on primary
    workspaces: 0 on primary (focused), 1 on primary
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_eq!(dome.snapshot(), on_zero);

    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("home"));
    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "work".into(),
            monitor: Some("DELL".into()),
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on DELL
    workspaces: 0 on primary (visible), work on DELL (focused)
    primary 0,0 100x20 border 1
      home 1,1 98x18
    DELL 100,0 40x10 border 1
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                              home                                              | 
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("editor"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: Some("primary".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "work".into(),
            monitor: Some("DELL".into()),
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused editor on DELL
    workspaces: 0 on primary (visible), work on DELL (focused)
    primary 0,0 100x20 border 1
      home 1,1 98x18
    DELL 100,0 40x10 border 1
      editor 101,1 38x8 highlighted spawn=right
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                              home                                              | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     +------------------------------------------------------------------------------------------------+ 
                                                                                                        

                                            
     ************************************** 
     *                                    * 
     *                                    * 
     *               editor               * 
     *                                    * 
     *                                    * 
     *                                    * 
     **************************************
    ");
}

#[test]
fn move_to_workspace_takes_focused_window_there_and_keeps_focus_on_source() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.open_focused(window("w1"));
    let w2 = dome.open_focused(window("w2"));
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

    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let empty_source = dome.snapshot();
    assert_snapshot!(empty_source, @"
    focused none on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
    ");
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_eq!(dome.snapshot(), empty_source);

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 68,1 31x18 highlighted spawn=right
      w1 34,1 32x18
      w2 1,1 31x18
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |              w2             |  |              w1              |  *              w0             * 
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
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(w2);
    let before_same_workspace_move = dome.snapshot();
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_eq!(dome.snapshot(), before_same_workspace_move);

    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w0 51,1 48x18 highlighted spawn=right
      w1 1,1 48x18
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                      w1                      |  *                      w0                      * 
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w2 on primary
    workspaces: 0 on primary (focused), 1 on primary
    primary 0,0 100x20 border 1
      w2 0,0 33x20 float highlighted
    *********************************                                                                   
    *                               *                                                                   
    *                               *                                                                   
    *                               *                                                                   
    *                               *                                                                   
    *                               *                                                                   
    *                               *                                                                   
    *                               *                                                                   
    *                               *                                                                   
    *               w2              *                                                                   
    *                               *                                                                   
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
}

#[test]
fn focus_window_on_hidden_workspace_switches_to_that_workspace() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w2"));

    dome.focus(w0);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 1 on primary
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(w1);
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused), 1 on primary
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
}

#[test]
fn update_monitor_refreshes_native_identity_on_visible_and_occupied_workspaces() {
    let mut dome = TestDome::new("return {}");
    let primary = crate::MonitorHandle::new(0);
    dome.update_monitor(
        primary,
        monitor("primary", [0, 0, 100, 20])
            .cg_display_id(42)
            .gdi_device(r"\\.\DISPLAY1"),
        None,
    );
    dome.open_focused(window("occupied"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    let state = dome.publish(dome.now()).state;
    let published_monitor = state
        .monitors
        .iter()
        .find(|monitor| monitor.handle == primary)
        .unwrap();
    assert_eq!(published_monitor.cg_display_id, Some(42));
    assert_eq!(
        published_monitor.gdi_device.as_deref(),
        Some(r"\\.\DISPLAY1")
    );
    assert!(
        state
            .workspaces
            .iter()
            .all(|workspace| workspace.monitor == primary)
    );

    dome.update_monitor(
        primary,
        monitor("primary", [0, 0, 100, 20])
            .cg_display_id(73)
            .gdi_device(r"\\.\DISPLAY5"),
        None,
    );
    let state = dome.publish(dome.now()).state;
    let published_monitor = state
        .monitors
        .iter()
        .find(|monitor| monitor.handle == primary)
        .unwrap();
    assert_eq!(published_monitor.cg_display_id, Some(73));
    assert_eq!(
        published_monitor.gdi_device.as_deref(),
        Some(r"\\.\DISPLAY5")
    );
    assert_eq!(state.workspaces.len(), 2);
    assert!(
        state
            .workspaces
            .iter()
            .all(|workspace| workspace.monitor == primary
                && workspace.attachment == crate::Attachment::Attached)
    );
    let occupied = state
        .workspaces
        .iter()
        .find(|workspace| workspace.name == "0")
        .unwrap();
    assert!(!occupied.members.is_empty());
    assert_ne!(occupied.id, state.focused_workspace);
    assert_ne!(occupied.id, published_monitor.active_workspace);
    let visible = state
        .workspaces
        .iter()
        .find(|workspace| workspace.name == "1")
        .unwrap();
    assert_eq!(visible.id, state.focused_workspace);
    assert_eq!(visible.id, published_monitor.active_workspace);
}

#[test]
fn query_workspaces_lists_each_visible_or_occupied_workspace() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w1"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Float,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "2".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w2"));
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "3".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.add_monitor(monitor("DELL", [100, 0, 20, 4]));
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 1 on primary, 2 on primary, 0 on DELL (visible)
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
    DELL 100,0 20x4 border 1
                                                                                                        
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
fn fullscreen_allows_toggle_transfer_and_workspace_switch() {
    let mut dome = TestDome::new("return {}");
    dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.set_fullscreen(w1);
    let fullscreen = dome.snapshot();
    assert_snapshot!(fullscreen, @"
    focused w1 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1 fullscreen w1
    DELL 100,0 40x10 border 1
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
    workspaces: 0 on primary (focused), 0 on DELL (visible)
    primary 0,0 100x20 border 1
      w0 1,1 48x18
      w1 51,1 48x18 highlighted spawn=right
    DELL 100,0 40x10 border 1
                                                                                                        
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
        target: ToggleTarget::Fullscreen,
    });
    assert_eq!(dome.snapshot(), fullscreen);

    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary, 0 on DELL (visible), 1 on primary (focused)
    primary 0,0 100x20 border 1
    DELL 100,0 40x10 border 1
    ");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    assert_eq!(dome.snapshot(), fullscreen);

    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "1".into(),
            monitor: None,
        },
    });
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused), 0 on DELL (visible), 1 on primary
    primary 0,0 100x20 border 1
      w0 1,1 98x18 highlighted spawn=right
    DELL 100,0 40x10 border 1
                                                                                                        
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
