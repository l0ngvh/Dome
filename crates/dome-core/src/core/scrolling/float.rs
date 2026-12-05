use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::node::{Child, PixelRect, WindowId, WorkspaceId};
use crate::core::strategy::{FocusedChild, translate};

use super::ScrollingStrategy;

impl<U: crate::UnitKind> ScrollingStrategy<U> {
    pub(super) fn tile_border_box(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
    ) -> PixelRect<U> {
        let state = &self.workspaces[&ws_id];
        let column = self
            .column_index_of(hub, ws_id, id)
            .expect("a tiling window sits in a column");
        translate(
            self.window_states[&id].dimension,
            state.x_offset,
            state.columns[column].y_offset,
            state.work_area.x(),
            state.work_area.y(),
        )
    }

    pub(super) fn toggle_float(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        focused: FocusedChild,
        now: Instant,
    ) {
        match focused {
            FocusedChild::Tiling(Child::Window(id)) => {
                // The window starts floating at its tiled border box, taken before the detach
                // can scroll the view.
                let border_box = self.tile_border_box(hub, ws_id, id);
                self.detach_tiling_window(hub, ws_id, id, now);
                let floats = &mut self.workspaces.get_mut(&ws_id).unwrap().float_windows;
                floats.attach(id, border_box);
                floats.focus(id);
            }
            FocusedChild::Float(id) => {
                let floats = &mut self.workspaces.get_mut(&ws_id).unwrap().float_windows;
                floats.detach(id);
                self.attach_tiling_window(hub, ws_id, id, None, now);
                self.focus_tiling(hub, ws_id, id, now);
            }
            FocusedChild::Tiling(Child::Container(_)) | FocusedChild::Fullscreen(_) => {
                tracing::debug!(operation = "toggle_float", workspace = %ws_id, ?focused, reason = "selection_not_toggleable", "Core float toggle rejected");
            }
        }
    }
}
