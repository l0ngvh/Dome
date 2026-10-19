use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::node::{Child, ContainerId, WindowId, WorkspaceId};
use crate::core::strategy::FocusedChild;

use super::{MasterStrategy, PaneKind};

impl<U: crate::UnitKind> MasterStrategy<U> {
    pub(super) fn focused(&self, hub: &HubAccess<U>, ws_id: WorkspaceId) -> Option<FocusedChild> {
        let child = hub.focus_state().workspace(ws_id).selected()?;
        match child {
            Child::Window(window)
                if self.workspaces[&ws_id].fullscreen_windows.contains(window) =>
            {
                Some(FocusedChild::Fullscreen(window))
            }
            Child::Window(window) if self.workspaces[&ws_id].float_windows.contains(window) => {
                Some(FocusedChild::Float(window))
            }
            child => Some(FocusedChild::Tiling(child)),
        }
    }

    pub(super) fn focus_tiling(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
        now: Instant,
    ) {
        hub.select(ws_id, Child::Window(id), now);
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
        let Child::Window(focus) = hub.focus_state().workspace(ws_id).selected()? else {
            return None;
        };
        let state = self.workspaces.get(&ws_id)?;
        if state.float_windows.contains(focus) || state.fullscreen_windows.contains(focus) {
            return None;
        }
        if let Some(index) = Self::position_in_pane(hub, state.master.container, focus) {
            return Some((PaneKind::Master, index));
        }
        Self::position_in_pane(hub, state.secondary.container, focus)
            .map(|index| (PaneKind::Secondary, index))
    }

    pub(super) fn last_focused_in(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        kind: PaneKind,
    ) -> WindowId {
        let state = self.workspaces.get(&ws_id).unwrap();
        let members = Self::pane_windows(hub, state.pane(kind).container);
        hub.focus_state()
            .workspace(ws_id)
            .last_window_in(&members)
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
