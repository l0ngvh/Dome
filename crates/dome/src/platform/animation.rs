use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio::time::Instant;

use dome_core::{
    ContainerId, DisplayMode, MonitorLayout, PixelRect, PublishedState, UnitKind, WindowHandle,
    WorkspaceEntry,
};

use crate::platform::scene::TabBandGeometry;

const ANIMATION_DURATION: Duration = Duration::from_millis(180);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum RectangleProgress<U> {
    Running(PixelRect<U>),
    Complete(PixelRect<U>),
}

#[derive(Debug, Clone, Copy)]
pub(in crate::platform) struct RectangleAnimation<U> {
    start: PixelRect<U>,
    target: PixelRect<U>,
    started_at: Instant,
}

impl<U: UnitKind> RectangleAnimation<U> {
    pub(in crate::platform) fn start(
        start: PixelRect<U>,
        target: PixelRect<U>,
        now: Instant,
    ) -> Self {
        Self {
            start,
            target,
            started_at: now,
        }
    }

    pub(in crate::platform) fn target(&self) -> PixelRect<U> {
        self.target
    }

    pub(in crate::platform) fn frame(&self, now: Instant) -> RectangleProgress<U> {
        let elapsed = now.saturating_duration_since(self.started_at);
        if elapsed >= ANIMATION_DURATION {
            return RectangleProgress::Complete(self.target);
        }
        let linear = elapsed.as_secs_f64() / ANIMATION_DURATION.as_secs_f64();
        let progress = 1.0 - (1.0 - linear).powi(3);
        RectangleProgress::Running(interpolate_edges(self.start, self.target, progress))
    }

    pub(in crate::platform) fn retarget(&mut self, target: PixelRect<U>, now: Instant) {
        let start = match self.frame(now) {
            RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
        };
        *self = Self::start(start, target, now);
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::platform) struct RectanglePairAnimation<U> {
    full: RectangleAnimation<U>,
    visible: RectangleAnimation<U>,
}

impl<U: UnitKind> RectanglePairAnimation<U> {
    pub(in crate::platform) fn start(
        start_full: PixelRect<U>,
        start_visible: PixelRect<U>,
        target_full: PixelRect<U>,
        target_visible: PixelRect<U>,
        now: Instant,
    ) -> Self {
        Self {
            full: RectangleAnimation::start(start_full, target_full, now),
            visible: RectangleAnimation::start(start_visible, target_visible, now),
        }
    }

    pub(in crate::platform) fn target(&self) -> (PixelRect<U>, PixelRect<U>) {
        (self.full.target(), self.visible.target())
    }

    pub(in crate::platform) fn frame(
        &self,
        now: Instant,
    ) -> (RectangleProgress<U>, RectangleProgress<U>) {
        (self.full.frame(now), self.visible.frame(now))
    }

    pub(in crate::platform) fn retarget(
        &mut self,
        full: PixelRect<U>,
        visible: PixelRect<U>,
        now: Instant,
    ) {
        self.full.retarget(full, now);
        self.visible.retarget(visible, now);
    }
}

pub(in crate::platform) struct DecorationAnimations<U: UnitKind> {
    shown: HashMap<ContainerId, (PixelRect<U>, PixelRect<U>)>,
    animations: HashMap<ContainerId, RectanglePairAnimation<U>>,
}

impl<U: UnitKind> Default for DecorationAnimations<U> {
    fn default() -> Self {
        Self {
            shown: HashMap::new(),
            animations: HashMap::new(),
        }
    }
}

impl<U: UnitKind> DecorationAnimations<U> {
    pub(in crate::platform) fn retain_published(&mut self, state: &PublishedState<U>) {
        let retained: HashSet<_> = state
            .monitors
            .iter()
            .filter_map(|monitor| match &monitor.layout {
                MonitorLayout::Tiled {
                    tabbed_containers, ..
                } => Some(tabbed_containers),
                MonitorLayout::Fullscreen { .. } => None,
            })
            .flatten()
            .map(|container| container.id)
            .collect();
        self.shown
            .retain(|container, _| retained.contains(container));
        self.animations
            .retain(|container, _| retained.contains(container));
    }

