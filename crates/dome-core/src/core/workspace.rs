use tokio::time::Instant;

use crate::core::{
    Hub,
    allocator::Node,
    hub::SwitchProtection,
    node::{Child, MonitorId, PixelRect, WindowId, WorkspaceId},
};
use crate::publication::Attachment;

#[derive(Debug, Clone)]
pub(super) struct Workspace {
    pub(super) name: String,
    /// Always identifies a live monitor, even while the origin monitor is unplugged.
    pub(super) monitor: MonitorId,
    pub(super) attachment: Attachment,
}

impl Node for Workspace {
    type Id = WorkspaceId;
}

impl Workspace {
    pub(super) fn is_attached(&self) -> bool {
        matches!(self.attachment, Attachment::Attached)
    }

    pub(super) fn origin(&self) -> Option<&str> {
        match &self.attachment {
            Attachment::Attached => None,
            Attachment::Parked { origin } => Some(origin),
        }
    }

    fn new(name: String, monitor: MonitorId) -> Self {
        Self {
            name,
            monitor,
            attachment: Attachment::Attached,
        }
    }
}

impl<U: crate::UnitKind> Hub<U> {
    /// Switches to the workspace without protecting the result, so each caller
    /// protects it as the focus request it serves.
    #[tracing::instrument(skip(self))]
    pub(super) fn focus_workspace_with_id(&mut self, workspace_id: WorkspaceId) {
        let current_ws = self.current_workspace();
        if workspace_id == current_ws {
            self.unmanaged_selection = None;
            tracing::debug!(workspace = %workspace_id, operation = "focus_workspace", reason = "already_focused", "Core workspace focus unchanged");
            return;
        }
        let target_monitor = self.access.workspaces.get(workspace_id).monitor;
        let prior_workspace = self.access.monitors.get(target_monitor).active_workspace();
        tracing::info!(prior_focused_workspace = %current_ws, %prior_workspace, workspace = %workspace_id, monitor_handle = %self.access.monitors.get(target_monitor).handle, operation = "focus_workspace", "Core workspace focus changed");
        self.set_focused_monitor_context(target_monitor, SwitchProtection::Never);
        self.set_monitor_active_workspace_context(
            target_monitor,
            workspace_id,
            SwitchProtection::Never,
        );
        self.unmanaged_selection = None;
    }

    #[tracing::instrument(skip(self, now))]
    pub(super) fn focus_workspace(
        &mut self,
        name: &str,
        monitor: Option<&str>,
        now: Instant,
    ) -> bool {
        match monitor {
            None => {
                let ws_id = self.get_or_create_workspace_on(name, None);
                self.focus_workspace_with_id(ws_id);
            }
            Some(m) if let Some(mon) = self.monitor_id_by_selector(m) => {
                let ws_id = self.get_or_create_workspace_on(name, Some(mon));
                self.focus_workspace_with_id(ws_id);
            }
            Some(m) => {
                // A detached monitor selector brings that monitor's parked
                // workspace into view on the primary it parked onto, by pointing
                // the rental host's active workspace at it. No match means nothing
                // to do, because a workspace cannot be created on a monitor that
                // is gone.
                if let Some(ws_id) = self.parked_workspace_by_origin(name, m) {
                    let host = self.access.workspaces.get(ws_id).monitor;
                    let prior_workspace = self.access.monitors.get(host).active_workspace();
                    if prior_workspace != ws_id {
                        tracing::info!(%prior_workspace, workspace = %ws_id, monitor_handle = %self.access.monitors.get(host).handle, operation = "focus_workspace", reason = "visit_parked_workspace", "Core active workspace changed");
                    }
                    self.set_monitor_active_workspace_context(host, ws_id, SwitchProtection::Never);
                } else {
                    tracing::debug!(
                        workspace = name,
                        monitor = m,
                        operation = "focus_workspace",
                        reason = "unknown_monitor_or_workspace",
                        "Core workspace focus rejected"
                    );
                    return false;
                }
            }
        }
        self.unmanaged_selection = None;
        self.protect_focus_request(now);
        true
    }

    #[tracing::instrument(skip(self, now))]
    pub(super) fn move_focused_to_workspace(
        &mut self,
        target: &str,
        monitor: Option<&str>,
        now: Instant,
    ) {
        if let Some(id) = self.unmanaged_selection {
            tracing::debug!(window_handle = %self.window_handle(id), %id, membership = ?self.access.windows.get(id).membership, workspace = target, operation = "move_to_workspace", "Core workspace move skipped for unmanaged selection");
            return;
        }
        let current_ws = self.current_workspace();
        let target_ws = match monitor {
            None => Some(self.get_or_create_workspace_on(target, None)),
            Some(m) if let Some(mon) = self.monitor_id_by_selector(m) => {
                Some(self.get_or_create_workspace_on(target, Some(mon)))
            }
            // A detached monitor selector deposits into that monitor's parked
            // workspace, so the window travels back when the monitor returns. No
            // match means nothing to do, because there is nowhere to put it.
            Some(m) => self.parked_workspace_by_origin(target, m),
        };
        let Some(target_ws) = target_ws else {
            tracing::debug!(
                workspace = target,
                ?monitor,
                operation = "move_to_workspace",
                reason = "unknown_monitor_or_workspace",
                "Core workspace move rejected"
            );
            return;
        };
        self.move_focused_across_workspaces(current_ws, target_ws, now);
    }

