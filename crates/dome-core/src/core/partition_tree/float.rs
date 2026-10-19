use crate::core::hub::HubAccess;
use crate::core::node::{Child, PixelRect, WindowId, WorkspaceId};
use crate::core::strategy::{FocusedChild, WorkspaceSelection, translate};
use crate::geometry::FractionalOffset;

use super::PartitionTreeStrategy;

impl<U: crate::UnitKind> PartitionTreeStrategy<U> {
    pub(super) fn tile_border_box(&self, ws_id: WorkspaceId, window_id: WindowId) -> PixelRect<U> {
        let work_area = self.workspaces.get(&ws_id).unwrap().work_area;
        let dimension = self.tiling_windows.get(&window_id).unwrap().dimension;
        translate(
            dimension,
            FractionalOffset::ZERO,
            FractionalOffset::ZERO,
            work_area.x(),
            work_area.y(),
        )
    }

    pub(super) fn toggle_float(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        focused: FocusedChild,
    ) {
        match focused {
            FocusedChild::Tiling(Child::Window(window_id)) => {
                // Read before the detach, which drops the tile's dimension.
                let border_box = self.tile_border_box(ws_id, window_id);
                self.detach_tiling_window(hub, window_id);
                let floats = &mut self.workspaces.get_mut(&ws_id).unwrap().float_windows;
                floats.attach(window_id, border_box);
                floats.focus(window_id);
                self.workspaces.get_mut(&ws_id).unwrap().selection =
                    WorkspaceSelection::Float(window_id);
            }
            FocusedChild::Float(window_id) => {
                let floats = &mut self.workspaces.get_mut(&ws_id).unwrap().float_windows;
                floats.detach(window_id);
                self.attach_tiling_window(hub, window_id, ws_id, None);
                self.focus_tiling(hub, ws_id, Child::Window(window_id));
            }
            FocusedChild::Tiling(Child::Container(_)) | FocusedChild::Fullscreen(_) => {
                tracing::debug!(operation = "toggle_float", workspace = %ws_id, ?focused, reason = "selection_not_toggleable", "Core float toggle rejected");
            }
        }
    }
}