    pub(in crate::platform) fn calculate(
        &mut self,
        state: Option<&PublishedState<U>>,
        now: Instant,
    ) -> Vec<TabBandGeometry<U>> {
        let Some(state) = state else {
            return Vec::new();
        };
        let targets: HashMap<_, _> = state
            .monitors
            .iter()
            .filter_map(|monitor| match &monitor.layout {
                MonitorLayout::Tiled {
                    tabbed_containers, ..
                } => Some(tabbed_containers),
                MonitorLayout::Fullscreen { .. } => None,
            })
            .flatten()
            .map(|container| {
                (
                    container.id,
                    (container.tab_bar_band, container.visible_tab_bar_band),
                )
            })
            .collect();
        self.retain_published(state);

        let mut overrides = Vec::new();
        for (container, target) in targets {
            let Some(shown) = self.shown.get(&container).copied() else {
                self.shown.insert(container, target);
                continue;
            };
            if !state.animation_enabled {
                let changed = shown != target || self.animations.remove(&container).is_some();
                self.shown.insert(container, target);
                if changed {
                    overrides.push(TabBandGeometry {
                        container,
                        full: target.0,
                        visible: target.1,
                    });
                }
                continue;
            }
            match self.animations.get_mut(&container) {
                Some(animation) if animation.target() != target => {
                    animation.retarget(target.0, target.1, now);
                }
                None if shown != target => {
                    self.animations.insert(
                        container,
                        RectanglePairAnimation::start(shown.0, shown.1, target.0, target.1, now),
                    );
                }
                _ => {}
            }
            let Some(animation) = self.animations.get(&container) else {
                continue;
            };
            let (full, visible) = animation.frame(now);
            let complete = matches!(full, RectangleProgress::Complete(_))
                && matches!(visible, RectangleProgress::Complete(_));
            let full = match full {
                RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
            };
            let visible = match visible {
                RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
            };
            self.shown.insert(container, (full, visible));
            overrides.push(TabBandGeometry {
                container,
                full,
                visible,
            });
            if complete {
                self.animations.remove(&container);
            }
        }
        overrides.sort_by_key(|geometry| geometry.container);
        overrides
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum VisibilityTransition<U> {
    Workspace,
    Scrolling { prior_full: PixelRect<U> },
    InPlace,
    InitiallyHidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum TransitionDirection {
    Workspace {
        toward_bottom_right: bool,
    },
    Scrolling {
        axis: TransitionAxis,
        direction: AxisDirection,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum TransitionAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::platform) enum AxisDirection {
    Negative,
    Positive,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::platform) enum PresentationAnimation<U> {
    Real(RectangleAnimation<U>),
    Proxy(RectanglePairAnimation<U>),
}

#[derive(Debug, Clone, Copy)]
pub(in crate::platform) struct WindowAnimationState<U> {
    pub(in crate::platform) animation: Option<PresentationAnimation<U>>,
    pub(in crate::platform) last_submitted_visible: Option<PixelRect<U>>,
    pub(in crate::platform) shown_proxy: Option<(PixelRect<U>, PixelRect<U>)>,
    pub(in crate::platform) last_submission_hidden: bool,
    pub(in crate::platform) pending_visibility: Option<VisibilityTransition<U>>,
    pub(in crate::platform) requested: bool,
}

impl<U> Default for WindowAnimationState<U> {
    fn default() -> Self {
        Self {
            animation: None,
            last_submitted_visible: None,
            shown_proxy: None,
            last_submission_hidden: false,
            pending_visibility: None,
            requested: false,
        }
    }
}

pub(in crate::platform) fn classify_visibility_transition<U: UnitKind>(
    previous: Option<&PublishedState<U>>,
    current: &PublishedState<U>,
    window: WindowHandle,
) -> Option<VisibilityTransition<U>> {
    let current_window = current.windows.get(&window)?;
    if current_window.minimized {
        return None;
    }
    let current_visibility = published_visibility(current, window)?;
    let Some(previous) = previous else {
        return (!current_visibility.visible).then_some(VisibilityTransition::InitiallyHidden);
    };
    if previous
        .windows
        .get(&window)
        .is_some_and(|window| window.minimized)
    {
        return None;
    }
    let previous_visibility = published_visibility(previous, window);
    let Some(previous_visibility) = previous_visibility else {
        return (!current_visibility.visible).then_some(VisibilityTransition::InitiallyHidden);
    };
    if previous_visibility.visible == current_visibility.visible {
        return None;
    }
    if previous_visibility.workspace != current_visibility.workspace
        || previous_visibility.workspace_active != current_visibility.workspace_active
    {
        return Some(VisibilityTransition::Workspace);
    }
    if previous_visibility.mode == DisplayMode::Tiling
        && current_visibility.mode == DisplayMode::Tiling
        && (previous_visibility.scrolling || current_visibility.scrolling)
    {
        return Some(VisibilityTransition::Scrolling {
            prior_full: if current_visibility.scrolling {
                current_visibility.full?
            } else {
                previous_visibility.full?
            },
        });
    }
    Some(VisibilityTransition::InPlace)
}

pub(in crate::platform) fn scrolling_direction<U: UnitKind>(
    full: PixelRect<U>,
    monitor: PixelRect<U>,
) -> TransitionDirection {
    let full_left = i64::from(full.x().value());
    let full_top = i64::from(full.y().value());
    let full_right = full_left + i64::from(full.width().value());
    let full_bottom = full_top + i64::from(full.height().value());
    let monitor_left = i64::from(monitor.x().value());
    let monitor_top = i64::from(monitor.y().value());
    let monitor_right = monitor_left + i64::from(monitor.width().value());
    let monitor_bottom = monitor_top + i64::from(monitor.height().value());

    let candidates = [
        (
            monitor_left - full_right,
            TransitionAxis::Horizontal,
            AxisDirection::Negative,
        ),
        (
            full_left - monitor_right,
            TransitionAxis::Horizontal,
            AxisDirection::Positive,
        ),
        (
            monitor_top - full_bottom,
            TransitionAxis::Vertical,
            AxisDirection::Negative,
        ),
        (
            full_top - monitor_bottom,
            TransitionAxis::Vertical,
            AxisDirection::Positive,
        ),
    ];
    let (_, axis, direction) = candidates
        .into_iter()
        .max_by_key(|(distance, _, _)| *distance)
        .expect("scrolling direction candidates are nonempty");
    TransitionDirection::Scrolling { axis, direction }
}

pub(in crate::platform) fn bounded_transition_endpoint<U: UnitKind>(
    target: PixelRect<U>,
    monitor: PixelRect<U>,
    direction: TransitionDirection,
) -> PixelRect<U> {
    let width = target
        .width()
        .value()
        .max(1)
        .min(monitor.width().value().saturating_sub(2).max(1));
    let height = target
        .height()
        .value()
        .max(1)
        .min(monitor.height().value().saturating_sub(2).max(1));
    let left = monitor.x().value().saturating_add(1);
    let top = monitor.y().value().saturating_add(1);
    let right = monitor
        .x()
        .value()
        .saturating_add_unsigned(monitor.width().value())
        .saturating_sub_unsigned(width)
        .saturating_sub(1);
    let bottom = monitor
        .y()
        .value()
        .saturating_add_unsigned(monitor.height().value())
        .saturating_sub_unsigned(height)
        .saturating_sub(1);
    let aligned_x = target.x().value().min(right).max(left);
    let aligned_y = target.y().value().min(bottom).max(top);
    let (x, y) = match direction {
        TransitionDirection::Workspace {
            toward_bottom_right: false,
        } => (left, top),
        TransitionDirection::Workspace {
            toward_bottom_right: true,
        } => (right, bottom),
        TransitionDirection::Scrolling {
            axis: TransitionAxis::Horizontal,
            direction: AxisDirection::Negative,
        } => (left, aligned_y),
        TransitionDirection::Scrolling {
            axis: TransitionAxis::Horizontal,
            direction: AxisDirection::Positive,
        } => (right, aligned_y),
        TransitionDirection::Scrolling {
            axis: TransitionAxis::Vertical,
            direction: AxisDirection::Negative,
        } => (aligned_x, top),
        TransitionDirection::Scrolling {
            axis: TransitionAxis::Vertical,
            direction: AxisDirection::Positive,
        } => (aligned_x, bottom),
    };
    PixelRect::new(x, y, width, height)
}

struct PublishedVisibility<U> {
    workspace: Option<dome_core::WorkspaceId>,
    workspace_active: bool,
    mode: DisplayMode,
    visible: bool,
    scrolling: bool,
    full: Option<PixelRect<U>>,
}

fn published_visibility<U: UnitKind>(
    state: &PublishedState<U>,
    window: WindowHandle,
) -> Option<PublishedVisibility<U>> {
    let managed = state.windows.get(&window)?;
    let workspace = managed.workspace;
    let monitor = workspace.and_then(|workspace| {
        state
            .monitors
            .iter()
            .find(|monitor| monitor.active_workspace == workspace)
    });
    let mut full = None;
    let mut scrolling = false;
    let layout_visible = monitor.is_some_and(|monitor| match &monitor.layout {
        MonitorLayout::Fullscreen {
            window: shown,
            rectangle,
            ..
        } => {
            if *shown == window {
                full = Some(*rectangle);
                true
            } else {
                false
            }
        }
        MonitorLayout::Tiled { windows, .. } => windows.iter().any(|(shown, entry)| {
            if *shown != window {
                return false;
            }
            match entry {
                WorkspaceEntry::Tiling {
                    rectangle,
                    visible_rectangle,
                    ..
                } => {
                    full = Some(*rectangle);
                    scrolling = visible_rectangle.is_empty();
                    !scrolling
                }
                WorkspaceEntry::Float { .. } => true,
            }
        }),
    });
    Some(PublishedVisibility {
        workspace,
        workspace_active: monitor.is_some(),
        mode: managed.display_mode,
        visible: !managed.minimized && layout_visible,
        scrolling,
        full,
    })
}

fn interpolate_edges<U: UnitKind>(
    start: PixelRect<U>,
    target: PixelRect<U>,
    progress: f64,
) -> PixelRect<U> {
    let start_left = i64::from(start.x().value());
    let start_top = i64::from(start.y().value());
    let start_right = start_left + i64::from(start.width().value());
    let start_bottom = start_top + i64::from(start.height().value());
    let target_left = i64::from(target.x().value());
    let target_top = i64::from(target.y().value());
    let target_right = target_left + i64::from(target.width().value());
    let target_bottom = target_top + i64::from(target.height().value());

    let edge = |from: i64, to: i64| (from as f64 + (to - from) as f64 * progress).round() as i64;
    let left = edge(start_left, target_left);
    let top = edge(start_top, target_top);
    let right = edge(start_right, target_right);
    let bottom = edge(start_bottom, target_bottom);
    PixelRect::new(
        i32::try_from(left).expect("animated x coordinate out of range"),
        i32::try_from(top).expect("animated y coordinate out of range"),
        u32::try_from((right - left).max(0)).expect("animated width out of range"),
        u32::try_from((bottom - top).max(0)).expect("animated height out of range"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::Logical;

    fn rectangle(x: i32, y: i32, width: u32, height: u32) -> PixelRect<Logical> {
        PixelRect::new(x, y, width, height)
    }

    #[test]
    fn cubic_midpoint_and_exact_completion() {
        let now = Instant::now();
        let animation =
            RectangleAnimation::start(rectangle(0, 0, 100, 100), rectangle(100, 50, 200, 150), now);
        assert_eq!(
            animation.frame(now + Duration::from_millis(90)),
            RectangleProgress::Running(rectangle(88, 44, 187, 144))
        );
        assert_eq!(
            animation.frame(now + Duration::from_millis(180)),
            RectangleProgress::Complete(rectangle(100, 50, 200, 150))
        );
    }

    #[test]
    fn pre_start_time_is_clamped() {
        let now = Instant::now();
        let start = rectangle(0, 0, 100, 100);
        let animation = RectangleAnimation::start(start, rectangle(100, 50, 200, 150), now);
        assert_eq!(
            animation.frame(now - Duration::from_millis(1)),
            RectangleProgress::Running(start)
        );
    }

    #[test]
    fn retarget_starts_from_current_calculated_frame() {
        let now = Instant::now();
        let mut animation =
            RectangleAnimation::start(rectangle(0, 0, 100, 100), rectangle(100, 50, 200, 150), now);
        animation.retarget(
            rectangle(200, 100, 300, 200),
            now + Duration::from_millis(90),
        );
        assert_eq!(
            animation.frame(now + Duration::from_millis(90)),
            RectangleProgress::Running(rectangle(88, 44, 187, 144))
        );
        assert_eq!(
            animation.frame(now + Duration::from_millis(180)),
            RectangleProgress::Running(rectangle(186, 93, 286, 193))
        );
        assert_eq!(
            animation.frame(now + Duration::from_millis(270)),
            RectangleProgress::Complete(rectangle(200, 100, 300, 200))
        );
    }

    #[test]
    fn bounded_workspace_endpoints_stay_inside_translated_monitor() {
        let monitor = rectangle(1000, 500, 1000, 800);
        let target = rectangle(1100, 600, 500, 400);
        assert_eq!(
            bounded_transition_endpoint(
                target,
                monitor,
                TransitionDirection::Workspace {
                    toward_bottom_right: false,
                },
            ),
            rectangle(1001, 501, 500, 400)
        );
        assert_eq!(
            bounded_transition_endpoint(
                target,
                monitor,
                TransitionDirection::Workspace {
                    toward_bottom_right: true,
                },
            ),
            rectangle(1499, 899, 500, 400)
        );
    }

    #[test]
    fn bounded_scrolling_endpoints_move_only_along_the_scroll_axis() {
        let monitor = rectangle(100, 200, 1000, 800);
        let target = rectangle(200, 300, 500, 400);
        assert_eq!(
            bounded_transition_endpoint(
                target,
                monitor,
                TransitionDirection::Scrolling {
                    axis: TransitionAxis::Horizontal,
                    direction: AxisDirection::Negative,
                },
            ),
            rectangle(101, 300, 500, 400)
        );
        assert_eq!(
            bounded_transition_endpoint(
                target,
                monitor,
                TransitionDirection::Scrolling {
                    axis: TransitionAxis::Horizontal,
                    direction: AxisDirection::Positive,
                },
            ),
            rectangle(599, 300, 500, 400)
        );
        assert_eq!(
            bounded_transition_endpoint(
                target,
                monitor,
                TransitionDirection::Scrolling {
                    axis: TransitionAxis::Vertical,
                    direction: AxisDirection::Positive,
                },
            ),
            rectangle(200, 599, 500, 400)
        );
        assert_eq!(
            bounded_transition_endpoint(
                rectangle(50, 300, 500, 400),
                monitor,
                TransitionDirection::Scrolling {
                    axis: TransitionAxis::Vertical,
                    direction: AxisDirection::Negative,
                },
            ),
            rectangle(101, 201, 500, 400)
        );
    }

    #[test]
    fn scrolling_direction_uses_the_side_crossed_by_prior_full_geometry() {
        let monitor = rectangle(0, 0, 1000, 800);
        assert_eq!(
            scrolling_direction(rectangle(-500, 100, 400, 300), monitor),
            TransitionDirection::Scrolling {
                axis: TransitionAxis::Horizontal,
                direction: AxisDirection::Negative,
            }
        );
        assert_eq!(
            scrolling_direction(rectangle(200, 900, 400, 300), monitor),
            TransitionDirection::Scrolling {
                axis: TransitionAxis::Vertical,
                direction: AxisDirection::Positive,
            }
        );
    }

    #[test]
    fn interpolation_rounds_each_edge_at_a_tie() {
        assert_eq!(
            interpolate_edges(rectangle(0, 0, 10, 10), rectangle(1, 1, 11, 11), 0.5),
            rectangle(1, 1, 10, 10)
        );
    }
}
