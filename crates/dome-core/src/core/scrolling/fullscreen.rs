use crate::core::hub::HubAccess;
use crate::core::node::{Child, WindowId};
use crate::core::strategy::{FocusedChild, WorkspaceSelection};

use super::ScrollingStrategy;

impl<U: crate::UnitKind> ScrollingStrategy<U> {
    pub(super) fn toggle_fullscreen(&mut self, hub: &mut HubAccess<U>, focused: FocusedChild) {
        match focused {
            FocusedChild::Fullscreen(id) => self.exit_fullscreen(hub, id),
            FocusedChild::Float(id) | FocusedChild::Tiling(Child::Window(id)) => {
                self.enter_fullscreen(hub, id)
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

    pub(super) fn enter_fullscreen(&mut self, hub: &mut HubAccess<U>, id: WindowId) {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let selected = self
            .focused(ws_id)
            .is_some_and(|focused| focused.child() == Child::Window(id));
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if state.fullscreen_windows.contains(id) {
            return;
        }
        if state.float_windows.detach(id).is_none() {
            self.detach_tiling_window(hub, ws_id, id);
        }
        self.workspaces
            .get_mut(&ws_id)
            .unwrap()
            .fullscreen_windows
            .attach(id);
        if selected {
            let state = self.workspaces.get_mut(&ws_id).unwrap();
            state.selection =
                state
                    .selection
                    .replacement(Some(id), state.float_windows.topmost(), true);
        }
    }

    pub(super) fn exit_fullscreen(&mut self, hub: &mut HubAccess<U>, id: WindowId) {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if !state.fullscreen_windows.detach(id) {
            return;
        }
        self.attach_tiling_window(hub, ws_id, id, None);
        self.focus_tiling(hub, ws_id, id);
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if let Some(next) = state.fullscreen_windows.topmost() {
            state.selection = WorkspaceSelection::Fullscreen {
                window_id: next,
                prefer_float: false,
            };
        }
    }
}
