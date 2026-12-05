use futures::{FutureExt, StreamExt};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use dome_core::{
    CompositorCommand, Coordinate, DisplayMode, DomeUpdate, FractionalCoordinate, FractionalLength,
    Length, LimitObservation, LimitUpdate, Logical, MonitorHandle, MonitorLayout, PixelRect,
    PublishedState, SizeLimits, WindowHandle, WorkspaceEntry, WorkspaceId,
};
use tokio::sync::mpsc::UnboundedReceiver;

use super::native_window_record::infer_limits;
use super::reconcile::WindowChange;
use super::{NativeWindowServer, ObservationInput, WindowNotification};
use crate::platform::macos::appkit::{DesktopShellHandle, MonitorObservation};
use crate::platform::macos::dome::{process_monitor_read, select_primary};
use crate::platform::native_control::{
    NativeMinimization, ObservationResult, PendingPlacement, PlacementObservation, PlacementTarget,
    classify_native_placement, translate_observation,
};
use crate::platform::overlay_scene::{
    NativeAppearance, NativeAppearanceUpdate, NativeRepresentation,
};
use crate::platform::startup::receive_prefix;

pub(super) struct WindowControl {
    pub(super) process_id: i32,
    placement_target: Option<PlacementTarget<Logical>>,
    accepted_placement: Option<PlacementObservation<Logical>>,
    pending_placement: Option<PendingPlacement>,
    placement_attempts: u8,
    hide_attempts: u8,
    hide_by_minimizing: bool,
    movement_blocks_placement: bool,
    geometry_reports_suppressed_until: Option<Instant>,
    suppression_expiry_read_pending: bool,
    pending_evaluation: Option<PixelRect<Logical>>,
    cross_monitor_pause_until: Option<Instant>,
    pub(super) corner_radius: FractionalLength<Logical>,
    presentation: NativeRepresentation<Logical>,
    visible_rectangle: Option<PixelRect<Logical>>,
    current_monitor: Option<MonitorHandle>,
    pub(super) native_minimized: bool,
    pub(super) native_fullscreen: bool,
    recovery_rectangle: Option<PixelRect<Logical>>,
}

impl WindowControl {
    pub(super) fn enter_native_fullscreen(&mut self) -> bool {
        let was_minimized = self.native_minimized;
        self.native_fullscreen = true;
        was_minimized
    }

    pub(super) fn exit_native_fullscreen(&mut self) {
        self.native_fullscreen = false;
    }

    fn geometry_suppressed(&self, now: Instant) -> bool {
        self.geometry_reports_suppressed_until
            .is_some_and(|deadline| now < deadline)
    }

    fn new(
        process_id: i32,
        rectangle: PixelRect<Logical>,
        corner_radius: FractionalLength<Logical>,
    ) -> Self {
        Self {
            process_id,
            placement_target: Some(PlacementTarget::Uncontrolled { rectangle }),
            accepted_placement: Some(PlacementObservation::Visible(rectangle)),
            pending_placement: None,
            placement_attempts: 0,
            hide_attempts: 0,
            hide_by_minimizing: false,
            movement_blocks_placement: false,
            geometry_reports_suppressed_until: None,
            suppression_expiry_read_pending: false,
            pending_evaluation: None,
            cross_monitor_pause_until: None,
            corner_radius,
            presentation: NativeRepresentation::RealWindow,
            visible_rectangle: None,
            current_monitor: None,
            native_minimized: false,
            native_fullscreen: false,
            recovery_rectangle: None,
        }
    }

    fn set_placement_target(&mut self, target: Option<PlacementTarget<Logical>>) {
        if self.placement_target == target {
            return;
        }
        if matches!(target, Some(PlacementTarget::Hidden { .. }))
            && matches!(self.placement_target, Some(PlacementTarget::Visible { .. }))
        {
            self.reset_hide_budget();
        }
        self.pending_evaluation = None;
        self.placement_target = target;
        self.pending_placement = Some(PendingPlacement::Destination);
        if matches!(target, Some(PlacementTarget::Visible { .. })) {
            self.placement_attempts = 0;
        }
    }

    fn suppress_geometry_reports(&mut self, now: Instant) {
        self.geometry_reports_suppressed_until = Some(now + SUPPRESSION_DURATION);
        self.suppression_expiry_read_pending = true;
    }

    fn observation_eligible(&self, started: Instant, now: Instant) -> bool {
        self.geometry_reports_suppressed_until
            .is_none_or(|deadline| started >= deadline && now >= deadline)
    }

    fn consume_suppression_expiry(&mut self, now: Instant) -> bool {
        match self.geometry_reports_suppressed_until {
            Some(deadline) if now >= deadline && self.suppression_expiry_read_pending => {
                self.suppression_expiry_read_pending = false;
                true
            }
            _ => false,
        }
    }

    fn evaluate_correction(
        &mut self,
        observation: PlacementObservation<Logical>,
        logically_selected: bool,
    ) {
        use crate::platform::native_control::{
            MAX_HIDE_ATTEMPTS, MAX_PLACEMENT_ATTEMPTS, reconcile_visible_mode,
        };
        if !self.can_reconcile_placement() {
            return;
        }
        self.pending_placement = match (&self.placement_target, observation) {
            (Some(PlacementTarget::Hidden { .. }), PlacementObservation::Visible(_))
                if !logically_selected && self.hide_attempts < MAX_HIDE_ATTEMPTS =>
            {
                Some(PendingPlacement::Correction)
            }
            (Some(PlacementTarget::Visible { .. }), PlacementObservation::Hidden { .. })
                if matches!(self.presentation, NativeRepresentation::Mirror { .. }) =>
            {
                None
            }
            (Some(PlacementTarget::Visible { .. }), PlacementObservation::Visible(_))
                if matches!(self.presentation, NativeRepresentation::Mirror { .. })
                    && self.placement_attempts < MAX_PLACEMENT_ATTEMPTS =>
            {
                Some(PendingPlacement::Correction)
            }
            (Some(PlacementTarget::Visible { .. }), PlacementObservation::Hidden { .. })
                if self.placement_attempts < MAX_PLACEMENT_ATTEMPTS =>
            {
                Some(PendingPlacement::Correction)
            }
            (
                Some(PlacementTarget::Visible {
                    rectangle, mode, ..
                }),
                PlacementObservation::Visible(frame),
            ) if self.placement_attempts < MAX_PLACEMENT_ATTEMPTS => {
                reconcile_visible_mode(*mode, *rectangle, frame)
            }
            _ => None,
        };
    }

    fn can_reconcile_placement(&self) -> bool {
        self.pending_placement != Some(PendingPlacement::Destination)
            && !self.movement_blocks_placement
    }

    fn pause_cross_monitor(&mut self, now: Instant) {
        self.cross_monitor_pause_until = Some(now + Duration::from_secs(5));
    }

    fn reconcile_visible(
        &mut self,
        notification: &WindowNotification,
        monitor_learning_paused: bool,
        rectangle: PixelRect<Logical>,
        native_placement: PlacementObservation<Logical>,
        logically_selected: bool,
        now: Instant,
    ) -> Option<LimitObservation<Logical>> {
        self.accepted_placement = Some(PlacementObservation::Visible(rectangle));
        let constraint =
            self.evaluate(notification, monitor_learning_paused, native_placement, now);
        if matches!(
            self.placement_target,
            Some(PlacementTarget::Visible {
                mode: DisplayMode::Float,
                ..
            })
        ) && !matches!(self.presentation, NativeRepresentation::Mirror { .. })
            && self.pending_placement != Some(PendingPlacement::Destination)
        {
            let target = Some(PlacementTarget::Visible {
                rectangle,
                mode: DisplayMode::Float,
            });
            if self.placement_target != target {
                self.pending_evaluation = None;
                self.placement_target = target;
            }
        }
        let awaits_settling = matches!(
            self.placement_target,
            Some(PlacementTarget::Visible {
                rectangle: target,
                mode: DisplayMode::Fullscreen
            }) if rectangle.width() < target.width() || rectangle.height() < target.height()
        );
        if awaits_settling {
            if self.pending_placement == Some(PendingPlacement::Correction) {
                self.pending_placement = None;
            }
        } else {
            self.evaluate_correction(native_placement, logically_selected);
        }
        constraint
    }

