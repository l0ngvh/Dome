use crate::action::{Action, FocusTarget, MonitorTarget, MoveTarget, ToggleTarget};
use std::collections::BTreeSet;

use insta::assert_snapshot;

use crate::core::{FractionalLength, LimitObservation, LimitUpdate};
use crate::tests::fixtures::saved_layout::SavedLayout;
use crate::tests::fixtures::{TestDome, is_float, is_tiled, monitor, tiling_rectangle, window};
use crate::{
    MonitorHandle, PixelRect,
    publication::{MonitorLayout, WorkspaceEntry},
};

const HAND_WRITTEN: &str = "-- hand-written\nreturn {}\n";

const SAVED: &str = r#"---@type dome.Layout
return {
  ["desk"] = {
    ["count"] = {
      layout = "master",
      master_count = 3,
    },
    ["dev"] = {
      layout = "partition_tree",
      tree = { split = "horizontal", children = {
        { app = "Ghostty" },
        {
          { app = "Firefox", title = "docs" },
          { process = "slack.exe" },
        },
      } },
      float = {
        { title = "a\"b\\c" },
      },
      fullscreen = {
        { class = "Steam" },
      },
    },
    ["work"] = {
      layout = "master",
      master_ratio = 0.6,
      master_count = 2,
      master = { display = "tabbed", children = {
        { bundle_id = "com.editor" },
        { aumid = "Mail" },
      } },
      secondary = { display = "tiling", children = {
        { class = "Notes" },
      } },
    },
  },
  ["primary"] = {
    ["0"] = {
      layout = "partition_tree",
    },
  },
}
"#;

#[test]
fn master_pane_display_accepts_tiling_and_tabbed() {
    for (display, expected_tabs) in [("tiling", 0), ("tabbed", 1)] {
        let layout = format!(
            "return {{ primary = {{ ['0'] = {{ layout = 'master', master_count = 2, master = {{ display = '{display}', children = {{ {{ title = 'a' }}, {{ title = 'b' }} }} }} }} }} }}"
        );
        let mut dome = TestDome::with_layout("return { layout = 'master' }", &layout);
        dome.open_focused(window("a"));
        dome.open_focused(window("b"));
        let state = dome.published_state();
        let monitor = state
            .monitors
            .iter()
            .find(|monitor| monitor.handle == MonitorHandle::new(0))
            .unwrap();
        let MonitorLayout::Tiled {
            tabbed_containers, ..
        } = &monitor.layout
        else {
            panic!("master pane must publish a tiled monitor layout");
        };
        assert_eq!(tabbed_containers.len(), expected_tabs, "display={display}");
    }
}

#[test]
fn open_and_focus_matching_free_slot_places_window_on_slot_workspace() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { dev = { layout = "partition_tree", tree = { { title = "term" } } } } }"#,
    );
    dome.open_focused(window("w0"));
    dome.open_focused(window("term"));
    assert_snapshot!(dome.snapshot(), @"
    focused term on primary
    workspaces: 0 on primary, dev on primary (focused)
    primary 0,0 100x20 border 1
      term 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                              term                                              * 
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

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = {
            a = { layout = "partition_tree", tree = { { title = "term" } }, float = { { title = "chat" } } },
            b = { layout = "partition_tree", tree = { { title = "term" } }, fullscreen = { { title = "chat" } } },
        } }"#,
    );
    dome.open_focused(window("term").label("term-first"));
    dome.open_focused(window("term").label("term-second"));
    dome.open_focused(window("chat").label("chat-first").frame([10, 2, 30, 8]));
    dome.open_focused(window("chat").label("chat-second").frame([10, 2, 30, 8]));
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["a"] = {
          layout = "partition_tree",
          tree = { title = "term" },
          float = {
            { title = "chat" },
          },
        },
        ["b"] = {
          layout = "partition_tree",
          tree = { title = "term" },
          fullscreen = {
            { title = "chat" },
          },
        },
      },
    }
    "#);
}

#[test]
fn open_with_overlapping_matchers_fills_eligible_workspaces_and_reuses_closed_slots() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"local workspaces = {}
        for index = 1, 8 do
            workspaces["slot" .. index] = {
                layout = "partition_tree", tree = { { title = "/^term/" } },
            }
        end
        return { primary = workspaces }"#,
    );
    let mut available: BTreeSet<_> = (1..=8).map(|index| format!("slot{index}")).collect();
    let mut windows = Vec::new();
    for index in 1..=8 {
        let label = format!("original-{index}");
        let window = dome.open_focused(window("term").label(&label));
        let state = dome.publish(dome.now()).state;
        let routed = state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == state.windows[&window].workspace.unwrap())
            .unwrap();
        assert!(available.remove(&routed.name), "{}", routed.name);
        windows.push((window, routed.name.clone()));
    }
    for index in [5, 1] {
        dome.close(windows[index].0);
        available.insert(windows[index].1.clone());
    }
    for index in 1..=2 {
        let label = format!("replacement-{index}");
        let replacement = dome.open_focused(window("term-next").label(&label));
        let state = dome.publish(dome.now()).state;
        let routed = state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == state.windows[&replacement].workspace.unwrap())
            .unwrap();
        assert!(available.remove(&routed.name), "{}", routed.name);
    }
    assert!(available.is_empty());
}

