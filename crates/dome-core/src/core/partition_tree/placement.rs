use crate::core::hub::HubAccess;
use crate::core::node::{Dimension, Direction, FractionalLength, PixelRect, WorkspaceId};
use crate::core::partition_tree::Child;
use crate::core::strategy::{
    TiledPlacements, container_tabs, tab_bar_band, translate, visible_tab_bar_band,
};
use crate::geometry::FractionalCoordinate;
use crate::geometry::FractionalOffset;
use crate::publication::{TabbedContainer, WorkspaceEntry};

use super::PartitionTreeStrategy;

impl<U: crate::UnitKind> PartitionTreeStrategy<U> {
    /// Divides the work area top-down. Window size limits play no part, so the tree always
    /// fits the work area.
    pub(super) fn compute_placement(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId) {
        let ws_state = self.workspaces.get(&ws_id).unwrap();
        let Some(root) = ws_state.root else { return };
        let work_area = ws_state.work_area;
        let scale = ws_state.scale;

        self.set_child_dimension(
            hub,
            root,
            Dimension::new(
                FractionalCoordinate::ZERO,
                FractionalCoordinate::ZERO,
                FractionalLength::from_pixels(work_area.width()),
                FractionalLength::from_pixels(work_area.height()),
            ),
        );

        let Child::Container(root_id) = root else {
            return;
        };
        for cid in hub.containers_preorder(root_id) {
            let data = self.tiling_containers.get(&cid).unwrap();
            let dim = data.dimension;
            let direction = data.direction();
            let children = hub.containers.get(cid).children.clone();
            let dimensions = self.layout_children(children.len(), dim, direction, scale);
            for (child, child_dim) in children.into_iter().zip(dimensions) {
                self.set_child_dimension(hub, child, child_dim);
            }
        }
    }

    /// When `highlighted` is true, the focused tiling child and its visible descendant
    /// windows paint highlighted. Only tabbed containers are published.
    pub(super) fn collect_tiling_placements(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        highlighted: bool,
    ) -> TiledPlacements<U> {
        let Some(ws_state) = self.workspaces.get(&ws_id) else {
            return (Vec::new(), Vec::new());
        };
        let screen = ws_state.work_area;
        let scale = ws_state.scale;
        let border = hub.border_for_scale(scale);
        let focused = if highlighted {
            match hub.focus_state().workspace(ws_id).selected() {
                Some(child @ Child::Window(window))
                    if self.tiling_windows.contains_key(&window) =>
                {
                    Some(child)
                }
                Some(child @ Child::Container(container))
                    if self.tiling_containers.contains_key(&container) =>
                {
                    Some(child)
                }
                _ => None,
            }
        } else {
            None
        };
        let mut windows = Vec::new();
        let mut containers = Vec::new();

        let mut stack: Vec<(Child, bool)> = ws_state
            .root
            .into_iter()
            .map(|child| (child, false))
            .collect();
        for _ in crate::core::bounded_loop() {
            let Some((child, inherited)) = stack.pop() else {
                break;
            };
            let dim = match child {
                Child::Window(window) => {
                    let Some(data) = self.tiling_windows.get(&window) else {
                        continue;
                    };
                    data.dimension
                }
                Child::Container(container) => {
                    let Some(data) = self.tiling_containers.get(&container) else {
                        continue;
                    };
                    data.dimension
                }
            };
            let border_box = translate(
                dim,
                FractionalOffset::ZERO,
                FractionalOffset::ZERO,
                screen.x(),
                screen.y(),
            );
            // The tree lies inside the work area, so only a box of zero area has no visible
            // part, such as each tab of a container shorter than its tab bar.
            let Some(visible_border_box) = border_box.clip(screen) else {
                continue;
            };
            let is_highlighted = focused == Some(child);
            match child {
                Child::Window(id) => {
                    if !hub.windows.contains(id) {
                        continue;
                    }
                    let content_box = border_box.inset_by(border);
                    windows.push((
                        hub.windows.get(id).handle,
                        WorkspaceEntry::Tiling {
                            rectangle: content_box,
                            visible_rectangle: content_box.clip(screen).unwrap_or(PixelRect::ZERO),
                            is_highlighted: is_highlighted || inherited,
                        },
                    ));
                }
                Child::Container(id) => {
                    let container = hub.containers.get(id);
                    let data = self.tiling_containers.get(&id).unwrap();
                    if data.is_tabbed() {
                        let band =
                            tab_bar_band(border_box, dim, screen, self.tab_bar_length(scale), true);
                        containers.push(TabbedContainer {
                            id,
                            tab_bar_band: band,
                            visible_tab_bar_band: visible_tab_bar_band(band, visible_border_box),
                            is_highlighted,
                            active_tab_index: data.active_tab_index(),
                            tabs: container_tabs(hub, id),
                        });
                    }
                    let descendant_highlight = inherited || is_highlighted;
                    if let Some(active) = self.active_tab(hub, id) {
                        stack.push((active, descendant_highlight));
                    } else {
                        for &c in container.children() {
                            stack.push((c, descendant_highlight));
                        }
                    }
                }
            }
        }

        (windows, containers)
    }