    fn record_placement_attempt(&mut self, now: Instant) {
        match &self.placement_target {
            Some(PlacementTarget::Hidden { .. }) => {
                self.hide_attempts = self.hide_attempts.saturating_add(1);
                if self.hide_attempts >= FIRST_MINIMIZING_HIDE_ATTEMPT && !self.hide_by_minimizing {
                    self.hide_by_minimizing = true;
                }
            }
            Some(PlacementTarget::Visible { rectangle, .. }) => {
                self.placement_attempts = self.placement_attempts.saturating_add(1);
                if !matches!(self.presentation, NativeRepresentation::Mirror { .. }) {
                    self.pending_evaluation = Some(*rectangle);
                }
            }
            None | Some(PlacementTarget::Uncontrolled { .. }) => {}
        }
        self.suppress_geometry_reports(now);
        self.pending_placement = None;
    }

    fn mark_minimized(&mut self) {
        self.native_minimized = true;
    }

    fn mark_restored(&mut self) {
        self.native_minimized = false;
    }

    fn map_float_to_monitor(
        &mut self,
        source_work_area: PixelRect<Logical>,
        destination_work_area: PixelRect<Logical>,
    ) {
        let rect = self.placement_target.map_or_else(
            || {
                self.accepted_placement
                    .map_or(PixelRect::new(0, 0, 0, 0), |p| p.rectangle())
            },
            |t| t.rectangle(),
        );
        let center_x = rect.x().offset().value() as f64 + rect.width().value() as f64 / 2.0;
        let center_y = rect.y().offset().value() as f64 + rect.height().value() as f64 / 2.0;

        let src_x = source_work_area.x().offset().value() as f64;
        let src_y = source_work_area.y().offset().value() as f64;
        let src_w = source_work_area.width().value() as f64;
        let src_h = source_work_area.height().value() as f64;

        let relative_x = if src_w > 0.0 {
            (center_x - src_x) / src_w
        } else {
            0.5
        };
        let relative_y = if src_h > 0.0 {
            (center_y - src_y) / src_h
        } else {
            0.5
        };

        let dst_x = destination_work_area.x().offset().value() as f64;
        let dst_y = destination_work_area.y().offset().value() as f64;
        let dst_w = destination_work_area.width().value() as f64;
        let dst_h = destination_work_area.height().value() as f64;

        let mapped_cx = dst_x + relative_x * dst_w;
        let mapped_cy = dst_y + relative_y * dst_h;

        let w = rect.width().value() as f64;
        let h = rect.height().value() as f64;
        let mut new_x = (mapped_cx - w / 2.0).round() as i32;
        let mut new_y = (mapped_cy - h / 2.0).round() as i32;

        let fits_x = w <= dst_w;
        let fits_y = h <= dst_h;

        if fits_x && fits_y {
            let dst_right = (dst_x + dst_w).round() as i32;
            let dst_bottom = (dst_y + dst_h).round() as i32;
            let dst_left = dst_x.round() as i32;
            let dst_top = dst_y.round() as i32;
            if new_x + rect.width().value() as i32 > dst_right {
                new_x = dst_right - rect.width().value() as i32;
            }
            if new_y + rect.height().value() as i32 > dst_bottom {
                new_y = dst_bottom - rect.height().value() as i32;
            }
            if new_x < dst_left {
                new_x = dst_left;
            }
            if new_y < dst_top {
                new_y = dst_top;
            }
        } else {
            new_x = dst_x.round() as i32;
            new_y = dst_y.round() as i32;
        }

        if let Some(target) = self.placement_target {
            let new_rect =
                PixelRect::new(new_x, new_y, rect.width().value(), rect.height().value());
            let mapped = match target {
                PlacementTarget::Visible { mode, .. } => PlacementTarget::Visible {
                    rectangle: new_rect,
                    mode,
                },
                PlacementTarget::Hidden { .. } => PlacementTarget::Hidden {
                    rectangle: new_rect,
                },
                PlacementTarget::Uncontrolled { .. } => PlacementTarget::Uncontrolled {
                    rectangle: new_rect,
                },
            };
            if mapped != target {
                self.placement_target = Some(mapped);
                self.pending_evaluation = None;
            }
        }
    }

    fn should_display_as_mirror(
        &self,
        native_focused: bool,
        state: &PublishedState<Logical>,
    ) -> bool {
        if native_focused {
            return false;
        }
        match self.placement_target {
            Some(PlacementTarget::Visible {
                mode: DisplayMode::Float,
                ..
            }) => true,
            Some(PlacementTarget::Visible {
                rectangle,
                mode: DisplayMode::Tiling,
            }) => {
                let Some(visible_rectangle) =
                    self.visible_rectangle.filter(|visible| !visible.is_empty())
                else {
                    return false;
                };
                if visible_rectangle.y() > rectangle.y() {
                    return true;
                }
                let Some(assigned_monitor) = self.current_monitor else {
                    return false;
                };
                let center_x =
                    f64::from(rectangle.x().value()) + f64::from(rectangle.width().value()) / 2.0;
                let center_y =
                    f64::from(rectangle.y().value()) + f64::from(rectangle.height().value()) / 2.0;
                state
                    .monitors
                    .iter()
                    .find(|monitor| {
                        let bounds = monitor.bounds;
                        center_x >= bounds.x.value()
                            && center_x < (bounds.x + bounds.width).value()
                            && center_y >= bounds.y.value()
                            && center_y < (bounds.y + bounds.height).value()
                    })
                    .is_some_and(|monitor| monitor.handle != assigned_monitor)
            }
            _ => false,
        }
    }

    fn evaluate(
        &mut self,
        notification: &WindowNotification,
        monitor_learning_paused: bool,
        native_placement: PlacementObservation<Logical>,
        now: Instant,
    ) -> Option<LimitObservation<Logical>> {
        if !matches!(
            notification,
            WindowNotification::AppWindows(_)
                | WindowNotification::AllWindows(_)
                | WindowNotification::PostMovementGeometryObserved { .. }
        ) || !self.can_reconcile_placement()
            || monitor_learning_paused
            || self.cross_monitor_pause_until.is_some_and(|end| now < end)
        {
            return None;
        }
        let PlacementObservation::Visible(actual) = native_placement else {
            return None;
        };
        let Some(PlacementTarget::Visible { rectangle, .. }) = self.placement_target else {
            return None;
        };
        let target = self.pending_evaluation?;
        if rectangle != target {
            return None;
        }
        let horizontal = actual.x() == target.x() || actual.right() == target.right();
        let vertical = actual.y() == target.y() || actual.bottom() == target.bottom();
        if !horizontal || !vertical {
            return None;
        }
        self.pending_evaluation = None;
        Some(infer_limits(actual, target))
    }

    fn reset_hide_budget(&mut self) {
        self.hide_attempts = 0;
    }
}

const SUPPRESSION_DURATION: Duration = Duration::from_millis(200);

/// One-based hide attempt in a hide cycle from which hiding uses native minimization
/// instead of offscreen movement. Submission chooses minimization and
/// `record_placement_attempt` sets `hide_by_minimizing` from this same value.
const FIRST_MINIMIZING_HIDE_ATTEMPT: u8 = 4;

pub(in crate::platform::macos) struct Compositor {
    pub(super) window_server: Rc<NativeWindowServer>,
    pub(super) controls: HashMap<WindowHandle, WindowControl>,
    pub(super) logical: Option<PublishedState<Logical>>,
    pub(super) native_focus: Option<WindowHandle>,
    pub(super) focus_reports_suppressed_until: Option<Instant>,
    learning_paused_at: Option<Instant>,
    learning_pause_deadline: Option<Instant>,
    updates: futures::stream::BoxStream<'static, DomeUpdate<Logical>>,
    core_handle: dome_core::CoreHandle<Logical>,
    display_events: UnboundedReceiver<anyhow::Result<Vec<MonitorObservation>>>,
    presentation: DesktopShellHandle,
    shutdown_completed: bool,
}

impl Compositor {
    pub(in crate::platform::macos) fn new(
        window_server: Rc<NativeWindowServer>,
        updates: futures::stream::BoxStream<'static, DomeUpdate<Logical>>,
        core_handle: dome_core::CoreHandle<Logical>,
        display_events: UnboundedReceiver<anyhow::Result<Vec<MonitorObservation>>>,
        presentation: DesktopShellHandle,
        initial_monitor_count: usize,
    ) -> Self {
        let initial_learning_paused = initial_monitor_count > 1;
        Self {
            window_server,
            controls: HashMap::new(),
            logical: None,
            native_focus: None,
            focus_reports_suppressed_until: None,
            learning_paused_at: if initial_learning_paused {
                Some(Instant::now())
            } else {
                None
            },
            learning_pause_deadline: None,
            updates,
            core_handle,
            display_events,
            presentation,
            shutdown_completed: false,
        }
    }