#[test]
fn apply_layout_with_remote_holds_consumes_local_overlapping_slots() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { source = { layout = "partition_tree", tree = {
            { title = "term" }, { title = "term" }, { title = "term" }, { title = "term" },
        } } } }"#,
    );
    let mut held = Vec::new();
    for label in ["first", "second", "third"] {
        dome.advance_time(std::time::Duration::from_millis(500));
        held.push(dome.open_focused(window("term").label(label)));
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
    }
    dome.advance_time(std::time::Duration::from_millis(500));
    let float_only = dome.open_focused(window("float-only"));
    let fullscreen_only = dome.open_focused(window("fullscreen-only"));
    let replacement = r#"return { primary = {
        ["0"] = { layout = "partition_tree", tree = {
            { title = "/^term$/" }, { title = "term" }, { title = "term" },
            { title = "float-only" }, { title = "fullscreen-only" },
        }, float = { { title = "unused-float" } }, fullscreen = { { title = "unused-fullscreen" } } },
        source = { layout = "partition_tree", tree = { { title = "/.*/" } } },
    } }"#;
    for _ in 0..2 {
        dome.apply_layout(replacement);
        let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
        let mut available = BTreeSet::from([1, 21, 41]);
        for &window in &held {
            let rectangle = tiling_rectangle(&layout, window);
            assert!(available.remove(&rectangle.x().value()), "{layout:?}");
            assert_eq!(PixelRect::new(rectangle.x().value(), 1, 18, 18), rectangle);
        }
        assert_eq!(
            tiling_rectangle(&layout, float_only),
            PixelRect::new(61, 1, 18, 18)
        );
        assert_eq!(
            tiling_rectangle(&layout, fullscreen_only),
            PixelRect::new(81, 1, 18, 18)
        );
    }
}

#[test]
fn open_matching_no_slot_tiles_on_current_workspace() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return {
            primary = { dev = {
                layout = "partition_tree",
                tree = { { title = "term" } },
                float = { { title = "chat" } },
                fullscreen = { { title = "video" } },
            } },
            desktop = { desk = { layout = "partition_tree", float = { { title = "w0" } } } },
        }"#,
    );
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
fn set_fullscreen_on_float_slot_holder_keeps_slot_held() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { dev = { layout = "partition_tree", float = { { title = "chat" } } } } }"#,
    );
    let chat = dome.open(
        window("chat")
            .label("fullscreen-chat")
            .frame([10, 2, 30, 8]),
    );
    dome.set_fullscreen(chat);
    dome.focus(chat);
    assert_snapshot!(dome.snapshot(), @"
    focused fullscreen-chat on primary
    workspaces: dev on primary (focused)
    primary 0,0 100x20 border 1 fullscreen fullscreen-chat
    +--------------------------------------------------------------------------------------------------+
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                                                                                  |
    |                                          fullscreen-chat                                         |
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("chat").label("tiled-chat").frame([10, 2, 30, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused tiled-chat on primary
    workspaces: 0 on primary (focused), dev on primary
    primary 0,0 100x20 border 1
      tiled-chat 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                           tiled-chat                                           * 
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
fn open_matching_regex_matcher_routes_like_exact_match() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { dev = { layout = "partition_tree", float = { { title = "/^chat/" } } } } }"#,
    );
    let matching = dome.open_focused(window("chat-1").frame([10, 2, 30, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused chat-1 on primary
    workspaces: dev on primary (focused)
    primary 0,0 100x20 border 1
      chat-1 float highlighted
    ");
    dome.close(matching);
    dome.open_focused(window("my-chat").frame([50, 4, 30, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused my-chat on primary
    workspaces: dev on primary (focused)
    primary 0,0 100x20 border 1
      my-chat 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                             my-chat                                            * 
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
fn launch_with_layout_creates_named_workspaces_from_each_monitor_entry() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = {
            c = { layout = "partition_tree", tree = { { title = "wc" } } },
            b = { layout = "partition_tree", tree = { { title = "wb" } } },
            unknown = { layout = "unknown_strategy" },
            a = { layout = "partition_tree", tree = { { title = "wa" } } },
        } }"#,
    );
    dome.open_focused(window("wc"));
    assert_snapshot!(dome.snapshot(), @"
    focused wc on primary
    workspaces: c on primary (focused)
    primary 0,0 100x20 border 1
      wc 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               wc                                               * 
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
    dome.open_focused(window("wb"));
    assert_snapshot!(dome.snapshot(), @"
    focused wb on primary
    workspaces: b on primary (focused), c on primary
    primary 0,0 100x20 border 1
      wb 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               wb                                               * 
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
    dome.open_focused(window("wa"));
    assert_snapshot!(dome.snapshot(), @"
    focused wa on primary
    workspaces: a on primary (focused), b on primary, c on primary
    primary 0,0 100x20 border 1
      wa 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                               wa                                               * 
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

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = {
            m = { layout = "master" },
            p = { layout = "partition_tree" },
            s = { layout = "scrolling" },
            x = { layout = "grid" },
            missing = {},
            empty = { layout = "" },
        } }"#,
    );
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["m"] = {
          layout = "master",
        },
        ["p"] = {
          layout = "partition_tree",
        },
        ["s"] = {
          layout = "scrolling",
        },
      },
    }
    "#);

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return {
            primary = { ["1"] = { layout = "master" } },
            ["monitor-1"] = { ["1"] = { layout = "scrolling" } },
        }"#,
    );
    dome.add_monitor(monitor("monitor-1", [100, 0, 100, 20]));
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["monitor-1"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["1"] = {
          layout = "scrolling",
        },
      },
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["1"] = {
          layout = "master",
        },
      },
    }
    "#);

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"local shared = { ["1"] = { layout = "master" } }
        return { primary = shared, ["monitor-1"] = shared }"#,
    );
    dome.add_monitor(monitor("monitor-1", [100, 0, 100, 20]));
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["monitor-1"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["1"] = {
          layout = "master",
        },
      },
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["1"] = {
          layout = "master",
        },
      },
    }
    "#);
}

