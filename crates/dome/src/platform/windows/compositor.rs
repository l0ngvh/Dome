use futures::{FutureExt, StreamExt};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;
use tracing::Instrument;

use dome_core::{
    CompositorCommand, DisplayMode, DomeUpdate, FractionalLength, Length, LimitObservation,
    LimitUpdate, Logical, MonitorHandle, MonitorLayout, Physical, PixelRect, PublishedState,
    SizeLimits, WindowHandle, WorkspaceEntry, WorkspaceId,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::platform::animation::{
    DecorationAnimations, PresentationAnimation, RectangleAnimation, RectanglePairAnimation,
    RectangleProgress, TransitionDirection, VisibilityTransition, bounded_transition_endpoint,
    classify_visibility_transition, scrolling_direction,
};
use crate::platform::placement::{
    MAX_HIDE_ATTEMPTS, MAX_PLACEMENT_ATTEMPTS, NativeMinimization, ObservationContext,
    ObservationDecision, PendingPlacement, PlacementObservation, PlacementTarget,
    classify_native_placement, interpret_observation, next_hide_uses_minimization,
};
use crate::platform::scene::{ProxyGeometry, TabBandGeometry};
use crate::platform::startup::stop_requested;
use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::overlays::scene::{
    NativeAppearance, NativeAppearanceUpdate, NativeRepresentation,
};
use crate::platform::windows::win32::{DesktopShellHandle, DisplayEvent};
use crate::platform::windows::window_server::{
    NativeWindowServer, ShowCmd, WindowNotification, WindowObservation, WindowOrder,
};
use native_window_record::{NativeWindowRecord, WindowMovement};

mod native_window_record;
#[cfg(test)]
mod tests;

pub(in crate::platform::windows) struct Compositor {
    window_server: Rc<NativeWindowServer>,
    records: HashMap<WindowHandle, NativeWindowRecord>,
    logical: Option<PublishedState<Physical>>,
    native_focus: Option<WindowHandle>,
    focus_reports_suppressed_until: Option<Instant>,
    shutdown_completed: bool,
    notifications: UnboundedReceiver<tracing::instrument::Instrumented<WindowNotification>>,
    updates: futures::stream::BoxStream<'static, DomeUpdate<Physical>>,
    display_events: UnboundedReceiver<tracing::instrument::Instrumented<DisplayEvent>>,
    monitor_result_sender:
        UnboundedSender<Option<(Vec<dome_core::ReportedMonitor<Physical>>, MonitorHandle)>>,
    monitor_results:
        UnboundedReceiver<Option<(Vec<dome_core::ReportedMonitor<Physical>>, MonitorHandle)>>,
    core_handle: dome_core::CoreHandle<Physical>,
    presentation: DesktopShellHandle,
    last_relayed_proxies: Vec<ProxyGeometry<Physical>>,
    decoration_animations: DecorationAnimations<Physical>,
    last_relayed_tab_bands: Vec<TabBandGeometry<Physical>>,
    shutdown: EventSender<BackgroundCommand>,
    stop: tokio::sync::watch::Receiver<bool>,
}

impl Compositor {
    pub(in crate::platform::windows) fn new(
        (window_server, notifications): (
            Rc<NativeWindowServer>,
            UnboundedReceiver<tracing::instrument::Instrumented<WindowNotification>>,
        ),
        updates: futures::stream::BoxStream<'static, DomeUpdate<Physical>>,
        display_events: UnboundedReceiver<tracing::instrument::Instrumented<DisplayEvent>>,
        core_handle: dome_core::CoreHandle<Physical>,
        presentation: DesktopShellHandle,
        shutdown: EventSender<BackgroundCommand>,
        stop: tokio::sync::watch::Receiver<bool>,
    ) -> Self {
        let (monitor_result_sender, monitor_results) = tokio::sync::mpsc::unbounded_channel();
        Self {
            window_server,
            records: HashMap::new(),
            logical: None,
            native_focus: None,
            focus_reports_suppressed_until: None,
            shutdown_completed: false,
            notifications,
            updates,
            display_events,
            monitor_result_sender,
            monitor_results,
            core_handle,
            presentation,
            last_relayed_proxies: Vec::new(),
            decoration_animations: DecorationAnimations::default(),
            last_relayed_tab_bands: Vec::new(),
            shutdown,
            stop,
        }
    }

    pub(in crate::platform::windows) async fn run(
        mut self,
        ready: std::sync::mpsc::Sender<()>,
    ) -> anyhow::Result<()> {
        let window_server = self.window_server.clone();
        let shutdown = self.shutdown.clone();
        self.run_with_sources(window_server.install_sources(shutdown), ready)
            .await
    }

    async fn run_with_sources<Sources>(
        &mut self,
        install_sources: impl std::future::Future<Output = anyhow::Result<Sources>>,
        ready: std::sync::mpsc::Sender<()>,
    ) -> anyhow::Result<()> {
        tracing::info!("Windows compositor starting");
        let mut stop = self.stop.clone();
        let mut native_sources = None;
        let result = tokio::select! {
            biased;
            () = stop_requested(&mut stop) => Ok(()),
            result = async {
                native_sources = Some(install_sources.await?);
                ready.send(())?;
                self.run_loop().await;
                Ok(())
            } => result,
        };
        // The installed hooks must stay alive until `shutdown` has submitted
        // restoration.
        self.shutdown();
        drop(native_sources);
        result
    }

    fn notification(&mut self, notification: WindowNotification, now: Instant) {
        let span = match &notification {
            WindowNotification::ImmediateMovementObserved(observation) => {
                tracing::debug_span!("immediate_movement_observed", window_handle = %observation.id)
            }
            WindowNotification::WindowObserved { window, .. } => {
                tracing::debug_span!("window_observed", window_handle = %window.id, process_id = window.pid)
            }
            WindowNotification::WindowRemoved(window) => {
                tracing::debug_span!("window_removed", window_handle = %window)
            }
            WindowNotification::WindowMinimized { window_id, .. } => {
                tracing::debug_span!("window_minimized", window_handle = %window_id)
            }
            WindowNotification::FocusChanged(window) => {
                tracing::debug_span!("focus_changed", window_handle = %window)
            }
            WindowNotification::MovementStarted { window_id, .. } => {
                tracing::debug_span!("movement_started", window_handle = %window_id)
            }
            WindowNotification::DragEnded { window_id } => {
                tracing::debug_span!("drag_ended", window_handle = %window_id)
            }
            WindowNotification::MovementStopped { window_id } => {
                tracing::debug_span!("movement_stopped", window_handle = %window_id)
            }
            WindowNotification::PlacementChanged { window_id, .. } => {
                tracing::debug_span!("placement_changed", window_handle = %window_id)
            }
            WindowNotification::TitleChanged { window_id, .. } => {
                tracing::debug_span!("title_changed", window_handle = %window_id)
            }
            WindowNotification::ConstraintsChanged { window_id, .. } => {
                tracing::debug_span!("constraints_changed", window_handle = %window_id)
            }
        };
        let _span = span.entered();
        let logical_monitors = self.logical.as_ref().map(|l| l.monitors.as_slice());
        let observed_work_area =
            observed_work_area_for_notification(&notification, logical_monitors);
        let changes = self.reconcile(notification, observed_work_area, now);
        let core_changes = self.prepare_changes_for_core(changes);
        self.send_changes_to_core(core_changes);
    }

    fn receive_update(&mut self, update: DomeUpdate<Physical>, now: Instant) {
        let previous_destination = self
            .logical
            .as_ref()
            .map(|s| (s.selected_window, s.focused_workspace, s.focused_monitor));
        let previous = self.logical.replace(update.state.clone());
        self.derive_placement_targets(&update.state, previous.as_ref());
        self.decoration_animations.retain_published(&update.state);
        if previous.is_none() {
            self.log_state();
        }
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
        if let Err(error) = self.presentation.update_scene(
            crate::platform::scene::DesktopShellSceneUpdate::LogicalPublication(update.state),
        ) {
            tracing::debug!(%error, "Scene update rejected");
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
            match self.presentation.focus_sink() {
                Ok(()) => {
                    self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
                    tracing::debug!("Focus sink requested, focus reports suppressed");
                }
                Err(error) => {
                    tracing::warn!(%error, "Focus sink request rejected");
                }
            }
            return;
        };
        if !self.records.contains_key(&selected) {
            tracing::debug!("Selection activation skipped for window without native record");
            return;
        }
        if self
            .logical
            .as_ref()
            .and_then(|s| s.windows.get(&selected))
            .is_some_and(|w| w.minimized)
        {
            tracing::debug!("Selection activation skipped for logically minimized window");
            return;
        }
        match self.window_server.activate(selected) {
            Ok(()) => {
                self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
                tracing::debug!("Activating changed selection");
            }
            Err(error) => {
                tracing::warn!(%error, "Focus activation failed");
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "raw native facts, settlement, read provenance, and reconciliation time are independent inputs"
    )]
    fn accept_observation(
        &mut self,
        window: WindowHandle,
        native_minimized: NativeMinimization,
        visible_geometry: Option<PixelRect<Physical>>,
        constraints: Option<LimitObservation<Physical>>,
        settled: bool,
        read_started_at: Instant,
        now: Instant,
    ) -> Option<ObservationInput> {
        let fullscreen = self
            .logical
            .as_ref()
            .and_then(|state| fullscreen_intent(state, window));
        let constraints_changed = fullscreen.as_ref().is_some_and(|intent| {
            constraints.is_some_and(|observed| limits_changed(intent.limits, observed))
        });
        let record = self.records.get_mut(&window)?;

        let logically_minimized = self
            .logical
            .as_ref()
            .and_then(|s| s.windows.get(&window))
            .is_some_and(|w| w.minimized);
        let logically_selected =
            self.logical.as_ref().and_then(|s| s.selected_window) == Some(window);

        let previous_pending = record.pending_placement;
        let previous_accepted = record.accepted_placement;

        let retained_rectangle = record.accepted_placement.map_or_else(
            || {
                record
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
            retained_rectangle,
        )?;

        let visible_geometry = match classified {
            PlacementObservation::Visible(rect) => Some(rect),
            PlacementObservation::Hidden { .. }
                if !logically_minimized
                    && native_minimized == NativeMinimization::NonMinimized
                    && matches!(
                        record.placement_target,
                        Some(PlacementTarget::Visible { .. })
                    )
                    && matches!(record.presentation, NativeRepresentation::Thumbnail { .. }) =>
            {
                record.placement_target.map(|target| target.rectangle())
            }
            PlacementObservation::Hidden { .. } => None,
        };

        let reported_frame_changed = match visible_geometry {
            Some(rect) if rect != record.reported_frame => {
                record.reported_frame = rect;
                true
            }
            _ => false,
        };
        if reported_frame_changed {
            self.send_presentation_for_record(window);
        }
        let record = self.records.get_mut(&window)?;
        if !record.observation_eligible(read_started_at, now) {
            return None;
        }

        let decision = interpret_observation(ObservationContext {
            logically_minimized,
            hide_by_minimizing: record.hide_by_minimizing,
            target: record.placement_target.as_ref(),
            accepted: record.accepted_placement.as_ref(),
            native_minimization: native_minimized,
            observation: match visible_geometry {
                Some(rectangle) => PlacementObservation::Visible(rectangle),
                None => classified,
            },
        });

        let input = match decision {
            ObservationDecision::ReportRestoration(rect) => {
                record.movement = WindowMovement::default();
                self.recompute_presentation();
                Some(ObservationInput::Restoration(rect))
            }
            ObservationDecision::ReportMinimization => Some(ObservationInput::Minimization),
            ObservationDecision::AcceptHidden {
                rectangle: retained_rect,
            } => {
                record.accepted_placement = Some(PlacementObservation::Hidden {
                    rectangle: retained_rect,
                });
                record.animation.last_submitted_visible = None;
                record.animation.last_submission_hidden = true;
                if !record.movement.blocks_placement() {
                    record.evaluate_correction(
                        PlacementObservation::Hidden {
                            rectangle: retained_rect,
                        },
                        logically_selected,
                    );
                }
                self.recompute_presentation();
                None
            }
            ObservationDecision::CorrectReappearance(rect) => {
                if reported_frame_changed {
                    tracing::debug!(observed = %rect, hide_attempts = record.hide_attempts, "Reappearance withheld from Core");
                }
                if !record.movement.blocks_placement() {
                    record.evaluate_correction(
                        PlacementObservation::Visible(rect),
                        logically_selected,
                    );
                }
                None
            }
            ObservationDecision::AcceptVisible(rect) => {
                if matches!(
                    record.placement_target,
                    Some(PlacementTarget::Visible {
                        mode: DisplayMode::Float,
                        ..
                    })
                ) {
                    record.placement_target = Some(PlacementTarget::Visible {
                        rectangle: rect,
                        mode: DisplayMode::Float,
                    });
                }
                record.accepted_placement = Some(PlacementObservation::Visible(rect));
                record.animation.last_submitted_visible = None;
                record.animation.last_submission_hidden = false;
                let reconcile_fullscreen = settled && !constraints_changed;
                if fullscreen.is_none() || reconcile_fullscreen {
                    if let (
                        Some(PlacementTarget::Visible {
                            rectangle: target,
                            mode: DisplayMode::Fullscreen,
                        }),
                        Some(FullscreenIntent {
                            allocation: work_area,
                            rectangle: published_rectangle,
                            ..
                        }),
                    ) = (record.placement_target, fullscreen)
                    {
                        // After the first centering, the target no longer equals Core's rectangle,
                        // so a later, smaller accepted size does not move the window again.
                        if target == published_rectangle
                            && record.placement_attempts > 0
                            && !record.movement.blocks_placement()
                            && record.pending_placement != Some(PendingPlacement::Destination)
                            && (rect.width() < target.width() || rect.height() < target.height())
                        {
                            let centered =
                                centered_position_physical(work_area, rect.width(), rect.height());
                            record.placement_target = Some(PlacementTarget::Visible {
                                rectangle: centered,
                                mode: DisplayMode::Fullscreen,
                            });
                            tracing::debug!(requested = %target, accepted = %rect, target = %centered, "Centering accepted fullscreen geometry locally");
                        }
                    }
                    if !record.movement.blocks_placement() {
                        record.evaluate_correction(
                            PlacementObservation::Visible(rect),
                            logically_selected,
                        );
                    }
                } else if record.pending_placement == Some(PendingPlacement::Correction) {
                    record.pending_placement = None;
                }
                self.recompute_presentation();
                Some(ObservationInput::AcceptedVisible(rect))
            }
            ObservationDecision::Ignore => None,
        };
        if let Some(record) = self.records.get(&window) {
            if previous_accepted != record.accepted_placement
                && let Some(accepted) = record.accepted_placement
            {
                tracing::trace!(%accepted, "Accepted placement changed");
            }
            if previous_pending != record.pending_placement {
                tracing::debug!(
                    previous_pending = previous_pending.map(tracing::field::display),
                    pending = record.pending_placement.map(tracing::field::display),
                    target = record.placement_target.map(tracing::field::display),
                    accepted = record.accepted_placement.map(tracing::field::display),
                    hide_attempts = record.hide_attempts,
                    placement_attempts = record.placement_attempts,
                    "Pending placement changed"
                );
            }
        }
        input
    }

    fn try_install_record(
        &mut self,
        id: WindowHandle,
        rect: PixelRect<Physical>,
        corner_radius: FractionalLength<Logical>,
        dpi_awareness: isize,
        invisible_border: (i32, i32, i32, i32),
    ) {
        use std::collections::hash_map::Entry;
        if let Entry::Vacant(entry) = self.records.entry(id) {
            entry.insert(NativeWindowRecord::new(
                rect,
                corner_radius,
                dpi_awareness,
                invisible_border,
            ));
            let _ = self
                .presentation
                .update_native_appearance(NativeAppearanceUpdate::Registered {
                    window: id,
                    appearance: NativeAppearance {
                        actual_frame: rect,
                        corner_radius,
                        native_focused: false,
                        representation: NativeRepresentation::RealWindow,
                    },
                })
                .inspect_err(|error| {
                    tracing::warn!(%error, "Native appearance registration rejected");
                });
        }
    }

    fn remove_record(&mut self, id: WindowHandle) {
        if self.records.remove(&id).is_some() {
            let _ = self
                .presentation
                .update_native_appearance(NativeAppearanceUpdate::Retired(id))
                .inspect_err(|error| {
                    tracing::warn!(%error, "Native appearance retirement rejected");
                });
        }
    }

    fn update_native_focus(&mut self, window: Option<WindowHandle>) {
        let window = window.filter(|window| self.records.contains_key(window));
        let previous = self.native_focus;
        if previous == window {
            return;
        }
        tracing::debug!(
            native_focus = window.map(tracing::field::display),
            previous_native_focus = previous.map(tracing::field::display),
            "Observed native focus changed"
        );
        self.native_focus = window;
        self.recompute_presentation();
        if let Some(previous) = previous {
            self.send_presentation_for_record(previous);
        }
        if let Some(window) = window {
            self.send_presentation_for_record(window);
        }
    }

    fn reconcile(
        &mut self,
        notification: WindowNotification,
        observed_work_area: Option<PixelRect<Physical>>,
        now: Instant,
    ) -> Vec<WindowChange> {
        use crate::platform::windows::window_server::PlacementObservation as ObsPlacement;
        let mut changes = Vec::new();
        let change = match notification {
            WindowNotification::ImmediateMovementObserved(observation) => {
                let id = observation.id;
                if !self.is_logically_managed(id) || !self.window_server.eligible(id) {
                    return changes;
                }
                let native_minimized = match observation.minimized {
                    Some(true) => NativeMinimization::Minimized,
                    Some(false) => NativeMinimization::NonMinimized,
                    None => NativeMinimization::Unknown,
                };
                let input = self.accept_observation(
                    id,
                    native_minimized,
                    observation.rect,
                    None,
                    false,
                    observation.read_started_at,
                    now,
                );
                match input {
                    Some(ObservationInput::Minimization) => {
                        changes.push(WindowChange::Minimized(id));
                    }
                    Some(ObservationInput::Restoration(_rect)) => {
                        changes.push(WindowChange::Movement {
                            window_id: id,
                            unminimized: true,
                            borderless: None,
                            constraints: None,
                        });
                    }
                    Some(ObservationInput::AcceptedVisible(_rect)) => {
                        let borderless = observation.rect.and_then(|rectangle| {
                            self.observed_borderless(id, rectangle, observed_work_area)
                        });
                        changes.push(WindowChange::Movement {
                            window_id: id,
                            unminimized: false,
                            borderless,
                            constraints: None,
                        });
                    }
                    None => {}
                }
                return changes;
            }
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor: _,
                dpi_awareness,
                invisible_border,
                dragged_at,
                read_started_at,
            } => {
                self.try_install_record(
                    window.id,
                    rect,
                    window.corner_radius,
                    dpi_awareness,
                    invisible_border,
                );
                if let Some(record) = self.records.get_mut(&window.id) {
                    record.dpi_awareness = dpi_awareness;
                    record.invisible_border = invisible_border;
                }
                if self.is_logically_managed(window.id) {
                    changes.push(WindowChange::CornerRadius {
                        window_id: window.id,
                        corner_radius: window.corner_radius,
                    });
                }
                if self.is_logically_managed(window.id) {
                    // Drag-end observations carry constraints; repeat-discovery does not.
                    if dragged_at.is_some() {
                        self.update_native_corner_radius(window.id, window.corner_radius);
                        changes.push(WindowChange::Constraints {
                            window_id: window.id,
                            constraints: window.constraints,
                        });
                    }
                    let native_minimized = if window.state.minimized {
                        NativeMinimization::Minimized
                    } else {
                        NativeMinimization::NonMinimized
                    };
                    let visible_geometry = if window.state.minimized {
                        None
                    } else {
                        Some(rect)
                    };
                    let settled = dragged_at.is_some();
                    let input = self.accept_observation(
                        window.id,
                        native_minimized,
                        visible_geometry,
                        if dragged_at.is_some() {
                            Some(window.constraints)
                        } else {
                            None
                        },
                        settled,
                        read_started_at,
                        now,
                    );
                    match input {
                        Some(ObservationInput::AcceptedVisible(rect)) => {
                            let borderless =
                                self.observed_borderless(window.id, rect, observed_work_area);
                            changes.push(WindowChange::Movement {
                                window_id: window.id,
                                unminimized: false,
                                borderless,
                                constraints: None,
                            });
                        }
                        Some(ObservationInput::Minimization) => {
                            changes.push(WindowChange::Minimized(window.id));
                        }
                        Some(ObservationInput::Restoration(_rect)) => {
                            changes.push(WindowChange::Movement {
                                window_id: window.id,
                                unminimized: true,
                                borderless: None,
                                constraints: None,
                            });
                        }
                        None => {}
                    }
                    return changes;
                }
                let borderless = is_borderless_fullscreen_at(rect, observed_work_area);
                Some(WindowChange::Added {
                    window,
                    rect,
                    borderless,
                })
            }
            WindowNotification::WindowRemoved(id) => {
                self.window_server.forget_window(id);
                if !self.records.contains_key(&id) {
                    return changes;
                }
                self.window_server.remove_tab(id);
                self.remove_record(id);
                Some(WindowChange::Removed(id))
            }
            WindowNotification::WindowMinimized {
                window_id: id,
                observed_at,
            } => {
                if self.is_logically_managed(id)
                    && let Some(record) = self.records.get(&id)
                    && record.observation_eligible(observed_at, now)
                {
                    self.window_server.observe_placement(id, now);
                }
                None
            }
            WindowNotification::FocusChanged(id) => {
                tracing::trace!(window_handle = %id, "Native focus observation received");
                let unchanged = self.native_focus == Some(id);
                self.update_native_focus(Some(id));
                if !self.is_logically_managed(id) || self.is_focus_suppressed(now) {
                    return Vec::new();
                }
                tracing::debug!(
                    unchanged,
                    logical_selection = self
                        .logical
                        .as_ref()
                        .and_then(|state| state.selected_window)
                        .map(tracing::field::display),
                    "Focus reported to Core"
                );
                Some(WindowChange::Focus {
                    window_id: id,
                    was_minimized: false,
                })
            }
            WindowNotification::MovementStarted {
                window_id,
                dragging,
            } => {
                if let Some(record) = self.records.get_mut(&window_id) {
                    let previously_blocked = record.movement.blocks_placement();
                    if !record.geometry_suppressed(now) {
                        if dragging {
                            record.movement.drag_blocks_placement = true;
                        } else {
                            record.movement.quiet_blocks_placement = true;
                        }
                    }
                    if record.movement.blocks_placement()
                        && record.pending_placement == Some(PendingPlacement::Correction)
                    {
                        record.pending_placement = None;
                    }
                    if !previously_blocked
                        && record.movement.blocks_placement()
                        && let Some(pending) = record.pending_placement
                    {
                        tracing::debug!(dragging, %pending, "Movement blocked pending placement");
                    }
                }
                None
            }
            WindowNotification::DragEnded { window_id } => {
                if let Some(record) = self.records.get_mut(&window_id) {
                    if record.movement.blocks_placement() {
                        tracing::debug!(
                            pending = record.pending_placement.map(tracing::field::display),
                            "Movement stopped"
                        );
                    }
                    record.movement = WindowMovement::default();
                }
                None
            }
            WindowNotification::MovementStopped { window_id } => {
                if let Some(record) = self.records.get_mut(&window_id) {
                    let previously_blocked = record.movement.blocks_placement();
                    record.movement.quiet_blocks_placement = false;
                    if previously_blocked != record.movement.blocks_placement() {
                        tracing::debug!(
                            pending = record.pending_placement.map(tracing::field::display),
                            "Movement stopped"
                        );
                    }
                }
                None
            }
            WindowNotification::PlacementChanged {
                window_id,
                read_started_at,
                placement,
                constraints,
            } => {
                if self.is_logically_managed(window_id)
                    && let Some(constraints) = constraints
                {
                    changes.push(WindowChange::Constraints {
                        window_id,
                        constraints,
                    });
                }
                match placement {
                    Some(ObsPlacement::Visible {
                        rect,
                        monitor: _,
                        corner_radius,
                    }) => {
                        if self.is_logically_managed(window_id) {
                            changes.push(WindowChange::CornerRadius {
                                window_id,
                                corner_radius,
                            });
                            self.update_native_corner_radius(window_id, corner_radius);
                        }
                        let input = self.accept_observation(
                            window_id,
                            NativeMinimization::NonMinimized,
                            Some(rect),
                            constraints,
                            true,
                            read_started_at,
                            now,
                        );
                        match input {
                            Some(ObservationInput::AcceptedVisible(rect)) => {
                                let borderless =
                                    self.observed_borderless(window_id, rect, observed_work_area);
                                changes.push(WindowChange::Movement {
                                    window_id,
                                    unminimized: false,
                                    borderless,
                                    constraints: None,
                                });
                            }
                            Some(ObservationInput::Restoration(_rect)) => {
                                changes.push(WindowChange::Movement {
                                    window_id,
                                    unminimized: true,
                                    borderless: None,
                                    constraints: None,
                                });
                            }
                            _ => {}
                        }
                    }
                    Some(ObsPlacement::Minimized) if self.is_logically_managed(window_id) => {
                        let input = self.accept_observation(
                            window_id,
                            NativeMinimization::Minimized,
                            None,
                            constraints,
                            true,
                            read_started_at,
                            now,
                        );
                        match input {
                            Some(ObservationInput::Minimization) => {
                                changes.push(WindowChange::Minimized(window_id));
                            }
                            Some(ObservationInput::Restoration(_rect)) => {
                                changes.push(WindowChange::Movement {
                                    window_id,
                                    unminimized: true,
                                    borderless: None,
                                    constraints: None,
                                });
                            }
                            _ => {}
                        }
                    }
                    Some(ObsPlacement::Minimized) | None => {}
                }
                return changes;
            }
            WindowNotification::TitleChanged { window_id, title } => {
                if self.is_logically_managed(window_id)
                    && self.records.contains_key(&window_id)
                    && let Some(title) = title
                {
                    let logically_minimized = self
                        .logical
                        .as_ref()
                        .and_then(|s| s.windows.get(&window_id))
                        .is_some_and(|w| w.minimized);
                    let suppressed = self
                        .records
                        .get(&window_id)
                        .is_some_and(|r| r.geometry_suppressed(now));
                    if !logically_minimized && !suppressed {
                        Some(WindowChange::Title { window_id, title })
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            WindowNotification::ConstraintsChanged {
                window_id,
                constraints,
            } => {
                let logically_managed = self.is_logically_managed(window_id);
                logically_managed.then_some(WindowChange::Constraints {
                    window_id,
                    constraints,
                })
            }
        };
        changes.extend(change);
        for change in &changes {
            if let WindowChange::CornerRadius {
                window_id,
                corner_radius,
            } = change
            {
                self.update_native_corner_radius(*window_id, *corner_radius);
            }
        }
        changes
    }

    fn shutdown(&mut self) {
        if self.shutdown_completed {
            return;
        }
        self.shutdown_completed = true;
        tracing::info!(
            window_count = self.records.len(),
            "Recovering native windows"
        );

        let logical = match self.logical.as_ref() {
            Some(state) => state,
            None => return,
        };

        let primary_monitor = logical
            .monitors
            .iter()
            .find(|m| m.handle == logical.focused_monitor);

        for (&id, record) in self.records.iter() {
            let published_window = match logical.windows.get(&id) {
                Some(window) => window,
                None => continue,
            };

            if published_window.minimized {
                tracing::debug!(window_handle = %id, "Shutdown recovery skipped for logically minimized window");
                continue;
            }

            if !self.window_server.contains_window(id) {
                continue;
            }

            let unminimize = record.hide_by_minimizing && !published_window.minimized;

            let monitor = record
                .current_monitor
                .and_then(|h| logical.monitors.iter().find(|m| m.handle == h))
                .or(primary_monitor);

            let accepted = record.accepted_placement.map(|p| p.rectangle());
            let has_usable_dimensions = accepted
                .map(|r| r.width().value() > 0 && r.height().value() > 0)
                .unwrap_or(false);

            let rectangle = match (accepted, monitor) {
                (Some(rect), Some(monitor)) if has_usable_dimensions => {
                    Some(centered_position_physical(
                        monitor.system_work_area,
                        rect.width(),
                        rect.height(),
                    ))
                }
                _ => None,
            };

            tracing::debug!(
                window_handle = %id,
                accepted = accepted.map(tracing::field::display),
                target = record.placement_target.map(tracing::field::display),
                monitor_handle = record.current_monitor.map(tracing::field::display),
                recovery_monitor_handle = monitor.map(|monitor| tracing::field::display(monitor.handle)),
                rectangle = rectangle.map(tracing::field::display),
                unminimize,
                "Shutdown recovery placement selected"
            );
            if let Some(rectangle) = rectangle {
                self.window_server
                    .set_position(id, WindowOrder::Unchanged, rectangle);
            }
            if unminimize {
                let _ = self.window_server.show_cmd(id, ShowCmd::Restore);
            }
        }
    }

    async fn run_loop(&mut self) {
        let mut clock = tokio::time::interval(Duration::from_nanos(1_000_000_000 / 120));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut stop = self.stop.clone();
        loop {
            tokio::select! {
                biased;
                () = stop_requested(&mut stop) => break,
                _ = clock.tick() => self.clock(Instant::now()),
                Some(notification) = self.notifications.recv() => {
                    let span = notification.span().clone();
                    span.in_scope(|| self.notification(notification.into_inner(), Instant::now()));
                }
                Some(event) = self.display_events.recv() => {
                    let span = event.span().clone();
                    span.in_scope(|| self.start_monitor_read());
                }
                Some(result) = self.monitor_results.recv() => self.finish_monitor_read(result),
            }
        }
    }

    fn clock(&mut self, now: Instant) {
        let updates: Vec<_> =
            std::iter::from_fn(|| self.updates.next().now_or_never().flatten()).collect();
        for update in updates {
            self.receive_update(update, now);
        }
        let expired = self.consume_expired_suppressions(now);
        for window_id in expired {
            self.window_server.observe_placement(window_id, now);
        }
        self.check_focus_expiry(now);
        self.advance_animations(now);
        let proxies = self.calculate_proxy_animations(now);
        let tab_bands = self
            .decoration_animations
            .calculate(self.logical.as_ref(), now);
        self.relay_calculated_geometry(proxies, tab_bands);
        self.submit_eligible_geometry(now);
    }

    fn derive_placement_targets(
        &mut self,
        state: &PublishedState<Physical>,
        previous: Option<&PublishedState<Physical>>,
    ) {
        let handles: Vec<WindowHandle> = self.records.keys().copied().collect();
        for handle in handles {
            let fullscreen = fullscreen_intent(state, handle);
            let previous_fullscreen = previous.and_then(|state| fullscreen_intent(state, handle));
            let restart_fullscreen = fullscreen.is_some() && fullscreen != previous_fullscreen;
            let published = state.windows.get(&handle);
            let target = match published {
                None => None,
                Some(window) if window.minimized => None,
                Some(window) => {
                    let workspace = match window.workspace {
                        Some(ws) => ws,
                        None => {
                            if let Some(record) = self.records.get_mut(&handle) {
                                if record.placement_target.is_some() {
                                    tracing::debug!(window_handle = %handle, previous = record.placement_target.map(tracing::field::display), "Clearing placement target");
                                }
                                record.set_placement_target(None);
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
                    let record = match self.records.get_mut(&handle) {
                        Some(r) => r,
                        None => continue,
                    };
                    let mut crossed_monitors = false;
                    let previous_monitor = record.current_monitor;
                    if let Some(new_mon) = new_monitor {
                        let crosses = if let Some(prev) = previous_monitor {
                            prev != new_mon
                        } else {
                            let displayed = record.accepted_placement.map_or_else(
                                || {
                                    record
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
                                    let dx = displayed.x().offset().value() as f64;
                                    let dy = displayed.y().offset().value() as f64;
                                    dx >= b.x.value()
                                        && dy >= b.y.value()
                                        && dx < b.x.value() + b.width.value()
                                        && dy < b.y.value() + b.height.value()
                                })
                                .is_some_and(|m| m.handle != new_mon)
                        };
                        if crosses {
                            crossed_monitors = true;
                        }
                    }
                    if record.current_monitor != new_monitor {
                        tracing::debug!(window_handle = %handle, previous_monitor_handle = previous_monitor.map(tracing::field::display), monitor_handle = new_monitor.map(tracing::field::display), crossed_monitors, "Placement monitor changed");
                    }
                    record.current_monitor = new_monitor;
                    if !active {
                        Some(PlacementTarget::Hidden {
                            rectangle: record.placement_target.map_or_else(
                                || {
                                    record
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
                                .find(|(h, _)| h == &handle)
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
                                if visible_rectangle.is_empty() {
                                    Some(PlacementTarget::Hidden {
                                        rectangle: record.placement_target.map_or_else(
                                            || {
                                                record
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
                                if !restart_fullscreen
                                    && matches!(
                                        record.placement_target,
                                        Some(PlacementTarget::Visible {
                                            mode: DisplayMode::Fullscreen,
                                            ..
                                        })
                                    )
                                {
                                    record.placement_target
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
                                        let previous_target = record.placement_target;
                                        record.map_float_to_monitor(src, dst);
                                        tracing::debug!(window_handle = %handle, source_work_area = %src, destination_work_area = %dst, previous_target = previous_target.map(tracing::field::display), target = record.placement_target.map(tracing::field::display), "Floating placement mapped between monitors");
                                    }
                                }
                                Some(PlacementTarget::Visible {
                                    rectangle: record.placement_target.map_or_else(
                                        || {
                                            record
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
                                rectangle: record.placement_target.map_or_else(
                                    || {
                                        record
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
            let visibility = classify_visibility_transition(previous, state, handle);
            if let Some(record) = self.records.get_mut(&handle) {
                let previous_target = record.placement_target;
                let previous_pending = record.pending_placement;
                if let Some(visibility) = visibility {
                    record.animation.pending_visibility = Some(visibility);
                }
                record.set_placement_target(target);
                if let Some(visibility) = visibility {
                    record.animation.requested = matches!(
                        visibility,
                        VisibilityTransition::Workspace | VisibilityTransition::Scrolling { .. }
                    );
                    if !record.animation.requested {
                        record.animation.animation = None;
                    }
                }
                if restart_fullscreen {
                    record.pending_placement = Some(PendingPlacement::Destination);
                    record.placement_attempts = 0;
                }
                if previous_target != target {
                    tracing::debug!(
                        window_handle = %handle,
                        previous_target = previous_target.map(tracing::field::display),
                        target = target.map(tracing::field::display),
                        accepted = record.accepted_placement.map(tracing::field::display),
                        previous_pending = previous_pending.map(tracing::field::display),
                        pending = record.pending_placement.map(tracing::field::display),
                        hide_attempts = record.hide_attempts,
                        placement_attempts = record.placement_attempts,
                        hide_by_minimizing = record.hide_by_minimizing,
                        "Placement target changed"
                    );
                }
            }
        }
        self.recompute_presentation();
    }

    fn recompute_presentation(&mut self) {
        let Some(state) = self.logical.as_ref() else {
            return;
        };
        let mut changed = Vec::new();
        for (&handle, record) in self.records.iter_mut() {
            let presentation = match record.placement_target {
                None
                | Some(PlacementTarget::Hidden { .. })
                | Some(PlacementTarget::Uncontrolled { .. }) => NativeRepresentation::Hidden,
                Some(PlacementTarget::Visible { rectangle, mode }) => {
                    let native_focused = self.native_focus == Some(handle);
                    let visible = state
                        .monitors
                        .iter()
                        .flat_map(|monitor| match &monitor.layout {
                            MonitorLayout::Tiled { windows, .. } => windows.as_slice(),
                            MonitorLayout::Fullscreen { .. } => &[],
                        })
                        .find_map(|(id, layout)| {
                            if *id != handle {
                                return None;
                            }
                            match layout {
                                WorkspaceEntry::Tiling {
                                    visible_rectangle, ..
                                } => Some(*visible_rectangle),
                                WorkspaceEntry::Float { .. } => None,
                            }
                        });
                    if mode == DisplayMode::Tiling && !native_focused {
                        match visible.filter(|visible| *visible != rectangle && !visible.is_empty())
                        {
                            Some(visible) => NativeRepresentation::Thumbnail {
                                rectangle: visible,
                                source: PixelRect::from_pixels(
                                    (visible.x() - rectangle.x()).coordinate(),
                                    (visible.y() - rectangle.y()).coordinate(),
                                    visible.width(),
                                    visible.height(),
                                ),
                                source_size: rectangle.size(),
                            },
                            None => NativeRepresentation::RealWindow,
                        }
                    } else {
                        NativeRepresentation::RealWindow
                    }
                }
            };
            if presentation != record.presentation {
                tracing::debug!(window_handle = %handle, previous = %record.presentation, %presentation, target = record.placement_target.map(tracing::field::display), "Native representation changed");
                record.presentation = presentation;
                if record.placement_target.is_some() {
                    record.pending_placement = Some(PendingPlacement::Destination);
                }
                changed.push(handle);
            }
        }
        for handle in changed {
            self.send_presentation_for_record(handle);
        }
    }

    fn submit_discrete_command(&mut self, command: CompositorCommand) {
        let handle = match command {
            CompositorCommand::Close(handle)
            | CompositorCommand::Minimize(handle)
            | CompositorCommand::Restore(handle) => handle,
        };
        if !self.records.contains_key(&handle) {
            tracing::debug!(%command, "Core command skipped for window without native record");
            return;
        }
        tracing::debug!(%command, "Core command submitted");
        match command {
            CompositorCommand::Close(handle) => {
                if let Err(error) = self.window_server.close(handle) {
                    tracing::warn!(%command, %error, "Core command failed");
                }
            }
            CompositorCommand::Minimize(handle) => {
                let _ = self.window_server.show_cmd(handle, ShowCmd::Minimize);
            }
            CompositorCommand::Restore(handle) => {
                let _ = self.window_server.show_cmd(handle, ShowCmd::Restore);
            }
        }
    }

    fn advance_animations(&mut self, now: Instant) {
        let animation_enabled = self
            .logical
            .as_ref()
            .is_some_and(|state| state.animation_enabled);
        let logical_monitors = self.logical.as_ref().map(|state| state.monitors.as_slice());
        let handles: Vec<_> = self.records.keys().copied().collect();
        for handle in handles {
            let monitor = self
                .records
                .get(&handle)
                .and_then(|record| record.current_monitor)
                .and_then(|monitor| {
                    self.logical
                        .as_ref()?
                        .monitors
                        .iter()
                        .find(|published| published.handle == monitor)
                        .map(|published| PixelRect::from_dimension(published.bounds))
                });
            let Some(record) = self.records.get_mut(&handle) else {
                continue;
            };
            if matches!(record.presentation, NativeRepresentation::Thumbnail { .. }) {
                continue;
            }
            if !animation_enabled {
                record.animation.animation = None;
                record.animation.pending_visibility = None;
                record.animation.requested = false;
                continue;
            }
            let transition = record.animation.pending_visibility;
            let (rectangle, mode, hiding) = match record.placement_target {
                Some(PlacementTarget::Visible { rectangle, mode }) => (rectangle, mode, false),
                Some(PlacementTarget::Hidden { rectangle })
                    if matches!(
                        transition,
                        Some(
                            VisibilityTransition::Workspace
                                | VisibilityTransition::Scrolling { .. }
                        )
                    ) =>
                {
                    (rectangle, DisplayMode::Tiling, true)
                }
                _ => {
                    record.animation.animation = None;
                    continue;
                }
            };
            if record.pending_placement != Some(PendingPlacement::Destination)
                || record.movement.blocks_placement()
            {
                record.animation.animation = None;
                continue;
            }
            if !(matches!(record.presentation, NativeRepresentation::RealWindow)
                || hiding && matches!(record.presentation, NativeRepresentation::Hidden))
            {
                if !matches!(record.presentation, NativeRepresentation::Thumbnail { .. }) {
                    record.animation.shown_proxy = None;
                }
                if !matches!(
                    record.animation.animation,
                    Some(PresentationAnimation::Proxy(_))
                ) {
                    record.animation.animation = None;
                }
                record.animation.pending_visibility = None;
                record.animation.requested = false;
                continue;
            }
            let Some(monitor) = monitor else {
                record.animation.animation = None;
                continue;
            };
            let endpoint = transition.and_then(|transition| match transition {
                VisibilityTransition::Workspace => Some(bounded_transition_endpoint(
                    rectangle,
                    monitor,
                    TransitionDirection::Workspace {
                        toward_bottom_right: false,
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
                    record.animation.pending_visibility = None;
                    record.animation.requested = false;
                    continue;
                };
                endpoint
            } else {
                rectangle
            };
            if record.animation.requested {
                match record.animation.animation.as_mut() {
                    Some(PresentationAnimation::Real(animation))
                        if animation.target() != animation_target =>
                    {
                        animation.retarget(animation_target, now);
                    }
                    None => {
                        let start = if hiding {
                            record.animation.last_submitted_visible.or_else(|| {
                                record
                                    .accepted_placement
                                    .and_then(|placement| match placement {
                                        PlacementObservation::Visible(frame) => Some(frame),
                                        PlacementObservation::Hidden { .. } => None,
                                    })
                            })
                        } else if transition.is_some()
                            && (record.animation.last_submission_hidden
                                || (record.animation.last_submitted_visible.is_none()
                                    && matches!(
                                        record.accepted_placement,
                                        Some(PlacementObservation::Hidden { .. })
                                    )))
                        {
                            endpoint
                        } else {
                            record.animation.last_submitted_visible.or_else(|| {
                                record
                                    .accepted_placement
                                    .and_then(|placement| match placement {
                                        PlacementObservation::Visible(frame) => Some(frame),
                                        PlacementObservation::Hidden { .. } => None,
                                    })
                            })
                        };
                        if let Some(start) = start.filter(|start| *start != animation_target) {
                            record.animation.animation = Some(PresentationAnimation::Real(
                                RectangleAnimation::start(start, animation_target, now),
                            ));
                        } else {
                            record.animation.pending_visibility = None;
                            record.animation.requested = false;
                        }
                    }
                    _ => {}
                }
            }
            let Some(PresentationAnimation::Real(animation)) = record.animation.animation else {
                continue;
            };
            match animation.frame(now) {
                RectangleProgress::Running(frame) => {
                    let order = if mode == DisplayMode::Float {
                        WindowOrder::Topmost
                    } else {
                        WindowOrder::Unchanged
                    };
                    let landing_dpi = landing_monitor_dpi(frame, logical_monitors);
                    match self.window_server.place_window(
                        handle,
                        order,
                        frame,
                        landing_dpi,
                        record.dpi_awareness,
                        record.invisible_border,
                    ) {
                        Ok(()) => {
                            record.suppress_geometry_reports(now);
                            record.animation.last_submitted_visible = Some(frame);
                            record.animation.last_submission_hidden = false;
                        }
                        Err(error) => {
                            record.animation.animation = None;
                            if hiding {
                                record.animation.pending_visibility = None;
                            }
                            record.animation.requested = false;
                            tracing::warn!(window_handle = %handle, %error, "Animation frame submission failed");
                        }
                    }
                }
                RectangleProgress::Complete(frame) => {
                    if hiding {
                        let order = if mode == DisplayMode::Float {
                            WindowOrder::Topmost
                        } else {
                            WindowOrder::Unchanged
                        };
                        let landing_dpi = landing_monitor_dpi(frame, logical_monitors);
                        match self.window_server.place_window(
                            handle,
                            order,
                            frame,
                            landing_dpi,
                            record.dpi_awareness,
                            record.invisible_border,
                        ) {
                            Ok(()) => {
                                record.suppress_geometry_reports(now);
                                record.animation.last_submitted_visible = Some(frame);
                                record.animation.last_submission_hidden = false;
                            }
                            Err(error) => {
                                tracing::warn!(window_handle = %handle, %error, "Animation endpoint submission failed");
                                record.animation.animation = None;
                                record.animation.requested = false;
                            }
                        }
                    }
                    record.animation.animation = None;
                    record.animation.pending_visibility = None;
                    record.animation.requested = false;
                }
            }
        }
    }

    fn calculate_proxy_animations(&mut self, now: Instant) -> Vec<ProxyGeometry<Physical>> {
        let animation_enabled = self
            .logical
            .as_ref()
            .is_some_and(|state| state.animation_enabled);
        let mut overrides = Vec::new();
        for (&window, record) in &mut self.records {
            let NativeRepresentation::Thumbnail {
                rectangle,
                source,
                source_size,
            } = record.presentation
            else {
                if matches!(
                    record.animation.animation,
                    Some(PresentationAnimation::Proxy(_))
                ) {
                    record.animation.animation = None;
                }
                record.animation.shown_proxy = None;
                continue;
            };
            if matches!(
                record.animation.animation,
                Some(PresentationAnimation::Real(_))
            ) {
                record.animation.animation = None;
            }
            let target = (
                PixelRect::from_pixels(
                    (rectangle.x() - source.x()).coordinate(),
                    (rectangle.y() - source.y()).coordinate(),
                    source_size.width,
                    source_size.height,
                ),
                rectangle,
            );
            let Some(shown) = record.animation.shown_proxy else {
                record.animation.shown_proxy = Some(target);
                continue;
            };

            if !animation_enabled {
                let was_active = matches!(
                    record.animation.animation,
                    Some(PresentationAnimation::Proxy(_))
                ) || shown != target;
                record.animation.animation = None;
                record.animation.shown_proxy = Some(target);
                if was_active {
                    overrides.push(ProxyGeometry {
                        window,
                        full: target.0,
                        visible: target.1,
                    });
                }
                continue;
            }

            match record.animation.animation.as_mut() {
                Some(PresentationAnimation::Proxy(animation)) if animation.target() != target => {
                    animation.retarget(target.0, target.1, now);
                }
                Some(PresentationAnimation::Real(_)) | None if shown != target => {
                    record.animation.animation = Some(PresentationAnimation::Proxy(
                        RectanglePairAnimation::start(shown.0, shown.1, target.0, target.1, now),
                    ));
                }
                _ => {}
            }

            let Some(PresentationAnimation::Proxy(animation)) = record.animation.animation else {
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
            record.animation.shown_proxy = Some((geometry.full, geometry.visible));
            overrides.push(geometry);
            if complete {
                record.animation.animation = None;
            }
        }

        overrides.sort_by_key(|geometry| geometry.window);
        overrides
    }

    fn relay_calculated_geometry(
        &mut self,
        proxies: Vec<ProxyGeometry<Physical>>,
        tab_bands: Vec<TabBandGeometry<Physical>>,
    ) {
        if proxies == self.last_relayed_proxies && tab_bands == self.last_relayed_tab_bands {
            return;
        }
        self.last_relayed_proxies = proxies.clone();
        self.last_relayed_tab_bands = tab_bands.clone();
        let _ = self.presentation.update_scene(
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
        let demotions: Vec<WindowHandle> = self
            .records
            .iter()
            .filter(|(_, record)| {
                matches!(
                    record.placement_target,
                    Some(PlacementTarget::Visible {
                        mode: DisplayMode::Tiling,
                        ..
                    })
                )
            })
            .filter_map(|(handle, _)| {
                if self.window_server.is_topmost(*handle) == Some(true) {
                    Some(*handle)
                } else {
                    None
                }
            })
            .collect();
        for handle in demotions {
            tracing::debug!(window_handle = %handle, "Topmost demotion submitted");
            self.window_server
                .set_z_order(handle, WindowOrder::NotTopmost);
        }

        let logical_monitors = self.logical.as_ref().map(|l| l.monitors.as_slice());
        let handles: Vec<WindowHandle> = self.records.keys().copied().collect();
        for handle in handles {
            let record = match self.records.get_mut(&handle) {
                Some(r) => r,
                None => continue,
            };
            if record.pending_placement.is_none()
                || matches!(
                    record.animation.animation,
                    Some(PresentationAnimation::Real(_))
                )
            {
                continue;
            }
            if record.movement.blocks_placement()
                || (record.pending_placement == Some(PendingPlacement::Correction)
                    && record.geometry_suppressed(now))
            {
                continue;
            }
            if animation_enabled
                && matches!(
                    record.placement_target,
                    Some(PlacementTarget::Hidden { .. })
                )
                && matches!(
                    record.animation.pending_visibility,
                    Some(VisibilityTransition::Workspace | VisibilityTransition::Scrolling { .. })
                )
            {
                continue;
            }
            match record.placement_target {
                Some(PlacementTarget::Hidden { .. }) => {
                    let use_minimize = record.hide_by_minimizing
                        || next_hide_uses_minimization(record.hide_attempts);
                    let target = record.placement_target.map(tracing::field::display);
                    let accepted = record.accepted_placement.map(tracing::field::display);
                    if use_minimize {
                        tracing::debug!(window_handle = %handle, target, accepted, hide_attempts = record.hide_attempts, hide_by_minimizing = record.hide_by_minimizing, "Minimizing hide submitted");
                        let _ = self.window_server.show_cmd(handle, ShowCmd::Minimize);
                    } else {
                        tracing::debug!(window_handle = %handle, target, accepted, hide_attempts = record.hide_attempts, "Offscreen hide submitted");
                        self.window_server.move_offscreen(handle);
                    }
                    record.animation.pending_visibility = None;
                    record.animation.requested = false;
                    record.animation.last_submission_hidden = true;
                    record.hide_attempts = record.hide_attempts.saturating_add(1);
                    if record.hide_attempts == MAX_HIDE_ATTEMPTS {
                        tracing::debug!(window_handle = %handle, hide_attempts = record.hide_attempts, "Final hide attempt submitted");
                    }
                    if use_minimize && !record.hide_by_minimizing {
                        record.hide_by_minimizing = true;
                    }
                    record.suppress_geometry_reports(now);
                    record.pending_placement = None;
                }
                Some(PlacementTarget::Visible {
                    rectangle, mode, ..
                }) => {
                    let proxy_source_rectangle =
                        matches!(record.presentation, NativeRepresentation::Thumbnail { .. }).then(
                            || {
                                PixelRect::new(
                                    -32000,
                                    -32000,
                                    rectangle.width().value(),
                                    rectangle.height().value(),
                                )
                            },
                        );
                    let rectangle = proxy_source_rectangle.unwrap_or(rectangle);
                    let order = if mode == DisplayMode::Float {
                        WindowOrder::Topmost
                    } else {
                        WindowOrder::Unchanged
                    };
                    let landing_dpi = landing_monitor_dpi(rectangle, logical_monitors);
                    if record.hide_by_minimizing {
                        let _ = self.window_server.show_cmd(handle, ShowCmd::Restore);
                    }
                    let target = record.placement_target.map(tracing::field::display);
                    let accepted = record.accepted_placement.map(tracing::field::display);
                    if record.pending_placement == Some(PendingPlacement::Correction) {
                        tracing::debug!(window_handle = %handle, target, submitted_rectangle = %rectangle, accepted, placement_attempts = record.placement_attempts, ?order, landing_dpi, dpi_awareness = record.dpi_awareness, invisible_border = ?record.invisible_border, hide_by_minimizing = record.hide_by_minimizing, "Placement correction submitted");
                    } else {
                        tracing::debug!(window_handle = %handle, target, submitted_rectangle = %rectangle, accepted, placement_attempts = record.placement_attempts, ?order, landing_dpi, dpi_awareness = record.dpi_awareness, invisible_border = ?record.invisible_border, hide_by_minimizing = record.hide_by_minimizing, "Placement submitted");
                    }
                    match self.window_server.place_window(
                        handle,
                        order,
                        rectangle,
                        landing_dpi,
                        record.dpi_awareness,
                        record.invisible_border,
                    ) {
                        Ok(()) => {
                            if matches!(record.presentation, NativeRepresentation::RealWindow) {
                                record.animation.last_submitted_visible = Some(rectangle);
                                record.animation.last_submission_hidden = false;
                            }
                        }
                        Err(error) => {
                            tracing::warn!(window_handle = %handle, %error, "Placement write failed");
                        }
                    }
                    record.animation.pending_visibility = None;
                    record.animation.requested = false;
                    record.placement_attempts = record.placement_attempts.saturating_add(1);
                    if record.placement_attempts == MAX_PLACEMENT_ATTEMPTS {
                        tracing::debug!(window_handle = %handle, placement_attempts = record.placement_attempts, "Final placement attempt submitted");
                    }
                    record.suppress_geometry_reports(now);
                    record.pending_placement = None;
                }
                _ => {}
            }
        }
    }

    fn check_focus_expiry(&mut self, now: Instant) {
        if self
            .focus_reports_suppressed_until
            .is_none_or(|deadline| now < deadline)
        {
            return;
        }
        self.focus_reports_suppressed_until = None;
        let span =
            tracing::debug_span!("protection_expiry_poll", process_id = tracing::field::Empty);
        let _entered = span.enter();
        tracing::debug!(
            logical_selection = self
                .logical
                .as_ref()
                .and_then(|state| state.selected_window)
                .map(tracing::field::display),
            native_focus = self.native_focus.map(tracing::field::display),
            "Focus report suppression expired"
        );
        tracing::trace!("Focus read started");
        let focused = self.window_server.read_current_focus();
        match focused {
            Some((window, _)) => tracing::trace!(window_handle = %window, "Focus read finished"),
            None => tracing::trace!("Focus read finished"),
        }
        if let Some((focused, process_id)) = focused {
            if let Some(process_id) = process_id {
                span.record("process_id", process_id);
            }
            let unchanged = self.native_focus == Some(focused);
            let _report = tracing::debug_span!("focus_report", window_handle = %focused).entered();
            self.update_native_focus(Some(focused));
            // An activation accepted earlier in this clock tick can start a new
            // suppression period, which then suppresses this report.
            if !self.is_logically_managed(focused) || self.is_focus_suppressed(now) {
                return;
            }
            tracing::debug!(
                unchanged,
                logical_selection = self
                    .logical
                    .as_ref()
                    .and_then(|state| state.selected_window)
                    .map(tracing::field::display),
                "Focus reported to Core"
            );
            self.core_handle.window_focused(focused, false);
        }
    }

    fn is_focus_suppressed(&self, now: Instant) -> bool {
        self.focus_reports_suppressed_until
            .is_some_and(|deadline| now < deadline)
    }

    fn send_presentation_for_record(&self, window: WindowHandle) {
        if let Some(record) = self.records.get(&window) {
            let actual_frame = record.reported_frame;
            let _ = self
                .presentation
                .update_native_appearance(
                    NativeAppearanceUpdate::Changed {
                        window,
                        appearance: NativeAppearance {
                            actual_frame,
                            corner_radius: record.corner_radius,
                            native_focused: self.native_focus == Some(window),
                            representation: record.presentation.clone(),
                        },
                    },
                ).inspect_err(|error| {
                    tracing::warn!(window_handle = %window, %error, "Native appearance update rejected");
                });
        }
    }

    fn update_native_corner_radius(
        &mut self,
        window_id: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    ) {
        if self
            .logical
            .as_ref()
            .and_then(|state| state.windows.get(&window_id))
            .is_some_and(|window| window.minimized)
        {
            return;
        }
        if let Some(record) = self.records.get_mut(&window_id) {
            record.corner_radius = corner_radius;
            self.send_presentation_for_record(window_id);
        }
    }

    fn consume_expired_suppressions(&mut self, now: Instant) -> Vec<WindowHandle> {
        let mut expired = Vec::new();
        for (handle, record) in self.records.iter_mut() {
            if record.consume_suppression_expiry(now) {
                tracing::debug!(
                    window_handle = %handle,
                    target = record.placement_target.map(tracing::field::display),
                    accepted = record.accepted_placement.map(tracing::field::display),
                    pending = record.pending_placement.map(tracing::field::display),
                    "Geometry report suppression expired"
                );
                expired.push(*handle);
            }
        }
        expired
    }

    fn log_state(&self) {
        for (handle, record) in &self.records {
            tracing::debug!(
                window_handle = %handle,
                target = record.placement_target.map(tracing::field::display),
                accepted = record.accepted_placement.map(tracing::field::display),
                hide_by_minimizing = record.hide_by_minimizing,
                "Compositor window state"
            );
        }
    }

    fn is_logically_managed(&self, id: WindowHandle) -> bool {
        self.logical
            .as_ref()
            .is_some_and(|state| state.windows.contains_key(&id))
    }

    fn observed_borderless(
        &self,
        window: WindowHandle,
        rectangle: PixelRect<Physical>,
        work_area: Option<PixelRect<Physical>>,
    ) -> Option<bool> {
        if self.records.get(&window).is_some_and(|record| {
            matches!(
                record.placement_target,
                Some(PlacementTarget::Visible {
                    mode: DisplayMode::Fullscreen,
                    ..
                })
            )
        }) {
            None
        } else {
            work_area.map(|area| is_borderless_fullscreen_at(rectangle, Some(area)))
        }
    }

    fn start_monitor_read(&self) {
        tracing::debug!("Display change triggered topology read");
        let window_server = self.window_server.clone();
        let sender = self.monitor_result_sender.clone();
        tokio::task::spawn_local(
            async move {
                let result = match window_server.read_monitors().await {
                    Ok(result) => result,
                    Err(error) => {
                        tracing::warn!(%error, "Monitor enumeration failed");
                        None
                    }
                };
                let _ = sender.send(result);
            }
            .in_current_span(),
        );
    }

    fn finish_monitor_read(
        &self,
        result: Option<(Vec<dome_core::ReportedMonitor<Physical>>, MonitorHandle)>,
    ) {
        if let Some((monitors, primary)) = result {
            self.core_handle.apply_monitors(monitors, primary);
            self.log_state();
            let windows = self.window_server.registered_windows();
            self.window_server.request_constraints(windows);
        }
    }

    fn prepare_changes_for_core(&mut self, changes: Vec<WindowChange>) -> Vec<WindowChange> {
        let mut core_changes = Vec::new();
        for change in changes {
            match &change {
                WindowChange::Added { window, .. } => {
                    if !window.is_manageable() {
                        let state = &window.state;
                        tracing::debug!(
                            class = ?window.metadata.class,
                            visible = state.visible,
                            minimized = state.minimized,
                            cloaked = state.cloaked,
                            is_root = state.is_root,
                            style = format_args!("{:#x}", state.style),
                            extended_style = format_args!("{:#x}", state.extended_style),
                            "Window rejected as unmanageable"
                        );
                        self.remove_record(window.id);
                        continue;
                    }
                    core_changes.push(change);
                }
                _ => {
                    core_changes.push(change);
                }
            }
        }
        core_changes
    }

    fn send_changes_to_core(&self, changes: Vec<WindowChange>) {
        for change in changes {
            match change {
                WindowChange::Added {
                    window,
                    rect,
                    borderless,
                } => {
                    tracing::info!(%rect, borderless, limits = %window.constraints, "Window admitted");
                    self.core_handle.insert_window(
                        window.id,
                        Box::new(window.metadata),
                        rect,
                        borderless,
                    );
                    self.core_handle
                        .set_window_constraint(window.id, window.constraints);
                }
                // Core does not track corner radius, so there is nothing to forward.
                WindowChange::CornerRadius { .. } => {}
                WindowChange::Removed(id) => {
                    tracing::info!("Window removed");
                    self.core_handle.window_destroyed(id);
                }
                WindowChange::Minimized(id) => {
                    tracing::info!("Window minimized");
                    self.core_handle.window_minimized(id);
                }
                WindowChange::Focus {
                    window_id,
                    was_minimized,
                } => {
                    self.core_handle.window_focused(window_id, was_minimized);
                }
                WindowChange::Movement {
                    window_id,
                    unminimized,
                    borderless,
                    constraints,
                } => {
                    if unminimized {
                        tracing::info!("Window restored");
                    } else {
                        tracing::trace!(
                            borderless = borderless.map(tracing::field::display),
                            "Movement reported to Core"
                        );
                    }
                    self.core_handle
                        .window_moved(window_id, unminimized, borderless, constraints);
                }
                WindowChange::Title { window_id, title } => {
                    self.core_handle.set_window_title(window_id, title);
                }
                WindowChange::Constraints {
                    window_id,
                    constraints,
                } => {
                    tracing::trace!(limits = %constraints, "Window size limits reported");
                    self.core_handle
                        .set_window_constraint(window_id, constraints);
                }
            }
        }
    }
}

enum WindowChange {
    Added {
        window: WindowObservation,
        rect: PixelRect<Physical>,
        borderless: bool,
    },
    CornerRadius {
        window_id: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    },
    Removed(WindowHandle),
    Minimized(WindowHandle),
    Focus {
        window_id: WindowHandle,
        was_minimized: bool,
    },
    Movement {
        window_id: WindowHandle,
        unminimized: bool,
        borderless: Option<bool>,
        constraints: Option<LimitObservation<Physical>>,
    },
    Title {
        window_id: WindowHandle,
        title: String,
    },
    Constraints {
        window_id: WindowHandle,
        constraints: LimitObservation<Physical>,
    },
}

enum ObservationInput {
    AcceptedVisible(PixelRect<Physical>),
    Restoration(PixelRect<Physical>),
    Minimization,
}

#[derive(PartialEq)]
struct FullscreenIntent {
    workspace: WorkspaceId,
    monitor: MonitorHandle,
    allocation: PixelRect<Physical>,
    rectangle: PixelRect<Physical>,
    limits: SizeLimits<Physical>,
}

fn fullscreen_intent(
    state: &PublishedState<Physical>,
    window: WindowHandle,
) -> Option<FullscreenIntent> {
    let window_state = state.windows.get(&window)?;
    if window_state.minimized {
        return None;
    }
    let workspace = window_state.workspace?;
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

fn limits_changed(limits: SizeLimits<Physical>, observed: LimitObservation<Physical>) -> bool {
    let changed = |current: Option<FractionalLength<Physical>>, update| match update {
        LimitUpdate::Unchanged => false,
        LimitUpdate::Cleared => current.is_some(),
        LimitUpdate::Set(value) => current != Some(value),
    };
    changed(limits.min_width, observed.min_width)
        || changed(limits.min_height, observed.min_height)
        || changed(limits.max_width, observed.max_width)
        || changed(limits.max_height, observed.max_height)
}

fn observed_work_area_for_notification(
    notification: &WindowNotification,
    monitors: Option<&[dome_core::PublishedMonitor<Physical>]>,
) -> Option<PixelRect<Physical>> {
    let observed_monitor = match notification {
        WindowNotification::ImmediateMovementObserved(observation) => observation.monitor,
        WindowNotification::WindowObserved { monitor, .. }
        | WindowNotification::PlacementChanged {
            placement:
                Some(crate::platform::windows::window_server::PlacementObservation::Visible {
                    monitor,
                    ..
                }),
            ..
        } => Some(*monitor),
        _ => None,
    };
    observed_monitor.and_then(|handle| {
        monitors?
            .iter()
            .find(|monitor| monitor.handle == handle)
            .map(|monitor| monitor.system_work_area)
    })
}

fn is_borderless_fullscreen_at(
    rect: PixelRect<Physical>,
    system_work_area: Option<PixelRect<Physical>>,
) -> bool {
    system_work_area.is_some_and(|area| {
        rect.x() <= area.x()
            && rect.y() <= area.y()
            && rect.right() >= area.right()
            && rect.bottom() >= area.bottom()
    })
}

fn landing_monitor_dpi(
    rect: PixelRect<Physical>,
    monitors: Option<&[dome_core::PublishedMonitor<Physical>]>,
) -> u32 {
    let left = rect.x().value();
    let top = rect.y().value();
    let right = rect.right().value();
    let bottom = rect.bottom().value();

    let monitors = match monitors {
        Some(m) if !m.is_empty() => m,
        _ => return 96,
    };

    let mut best_area: f64 = 0.0;
    let mut best_dpi: u32 = 96;
    for monitor in monitors {
        let mx = monitor.bounds.x.value();
        let my = monitor.bounds.y.value();
        let mr = mx + monitor.bounds.width.value();
        let mb = my + monitor.bounds.height.value();

        let ix = (left as f64).max(mx);
        let iy = (top as f64).max(my);
        let ir = (right as f64).min(mr);
        let ib = (bottom as f64).min(mb);

        if ix < ir && iy < ib {
            let area = (ir - ix) * (ib - iy);
            if area > best_area {
                best_area = area;
                best_dpi = scale_to_dpi(monitor.scale);
            }
        }
    }
    best_dpi
}

fn scale_to_dpi(scale: Option<f64>) -> u32 {
    match scale {
        Some(s) if s.is_finite() && s > 0.0 => (s * 96.0).round() as u32,
        _ => 96,
    }
}

fn centered_position_physical(
    monitor: PixelRect<Physical>,
    width: Length<Physical>,
    height: Length<Physical>,
) -> PixelRect<Physical> {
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