    /// Creates each workspace that the layout file names under a connected monitor.
    pub(super) fn create_named_workspaces(&mut self) {
        let named: Vec<(MonitorId, String)> = self
            .access
            .preferred_layouts
            .entries()
            .filter_map(|(monitor, name, _)| {
                let monitor_id = self.monitor_id_by_disambiguated_name(monitor)?;
                Some((monitor_id, name.to_string()))
            })
            .collect();
        for (monitor_id, name) in named {
            self.get_or_create_workspace_on(&name, Some(monitor_id));
        }
    }

    /// Allocates a workspace on `monitor` and loads its layout entry, so no workspace exists
    /// without one.
    pub(super) fn create_workspace(&mut self, name: String, monitor: MonitorId) -> WorkspaceId {
        let ws_id = self
            .access
            .workspaces
            .allocate(Workspace::new(name, monitor));
        self.register_focus_workspace(ws_id);
        self.strategies.create_workspace(&mut self.access, ws_id);
        tracing::info!(workspace = %ws_id, name = %self.access.workspaces.get(ws_id).name, monitor_handle = %self.access.monitors.get(monitor).handle, operation = "create_workspace", "Core workspace created");
        ws_id
    }

    /// Expects the old strategy state and slots to be cleared.
    pub(super) fn rebuild_workspace(
        &mut self,
        ws_id: WorkspaceId,
        windows: Vec<(WindowId, PixelRect<U>)>,
        now: Instant,
    ) {
        let mut free_slots = self.strategies.create_workspace(&mut self.access, ws_id);
        for (window_id, border_box) in windows {
            let metadata = self.access.windows.get(window_id).require_metadata();
            let slot_position = free_slots.iter().position(|&id| {
                metadata.matches_window_matcher(&self.access.slots.get(id).matcher)
            });
            let slot = slot_position.map(|position| free_slots[position]);
            self.attach_window_to_layout(window_id, ws_id, border_box, slot, now);
            if let Some(position) = slot_position {
                free_slots.swap_remove(position);
            }
        }
    }

    /// Moves the focused child of `from` to `to`, preserving display mode for windows.
    #[tracing::instrument(skip(self, now))]
    pub(super) fn move_focused_across_workspaces(
        &mut self,
        from: WorkspaceId,
        to: WorkspaceId,
        now: Instant,
    ) {
        if from == to {
            tracing::debug!(workspace = %from, operation = "move_to_workspace", reason = "same_workspace", "Core workspace move ignored");
            return;
        }
        let Some(child) = self.access.focus_state().workspace(from).selected() else {
            tracing::debug!(prior_workspace = %from, workspace = %to, operation = "move_to_workspace", reason = "no_selection", "Core workspace move ignored");
            return;
        };
        // The whole subtree leaves in one step, so no window inside it becomes
        // the source's selection on the way out.
        let departing = self.access.children_dfs(child);
        self.access.remove_focus_children(from, &departing, now);
        match child {
            Child::Window(window_id) => {
                let mode = self.strategies.for_workspace_mut(from).detach_window(
                    &mut self.access,
                    window_id,
                    now,
                );
                self.strategies.for_workspace_mut(to).attach_window(
                    &mut self.access,
                    window_id,
                    to,
                    mode,
                    None,
                    now,
                );
                self.access.register_window(to, window_id, now);
                self.access.select(to, Child::Window(window_id), now);
                tracing::info!(window_handle = %self.window_handle(window_id), %window_id, prior_workspace = %from, workspace = %to, ?mode, operation = "move_to_workspace", "Core window moved to workspace");
            }
            Child::Container(container_id) => {
                tracing::info!(%container_id, prior_workspace = %from, workspace = %to, operation = "move_to_workspace", "Core container moved to workspace");
                self.strategies.for_workspace_mut(from).detach_container(
                    &mut self.access,
                    container_id,
                    from,
                    now,
                );
                let produced = self.strategies.for_workspace_mut(to).attach_container(
                    &mut self.access,
                    container_id,
                    to,
                    now,
                );
                self.access.select(to, produced, now);
            }
        }
        self.reveal_selection(from);
        self.reveal_selection(to);
    }

    /// Resolves an attached workspace only, even when a parked workspace has the same name.
    fn get_or_create_workspace_on(
        &mut self,
        name: &str,
        monitor: Option<MonitorId>,
    ) -> WorkspaceId {
        let target = monitor.unwrap_or(self.access.focused_monitor());
        if let Some(id) = self
            .access
            .workspaces
            .find(|w| w.name == name && w.monitor == target && w.is_attached())
        {
            return id;
        }
        self.create_workspace(name.to_string(), target)
    }

    fn parked_workspace_by_origin(&self, name: &str, origin: &str) -> Option<WorkspaceId> {
        self.access
            .workspaces
            .find(|w| w.name == name && w.origin() == Some(origin))
    }
}
