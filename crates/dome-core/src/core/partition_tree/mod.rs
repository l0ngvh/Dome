mod actions;
mod config;
mod container;
mod float;
mod focus;
mod fullscreen;
mod placement;
mod preferred_layout;
mod tree;

use self::preferred_layout::{PreferredContainerSlot, PreferredContainerSlotId, PreferredSlot};
pub(super) use crate::core::node::Child;
pub(crate) use config::PartitionTreeConfig;
pub(crate) use container::SplitMode;
use container::TilingContainerData;
pub(crate) use preferred_layout::TreeLayoutNode;
use tree::{Parent, TilingWindowData};

use rustc_hash::FxHashMap;
use tokio::time::Instant;

use crate::core::TilingConfig;
use crate::core::allocator::Allocator;
use crate::core::float::FloatWindows;
use crate::core::fullscreen::FullscreenWindows;
use crate::core::hub::HubAccess;
use crate::core::matcher::WindowMode;
use crate::core::node::{
    ContainerId, DisplayMode, Length, LimitObservation, Logical, PixelRect, WindowId, WorkspaceId,
};
use crate::core::slot::SlotId;
use crate::core::strategy::{FocusedChild, StrategyAction, TilingStrategy};
use crate::core::{PreferredTiling, PreferredWorkspace};
use crate::publication::MonitorLayout;

/// i3-style manual tiling strategy. Manages a container tree where windows are
/// leaves and containers define split direction (horizontal/vertical) or tabbed
/// layout. This is the default tiling strategy.
#[derive(Debug)]
pub(super) struct PartitionTreeStrategy<U: crate::UnitKind> {
    tiling_containers: FxHashMap<ContainerId, TilingContainerData<U>>,
    tiling_windows: FxHashMap<WindowId, TilingWindowData<U>>,
    workspaces: FxHashMap<WorkspaceId, WorkspaceTilingState<U>>,
    leaf_parents: FxHashMap<SlotId, Option<PreferredContainerSlotId>>,
    container_slots: Allocator<PreferredContainerSlot>,
    tab_bar_height: Length<Logical>,
    automatic_tiling: bool,
}

impl<U: crate::UnitKind> TilingStrategy<U> for PartitionTreeStrategy<U> {
    fn create_workspace(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        entry: &PreferredWorkspace,
    ) -> Vec<SlotId> {
        let PreferredTiling::PartitionTree { tree } = &entry.tiling else {
            unreachable!("partition tree got a {:?} entry", entry.tiling.strategy());
        };
        let mut slots = FullscreenWindows::allocate_slots(hub, ws_id, &entry.fullscreen);
        slots.extend(FloatWindows::<U>::allocate_slots(hub, ws_id, &entry.float));
        let preferred_root = tree
            .as_ref()
            .map(|t| self.build_preferred_layout(hub, ws_id, t, &mut slots));
        let host = hub.monitors.get(hub.workspaces.get(ws_id).monitor);
        self.workspaces.insert(
            ws_id,
            WorkspaceTilingState {
                root: None,
                preferred_root,
                work_area: host.work_area,
                scale: host.layout_scale(),
                float_windows: FloatWindows::default(),
                fullscreen_windows: FullscreenWindows::default(),
            },
        );
        slots
    }

    fn clear_workspace(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
    ) -> Vec<(WindowId, PixelRect<U>)> {
        let Some(state) = self.workspaces.get(&ws_id) else {
            return Vec::new();
        };
        let preferred_root = state.preferred_root;
        let mut tiling = match state.root {
            Some(root) => self.free_container_subtree(hub, root),
            None => Vec::new(),
        };
        if let Some(preferred_root) = preferred_root {
            self.free_preferred_subtree(preferred_root);
        }
        tiling.reverse();
        let mut windows: Vec<_> = tiling
            .into_iter()
            .map(|id| {
                let border_box = self.tile_border_box(ws_id, id);
                self.tiling_windows.remove(&id);
                (id, border_box)
            })
            .collect();
        let mut state = self.workspaces.remove(&ws_id).unwrap();
        windows.extend(state.float_windows.clear());
        windows.extend(
            state
                .fullscreen_windows
                .clear()
                .into_iter()
                .map(|id| (id, state.work_area)),
        );
        windows
    }

