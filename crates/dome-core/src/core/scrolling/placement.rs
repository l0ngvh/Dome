use crate::core::{
    ContainerPlacement, Dimension, Direction, FractionalLength, PixelRect, TilingWindowPlacement,
    hub::HubAccess,
    node::{Constraints, ContainerId, WindowId, WorkspaceId},
    strategy::{
        apply_max_constraint, distribute_space, tighter_max, translate, window_constraints,
    },
};
use crate::geometry::{FractionalCoordinate, FractionalOffset};

use super::ScrollingStrategy;

impl<U: crate::UnitKind> ScrollingStrategy<U> {
    pub(super) fn compute_placement(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId) {
        let Some(state) = self.workspaces.get(&ws_id) else {
            return;
        };
        let usable_h = FractionalLength::from_pixels(state.work_area.height());
        let containers: Vec<ContainerId> = state.columns.iter().map(|c| c.container).collect();
        let rects = self.column_dimensions(hub, ws_id);
        for (container, rect) in containers.into_iter().zip(&rects) {
            let windows = Self::column_windows(hub, container);
            let constraints: Vec<Constraints<U>> = windows
                .iter()
                .map(|&window_id| self.effective_constraints(hub, ws_id, window_id))
                .collect();
            let heights: Vec<FractionalLength<U>> = self
                .window_heights(hub, ws_id, &windows, usable_h)
                .into_iter()
                .zip(&constraints)
                .map(|(share, c)| apply_max_constraint(c.max_height, share).0)
                .collect();
            // The windows stay together, so the height a capped window frees is split between
            // the top and the bottom of the column.
            let stack_h: FractionalLength<U> = heights.iter().copied().sum();
            let mut y = rect.y + ((rect.height - stack_h) / 2.0).max(FractionalOffset::ZERO);
            for ((window_id, c), height) in windows.into_iter().zip(&constraints).zip(heights) {
                let (width, x_offset) = apply_max_constraint(c.max_width, rect.width);
                let dimension = Dimension::new(rect.x + x_offset, y, width, height);
                let window_state = self.window_states.get_mut(&window_id).unwrap();
                if window_state.dimension != dimension {
                    tracing::debug!(window_handle = %hub.windows.get(window_id).handle, %window_id, workspace = %ws_id, prior_dimension = ?window_state.dimension, ?dimension, operation = "compute_placement", layout = "scrolling", "Core workspace geometry changed");
                }
                window_state.dimension = dimension;
                y += height;
            }
        }
        self.clamp_scroll(ws_id, &rects);
        self.scroll_into_view(hub, ws_id, &rects);
    }

    /// Each window's share of the column height, top to bottom, with maximum heights ignored.
    /// The windows share the height equally, except that a window with a larger minimum keeps
    /// its minimum.
    pub(super) fn window_heights(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        windows: &[WindowId],
        usable_h: FractionalLength<U>,
    ) -> Vec<FractionalLength<U>> {
        let constraints: Vec<(FractionalLength<U>, FractionalLength<U>)> = windows
            .iter()
            .map(|&window_id| {
                let c = self.effective_constraints(hub, ws_id, window_id);
                (c.min_height, FractionalLength::ZERO)
            })
            .collect();
        distribute_space(&constraints, usable_h)
    }

    /// Column rectangles left to right, in unscrolled workspace space. A row narrower than the
    /// work area starts at half the free width. A column's height exceeds the usable height when
    /// its windows' minimum heights add up past it.
    pub(super) fn column_dimensions(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
    ) -> Vec<Dimension<U>> {
        let state = &self.workspaces[&ws_id];
        let screen_w = FractionalLength::from_pixels(state.work_area.width());
        let usable_h = FractionalLength::from_pixels(state.work_area.height());
        let sizes: Vec<(FractionalLength<U>, FractionalLength<U>)> = state
            .columns
            .iter()
            .map(|column| {
                let windows = Self::column_windows(hub, column.container);
                let (min_width, max_width) = self.column_width_bounds(hub, ws_id, &windows);
                let stored = column.width.resolve(screen_w, state.scale);
                let capped = if max_width > FractionalLength::ZERO {
                    stored.min(max_width)
                } else {
                    stored
                };
                // A minimum beats a smaller maximum, because a window never shrinks past the
                // minimum it declared.
                let width = capped.max(min_width);
                let sum_h: FractionalLength<U> = self
                    .window_heights(hub, ws_id, &windows, usable_h)
                    .iter()
                    .copied()
                    .sum();
                (width, usable_h.max(sum_h))
            })
            .collect();
        let row_width: FractionalLength<U> = sizes.iter().map(|&(width, _)| width).sum();
        // A row as wide as the work area or wider starts at the left edge, so the horizontal
        // scroll still reaches every column.
        let mut x = ((screen_w - row_width) / 2.0)
            .max(FractionalOffset::ZERO)
            .coordinate();
        sizes
            .into_iter()
            .map(|(width, height)| {
                let rect = Dimension::new(x, FractionalCoordinate::ZERO, width, height);
                x += width;
                rect
            })
            .collect()
    }

