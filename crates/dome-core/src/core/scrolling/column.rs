use crate::core::SizeConstraint;
use tokio::time::Instant;

use crate::core::hub::HubAccess;
use crate::core::node::{Child, ContainerId, Dimension, Direction, WindowId, WorkspaceId};
use crate::core::slot::SlotId;
use crate::geometry::FractionalOffset;

use super::{Column, ScrollingStrategy, WindowState};

impl<U: crate::UnitKind> ScrollingStrategy<U> {
    pub(super) fn attach_tiling_window(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
        slot: Option<SlotId>,
        now: Instant,
    ) {
        hub.windows.get_mut(id).set_workspace(Some(ws_id));
        let spawn_direction = match slot {
            Some(slot) => {
                self.place_by_slot(hub, ws_id, id, slot);
                Direction::Horizontal
            }
            None => self.place_by_spawn_rules(hub, ws_id, id),
        };
        self.window_states.insert(
            id,
            WindowState {
                dimension: Dimension::default(),
                spawn_direction,
            },
        );
        hub.register_window(ws_id, id, now);
        self.compute_placement(hub, ws_id);
    }

    pub(super) fn detach_tiling_window(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
        now: Instant,
    ) {
        self.window_states.remove(&id).unwrap_or_else(|| {
            panic!("scrolling: detaching {id:?} but window_states has no entry")
        });
        self.remove_window(hub, ws_id, id, now);
        self.compute_placement(hub, ws_id);
    }

    pub(super) fn column_width_for(&self, ws_id: WorkspaceId) -> SizeConstraint {
        self.workspaces[&ws_id]
            .column_width
            .unwrap_or(self.column_width)
    }

    pub(super) fn row_of(hub: &HubAccess<U>, container: ContainerId, window_id: WindowId) -> usize {
        hub.containers
            .get(container)
            .children()
            .iter()
            .position(|child| matches!(child, Child::Window(w) if *w == window_id))
            .unwrap_or_else(|| panic!("scrolling column {container:?} does not hold {window_id:?}"))
    }

    pub(super) fn column_index_of(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        window_id: WindowId,
    ) -> Option<usize> {
        self.workspaces
            .get(&ws_id)?
            .columns
            .iter()
            .position(|column| {
                hub.containers
                    .get(column.container)
                    .children()
                    .contains(&Child::Window(window_id))
            })
    }

    pub(super) fn column_windows(hub: &HubAccess<U>, container: ContainerId) -> Vec<WindowId> {
        hub.containers
            .get(container)
            .children()
            .iter()
            .map(|child| match child {
                Child::Window(window_id) => *window_id,
                Child::Container(_) => {
                    panic!("scrolling column {container:?} holds a nested container")
                }
            })
            .collect()
    }

    pub(super) fn insert_column(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        index: usize,
        id: WindowId,
        width: SizeConstraint,
        occupy: Option<usize>,
    ) {
        let container = hub.allocate_container(vec![Child::Window(id)], ws_id);
        self.workspaces.get_mut(&ws_id).unwrap().columns.insert(
            index,
            Column {
                container,
                width,
                y_offset: FractionalOffset::ZERO,
                occupy,
            },
        );
    }

    pub(super) fn detach_column(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        container: ContainerId,
        now: Instant,
    ) {
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        let index = state
            .columns
            .iter()
            .position(|column| column.container == container)
            .unwrap_or_else(|| {
                panic!("scrolling {ws_id}: detaching {container}, which is no column")
            });
        state.columns.remove(index);
        // The column and its windows leave in one step, so no window inside it
        // becomes the selection on the way out.
        let mut departing = Vec::new();
        for id in Self::column_windows(hub, container) {
            self.window_states.remove(&id);
            departing.push(Child::Window(id));
        }
        departing.push(Child::Container(container));
        hub.remove_focus_children(ws_id, &departing, now);
        self.compute_placement(hub, ws_id);
    }

