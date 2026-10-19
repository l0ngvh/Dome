use crate::geometry::FractionalOffset;
mod actions;
mod column;
mod config;
mod float;
mod focus;
mod fullscreen;
mod placement;
mod preferred_layout;
mod resize;
mod scroll;

use rustc_hash::FxHashMap;

pub(crate) use config::ScrollingConfig;
pub(crate) use preferred_layout::ColumnConfig;
use preferred_layout::PreferredColumnSlot;

use crate::UnitKind;
use crate::core::float::FloatWindows;
use crate::core::fullscreen::FullscreenWindows;
use crate::core::hub::{HubAccess, MonitorLayout};
use crate::core::node::{
    Child, ContainerId, Dimension, Direction, DisplayMode, LimitObservation, PixelRect, WindowId,
    WorkspaceId,
};
use crate::core::slot::SlotId;
use crate::core::strategy::{FocusedChild, StrategyAction, TilingStrategy, WorkspaceSelection};
use crate::core::{
    PreferredTiling, PreferredWorkspace, SizeConstraint, SizeConstraints, TilingConfig,
};

/// A row of columns that scrolls sideways. Each column stacks its windows top to bottom, and
/// they share the column height. A row narrower than the work area is centered. A wider row runs
/// past the edge, and the workspace's horizontal offset and each column's vertical offset reveal
/// the part outside the work area.
#[derive(Debug)]
pub(super) struct ScrollingStrategy<U: UnitKind> {
    workspaces: FxHashMap<WorkspaceId, WorkspaceState<U>>,
    window_states: FxHashMap<WindowId, WindowState<U>>,
    column_width: SizeConstraint,
    size_constraints: SizeConstraints,
}

