use crate::geometry::FractionalOffset;
use serde::Serialize;
use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::matcher::WindowMode;
use crate::core::node::{Child, ContainerId, Dimension, WindowId, WorkspaceId};
use crate::core::slot::SlotId;

use super::{MasterStrategy, WindowState, WorkspaceState};

impl<U: crate::UnitKind> MasterStrategy<U> {
    pub(super) fn attach_tiling_window(
        &mut self,
        hub: &mut HubAccess<U>,
        id: WindowId,
        ws_id: WorkspaceId,
        slot: Option<SlotId>,
        now: Instant,
    ) {
        self.track_window(hub, ws_id, id, now);
        self.sort_window_into_pane(hub, ws_id, id, slot);
        self.compute_placement(hub, ws_id);
    }

    pub(super) fn detach_tiling_window(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
    ) {
        self.window_states
            .remove(&id)
            .unwrap_or_else(|| panic!("master: detaching {id:?} but window_states has no entry"));
        self.remove_window(hub, ws_id, id);
        self.reconcile_master_count(hub, ws_id);
        self.compute_placement(hub, ws_id);
    }

    pub(super) fn push_unmatched_window(
        &self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
    ) {
        let state = self.workspaces.get(&ws_id).unwrap();
        let effective_count = state.master_count.unwrap_or(self.master_count);
        if Self::pane_len(hub, state.master.container) < effective_count {
            Self::push_to_pane(hub, state.master.container, id);
        } else {
            Self::push_to_pane(hub, state.secondary.container, id);
        }
    }

    pub(super) fn reconcile_master_count(&mut self, hub: &mut HubAccess<U>, ws_id: WorkspaceId) {
        let (effective_count, master, secondary) = {
            let Some(state) = self.workspaces.get(&ws_id) else {
                return;
            };
            (
                state.master_count.unwrap_or(self.master_count),
                state.master.container,
                state.secondary.container,
            )
        };

        while Self::pane_len(hub, master) < effective_count {
            let secondary_slots = &self.workspaces.get(&ws_id).unwrap().secondary.slots;
            let pos = hub
                .containers
                .get(secondary)
                .children()
                .iter()
                .position(|c| {
                    // A window that overflowed from master to secondary still holds its master
                    // slot. This filter accepts that window too.
                    matches!(c, Child::Window(w)
                    if hub.slots.held_slot(*w)
                        .filter(|&id| {
                            let slot = hub.slots.get(id);
                            slot.workspace == ws_id && matches!(slot.mode, WindowMode::Tiling)
                        })
                        .is_none_or(|s| !secondary_slots.contains(&s)))
                });
            let Some(pos) = pos else {
                break;
            };
            let wid = Self::remove_from_pane(hub, secondary, pos);
            Self::push_to_pane(hub, master, wid);
        }

        while Self::pane_len(hub, master) > effective_count {
            let Some(wid) = Self::pop_from_pane(hub, master) else {
                break;
            };
            Self::insert_into_pane(hub, secondary, 0, wid);
        }
    }

    pub(super) fn pane_windows(hub: &HubAccess<U>, container: ContainerId) -> Vec<WindowId> {
        hub.containers
            .get(container)
            .children()
            .iter()
            .filter_map(|c| match c {
                Child::Window(w) => Some(*w),
                Child::Container(_) => None,
            })
            .collect()
    }

    pub(super) fn pane_len(hub: &HubAccess<U>, container: ContainerId) -> usize {
        hub.containers.get(container).children().len()
    }

    pub(super) fn position_in_pane(
        hub: &HubAccess<U>,
        container: ContainerId,
        id: WindowId,
    ) -> Option<usize> {
        hub.containers
            .get(container)
            .children()
            .iter()
            .position(|c| matches!(c, Child::Window(w) if *w == id))
    }

    pub(super) fn push_to_pane(hub: &mut HubAccess<U>, container: ContainerId, id: WindowId) {
        hub.containers
            .get_mut(container)
            .children
            .push(Child::Window(id));
    }

    pub(super) fn insert_into_pane(
        hub: &mut HubAccess<U>,
        container: ContainerId,
        idx: usize,
        id: WindowId,
    ) {
        hub.containers
            .get_mut(container)
            .children
            .insert(idx, Child::Window(id));
    }

