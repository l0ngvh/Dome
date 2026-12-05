use crate::geometry::{Coordinate, FractionalOffset};
use rustc_hash::FxHashMap;

use crate::core::MonitorSelector;
use crate::core::TilingConfig;
use crate::core::hub::HubAccess;
use crate::core::master::MasterStrategy;
use crate::core::matcher::WindowMode;
use crate::core::node::{
    Child, Constraints, ContainerId, Dimension, Direction, DisplayMode, FractionalLength, Length,
    LimitObservation, PixelRect, WindowId, WorkspaceId,
};
use crate::core::partition_tree::PartitionTreeStrategy;
use crate::core::scrolling::ScrollingStrategy;
use crate::core::slot::SlotId;
use crate::core::{PreferredWorkspace, SizeConstraints, Strategy};
use crate::publication::{MonitorLayout, SizeLimits};
use tokio::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StrategyAction {
    FocusDirection {
        direction: Direction,
        forward: bool,
    },
    MoveDirection {
        direction: Direction,
        forward: bool,
    },
    ToggleSpawnMode,
    ToggleDirection,
    ToggleContainerLayout,
    FocusParent,
    FocusTab {
        forward: bool,
    },
    TabClicked {
        container_id: ContainerId,
        index: usize,
    },
    Grow,
    Shrink,
    MoreMaster,
    FewerMaster,
    ToggleFloat,
    ToggleFullscreen,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TilingAction {
    Strategy(StrategyAction),
    FocusWorkspace {
        name: String,
        monitor: Option<String>,
    },
    MoveToWorkspace {
        name: String,
        monitor: Option<String>,
    },
    FocusMonitor {
        selector: MonitorSelector,
    },
    MoveToMonitor {
        selector: MonitorSelector,
    },
}

impl TilingAction {
    /// The tiling operation a wire action names, or `None` for an action that
    /// is not a tiling operation.
    pub(crate) fn from_action(action: &crate::action::Action) -> Option<Self> {
        use crate::action::Action;

        match action {
            Action::Focus { target } => Some(target.into()),
            Action::Move { target } => Some(target.into()),
            Action::Toggle { target } => Some(target.into()),
            Action::Master { target } => Some(target.into()),
            Action::Grow => Some(StrategyAction::Grow.into()),
            Action::Shrink => Some(StrategyAction::Shrink.into()),
            Action::Execute { .. }
            | Action::Exit
            | Action::Close
            | Action::UnminimizeWindow { .. }
            | Action::Mode { .. } => None,
        }
    }
}

impl From<StrategyAction> for TilingAction {
    fn from(action: StrategyAction) -> Self {
        Self::Strategy(action)
    }
}

impl From<&crate::action::FocusTarget> for TilingAction {
    fn from(target: &crate::action::FocusTarget) -> Self {
        use crate::action::{FocusTarget, TabDirection};

        let directional =
            |direction, forward| StrategyAction::FocusDirection { direction, forward }.into();
        match target {
            FocusTarget::Up => directional(Direction::Vertical, false),
            FocusTarget::Down => directional(Direction::Vertical, true),
            FocusTarget::Left => directional(Direction::Horizontal, false),
            FocusTarget::Right => directional(Direction::Horizontal, true),
            FocusTarget::Parent => StrategyAction::FocusParent.into(),
            FocusTarget::Tab { direction } => StrategyAction::FocusTab {
                forward: matches!(direction, TabDirection::Next),
            }
            .into(),
            FocusTarget::Workspace { name, monitor } => Self::FocusWorkspace {
                name: name.clone(),
                monitor: monitor.clone(),
            },
            FocusTarget::Monitor { target } => Self::FocusMonitor {
                selector: target.into(),
            },
        }
    }
}

impl From<&crate::action::MoveTarget> for TilingAction {
    fn from(target: &crate::action::MoveTarget) -> Self {
        use crate::action::MoveTarget;

        let directional =
            |direction, forward| StrategyAction::MoveDirection { direction, forward }.into();
        match target {
            MoveTarget::Up => directional(Direction::Vertical, false),
            MoveTarget::Down => directional(Direction::Vertical, true),
            MoveTarget::Left => directional(Direction::Horizontal, false),
            MoveTarget::Right => directional(Direction::Horizontal, true),
            MoveTarget::Workspace { name, monitor } => Self::MoveToWorkspace {
                name: name.clone(),
                monitor: monitor.clone(),
            },
            MoveTarget::Monitor { target } => Self::MoveToMonitor {
                selector: target.into(),
            },
        }
    }
}

impl From<&crate::action::ToggleTarget> for TilingAction {
    fn from(target: &crate::action::ToggleTarget) -> Self {
        use crate::action::ToggleTarget;

        match target {
            ToggleTarget::Spawn => StrategyAction::ToggleSpawnMode.into(),
            ToggleTarget::Direction => StrategyAction::ToggleDirection.into(),
            ToggleTarget::Layout => StrategyAction::ToggleContainerLayout.into(),
            ToggleTarget::Float => StrategyAction::ToggleFloat.into(),
            ToggleTarget::Fullscreen => StrategyAction::ToggleFullscreen.into(),
        }
    }
}

impl From<&crate::action::MasterTarget> for TilingAction {
    fn from(target: &crate::action::MasterTarget) -> Self {
        use crate::action::MasterTarget;

        match target {
            MasterTarget::More => StrategyAction::MoreMaster.into(),
            MasterTarget::Fewer => StrategyAction::FewerMaster.into(),
        }
    }
}

/// The focus a strategy selects on one workspace, with its display mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum FocusedChild {
    Fullscreen(WindowId),
    Float(WindowId),
    Tiling(Child),
}

