use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::node::{Child, WindowId};
use crate::core::strategy::FocusedChild;

use super::PartitionTreeStrategy;

impl<U: crate::UnitKind> PartitionTreeStrategy<U> {
    pub(super) fn toggle_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        focused: FocusedChild,
        now: Instant,
    ) {
        match focused {
            FocusedChild::Fullscreen(window_id) => {
                let workspace = hub
                    .windows
                    .get(window_id)
                    .workspace()
                    .expect("non-minimized window has a workspace");
                if let Some(child) = self.exit_fullscreen(hub, window_id, now) {
                    hub.select(workspace, child, now);
                }
            }
            FocusedChild::Float(window_id) | FocusedChild::Tiling(Child::Window(window_id)) => {
                self.enter_fullscreen(hub, window_id, now)
            }
            FocusedChild::Tiling(Child::Container(_)) => {
                tracing::debug!(
                    operation = "toggle_fullscreen",
                    ?focused,
                    reason = "container_selected",
                    "Core fullscreen toggle rejected"
                );
            }
        }
    }

    pub(super) fn enter_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        now: Instant,
    ) {
        let ws_id = hub
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if state.fullscreen_windows.contains(window_id) {
            return;
        }
        if state.float_windows.detach(window_id).is_none() {
            self.detach_tiling_window_for_mode_change(hub, window_id, now);
        }
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.fullscreen_windows.attach(window_id);
    }

    pub(super) fn exit_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        now: Instant,
    ) -> Option<Child> {
        let ws_id = hub
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if !state.fullscreen_windows.detach(window_id) {
            return None;
        }
        let next = state.fullscreen_windows.topmost();
        self.attach_tiling_window(hub, window_id, ws_id, None, now);
        Some(next.map_or(Child::Window(window_id), Child::Window))
    }
}