#[test]
fn apply_layout_resets_parked_workspace_from_origin_monitor_entry() {
    let mut dome = TestDome::new("return {}");
    let secondary = dome.add_monitor(monitor("monitor-1", [100, 0, 100, 20]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("monitor-1".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "work".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    dome.remove_monitor(secondary);
    dome.apply_layout(r#"return { ["monitor-1"] = { work = { layout = "master" } } }"#);
    assert_snapshot!(dome.snapshot(), @"
    focused none on primary
    workspaces: 0 on primary (focused), work parked from monitor-1
    primary 0,0 100x20 border 1
    ");
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["monitor-1"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["work"] = {
          layout = "master",
          master = { display = "tiling", children = {
            { title = "w0" },
          } },
        },
      },
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
      },
    }
    "#);
}

#[test]
fn apply_layout_naming_new_workspace_creates_it_with_working_matchers() {
    let mut dome = TestDome::new("return {}");
    dome.apply_layout(
        r#"return { primary = { dev = { layout = "partition_tree", float = { { title = "chat" } } } } }"#,
    );
    dome.open_focused(window("chat").frame([10, 2, 30, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused chat on primary
    workspaces: dev on primary (focused)
    primary 0,0 100x20 border 1
      chat float highlighted
    ");
}

#[test]
fn apply_layout_changing_float_matchers_tiles_old_matches_and_floats_new_matches() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = { layout = "partition_tree", float = { { title = "chat" } } } } }"#,
    );
    let chat = dome.open_focused(window("chat").frame([10, 2, 30, 8]));
    dome.open_focused(window("w1"));
    assert_snapshot!(dome.snapshot(), @"
    focused w1 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      chat float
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
    dome.apply_layout(
        r#"return { primary = { ["0"] = { layout = "partition_tree", float = { { title = "music" } } } } }"#,
    );
    let primary = MonitorHandle::new(0);
    let layout = dome.workspace_layout(primary, "0");
    assert!(is_tiled(&layout, chat), "{layout:?}");
    let music = dome.open_focused(window("music").frame([50, 4, 30, 8]));
    let layout = dome.workspace_layout(primary, "0");
    assert!(is_float(&layout, music), "{layout:?}");
    assert!(is_tiled(&layout, chat), "{layout:?}");
    dome.close(chat);
    let reopened = dome.open_focused(window("chat").label("chat-reopened").frame([10, 2, 30, 8]));
    let layout = dome.workspace_layout(primary, "0");
    assert!(is_tiled(&layout, reopened), "{layout:?}");
    assert!(is_float(&layout, music), "{layout:?}");
}

#[test]
fn close_slot_holder_frees_slot_for_next_matching_window() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { dev = { layout = "partition_tree", tree = { { title = "term" } }, float = { { title = "chat" } } } } }"#,
    );
    let term = dome.open_focused(window("term").label("term-first"));
    let chat = dome.open_focused(window("chat").label("chat-first").frame([10, 2, 30, 8]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.close(term);
    dome.close(chat);
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("term").label("term-next"));
    dome.open_focused(window("chat").label("chat-next").frame([10, 2, 30, 8]));
    assert_snapshot!(dome.snapshot(), @"
    focused chat-next on primary
    workspaces: dev on primary (focused)
    primary 0,0 100x20 border 1
      chat-next float highlighted
      term-next 1,1 98x18
                                                                                                        
     +------------------------------------------------------------------------------------------------+ 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                                                                                | 
     |                                            term-next                                           | 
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
fn open_matching_slot_held_by_live_window_tiles_on_current_workspace() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = {
            ["0"] = { layout = "partition_tree", float = { { title = "minimized" } }, fullscreen = { { title = "tiled" } } },
            dev = { layout = "partition_tree", tree = { { title = "moved" } }, float = { { title = "fullscreened" } } },
        } }"#,
    );
    let moved = dome.open_focused(window("moved").label("moved-first"));
    let fullscreened = dome.open_focused(
        window("fullscreened")
            .label("fullscreened-first")
            .frame([10, 2, 30, 8]),
    );
    let minimized = dome.open_focused(
        window("minimized")
            .label("minimized-first")
            .frame([10, 2, 30, 8]),
    );
    let tiled = dome.open_focused(window("tiled").label("tiled-first"));
    dome.focus(moved);
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "2".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.focus(fullscreened);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.minimize(minimized);
    dome.focus(tiled);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.reload("return {}");
    let dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.remove_monitor(dell);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("moved").label("moved-next"));
    dome.open_focused(window("fullscreened").label("fullscreened-next"));
    dome.open_focused(window("minimized").label("minimized-next"));
    dome.open_focused(window("tiled").label("tiled-next"));
    assert_snapshot!(dome.snapshot(), @r#"
    focused tiled-next on primary
    workspaces: 0 on primary (focused), dev on primary, 2 on primary
    minimized: minimized-first "minimized"
    primary 0,0 100x20 border 1
      fullscreened-next 41,1 18x18
      minimized-next 61,1 18x18
      moved-next 21,1 18x18
      tiled-first 1,1 18x18
      tiled-next 81,1 18x18 highlighted
                                                                                                        
     +----------------+  +----------------+  +----------------+  +----------------+  ****************** 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |   tiled-first  |  |   moved-next   |  |fullscreened-nex|  | minimized-next |  *   tiled-next   * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     |                |  |                |  |                |  |                |  *                * 
     +----------------+  +----------------+  +----------------+  +----------------+  ******************
    "#);

    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { dev = { layout = "partition_tree", tree = {
            split = "horizontal", children = {
                { { title = "fullscreen" } },
                { { title = "minimized" } },
            },
        } } } }"#,
    );
    dome.open_focused(window("anchor"));
    let fullscreen = dome.open_focused(window("fullscreen").label("fullscreen-holder"));
    let minimized = dome.open_focused(window("minimized").label("minimized-holder"));
    dome.focus(fullscreen);
    dome.run_action(Action::Toggle {
        target: ToggleTarget::Fullscreen,
    });
    dome.minimize(minimized);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "0".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("fullscreen").label("fullscreen-next"));
    dome.open_focused(window("minimized").label("minimized-next"));
    assert_snapshot!(dome.snapshot(), @r#"
    focused minimized-next on primary
    workspaces: 0 on primary (focused), dev on primary
    minimized: minimized-holder "minimized"
    primary 0,0 100x20 border 1
      anchor 1,1 31x18
      fullscreen-next 34,1 32x18
      minimized-next 68,1 31x18 highlighted
                                                                                                        
     +-----------------------------+  +------------------------------+  ******************************* 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |            anchor           |  |        fullscreen-next       |  *        minimized-next       * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     |                             |  |                              |  *                             * 
     +-----------------------------+  +------------------------------+  *******************************
    "#);
}

