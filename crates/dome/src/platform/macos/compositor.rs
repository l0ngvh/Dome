use futures::{FutureExt, StreamExt};
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use dome_core::{
    CompositorCommand, Coordinate, DisplayMode, DomeUpdate, FractionalCoordinate, FractionalLength,
    Length, LimitObservation, LimitUpdate, Logical, MonitorHandle, MonitorLayout, PixelRect,
    PublishedState, SizeLimits, WindowHandle, WorkspaceEntry, WorkspaceId,
};
use tokio::sync::mpsc::UnboundedReceiver;
use tracing::instrument::Instrumented;

use reconcile::WindowChange;

use crate::platform::animation::{
    DecorationAnimations, PresentationAnimation, RectangleAnimation, RectanglePairAnimation,
    RectangleProgress, TransitionDirection, VisibilityTransition, WindowAnimationState,
    bounded_transition_endpoint, classify_visibility_transition, scrolling_direction,
};
use crate::platform::macos::appkit::{DesktopShellHandle, MonitorObservation};
use crate::platform::macos::overlays::scene::{
    NativeAppearance, NativeAppearanceUpdate, NativeRepresentation,
};
use crate::platform::macos::window_server::{
    NativeWindowServer, WindowNotification, process_monitor_read, select_primary,
};
use crate::platform::placement::{
    MAX_HIDE_ATTEMPTS, MAX_PLACEMENT_ATTEMPTS, NativeMinimization, ObservationContext,
    ObservationDecision, PendingPlacement, PlacementObservation, PlacementTarget,
    classify_native_placement, interpret_observation, next_hide_uses_minimization,
    placement_correction,
};
use crate::platform::scene::{ProxyGeometry, TabBandGeometry};
use crate::platform::startup::stop_requested;

mod reconcile;

pub(in crate::platform::macos) struct Compositor {
    window_server: Rc<NativeWindowServer>,
    controls: HashMap<WindowHandle, WindowControl>,
    logical: Option<PublishedState<Logical>>,
    native_focus: Option<WindowHandle>,
    focus_reports_suppressed_until: Option<Instant>,
    learning_paused_at: Option<Instant>,
    learning_pause_deadline: Option<Instant>,
    updates: futures::stream::BoxStream<'static, DomeUpdate<Logical>>,
    core_handle: dome_core::CoreHandle<Logical>,
    display_events: UnboundedReceiver<Instrumented<anyhow::Result<Vec<MonitorObservation>>>>,
    presentation: DesktopShellHandle,
    last_relayed_proxies: Vec<ProxyGeometry<Logical>>,
    decoration_animations: DecorationAnimations<Logical>,
    last_relayed_tab_bands: Vec<TabBandGeometry<Logical>>,
    shutdown_completed: bool,
}

