use crate::core::{
    ContainerPlacement, Dimension, FractionalLength, PixelRect, TilingWindowPlacement, WindowId,
    hub::HubAccess,
    master::{MasterStrategy, PaneDisplay, PaneKind},
    node::{Constraints, WorkspaceId},
    strategy::{
        apply_max_constraint, container_tabs, distribute_space, tab_bar_band, translate,
        visible_tab_bar_band, window_constraints,
    },
};
use crate::geometry::FractionalCoordinate;
use crate::geometry::FractionalOffset;

impl<U: crate::UnitKind> MasterStrategy<U> {
    pub(super) fn compute_placement(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId) {
        let Some(state) = self.workspaces.get(&ws_id) else {
            return;
        };
        let master_ids: Vec<WindowId> = Self::pane_windows(hub, state.master.container);
        let stack_ids: Vec<WindowId> = Self::pane_windows(hub, state.secondary.container);
        if master_ids.is_empty() && stack_ids.is_empty() {
            return;
        }
        let master_ratio = state.master_ratio.unwrap_or(self.master_ratio);
        let master_display = state.master.display;
        let secondary_display = state.secondary.display;
        let work_area = state.work_area;
        let scale = state.scale;
        let screen_width = FractionalLength::from_pixels(work_area.width());
        let h = FractionalLength::from_pixels(work_area.height());

        let ((master_x, master_w), (stack_x, stack_w)) =
            Self::split_widths(&master_ids, &stack_ids, screen_width, master_ratio);

        if !master_ids.is_empty() {
            if master_display == PaneDisplay::Tabbed && master_ids.len() >= 2 {
                self.do_tabbed_pane_layout(hub, &master_ids, master_x, master_w, h, scale);
            } else {
                self.do_pane_layout(hub, &master_ids, master_w, master_x, h);
            }
        }
        if !stack_ids.is_empty() {
            if secondary_display == PaneDisplay::Tabbed && stack_ids.len() >= 2 {
                self.do_tabbed_pane_layout(hub, &stack_ids, stack_x, stack_w, h, scale);
            } else {
                self.do_pane_layout(hub, &stack_ids, stack_w, stack_x, h);
            }
        }

        self.clamp_scroll(hub, ws_id);
        self.scroll_into_view(hub, ws_id);
    }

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
        let scale = state.scale;
        let border = hub.border_for_scale(scale);

        let master_ids = Self::pane_windows(hub, state.master.container);
        let stack_ids = Self::pane_windows(hub, state.secondary.container);
        let screen_width = FractionalLength::from_pixels(screen.width());
        let master_ratio = state.master_ratio.unwrap_or(self.master_ratio);
        let ((master_x, master_w), (stack_x, stack_w)) =
            Self::split_widths(&master_ids, &stack_ids, screen_width, master_ratio);

        let focused_id = if highlighted {
            state.focused_window()
        } else {
            None
        };

        let mut windows = Vec::new();
        let mut containers = Vec::new();

