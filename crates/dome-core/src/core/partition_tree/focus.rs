use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::node::{Child, WindowId, WorkspaceId};
use crate::core::strategy::FocusedChild;

use super::{Parent, PartitionTreeStrategy};

impl<U: crate::UnitKind> PartitionTreeStrategy<U> {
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

    pub(super) fn focused_child_in(&self, hub: &HubAccess<U>, ws_id: WorkspaceId) -> Option<Child> {
        match self.focused(hub, ws_id)? {
            FocusedChild::Tiling(child) => Some(child),
            FocusedChild::Float(_) | FocusedChild::Fullscreen(_) => None,
        }
    }

    pub(super) fn focus_tiling(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        child: Child,
        now: Instant,
    ) {
        hub.select(ws_id, child, now);
        self.reveal_tiling_focus(hub, child);
    }

    pub(super) fn reveal_tiling_focus(&mut self, hub: &HubAccess<U>, child: Child) {
        if !match child {
            Child::Window(window) => self.tiling_windows.contains_key(&window),
            Child::Container(container) => self.tiling_containers.contains_key(&container),
        } {
            return;
        }
        let mut current = child;
        let mut path = Vec::new();
        for _ in crate::core::bounded_loop() {
            let parent = match current {
                Child::Window(window) => self.tiling_windows.get(&window).map(|data| data.parent),
                Child::Container(container) => self
                    .tiling_containers
                    .get(&container)
                    .map(|data| data.parent),
            };
            match parent {
                Some(Parent::Container(parent)) => {
                    path.push((current, parent));
                    current = Child::Container(parent);
                }
                Some(Parent::Workspace(_)) => break,
                None => return,
            }
        }
        for (walk_pos, parent_id) in &path {
            if self.tiling_containers.get(parent_id).unwrap().is_tabbed {
                self.set_active_tab_to_child(hub, *parent_id, *walk_pos);
            }
        }
    }

    pub(super) fn focus_target_in(&self, hub: &HubAccess<U>, subtree: Child) -> Child {
        let Child::Container(container) = subtree else {
            return subtree;
        };
        let workspace = hub.containers.get(container).workspace;
        let members: Vec<WindowId> = hub
            .children_dfs(subtree)
            .into_iter()
            .filter_map(|child| match child {
                Child::Window(window) => Some(window),
                Child::Container(_) => None,
            })
            .collect();
        Child::Window(
            hub.focus_state()
                .workspace(workspace)
                .last_window_in(&members)
                .expect("focus history covers every window of an in-tree subtree"),
        )
    }
}