    fn tab_bar_length(&self, scale: f64) -> FractionalLength<U> {
        FractionalLength::from_pixels(self.tab_bar_height).to_unit(scale)
    }

    fn layout_children(
        &self,
        count: usize,
        dim: Dimension<U>,
        direction: Option<Direction>,
        scale: f64,
    ) -> Vec<Dimension<U>> {
        match direction {
            Some(dir) => layout_split_axis_children(count, dim, dir),
            None => vec![self.tab_content(dim, scale); count],
        }
    }

    /// The part of a tabbed container under its tab bar, which every tab shares. A container
    /// shorter than the bar leaves the content area zero height.
    fn tab_content(&self, dim: Dimension<U>, scale: f64) -> Dimension<U> {
        let tab_bar = self.tab_bar_length(scale).min(dim.height);
        Dimension::new(
            dim.x,
            dim.y + tab_bar,
            dim.width,
            dim.height.shrink(tab_bar),
        )
    }

    fn set_child_dimension(&mut self, hub: &HubAccess<U>, child: Child, dim: Dimension<U>) {
        let spawn_direction = if dim.width >= dim.height {
            Direction::Horizontal
        } else {
            Direction::Vertical
        };
        let automatic_tiling = self.automatic_tiling;
        match child {
            Child::Window(wid) => {
                let Some(td) = self.tiling_windows.get_mut(&wid) else {
                    return;
                };
                if td.dimension != dim {
                    tracing::debug!(window_handle = %hub.windows.get(wid).handle, window_id = %wid, workspace = ?hub.windows.get(wid).workspace(), prior_dimension = ?td.dimension, dimension = ?dim, operation = "compute_placement", layout = "partition_tree", "Core workspace geometry changed");
                }
                td.dimension = dim;
                if automatic_tiling {
                    td.spawn_direction = spawn_direction;
                }
            }
            Child::Container(cid) => {
                let Some(c) = self.tiling_containers.get_mut(&cid) else {
                    return;
                };
                if c.dimension != dim {
                    tracing::debug!(container_id = %cid, prior_dimension = ?c.dimension, dimension = ?dim, operation = "compute_placement", layout = "partition_tree", "Core container geometry changed");
                }
                c.dimension = dim;
                if automatic_tiling {
                    c.set_spawn_direction(spawn_direction);
                }
            }
        }
    }
}

/// Splits `dim` into `count` equal runs along `direction`. The last run takes the leftover, so
/// the runs end exactly where `dim` does.
fn layout_split_axis_children<U>(
    count: usize,
    dim: Dimension<U>,
    direction: Direction,
) -> Vec<Dimension<U>> {
    let axis = Axis::from_direction(direction);
    let origin = axis.along_origin(dim);
    let extent = axis.along_extent(dim);
    let cross_origin = axis.cross_origin(dim);
    let cross_extent = axis.cross_extent(dim);
    let even = extent / count as f64;

    let mut cursor = origin;
    let mut result = Vec::with_capacity(count);
    for i in 0..count {
        let along = if i == count - 1 {
            (origin + extent - cursor).to_length()
        } else {
            even
        };
        result.push(axis.compose(cursor, along, cross_origin, cross_extent));
        cursor += along;
    }
    result
}

#[derive(Copy, Clone)]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn from_direction(direction: Direction) -> Self {
        match direction {
            Direction::Horizontal => Axis::X,
            Direction::Vertical => Axis::Y,
        }
    }

    fn along_extent<U>(self, dim: Dimension<U>) -> FractionalLength<U> {
        match self {
            Axis::X => dim.width,
            Axis::Y => dim.height,
        }
    }

    fn along_origin<U>(self, dim: Dimension<U>) -> FractionalCoordinate<U> {
        match self {
            Axis::X => dim.x,
            Axis::Y => dim.y,
        }
    }

    fn cross_extent<U>(self, dim: Dimension<U>) -> FractionalLength<U> {
        match self {
            Axis::X => dim.height,
            Axis::Y => dim.width,
        }
    }

    fn cross_origin<U>(self, dim: Dimension<U>) -> FractionalCoordinate<U> {
        match self {
            Axis::X => dim.y,
            Axis::Y => dim.x,
        }
    }

    fn compose<U>(
        self,
        along_origin: FractionalCoordinate<U>,
        along_size: FractionalLength<U>,
        cross_origin: FractionalCoordinate<U>,
        cross_size: FractionalLength<U>,
    ) -> Dimension<U> {
        match self {
            Axis::X => Dimension::new(along_origin, cross_origin, along_size, cross_size),
            Axis::Y => Dimension::new(cross_origin, along_origin, cross_size, along_size),
        }
    }
}