    pub(in crate::platform::macos) fn clock(&mut self, now: Instant) {
        let updates: Vec<_> =
            std::iter::from_fn(|| self.updates.next().now_or_never().flatten()).collect();
        let display_reads: Vec<_> = receive_prefix(&mut self.display_events).collect();
        for read in display_reads {
            self.process_display_read(read, now);
        }
        if self
            .learning_pause_deadline
            .is_some_and(|deadline| now >= deadline)
        {
            self.finish_learning_pause();
        }
        for update in updates {
            self.receive_update(update, now);
        }
        let expired = self.consume_expired_suppressions(now);
        let focus_expiry = self.check_focus_expiry(now);
        self.submit_eligible_geometry(now);
        if focus_expiry {
            self.window_server.request_focus();
        }
        let read_pids: std::collections::HashSet<_> = expired.iter().map(|(_, pid)| *pid).collect();
        let requested: Vec<WindowHandle> = self.controls.keys().copied().collect();
        for pid in read_pids {
            self.window_server
                .request_app_windows(pid, requested.clone(), now);
        }
        self.window_server.request_border_sample();
    }

    pub(in crate::platform::macos) fn notification(
        &mut self,
        notification: WindowNotification,
        now: Instant,
    ) {
        if let WindowNotification::BorderSample(sample) = notification {
            self.publish_border_sample(sample);
            return;
        }
        let source_event = match &notification {
            WindowNotification::Tracked(_) => "tracked",
            WindowNotification::AttributesReady(_) => "attributes_ready",
            WindowNotification::ImmediateMovementObserved(_) => "immediate_movement_observed",
            WindowNotification::AppWindows(_) => "app_windows",
            WindowNotification::AllWindows(_) => "all_windows",
            WindowNotification::PostMovementGeometryObserved { .. } => {
                "post_movement_geometry_observed"
            }
            WindowNotification::Focus { .. } => "focus",
            WindowNotification::NativeFullscreen(_) => "native_fullscreen",
            WindowNotification::Title { .. } => "title",
            WindowNotification::AppRemoved { .. } => "app_removed",
            WindowNotification::WindowRemoved(_) => "window_removed",
            WindowNotification::MovementStarted { .. } => "movement_started",
            WindowNotification::MovementStopped { .. } => "movement_stopped",
            WindowNotification::BorderSample(_) => "border_sample",
        };
        let _span = tracing::trace_span!("window_reconciliation", source_event).entered();
        let changes = self.reconcile(notification, now);
        self.request_capture_recovery();
        self.send_changes_to_core(changes);
    }

    pub(super) fn is_focus_suppressed(&self, now: Instant) -> bool {
        self.focus_reports_suppressed_until
            .is_some_and(|deadline| now < deadline)
    }

    pub(super) fn update_native_focus(&mut self, window: Option<WindowHandle>) {
        let window = window.filter(|w| self.controls.contains_key(w));
        let previous = self.native_focus;
        if previous == window {
            return;
        }
        tracing::debug!(previous_window_handle = ?previous, window_handle = ?window, "Native focus changed");
        self.native_focus = window;
        if let Some(state) = self.logical.clone() {
            self.recompute_presentation(&state);
        }
        if window.is_none() {
            self.revoke_overlay_focus();
        }
        if let Some(prev) = previous {
            self.send_presentation_for_control(prev);
        }
        if let Some(win) = window {
            self.send_presentation_for_control(win);
        }
    }

    /// Ends the untimed initial learning pause set during construction for
    /// multiple monitors. Called after successful native source installation.
    pub(in crate::platform::macos) fn finish_initial_learning_pause(&mut self) {
        if self.learning_pause_deadline.is_none() {
            if self.learning_paused_at.is_some() {
                tracing::debug!(
                    operation = "resume_constraint_learning",
                    reason = "native_sources_installed",
                    "Initial constraint learning pause ended"
                );
            }
            self.learning_paused_at = None;
        }
    }

    pub(super) fn accept_observation(
        &mut self,
        notification: &WindowNotification,
        window: WindowHandle,
        native_minimized: NativeMinimization,
        visible_geometry: Option<PixelRect<Logical>>,
        read_started_at: Instant,
        now: Instant,
    ) -> Option<ObservationInput> {
        let control = self.controls.get_mut(&window)?;

        let logically_minimized = self
            .logical
            .as_ref()
            .and_then(|s| s.windows.get(&window))
            .is_some_and(|w| w.minimized);
        let logically_selected =
            self.logical.as_ref().and_then(|s| s.selected_window) == Some(window);

        if !control.observation_eligible(read_started_at, now) {
            tracing::trace!(window_handle = %window, process_id = control.process_id, ?read_started_at, suppression_deadline = ?control.geometry_reports_suppressed_until, "Ineligible geometry observation discarded");
            return None;
        }
        match native_minimized {
            NativeMinimization::Minimized => control.mark_minimized(),
            NativeMinimization::NonMinimized => control.mark_restored(),
            NativeMinimization::Unknown => {}
        }
        let observed_rectangle = visible_geometry;

        let retained_rect = control.accepted_placement.map_or_else(
            || {
                control
                    .placement_target
                    .map_or(PixelRect::new(0, 0, 0, 0), |t| t.rectangle())
            },
            |p| p.rectangle(),
        );
        let monitors = self
            .logical
            .as_ref()
            .map(|s| &s.monitors[..])
            .unwrap_or(&[]);
        let Some(classified) = classify_native_placement(
            native_minimized,
            visible_geometry,
            monitors
                .iter()
                .map(|monitor| PixelRect::from_dimension(monitor.bounds)),
            retained_rect,
        ) else {
            tracing::trace!(window_handle = %window, process_id = control.process_id, ?native_minimized, ?observed_rectangle, "Unknown native placement, returning without mutation");
            return None;
        };

        let classified_geometry = match classified {
            PlacementObservation::Hidden { .. }
                if native_minimized != NativeMinimization::Minimized
                    && matches!(control.presentation, NativeRepresentation::Mirror { .. }) =>
            {
                control.placement_target.map(|target| target.rectangle())
            }
            PlacementObservation::Hidden { .. } => None,
            PlacementObservation::Visible(rect) => Some(rect),
        };

        let result = translate_observation(
            logically_minimized,
            control.hide_by_minimizing,
            control.placement_target.as_ref(),
            control.accepted_placement.as_ref(),
            native_minimized,
            classified_geometry,
        );

        tracing::trace!(window_handle = %window, process_id = control.process_id, ?native_minimized, ?observed_rectangle, classified_geometry = ?classified_geometry, placement_target = ?control.placement_target, ?result, "Native placement observation classified");
        match result {
            ObservationResult::SendRestoration(rect) => {
                tracing::debug!(window_handle = %window, process_id = control.process_id, accepted_rectangle = ?rect, reason = "placement_observation", "Restoration selected for Core reporting");
                control.movement_blocks_placement = false;
                if let Some(state) = self.logical.clone() {
                    self.recompute_presentation(&state);
                }
                self.send_presentation_for_control(window);
                Some(ObservationInput::Restoration(rect))
            }
            ObservationResult::SendMinimization => {
                tracing::debug!(window_handle = %window, process_id = control.process_id, hide_by_minimizing = control.hide_by_minimizing, reason = "placement_observation", "Minimization selected for Core reporting");
                Some(ObservationInput::Minimization)
            }
            ObservationResult::AcceptHidden => {
                let control = self.controls.get_mut(&window).unwrap();
                let retained_rect = control.accepted_placement.map_or_else(
                    || {
                        control
                            .placement_target
                            .map_or(PixelRect::new(0, 0, 0, 0), |t| t.rectangle())
                    },
                    |p| p.rectangle(),
                );
                let previous_pending = control.pending_placement;
                control.accepted_placement = Some(PlacementObservation::Hidden {
                    rectangle: retained_rect,
                });
                control.evaluate_correction(
                    PlacementObservation::Hidden {
                        rectangle: retained_rect,
                    },
                    logically_selected,
                );
                if previous_pending != control.pending_placement {
                    tracing::debug!(window_handle = %window, process_id = control.process_id, ?previous_pending, pending_placement = ?control.pending_placement, placement_attempts = control.placement_attempts, "Hidden observation changed placement correction");
                }
                if let Some(state) = self.logical.clone() {
                    self.recompute_presentation(&state);
                }
                self.send_presentation_for_control(window);
                None
            }
            ObservationResult::IgnoreReappearance(rect) => {
                let control = self.controls.get_mut(&window).unwrap();
                let previous_pending = control.pending_placement;
                control
                    .evaluate_correction(PlacementObservation::Visible(rect), logically_selected);
                if previous_pending != control.pending_placement {
                    tracing::debug!(window_handle = %window, process_id = control.process_id, observed_rectangle = ?rect, placement_target = ?control.placement_target, ?previous_pending, pending_placement = ?control.pending_placement, hide_attempts = control.hide_attempts, hide_by_minimizing = control.hide_by_minimizing, logically_selected, "Reappearance changed hide correction");
                }
                None
            }
            ObservationResult::AcceptVisible(rect) => {
                let monitor_learning_paused = self.is_learning_paused();
                let control = self.controls.get_mut(&window).unwrap();
                let previous_pending = control.pending_placement;
                let constraint = control.reconcile_visible(
                    notification,
                    monitor_learning_paused,
                    rect,
                    classified,
                    logically_selected,
                    now,
                );
                if previous_pending != control.pending_placement {
                    tracing::debug!(window_handle = %window, process_id = control.process_id, observed_rectangle = ?rect, placement_target = ?control.placement_target, ?previous_pending, pending_placement = ?control.pending_placement, hide_attempts = control.hide_attempts, placement_attempts = control.placement_attempts, "Visible observation changed placement correction");
                }
                if let Some(state) = self.logical.clone() {
                    self.recompute_presentation(&state);
                }
                self.send_presentation_for_control(window);
                Some(ObservationInput::AcceptedVisible {
                    rectangle: rect,
                    constraint,
                })
            }
            ObservationResult::Discard => None,
        }
    }

