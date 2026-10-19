use crate::core::hub::HubAccess;
use crate::core::node::{Child, ContainerId, WindowId, WorkspaceId};
use crate::core::strategy::{FocusedChild, WorkspaceSelection};

use super::{MasterStrategy, PaneKind, WorkspaceState};

impl<U: crate::UnitKind> MasterStrategy<U> {
    pub(super) fn focused(&self, ws_id: WorkspaceId) -> Option<FocusedChild> {
        let state = self.workspaces.get(&ws_id)?;
        state
            .selection
            .focused(state.focused_window().map(Child::Window))
    }

    pub(super) fn focus_tiling(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId, id: WindowId) {
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.selection = WorkspaceSelection::Tiling;
        state.record_focus(id);
        self.scroll_into_view(hub, ws_id);
    }

    pub(super) fn focused_panes(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
    ) -> Option<FocusedPanes> {
        let (kind, idx) = self.focused_position(hub, ws_id)?;
        let (master_container, secondary_container) = {
            let state = self.workspaces.get(&ws_id).unwrap();
            (state.master.container, state.secondary.container)
        };
        Some(FocusedPanes {
            kind,
            idx,
            master_container,
            secondary_container,
            master_len: Self::pane_len(hub, master_container),
            stack_len: Self::pane_len(hub, secondary_container),
        })
    }

    pub(super) fn focused_position(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
    ) -> Option<(PaneKind, usize)> {
        let state = self.workspaces.get(&ws_id)?;
        let focus = state.focused_window()?;
        Some(Self::locate(
            hub,
            state.master.container,
            state.secondary.container,
            focus,
        ))
    }

    pub(super) fn last_focused_in(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        kind: PaneKind,
    ) -> WindowId {
        let state = self.workspaces.get(&ws_id).unwrap();
        let members = Self::pane_windows(hub, state.pane(kind).container);
        state
            .focus_history
            .iter()
            .find(|w| members.contains(w))
            .copied()
            .or_else(|| members.first().copied())
            .unwrap_or_else(|| panic!("last_focused_in called on empty {kind:?} pane"))
    }
}

pub(super) struct FocusedPanes {
    pub(super) kind: PaneKind,
    pub(super) idx: usize,
    pub(super) master_container: ContainerId,
    pub(super) secondary_container: ContainerId,
    pub(super) master_len: usize,
    pub(super) stack_len: usize,
}

impl<U: crate::UnitKind> WorkspaceState<U> {
    pub(super) fn focused_window(&self) -> Option<WindowId> {
        self.focus_history.first().copied()
    }

    pub(super) fn record_focus(&mut self, window_id: WindowId) {
        self.drop_from_history(window_id);
        self.focus_history.insert(0, window_id);
    }

    /// Appends as least recently focused, keeping `focus_history` set-equal to the
    /// panes without claiming focus. Idempotent, so a rebuild preserves order.
    pub(super) fn add_to_history(&mut self, window_id: WindowId) {
        if !self.focus_history.contains(&window_id) {
            self.focus_history.push(window_id);
        }
    }

    pub(super) fn drop_from_history(&mut self, window_id: WindowId) {
        if let Some(pos) = self.focus_history.iter().position(|&w| w == window_id) {
            self.focus_history.remove(pos);
        }
    }
}