    fn export_workspace(&self, hub: &HubAccess<U>, ws_id: WorkspaceId) -> PreferredWorkspace {
        let state = self.workspaces.get(&ws_id).unwrap();
        PreferredWorkspace {
            tiling: PreferredTiling::PartitionTree {
                tree: self.export_tree(hub, ws_id),
            },
            float: state.float_windows.export(hub),
            fullscreen: state.fullscreen_windows.export(hub),
        }
    }

    fn attach_window(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        ws_id: WorkspaceId,
        mode: DisplayMode<U>,
        slot: Option<SlotId>,
        now: Instant,
    ) {
        match mode {
            DisplayMode::Tiling => self.attach_tiling_window(hub, window_id, ws_id, slot, now),
            DisplayMode::Float { border_box } => {
                hub.windows.get_mut(window_id).set_workspace(Some(ws_id));
                let state = self.workspaces.get_mut(&ws_id).unwrap();
                state.float_windows.attach(window_id, border_box);
            }
            DisplayMode::Fullscreen => {
                hub.windows.get_mut(window_id).set_workspace(Some(ws_id));
                let state = self.workspaces.get_mut(&ws_id).unwrap();
                state.fullscreen_windows.attach(window_id);
                hub.register_window(ws_id, window_id, now);
            }
        }
    }

    fn attach_container(
        &mut self,
        hub: &mut HubAccess<U>,
        container_id: ContainerId,
        ws_id: WorkspaceId,
        now: Instant,
    ) -> Child {
        // A tree container holds at least two children, so the container of a group of one
        // window is freed and its window attached directly.
        if let [Child::Window(window_id)] = *hub.containers.get(container_id).children() {
            hub.free_container(container_id);
            self.attach_tiling_window(hub, window_id, ws_id, None, now);
            return Child::Window(window_id);
        }
        // Reversed because a preorder walk yields parents first, and a container must
        // exist before its parent links to it. The root's parent is a placeholder,
        // overwritten by the attach below.
        for cid in hub.containers_preorder(container_id).into_iter().rev() {
            self.tiling_containers.insert(
                cid,
                TilingContainerData::new(Parent::Workspace(ws_id), SplitMode::Horizontal),
            );
            for &member in hub.containers.get(cid).children() {
                match member {
                    Child::Window(wid) => {
                        self.tiling_windows
                            .insert(wid, TilingWindowData::in_container(cid));
                    }
                    Child::Container(nested) => {
                        self.tiling_containers.get_mut(&nested).unwrap().parent =
                            Parent::Container(cid);
                    }
                }
            }
        }
        // Every container was rebuilt with the same default direction, so a nested
        // subtree arrives with a container inside a same-direction container.
        // Normalize the detached subtree before linking it into the destination tree.
        // Starting from the subtree's root avoids traversing the destination through
        // the root's temporary workspace parent.
        let order = hub.containers_preorder(container_id);
        for id in order {
            let Some(direction) = self.tiling_containers.get(&id).unwrap().direction() else {
                continue;
            };
            for &member in hub.containers.get(id).children() {
                if let Child::Container(child) = member
                    && self
                        .tiling_containers
                        .get(&child)
                        .unwrap()
                        .has_direction(direction)
                {
                    self.tiling_containers
                        .get_mut(&child)
                        .unwrap()
                        .toggle_direction();
                }
            }
        }
        let child = Child::Container(container_id);
        self.attach_child_according_to_spawn_direction(hub, child, ws_id, now);
        child
    }

    fn detach_window(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        now: Instant,
    ) -> DisplayMode<U> {
        let ws_id = hub
            .windows
            .get(window_id)
            .workspace()
            .expect("detaching window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if let Some(border_box) = state.float_windows.detach(window_id) {
            DisplayMode::Float { border_box }
        } else if state.fullscreen_windows.detach(window_id) {
            DisplayMode::Fullscreen
        } else {
            self.detach_tiling_window(hub, window_id, now);
            DisplayMode::Tiling
        }
    }