#[test]
fn move_to_workspace_with_free_matching_slot_takes_no_slot() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("term").label("term-moved"));
    dome.apply_layout(
        r#"return { primary = { dev = { layout = "partition_tree", tree = { { title = "term" } } } } }"#,
    );
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "dev".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("term").label("term-next"));
    assert_snapshot!(dome.snapshot(), @"
    focused term-next on primary
    workspaces: dev on primary (focused)
    primary 0,0 100x20 border 1
      term-moved 1,1 48x18
      term-next 51,1 48x18 highlighted
                                                                                                        
     +----------------------------------------------+  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                  term-moved                  |  *                   term-next                  * 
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
fn apply_layout_rematches_moved_window_holding_slot_elsewhere() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { a = { layout = "partition_tree", tree = { { title = "w" } } } } }"#,
    );
    let w = dome.open_focused(window("w"));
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
    let v = dome.open_focused(window("v"));
    let u = dome.open_focused(window("u"));
    dome.apply_layout(r#"return { primary = {
        ["0"] = { layout = "partition_tree", tree = { { title = "u" }, { title = "w" }, { title = "v" } } },
        a = { layout = "partition_tree", tree = { { title = "w" } } },
    } }"#);
    let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
    assert_eq!(
        [u, w, v].map(|window| tiling_rectangle(&layout, window)),
        [
            PixelRect::new(1, 1, 31, 18),
            PixelRect::new(34, 1, 32, 18),
            PixelRect::new(68, 1, 31, 18),
        ]
    );
}

#[test]
fn apply_layout_replaces_slots_on_every_workspace() {
    let initial = r#"return { primary = {
        a = { layout = "partition_tree", tree = { { title = "old-tiled-a" } },
              float = { { title = "old-float-a" } }, fullscreen = { { title = "old-fullscreen-a" } } },
        b = { layout = "partition_tree", tree = { { title = "old-tiled-b" } },
              float = { { title = "old-float-b" } }, fullscreen = { { title = "old-fullscreen-b" } } },
    } }"#;
    let mut dome = TestDome::with_layout("return {}", initial);
    dome.apply_layout(&initial.replace("old-", "new-"));
    for workspace in ["a", "b"] {
        for mode in ["tiled", "float", "fullscreen"] {
            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "parking".into(),
                    monitor: None,
                },
            });
            dome.advance_time(std::time::Duration::from_millis(500));
            let unmatched = dome.open_focused(window(&format!("old-{mode}-{workspace}")));
            let state = dome.publish(dome.now()).state;
            let unmatched_workspace = state
                .workspaces
                .iter()
                .find(|candidate| candidate.id == state.windows[&unmatched].workspace.unwrap())
                .unwrap();
            assert_eq!(unmatched_workspace.name, "parking");

            let routed = dome.open_focused(window(&format!("new-{mode}-{workspace}")));
            let state = dome.publish(dome.now()).state;
            let routed_workspace = state
                .workspaces
                .iter()
                .find(|candidate| candidate.id == state.windows[&routed].workspace.unwrap())
                .unwrap();
            assert_eq!(routed_workspace.name, workspace);
        }
    }
}

