use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::node::{Child, Direction, WindowId, WorkspaceId};
use crate::core::strategy::FocusedChild;

use super::ScrollingStrategy;

impl<U: crate::UnitKind> ScrollingStrategy<U> {
    pub(super) fn focused(&self, hub: &HubAccess<U>, ws_id: WorkspaceId) -> Option<FocusedChild> {
        let child = hub.focus_state().workspace(ws_id).selected()?;
        match child {
            Child::Window(window)
                if self.workspaces[&ws_id].fullscreen_windows.contains(window) =>
            {
                Some(FocusedChild::Fullscreen(window))
            }
            Child::Window(window) if self.workspaces[&ws_id].float_windows.contains(window) => {
                Some(FocusedChild::Float(window))
            }
            child => Some(FocusedChild::Tiling(child)),
        }
    }

    pub(super) fn focus_tiling(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
        now: Instant,
    ) {
        hub.select(ws_id, Child::Window(id), now);
        let columns = self.column_dimensions(hub, ws_id);
        self.scroll_into_view(hub, ws_id, &columns);
    }

    pub(super) fn focus_parent(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        now: Instant,
    ) {
        let Some(column) = self.focused_column_index(hub, ws_id) else {
            return;
        };
        let container = self.workspaces[&ws_id].columns[column].container;
        hub.select(ws_id, Child::Container(container), now);
    }

    pub(super) fn focus_direction(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        direction: Direction,
        forward: bool,
        now: Instant,
    ) {
        if direction == Direction::Vertical
            && matches!(
                hub.focus_state().workspace(ws_id).selected(),
                Some(Child::Container(_))
            )
        {
            return;
        }
        if self.reveal_hidden_part(hub, ws_id, direction, forward) {
            return;
        }
        let Some(column) = self.focused_column_index(hub, ws_id) else {
            return;
        };
        let target = match direction {
            Direction::Vertical => {
                let Some(target) = self.vertical_neighbor(hub, ws_id, column, forward) else {
                    return;
                };
                target
            }
            Direction::Horizontal => {
                let count = self.workspaces[&ws_id].columns.len();
                let target_column = match forward {
                    true if column + 1 < count => column + 1,
                    false if column > 0 => column - 1,
                    _ => return,
                };
                self.last_focused_in_column(hub, ws_id, target_column)
            }
        };
        self.focus_tiling(hub, ws_id, target, now);
    }

    pub(super) fn focused_column_index(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
    ) -> Option<usize> {
        match hub.focus_state().workspace(ws_id).selected()? {
            Child::Container(container) => self.workspaces[&ws_id]
                .columns
                .iter()
                .position(|column| column.container == container),
            Child::Window(window) => self.column_index_of(hub, ws_id, window),
        }
    }

    fn last_focused_in_column(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        column: usize,
    ) -> WindowId {
        let state = &self.workspaces[&ws_id];
        let members = Self::column_windows(hub, state.columns[column].container);
        hub.focus_state()
            .workspace(ws_id)
            .last_window_in(&members)
            .unwrap_or_else(|| {
                panic!("scrolling {ws_id}: focus history holds no window of column {column}")
            })
    }

    fn vertical_neighbor(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        column: usize,
        forward: bool,
    ) -> Option<WindowId> {
        let Child::Window(focus) = hub.focus_state().workspace(ws_id).selected()? else {
            return None;
        };
        let windows = Self::column_windows(hub, self.workspaces[&ws_id].columns[column].container);
        let row = windows.iter().position(|&window_id| window_id == focus)?;
        let target_row = if forward {
            row + 1
        } else {
            row.checked_sub(1)?
        };
        windows.get(target_row).copied()
    }
}