        for (kind, ids, pane_x, pane_w) in [
            (PaneKind::Master, &master_ids, master_x, master_w),
            (PaneKind::Secondary, &stack_ids, stack_x, stack_w),
        ] {
            if ids.is_empty() {
                continue;
            }
            let pane = state.pane(kind);
            if pane.display == PaneDisplay::Tabbed && ids.len() >= 2 {
                let active = self.last_focused_in(hub, ws_id, kind);
                let dim = self.window_states[&active].dimension;
                let border_box = translate(
                    dim,
                    FractionalOffset::ZERO,
                    FractionalOffset::ZERO,
                    screen.x(),
                    screen.y(),
                );
                if border_box.clip(screen).is_some() {
                    let content_box = border_box.inset_by(border);
                    windows.push(TilingWindowPlacement {
                        id: hub.windows.get(active).handle,
                        corner_radius: hub.windows.get(active).corner_radius,
                        content_box,
                        visible_content_box: content_box.clip(screen).unwrap_or(PixelRect::ZERO),
                        is_highlighted: focused_id == Some(active),
                        spawn_direction: None,
                    });
                }
                let pane_dim = Dimension::new(
                    pane_x,
                    FractionalCoordinate::ZERO,
                    pane_w,
                    FractionalLength::from_pixels(screen.height()),
                );
                let border_box = translate(
                    pane_dim,
                    FractionalOffset::ZERO,
                    FractionalOffset::ZERO,
                    screen.x(),
                    screen.y(),
                );
                if let Some(visible_border_box) = border_box.clip(screen) {
                    let band = tab_bar_band(
                        border_box,
                        pane_dim,
                        screen,
                        self.tab_bar_length(scale),
                        true,
                    );
                    containers.push(ContainerPlacement {
                        id: pane.container,
                        border_box,
                        visible_border_box,
                        tab_bar_band: band,
                        visible_tab_bar_band: visible_tab_bar_band(band, visible_border_box),
                        is_highlighted: false,
                        spawn_direction: None,
                        is_tabbed: true,
                        active_tab_index: Self::position_in_pane(hub, pane.container, active)
                            .unwrap_or(0),
                        tabs: container_tabs(hub, pane.container),
                    });
                }
            } else {
                for &wid in ids.iter() {
                    let dim = self.window_states[&wid].dimension;
                    let border_box = translate(
                        dim,
                        FractionalOffset::ZERO,
                        pane.y_offset,
                        screen.x(),
                        screen.y(),
                    );
                    if border_box.clip(screen).is_some() {
                        let content_box = border_box.inset_by(border);
                        windows.push(TilingWindowPlacement {
                            id: hub.windows.get(wid).handle,
                            corner_radius: hub.windows.get(wid).corner_radius,
                            content_box,
                            visible_content_box: content_box
                                .clip(screen)
                                .unwrap_or(PixelRect::ZERO),
                            is_highlighted: focused_id == Some(wid),
                            spawn_direction: None,
                        });
                    }
                }
            }
        }

