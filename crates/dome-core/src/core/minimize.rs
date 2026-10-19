use crate::core::{Hub, WindowId};

impl<U: crate::UnitKind> Hub<U> {
    #[tracing::instrument(skip(self))]
    pub fn minimize_window(&mut self, window_id: WindowId) {
        let window = self.access.windows.get(window_id);
        if window.is_minimized() {
            tracing::debug!(window_handle = %window.handle, %window_id, operation = "minimize", reason = "already_minimized", "Core observation ignored");
            return;
        }
        let prior_workspace = window
            .workspace()
            .expect("non-minimized window has a workspace");

        let prior_mode = self
            .strategies
            .for_workspace_mut(prior_workspace)
            .detach_window(&mut self.access, window_id);

        let w = self.access.windows.get_mut(window_id);
        w.set_minimized(true);
        w.set_workspace(None);
        self.minimized_windows.push((window_id, prior_mode));

        tracing::info!(window_handle = %self.window_handle(window_id), %window_id, operation = "minimize", %prior_workspace, workspace = ?self.access.windows.get(window_id).workspace(), ?prior_mode, minimized = true, "Core window minimized");
    }

    #[tracing::instrument(skip(self))]
    pub fn unminimize_window(&mut self, window_id: WindowId) {
        let Some(pos) = self
            .minimized_windows
            .iter()
            .position(|&(id, _)| id == window_id)
        else {
            tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, operation = "restore", reason = "not_minimized", "Core observation ignored");
            return;
        };
        let (_, prior_mode) = self.minimized_windows.remove(pos);

        let target_workspace = self.current_workspace();

        self.access.windows.get_mut(window_id).set_minimized(false);
        self.strategies
            .for_workspace_mut(target_workspace)
            .attach_window(
                &mut self.access,
                window_id,
                target_workspace,
                prior_mode,
                None,
            );
        tracing::info!(window_handle = %self.window_handle(window_id), %window_id, operation = "restore", prior_workspace = ?Option::<crate::core::WorkspaceId>::None, workspace = %target_workspace, ?prior_mode, minimized = false, "Core window restored");
    }

    pub(crate) fn is_minimized(&self, id: WindowId) -> bool {
        self.minimized_windows
            .iter()
            .any(|&(window, _)| window == id)
    }
}
