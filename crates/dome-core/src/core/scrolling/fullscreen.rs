use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::node::{Child, WindowId};
use crate::core::strategy::FocusedChild;

use super::ScrollingStrategy;

impl<U: crate::UnitKind> ScrollingStrategy<U> {
    pub(super) fn toggle_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        focused: FocusedChild,
        now: Instant,
    ) {
        match focused {
            FocusedChild::Fullscreen(id) => {
                let workspace = hub
                    .windows
                    .get(id)
                    .workspace()
                    .expect("non-minimized window has a workspace");
                if let Some(child) = self.exit_fullscreen(hub, id, now) {
                    hub.select(workspace, child, now);
                }
            }
            FocusedChild::Float(id) | FocusedChild::Tiling(Child::Window(id)) => {
                self.enter_fullscreen(hub, id, now)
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

    pub(super) fn enter_fullscreen(&mut self, hub: &mut HubAccess<U>, id: WindowId, now: Instant) {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if state.fullscreen_windows.contains(id) {
            return;
        }
        if state.float_windows.detach(id).is_none() {
            self.detach_tiling_window(hub, ws_id, id, now);
        }
        self.workspaces
            .get_mut(&ws_id)
            .unwrap()
            .fullscreen_windows
            .attach(id);
    }

    pub(super) fn exit_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        id: WindowId,
        now: Instant,
    ) -> Option<Child> {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if !state.fullscreen_windows.detach(id) {
            return None;
        }
        let next = state.fullscreen_windows.topmost();
        self.attach_tiling_window(hub, ws_id, id, None, now);
        Some(next.map_or(Child::Window(id), Child::Window))
    }
}