/// Owns all non-minimized windows on its workspaces, including their modes, stacking and focus.
/// Float support and the fullscreen toggle are optional. App-controlled fullscreen is required.
/// A method changing layout computes placement before returning. No method selects a free
/// matching window slot or holds or releases one. Held slots may be inspected for placement.
pub(super) trait TilingStrategy<U: crate::UnitKind>: std::fmt::Debug {
    fn create_workspace(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        entry: &PreferredWorkspace,
    ) -> Vec<SlotId>;

    fn clear_workspace(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
    ) -> Vec<(WindowId, PixelRect<U>)>;

    fn export_workspace(&self, hub: &HubAccess<U>, ws_id: WorkspaceId) -> PreferredWorkspace;

    fn attach_window(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        ws_id: WorkspaceId,
        mode: DisplayMode<U>,
        slot: Option<SlotId>,
        now: Instant,
    );

    fn attach_container(
        &mut self,
        hub: &mut HubAccess<U>,
        container_id: ContainerId,
        ws_id: WorkspaceId,
        now: Instant,
    ) -> Child {
        let windows = hub.take_windows(Child::Container(container_id));
        let produced = windows
            .first()
            .copied()
            .map(Child::Window)
            .expect("an attached container holds a window");
        for &window_id in &windows {
            self.attach_window(hub, window_id, ws_id, DisplayMode::Tiling, None, now);
        }
        produced
    }

    fn detach_window(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        now: Instant,
    ) -> DisplayMode<U>;

    /// Changes one attached window's arrangement membership without removing its
    /// workspace focus entry. `fallback_float_border_box` is used when the source
    /// mode has no rectangle to preserve.
    fn change_window_mode(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        target: WindowMode,
        fallback_float_border_box: PixelRect<U>,
        now: Instant,
    );

    fn detach_container(
        &mut self,
        _hub: &mut HubAccess<U>,
        _container_id: ContainerId,
        _ws_id: WorkspaceId,
        _now: Instant,
    ) {
        unreachable!("this strategy never reports a focused container");
    }

    fn set_fullscreen(&mut self, hub: &mut HubAccess<U>, window_id: WindowId, now: Instant);

    fn unset_fullscreen(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        now: Instant,
    ) -> Option<Child>;
    fn handle_action(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        action: StrategyAction,
        now: Instant,
    ) -> bool;

    fn reveal_focus(&mut self, hub: &HubAccess<U>, ws_id: WorkspaceId, child: Child);

