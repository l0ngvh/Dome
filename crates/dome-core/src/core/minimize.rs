use tokio::time::Instant;

use crate::core::{Hub, WindowId, node::Child};

impl<U: crate::UnitKind> Hub<U> {
    pub(super) fn minimize_window(&mut self, window_id: WindowId, now: Instant) {
        let window = self.access.windows.get(window_id);
        if window.is_minimized() {
            return;
        }
        let prior_workspace = window
            .workspace()
            .expect("non-minimized window has a workspace");

        self.access
            .remove_focus_children(prior_workspace, &[Child::Window(window_id)], now);
        let prior_mode = self
            .strategies
            .for_workspace_mut(prior_workspace)
            .detach_window(&mut self.access, window_id, now);
        self.reveal_selection(prior_workspace);

        let w = self.access.windows.get_mut(window_id);
        w.set_minimized(true);
        w.set_workspace(None);
        self.minimized_windows.push((window_id, prior_mode));

        tracing::info!(%prior_workspace, %prior_mode, "Core window minimized");
    }

    pub(super) fn unminimize_window(&mut self, window_id: WindowId, now: Instant) {
        let Some(pos) = self
            .minimized_windows
            .iter()
            .position(|&(id, _)| id == window_id)
        else {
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
                now,
            );
        self.access
            .register_window(target_workspace, window_id, now);
        self.reveal_selection(target_workspace);
        tracing::info!(workspace = %target_workspace, %prior_mode, "Core window restored");
    }

    pub(super) fn is_minimized(&self, id: WindowId) -> bool {
        self.minimized_windows
            .iter()
            .any(|&(window, _)| window == id)
    }
}