    pub(super) fn fullscreen_constraints_changed(
        &self,
        window: WindowHandle,
        observation: LimitObservation<Logical>,
    ) -> bool {
        let Some(intent) = self
            .logical
            .as_ref()
            .and_then(|s| fullscreen_intent(s, window))
        else {
            return false;
        };
        let changed = |update, published: Option<FractionalLength<Logical>>| match update {
            LimitUpdate::Unchanged => false,
            LimitUpdate::Cleared => published.is_some(),
            LimitUpdate::Set(value) => published != Some(value),
        };
        changed(observation.min_width, intent.limits.min_width)
            || changed(observation.min_height, intent.limits.min_height)
            || changed(observation.max_width, intent.limits.max_width)
            || changed(observation.max_height, intent.limits.max_height)
    }

    pub(super) fn reconcile_settled_fullscreen(
        &mut self,
        window: WindowHandle,
        rectangle: PixelRect<Logical>,
        constraints_changed: bool,
        now: Instant,
    ) {
        let Some(intent) = self
            .logical
            .as_ref()
            .and_then(|s| fullscreen_intent(s, window))
        else {
            return;
        };
        let selected = self.logical.as_ref().and_then(|s| s.selected_window) == Some(window);
        let Some(control) = self.controls.get_mut(&window) else {
            return;
        };
        if !control.can_reconcile_placement() || control.geometry_suppressed(now) {
            return;
        }
        if constraints_changed {
            control.pending_placement = None;
            return;
        }
        let Some(PlacementTarget::Visible {
            rectangle: target,
            mode: DisplayMode::Fullscreen,
        }) = control.placement_target
        else {
            return;
        };
        if target == intent.rectangle
            && (rectangle.width() < target.width() || rectangle.height() < target.height())
        {
            control.placement_target = Some(PlacementTarget::Visible {
                rectangle: centered_position(
                    intent.allocation,
                    rectangle.width(),
                    rectangle.height(),
                ),
                mode: DisplayMode::Fullscreen,
            });
            control.pending_evaluation = None;
        }
        control.evaluate_correction(PlacementObservation::Visible(rectangle), selected);
        if let Some(state) = self.logical.clone() {
            self.recompute_presentation(&state);
        }
        self.send_presentation_for_control(window);
    }

    pub(super) fn send_presentation_for_control(&self, window: WindowHandle) {
        if let Some(control) = self.controls.get(&window) {
            let actual_frame = control
                .accepted_placement
                .map_or(PixelRect::new(0, 0, 0, 0), |p| p.rectangle());
            self.presentation
                .update_native_appearance(NativeAppearanceUpdate::Changed {
                    window,
                    appearance: NativeAppearance {
                        actual_frame,
                        corner_radius: control.corner_radius,
                        native_focused: self.native_focus == Some(window),
                        representation: control.presentation.clone(),
                    },
                });
        }
    }

    pub(super) fn set_movement_blocking_for_process(
        &mut self,
        pid: i32,
        blocking: bool,
        now: Instant,
    ) {
        if blocking {
            let application_suppressed = self
                .controls
                .iter()
                .filter(|&(_, control)| control.process_id == pid)
                .any(|(_, control)| control.geometry_suppressed(now));
            if application_suppressed {
                tracing::trace!(
                    process_id = pid,
                    reason = "application_geometry_suppressed",
                    "Movement start did not block placement"
                );
                return;
            }
        }
        for (&handle, control) in self.controls.iter_mut() {
            if control.process_id == pid {
                if control.movement_blocks_placement != blocking {
                    tracing::trace!(window_handle = %handle, process_id = pid, movement_blocks_placement = blocking, pending_placement = ?control.pending_placement, "Movement placement blocking changed");
                }
                control.movement_blocks_placement = blocking;
                if blocking && control.pending_placement == Some(PendingPlacement::Correction) {
                    control.pending_placement = None;
                }
            }
        }
    }

    pub(super) fn install_control(
        &mut self,
        id: WindowHandle,
        process_id: i32,
        rectangle: PixelRect<Logical>,
        corner_radius: FractionalLength<Logical>,
    ) {
        tracing::debug!(window_handle = %id, process_id, initial_rectangle = ?rectangle, "Window admitted to compositor");
        self.controls
            .insert(id, WindowControl::new(process_id, rectangle, corner_radius));
        self.presentation
            .update_native_appearance(NativeAppearanceUpdate::Registered {
                window: id,
                appearance: NativeAppearance {
                    actual_frame: rectangle,
                    corner_radius,
                    native_focused: false,
                    representation: NativeRepresentation::RealWindow,
                },
            });
    }

    pub(super) fn remove_control(&mut self, id: WindowHandle) {
        if let Some(control) = self.controls.remove(&id) {
            tracing::debug!(window_handle = %id, process_id = control.process_id, native_minimized = control.native_minimized, hide_by_minimizing = control.hide_by_minimizing, "Window removed from compositor");
        }
        self.forget_focus(id);
        self.presentation
            .update_native_appearance(NativeAppearanceUpdate::Retired(id));
    }

    pub(super) fn is_logically_managed(&self, id: WindowHandle) -> bool {
        self.controls.contains_key(&id)
            || self
                .logical
                .as_ref()
                .is_some_and(|state| state.windows.contains_key(&id))
    }