    fn change_window_mode(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        target: WindowMode,
        fallback_float_border_box: PixelRect<U>,
        now: Instant,
    ) {
        let ws_id = hub
            .windows
            .get(window_id)
            .workspace()
            .expect("changing mode for an attached window");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        let source = if let Some(border_box) = state.float_windows.detach(window_id) {
            DisplayMode::Float { border_box }
        } else if state.fullscreen_windows.detach(window_id) {
            DisplayMode::Fullscreen
        } else {
            let border_box = self.tile_border_box(ws_id, window_id);
            self.detach_tiling_window_for_mode_change(hub, window_id, now);
            DisplayMode::Float { border_box }
        };

        match target {
            WindowMode::Tiling => self.attach_tiling_window(hub, window_id, ws_id, None, now),
            WindowMode::Float => {
                let border_box = match source {
                    DisplayMode::Float { border_box } => border_box,
                    DisplayMode::Tiling | DisplayMode::Fullscreen => fallback_float_border_box,
                };
                self.workspaces
                    .get_mut(&ws_id)
                    .unwrap()
                    .float_windows
                    .attach(window_id, border_box);
            }
            WindowMode::Fullscreen => self
                .workspaces
                .get_mut(&ws_id)
                .unwrap()
                .fullscreen_windows
                .attach(window_id),
        }
    }

    fn detach_container(
        &mut self,
        hub: &mut HubAccess<U>,
        container_id: ContainerId,
        _ws_id: WorkspaceId,
        now: Instant,
    ) {
        let subtree = Child::Container(container_id);
        self.detach_child(hub, subtree, true, now);
        // Ordered after the detach, which still reads the state being dropped.
        for node in hub.children_dfs(subtree) {
            match node {
                Child::Window(wid) => {
                    self.tiling_windows.remove(&wid);
                }
                Child::Container(cid) => {
                    self.tiling_containers.remove(&cid);
                }
            }
        }
    }

    fn set_fullscreen(&mut self, hub: &mut HubAccess<U>, window_id: WindowId, now: Instant) {
        self.enter_fullscreen(hub, window_id, now);
    }

