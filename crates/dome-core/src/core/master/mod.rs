mod actions;
mod config;
mod float;
mod focus;
mod fullscreen;
mod pane;
mod placement;
mod preferred_layout;
mod scroll;

use rustc_hash::FxHashMap;
use tokio::time::Instant;

pub(crate) use config::{MasterConfig, read_master_count_override, read_master_ratio_override};
pub(super) use pane::PaneDisplay;
use pane::{Pane, PaneKind};
use placement::WindowState;
pub(super) use preferred_layout::PaneConfig;

use crate::UnitKind;
use crate::core::TilingConfig;
use crate::core::float::FloatWindows;
use crate::core::fullscreen::FullscreenWindows;
use crate::core::hub::HubAccess;
use crate::core::matcher::WindowMode;
use crate::core::node::{
    Child, DisplayMode, Length, LimitObservation, Logical, PixelRect, WindowId, WorkspaceId,
};
use crate::core::slot::SlotId;
use crate::core::strategy::{FocusedChild, StrategyAction, TilingStrategy};
use crate::core::{PreferredTiling, PreferredWorkspace, SizeConstraints};
use crate::publication::MonitorLayout;

#[derive(Debug)]
pub(super) struct MasterStrategy<U: UnitKind> {
    workspaces: FxHashMap<WorkspaceId, WorkspaceState<U>>,
    window_states: FxHashMap<WindowId, WindowState<U>>,
    master_count: usize,
    master_ratio: f64,
    size_constraints: SizeConstraints,
    tab_bar_height: Length<Logical>,
}

impl<U: UnitKind> TilingStrategy<U> for MasterStrategy<U> {
    fn create_workspace(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        entry: &PreferredWorkspace,
    ) -> Vec<SlotId> {
        let PreferredTiling::Master(layout) = &entry.tiling else {
            unreachable!("master got a {:?} entry", entry.tiling.strategy());
        };
        let mut slots = FullscreenWindows::allocate_slots(hub, ws_id, &entry.fullscreen);
        slots.extend(FloatWindows::<U>::allocate_slots(hub, ws_id, &entry.float));
        let master_container = hub.allocate_container(Vec::new(), ws_id);
        let secondary_container = hub.allocate_container(Vec::new(), ws_id);
        let master_slots = Self::allocate_slots(hub, ws_id, &layout.master.children);
        let secondary_slots = Self::allocate_slots(hub, ws_id, &layout.secondary.children);
        slots.extend(master_slots.iter().chain(&secondary_slots).copied());
        let host = hub.monitors.get(hub.workspaces.get(ws_id).monitor);
        self.workspaces.insert(
            ws_id,
            WorkspaceState {
                master: Pane::new(master_container, master_slots, layout.master.display),
                secondary: Pane::new(
                    secondary_container,
                    secondary_slots,
                    layout.secondary.display,
                ),
                master_count: layout.master_count,
                master_ratio: layout.master_ratio,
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
        let containers = [state.master.container, state.secondary.container];
        let mut windows = Vec::new();
        for container in containers {
            for id in Self::pane_windows(hub, container) {
                windows.push((id, self.tile_border_box(hub, ws_id, id)));
            }
        }
        for &(id, _) in &windows {
            self.window_states.remove(&id);
        }
        for container in containers {
            hub.free_container(container);
        }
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
            tiling: PreferredTiling::Master(self.export_panes(hub, ws_id)),
            float: state.float_windows.export(hub),
            fullscreen: state.fullscreen_windows.export(hub),
        }
    }

    fn attach_window(
        &mut self,
        hub: &mut HubAccess<U>,
        id: WindowId,
        ws_id: WorkspaceId,
        mode: DisplayMode<U>,
        slot: Option<SlotId>,
        now: Instant,
    ) {
        match mode {
            DisplayMode::Tiling => self.attach_tiling_window(hub, id, ws_id, slot, now),
            DisplayMode::Float { border_box } => {
                hub.windows.get_mut(id).set_workspace(Some(ws_id));
                let state = self.workspaces.get_mut(&ws_id).unwrap();
                state.float_windows.attach(id, border_box);
            }
            DisplayMode::Fullscreen => {
                hub.windows.get_mut(id).set_workspace(Some(ws_id));
                let state = self.workspaces.get_mut(&ws_id).unwrap();
                state.fullscreen_windows.attach(id);
                hub.register_window(ws_id, id, now);
            }
        }
    }

    fn detach_window(
        &mut self,
        hub: &mut HubAccess<U>,
        id: WindowId,
        now: Instant,
    ) -> DisplayMode<U> {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("detaching window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        let mode = if let Some(border_box) = state.float_windows.detach(id) {
            DisplayMode::Float { border_box }
        } else if state.fullscreen_windows.detach(id) {
            DisplayMode::Fullscreen
        } else {
            self.detach_tiling_window(hub, ws_id, id);
            DisplayMode::Tiling
        };
        hub.remove_focus_children(ws_id, &[Child::Window(id)], now);
        mode
    }

    fn change_window_mode(
        &mut self,
        hub: &mut HubAccess<U>,
        id: WindowId,
        target: WindowMode,
        fallback_float_border_box: PixelRect<U>,
        now: Instant,
    ) {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("changing mode for an attached window");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        let source = if let Some(border_box) = state.float_windows.detach(id) {
            DisplayMode::Float { border_box }
        } else if state.fullscreen_windows.detach(id) {
            DisplayMode::Fullscreen
        } else {
            let border_box = self.tile_border_box(hub, ws_id, id);
            self.detach_tiling_window(hub, ws_id, id);
            DisplayMode::Float { border_box }
        };

        match target {
            WindowMode::Tiling => self.attach_tiling_window(hub, id, ws_id, None, now),
            WindowMode::Float => {
                let border_box = match source {
                    DisplayMode::Float { border_box } => border_box,
                    DisplayMode::Tiling | DisplayMode::Fullscreen => fallback_float_border_box,
                };
                self.workspaces
                    .get_mut(&ws_id)
                    .unwrap()
                    .float_windows
                    .attach(id, border_box);
            }
            WindowMode::Fullscreen => self
                .workspaces
                .get_mut(&ws_id)
                .unwrap()
                .fullscreen_windows
                .attach(id),
        }
    }

    fn set_fullscreen(&mut self, hub: &mut HubAccess<U>, window_id: WindowId, _now: Instant) {
        self.enter_fullscreen(hub, window_id);
    }

    fn unset_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        now: Instant,
    ) -> Option<Child> {
        self.exit_fullscreen(hub, window_id, now)
    }