    fn window_display_mode(
        &self,
        ws_id: WorkspaceId,
        window_id: WindowId,
    ) -> crate::publication::DisplayMode;

    fn update_work_area(
        &mut self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        work_area: PixelRect<U>,
        scale: f64,
    );

    fn update_window_size_limits(
        &mut self,
        hub: &mut HubAccess<U>,
        window_id: WindowId,
        observed: LimitObservation<U>,
    );

    fn collect_placements(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        highlighted: bool,
    ) -> MonitorLayout<U>;

    fn apply_config(&mut self, hub: &mut HubAccess<U>, tiling: &TilingConfig);
}

/// Resolve one tiling window's effective constraints, in border-box space.
///
/// `Window::limits` records what the app asked for, which describes its content
/// area, so each per-window limit gains `2 * border` here. The global
/// `size_constraints` are already border-box and must not be outset, or what a
/// percentage means would start depending on `border_size`.
///
/// A per-window max tightens the global max, it does not replace it. An app that
/// declares a huge cap would otherwise escape the configured one.
pub(super) fn window_constraints<U: crate::UnitKind>(
    hub: &HubAccess<U>,
    size_constraints: &SizeConstraints,
    wid: WindowId,
    work_area: PixelRect<U>,
    scale: f64,
) -> Constraints<U> {
    let window = hub.windows.get(wid);
    let screen_width = FractionalLength::from_pixels(work_area.width());
    let screen_height = FractionalLength::from_pixels(work_area.height());

    let global_min_w = size_constraints.minimum_width.resolve(screen_width, scale);
    let global_min_h = size_constraints
        .minimum_height
        .resolve(screen_height, scale);
    let global_max_w = size_constraints.maximum_width.resolve(screen_width, scale);
    let global_max_h = size_constraints
        .maximum_height
        .resolve(screen_height, scale);

    let outset = FractionalLength::from_pixels(hub.border_for_scale(scale) * 2);
    let limits = window.limits();
    // Filter before the outset. A non-positive stored limit is not a limit at all, and outsetting
    // it first would turn it into a spurious `2 * border` cap that collapses the slot.
    let outset_limit = |v: Option<FractionalLength<U>>| {
        v.filter(|v| *v > FractionalLength::ZERO)
            .map_or(FractionalLength::ZERO, |v| v + outset)
    };
    let win_min_w = outset_limit(limits.min_width);
    let win_min_h = outset_limit(limits.min_height);
    let win_max_w = outset_limit(limits.max_width);
    let win_max_h = outset_limit(limits.max_height);

    let max_w = tighter_max(win_max_w, global_max_w);
    let max_h = tighter_max(win_max_h, global_max_h);

    let min_w = if max_w > FractionalLength::ZERO {
        win_min_w.max(global_min_w).min(max_w)
    } else {
        win_min_w.max(global_min_w)
    };
    let min_h = if max_h > FractionalLength::ZERO {
        win_min_h.max(global_min_h).min(max_h)
    } else {
        win_min_h.max(global_min_h)
    };

    Constraints {
        min_width: min_w,
        min_height: min_h,
        max_width: max_w,
        max_height: max_h,
    }
}

/// `FractionalLength::ZERO` means no cap, so it cannot take part in a plain `min`.
pub(super) fn tighter_max<U>(
    a: FractionalLength<U>,
    b: FractionalLength<U>,
) -> FractionalLength<U> {
    if a > FractionalLength::ZERO && b > FractionalLength::ZERO {
        a.min(b)
    } else {
        a.max(b)
    }
}

/// The size a capped child takes in `slot_extent`, with the offset that centers it there.
pub(super) fn apply_max_constraint<U>(
    max: FractionalLength<U>,
    slot_extent: FractionalLength<U>,
) -> (FractionalLength<U>, FractionalOffset<U>) {
    let size = if max > FractionalLength::ZERO && max < slot_extent {
        max
    } else {
        slot_extent
    };
    let offset = (slot_extent - size) / 2.0;
    (size, offset.max(FractionalOffset::ZERO))
}

pub(super) use crate::geometry::translate;