    pub(super) fn attach_column(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        root: ContainerId,
        now: Instant,
    ) -> Child {
        let windows = flatten_into_column(hub, root);
        hub.containers.get_mut(root).workspace = ws_id;
        let index = self
            .focused_column_index(hub, ws_id)
            .map_or(self.workspaces[&ws_id].columns.len(), |column| column + 1);
        let width = self.column_width_for(ws_id);
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.columns.insert(
            index,
            Column {
                container: root,
                width,
                y_offset: FractionalOffset::ZERO,
                occupy: None,
            },
        );
        for &id in &windows {
            hub.windows.get_mut(id).set_workspace(Some(ws_id));
            hub.register_window(ws_id, id, now);
            self.window_states.insert(
                id,
                WindowState {
                    dimension: Dimension::default(),
                    spawn_direction: Direction::Horizontal,
                },
            );
        }
        self.compute_placement(hub, ws_id);
        Child::Container(root)
    }

    fn place_by_spawn_rules(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
    ) -> Direction {
        let workspace_focus = hub.focus_state().workspace(ws_id);
        let selected = workspace_focus.selected();
        let is_tiling_child = |child: &Child| match child {
            Child::Window(window) => self.window_states.contains_key(window),
            Child::Container(container) => self.workspaces[&ws_id]
                .columns
                .iter()
                .any(|column| column.container == *container),
        };
        let tiling_selection = selected
            .filter(|child| is_tiling_child(child))
            .or_else(|| workspace_focus.history().find(is_tiling_child));
        let focus = match tiling_selection {
            Some(Child::Window(window)) => Some(window),
            Some(Child::Container(container)) => {
                Self::column_windows(hub, container).last().copied()
            }
            None => None,
        };
        let above = match tiling_selection {
            Some(Child::Container(container)) => {
                Self::column_windows(hub, container).last().copied()
            }
            Some(Child::Window(_)) | None => focus.filter(|focus| {
                self.window_states
                    .get(focus)
                    .is_some_and(|state| state.spawn_direction == Direction::Vertical)
            }),
        };
        if let Some(above) = above {
            let column = self
                .column_index_of(hub, ws_id, above)
                .expect("the window above sits in a column");
            let container = self.workspaces[&ws_id].columns[column].container;
            let row = Self::row_of(hub, container, above);
            hub.containers
                .get_mut(container)
                .children
                .insert(row + 1, Child::Window(id));
            return self.window_states[&above].spawn_direction;
        }
        let index = focus
            .and_then(|focus| self.column_index_of(hub, ws_id, focus))
            .map_or(self.workspaces[&ws_id].columns.len(), |column| column + 1);
        let width = self.column_width_for(ws_id);
        self.insert_column(hub, ws_id, index, id, width, None);
        Direction::Horizontal
    }

    fn remove_window(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        id: WindowId,
        now: Instant,
    ) {
        let column = self
            .column_index_of(hub, ws_id, id)
            .expect("a detached tiling window sits in a column");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        let container = state.columns[column].container;
        let row = Self::row_of(hub, container, id);
        hub.containers.get_mut(container).children.remove(row);
        let remaining = Self::column_windows(hub, container);
        if remaining.is_empty() {
            state.columns.remove(column);
            hub.free_container(container);
            hub.remove_focus_children(ws_id, &[Child::Container(container)], now);
        }
    }
}

fn flatten_into_column<U: crate::UnitKind>(
    hub: &mut HubAccess<U>,
    root: ContainerId,
) -> Vec<WindowId> {
    let mut windows = Vec::new();
    let mut stack = vec![Child::Container(root)];
    for _ in crate::core::bounded_loop() {
        let Some(child) = stack.pop() else { break };
        match child {
            Child::Window(id) => windows.push(id),
            Child::Container(id) => {
                stack.extend(hub.containers.get(id).children().iter().rev().copied());
                if id != root {
                    hub.free_container(id);
                }
            }
        }
    }
    hub.containers.get_mut(root).children = windows.iter().copied().map(Child::Window).collect();
    windows
}