impl Compositor {
    pub(in crate::platform::macos) fn new(
        window_server: Rc<NativeWindowServer>,
        updates: futures::stream::BoxStream<'static, DomeUpdate<Logical>>,
        core_handle: dome_core::CoreHandle<Logical>,
        display_events: UnboundedReceiver<Instrumented<anyhow::Result<Vec<MonitorObservation>>>>,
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
            last_relayed_proxies: Vec::new(),
            decoration_animations: DecorationAnimations::default(),
            last_relayed_tab_bands: Vec::new(),
            shutdown_completed: false,
        }
    }

    pub(in crate::platform::macos) async fn run(
        &mut self,
        notifications: &mut UnboundedReceiver<Instrumented<WindowNotification>>,
        install_sources: impl Future<Output = anyhow::Result<()>>,
        ready: std::sync::mpsc::Sender<()>,
        mut stop: tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let result = tokio::select! {
            biased;
            () = stop_requested(&mut stop) => Ok(()),
            result = async {
                install_sources.await?;
                tracing::info!("Window management native sources ready");
                self.finish_initial_learning_pause();
                ready.send(())?;
                let mut clock = tokio::time::interval(Duration::from_nanos(1_000_000_000 / 120));
                clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        _ = clock.tick() => self.clock(Instant::now()),
                        Some(notification) = notifications.recv() => {
                            let span = notification.span().clone();
                            span.in_scope(|| self.notification(notification.into_inner(), Instant::now()));
                        }
                    }
                }
            } => result,
        };
        self.shutdown();
        result
    }

    fn clock(&mut self, now: Instant) {
        let updates: Vec<_> =
            std::iter::from_fn(|| self.updates.next().now_or_never().flatten()).collect();
        let display_reads: Vec<_> = receive_display_prefix(&mut self.display_events).collect();
        for read in display_reads {
            let span = read.span().clone();
            span.in_scope(|| self.process_display_read(read.into_inner(), now));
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
        self.advance_animations(now);
        let proxies = self.calculate_proxy_animations(now);
        let tab_bands = self
            .decoration_animations
            .calculate(self.logical.as_ref(), now);
        self.relay_calculated_geometry(proxies, tab_bands);
        self.submit_eligible_geometry(now);
        if focus_expiry {
            self.window_server.request_focus();
        }
        let read_pids: std::collections::HashSet<_> = expired.iter().map(|(_, pid)| *pid).collect();
        let requested: Vec<WindowHandle> = self.controls.keys().copied().collect();
        for pid in read_pids {
            tracing::debug!(process_id = pid, "Geometry report suppression expired");
            self.window_server
                .request_app_windows(pid, requested.clone(), now);
        }
        self.window_server.request_border_sample();
    }

    fn notification(&mut self, notification: WindowNotification, now: Instant) {
        if let WindowNotification::BorderSample(sample) = notification {
            self.publish_border_sample(sample);
            return;
        }
        let span = match &notification {
            WindowNotification::Acquired(window) => tracing::debug_span!(
                "acquired",
                window_handle = %window.id,
                process_id = window.pid
            ),
            WindowNotification::ImmediateMovementObserved(observation) => {
                tracing::debug_span!("immediate_movement_observed", process_id = observation.pid)
            }
            WindowNotification::AppWindows(app) => {
                tracing::debug_span!("app_windows", process_id = app.pid)
            }
            WindowNotification::AllWindows(_) => tracing::debug_span!("all_windows"),
            WindowNotification::PostMovementGeometryObserved { app } => {
                tracing::debug_span!("post_movement_geometry_observed", process_id = app.pid)
            }
            WindowNotification::Focus { id, .. } => {
                tracing::debug_span!("focus_observed", window_handle = %id)
            }
            WindowNotification::NativeFullscreen(focused) => {
                tracing::debug_span!("native_fullscreen_observed", process_id = focused.pid)
            }
            WindowNotification::Title { id, .. } => {
                tracing::debug_span!("title_observed", window_handle = %id)
            }
            WindowNotification::AppRemoved { pid } => {
                tracing::debug_span!("app_removed", process_id = pid)
            }
            WindowNotification::WindowRemoved(_) => tracing::debug_span!("window_removed"),
            WindowNotification::MovementStarted { pid } => {
                tracing::debug_span!("movement_started", process_id = pid)
            }
            WindowNotification::MovementStopped { pid } => {
                tracing::debug_span!("movement_stopped", process_id = pid)
            }
            WindowNotification::BorderSample(_) => tracing::Span::none(),
        };
        let _span = span.entered();
        let changes = self.reconcile(notification, now);
        self.request_capture_recovery();
        self.send_changes_to_core(changes);
    }

    fn is_focus_suppressed(&self, now: Instant) -> bool {
        self.focus_reports_suppressed_until
            .is_some_and(|deadline| now < deadline)
    }

    fn update_native_focus(&mut self, window: Option<WindowHandle>) {
        let window = window.filter(|w| self.controls.contains_key(w));
        let previous = self.native_focus;
        if previous == window {
            return;
        }
        tracing::debug!(
            previous_window_handle = previous.map(tracing::field::display),
            window_handle = window.map(tracing::field::display),
            "Native focus changed"
        );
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

    fn finish_initial_learning_pause(&mut self) {
        if self.learning_pause_deadline.is_none() {
            if self.learning_paused_at.is_some() {
                tracing::debug!("Initial constraint learning pause ended");
            }
            self.learning_paused_at = None;
        }
        self.log_state();
    }

    fn accept_observation(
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
            return None;
        }
        match native_minimized {
            NativeMinimization::Minimized => control.mark_minimized(),
            NativeMinimization::NonMinimized => control.mark_restored(),
            NativeMinimization::Unknown => {}
        }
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
        let classified = classify_native_placement(
            native_minimized,
            visible_geometry,
            monitors
                .iter()
                .map(|monitor| PixelRect::from_dimension(monitor.bounds)),
            retained_rect,
        )?;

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

        let decision = interpret_observation(ObservationContext {
            logically_minimized,
            hide_by_minimizing: control.hide_by_minimizing,
            target: control.placement_target.as_ref(),
            accepted: control.accepted_placement.as_ref(),
            native_minimization: native_minimized,
            observation: match classified_geometry {
                Some(rectangle) => PlacementObservation::Visible(rectangle),
                None => classified,
            },
        });

        match decision {
            ObservationDecision::ReportRestoration(rect) => {
                control.movement_blocks_placement = false;
                if let Some(state) = self.logical.clone() {
                    self.recompute_presentation(&state);
                }
                self.send_presentation_for_control(window);
                Some(ObservationInput::Restoration(rect))
            }
            ObservationDecision::ReportMinimization => Some(ObservationInput::Minimization),
            ObservationDecision::AcceptHidden {
                rectangle: retained_rect,
            } => {
                let control = self.controls.get_mut(&window).unwrap();
                let previous_pending = control.pending_placement;
                let accepted = PlacementObservation::Hidden {
                    rectangle: retained_rect,
                };
                if control.accepted_placement != Some(accepted) {
                    tracing::trace!(window_handle = %window, accepted_placement = %accepted, "Accepted placement changed");
                }
                control.accepted_placement = Some(accepted);
                control.animation.last_submitted_visible = None;
                control.animation.last_submission_hidden = true;
                control.evaluate_correction(
                    PlacementObservation::Hidden {
                        rectangle: retained_rect,
                    },
                    logically_selected,
                );
                if previous_pending != control.pending_placement {
                    tracing::debug!(window_handle = %window, previous_pending = previous_pending.map(tracing::field::display), pending_placement = control.pending_placement.map(tracing::field::display), placement_attempts = control.placement_attempts, "Hidden observation changed placement correction");
                }
                if let Some(state) = self.logical.clone() {
                    self.recompute_presentation(&state);
                }
                self.send_presentation_for_control(window);
                None
            }
            ObservationDecision::CorrectReappearance(rect) => {
                let control = self.controls.get_mut(&window).unwrap();
                let previous_pending = control.pending_placement;
                control
                    .evaluate_correction(PlacementObservation::Visible(rect), logically_selected);
                if previous_pending != control.pending_placement {
                    tracing::debug!(window_handle = %window, observed_rectangle = %rect, placement_target = control.placement_target.map(tracing::field::display), previous_pending = previous_pending.map(tracing::field::display), pending_placement = control.pending_placement.map(tracing::field::display), hide_attempts = control.hide_attempts, hide_by_minimizing = control.hide_by_minimizing, logically_selected, "Reappearance changed hide correction");
                }
                None
            }
            ObservationDecision::AcceptVisible(rect) => {
                let monitor_learning_paused = self.is_learning_paused();
                let control = self.controls.get_mut(&window).unwrap();
                let previous_pending = control.pending_placement;
                if control.accepted_placement != Some(PlacementObservation::Visible(rect)) {
                    tracing::trace!(window_handle = %window, accepted_placement = %rect, "Accepted placement changed");
                }
                control.animation.last_submitted_visible = None;
                control.animation.last_submission_hidden = false;
                let constraint = control.reconcile_visible(
                    notification,
                    monitor_learning_paused,
                    rect,
                    classified,
                    logically_selected,
                    now,
                );
                if previous_pending != control.pending_placement {
                    tracing::debug!(window_handle = %window, observed_rectangle = %rect, placement_target = control.placement_target.map(tracing::field::display), previous_pending = previous_pending.map(tracing::field::display), pending_placement = control.pending_placement.map(tracing::field::display), hide_attempts = control.hide_attempts, placement_attempts = control.placement_attempts, "Visible observation changed placement correction");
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
            ObservationDecision::Ignore => None,
        }
    }

    fn fullscreen_constraints_changed(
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

    fn reconcile_settled_fullscreen(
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

    fn send_presentation_for_control(&self, window: WindowHandle) {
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

    fn set_movement_blocking_for_process(&mut self, pid: i32, blocking: bool, now: Instant) {
        if blocking {
            let application_suppressed = self
                .controls
                .iter()
                .filter(|&(_, control)| control.process_id == pid)
                .any(|(_, control)| control.geometry_suppressed(now));
            if application_suppressed {
                return;
            }
        }
        let mut pending_changed = false;
        for control in self.controls.values_mut() {
            if control.process_id == pid {
                if control.movement_blocks_placement != blocking
                    && control.pending_placement.is_some()
                {
                    pending_changed = true;
                }
                control.movement_blocks_placement = blocking;
                if blocking && control.pending_placement == Some(PendingPlacement::Correction) {
                    control.pending_placement = None;
                }
            }
        }
        if pending_changed {
            if blocking {
                tracing::debug!(process_id = pid, "Movement blocked pending placement");
            } else {
                tracing::debug!(process_id = pid, "Movement stopped");
            }
        }
    }

    fn install_control(
        &mut self,
        id: WindowHandle,
        process_id: i32,
        rectangle: PixelRect<Logical>,
        corner_radius: FractionalLength<Logical>,
    ) {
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

    fn remove_control(&mut self, id: WindowHandle) {
        self.controls.remove(&id);
        self.forget_focus(id);
        self.presentation
            .update_native_appearance(NativeAppearanceUpdate::Retired(id));
    }

    fn is_logically_managed(&self, id: WindowHandle) -> bool {
        self.controls.contains_key(&id)
            || self
                .logical
                .as_ref()
                .is_some_and(|state| state.windows.contains_key(&id))
    }

    fn published_monitors(&self) -> Vec<dome_core::ReportedMonitor<Logical>> {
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

    fn shutdown(&mut self) {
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
            tracing::warn!(%error, "Accessibility worker shutdown failed");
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
                tracing::debug!(window_handle = %handle, previous_presentation = %control.presentation, presentation = %presentation, placement_target = control.placement_target.map(tracing::field::display), "Native presentation changed");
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
        let _span = tracing::debug_span!(
            "selection_activation",
            logical_selection = selected.map(tracing::field::display),
            native_focus = self.native_focus.map(tracing::field::display)
        )
        .entered();
        let Some(selected) = selected else {
            match self.presentation.set_overlay_focus(true) {
                Ok(()) => {
                    self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
                    tracing::debug!("Overlay focus authorized for empty selection");
                }
                Err(error) => {
                    tracing::warn!(%error, "Overlay focus authorization rejected");
                }
            }
            return;
        };
        if !self.controls.contains_key(&selected) {
            tracing::debug!("Selection activation skipped for window without control");
            return;
        }
        if !self.window_server.contains_window(selected) {
            tracing::debug!("Selection activation skipped for window without native record");
            return;
        }
        if let Err(error) = self.presentation.set_overlay_focus(false) {
            tracing::debug!(%error, "Overlay focus disable rejected");
        }
        tracing::debug!("Activating changed selection");
        match self.window_server.activate(selected) {
            Ok(()) => {
                self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
            }
            Err(error) => {
                tracing::warn!(%error, "Focus activation failed");
            }
        }
    }

    /// Returns true when constraint learning is suppressed by an active
    /// monitor-change pause.
    fn is_learning_paused(&self) -> bool {
        self.learning_paused_at.is_some()
    }

    fn receive_update(&mut self, update: DomeUpdate<Logical>, now: Instant) {
        let previous_destination = self
            .logical
            .as_ref()
            .map(|s| (s.selected_window, s.focused_workspace, s.focused_monitor));
        self.derive_placement_targets(&update.state, now);
        self.decoration_animations.retain_published(&update.state);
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
        self.presentation.update_scene(
            crate::platform::scene::DesktopShellSceneUpdate::LogicalPublication(update.state),
        );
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
            let visibility = classify_visibility_transition(self.logical.as_ref(), state, handle);
            let target = match published {
                None => None,
                Some(window) if window.minimized => None,
                Some(window) => {
                    let workspace = match window.workspace {
                        Some(ws) => ws,
                        None => {
                            if let Some(control) = self.controls.get_mut(&handle) {
                                if control.placement_target.is_some() {
                                    tracing::debug!(window_handle = %handle, previous_target = control.placement_target.map(tracing::field::display), "Placement target cleared for window without workspace");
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
                                        .map_or(PixelRect::new(0, 0, 0, 0), |placement| {
                                            placement.rectangle()
                                        })
                                },
                                |target| target.rectangle(),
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
                if let Some(visibility) = visibility {
                    control.animation.pending_visibility = Some(visibility);
                }
                control.set_placement_target(target);
                if let Some(visibility) = visibility {
                    control.animation.requested = matches!(
                        visibility,
                        VisibilityTransition::Workspace | VisibilityTransition::Scrolling { .. }
                    );
                    if !control.animation.requested {
                        control.animation.animation = None;
                    }
                }
                if fullscreen.is_some() && !unchanged_fullscreen {
                    control.placement_attempts = 0;
                    control.pending_placement = Some(PendingPlacement::Destination);
                }
                if previous_target != target {
                    tracing::debug!(window_handle = %handle, previous_target = previous_target.map(tracing::field::display), placement_target = target.map(tracing::field::display), accepted_placement = control.accepted_placement.map(tracing::field::display), previous_pending = previous_pending.map(tracing::field::display), pending_placement = control.pending_placement.map(tracing::field::display), hide_attempts = control.hide_attempts, hide_by_minimizing = control.hide_by_minimizing, "Placement target changed");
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
            tracing::debug!(%command, "Core command skipped for window without native record");
            return;
        }
        tracing::debug!(%command, "Core command submitted");
        let result = match command {
            CompositorCommand::Close(_) => self.window_server.close(handle),
            CompositorCommand::Minimize(_) => self.window_server.minimize(handle),
            CompositorCommand::Restore(_) => self.window_server.unminimize(handle),
        };
        if let Err(error) = result {
            tracing::warn!(%command, %error, "Core command failed");
        }
    }

    fn advance_animations(&mut self, now: Instant) {
        let animation_enabled = self
            .logical
            .as_ref()
            .is_some_and(|state| state.animation_enabled);
        let handles: Vec<_> = self.controls.keys().copied().collect();
        for handle in handles {
            let monitor = self
                .controls
                .get(&handle)
                .and_then(|control| control.current_monitor)
                .and_then(|monitor| {
                    self.logical
                        .as_ref()?
                        .monitors
                        .iter()
                        .find(|published| published.handle == monitor)
                        .map(|published| PixelRect::from_dimension(published.bounds))
                });
            let Some(control) = self.controls.get_mut(&handle) else {
                continue;
            };
            if matches!(control.presentation, NativeRepresentation::Mirror { .. }) {
                continue;
            }
            if !animation_enabled {
                control.animation.animation = None;
                control.animation.pending_visibility = None;
                control.animation.requested = false;
                continue;
            }
            let transition = control.animation.pending_visibility;
            let (rectangle, hiding) = match control.placement_target {
                Some(PlacementTarget::Visible { rectangle, .. }) => (rectangle, false),
                Some(PlacementTarget::Hidden { rectangle })
                    if matches!(
                        transition,
                        Some(
                            VisibilityTransition::Workspace
                                | VisibilityTransition::Scrolling { .. }
                        )
                    ) =>
                {
                    (rectangle, true)
                }
                _ => {
                    control.animation.animation = None;
                    continue;
                }
            };
            if control.pending_placement != Some(PendingPlacement::Destination)
                || control.movement_blocks_placement
            {
                control.animation.animation = None;
                continue;
            }
            if control.native_minimized
                || !(matches!(control.presentation, NativeRepresentation::RealWindow)
                    || hiding && matches!(control.presentation, NativeRepresentation::Hidden))
                || !self.window_server.contains_window(handle)
            {
                control.animation.animation = None;
                control.animation.pending_visibility = None;
                control.animation.requested = false;
                continue;
            }
            let Some(monitor) = monitor else {
                control.animation.animation = None;
                continue;
            };
            let endpoint = transition.and_then(|transition| match transition {
                VisibilityTransition::Workspace => Some(bounded_transition_endpoint(
                    rectangle,
                    monitor,
                    TransitionDirection::Workspace {
                        toward_bottom_right: true,
                    },
                )),
                VisibilityTransition::Scrolling { prior_full } => {
                    Some(bounded_transition_endpoint(
                        if hiding { prior_full } else { rectangle },
                        monitor,
                        scrolling_direction(prior_full, monitor),
                    ))
                }
                VisibilityTransition::InPlace | VisibilityTransition::InitiallyHidden => None,
            });
            let animation_target = if hiding {
                let Some(endpoint) = endpoint else {
                    control.animation.pending_visibility = None;
                    control.animation.requested = false;
                    continue;
                };
                endpoint
            } else {
                rectangle
            };
            if control.animation.requested {
                match control.animation.animation.as_mut() {
                    Some(PresentationAnimation::Real(animation))
                        if animation.target() != animation_target =>
                    {
                        animation.retarget(animation_target, now);
                    }
                    Some(PresentationAnimation::Proxy(_)) => continue,
                    None => {
                        let start = if hiding {
                            control.animation.last_submitted_visible.or_else(|| {
                                control
                                    .accepted_placement
                                    .and_then(|placement| match placement {
                                        PlacementObservation::Visible(frame) => Some(frame),
                                        PlacementObservation::Hidden { .. } => None,
                                    })
                            })
                        } else if transition.is_some()
                            && (control.animation.last_submission_hidden
                                || (control.animation.last_submitted_visible.is_none()
                                    && matches!(
                                        control.accepted_placement,
                                        Some(PlacementObservation::Hidden { .. })
                                    )))
                        {
                            endpoint
                        } else {
                            control.animation.last_submitted_visible.or_else(|| {
                                control
                                    .accepted_placement
                                    .and_then(|placement| match placement {
                                        PlacementObservation::Visible(frame) => Some(frame),
                                        PlacementObservation::Hidden { .. } => None,
                                    })
                            })
                        };
                        if let Some(start) = start.filter(|start| *start != animation_target) {
                            control.animation.animation = Some(PresentationAnimation::Real(
                                RectangleAnimation::start(start, animation_target, now),
                            ));
                        } else {
                            control.animation.pending_visibility = None;
                            control.animation.requested = false;
                        }
                    }
                    _ => {}
                }
            }
            let Some(PresentationAnimation::Real(animation)) = control.animation.animation else {
                continue;
            };
            match animation.frame(now) {
                RectangleProgress::Running(frame) => {
                    match self.window_server.set_animation_frame(handle, frame) {
                        Ok(()) => {
                            control.suppress_geometry_reports(now);
                            control.animation.last_submitted_visible = Some(frame);
                            control.animation.last_submission_hidden = false;
                        }
                        Err(error) => {
                            control.animation.animation = None;
                            if hiding {
                                control.animation.pending_visibility = None;
                            }
                            control.animation.requested = false;
                            tracing::warn!(window_handle = %handle, %error, "Animation frame submission failed");
                        }
                    }
                }
                RectangleProgress::Complete(frame) => {
                    if hiding {
                        match self.window_server.set_animation_frame(handle, frame) {
                            Ok(()) => {
                                control.suppress_geometry_reports(now);
                                control.animation.last_submitted_visible = Some(frame);
                                control.animation.last_submission_hidden = false;
                            }
                            Err(error) => {
                                tracing::warn!(window_handle = %handle, %error, "Animation endpoint submission failed");
                                control.animation.animation = None;
                                control.animation.requested = false;
                            }
                        }
                    }
                    control.animation.animation = None;
                    control.animation.pending_visibility = None;
                    control.animation.requested = false;
                }
            }
        }
    }

    fn calculate_proxy_animations(&mut self, now: Instant) -> Vec<ProxyGeometry<Logical>> {
        let animation_enabled = self
            .logical
            .as_ref()
            .is_some_and(|state| state.animation_enabled);
        let mut overrides = Vec::new();
        for (&window, control) in &mut self.controls {
            let NativeRepresentation::Mirror {
                rectangle,
                source,
                source_size,
                ..
            } = control.presentation
            else {
                if matches!(
                    control.animation.animation,
                    Some(PresentationAnimation::Proxy(_))
                ) {
                    control.animation.animation = None;
                }
                control.animation.shown_proxy = None;
                continue;
            };
            if matches!(
                control.animation.animation,
                Some(PresentationAnimation::Real(_))
            ) {
                control.animation.animation = None;
            }
            let target = (
                PixelRect::from_pixels(
                    rectangle.x() - (source.x() - Coordinate::ZERO),
                    rectangle.y() - (source.y() - Coordinate::ZERO),
                    source_size.width,
                    source_size.height,
                ),
                rectangle,
            );
            let Some(shown) = control.animation.shown_proxy else {
                control.animation.shown_proxy = Some(target);
                continue;
            };

            if !animation_enabled {
                let was_active = matches!(
                    control.animation.animation,
                    Some(PresentationAnimation::Proxy(_))
                ) || shown != target;
                control.animation.animation = None;
                control.animation.shown_proxy = Some(target);
                if was_active {
                    overrides.push(ProxyGeometry {
                        window,
                        full: target.0,
                        visible: target.1,
                    });
                }
                continue;
            }

            match control.animation.animation.as_mut() {
                Some(PresentationAnimation::Proxy(animation)) if animation.target() != target => {
                    animation.retarget(target.0, target.1, now);
                }
                Some(PresentationAnimation::Real(_)) | None if shown != target => {
                    control.animation.animation = Some(PresentationAnimation::Proxy(
                        RectanglePairAnimation::start(shown.0, shown.1, target.0, target.1, now),
                    ));
                }
                _ => {}
            }

            let Some(PresentationAnimation::Proxy(animation)) = control.animation.animation else {
                continue;
            };
            let (full, visible) = animation.frame(now);
            let complete = matches!(full, RectangleProgress::Complete(_))
                && matches!(visible, RectangleProgress::Complete(_));
            let geometry = ProxyGeometry {
                window,
                full: match full {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
                visible: match visible {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
            };
            control.animation.shown_proxy = Some((geometry.full, geometry.visible));
            overrides.push(geometry);
            if complete {
                control.animation.animation = None;
            }
        }

        overrides.sort_by_key(|geometry| geometry.window);
        overrides
    }

    fn relay_calculated_geometry(
        &mut self,
        proxies: Vec<ProxyGeometry<Logical>>,
        tab_bands: Vec<TabBandGeometry<Logical>>,
    ) {
        if proxies == self.last_relayed_proxies && tab_bands == self.last_relayed_tab_bands {
            return;
        }
        self.last_relayed_proxies = proxies.clone();
        self.last_relayed_tab_bands = tab_bands.clone();
        self.presentation.update_scene(
            crate::platform::scene::DesktopShellSceneUpdate::CalculatedGeometry {
                proxies,
                tab_bands,
            },
        );
    }

    fn submit_eligible_geometry(&mut self, now: Instant) {
        let animation_enabled = self
            .logical
            .as_ref()
            .is_some_and(|state| state.animation_enabled);
        let monitors = self.logical.as_ref().map(|s| &s.monitors[..]);
        let handles: Vec<WindowHandle> = self.controls.keys().copied().collect();
        for handle in handles {
            let control = match self.controls.get_mut(&handle) {
                Some(c) => c,
                None => continue,
            };
            if control.pending_placement.is_none()
                || matches!(
                    control.animation.animation,
                    Some(PresentationAnimation::Real(_))
                )
                || control.movement_blocks_placement
                || (control.pending_placement == Some(PendingPlacement::Correction)
                    && control.geometry_suppressed(now))
            {
                continue;
            }
            if animation_enabled
                && matches!(
                    control.placement_target,
                    Some(PlacementTarget::Hidden { .. })
                )
                && matches!(
                    control.animation.pending_visibility,
                    Some(VisibilityTransition::Workspace | VisibilityTransition::Scrolling { .. })
                )
            {
                continue;
            }
            if !self.window_server.contains_window(handle) {
                continue;
            }
            let result = match control.placement_target {
                Some(PlacementTarget::Hidden { .. }) => {
                    if control.hide_by_minimizing
                        || next_hide_uses_minimization(control.hide_attempts)
                    {
                        tracing::debug!(window_handle = %handle, hide_attempts_before = control.hide_attempts, hide_by_minimizing = control.hide_by_minimizing, "Minimizing hide submitted");
                        self.window_server.minimize(handle)
                    } else if let Some(monitors) = monitors {
                        let (x, y) = hidden_position_from_published(monitors);
                        tracing::debug!(window_handle = %handle, offscreen_position = %format_args!("{x},{y}"), hide_attempts_before = control.hide_attempts, "Offscreen hide submitted");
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
                        tracing::debug!(window_handle = %handle, target_rectangle = %rectangle, "Restoration before placement submitted");
                        match self.window_server.unminimize(handle) {
                            Ok(()) => control.suppress_geometry_reports(now),
                            Err(error) => {
                                tracing::warn!(window_handle = %handle, %error, "Restoration before placement failed");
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
                    let mirrored_rectangle = (native_rectangle != rectangle)
                        .then_some(native_rectangle)
                        .map(tracing::field::display);
                    if control.pending_placement == Some(PendingPlacement::Correction) {
                        tracing::debug!(window_handle = %handle, target_rectangle = %rectangle, native_rectangle = mirrored_rectangle, placement_attempts_before, "Placement correction submitted");
                    } else {
                        tracing::debug!(window_handle = %handle, target_rectangle = %rectangle, native_rectangle = mirrored_rectangle, placement_attempts_before, "Placement submitted");
                    }
                    self.window_server.set_frame(handle, native_rectangle)
                }
                None | Some(PlacementTarget::Uncontrolled { .. }) => continue,
            };
            match result {
                Ok(()) => {
                    if let Some(PlacementTarget::Visible { rectangle, .. }) =
                        control.placement_target
                        && matches!(control.presentation, NativeRepresentation::RealWindow)
                    {
                        control.animation.last_submitted_visible = Some(rectangle);
                        control.animation.last_submission_hidden = false;
                    } else if matches!(
                        control.placement_target,
                        Some(PlacementTarget::Hidden { .. })
                    ) {
                        control.animation.last_submission_hidden = true;
                    }
                    control.animation.pending_visibility = None;
                    control.animation.requested = false;
                    control.record_placement_attempt(now);
                    match control.placement_target {
                        Some(PlacementTarget::Hidden { .. })
                            if control.hide_attempts == MAX_HIDE_ATTEMPTS =>
                        {
                            tracing::debug!(window_handle = %handle, hide_attempts = control.hide_attempts, "Final hide attempt submitted");
                        }
                        Some(PlacementTarget::Visible { .. })
                            if control.placement_attempts == MAX_PLACEMENT_ATTEMPTS =>
                        {
                            tracing::debug!(window_handle = %handle, placement_attempts = control.placement_attempts, "Final placement attempt submitted");
                        }
                        _ => {}
                    }
                }
                Err(error) => {
                    control.pending_placement = None;
                    tracing::warn!(window_handle = %handle, placement_target = control.placement_target.map(tracing::field::display), %error, "Geometry submission failed");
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
        tracing::debug!(
            logical_selection = self
                .logical
                .as_ref()
                .and_then(|state| state.selected_window)
                .map(tracing::field::display),
            native_focus = self.native_focus.map(tracing::field::display),
            "Focus report suppression expired"
        );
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
        tracing::debug!(
            window_count = self.controls.len(),
            "Constraint learning paused after monitor change"
        );
        for control in self.controls.values_mut() {
            control.pending_evaluation = None;
        }
        let primary = select_primary(&monitors);
        let reported = monitors.iter().map(Into::into).collect();
        self.core_handle.apply_monitors(reported, primary);
        self.log_state();
    }

    fn log_state(&self) {
        for (handle, control) in &self.controls {
            tracing::debug!(
                window_handle = %handle,
                placement_target = control.placement_target.map(tracing::field::display),
                accepted_placement = control.accepted_placement.map(tracing::field::display),
                hide_by_minimizing = control.hide_by_minimizing,
                "Compositor window state"
            );
        }
    }

    fn finish_learning_pause(&mut self) {
        tracing::debug!("Constraint learning resumed");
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
                expired.push((handle, pid));
            }
        }
        expired
    }

    fn request_capture_recovery(&self) {
        self.presentation.request_capture_recovery();
    }

    fn publish_border_sample(
        &self,
        border_sample: Option<crate::platform::macos::window_server::OrderedWindowSample>,
    ) {
        self.presentation.update_border_sample(border_sample);
    }

    fn send_changes_to_core(&self, changes: Vec<WindowChange>) {
        for change in changes {
            match change {
                WindowChange::Added {
                    window,
                    rect,
                    borderless,
                } => {
                    tracing::info!(rectangle = %rect, borderless, "Window admitted");
                    self.core_handle.insert_window(
                        window.id,
                        Box::new(window.metadata),
                        rect,
                        borderless,
                    );
                }
                // Core does not track corner radius, so there is nothing to forward.
                WindowChange::CornerRadius { .. } => {}
                WindowChange::Removed(id) => {
                    tracing::info!(window_handle = %id, "Window removed");
                    self.core_handle.window_destroyed(id);
                }
                WindowChange::Minimized(id) => {
                    tracing::info!(
                        window_handle = %id,
                        hide_by_minimizing = self.controls.get(&id).map(|control| control.hide_by_minimizing),
                        "Window minimized"
                    );
                    self.core_handle.window_minimized(id);
                }
                WindowChange::Focus(id) => {
                    self.core_handle.window_focused(id, false);
                }
                WindowChange::Restored(id) => {
                    tracing::info!(window_handle = %id, "Window restored");
                    self.core_handle.window_restored(id);
                }
                WindowChange::EnteredNativeFullscreen {
                    window_id,
                    was_minimized,
                } => {
                    tracing::info!(window_handle = %window_id, was_minimized, "Window entered fullscreen");
                    self.core_handle.set_fullscreen(window_id, was_minimized);
                }
                WindowChange::ExitedNativeFullscreen(id) => {
                    tracing::info!(window_handle = %id, "Window left fullscreen");
                    self.core_handle.unset_fullscreen(id);
                }
                WindowChange::Constraint {
                    window_id,
                    constraint,
                } => {
                    tracing::trace!(window_handle = %window_id, limits = %constraint, "Window size limits reported");
                    self.core_handle
                        .set_window_constraint(window_id, constraint);
                }
                WindowChange::Title { window_id, title } => {
                    self.core_handle.set_window_title(window_id, title);
                }
            }
        }
    }

    fn restore(&self) {
        let logical = match self.logical.as_ref() {
            Some(state) => state,
            None => {
                tracing::debug!("Shutdown restoration skipped without published state");
                return;
            }
        };
        let primary_monitor = logical
            .monitors
            .iter()
            .find(|m| m.handle == logical.focused_monitor);
        for (&handle, control) in &self.controls {
            if !self.window_server.contains_window(handle) {
                tracing::debug!(window_handle = %handle, "Shutdown restoration skipped for window without native record");
                continue;
            }
            let published_window = match logical.windows.get(&handle) {
                Some(window) => window,
                None => {
                    tracing::debug!(window_handle = %handle, "Shutdown restoration skipped for unpublished window");
                    continue;
                }
            };
            if published_window.minimized {
                tracing::debug!(window_handle = %handle, hide_by_minimizing = control.hide_by_minimizing, "Shutdown restoration skipped for logically minimized window");
                continue;
            }

            let needs_unminimize = control.hide_by_minimizing;

            let monitor = control
                .current_monitor
                .and_then(|id| logical.monitors.iter().find(|m| m.handle == id))
                .or(primary_monitor);
            let work_area = match monitor.map(|m| m.system_work_area) {
                Some(area) => area,
                None => {
                    if needs_unminimize {
                        tracing::debug!(window_handle = %handle, "Shutdown unminimize submitted");
                        if let Err(error) = self.window_server.unminimize(handle) {
                            tracing::warn!(window_handle = %handle, %error, "Shutdown unminimize without positioning failed");
                        }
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
                tracing::debug!(window_handle = %handle, target_rectangle = %rectangle, "Shutdown restoration submitted");
                if let Err(error) = self.window_server.restore_frame(handle, rectangle) {
                    tracing::warn!(window_handle = %handle, %error, "Shutdown restoration failed");
                }
            } else {
                tracing::debug!(window_handle = %handle, "Shutdown restoration skipped without usable accepted rectangle");
            }

            if needs_unminimize {
                tracing::debug!(window_handle = %handle, "Shutdown unminimize submitted");
                if let Err(error) = self.window_server.unminimize(handle) {
                    tracing::warn!(window_handle = %handle, %error, "Shutdown unminimize failed");
                }
            }
        }
    }
}

struct WindowControl {
    process_id: i32,
    placement_target: Option<PlacementTarget<Logical>>,
    accepted_placement: Option<PlacementObservation<Logical>>,
    animation: WindowAnimationState<Logical>,
    pending_placement: Option<PendingPlacement>,
    placement_attempts: u8,
    hide_attempts: u8,
    hide_by_minimizing: bool,
    movement_blocks_placement: bool,
    geometry_reports_suppressed_until: Option<Instant>,
    suppression_expiry_read_pending: bool,
    pending_evaluation: Option<PixelRect<Logical>>,
    cross_monitor_pause_until: Option<Instant>,
    corner_radius: FractionalLength<Logical>,
    presentation: NativeRepresentation,
    visible_rectangle: Option<PixelRect<Logical>>,
    current_monitor: Option<MonitorHandle>,
    native_minimized: bool,
    native_fullscreen: bool,
}

impl WindowControl {
    fn geometry_suppressed(&self, now: Instant) -> bool {
        self.geometry_reports_suppressed_until
            .is_some_and(|deadline| now < deadline)
    }

    fn enter_native_fullscreen(&mut self) -> bool {
        let was_minimized = self.native_minimized;
        self.native_fullscreen = true;
        was_minimized
    }

    fn exit_native_fullscreen(&mut self) {
        self.native_fullscreen = false;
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
            animation: WindowAnimationState::default(),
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
        }
    }

    fn set_placement_target(&mut self, target: Option<PlacementTarget<Logical>>) {
        let previous = self.placement_target;
        if target.is_none() {
            self.animation.animation = None;
            self.animation.pending_visibility = None;
            self.animation.requested = false;
        }
        if previous == target {
            return;
        }
        self.animation.requested = matches!(
            self.animation.pending_visibility,
            Some(VisibilityTransition::Workspace | VisibilityTransition::Scrolling { .. })
        ) || (!matches!(
            self.animation.pending_visibility,
            Some(VisibilityTransition::InPlace)
        ) && matches!(
            (previous, target),
            (
                Some(PlacementTarget::Visible { .. }) | Some(PlacementTarget::Uncontrolled { .. }),
                Some(PlacementTarget::Visible { .. })
            )
        ));
        if !self.animation.requested
            && !matches!(
                self.animation.pending_visibility,
                Some(VisibilityTransition::Workspace | VisibilityTransition::Scrolling { .. })
            )
        {
            self.animation.animation = None;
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
        if !self.can_reconcile_placement() {
            return;
        }
        self.pending_placement = match (&self.placement_target, observation) {
            (Some(PlacementTarget::Visible { .. }), PlacementObservation::Hidden { .. })
                if matches!(self.presentation, NativeRepresentation::Mirror { .. }) =>
            {
                None
            }
            (Some(target @ PlacementTarget::Visible { .. }), PlacementObservation::Visible(_))
                if matches!(self.presentation, NativeRepresentation::Mirror { .. }) =>
            {
                placement_correction(
                    target,
                    &PlacementObservation::Hidden {
                        rectangle: observation.rectangle(),
                    },
                    self.placement_attempts,
                    self.hide_attempts,
                    logically_selected,
                )
            }
            (Some(target), observation) => placement_correction(
                target,
                &observation,
                self.placement_attempts,
                self.hide_attempts,
                logically_selected,
            ),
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
                let used_minimization = next_hide_uses_minimization(self.hide_attempts);
                self.hide_attempts = self.hide_attempts.saturating_add(1);
                if used_minimization && !self.hide_by_minimizing {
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

fn infer_limits(
    actual: PixelRect<Logical>,
    target: PixelRect<Logical>,
) -> LimitObservation<Logical> {
    let mut observation = LimitObservation::default();
    if actual.width() > target.width() {
        observation.min_width =
            LimitUpdate::Set(FractionalLength::new(actual.width().value() as f64));
    } else if actual.width() < target.width() {
        observation.max_width =
            LimitUpdate::Set(FractionalLength::new(actual.width().value() as f64));
    }
    if actual.height() > target.height() {
        observation.min_height =
            LimitUpdate::Set(FractionalLength::new(actual.height().value() as f64));
    } else if actual.height() < target.height() {
        observation.max_height =
            LimitUpdate::Set(FractionalLength::new(actual.height().value() as f64));
    }
    observation
}

enum ObservationInput {
    AcceptedVisible {
        rectangle: PixelRect<Logical>,
        constraint: Option<LimitObservation<Logical>>,
    },
    Restoration(PixelRect<Logical>),
    Minimization,
}

// macOS does not allow a window to sit fully offscreen. See https://nikitabobko.github.io/AeroSpace/guide#emulation-of-virtual-workspaces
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

const SUPPRESSION_DURATION: Duration = Duration::from_millis(200);

fn receive_display_prefix<T>(receiver: &mut UnboundedReceiver<T>) -> impl Iterator<Item = T> + '_ {
    (0..receiver.len()).map_while(move |_| receiver.try_recv().ok())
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
    if managed.minimized || managed.display_mode != DisplayMode::Fullscreen {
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