#[test]
fn apply_layout_after_cross_monitor_move_rematches_holds() {
    for (source, target) in [("primary", "second"), ("second", "primary")] {
        let initial = r#"return { SOURCE = { ["0"] = {
            layout = "partition_tree", tree = { { title = "moving" } },
        } } }"#
            .replace("SOURCE", source);
        let mut dome = TestDome::with_layout("return {}", &initial);
        dome.add_monitor(monitor("second", [100, 0, 100, 20]));
        let moving = dome.open_focused(window("moving").label("original"));
        dome.run_action(Action::Move {
            target: MoveTarget::Workspace {
                name: "0".into(),
                monitor: Some(target.into()),
            },
        });
        let replacement = r#"return {
            primary = { ["0"] = {
                layout = "partition_tree", tree = { { title = "moving" } },
            } },
            second = { ["0"] = {
                layout = "partition_tree", tree = { { title = "moving" } },
            } },
        }"#;
        dome.apply_layout(replacement);
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "parking".into(),
                monitor: Some("primary".into()),
            },
        });
        dome.advance_time(std::time::Duration::from_millis(500));
        let source_next = dome.open_focused(window("moving").label("source-next"));
        let state = dome.publish(dome.now()).state;
        let routed = state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == state.windows[&source_next].workspace.unwrap())
            .unwrap();
        assert_eq!(
            (
                routed.name.as_str(),
                state
                    .monitors
                    .iter()
                    .find(|monitor| monitor.handle == routed.monitor)
                    .unwrap()
                    .unique_name
                    .as_str(),
            ),
            ("0", source)
        );

        dome.close(moving);
        let target_next = dome.open_focused(window("moving").label("target-next"));
        let state = dome.publish(dome.now()).state;
        let routed = state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == state.windows[&target_next].workspace.unwrap())
            .unwrap();
        assert_eq!(
            (
                routed.name.as_str(),
                state
                    .monitors
                    .iter()
                    .find(|monitor| monitor.handle == routed.monitor)
                    .unwrap()
                    .unique_name
                    .as_str(),
            ),
            ("0", target)
        );

        dome.minimize(target_next);
        dome.reload("return {}");
        dome.apply_layout(replacement);
        let after_reset = dome.open_focused(window("moving").label("target-after-reset"));
        let state = dome.publish(dome.now()).state;
        let routed = state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == state.windows[&after_reset].workspace.unwrap())
            .unwrap();
        assert_eq!(
            (
                routed.name.as_str(),
                state
                    .monitors
                    .iter()
                    .find(|monitor| monitor.handle == routed.monitor)
                    .unwrap()
                    .unique_name
                    .as_str(),
            ),
            ("0", target)
        );
        assert!(state.windows[&target_next].minimized);

        dome.unminimize(target_next);
        dome.close(target_next);
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "parking".into(),
                monitor: Some("primary".into()),
            },
        });
        dome.advance_time(std::time::Duration::from_millis(500));
        let unmatched = dome.open_focused(window("moving").label("unmatched"));
        let state = dome.publish(dome.now()).state;
        let routed = state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == state.windows[&unmatched].workspace.unwrap())
            .unwrap();
        assert_eq!(routed.name, "parking");
    }
}

#[test]
fn save_layout_writes_every_workspace_including_empty_ones() {
    let mut dome = TestDome::with_layout("return {}", HAND_WRITTEN);
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "c".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "b".into(),
            monitor: None,
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "a".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    let source = dome.save_layout();
    let saved = SavedLayout::parse(&source);
    for workspace in ["0", "a", "b", "c"] {
        assert!(saved.has_workspace("primary", workspace), "{source}");
    }
    assert!(source.contains("tree = { title = \"w0\" }"), "{source}");
}

#[test]
fn save_two_window_frames_move_apply_saved_source_and_observe_reset_frames() {
    let mut dome = TestDome::new("return {}");
    dome.open_focused(window("w0"));
    dome.advance_time(std::time::Duration::from_millis(500));
    let focused_before = dome.open_focused(window("w1"));
    let before = dome.snapshot();
    let saved = dome.save_layout();
    dome.run_action(Action::Move {
        target: MoveTarget::Left,
    });
    assert_ne!(dome.snapshot(), before);
    dome.apply_layout(&saved);
    dome.focus(focused_before);
    assert_eq!(dome.snapshot(), before);
}

#[test]
fn save_layout_writes_disconnected_monitor_entries_under_their_monitor() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { desktop = {
            ["9"] = { layout = "master", master_count = 3, float = { {} } },
            reading = { layout = "scrolling", columns = {
                { title = "single" },
                { children = { { title = "top" }, { title = "bottom" } } },
            } },
        } }"#,
    );
    let other = dome.add_monitor(monitor("monitor-1", [100, 0, 100, 20]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("monitor-1".into()),
        },
    });
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "work".into(),
            monitor: None,
        },
    });
    dome.open_focused(window("w0"));
    dome.remove_monitor(other);
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["desktop"] = {
        ["9"] = {
          layout = "master",
          master_count = 3,
          float = {
            {},
          },
        },
        ["reading"] = {
          layout = "scrolling",
          columns = {
            { title = "single" },
            { children = {
              { title = "top" },
              { title = "bottom" },
            } },
          },
        },
      },
      ["monitor-1"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["work"] = {
          layout = "partition_tree",
          tree = { title = "w0" },
        },
      },
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
      },
    }
    "#);
}