        (windows, containers)
    }

    pub(super) fn pane_content_height(
        &self,
        hub: &HubAccess<U>,
        pane_windows: &[WindowId],
        pane_height: FractionalLength<U>,
    ) -> FractionalLength<U> {
        let heights = self.pane_slot_heights(hub, pane_windows, pane_height);
        heights.iter().copied().sum()
    }

    pub(super) fn pane_slot_heights(
        &self,
        hub: &HubAccess<U>,
        pane_windows: &[WindowId],
        pane_height: FractionalLength<U>,
    ) -> Vec<FractionalLength<U>> {
        if pane_windows.is_empty() {
            return Vec::new();
        }
        let constraints: Vec<(FractionalLength<U>, FractionalLength<U>)> = pane_windows
            .iter()
            .map(|&id| {
                let c = self.effective_constraints(hub, id);
                (c.min_height, c.max_height)
            })
            .collect();
        distribute_space(&constraints, pane_height)
    }

    fn do_pane_layout(
        &mut self,
        hub: &HubAccess<U>,
        ids: &[WindowId],
        pane_width: FractionalLength<U>,
        x_start: FractionalCoordinate<U>,
        screen_height: FractionalLength<U>,
    ) {
        if ids.is_empty() {
            return;
        }
        let constraints: Vec<(FractionalLength<U>, FractionalLength<U>)> = ids
            .iter()
            .map(|&id| {
                let c = self.effective_constraints(hub, id);
                (c.min_height, c.max_height)
            })
            .collect();
        let heights = distribute_space(&constraints, screen_height);
        let sum_h: FractionalLength<U> = heights.iter().copied().sum();
        let mut y = ((screen_height - sum_h) / 2.0)
            .max(FractionalOffset::ZERO)
            .coordinate();
        for (i, &id) in ids.iter().enumerate() {
            let c = self.effective_constraints(hub, id);
            let (w, x_off) = apply_max_constraint(c.max_width, pane_width);
            let (slot_h, y_off) = apply_max_constraint(c.max_height, heights[i]);
            let dim = Dimension::new(x_start + x_off, y + y_off, w, slot_h);
            let prior_dimension = self.window_states.get(&id).map(|state| state.dimension);
            if prior_dimension != Some(dim) {
                tracing::debug!(window_handle = %hub.windows.get(id).handle, window_id = %id, workspace = ?hub.windows.get(id).workspace(), ?prior_dimension, dimension = ?dim, operation = "compute_placement", layout = "master", "Core workspace geometry changed");
            }
            self.window_states
                .entry(id)
                .and_modify(|s| s.dimension = dim)
                .or_insert(WindowState { dimension: dim });
            y += heights[i];
        }
    }

    fn split_widths(
        master_ids: &[WindowId],
        stack_ids: &[WindowId],
        screen_width: FractionalLength<U>,
        master_ratio: f64,
    ) -> (PanePositionAndWidth<U>, PanePositionAndWidth<U>) {
        match (master_ids.len(), stack_ids.len()) {
            (_, 0) => (
                (FractionalCoordinate::ZERO, screen_width),
                (screen_width.offset().coordinate(), FractionalLength::ZERO),
            ),
            (0, _) => (
                (FractionalCoordinate::ZERO, FractionalLength::ZERO),
                (FractionalCoordinate::ZERO, screen_width),
            ),
            (_, _) => {
                // Master ignores per-window min width. With no horizontal scroll to absorb it,
                // an oversized min width would push the other pane off screen, so the split
                // follows master_ratio alone and each pane fills its share.
                let master_w = FractionalLength::new((screen_width.value() * master_ratio).floor());
                let stack_w = screen_width.shrink(master_w);
                (
                    (FractionalCoordinate::ZERO, master_w),
                    (master_w.offset().coordinate(), stack_w),
                )
            }
        }
    }

    fn do_tabbed_pane_layout(
        &mut self,
        hub: &HubAccess<U>,
        ids: &[WindowId],
        x_start: FractionalCoordinate<U>,
        pane_width: FractionalLength<U>,
        screen_height: FractionalLength<U>,
        scale: f64,
    ) {
        let band = self.tab_bar_length(scale);
        let content_h = screen_height.shrink(band);
        // Every tab shares the content box, so all windows get a dimension even
        // though only the active one renders. The content box has zero height when
        // the tab bar is taller than the screen, so each window keeps its min height.
        for &wid in ids {
            let c = self.effective_constraints(hub, wid);
            let (w, x_off) = apply_max_constraint(c.max_width, pane_width);
            let adjusted_h = c.min_height.max(content_h);
            let (slot_h, y_off) = apply_max_constraint(c.max_height, adjusted_h);
            let dim = Dimension::new(
                x_start + x_off,
                (band.offset() + y_off).coordinate(),
                w,
                slot_h,
            );
            let prior_dimension = self.window_states.get(&wid).map(|state| state.dimension);
            if prior_dimension != Some(dim) {
                tracing::debug!(window_handle = %hub.windows.get(wid).handle, window_id = %wid, workspace = ?hub.windows.get(wid).workspace(), ?prior_dimension, dimension = ?dim, operation = "compute_placement", layout = "master_tabbed", "Core workspace geometry changed");
            }
            self.window_states
                .entry(wid)
                .and_modify(|s| s.dimension = dim)
                .or_insert(WindowState { dimension: dim });
        }
    }

    fn tab_bar_length(&self, scale: f64) -> FractionalLength<U> {
        FractionalLength::from_pixels(self.tab_bar_height).to_unit(scale)
    }

    fn effective_constraints(&self, hub: &HubAccess<U>, id: WindowId) -> Constraints<U> {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("tiling window has a workspace");
        let state = self.workspaces.get(&ws_id).unwrap();
        window_constraints(
            hub,
            &self.size_constraints,
            id,
            state.work_area,
            state.scale,
        )
    }
}

#[derive(Debug)]
pub(super) struct WindowState<U> {
    pub(super) dimension: Dimension<U>,
}

type PanePositionAndWidth<U> = (FractionalCoordinate<U>, FractionalLength<U>);