/// Zero height when the container is not tabbed.
pub(super) fn tab_bar_band<U>(
    border_box: PixelRect<U>,
    dim: Dimension<U>,
    screen: PixelRect<U>,
    tab_bar_length: FractionalLength<U>,
    is_tabbed: bool,
) -> PixelRect<U> {
    let band_height = if is_tabbed {
        let content_top = screen.y() + Coordinate::round(dim.y + tab_bar_length).offset();
        (content_top - border_box.y()).to_length()
    } else {
        Length::ZERO
    };
    PixelRect::from_pixels(
        border_box.x(),
        border_box.y(),
        border_box.width(),
        band_height,
    )
}

pub(super) fn visible_tab_bar_band<U>(
    tab_bar_band: PixelRect<U>,
    visible_border_box: PixelRect<U>,
) -> PixelRect<U> {
    tab_bar_band
        .clip(visible_border_box)
        .unwrap_or(PixelRect::ZERO)
}

/// The windows and tabbed containers a strategy's tiling layer shows, before floats join them.
pub(super) type TiledPlacements<U> = (
    Vec<(crate::WindowHandle, crate::publication::WorkspaceEntry<U>)>,
    Vec<crate::publication::TabbedContainer<U>>,
);

/// The layout of a workspace that `window_id` covers in fullscreen. The window is fitted to
/// its known limits and centered in the work area of the workspace's monitor.
pub(super) fn fullscreen_layout<U: crate::UnitKind>(
    hub: &HubAccess<U>,
    ws_id: WorkspaceId,
    window_id: WindowId,
) -> MonitorLayout<U> {
    let window = hub.windows.get(window_id);
    let work_area = hub
        .monitors
        .get(hub.workspaces.get(ws_id).monitor)
        .work_area;
    let limits = window.limits();
    MonitorLayout::Fullscreen {
        window: window.handle,
        rectangle: fitted_fullscreen_rectangle(work_area, limits),
        limits,
    }
}

pub(super) fn container_tabs<U: crate::UnitKind>(
    hub: &HubAccess<U>,
    id: ContainerId,
) -> Vec<crate::TabEntry> {
    hub.containers
        .get(id)
        .children()
        .iter()
        .map(|&child| crate::TabEntry {
            child: match child {
                Child::Window(id) => crate::Child::Window(hub.windows.get(id).handle),
                Child::Container(id) => crate::Child::Container(id),
            },
            title: match child {
                Child::Window(id) => hub.windows.get(id).title().to_owned(),
                Child::Container(_) => "Container".to_owned(),
            },
        })
        .collect()
}

/// Distribute `container_size` across `constraints` so every child whose
/// (min, max) range straddles the result receives the same uniform size.
pub(super) fn distribute_space<U>(
    constraints: &[(FractionalLength<U>, FractionalLength<U>)],
    container_size: FractionalLength<U>,
) -> Vec<FractionalLength<U>> {
    let constraints: Vec<(FractionalLength<U>, FractionalLength<U>)> = constraints
        .iter()
        .map(|&(min, max)| {
            let max = if max == FractionalLength::ZERO {
                FractionalLength::new(f64::INFINITY)
            } else {
                max
            };
            (min, max)
        })
        .collect();

    let sum_mins: FractionalLength<U> = constraints.iter().map(|(min, _)| *min).sum();
    if sum_mins >= container_size {
        return constraints.iter().map(|(min, _)| *min).collect();
    }

    let all_finite = constraints.iter().all(|(_, max)| max.value().is_finite());
    if all_finite {
        let sum_maxes: FractionalLength<U> = constraints.iter().map(|(_, max)| *max).sum();
        if sum_maxes <= container_size {
            return constraints.iter().map(|(_, max)| *max).collect();
        }
    }

    let mut uniform_low = 0.0_f64;
    let mut uniform_high = container_size.value();
    const EPSILON: f64 = 0.001;

    // Binary search converges in ~log2(container_size / EPSILON) iterations,
    // typically ~24 for monitor-sized inputs.
    for _ in 0..64 {
        if uniform_high - uniform_low <= EPSILON {
            break;
        }
        let uniform_candidate = (uniform_low + uniform_high) / 2.0;
        let total: f64 = constraints
            .iter()
            .map(|(min, max)| uniform_candidate.clamp(min.value(), max.value()))
            .sum();
        if total > container_size.value() {
            uniform_high = uniform_candidate;
        } else {
            uniform_low = uniform_candidate;
        }
    }

    constraints
        .iter()
        .map(|(min, max)| FractionalLength::new(uniform_low.clamp(min.value(), max.value())))
        .collect()
}