#[test]
fn add_monitor_after_repeated_remove_creates_no_extra_workspace_zero() {
    let mut dome = TestDome::new("return {}");
    let mut dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    dome.run_action(Action::Focus {
        target: FocusTarget::Monitor {
            target: MonitorTarget::Name("DELL".into()),
        },
    });
    dome.open_focused(window("w0"));
    for _ in 0..3 {
        dome.remove_monitor(dell);
        dell = dome.add_monitor(monitor("DELL", [100, 0, 40, 10]));
    }
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["DELL"] = {
        ["0"] = {
          layout = "partition_tree",
          tree = { title = "w0" },
        },
      },
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
      },
    }
    "#);
}

#[test]
fn focus_window_on_hidden_workspace_keeps_empty_origin_workspace() {
    let mut dome = TestDome::new("return {}");
    let w0 = dome.open_focused(window("w0"));
    dome.run_action(Action::Move {
        target: MoveTarget::Workspace {
            name: "2".into(),
            monitor: None,
        },
    });
    dome.focus(w0);
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["2"] = {
          layout = "partition_tree",
          tree = { title = "w0" },
        },
      },
    }
    "#);
}

#[test]
fn save_layout_writes_file_that_loads_back_unchanged() {
    let mut dome = TestDome::with_layout("return {}", SAVED);
    assert_eq!(dome.save_layout(), SAVED);

    let title = "a\u{1}2b\u{1f}5c\nline\rreturn\ttab";
    let mut dome = TestDome::new("return {}");
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "dev".into(),
            monitor: None,
        },
    });
    dome.open_focused(window(title).label("control-title"));
    let saved = dome.save_layout();
    assert_snapshot!(saved, @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
        },
        ["dev"] = {
          layout = "partition_tree",
          tree = { title = "a\0012b\0315c\nline\rreturn\ttab" },
        },
      },
    }
    "#);

    let mut dome = TestDome::with_layout("return {}", &saved);
    dome.open_focused(window(title).label("control-title"));
    assert_snapshot!(dome.snapshot(), @"
    focused control-title on primary
    workspaces: dev on primary (focused)
    primary 0,0 100x20 border 1
      control-title 1,1 98x18 highlighted
                                                                                                        
     ************************************************************************************************** 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                                                                                * 
     *                                          control-title                                         * 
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
fn reload_with_new_default_strategy_reaches_only_new_workspaces() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["1"] = { layout = "master" } } }"#,
    );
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
    dome.open_focused(window("w4"));
    dome.reload("return { layout = 'scrolling', scrolling = { column_width = '40%' } }");
    assert_snapshot!(dome.snapshot(), @"
    focused w4 on primary
    workspaces: 0 on primary, 1 on primary (focused)
    primary 0,0 100x20 border 1
      w2 1,1 48x18
      w3 51,1 48x8
      w4 51,11 48x8 highlighted
                                                                                                        
     +----------------------------------------------+  +----------------------------------------------+ 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                      w3                      | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  |                                              | 
     |                                              |  +----------------------------------------------+ 
     |                      w2                      |                                                   
     |                                              |                                                   
     |                                              |  ************************************************ 
     |                                              |  *                                              * 
     |                                              |  *                                              * 
     |                                              |  *                      w4                      * 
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
    focused w1 on primary
    workspaces: 0 on primary (focused), 1 on primary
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
    dome.run_action(Action::Focus {
        target: FocusTarget::Workspace {
            name: "2".into(),
            monitor: None,
        },
    });
    dome.advance_time(std::time::Duration::from_millis(500));
    dome.open_focused(window("w5"));
    dome.open_focused(window("w6"));
    assert_snapshot!(dome.snapshot(), @"
    focused w6 on primary
    workspaces: 0 on primary, 1 on primary, 2 on primary (focused)
    primary 0,0 100x20 border 1
      w5 11,1 38x18
      w6 51,1 38x18 highlighted
                                                                                                        
               +------------------------------------+  **************************************           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                                    |  *                                    *           
               |                 w5                 |  *                 w6                 *           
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
    assert_snapshot!(dome.save_layout(), @r#"
    ---@type dome.Layout
    return {
      ["primary"] = {
        ["0"] = {
          layout = "partition_tree",
          tree = { split = "tabbed", children = {
            { title = "w0" },
            { title = "w1" },
          } },
        },
        ["1"] = {
          layout = "master",
          master = { display = "tiling", children = {
            { title = "w2" },
          } },
          secondary = { display = "tiling", children = {
            { title = "w3" },
            { title = "w4" },
          } },
        },
        ["2"] = {
          layout = "scrolling",
          columns = {
            { width = "40%", children = {
              { title = "w5" },
            } },
            { width = "40%", children = {
              { title = "w6" },
            } },
          },
        },
      },
    }
    "#);
}

#[test]
fn apply_layout_rematches_all_modes_and_holds_slots_in_current_workspace() {
    for source in ["partition_tree", "master", "scrolling"] {
        for target in ["partition_tree", "master", "scrolling"] {
            let initial = format!(
                r#"return {{ primary = {{ ["0"] = {{ layout = "{source}",
                    float = {{ {{ title = "to-tiling" }}, {{ title = "to-fullscreen" }},
                              {{ title = "fallback-float" }}, {{ title = "stay-float" }} }},
                    fullscreen = {{ {{ title = "fullscreen-to-float" }},
                                   {{ title = "fallback-fullscreen" }} }},
                }} }} }}"#
            );
            let mut dome = TestDome::with_layout("return {}", &initial);
            let titles = [
                "to-float",
                "to-tiling",
                "to-fullscreen",
                "fullscreen-to-float",
                "fallback-float",
                "fallback-fullscreen",
                "stay-float",
            ];
            let windows: Vec<_> = titles
                .iter()
                .map(|title| dome.open_focused(window(title).frame([10, 2, 30, 8])))
                .collect();
            let tiling = match target {
                "partition_tree" => r#"tree = { { title = "to-tiling" } },"#,
                "master" => r#"master = { { title = "to-tiling" } },"#,
                "scrolling" => r#"columns = { { children = { { title = "to-tiling" } } } },"#,
                _ => unreachable!(),
            };
            let replacement = format!(
                r#"return {{ primary = {{ ["0"] = {{ layout = "{target}", {tiling}
                    float = {{ {{ title = "to-float" }}, {{ title = "fullscreen-to-float" }},
                              {{ title = "stay-float" }} }},
                    fullscreen = {{ {{ title = "to-fullscreen" }} }},
                }}, remote = {{ layout = "{target}",
                    fullscreen = {{ {{ title = "fallback-float" }}, {{ title = "fallback-fullscreen" }} }},
                }} }} }}"#
            );
            dome.apply_layout(&replacement);
            let live = SavedLayout::parse(&dome.save_layout());
            let floats: BTreeSet<_> = live.titles("primary", "0", "float").into_iter().collect();
            assert_eq!(
                floats,
                BTreeSet::from(["to-float", "fullscreen-to-float", "stay-float"].map(String::from)),
                "{source} -> {target}"
            );
            assert_eq!(live.titles("primary", "0", "fullscreen"), ["to-fullscreen"]);
            assert_eq!(
                dome.workspace_fullscreen(MonitorHandle::new(0), "0"),
                Some(windows[2])
            );
            assert!(live.titles("primary", "remote", "fullscreen").is_empty());

            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "parking".into(),
                    monitor: None,
                },
            });
            dome.advance_time(std::time::Duration::from_millis(500));
            let duplicate =
                dome.open_focused(window("to-fullscreen").label("fullscreen-duplicate"));
            let state = dome.publish(dome.now()).state;
            assert_eq!(
                state
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == state.windows[&duplicate].workspace.unwrap())
                    .unwrap()
                    .name,
                "parking"
            );
            dome.close(windows[2]);
            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".into(),
                    monitor: None,
                },
            });
            for index in [1, 4, 5] {
                dome.advance_time(std::time::Duration::from_millis(500));
                dome.focus(windows[index]);
                let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
                assert!(is_tiled(&layout, windows[index]), "{layout:?}");
            }
            let layout = dome.workspace_layout(MonitorHandle::new(0), "0");
            assert!(is_float(&layout, windows[6]), "{layout:?}");
            for index in [0, 1, 3, 6] {
                dome.run_action(Action::Focus {
                    target: FocusTarget::Workspace {
                        name: "parking".into(),
                        monitor: None,
                    },
                });
                dome.advance_time(std::time::Duration::from_millis(500));
                let duplicate =
                    dome.open_focused(window(titles[index]).label(&format!("duplicate-{index}")));
                let state = dome.publish(dome.now()).state;
                assert_eq!(
                    state
                        .workspaces
                        .iter()
                        .find(|workspace| {
                            workspace.id == state.windows[&duplicate].workspace.unwrap()
                        })
                        .unwrap()
                        .name,
                    "parking"
                );
                dome.set_title(windows[index], &format!("retained-{index}"));
                dome.close(windows[index]);
                let replacement_window =
                    dome.open_focused(window(titles[index]).label(&format!("replacement-{index}")));
                let state = dome.publish(dome.now()).state;
                assert_eq!(
                    state
                        .workspaces
                        .iter()
                        .find(|workspace| {
                            workspace.id == state.windows[&replacement_window].workspace.unwrap()
                        })
                        .unwrap()
                        .name,
                    "0"
                );
            }
        }
    }
}