impl<U: UnitKind> TilingStrategy<U> for ScrollingStrategy<U> {
    fn create_workspace(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        entry: &PreferredWorkspace,
    ) -> Vec<SlotId> {
        let PreferredTiling::Scrolling(layout) = &entry.tiling else {
            unreachable!("scrolling got a {:?} entry", entry.tiling.strategy());
        };
        let mut slots = FullscreenWindows::allocate_slots(hub, ws_id, &entry.fullscreen);
        slots.extend(FloatWindows::<U>::allocate_slots(hub, ws_id, &entry.float));
        let column_slots = Self::allocate_column_slots(hub, ws_id, &layout.columns);
        slots.extend(
            column_slots
                .iter()
                .flat_map(|column| column.slots.iter())
                .copied(),
        );
        let host = hub.monitors.get(hub.workspaces.get(ws_id).monitor);
        self.workspaces.insert(
            ws_id,
            WorkspaceState {
                column_slots,
                column_width: layout.column_width,
                columns: Vec::new(),
                focus_history: Vec::new(),
                selected_column: None,
                x_offset: FractionalOffset::ZERO,
                work_area: host.work_area,
                scale: host.layout_scale(),
                selection: WorkspaceSelection::None,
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
        let mut windows = Vec::new();
        for column in &state.columns {
            for id in Self::column_windows(hub, column.container) {
                windows.push((id, self.tile_border_box(hub, ws_id, id)));
            }
        }
        for &(id, _) in &windows {
            self.window_states.remove(&id);
        }
        let mut state = self.workspaces.remove(&ws_id).unwrap();
        for column in &state.columns {
            hub.free_container(column.container);
        }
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
            tiling: PreferredTiling::Scrolling(self.export_columns(hub, ws_id)),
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
    ) {
        match mode {
            DisplayMode::Tiling => self.attach_tiling_window(hub, ws_id, id, slot),
            DisplayMode::Float { border_box } => {
                hub.windows.get_mut(id).set_workspace(Some(ws_id));
                let state = self.workspaces.get_mut(&ws_id).unwrap();
                state.float_windows.attach(id, border_box);
            }
            DisplayMode::Fullscreen => {
                hub.windows.get_mut(id).set_workspace(Some(ws_id));
                let state = self.workspaces.get_mut(&ws_id).unwrap();
                state.fullscreen_windows.attach(id);
            }
        }
    }

    fn attach_container(
        &mut self,
        hub: &mut HubAccess<U>,
        container_id: ContainerId,
        ws_id: WorkspaceId,
    ) {
        self.attach_column(hub, ws_id, container_id);
    }

    fn detach_window(&mut self, hub: &mut HubAccess<U>, id: WindowId) -> DisplayMode<U> {
        let ws_id = hub
            .windows
            .get(id)
            .workspace()
            .expect("detaching window has a workspace");
        let focused = self.focused(ws_id);
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        let mode = if let Some(border_box) = state.float_windows.detach(id) {
            DisplayMode::Float { border_box }
        } else if state.fullscreen_windows.detach(id) {
            DisplayMode::Fullscreen
        } else {
            self.detach_tiling_window(hub, ws_id, id);
            DisplayMode::Tiling
        };
        if focused.is_some_and(|focused| focused.child() == Child::Window(id)) {
            let state = self.workspaces.get_mut(&ws_id).unwrap();
            state.selection = state.selection.replacement(
                state.fullscreen_windows.topmost(),
                state.float_windows.topmost(),
                state.focused_window().is_some(),
            );
        }
        mode
    }

    fn detach_container(
        &mut self,
        hub: &mut HubAccess<U>,
        container_id: ContainerId,
        ws_id: WorkspaceId,
    ) {
        self.detach_column(hub, ws_id, container_id);
    }

    fn set_fullscreen(&mut self, hub: &mut HubAccess<U>, window_id: WindowId) {
        self.enter_fullscreen(hub, window_id);
    }

    fn unset_fullscreen(&mut self, hub: &mut HubAccess<U>, window_id: WindowId) {
        self.exit_fullscreen(hub, window_id);
    }

    fn handle_action(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        action: StrategyAction,
    ) -> bool {
        let Some(focused) = self.focused(ws_id) else {
            return false;
        };
        let tiling_has_focus = matches!(focused, FocusedChild::Tiling(_));
        match action {
            StrategyAction::FocusDirection { direction, forward } if tiling_has_focus => {
                self.focus_direction(hub, ws_id, direction, forward)
            }
            StrategyAction::MoveDirection { direction, forward } if tiling_has_focus => {
                self.move_direction(hub, ws_id, direction, forward)
            }
            StrategyAction::ToggleSpawnMode if tiling_has_focus => self.toggle_spawn_mode(ws_id),
            StrategyAction::FocusParent if tiling_has_focus => self.focus_parent(hub, ws_id),
            StrategyAction::Grow if tiling_has_focus => {
                self.resize_focused_column(hub, ws_id, true)
            }
            StrategyAction::Shrink if tiling_has_focus => {
                self.resize_focused_column(hub, ws_id, false)
            }
            StrategyAction::FocusDirection { .. }
            | StrategyAction::MoveDirection { .. }
            | StrategyAction::ToggleSpawnMode
            | StrategyAction::FocusParent
            | StrategyAction::Grow
            | StrategyAction::Shrink => {
                tracing::debug!(workspace = %ws_id, layout = "scrolling", reason = "selection_not_tiling", "Core layout action rejected");
                return false;
            }
            StrategyAction::ToggleFloat => self.toggle_float(hub, ws_id, focused),
            StrategyAction::ToggleFullscreen => self.toggle_fullscreen(hub, focused),
            StrategyAction::ToggleDirection
            | StrategyAction::ToggleContainerLayout
            | StrategyAction::FocusTab { .. }
            | StrategyAction::TabClicked { .. }
            | StrategyAction::MoreMaster
            | StrategyAction::FewerMaster => {
                tracing::debug!(workspace = %ws_id, layout = "scrolling", reason = "unsupported_action", "Core layout action rejected");
                return false;
            }
        }
        true
    }

    fn set_focus(&mut self, hub: &mut HubAccess<U>, window_id: WindowId) {
        let ws_id = hub
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        if state.fullscreen_windows.contains(window_id) {
            state.selection = WorkspaceSelection::Fullscreen {
                window_id,
                prefer_float: false,
            };
        } else if state.float_windows.focus(window_id) {
            state.selection = WorkspaceSelection::Float(window_id);
        } else {
            self.focus_tiling(hub, ws_id, window_id);
        }
    }

    fn retain_fullscreen_selection(&mut self, ws_id: WorkspaceId, window_id: WindowId) {
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        assert!(state.fullscreen_windows.contains(window_id));
        state.selection = state.selection.replacement(
            Some(window_id),
            state.float_windows.topmost(),
            state.focused_window().is_some(),
        );
    }

    fn reset_focus(&mut self, hub: &mut HubAccess<U>, ws_id: WorkspaceId) {
        let state = self.workspaces.get_mut(&ws_id).unwrap();
        state.selection = state
            .float_windows
            .topmost()
            .map_or(WorkspaceSelection::None, WorkspaceSelection::Float)
            .replacement(
                state.fullscreen_windows.topmost(),
                state.float_windows.topmost(),
                state.focused_window().is_some(),
            );
        self.compute_placement(hub, ws_id);
    }

    fn focused_child(&self, ws_id: WorkspaceId) -> Option<Child> {
        self.focused(ws_id).map(FocusedChild::child)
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
        let focused = self.focused(ws_id);
        if let Some(id) = self.workspaces[&ws_id].fullscreen_windows.topmost() {
            return MonitorLayout::Fullscreen(hub.windows.get(id).handle);
        }
        let (tiling_windows, containers) = self.collect_tiling_placements(
            hub,
            ws_id,
            highlighted && matches!(focused, Some(FocusedChild::Tiling(_))),
        );
        let float_windows = self.workspaces[&ws_id].float_windows.collect_placements(
            hub,
            ws_id,
            match (highlighted, focused) {
                (true, Some(FocusedChild::Float(id))) => Some(id),
                _ => None,
            },
        );
        MonitorLayout::Normal {
            tiling_windows,
            float_windows,
            containers,
        }
    }

    fn apply_config(&mut self, hub: &mut HubAccess<U>, tiling: &TilingConfig) {
        self.column_width = tiling.scrolling.column_width;
        self.size_constraints = tiling.size_constraints;
        let column_width = self.column_width;
        for ws_id in self.workspaces.keys().copied().collect::<Vec<_>>() {
            // A workspace that `layout.lua` names keeps the widths its entry and its resizes set.
            if !has_preferred_layout(hub, ws_id) {
                for column in &mut self.workspaces.get_mut(&ws_id).unwrap().columns {
                    column.width = column_width;
                }
            }
            self.compute_placement(hub, ws_id);
        }
    }
}

impl<U: UnitKind> ScrollingStrategy<U> {
    pub(super) fn new(tiling: &TilingConfig) -> Self {
        Self {
            workspaces: FxHashMap::default(),
            window_states: FxHashMap::default(),
            column_width: tiling.scrolling.column_width,
            size_constraints: tiling.size_constraints,
        }
    }
}

fn has_preferred_layout<U: crate::UnitKind>(hub: &HubAccess<U>, ws_id: WorkspaceId) -> bool {
    let name = &hub.workspaces.get(ws_id).name;
    hub.preferred_layouts
        .workspace(&hub.origin_monitor_name(ws_id), name)
        .is_some()
}

#[derive(Debug)]
struct WorkspaceState<U: UnitKind> {
    column_slots: Vec<PreferredColumnSlot>,
    /// `None` falls back to `scrolling.column_width`.
    column_width: Option<SizeConstraint>,
    columns: Vec<Column<U>>,
    /// Ordered from most to least recently focused.
    focus_history: Vec<WindowId>,
    /// The container of the column selected as a whole rather than one of its windows. That
    /// column holds the tiling focus, and the workspace reports it as its focused container while
    /// no float or fullscreen window has focus. A float or fullscreen window that takes focus
    /// leaves the selection in place.
    selected_column: Option<ContainerId>,
    /// Left edge of the viewport in unscrolled workspace space.
    x_offset: FractionalOffset<U>,
    work_area: PixelRect<U>,
    scale: f64,
    selection: WorkspaceSelection,
    float_windows: FloatWindows<U>,
    fullscreen_windows: FullscreenWindows,
}

#[derive(Debug)]
struct Column<U = crate::geometry::Logical> {
    /// A hub container holding the column's windows top to bottom. Never empty.
    container: ContainerId,
    width: SizeConstraint,
    /// Top edge of the viewport over this column.
    y_offset: FractionalOffset<U>,
    /// The index into `WorkspaceState::column_slots` of the column slot that opened this column.
    /// `None` for a column that the spawn rules or a move opened.
    occupy: Option<usize>,
}

#[derive(Debug)]
struct WindowState<U = crate::geometry::Logical> {
    /// Border-box dimension, in layout space.
    dimension: Dimension<U>,
    /// Where the next window opens while this window has focus.
    spawn_direction: Direction,
}
