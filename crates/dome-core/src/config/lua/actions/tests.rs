use super::{LUA_TILING_ACTIONS, TilingActionDescriptor};
use crate::action::{
    Action, FocusTarget, MasterTarget, MonitorTarget, MoveTarget, TabDirection, ToggleTarget,
};
use crate::core::TilingAction;

#[test]
fn tiling_descriptors_map_every_lua_name_to_its_action() {
    let expected = expected_actions();
    assert_eq!(LUA_TILING_ACTIONS.len(), expected.len());

    for ((name, descriptor), (expected_name, expected_action)) in
        LUA_TILING_ACTIONS.iter().zip(expected)
    {
        let action = match descriptor {
            TilingActionDescriptor::Fixed(action) => action.clone(),
            TilingActionDescriptor::Named(make) => make("argument".to_owned()),
        };
        assert_eq!(*name, expected_name);
        assert_eq!(
            TilingAction::from_action(&action),
            TilingAction::from_action(&expected_action),
            "{name}",
        );
    }
}

#[rustfmt::skip]
fn expected_actions() -> [(&'static str, Action); 32] {
    [
        ("focus_left", Action::Focus { target: FocusTarget::Left }),
        ("focus_right", Action::Focus { target: FocusTarget::Right }),
        ("focus_up", Action::Focus { target: FocusTarget::Up }),
        ("focus_down", Action::Focus { target: FocusTarget::Down }),
        ("focus_parent", Action::Focus { target: FocusTarget::Parent }),
        ("focus_tab_next", Action::Focus { target: FocusTarget::Tab { direction: TabDirection::Next } }),
        ("focus_tab_prev", Action::Focus { target: FocusTarget::Tab { direction: TabDirection::Prev } }),
        ("focus_monitor_left", Action::Focus { target: FocusTarget::Monitor { target: MonitorTarget::Left } }),
        ("focus_monitor_right", Action::Focus { target: FocusTarget::Monitor { target: MonitorTarget::Right } }),
        ("focus_monitor_up", Action::Focus { target: FocusTarget::Monitor { target: MonitorTarget::Up } }),
        ("focus_monitor_down", Action::Focus { target: FocusTarget::Monitor { target: MonitorTarget::Down } }),
        ("move_left", Action::Move { target: MoveTarget::Left }),
        ("move_right", Action::Move { target: MoveTarget::Right }),
        ("move_up", Action::Move { target: MoveTarget::Up }),
        ("move_down", Action::Move { target: MoveTarget::Down }),
        ("move_to_monitor_left", Action::Move { target: MoveTarget::Monitor { target: MonitorTarget::Left } }),
        ("move_to_monitor_right", Action::Move { target: MoveTarget::Monitor { target: MonitorTarget::Right } }),
        ("move_to_monitor_up", Action::Move { target: MoveTarget::Monitor { target: MonitorTarget::Up } }),
        ("move_to_monitor_down", Action::Move { target: MoveTarget::Monitor { target: MonitorTarget::Down } }),
        ("toggle_split", Action::Toggle { target: ToggleTarget::Spawn }),
        ("rotate", Action::Toggle { target: ToggleTarget::Direction }),
        ("toggle_tabbed", Action::Toggle { target: ToggleTarget::Layout }),
        ("toggle_float", Action::Toggle { target: ToggleTarget::Float }),
        ("toggle_fullscreen", Action::Toggle { target: ToggleTarget::Fullscreen }),
        ("grow", Action::Grow),
        ("shrink", Action::Shrink),
        ("increase_master_count", Action::Master { target: MasterTarget::More }),
        ("decrease_master_count", Action::Master { target: MasterTarget::Fewer }),
        ("focus_workspace", Action::Focus { target: FocusTarget::Workspace { name: "argument".to_owned(), monitor: None } }),
        ("move_to_workspace", Action::Move { target: MoveTarget::Workspace { name: "argument".to_owned(), monitor: None } }),
        ("focus_monitor", Action::Focus { target: FocusTarget::Monitor { target: MonitorTarget::Name("argument".to_owned()) } }),
        ("move_to_monitor", Action::Move { target: MoveTarget::Monitor { target: MonitorTarget::Name("argument".to_owned()) } }),
    ]
}