#[test]
fn apply_layout_overlapping_modes_fill_each_matching_slot() {
    for (strategy, tiling) in [
        ("partition_tree", r#"tree = { { title = "term" } },"#),
        ("master", r#"master = { { title = "term" } },"#),
        (
            "scrolling",
            r#"column_width = '100%', columns = { { children = { { title = "term" } } } },"#,
        ),
    ] {
        for application_count in [1, 2] {
            let mut dome = TestDome::new("return {}");
            let windows = ["first", "second", "third"].map(|label| {
                let id = dome.open_focused(window("term").label(label));
                dome.set_fullscreen(id);
                id
            });
            let replacement = format!(
                r#"return {{ primary = {{ ["0"] = {{
                layout = "{strategy}", {tiling}
                float = {{ {{ title = "term" }} }},
                fullscreen = {{ {{ title = "term" }} }},
            }} }} }}"#
            );
            for _ in 0..application_count {
                dome.apply_layout(&replacement);
            }
            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "parking".into(),
                    monitor: None,
                },
            });
            let next = dome.open_focused(window("term").label("next"));
            let state = dome.publish(dome.now()).state;
            assert_eq!(
                state
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == state.windows[&next].workspace.unwrap())
                    .unwrap()
                    .name,
                "parking"
            );
            dome.run_action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".into(),
                    monitor: None,
                },
            });
            dome.update_monitor(
                crate::MonitorHandle::new(0),
                monitor("primary", [0, 0, 120, 30]),
                None,
            );

            let primary = MonitorHandle::new(0);
            let Some(fullscreen) = dome.workspace_fullscreen(primary, "0") else {
                panic!("{strategy}, apply {application_count}: no fullscreen window");
            };
            assert!(windows.contains(&fullscreen), "{fullscreen:?}");
            dome.close(fullscreen);

            let layout = dome.workspace_layout(primary, "0");
            let [first, second] = &layout[..] else {
                panic!("{layout:?}");
            };
            let (float, tile) = match (&first.1, &second.1) {
                (WorkspaceEntry::Float { .. }, WorkspaceEntry::Tiling { .. }) => {
                    (first.0, second.0)
                }
                (WorkspaceEntry::Tiling { .. }, WorkspaceEntry::Float { .. }) => {
                    (second.0, first.0)
                }
                _ => panic!("{layout:?}"),
            };
            let remaining: BTreeSet<_> = windows
                .into_iter()
                .filter(|window| *window != fullscreen)
                .collect();
            assert_eq!(remaining, BTreeSet::from([float, tile]), "{layout:?}");
            assert_eq!(
                tiling_rectangle(&layout, tile),
                PixelRect::new(1, 1, 118, 28)
            );
            dome.close(float);

            let layout = dome.workspace_layout(primary, "0");
            assert_eq!(layout.len(), 1, "{layout:?}");
            assert_eq!(
                tiling_rectangle(&layout, tile),
                PixelRect::new(1, 1, 118, 28)
            );
        }
    }
}

