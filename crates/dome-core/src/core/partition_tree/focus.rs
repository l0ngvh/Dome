use crate::core::hub::HubAccess;
use crate::core::node::{Child, ContainerId, WindowId, WorkspaceId};
use crate::core::strategy::{FocusedChild, WorkspaceSelection};

use super::{Parent, PartitionTreeStrategy, WorkspaceTilingState};

impl<U: crate::UnitKind> PartitionTreeStrategy<U> {
    pub(super) fn focused(&self, ws_id: WorkspaceId) -> Option<FocusedChild> {
        let state = self.workspaces.get(&ws_id)?;
        state.selection.focused(state.focused_tiling)
    }

    pub(super) fn focused_child_in(&self, ws_id: WorkspaceId) -> Option<Child> {
        self.workspaces.get(&ws_id).and_then(|s| s.focused_tiling)
    }

    pub(super) fn focus_tiling(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        child: Child,
    ) {
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.selection = WorkspaceSelection::Tiling;
        self.set_focus(hub, child);
    }

    pub(super) fn set_focus(&mut self, hub: &HubAccess<U>, child: Child) {
        let path: Vec<_> = self.ancestors_of(child).collect();
        for (walk_pos, parent_id) in &path {
            if self.tiling_containers.get(parent_id).unwrap().is_tabbed {
                self.set_active_tab_to_child(hub, *parent_id, *walk_pos);
            }
        }
        let ws_child = match path.last() {
            Some((_, last_pid)) => Child::Container(*last_pid),
            None => child,
        };
        let Parent::Workspace(ws) = self.parent(ws_child) else {
            panic!("set_focus: top of ancestor path has no workspace parent");
        };
        let state = self.workspaces.get_mut(&ws).unwrap();
        state.focused_tiling = Some(child);
        if let Child::Window(wid) = child {
            state.record_focus(wid);
        }
    }

    pub(super) fn focus_target_in(&self, hub: &HubAccess<U>, subtree: Child) -> Child {
        let Child::Container(cid) = subtree else {
            return subtree;
        };
        let ws = hub.containers.get(cid).workspace;
        let wid = self
            .last_focused_window_in(ws, cid)
            .expect("focus history covers every window of an in-tree subtree");
        Child::Window(wid)
    }

    fn last_focused_window_in(&self, ws: WorkspaceId, subtree: ContainerId) -> Option<WindowId> {
        let history = &self.workspaces.get(&ws)?.focus_history;
        history.iter().copied().find(|&wid| {
            self.ancestors_of(Child::Window(wid))
                .any(|(_, pid)| pid == subtree)
        })
    }
}

impl<U: crate::UnitKind> WorkspaceTilingState<U> {
    pub(super) fn record_focus(&mut self, window_id: WindowId) {
        self.drop_from_history(window_id);
        self.focus_history.insert(0, window_id);
    }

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