    fn reveal_focus(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId, child: Child) {
        if let Child::Window(window_id) = child {
            let state = self.workspaces.get_mut(&ws_id).unwrap();
            if state.float_windows.contains(window_id) {
                state.float_windows.focus(window_id);
            } else if !state.fullscreen_windows.contains(window_id) {
                self.scroll_into_view(hub, ws_id);
            }
        }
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

    fn handle_action(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        action: StrategyAction,
        now: Instant,
    ) -> bool {
        let layout_is_visible = self.workspaces[&ws_id]
            .fullscreen_windows
            .topmost()
            .is_none();
        if let StrategyAction::TabClicked {
            container_id,
            index,
        } = action
        {
            return layout_is_visible && self.tab_clicked(hub, ws_id, container_id, index, now);
        }
        let Some(focused) = self.focused(hub, ws_id) else {
            return false;
        };
        let tiling_has_focus = matches!(focused, FocusedChild::Tiling(_));
        match action {
            StrategyAction::FocusDirection { direction, forward } if tiling_has_focus => {
                self.focus_direction(hub, ws_id, direction, forward, now)
            }
            StrategyAction::MoveDirection { direction, forward } if tiling_has_focus => {
                self.move_direction(hub, ws_id, direction, forward)
            }
            StrategyAction::ToggleContainerLayout if tiling_has_focus => {
                self.toggle_container_layout(hub, ws_id)
            }
            StrategyAction::FocusTab { forward } if tiling_has_focus => {
                self.focus_tab(hub, ws_id, forward, now)
            }
            StrategyAction::Grow if tiling_has_focus => self.resize_focused_pane(hub, ws_id, true),
            StrategyAction::Shrink if tiling_has_focus => {
                self.resize_focused_pane(hub, ws_id, false)
            }
            StrategyAction::FocusDirection { .. }
            | StrategyAction::MoveDirection { .. }
            | StrategyAction::ToggleContainerLayout
            | StrategyAction::FocusTab { .. }
            | StrategyAction::Grow
            | StrategyAction::Shrink => {
                tracing::debug!(workspace = %ws_id, layout = "master", reason = "selection_not_tiling", "Core layout action rejected");
                return false;
            }
            StrategyAction::MoreMaster if layout_is_visible => self.more(hub, ws_id),
            StrategyAction::FewerMaster if layout_is_visible => self.fewer(hub, ws_id),
            StrategyAction::TabClicked { .. }
            | StrategyAction::MoreMaster
            | StrategyAction::FewerMaster => {
                tracing::debug!(workspace = %ws_id, layout = "master", reason = "fullscreen_hides_layout", "Core layout action rejected");
                return false;
            }
            StrategyAction::ToggleFloat => self.toggle_float(hub, ws_id, focused, now),
            StrategyAction::ToggleFullscreen => self.toggle_fullscreen(hub, focused, now),
            StrategyAction::ToggleSpawnMode
            | StrategyAction::ToggleDirection
            | StrategyAction::FocusParent => {
                tracing::debug!(workspace = %ws_id, layout = "master", reason = "unsupported_action", "Core layout action rejected");
                return false;
            }
        }
        true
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

    fn apply_config(&mut self, hub: &mut HubAccess<U>, tiling: &TilingConfig) {
        let old_master_count = self.master_count;
        self.master_ratio = tiling.master.master_ratio;
        self.master_count = tiling.master.master_count;
        self.size_constraints = tiling.size_constraints;
        self.tab_bar_height = tiling.partition_tree.tab_bar_height;
        for ws_id in self.workspaces.keys().copied().collect::<Vec<_>>() {
            let needs_reconcile = self
                .workspaces
                .get(&ws_id)
                .map(|s| s.master_count.is_none() && old_master_count != self.master_count)
                .unwrap_or(false);
            if needs_reconcile {
                self.reconcile_master_count(hub, ws_id);
            }
            self.compute_placement(hub, ws_id);
        }
    }
}

impl<U: UnitKind> MasterStrategy<U> {
    pub(super) fn new(tiling: &TilingConfig) -> Self {
        Self {
            master_count: tiling.master.master_count,
            master_ratio: tiling.master.master_ratio,
            size_constraints: tiling.size_constraints,
            tab_bar_height: tiling.partition_tree.tab_bar_height,
            workspaces: FxHashMap::default(),
            window_states: FxHashMap::default(),
        }
    }
}

#[derive(Debug)]
struct WorkspaceState<U: UnitKind> {
    master: Pane<U>,
    secondary: Pane<U>,
    master_count: Option<usize>,
    master_ratio: Option<f64>,
    work_area: PixelRect<U>,
    scale: f64,
    float_windows: FloatWindows<U>,
    fullscreen_windows: FullscreenWindows,
}