#[test]
fn apply_layout_floats_matched_windows_on_an_unfocused_visible_workspace() {
    for strategy in ["partition_tree", "master", "scrolling"] {
        let mut dome = TestDome::new("return {}");
        let second = dome.add_monitor(monitor("second", [100, 30, 100, 20]));
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "0".into(),
                monitor: Some("second".into()),
            },
        });
        dome.apply_layout(&format!(
            r#"return {{ second = {{ ["0"] = {{ layout = "{strategy}",
            fullscreen = {{ {{ title = "fullscreen" }} }},
        }} }} }}"#
        ));
        let tiled = dome.open_focused(window("tiled"));
        let fullscreen = dome.open_focused(window("fullscreen"));
        dome.run_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "elsewhere".into(),
                monitor: Some("primary".into()),
            },
        });
        dome.apply_layout(&format!(
            r#"return {{ second = {{ ["0"] = {{ layout = "{strategy}",
            float = {{ {{ title = "tiled" }}, {{ title = "fullscreen" }} }},
        }} }} }}"#
        ));
        dome.focus(tiled);
        let layout = dome.workspace_layout(second, "0");
        assert!(is_float(&layout, tiled), "{layout:?}");
        assert!(is_float(&layout, fullscreen), "{layout:?}");
    }
}

#[test]
fn apply_layout_switching_strategy_preserves_window_constraints() {
    let mut dome = TestDome::with_layout(
        "return {}",
        r#"return { primary = { ["0"] = {
            layout = "partition_tree",
            float = { { title = "f" } },
            fullscreen = { { title = "fs" } },
        } } }"#,
    );
    dome.open_focused(window("w0"));
    let w1 = dome.open_focused(window("w1"));
    dome.open_focused(window("w2"));
    dome.set_constraint(
        w1,
        LimitObservation {
            max_width: LimitUpdate::Set(FractionalLength::new(40.0)),
            ..Default::default()
        },
    );
    let float_window = dome.open_focused(window("f").frame([10, 2, 30, 8]));
    let fullscreen = dome.open_focused(window("fs"));
    dome.apply_layout(
        r#"return { primary = { ["0"] = { layout = "master",
        master = { { title = "w0" } },
        secondary = { { title = "w1" }, { title = "w2" } },
        float = { { title = "f" } }, fullscreen = { { title = "fs" } },
    } } }"#,
    );
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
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
    dome.close(fullscreen);
    assert_snapshot!(dome.snapshot(), @"
    focused w0 on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f float
      w0 1,1 48x18 highlighted
      w1 55,1 40x8
      w2 51,11 48x8
                                                                                                        
     ************************************************      +--------------------------------------+     
     *                                              *      |                                      |     
     *                                              *      |                                      |     
     *                                              *      |                  w1                  |     
     *                                              *      |                                      |     
     *                                              *      |                                      |     
     *                                              *      |                                      |     
     *                                              *      +--------------------------------------+     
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
    dome.apply_layout(
        r#"return { primary = { ["0"] = { layout = "partition_tree",
        tree = { { title = "w0" }, { title = "w1" }, { title = "w2" } },
        float = { { title = "f" } },
    } } }"#,
    );
    dome.focus(float_window);
    assert_snapshot!(dome.snapshot(), @"
    focused f on primary
    workspaces: 0 on primary (focused)
    primary 0,0 100x20 border 1
      f float highlighted
      w0 1,1 31x18
      w1 34,1 32x18
      w2 68,1 31x18
                                                                                                        
     +-----------------------------+  +------------------------------+  +-----------------------------+ 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |              w0             |  |              w1              |  |              w2             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     |                             |  |                              |  |                             | 
     +-----------------------------+  +------------------------------+  +-----------------------------+
    ");
}