    /// The narrowest and widest the column may be. The widest is zero when no window caps it.
    pub(super) fn column_width_bounds(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        windows: &[WindowId],
    ) -> (FractionalLength<U>, FractionalLength<U>) {
        windows.iter().fold(
            (FractionalLength::ZERO, FractionalLength::ZERO),
            |(min, max), &window_id| {
                let c = self.effective_constraints(hub, ws_id, window_id);
                (min.max(c.min_width), tighter_max(max, c.max_width))
            },
        )
    }

    /// When `highlighted` is true, the selected column and its visible windows, or else the
    /// workspace's tiling focus, paint highlighted. A selected column carries a vertical
    /// spawn direction because a new window opens at its bottom.
    pub(super) fn collect_tiling_placements(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        highlighted: bool,
    ) -> (Vec<TilingWindowPlacement<U>>, Vec<ContainerPlacement<U>>) {
        let Some(state) = self.workspaces.get(&ws_id) else {
            return (Vec::new(), Vec::new());
        };
        let screen = state.work_area;
        let border = hub.border_for_scale(state.scale);
        let (focused_id, selected_column) = match (highlighted, state.selected_column) {
            (false, _) => (None, None),
            (true, Some(container)) => (None, Some(container)),
            (true, None) => (state.focused_window(), None),
        };

        let mut windows = Vec::new();
        let mut containers = Vec::new();
        for (column, column_rect) in state.columns.iter().zip(self.column_dimensions(hub, ws_id)) {
            for window_id in Self::column_windows(hub, column.container) {
                let border_box = translate(
                    self.window_states[&window_id].dimension,
                    state.x_offset,
                    column.y_offset,
                    screen.x(),
                    screen.y(),
                );
                if border_box.clip(screen).is_none() {
                    continue;
                }
                let content_box = border_box.inset_by(border);
                let is_focused = focused_id == Some(window_id);
                windows.push(TilingWindowPlacement {
                    id: hub.windows.get(window_id).handle,
                    corner_radius: hub.windows.get(window_id).corner_radius,
                    content_box,
                    visible_content_box: content_box.clip(screen).unwrap_or(PixelRect::ZERO),
                    is_highlighted: is_focused || selected_column == Some(column.container),
                    spawn_direction: is_focused
                        .then(|| self.window_states[&window_id].spawn_direction),
                });
            }
            let border_box = translate(
                column_rect,
                state.x_offset,
                column.y_offset,
                screen.x(),
                screen.y(),
            );
            let Some(visible_border_box) = border_box.clip(screen) else {
                continue;
            };
            let is_highlighted = selected_column == Some(column.container);
            containers.push(ContainerPlacement {
                id: column.container,
                border_box,
                visible_border_box,
                tab_bar_band: PixelRect::ZERO,
                visible_tab_bar_band: PixelRect::ZERO,
                is_highlighted,
                spawn_direction: is_highlighted.then_some(Direction::Vertical),
                is_tabbed: false,
                active_tab_index: 0,
                tabs: Vec::new(),
            });
        }
        (windows, containers)
    }

    fn clamp_scroll(&mut self, ws_id: WorkspaceId, columns: &[Dimension<U>]) {
        let (max_x, max_y) = max_offsets(columns, self.workspaces[&ws_id].work_area);
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.x_offset = state.x_offset.clamp(FractionalOffset::ZERO, max_x);
        for (column, max) in state.columns.iter_mut().zip(max_y) {
            column.y_offset = column.y_offset.clamp(FractionalOffset::ZERO, max);
        }
    }

    /// Resolves the window's constraints against the work area and scale of the workspace.
    fn effective_constraints(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        window_id: WindowId,
    ) -> Constraints<U> {
        let state = &self.workspaces[&ws_id];
        window_constraints(
            hub,
            &self.size_constraints,
            window_id,
            state.work_area,
            state.scale,
        )
    }
}

/// The largest horizontal offset, then the largest vertical offset of each column. Each is zero
/// when the content fits.
pub(super) fn max_offsets<U>(
    columns: &[Dimension<U>],
    work_area: PixelRect<U>,
) -> (FractionalOffset<U>, Vec<FractionalOffset<U>>) {
    let total = columns
        .last()
        .map_or(FractionalOffset::ZERO, |c| (c.x + c.width).offset());
    let screen_w = FractionalLength::from_pixels(work_area.width());
    let screen_h = FractionalLength::from_pixels(work_area.height());
    let max_x = (total - screen_w).max(FractionalOffset::ZERO);
    let max_y = columns
        .iter()
        .map(|c| (c.height - screen_h).max(FractionalOffset::ZERO))
        .collect();
    (max_x, max_y)
}
