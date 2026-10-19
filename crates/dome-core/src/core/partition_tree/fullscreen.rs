use crate::core::hub::HubAccess;
use crate::core::node::{Child, WindowId};
use crate::core::strategy::{FocusedChild, WorkspaceSelection};

use super::PartitionTreeStrategy;

impl<U: crate::UnitKind> PartitionTreeStrategy<U> {
    pub(super) fn toggle_fullscreen(&mut self, hub: &mut HubAccess<U>, focused: FocusedChild) {
        match focused {
            FocusedChild::Fullscreen(window_id) => self.exit_fullscreen(hub, window_id),
            FocusedChild::Float(window_id) | FocusedChild::Tiling(Child::Window(window_id)) => {
                self.enter_fullscreen(hub, window_id)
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

    pub(super) fn enter_fullscreen(&mut self, hub: &mut HubAccess<U>, window_id: WindowId) {
        let ws_id = hub
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let selected = self
            .focused(ws_id)
            .is_some_and(|focused| focused.child() == Child::Window(window_id));
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if state.fullscreen_windows.contains(window_id) {
            return;
        }
        if state.float_windows.detach(window_id).is_none() {
            self.detach_tiling_window(hub, window_id);
        }
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.fullscreen_windows.attach(window_id);
        if selected {
            let state = self.workspaces.get_mut(&ws_id).unwrap();
            state.selection =
                state
                    .selection
                    .replacement(Some(window_id), state.float_windows.topmost(), true);
        }
    }

    pub(super) fn exit_fullscreen(&mut self, hub: &mut HubAccess<U>, window_id: WindowId) {
        let ws_id = hub
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if !state.fullscreen_windows.detach(window_id) {
            return;
        }
        self.attach_tiling_window(hub, window_id, ws_id, None);
        self.focus_tiling(hub, ws_id, Child::Window(window_id));
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if let Some(next) = state.fullscreen_windows.topmost() {
            state.selection = WorkspaceSelection::Fullscreen {
                window_id: next,
                prefer_float: false,
            };
        }
    }
}