    pub(super) fn published_monitors(&self) -> Vec<dome_core::ReportedMonitor<Logical>> {
        self.logical
            .as_ref()
            .map(|state| {
                state
                    .monitors
                    .iter()
                    .map(|m| dome_core::ReportedMonitor {
                        handle: m.handle,
                        device_name: m.device_name.clone(),
                        work_area: m.system_work_area,
                        bounds: m.bounds,
                        scale: m.scale,
                        cg_display_id: m.cg_display_id,
                        gdi_device: None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(in crate::platform::macos) fn shutdown(&mut self) {
        if self.shutdown_completed {
            return;
        }
        self.shutdown_completed = true;
        tracing::info!(
            window_count = self.controls.len(),
            "Window management shutdown started"
        );

        self.window_server.stop_sources();

        self.cancel_focus();

        self.restore();

        if let Err(error) = self.window_server.close_applications() {
            tracing::warn!(operation = "shutdown_accessibility_workers", %error, "Accessibility worker shutdown failed");
        }
        tracing::info!("Window management shutdown completed");
    }

    fn recompute_presentation(&mut self, state: &PublishedState<Logical>) {
        let mut changed = Vec::new();
        for (&handle, control) in self.controls.iter_mut() {
            let presentation = match control.placement_target {
                None
                | Some(PlacementTarget::Hidden { .. })
                | Some(PlacementTarget::Uncontrolled { .. }) => NativeRepresentation::Hidden,
                Some(PlacementTarget::Visible { rectangle, mode }) => {
                    let native_focused = self.native_focus == Some(handle);
                    if control.should_display_as_mirror(native_focused, state) {
                        let visible_rectangle = control.visible_rectangle.unwrap_or(rectangle);
                        let scale = control
                            .current_monitor
                            .and_then(|id| state.monitors.iter().find(|m| m.handle == id))
                            .and_then(|m| m.scale);
                        match scale {
                            Some(scale) => NativeRepresentation::Mirror {
                                rectangle: visible_rectangle,
                                source: PixelRect::from_pixels(
                                    Coordinate::ZERO + (visible_rectangle.x() - rectangle.x()),
                                    Coordinate::ZERO + (visible_rectangle.y() - rectangle.y()),
                                    visible_rectangle.width(),
                                    visible_rectangle.height(),
                                ),
                                source_size: rectangle.size(),
                                scale,
                                floating: mode == DisplayMode::Float,
                            },
                            None => NativeRepresentation::RealWindow,
                        }
                    } else {
                        NativeRepresentation::RealWindow
                    }
                }
            };
            if presentation != control.presentation {
                tracing::debug!(window_handle = %handle, process_id = control.process_id, previous_presentation = ?control.presentation, presentation = ?presentation, placement_target = ?control.placement_target, "Native presentation changed");
                control.presentation = presentation;
                if control.placement_target.is_some() {
                    control.pending_placement = Some(PendingPlacement::Destination);
                }
                changed.push(handle);
            }
        }
        for handle in changed {
            self.send_presentation_for_control(handle);
        }
    }

    fn forget_focus(&mut self, id: WindowHandle) {
        if self.native_focus == Some(id) {
            self.native_focus = None;
            self.revoke_overlay_focus();
        }
    }

    fn activate_changed_selection(&mut self, selected: Option<WindowHandle>, now: Instant) {
        let _span = tracing::debug_span!("selection_activation", logical_selection = ?selected,
            native_focus = ?self.native_focus, deadline = ?self.focus_reports_suppressed_until)
        .entered();
        let Some(selected) = selected else {
            tracing::debug!(
                reason = "empty_selection",
                "Authorizing overlay focus for empty workspace"
            );
            match self.presentation.set_overlay_focus(true) {
                Ok(()) => {
                    self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
                    tracing::debug!(focus_suppression_deadline = ?self.focus_reports_suppressed_until, "Empty-selection overlay authorization accepted");
                }
                Err(error) => {
                    tracing::warn!(%error, "Overlay focus authorization rejected");
                }
            }
            return;
        };
        if !self.controls.contains_key(&selected) {
            tracing::debug!(window_handle = %selected, operation = "activate", reason = "control_missing", "Selection activation rejected");
            return;
        }
        if !self.window_server.contains_window(selected) {
            tracing::debug!(window_handle = %selected, operation = "activate", reason = "native_record_missing", "Selection activation rejected");
            return;
        }
        if self.native_focus == Some(selected) {
            tracing::debug!(window_handle = %selected, operation = "activate", reason = "already_focused", "Selection activation skipped");
            return;
        }
        if let Err(error) = self.presentation.set_overlay_focus(false) {
            tracing::debug!(%error, "Overlay focus disable rejected");
        }
        tracing::debug!(window_handle = %selected, process_id = ?self.window_server.process_id(selected), operation = "activate", "Activating changed selection");
        match self.window_server.activate(selected) {
            Ok(()) => {
                self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
                tracing::debug!(window_handle = %selected, focus_suppression_deadline = ?self.focus_reports_suppressed_until, "Managed activation accepted");
            }
            Err(error) => {
                tracing::warn!(window_handle = %selected, process_id = ?self.window_server.process_id(selected), operation = "activate", %error, result = "submission_failed", "Focus activation failed");
            }
        }
    }

    /// Returns true when constraint learning is suppressed by an active
    /// monitor-change pause.
    fn is_learning_paused(&self) -> bool {
        self.learning_paused_at.is_some()
    }

    fn release_management(&mut self, id: WindowHandle, state: &PublishedState<Logical>) {
        let control = match self.controls.get_mut(&id) {
            Some(c) => c,
            None => return,
        };
        let needs_unminimize = control.hide_by_minimizing;
        let recovery = control.recovery_rectangle;
        let monitor_handle = control.current_monitor;

        control.placement_target = Some(PlacementTarget::Uncontrolled {
            rectangle: recovery.unwrap_or_else(|| {
                control
                    .accepted_placement
                    .map(|p| p.rectangle())
                    .unwrap_or_else(|| PixelRect::new(0, 0, 0, 0))
            }),
        });
        control.pending_placement = None;
        control.placement_attempts = 0;
        control.hide_attempts = 0;
        control.hide_by_minimizing = false;
        control.recovery_rectangle = None;
        control.presentation = NativeRepresentation::RealWindow;

        self.send_presentation_for_control(id);

        if !self.window_server.contains_window(id) {
            return;
        }

        let monitor = monitor_handle
            .and_then(|h| state.monitors.iter().find(|m| m.handle == h))
            .or_else(|| {
                state
                    .monitors
                    .iter()
                    .find(|m| m.handle == state.focused_monitor)
            });
        let work_area = monitor.map(|m| m.system_work_area);

        if let Some(rect) = recovery {
            let area = work_area.unwrap_or(rect);
            let rectangle = centered_position(area, rect.width(), rect.height());
            tracing::debug!(window_handle = %id, operation = "management_release_restore",
                ?recovery, ?rectangle, needs_unminimize, "Submitting restoration for released window");
            if let Err(error) = self.window_server.restore_frame(id, rectangle) {
                tracing::warn!(window_handle = %id, operation = "management_release_restore", %error, "Restoration failed");
            }
        }

        if needs_unminimize && let Err(error) = self.window_server.unminimize(id) {
            tracing::warn!(window_handle = %id, operation = "management_release_unminimize", %error, "Unminimize failed");
        }
    }

    fn receive_update(&mut self, update: DomeUpdate<Logical>, now: Instant) {
        let previous_destination = self
            .logical
            .as_ref()
            .map(|s| (s.selected_window, s.focused_workspace, s.focused_monitor));
        self.derive_placement_targets(&update.state, now);
        self.logical = Some(update.state.clone());
        let new_destination = (
            update.state.selected_window,
            update.state.focused_workspace,
            update.state.focused_monitor,
        );
        if Some(new_destination) != previous_destination {
            self.activate_changed_selection(update.state.selected_window, now);
        }
        for command in update.commands {
            self.submit_discrete_command(command);
        }
    }

    fn derive_placement_targets(&mut self, state: &PublishedState<Logical>, now: Instant) {
        let handles: Vec<WindowHandle> = self.controls.keys().copied().collect();
        for handle in handles {
            let fullscreen = fullscreen_intent(state, handle);
            let previous_fullscreen = self
                .logical
                .as_ref()
                .and_then(|s| fullscreen_intent(s, handle));
            let unchanged_fullscreen = fullscreen.is_some() && fullscreen == previous_fullscreen;
            if let Some(control) = self.controls.get_mut(&handle) {
                control.visible_rectangle = None;
            }
            let published = state.windows.get(&handle);
            let target = match published {
                None => {
                    let was_managed = self.controls.get(&handle).is_some_and(|control| {
                        matches!(
                            control.placement_target,
                            Some(PlacementTarget::Visible { .. })
                                | Some(PlacementTarget::Hidden { .. })
                        )
                    });
                    if was_managed && self.window_server.contains_window(handle) {
                        let control = &self.controls[&handle];
                        tracing::info!(window_handle = %handle, process_id = control.process_id, previous_target = ?control.placement_target, hide_by_minimizing = control.hide_by_minimizing, recovery_rectangle = ?control.recovery_rectangle, operation = "management_release", "Releasing managed placement for unmanaged window");
                        self.release_management(handle, state);
                        continue;
                    }
                    None
                }
                Some(window) if window.minimized => None,
                Some(window) => {
                    let workspace = match window.workspace {
                        Some(ws) => ws,
                        None => {
                            if let Some(control) = self.controls.get_mut(&handle) {
                                if control.placement_target.is_some() {
                                    tracing::debug!(window_handle = %handle, process_id = control.process_id, previous_target = ?control.placement_target, reason = "no_workspace", "Placement target cleared");
                                }
                                control.set_placement_target(None);
                            }
                            continue;
                        }
                    };
                    let workspace_entry = state.workspaces.iter().find(|ws| ws.id == workspace);
                    let shown = state
                        .monitors
                        .iter()
                        .find(|m| m.active_workspace == workspace)
                        .map(|m| &m.layout);
                    let active = workspace_entry.is_some() && shown.is_some();
                    let new_monitor = workspace_entry.map(|ws| ws.monitor);
                    let control = match self.controls.get_mut(&handle) {
                        Some(c) => c,
                        None => continue,
                    };
                    let mut crossed_monitors = false;
                    let previous_monitor = control.current_monitor;
                    if let Some(new_mon) = new_monitor {
                        let crosses = if let Some(prev) = previous_monitor {
                            prev != new_mon
                        } else {
                            let displayed = control.accepted_placement.map_or_else(
                                || {
                                    control
                                        .placement_target
                                        .map_or(PixelRect::new(0, 0, 0, 0), |t| t.rectangle())
                                },
                                |p| p.rectangle(),
                            );
                            state
                                .monitors
                                .iter()
                                .find(|m| {
                                    let b = m.bounds;
                                    let dx = displayed.x().offset().value();
                                    let dy = displayed.y().offset().value();
                                    dx >= b.x.value() as i64
                                        && dy >= b.y.value() as i64
                                        && (dx as f64) < b.x.value() + b.width.value()
                                        && (dy as f64) < b.y.value() + b.height.value()
                                })
                                .is_some_and(|m| m.handle != new_mon)
                        };
                        if crosses {
                            crossed_monitors = true;
                            control.pause_cross_monitor(now);
                        }
                    }
                    control.current_monitor = new_monitor;
                    if !active {
                        Some(PlacementTarget::Hidden {
                            rectangle: control.placement_target.map_or_else(
                                || {
                                    control
                                        .accepted_placement
                                        .map_or(PixelRect::new(0, 0, 0, 0), |p| p.rectangle())
                                },
                                |t| t.rectangle(),
                            ),
                        })
                    } else {
                        let fullscreen_rectangle = match shown {
                            Some(MonitorLayout::Fullscreen {
                                window, rectangle, ..
                            }) if *window == handle => Some(*rectangle),
                            _ => None,
                        };
                        let layout_entry = match shown {
                            Some(MonitorLayout::Tiled { windows, .. }) => windows
                                .iter()
                                .find(|(h, _)| *h == handle)
                                .map(|(_, layout)| layout),
                            _ => None,
                        };
                        match (fullscreen_rectangle, layout_entry) {
                            (
                                None,
                                Some(WorkspaceEntry::Tiling {
                                    rectangle,
                                    visible_rectangle,
                                    ..
                                }),
                            ) => {
                                control.visible_rectangle = Some(*visible_rectangle);
                                if visible_rectangle.is_empty() {
                                    Some(PlacementTarget::Hidden {
                                        rectangle: control.placement_target.map_or_else(
                                            || {
                                                control
                                                    .accepted_placement
                                                    .map_or(PixelRect::new(0, 0, 0, 0), |p| {
                                                        p.rectangle()
                                                    })
                                            },
                                            |t| t.rectangle(),
                                        ),
                                    })
                                } else {
                                    Some(PlacementTarget::Visible {
                                        rectangle: *rectangle,
                                        mode: DisplayMode::Tiling,
                                    })
                                }
                            }
                            (Some(rectangle), _) => {
                                if unchanged_fullscreen
                                    && matches!(
                                        control.placement_target,
                                        Some(PlacementTarget::Visible {
                                            mode: DisplayMode::Fullscreen,
                                            ..
                                        })
                                    )
                                {
                                    control.placement_target
                                } else {
                                    Some(PlacementTarget::Visible {
                                        rectangle,
                                        mode: DisplayMode::Fullscreen,
                                    })
                                }
                            }
                            (None, Some(WorkspaceEntry::Float { .. })) => {
                                if crossed_monitors
                                    && let (Some(prev), Some(new_mon)) =
                                        (previous_monitor, new_monitor)
                                {
                                    let source_area = state
                                        .monitors
                                        .iter()
                                        .find(|m| m.handle == prev)
                                        .map(|m| m.system_work_area);
                                    let dest_area = state
                                        .monitors
                                        .iter()
                                        .find(|m| m.handle == new_mon)
                                        .map(|m| m.system_work_area);
                                    if let (Some(src), Some(dst)) = (source_area, dest_area) {
                                        control.map_float_to_monitor(src, dst);
                                    }
                                }
                                Some(PlacementTarget::Visible {
                                    rectangle: control.placement_target.map_or_else(
                                        || {
                                            control
                                                .accepted_placement
                                                .map_or(PixelRect::new(0, 0, 0, 0), |p| {
                                                    p.rectangle()
                                                })
                                        },
                                        |t| t.rectangle(),
                                    ),
                                    mode: DisplayMode::Float,
                                })
                            }
                            (None, None) => Some(PlacementTarget::Hidden {
                                rectangle: control.placement_target.map_or_else(
                                    || {
                                        control
                                            .accepted_placement
                                            .map_or(PixelRect::new(0, 0, 0, 0), |p| p.rectangle())
                                    },
                                    |t| t.rectangle(),
                                ),
                            }),
                        }
                    }
                }
            };
            if let Some(control) = self.controls.get_mut(&handle) {
                let previous_target = control.placement_target;
                let previous_pending = control.pending_placement;
                if matches!(
                    previous_target,
                    Some(PlacementTarget::Uncontrolled { .. }) | None
                ) && matches!(
                    target,
                    Some(PlacementTarget::Visible { .. }) | Some(PlacementTarget::Hidden { .. })
                ) {
                    control.recovery_rectangle = control
                        .accepted_placement
                        .filter(|placement| matches!(placement, PlacementObservation::Visible(_)))
                        .map(|placement| placement.rectangle())
                        .filter(|rectangle| {
                            rectangle.width().value() > 0 && rectangle.height().value() > 0
                        });
                    tracing::debug!(window_handle = %handle, process_id = control.process_id, recovery_rectangle = ?control.recovery_rectangle, operation = "capture_recovery", "Recovery rectangle captured at management start");
                }
                control.set_placement_target(target);
                if fullscreen.is_some() && !unchanged_fullscreen {
                    control.placement_attempts = 0;
                    control.pending_placement = Some(PendingPlacement::Destination);
                }
                if previous_target != target {
                    tracing::debug!(window_handle = %handle, process_id = control.process_id, ?previous_target, placement_target = ?target, accepted_placement = ?control.accepted_placement, ?previous_pending, pending_placement = ?control.pending_placement, hide_attempts = control.hide_attempts, hide_by_minimizing = control.hide_by_minimizing, "Published layout changed placement target");
                }
            }
        }
        self.recompute_presentation(state);
    }

    fn submit_discrete_command(&self, command: CompositorCommand) {
        let handle = match command {
            CompositorCommand::Close(handle)
            | CompositorCommand::Minimize(handle)
            | CompositorCommand::Restore(handle) => handle,
        };
        if !self.window_server.contains_window(handle) {
            tracing::debug!(window_handle = %handle, ?command, reason = "native_record_missing", result = "rejected", "Discrete command not submitted");
            return;
        }
        tracing::debug!(window_handle = %handle, process_id = ?self.window_server.process_id(handle), ?command, "Submitting discrete command");
        let result = match command {
            CompositorCommand::Close(_) => self.window_server.close(handle),
            CompositorCommand::Minimize(_) => self.window_server.minimize(handle),
            CompositorCommand::Restore(_) => self.window_server.unminimize(handle),
        };
        if let Err(error) = result {
            tracing::warn!(window_handle = %handle, process_id = ?self.window_server.process_id(handle), ?command, %error, result = "submission_failed", "Discrete command failed");
        }
    }

    fn submit_eligible_geometry(&mut self, now: Instant) {
        let monitors = self.logical.as_ref().map(|s| &s.monitors[..]);
        let handles: Vec<WindowHandle> = self.controls.keys().copied().collect();
        for handle in handles {
            let control = match self.controls.get_mut(&handle) {
                Some(c) => c,
                None => continue,
            };
            if control.pending_placement.is_none()
                || control.movement_blocks_placement
                || (control.pending_placement == Some(PendingPlacement::Correction)
                    && control.geometry_suppressed(now))
            {
                continue;
            }
            if !self.window_server.contains_window(handle) {
                continue;
            }
            let result = match control.placement_target {
                Some(PlacementTarget::Hidden { .. }) => {
                    if control.hide_by_minimizing
                        || control.hide_attempts.saturating_add(1) >= FIRST_MINIMIZING_HIDE_ATTEMPT
                    {
                        let hide_attempts_before = control.hide_attempts;
                        let reason = if control.hide_by_minimizing {
                            "hide_by_minimizing"
                        } else {
                            "fourth_hide_attempt"
                        };
                        tracing::debug!(window_handle = %handle, process_id = control.process_id, operation = "minimize", reason, hide_attempts_before, hide_by_minimizing = control.hide_by_minimizing, placement_target = ?control.placement_target, accepted_placement = ?control.accepted_placement, "Submitting native minimization as hide fallback");
                        self.window_server.minimize(handle)
                    } else if let Some(monitors) = monitors {
                        let (x, y) = hidden_position_from_published(monitors);
                        let hide_attempts_before = control.hide_attempts;
                        tracing::debug!(window_handle = %handle, process_id = control.process_id, operation = "hide_at", parking_x = ?x, parking_y = ?y, hide_attempts_before, placement_target = ?control.placement_target, accepted_placement = ?control.accepted_placement, "Submitting offscreen hide attempt");
                        self.window_server.hide_at(
                            handle,
                            FractionalCoordinate::from_pixels(x),
                            FractionalCoordinate::from_pixels(y),
                        )
                    } else {
                        continue;
                    }
                }
                Some(PlacementTarget::Visible { rectangle, .. }) => {
                    if control.hide_by_minimizing {
                        tracing::debug!(window_handle = %handle, process_id = control.process_id, operation = "unminimize", reason = "visible_target_after_minimizing_hide", target_rectangle = ?rectangle, "Submitting restoration before placement");
                        match self.window_server.unminimize(handle) {
                            Ok(()) => control.suppress_geometry_reports(now),
                            Err(error) => {
                                tracing::warn!(window_handle = %handle, process_id = control.process_id, operation = "unminimize", %error, result = "submission_failed", "Restore before placement failed");
                            }
                        }
                    }
                    let native_rectangle =
                        if matches!(control.presentation, NativeRepresentation::Mirror { .. }) {
                            if let Some(monitors) = monitors {
                                let (x, y) = hidden_position_from_published(monitors);
                                PixelRect::from_pixels(x, y, rectangle.width(), rectangle.height())
                            } else {
                                continue;
                            }
                        } else {
                            rectangle
                        };
                    let placement_attempts_before = control.placement_attempts;
                    tracing::debug!(window_handle = %handle, process_id = control.process_id, operation = "set_frame", target_rectangle = ?rectangle, native_rectangle = ?native_rectangle, placement_attempts_before, "Submitting native placement");
                    self.window_server.set_frame(handle, native_rectangle)
                }
                None | Some(PlacementTarget::Uncontrolled { .. }) => continue,
            };
            match result {
                Ok(()) => {
                    control.record_placement_attempt(now);
                    tracing::debug!(window_handle = %handle, process_id = control.process_id, placement_attempts = control.placement_attempts, hide_attempts = control.hide_attempts, suppression_deadline = ?control.geometry_reports_suppressed_until, "Native geometry request submitted");
                }
                Err(error) => {
                    control.pending_placement = None;
                    tracing::warn!(window_handle = %handle, process_id = control.process_id, operation = "placement", placement_target = ?control.placement_target, %error, result = "submission_failed", "Geometry submission failed");
                }
            }
        }
    }

    fn check_focus_expiry(&mut self, now: Instant) -> bool {
        let Some(deadline) = self.focus_reports_suppressed_until else {
            return false;
        };
        if now < deadline {
            return false;
        }
        self.focus_reports_suppressed_until = None;
        tracing::debug!(?deadline, logical_selection = ?self.logical.as_ref().and_then(|state| state.selected_window), native_focus = ?self.native_focus, "Focus report suppression expired");
        true
    }

    fn revoke_overlay_focus(&mut self) {
        if let Err(error) = self.presentation.set_overlay_focus(true) {
            tracing::debug!(%error, "Overlay focus revocation rejected");
        }
    }

    fn cancel_focus(&mut self) {
        self.focus_reports_suppressed_until = None;
        self.revoke_overlay_focus();
    }

    fn process_display_read(
        &mut self,
        result: anyhow::Result<Vec<MonitorObservation>>,
        now: Instant,
    ) {
        let Some(monitors) = process_monitor_read(result) else {
            return;
        };
        self.learning_paused_at = Some(now);
        self.learning_pause_deadline = Some(now + Duration::from_secs(10));
        tracing::debug!(operation = "pause_constraint_learning", reason = "monitor_change", deadline = ?self.learning_pause_deadline, affected_windows = self.controls.len(), "Constraint learning paused");
        for control in self.controls.values_mut() {
            control.pending_evaluation = None;
        }
        let primary = select_primary(&monitors);
        let reported = monitors.iter().map(Into::into).collect();
        self.core_handle.apply_monitors(reported, primary);
    }

    fn finish_learning_pause(&mut self) {
        tracing::debug!(operation = "resume_constraint_learning", reason = "monitor_change_pause_elapsed", paused_at = ?self.learning_paused_at, "Constraint learning resumed");
        self.learning_paused_at = None;
        self.learning_pause_deadline = None;
    }

    fn consume_expired_suppressions(&mut self, now: Instant) -> Vec<(WindowHandle, i32)> {
        let mut app_max_deadline: HashMap<i32, Instant> = HashMap::new();
        for control in self.controls.values() {
            if let Some(deadline) = control.geometry_reports_suppressed_until {
                let pid = control.process_id;
                let entry = app_max_deadline.entry(pid).or_insert(deadline);
                if deadline > *entry {
                    *entry = deadline;
                }
            }
        }
        let eligible_pids: std::collections::HashSet<i32> = app_max_deadline
            .into_iter()
            .filter(|(_, max_deadline)| now >= *max_deadline)
            .map(|(pid, _)| pid)
            .collect();
        let mut expired = Vec::new();
        for (&handle, control) in self.controls.iter_mut() {
            let pid = control.process_id;
            if eligible_pids.contains(&pid) && control.consume_suppression_expiry(now) {
                tracing::debug!(window_handle = %handle, process_id = pid, pending_placement = ?control.pending_placement, hide_attempts = control.hide_attempts, hide_by_minimizing = control.hide_by_minimizing, "Geometry report suppression expired, requesting inventory");
                expired.push((handle, pid));
            }
        }
        expired
    }

    fn request_capture_recovery(&self) {
        self.presentation.request_capture_recovery();
    }

    fn publish_border_sample(&self, border_sample: Option<super::OrderedWindowSample>) {
        self.presentation.update_border_sample(border_sample);
    }

    fn send_changes_to_core(&self, changes: Vec<WindowChange>) {
        for change in changes {
            match change {
                WindowChange::Tracked {
                    window_id,
                    first_sight_border_box,
                    title,
                } => {
                    tracing::info!(window_handle = %window_id, operation = "track_window", result = "reporting", "Reporting window tracking to Core");
                    self.core_handle.track_window(
                        window_id,
                        dome_core::InitialWindowObservation {
                            first_sight_border_box,
                            metadata: dome_core::PartialWindowMetadata {
                                title,
                                ..Default::default()
                            },
                        },
                    );
                }
                WindowChange::AttributesReady {
                    mut window,
                    is_fullscreen,
                } => {
                    window.metadata.position_settable = window.position_settable;
                    window.metadata.size_settable = window.size_settable;
                    window.metadata.main_settable = window.main_settable;
                    let Some(role) = window.role.into_attribute_value() else {
                        continue;
                    };
                    let Some(subrole) = window.subrole.into_attribute_value() else {
                        continue;
                    };
                    window.metadata.role = Some(role);
                    window.metadata.subrole = Some(subrole);
                    tracing::info!(window_handle = %window.id, process_id = window.pid, operation = "complete_window_attributes", result = "reporting", "Reporting window attributes to Core");
                    self.core_handle.complete_window_attributes(
                        window.id,
                        dome_core::WindowAttributes {
                            metadata: Box::new(window.metadata),
                            is_fullscreen,
                            is_root: window.is_root,
                            elevated: None,
                            native_fullscreen: window.native_fullscreen,
                        },
                    );
                }
                // Core does not track corner radius, so there is nothing to forward.
                WindowChange::CornerRadius { .. } => {}
                WindowChange::Removed(id) => {
                    tracing::info!(window_handle = %id, operation = "window_destroyed", result = "reporting", "Reporting window removal to Core");
                    self.core_handle.window_destroyed(id);
                }
                WindowChange::Minimized(id) => {
                    tracing::info!(window_handle = %id, process_id = ?self.window_server.process_id(id), operation = "window_minimized", result = "reporting", "Reporting minimization to Core");
                    self.core_handle.window_minimized(id);
                }
                WindowChange::Focus(id, trace) => {
                    let _span = trace.span().entered();
                    tracing::debug!(window_handle = %id, operation = "window_focused", result = "reporting", "Reporting focus to Core");
                    self.core_handle.window_focused_with_trace(id, false, trace);
                }
                WindowChange::Restored(id) => {
                    tracing::info!(window_handle = %id, operation = "window_restored", result = "reporting", "Reporting restoration to Core");
                    self.core_handle.window_restored(id);
                }
                WindowChange::EnteredNativeFullscreen {
                    window_id,
                    was_minimized,
                } => {
                    tracing::info!(window_handle = %window_id, operation = "set_fullscreen", was_minimized, result = "reporting", "Reporting native fullscreen entry to Core");
                    self.core_handle.set_fullscreen(window_id, was_minimized);
                    self.core_handle
                        .set_window_fullscreen_observation(window_id, true);
                }
                WindowChange::ExitedNativeFullscreen(id) => {
                    tracing::info!(window_handle = %id, operation = "unset_fullscreen", result = "reporting", "Reporting native fullscreen exit to Core");
                    self.core_handle.unset_fullscreen(id);
                    self.core_handle
                        .set_window_fullscreen_observation(id, false);
                }
                WindowChange::Constraint {
                    window_id,
                    constraint,
                } => {
                    tracing::debug!(window_handle = %window_id, operation = "set_window_constraint", constraint = ?constraint, result = "reporting", "Reporting size constraint to Core");
                    self.core_handle
                        .set_window_constraint(window_id, constraint);
                }
                WindowChange::Title { window_id, title } => {
                    tracing::trace!(window_handle = %window_id, operation = "set_window_title", result = "reporting", "Reporting title to Core");
                    self.core_handle.set_window_title(window_id, title);
                }
                WindowChange::Role {
                    window_id,
                    role,
                    subrole,
                } => {
                    tracing::trace!(window_handle = %window_id, ?role, ?subrole, operation = "set_window_role", result = "reporting", "Reporting role to Core");
                    self.core_handle.set_window_role(window_id, role, subrole);
                }
                WindowChange::FullscreenObservation {
                    window_id,
                    is_fullscreen,
                } => {
                    self.core_handle
                        .set_window_fullscreen_observation(window_id, is_fullscreen);
                }
            }
        }
    }

    fn restore(&self) {
        let logical = match self.logical.as_ref() {
            Some(state) => state,
            None => {
                tracing::debug!(
                    reason = "no_published_state",
                    "Shutdown restoration skipped"
                );
                return;
            }
        };
        let primary_monitor = logical
            .monitors
            .iter()
            .find(|m| m.handle == logical.focused_monitor);
        for (&handle, control) in &self.controls {
            if !self.window_server.contains_window(handle) {
                tracing::debug!(window_handle = %handle, process_id = control.process_id, reason = "native_record_missing", "Shutdown restoration skipped");
                continue;
            }
            let published_window = match logical.windows.get(&handle) {
                Some(window) => window,
                None => {
                    tracing::debug!(window_handle = %handle, process_id = control.process_id, reason = "not_in_published_state", "Shutdown restoration skipped");
                    continue;
                }
            };
            if published_window.minimized {
                tracing::debug!(window_handle = %handle, process_id = control.process_id, reason = "logically_minimized", hide_by_minimizing = control.hide_by_minimizing, "Shutdown restoration skipped");
                continue;
            }

            tracing::debug!(window_handle = %handle, process_id = control.process_id, accepted_placement = ?control.accepted_placement, placement_target = ?control.placement_target, hide_by_minimizing = control.hide_by_minimizing, "Evaluating shutdown restoration");
            let needs_unminimize = control.hide_by_minimizing;

            let monitor = control
                .current_monitor
                .and_then(|id| logical.monitors.iter().find(|m| m.handle == id))
                .or(primary_monitor);
            let work_area = match monitor.map(|m| m.system_work_area) {
                Some(area) => area,
                None => {
                    if needs_unminimize && let Err(error) = self.window_server.unminimize(handle) {
                        tracing::warn!(window_handle = %handle, process_id = control.process_id, operation = "unminimize", %error, "Unminimize without positioning failed");
                    }
                    continue;
                }
            };

            let accepted = control.accepted_placement.map(|p| p.rectangle());
            let has_usable_dimensions = accepted
                .map(|r| r.width().value() > 0 && r.height().value() > 0)
                .unwrap_or(false);

            if has_usable_dimensions {
                let rect = accepted.unwrap();
                let rectangle = centered_position(work_area, rect.width(), rect.height());
                tracing::debug!(window_handle = %handle, process_id = control.process_id, operation = "restore_frame", target_rectangle = ?rectangle, "Submitting shutdown restoration");
                if let Err(error) = self.window_server.restore_frame(handle, rectangle) {
                    tracing::warn!(window_handle = %handle, process_id = control.process_id, operation = "restore_frame", %error, "Restoration failed, continuing");
                }
            }

            if needs_unminimize && let Err(error) = self.window_server.unminimize(handle) {
                tracing::warn!(window_handle = %handle, process_id = control.process_id, operation = "unminimize", %error, "Unminimize during restoration failed, continuing");
            }
        }
    }
}

// macOS does not allow windows to go fully offscreen, so the parking position leaves one pixel
// on the display boundary. See https://nikitabobko.github.io/AeroSpace/guide#emulation-of-virtual-workspaces
fn hidden_position_from_published(
    monitors: &[dome_core::PublishedMonitor<Logical>],
) -> (Coordinate<Logical>, Coordinate<Logical>) {
    let monitor = monitors
        .iter()
        .max_by_key(|m| m.system_work_area.right().offset() + m.system_work_area.bottom().offset())
        .expect("at least one published monitor");
    (
        monitor.system_work_area.right() - Length::new(1),
        monitor.system_work_area.bottom() - Length::new(1),
    )
}

#[derive(PartialEq)]
struct FullscreenIntent {
    workspace: WorkspaceId,
    monitor: MonitorHandle,
    allocation: PixelRect<Logical>,
    rectangle: PixelRect<Logical>,
    limits: SizeLimits<Logical>,
}

fn fullscreen_intent(
    state: &PublishedState<Logical>,
    window: WindowHandle,
) -> Option<FullscreenIntent> {
    let managed = state.windows.get(&window)?;
    if managed.minimized || managed.display_mode != Some(DisplayMode::Fullscreen) {
        return None;
    }
    let workspace = managed.workspace?;
    let monitor = state
        .monitors
        .iter()
        .find(|monitor| monitor.active_workspace == workspace)?;
    let MonitorLayout::Fullscreen {
        window: covering,
        rectangle,
        limits,
    } = &monitor.layout
    else {
        return None;
    };
    if *covering != window {
        return None;
    }
    Some(FullscreenIntent {
        workspace,
        monitor: monitor.handle,
        allocation: monitor.work_area,
        rectangle: *rectangle,
        limits: *limits,
    })
}

fn centered_position(
    monitor: PixelRect<Logical>,
    width: Length<Logical>,
    height: Length<Logical>,
) -> PixelRect<Logical> {
    let x = if width <= monitor.width() {
        monitor.x() + (monitor.width() - width) / 2
    } else {
        monitor.x()
    };
    let y = if height <= monitor.height() {
        monitor.y() + (monitor.height() - height) / 2
    } else {
        monitor.y()
    };
    PixelRect::from_pixels(x, y, width, height)
}

#[cfg(test)]
pub(in crate::platform::macos) mod tests;