    pub(super) fn remove_from_pane(
        hub: &mut HubAccess<U>,
        container: ContainerId,
        idx: usize,
    ) -> WindowId {
        match hub.containers.get_mut(container).children.remove(idx) {
            Child::Window(w) => w,
            Child::Container(_) => unreachable!("master pane holds only windows"),
        }
    }

    pub(super) fn pop_from_pane(
        hub: &mut HubAccess<U>,
        container: ContainerId,
    ) -> Option<WindowId> {
        hub.containers
            .get_mut(container)
            .children
            .pop()
            .map(|c| match c {
                Child::Window(w) => w,
                Child::Container(_) => unreachable!("master pane holds only windows"),
            })
    }

    pub(super) fn locate(
        hub: &HubAccess<U>,
        master: ContainerId,
        secondary: ContainerId,
        id: WindowId,
    ) -> (PaneKind, usize) {
        if let Some(i) = Self::position_in_pane(hub, master, id) {
            return (PaneKind::Master, i);
        }
        let i = Self::position_in_pane(hub, secondary, id)
            .unwrap_or_else(|| panic!("window {id:?} is in neither master nor secondary pane"));
        (PaneKind::Secondary, i)
    }

    fn track_window(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
        now: Instant,
    ) {
        hub.windows.get_mut(id).set_workspace(Some(ws_id));
        self.window_states.insert(
            id,
            WindowState {
                dimension: Dimension::default(),
            },
        );
        self.workspaces.get_mut(&ws_id).unwrap();
        hub.register_window(ws_id, id, now);
    }

    fn remove_window(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        window_id: WindowId,
    ) -> FractionalOffset<U> {
        let (container, y_offset, idx) = {
            let state = self.workspaces.get(&ws_id).unwrap();
            let (kind, idx) = Self::locate(
                hub,
                state.master.container,
                state.secondary.container,
                window_id,
            );
            (state.pane(kind).container, state.pane(kind).y_offset, idx)
        };
        Self::remove_from_pane(hub, container, idx);

        y_offset
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::core) enum PaneDisplay {
    #[default]
    Tiling,
    Tabbed,
}

crate::config::lua::deserializer::string_enum!(
    PaneDisplay,
    "\"tiling\" or \"tabbed\"",
    "tiling" => PaneDisplay::Tiling,
    "tabbed" => PaneDisplay::Tabbed,
);

#[cfg(test)]
mod tests {
    use super::PaneDisplay;
    use crate::config::lua::deserializer::{FromLuaValue, LoadContext};

    #[test]
    fn display_accepts_tiling_and_tabbed_but_rejects_tiled() {
        let lua = mlua::Lua::new();
        let mut context = LoadContext::default();
        for (value, expected) in [
            ("tiling", PaneDisplay::Tiling),
            ("tabbed", PaneDisplay::Tabbed),
        ] {
            let value = mlua::Value::String(lua.create_string(value).unwrap());
            assert_eq!(
                PaneDisplay::from_lua_value(&value, &mut context).unwrap(),
                expected
            );
        }
        let tiled = mlua::Value::String(lua.create_string("tiled").unwrap());
        assert!(
            PaneDisplay::from_lua_value(&tiled, &mut context).is_err(),
            "the removed 'tiled' spelling must be rejected rather than converted"
        );
    }
}

/// One side of the master-stack split. Its window container never nests other containers.
#[derive(Debug)]
pub(super) struct Pane<U> {
    pub(super) container: ContainerId,
    pub(super) slots: Vec<SlotId>,
    pub(super) y_offset: FractionalOffset<U>,
    pub(super) display: PaneDisplay,
}

impl<U> Pane<U> {
    pub(super) fn new(container: ContainerId, slots: Vec<SlotId>, display: PaneDisplay) -> Self {
        Pane {
            container,
            slots,
            y_offset: FractionalOffset::ZERO,
            display,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaneKind {
    Master,
    Secondary,
}

impl<U: crate::UnitKind> WorkspaceState<U> {
    pub(super) fn pane(&self, kind: PaneKind) -> &Pane<U> {
        match kind {
            PaneKind::Master => &self.master,
            PaneKind::Secondary => &self.secondary,
        }
    }

    pub(super) fn pane_mut(&mut self, kind: PaneKind) -> &mut Pane<U> {
        match kind {
            PaneKind::Master => &mut self.master,
            PaneKind::Secondary => &mut self.secondary,
        }
    }
}