    fn unset_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        now: Instant,
    ) -> Option<Child> {
        self.exit_fullscreen(hub, window_id, now)
    }

    fn handle_action(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        action: StrategyAction,
        now: Instant,
    ) -> bool {
        let Some(focused) = self.focused(hub, ws_id) else {
            return false;
        };
        let tiling_has_focus = matches!(focused, FocusedChild::Tiling(_));
        match action {
            StrategyAction::FocusDirection { direction, forward } if tiling_has_focus => {
                self.focus_in_direction(hub, ws_id, direction, forward, now)
            }
            StrategyAction::MoveDirection { direction, forward } if tiling_has_focus => {
                self.move_in_direction(hub, ws_id, direction, forward, now)
            }
            StrategyAction::ToggleSpawnMode if tiling_has_focus => {
                self.toggle_spawn_mode(hub, ws_id)
            }
            StrategyAction::ToggleDirection if tiling_has_focus => {
                self.toggle_focused_layout_direction(hub, ws_id)
            }
            StrategyAction::ToggleContainerLayout if tiling_has_focus => {
                self.toggle_focused_container_layout(hub, ws_id)
            }
            StrategyAction::FocusParent if tiling_has_focus => self.focus_parent(hub, ws_id, now),
            StrategyAction::FocusTab { forward } if tiling_has_focus => {
                self.focus_tab_in_direction(hub, ws_id, forward, now)
            }
            StrategyAction::FocusDirection { .. }
            | StrategyAction::MoveDirection { .. }
            | StrategyAction::ToggleSpawnMode
            | StrategyAction::ToggleDirection
            | StrategyAction::ToggleContainerLayout
            | StrategyAction::FocusParent
            | StrategyAction::FocusTab { .. } => {
                tracing::debug!(workspace = %ws_id, layout = "partition_tree", reason = "selection_not_tiling", "Core layout action rejected");
                return false;
            }
            StrategyAction::TabClicked {
                container_id,
                index,
            } => {
                if self.workspaces[&ws_id]
                    .fullscreen_windows
                    .topmost()
                    .is_some()
                {
                    tracing::debug!(workspace = %ws_id, layout = "partition_tree", reason = "fullscreen_hides_tab", "Core layout action rejected");
                    return false;
                }
                return self.focus_tab_index(hub, ws_id, container_id, index, now);
            }
            StrategyAction::ToggleFloat => self.toggle_float(hub, ws_id, focused, now),
            StrategyAction::ToggleFullscreen => self.toggle_fullscreen(hub, focused, now),
            StrategyAction::Grow | StrategyAction::Shrink => {
                tracing::debug!(workspace = %ws_id, layout = "partition_tree", reason = "unsupported_resize", "Core layout action rejected");
                return false;
            }
            StrategyAction::MoreMaster | StrategyAction::FewerMaster => {
                tracing::debug!(workspace = %ws_id, layout = "partition_tree", reason = "unsupported_master_action", "Core layout action rejected");
                return false;
            }
        }
        true
    }

    fn reveal_focus(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId, child: Child) {
        if !self.selection_is_structurally_present(hub, ws_id, child) {
            return;
        }
        match child {
            Child::Window(window) if self.tiling_windows.contains_key(&window) => {
                self.reveal_tiling_focus(hub, child);
            }
            Child::Container(container) if self.tiling_containers.contains_key(&container) => {
                self.reveal_tiling_focus(hub, child);
            }
            Child::Window(window) if self.workspaces[&ws_id].float_windows.contains(window) => {
                self.workspaces
                    .get_mut(&ws_id)
                    .unwrap()
                    .float_windows
                    .focus(window);
            }
            Child::Window(_) | Child::Container(_) => {}
        }
        self.compute_placement(hub, ws_id);
    }

    fn window_display_mode(
        &self,
        ws_id: WorkspaceId,
        window_id: WindowId,
    ) -> crate::publication::DisplayMode {
        let state = &self.workspaces[&ws_id];
        if state.fullscreen_windows.contains(window_id) {
            crate::publication::DisplayMode::Fullscreen
        } else if state.float_windows.contains(window_id) {
            crate::publication::DisplayMode::Float
        } else {
            crate::publication::DisplayMode::Tiling
        }
    }

    fn update_work_area(
        &mut self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        work_area: PixelRect<U>,
        scale: f64,
    ) {
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.work_area = work_area;
        state.scale = scale;
        self.compute_placement(hub, ws_id);
    }

    fn update_window_size_limits(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        observed: LimitObservation<U>,
    ) {
        let window = hub.windows.get_mut(window_id);
        window.limits.apply_observation(observed);
        let ws_id = window
            .workspace()
            .expect("non-minimized window has a workspace");
        self.compute_placement(hub, ws_id);
    }

    fn collect_placements(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        highlighted: bool,
    ) -> MonitorLayout<U> {
        let focused = self.focused(hub, ws_id);
        if let Some(id) = self.workspaces[&ws_id].fullscreen_windows.topmost() {
            return crate::core::strategy::fullscreen_layout(hub, ws_id, id);
        }
        let (mut windows, tabbed_containers) = self.collect_tiling_placements(
            hub,
            ws_id,
            highlighted && matches!(focused, Some(FocusedChild::Tiling(_))),
        );
        windows.extend(self.workspaces[&ws_id].float_windows.collect_placements(
            hub,
            ws_id,
            match (highlighted, focused) {
                (true, Some(FocusedChild::Float(id))) => Some(id),
                _ => None,
            },
        ));
        MonitorLayout::Tiled {
            windows,
            tabbed_containers,
        }
    }

    fn apply_config(&mut self, hub: &mut HubAccess<U>, tiling: &TilingConfig) {
        self.tab_bar_height = tiling.partition_tree.tab_bar_height;
        self.automatic_tiling = tiling.partition_tree.automatic_tiling;
        for ws_id in self.workspaces.keys().copied().collect::<Vec<_>>() {
            self.compute_placement(hub, ws_id);
        }
    }
}

impl<U: crate::UnitKind> PartitionTreeStrategy<U> {
    pub(super) fn new(tiling: &TilingConfig) -> Self {
        Self {
            tiling_containers: FxHashMap::default(),
            tiling_windows: FxHashMap::default(),
            workspaces: FxHashMap::default(),
            leaf_parents: FxHashMap::default(),
            container_slots: Allocator::new(),
            tab_bar_height: tiling.partition_tree.tab_bar_height,
            automatic_tiling: tiling.partition_tree.automatic_tiling,
        }
    }
}

#[derive(Debug)]
struct WorkspaceTilingState<U: crate::UnitKind> {
    root: Option<Child>,
    preferred_root: Option<PreferredSlot>,
    work_area: PixelRect<U>,
    scale: f64,
    float_windows: FloatWindows<U>,
    fullscreen_windows: FullscreenWindows,
}
