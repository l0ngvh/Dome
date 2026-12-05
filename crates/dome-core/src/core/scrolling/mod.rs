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
use tokio::time::Instant;

pub(crate) use config::ScrollingConfig;
pub(crate) use preferred_layout::ColumnConfig;
use preferred_layout::PreferredColumnSlot;

use crate::UnitKind;
use crate::core::float::FloatWindows;
use crate::core::fullscreen::FullscreenWindows;
use crate::core::hub::HubAccess;
use crate::core::matcher::WindowMode;
use crate::core::node::{
    Child, ContainerId, Dimension, Direction, DisplayMode, LimitObservation, PixelRect, WindowId,
    WorkspaceId,
};
use crate::core::slot::SlotId;
use crate::core::strategy::{FocusedChild, StrategyAction, TilingStrategy};
use crate::core::{
    PreferredTiling, PreferredWorkspace, SizeConstraint, SizeConstraints, TilingConfig,
};
use crate::publication::MonitorLayout;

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
                x_offset: FractionalOffset::ZERO,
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
        now: Instant,
    ) {
        match mode {
            DisplayMode::Tiling => self.attach_tiling_window(hub, ws_id, id, slot, now),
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

    fn attach_container(
        &mut self,
        hub: &mut HubAccess<U>,
        container_id: ContainerId,
        ws_id: WorkspaceId,
        now: Instant,
    ) -> Child {
        self.attach_column(hub, ws_id, container_id, now)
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
        if let Some(border_box) = state.float_windows.detach(id) {
            DisplayMode::Float { border_box }
        } else if state.fullscreen_windows.detach(id) {
            DisplayMode::Fullscreen
        } else {
            self.detach_tiling_window(hub, ws_id, id, now);
            DisplayMode::Tiling
        }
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
            self.detach_tiling_window(hub, ws_id, id, now);
            DisplayMode::Float { border_box }
        };

        match target {
            WindowMode::Tiling => self.attach_tiling_window(hub, ws_id, id, None, now),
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

    fn detach_container(
        &mut self,
        hub: &mut HubAccess<U>,
        container_id: ContainerId,
        ws_id: WorkspaceId,
        now: Instant,
    ) {
        self.detach_column(hub, ws_id, container_id, now);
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
                self.focus_direction(hub, ws_id, direction, forward, now)
            }
            StrategyAction::MoveDirection { direction, forward } if tiling_has_focus => {
                self.move_direction(hub, ws_id, direction, forward)
            }
            StrategyAction::ToggleSpawnMode if tiling_has_focus => {
                self.toggle_spawn_mode(hub, ws_id)
            }
            StrategyAction::FocusParent if tiling_has_focus => self.focus_parent(hub, ws_id, now),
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
            StrategyAction::ToggleFloat => self.toggle_float(hub, ws_id, focused, now),
            StrategyAction::ToggleFullscreen => self.toggle_fullscreen(hub, focused, now),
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

    fn reveal_focus(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId, child: Child) {
        match child {
            Child::Container(container) => {
                if self.workspaces[&ws_id]
                    .columns
                    .iter()
                    .any(|entry| entry.container == container)
                {
                    let dimensions = self.column_dimensions(hub, ws_id);
                    self.scroll_into_view(hub, ws_id, &dimensions);
                }
            }
            Child::Window(window) => {
                if self.workspaces[&ws_id].float_windows.contains(window) {
                    self.workspaces
                        .get_mut(&ws_id)
                        .unwrap()
                        .float_windows
                        .focus(window);
                } else if !self.workspaces[&ws_id].fullscreen_windows.contains(window) {
                    let dimensions = self.column_dimensions(hub, ws_id);
                    self.scroll_into_view(hub, ws_id, &dimensions);
                }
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
    /// Width for a column of this workspace that has no width of its own. `None` means the
    /// global `scrolling.column_width` applies.
    column_width: Option<SizeConstraint>,
    columns: Vec<Column<U>>,
    /// Left edge of the viewport in unscrolled workspace space.
    x_offset: FractionalOffset<U>,
    work_area: PixelRect<U>,
    scale: f64,
    float_windows: FloatWindows<U>,
    fullscreen_windows: FullscreenWindows,
}

#[derive(Debug)]
struct Column<U = crate::geometry::Logical> {
    /// The named container always holds at least one window.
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