#[derive(Debug)]
pub(super) struct StrategySet<U: crate::UnitKind> {
    partition_tree: PartitionTreeStrategy<U>,
    master: MasterStrategy<U>,
    scrolling: ScrollingStrategy<U>,
    kinds: FxHashMap<WorkspaceId, Strategy>,
}

impl<U: crate::UnitKind> StrategySet<U> {
    pub(super) fn new(tiling: &TilingConfig) -> Self {
        Self {
            partition_tree: PartitionTreeStrategy::new(tiling),
            master: MasterStrategy::new(tiling),
            scrolling: ScrollingStrategy::new(tiling),
            kinds: FxHashMap::default(),
        }
    }

    pub(super) fn create_workspace(
        &mut self,
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
    ) -> Vec<SlotId> {
        let monitor = hub.origin_monitor_name(ws_id);
        let name = &hub.workspaces.get(ws_id).name;
        let entry = hub
            .preferred_layouts
            .workspace(&monitor, name)
            .cloned()
            .unwrap_or_else(|| PreferredWorkspace::empty(hub.tiling.layout));
        let kind = entry.tiling.strategy();
        self.kinds.insert(ws_id, kind);
        self.get_mut(kind).create_workspace(hub, ws_id, &entry)
    }

    pub(super) fn for_workspace(&self, ws_id: WorkspaceId) -> &dyn TilingStrategy<U> {
        self.get(self.kind_of(ws_id))
    }

    pub(super) fn for_workspace_mut(&mut self, ws_id: WorkspaceId) -> &mut dyn TilingStrategy<U> {
        let kind = self.kind_of(ws_id);
        self.get_mut(kind)
    }

    pub(super) fn apply_config(&mut self, hub: &mut HubAccess<U>, tiling: &TilingConfig) {
        self.partition_tree.apply_config(hub, tiling);
        self.master.apply_config(hub, tiling);
        self.scrolling.apply_config(hub, tiling);
    }

    fn kind_of(&self, ws_id: WorkspaceId) -> Strategy {
        *self
            .kinds
            .get(&ws_id)
            .unwrap_or_else(|| panic!("workspace {ws_id:?} not registered with StrategySet"))
    }

    fn get(&self, kind: Strategy) -> &dyn TilingStrategy<U> {
        match kind {
            Strategy::PartitionTree => &self.partition_tree,
            Strategy::Master => &self.master,
            Strategy::Scrolling => &self.scrolling,
        }
    }

    fn get_mut(&mut self, kind: Strategy) -> &mut dyn TilingStrategy<U> {
        match kind {
            Strategy::PartitionTree => &mut self.partition_tree,
            Strategy::Master => &mut self.master,
            Strategy::Scrolling => &mut self.scrolling,
        }
    }
}

fn fitted_fullscreen_rectangle<U: crate::UnitKind>(
    work_area: PixelRect<U>,
    limits: SizeLimits<U>,
) -> PixelRect<U> {
    let mut w = work_area.width().value();
    let mut h = work_area.height().value();

    if let Some(max_w) = limits.max_width {
        let rounded = crate::Length::round(max_w).value();
        w = std::cmp::min(w, rounded);
    }
    if let Some(max_h) = limits.max_height {
        let rounded = crate::Length::round(max_h).value();
        h = std::cmp::min(h, rounded);
    }

    w = std::cmp::min(w, work_area.width().value());
    h = std::cmp::min(h, work_area.height().value());

    let dx = (work_area.width().value() - w) / 2;
    let dy = (work_area.height().value() - h) / 2;
    let x = work_area.x().value() + dx as i32;
    let y = work_area.y().value() + dy as i32;

    PixelRect::new(x, y, w, h)
}
