use tokio::time::Instant;

use crate::core::node::LayoutMembership;
use crate::core::{Hub, WindowId, node::Child};

impl<U: crate::UnitKind> Hub<U> {
    #[tracing::instrument(skip(self, now))]
    pub(super) fn minimize_window(&mut self, window_id: WindowId, now: Instant) {
        let window = self.access.windows.get(window_id);
        if window.is_minimized() {
            tracing::debug!(window_handle = %window.handle, %window_id, operation = "minimize", reason = "already_minimized", "Core observation ignored");
            return;
        }

        let (prior_workspace, resume) = match window.membership {
            LayoutMembership::Unmanaged => (None, None),
            LayoutMembership::Attached { workspace } => {
                self.access
                    .remove_focus_children(workspace, &[Child::Window(window_id)], now);
                let mode = self.strategies.for_workspace_mut(workspace).detach_window(
                    &mut self.access,
                    window_id,
                    now,
                );
                self.reveal_selection(workspace);
                (Some(workspace), Some(mode))
            }
            LayoutMembership::Minimized { .. } => unreachable!(),
        };
        self.access.windows.get_mut(window_id).membership = LayoutMembership::Minimized { resume };
        if self.unmanaged_selection == Some(window_id) {
            self.unmanaged_selection = None;
        }

        tracing::info!(window_handle = %self.window_handle(window_id), %window_id, operation = "minimize", ?prior_workspace, ?resume, minimized = true, "Core window minimized");
    }

    #[tracing::instrument(skip(self, now))]
    pub(super) fn unminimize_window(&mut self, window_id: WindowId, now: Instant) {
        let LayoutMembership::Minimized { resume } = self.access.windows.get(window_id).membership
        else {
            tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, operation = "restore", reason = "not_minimized", "Core observation ignored");
            return;
        };

        let Some(prior_mode) = resume else {
            self.access.windows.get_mut(window_id).membership = LayoutMembership::Unmanaged;
            tracing::info!(window_handle = %self.window_handle(window_id), %window_id, operation = "restore", workspace = ?Option::<crate::core::WorkspaceId>::None, minimized = false, "Core unmanaged window restored");
            return;
        };

        let target_workspace = self.current_workspace();
        self.access.windows.get_mut(window_id).membership = LayoutMembership::Attached {
            workspace: target_workspace,
        };
        self.strategies
            .for_workspace_mut(target_workspace)
            .attach_window(
                &mut self.access,
                window_id,
                target_workspace,
                prior_mode,
                None,
                now,
            );
        self.access
            .register_window(target_workspace, window_id, now);
        self.reveal_selection(target_workspace);
        tracing::info!(window_handle = %self.window_handle(window_id), %window_id, operation = "restore", workspace = %target_workspace, ?prior_mode, minimized = false, "Core window restored");
    }

    pub(super) fn is_minimized(&self, id: WindowId) -> bool {
        self.access.windows.get(id).is_minimized()
    }
}
