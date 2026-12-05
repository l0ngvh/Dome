use futures::{FutureExt, StreamExt};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use dome_core::{
    CompositorCommand, DisplayMode, DomeUpdate, FractionalLength, Length, LimitObservation,
    LimitUpdate, Logical, MonitorHandle, MonitorLayout, Physical, PixelRect, PublishedState,
    SizeLimits, WindowHandle, WorkspaceEntry, WorkspaceId,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use super::native_window_record::{NativeWindowRecord, WindowMovement};
use super::observations::{WindowChange, WindowNotification};
use super::{NativeWindowServer, ObservationInput, WindowOrder};
use crate::platform::native_control::{
    NativeMinimization, ObservationResult, PendingPlacement, PlacementObservation, PlacementTarget,
    classify_native_placement, translate_observation,
};
use crate::platform::overlay_scene::{
    NativeAppearance, NativeAppearanceUpdate, NativeRepresentation,
};
use crate::platform::startup::OwnerStop;
use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::win32::{DesktopShellHandle, DisplayEvent};

#[cfg(test)]
mod tests;

pub(in crate::platform::windows) struct Compositor {
    operations: Rc<dyn super::WindowOperations>,
    window_server: Rc<NativeWindowServer>,
    records: HashMap<WindowHandle, NativeWindowRecord>,
    logical: Option<PublishedState<Physical>>,
    native_focus: Option<WindowHandle>,
    focus_reports_suppressed_until: Option<Instant>,
    shutdown_completed: bool,
    notifications: UnboundedReceiver<WindowNotification>,
    updates: futures::stream::BoxStream<'static, DomeUpdate<Physical>>,
    display_events: UnboundedReceiver<DisplayEvent>,
    monitor_result_sender:
        UnboundedSender<Option<(Vec<dome_core::ReportedMonitor<Physical>>, MonitorHandle)>>,
    monitor_results:
        UnboundedReceiver<Option<(Vec<dome_core::ReportedMonitor<Physical>>, MonitorHandle)>>,
    core_handle: dome_core::CoreHandle<Physical>,
    presentation: DesktopShellHandle,
    shutdown: EventSender<BackgroundCommand>,
    stop: OwnerStop,
}

impl Compositor {
    pub(in crate::platform::windows) fn new(
        (window_server, operations, notifications): (
            Rc<NativeWindowServer>,
            Rc<dyn super::WindowOperations>,
            UnboundedReceiver<WindowNotification>,
        ),
        updates: futures::stream::BoxStream<'static, DomeUpdate<Physical>>,
        display_events: UnboundedReceiver<DisplayEvent>,
        core_handle: dome_core::CoreHandle<Physical>,
        presentation: DesktopShellHandle,
        shutdown: EventSender<BackgroundCommand>,
        stop: OwnerStop,
    ) -> Self {
        let (monitor_result_sender, monitor_results) = tokio::sync::mpsc::unbounded_channel();
        Self {
            operations,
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
            shutdown,
            stop,
        }
    }

    pub(in crate::platform::windows) async fn run(
        mut self,
        ready: crate::platform::startup::OwnerReady,
    ) -> anyhow::Result<()> {
        let window_server = self.window_server.clone();
        let shutdown = self.shutdown.clone();
        self.run_with_sources(
            window_server.install_sources(shutdown, ready.processing_started()),
            ready.wait_for_run(),
        )
        .await
    }

    async fn run_with_sources<Sources>(
        &mut self,
        install_sources: impl std::future::Future<Output = anyhow::Result<Sources>>,
        start_processing: impl std::future::Future<Output = anyhow::Result<()>>,
    ) -> anyhow::Result<()> {
        tracing::info!(
            operation = "compositor_start",
            "Windows compositor starting"
        );
        let mut stopped = self.stop.clone();
        let mut native_sources = None;
        let result = tokio::select! {
            biased;
            () = stopped.wait() => Ok(()),
            result = async {
                native_sources = Some(install_sources.await?);
                start_processing.await?;
                self.run_loop().await;
                Ok(())
            } => result,
        };
        // Stop may cancel source startup or the event loop, but not restoration.
        // Keep installed hooks alive until restoration has been submitted.
        self.shutdown();
        drop(native_sources);
        result
    }

    fn notification(&mut self, notification: WindowNotification, now: Instant) {
        let source_event = match &notification {
            WindowNotification::Tracked { .. } => "tracked",
            WindowNotification::ImmediateMovementObserved(_) => "immediate_movement_observed",
            WindowNotification::WindowObserved { .. } => "window_observed",
            WindowNotification::WindowRemoved(_) => "window_removed",
            WindowNotification::WindowMinimized { .. } => "window_minimized",
            WindowNotification::FocusChanged(..) => "focus_changed",
            WindowNotification::MovementStarted { .. } => "movement_started",
            WindowNotification::DragEnded { .. } => "drag_ended",
            WindowNotification::MovementStopped { .. } => "movement_stopped",
            WindowNotification::PlacementChanged { .. } => "placement_changed",
            WindowNotification::TitleChanged { .. } => "title_changed",
            WindowNotification::ConstraintsChanged { .. } => "constraints_changed",
        };
        let _span = tracing::debug_span!("window_reconciliation", source_event).entered();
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

    fn activate_changed_selection(&mut self, selected: Option<WindowHandle>, now: Instant) {
        let _span = tracing::debug_span!("selection_activation", logical_selection = ?selected,
            native_focus = ?self.native_focus, deadline = ?self.focus_reports_suppressed_until)
        .entered();
        let Some(selected) = selected else {
            tracing::debug!(
                reason = "empty_selection",
                "Window activation skipped, requesting focus sink"
            );
            match self.presentation.focus_sink() {
                Ok(()) => {
                    self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
                    tracing::debug!(operation = "suppress_focus_reports", deadline = ?self.focus_reports_suppressed_until, "Focus sink accepted, suppression started");
                }
                Err(error) => {
                    tracing::warn!(%error, operation = "focus_sink", "Focus sink request rejected");
                }
            }
            return;
        };
        if !self.records.contains_key(&selected) {
            tracing::debug!(window_handle = %selected, operation = "activate_selection", reason = "unregistered", "Selection activation skipped");
            return;
        }
        // Check logical minimization
        if self
            .logical
            .as_ref()
            .and_then(|s| s.windows.get(&selected))
            .is_some_and(|w| w.minimized)
        {
            tracing::debug!(window_handle = %selected, operation = "activate_selection", reason = "logically_minimized", "Selection activation skipped");
            return;
        }
        if self.native_focus == Some(selected) {
            tracing::debug!(window_handle = %selected, operation = "activate_selection", reason = "already_focused", "Selection activation skipped");
            return;
        }
        tracing::debug!(window_handle = %selected, operation = "activate_selection", reason = "selection_differs_from_native_focus", result = "requesting", "Requesting native activation for selection");
        match self.operations.activate(selected) {
            Ok(()) => {
                self.focus_reports_suppressed_until = Some(now + Duration::from_millis(500));
                tracing::debug!(window_handle = %selected, operation = "suppress_focus_reports", deadline = ?self.focus_reports_suppressed_until, "Activation accepted, suppression started");
            }
            Err(super::NativeWindowFailure::InvalidWindowHandle) => {
                self.window_server.retire_if_invalid(selected);
            }
            Err(super::NativeWindowFailure::Inconclusive(error)) => {
                tracing::warn!(window_handle = %selected, %error, operation = "activate_selection", "Activation request rejected");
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
        let Some(record) = self.records.get_mut(&window) else {
            tracing::trace!(window_handle = %window, operation = "accept_observation", reason = "unregistered", result = "rejected", ?native_minimized, observed_rectangle = ?visible_geometry, "Placement observation rejected");
            return None;
        };

        let logically_minimized = self
            .logical
            .as_ref()
            .and_then(|s| s.windows.get(&window))
            .is_some_and(|w| w.minimized);
        let logically_selected =
            self.logical.as_ref().and_then(|s| s.selected_window) == Some(window);

        let previous_pending = record.pending_placement;
        let observed_rectangle = visible_geometry;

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
        let Some(classified) = classify_native_placement(
            native_minimized,
            visible_geometry,
            monitors
                .iter()
                .map(|monitor| PixelRect::from_dimension(monitor.bounds)),
            retained_rectangle,
        ) else {
            tracing::trace!(window_handle = %window, operation = "accept_observation", ?native_minimized, ?observed_rectangle, "Unknown native placement, returning without mutation");
            return None;
        };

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
            tracing::trace!(window_handle = %window, operation = "accept_observation", reason = "suppressed", ?read_started_at, suppressed_until = ?record.geometry_reports_suppressed_until, "Observation rejected by provenance gate");
            return None;
        }

        let result = translate_observation(
            logically_minimized,
            record.hide_by_minimizing,
            record.placement_target.as_ref(),
            record.accepted_placement.as_ref(),
            native_minimized,
            visible_geometry,
        );

        tracing::trace!(window_handle = %window, operation = "accept_observation", ?native_minimized, ?observed_rectangle, translated_rectangle = ?visible_geometry, settled, logically_minimized, hide_by_minimizing = record.hide_by_minimizing, target = ?record.placement_target, accepted = ?record.accepted_placement, ?result, "Native placement observation classified");
        let input = match result {
            ObservationResult::SendRestoration(rect) => {
                tracing::debug!(window_handle = %window, operation = "accept_observation", result = "restoration", accepted = ?rect, "Native restoration accepted");
                record.movement = WindowMovement::default();
                self.recompute_presentation();
                Some(ObservationInput::Restoration(rect))
            }
            ObservationResult::SendMinimization => {
                tracing::debug!(window_handle = %window, operation = "accept_observation", result = "minimization", hide_by_minimizing = record.hide_by_minimizing, "Native minimization accepted");
                Some(ObservationInput::Minimization)
            }
            ObservationResult::AcceptHidden => {
                let retained_rect = record.accepted_placement.map_or_else(
                    || {
                        record
                            .placement_target
                            .map_or(PixelRect::new(0, 0, 0, 0), |t| t.rectangle())
                    },
                    |p| p.rectangle(),
                );
                record.accepted_placement = Some(PlacementObservation::Hidden {
                    rectangle: retained_rect,
                });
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
            ObservationResult::IgnoreReappearance(rect) => {
                tracing::debug!(window_handle = %window, operation = "accept_observation", reason = "hidden_target_reappeared", observed = ?rect, hide_attempts = record.hide_attempts, "Reappearance withheld from Core");
                if !record.movement.blocks_placement() {
                    record.evaluate_correction(
                        PlacementObservation::Visible(rect),
                        logically_selected,
                    );
                }
                None
            }
            ObservationResult::AcceptVisible(rect) => {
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
                        // A local target different from Core's request already holds the first
                        // accepted size.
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
                            tracing::debug!(window_handle = %window, operation = "center_fullscreen", requested = ?target, accepted = ?rect, target = ?centered, "Centering accepted fullscreen geometry locally");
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
            ObservationResult::Discard => None,
        };
        if let Some(record) = self.records.get(&window)
            && previous_pending != record.pending_placement
        {
            tracing::debug!(window_handle = %window, operation = "placement_correction", previous_pending = ?previous_pending, pending = ?record.pending_placement, target = ?record.placement_target, accepted = ?record.accepted_placement, hide_attempts = record.hide_attempts, placement_attempts = record.placement_attempts, max_hide_attempts = crate::platform::native_control::MAX_HIDE_ATTEMPTS, max_placement_attempts = crate::platform::native_control::MAX_PLACEMENT_ATTEMPTS, "Placement correction decision changed");
        }
        input
    }

    fn try_install_record(
        &mut self,
        id: WindowHandle,
        rect: PixelRect<Physical>,
        corner_radius: FractionalLength<Logical>,
    ) {
        use std::collections::hash_map::Entry;
        if let Entry::Vacant(entry) = self.records.entry(id) {
            tracing::trace!(window_handle = %id, operation = "install_record", ?rect, "Installing compositor observation record");
            entry.insert(NativeWindowRecord::new(rect, corner_radius));
            let _ = self
                .presentation
                .update_native_appearance(
                    NativeAppearanceUpdate::Registered {
                        window: id,
                        appearance: NativeAppearance {
                            actual_frame: rect,
                            corner_radius,
                            native_focused: false,
                            representation: NativeRepresentation::RealWindow,
                        },
                    },
                ).inspect_err(|error| {
                    tracing::warn!(window_handle = %id, %error, operation = "register_native_appearance", "Native appearance registration rejected");
                });
        }
    }

    fn remove_record(&mut self, id: WindowHandle) {
        if self.records.remove(&id).is_some() {
            tracing::trace!(window_handle = %id, operation = "remove_record", "Compositor window record removed");
            let _ = self
                .presentation
                .update_native_appearance(
                    NativeAppearanceUpdate::Retired(id),
                ).inspect_err(|error| {
                    tracing::warn!(window_handle = %id, %error, operation = "retire_native_appearance", "Native appearance retirement rejected");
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
            window_handle = window
                .map(|handle| handle.to_string())
                .as_deref()
                .unwrap_or("none"),
            previous_window_handle = previous
                .map(|handle| handle.to_string())
                .as_deref()
                .unwrap_or("none"),
            operation = "native_focus",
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
        use super::observations::PlacementObservation as ObsPlacement;
        let mut changes = Vec::new();
        let change = match notification {
            WindowNotification::Tracked { window_id, rect } => {
                self.try_install_record(window_id, rect, FractionalLength::ZERO);
                Some(WindowChange::Tracked { window_id, rect })
            }
            WindowNotification::ImmediateMovementObserved(observation) => {
                let id = observation.id;
                if !self.records.contains_key(&id)
                    || !self.window_server.registry().borrow().eligible(id)
                {
                    tracing::trace!(window_handle = %id, operation = "accept_observation", source = "immediate_movement_observed", result = "rejected", reason = "ineligible", tracked = self.records.contains_key(&id), native_eligible = self.window_server.registry().borrow().eligible(id), "Movement observation rejected");
                    return changes;
                }
                let native_minimized = match observation.minimized {
                    Some(true) => NativeMinimization::Minimized,
                    Some(false) => NativeMinimization::NonMinimized,
                    None => NativeMinimization::Unknown,
                };
                let coverage_rectangle = observation.rect.filter(|rectangle| {
                    self.coverage_sample_eligible(id, native_minimized, *rectangle)
                });
                let suppressed = self.records.get(&id).is_some_and(|record| {
                    !record.observation_eligible(observation.read_started_at, now)
                });
                if suppressed
                    && let Some(rectangle) = coverage_rectangle
                    && let Some(observed_fullscreen) = self
                        .observed_borderless(id, rectangle, observed_work_area, true)
                        .0
                {
                    changes.push(WindowChange::FullscreenObservation {
                        window_id: id,
                        observed_fullscreen,
                    });
                }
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
                    Some(ObservationInput::Minimization) if self.is_logically_managed(id) => {
                        changes.push(WindowChange::Minimized(id));
                    }
                    Some(ObservationInput::Restoration(_rect)) if self.is_logically_managed(id) => {
                        changes.push(WindowChange::Movement {
                            window_id: id,
                            unminimized: true,
                            borderless: None,
                            constraints: None,
                        });
                    }
                    Some(ObservationInput::AcceptedVisible(_rect)) => {
                        if let Some(rectangle) = coverage_rectangle {
                            let (observed_fullscreen, borderless) =
                                self.observed_borderless(id, rectangle, observed_work_area, false);
                            if let Some(observed_fullscreen) = observed_fullscreen {
                                changes.push(WindowChange::FullscreenObservation {
                                    window_id: id,
                                    observed_fullscreen,
                                });
                            }
                            if self.is_logically_managed(id) {
                                changes.push(WindowChange::Movement {
                                    window_id: id,
                                    unminimized: false,
                                    borderless,
                                    constraints: None,
                                });
                            }
                        }
                    }
                    Some(_) | None => {}
                }
                return changes;
            }
            WindowNotification::WindowObserved {
                window,
                elevated,
                rect,
                monitor: _,
                dragged_at,
                read_started_at,
            } => {
                self.try_install_record(window.id, rect, window.corner_radius);
                let attributes_ready = self
                    .records
                    .get(&window.id)
                    .is_some_and(|record| record.attributes_ready);
                if attributes_ready && self.is_logically_managed(window.id) {
                    changes.push(WindowChange::CornerRadius {
                        window_id: window.id,
                        corner_radius: window.corner_radius,
                    });
                }
                if attributes_ready && self.is_logically_managed(window.id) {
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
                    let coverage_rectangle = visible_geometry.filter(|rectangle| {
                        self.coverage_sample_eligible(window.id, native_minimized, *rectangle)
                    });
                    let suppressed = self
                        .records
                        .get(&window.id)
                        .is_some_and(|record| !record.observation_eligible(read_started_at, now));
                    if suppressed
                        && let Some(rectangle) = coverage_rectangle
                        && let Some(observed_fullscreen) = self
                            .observed_borderless(window.id, rectangle, observed_work_area, true)
                            .0
                    {
                        changes.push(WindowChange::FullscreenObservation {
                            window_id: window.id,
                            observed_fullscreen,
                        });
                    }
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
                        Some(ObservationInput::AcceptedVisible(_rect)) => {
                            let borderless = if let Some(rectangle) = coverage_rectangle {
                                let (observed_fullscreen, borderless) = self.observed_borderless(
                                    window.id,
                                    rectangle,
                                    observed_work_area,
                                    false,
                                );
                                if let Some(observed_fullscreen) = observed_fullscreen {
                                    changes.push(WindowChange::FullscreenObservation {
                                        window_id: window.id,
                                        observed_fullscreen,
                                    });
                                }
                                borderless
                            } else {
                                None
                            };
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
                if attributes_ready {
                    if !window.state.minimized
                        && self.coverage_sample_eligible(
                            window.id,
                            NativeMinimization::NonMinimized,
                            rect,
                        )
                    {
                        let suppressed = self.records.get(&window.id).is_some_and(|record| {
                            !record.observation_eligible(read_started_at, now)
                        });
                        if let Some(observed_fullscreen) = self
                            .observed_borderless(window.id, rect, observed_work_area, suppressed)
                            .0
                        {
                            changes.push(WindowChange::FullscreenObservation {
                                window_id: window.id,
                                observed_fullscreen,
                            });
                        }
                    }
                    return changes;
                }
                if !window.state.minimized
                    && observed_work_area.is_some()
                    && self.coverage_sample_eligible(
                        window.id,
                        NativeMinimization::NonMinimized,
                        rect,
                    )
                {
                    let suppressed = self
                        .records
                        .get(&window.id)
                        .is_some_and(|record| !record.observation_eligible(read_started_at, now));
                    if let Some(observed_fullscreen) = self
                        .observed_borderless(window.id, rect, observed_work_area, suppressed)
                        .0
                    {
                        changes.push(WindowChange::FullscreenObservation {
                            window_id: window.id,
                            observed_fullscreen,
                        });
                    }
                }
                let borderless = self
                    .records
                    .get(&window.id)
                    .and_then(|record| record.observed_fullscreen)
                    .unwrap_or(false);
                if let Some(record) = self.records.get_mut(&window.id) {
                    record.attributes_ready = true;
                }
                Some(WindowChange::AttributesReady {
                    window,
                    elevated,
                    borderless,
                })
            }
            WindowNotification::WindowRemoved(id) => {
                if !self.records.contains_key(&id) {
                    return changes;
                }
                self.operations.remove_tab(id);
                self.remove_record(id);
                Some(WindowChange::Removed(id))
            }
            WindowNotification::WindowMinimized {
                window_id: id,
                observed_at,
            } => {
                tracing::trace!(window_handle = %id, operation = "reconcile_minimization", source = "WindowMinimized", logically_managed = self.is_logically_managed(id), ?observed_at, "Routing minimization callback through placement read");
                if self.is_logically_managed(id)
                    && let Some(record) = self.records.get(&id)
                {
                    if record.observation_eligible(observed_at, now) {
                        self.window_server.observe_placement(id, now);
                    } else {
                        tracing::trace!(window_handle = %id, operation = "reconcile_minimization", reason = "suppressed", ?observed_at, suppressed_until = ?record.geometry_reports_suppressed_until, "Minimization callback discarded by suppression");
                    }
                }
                None
            }
            WindowNotification::FocusChanged(id, trace) => {
                let _span = trace.span().entered();
                tracing::trace!(stage = "compositor_delivery", origin = trace.origin, process_id = ?trace.process_id,
                    window_handle = %id, started_at = ?trace.started_at,
                    matches_logical_selection = self.logical.as_ref().and_then(|state| state.selected_window) == Some(id),
                    elapsed_ms = trace.started_at.elapsed().as_secs_f64() * 1000.0, "Native focus observation received");
                let unchanged = self.native_focus == Some(id);
                self.update_native_focus(Some(id));
                let _decision = tracing::debug_span!("focus_report", window_handle = %id,
                    logical_selection = ?self.logical.as_ref().and_then(|state| state.selected_window),
                    native_focus = ?self.native_focus, deadline = ?self.focus_reports_suppressed_until).entered();
                if !self.records.contains_key(&id) {
                    tracing::debug!(window_handle = %id, operation = "report_focus", reason = "not_tracked", "Focus report rejected");
                    return Vec::new();
                }
                if self.is_focus_suppressed(now) {
                    tracing::debug!(window_handle = %id, operation = "report_focus", reason = "suppressed", suppressed_until = ?self.focus_reports_suppressed_until, "Focus report rejected");
                    return Vec::new();
                }
                tracing::debug!(
                    unchanged,
                    reason = "not_suppressed",
                    "Native focus forwarded even when unchanged"
                );
                Some(WindowChange::Focus {
                    window_id: id,
                    was_minimized: false,
                    trace,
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
                    if previously_blocked != record.movement.blocks_placement() {
                        tracing::debug!(window_handle = %window_id, operation = "placement_gate", source = "movement_started", blocked = record.movement.blocks_placement(), dragging, pending = ?record.pending_placement, "Movement placement gate changed");
                    }
                }
                None
            }
            WindowNotification::DragEnded { window_id } => {
                if let Some(record) = self.records.get_mut(&window_id) {
                    if record.movement.blocks_placement() {
                        tracing::debug!(window_handle = %window_id, operation = "placement_gate", source = "drag_ended", blocked = false, pending = ?record.pending_placement, "Movement placement gate changed");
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
                        tracing::debug!(window_handle = %window_id, operation = "placement_gate", source = "movement_stopped", blocked = false, pending = ?record.pending_placement, "Movement placement gate changed");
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
                tracing::trace!(window_handle = %window_id, operation = "accept_observation", source = "placement_changed", ?read_started_at, observation_age_ms = now.saturating_duration_since(read_started_at).as_secs_f64() * 1000.0, observed_placement = ?placement, ?constraints, "Placement read delivered for interpretation");
                if self.is_logically_managed(window_id)
                    && let Some(constraints) = constraints
                {
                    changes.push(WindowChange::Constraints {
                        window_id,
                        constraints,
                    });
                }
                if !matches!(&placement, Some(ObsPlacement::Visible { .. })) {
                    tracing::trace!(window_handle = %window_id, operation = "accept_observation", source = "placement_changed", reason = "no_visible_placement", result = "not_forwarded", observed_placement = ?placement, ?constraints, "Placement completion produced no Core changes");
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
                        let coverage_rectangle = self
                            .coverage_sample_eligible(
                                window_id,
                                NativeMinimization::NonMinimized,
                                rect,
                            )
                            .then_some(rect);
                        let suppressed = self.records.get(&window_id).is_some_and(|record| {
                            !record.observation_eligible(read_started_at, now)
                        });
                        if suppressed
                            && let Some(rectangle) = coverage_rectangle
                            && let Some(observed_fullscreen) = self
                                .observed_borderless(window_id, rectangle, observed_work_area, true)
                                .0
                        {
                            changes.push(WindowChange::FullscreenObservation {
                                window_id,
                                observed_fullscreen,
                            });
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
                            Some(ObservationInput::AcceptedVisible(_rect)) => {
                                let borderless = if let Some(rectangle) = coverage_rectangle {
                                    let (observed_fullscreen, borderless) = self
                                        .observed_borderless(
                                            window_id,
                                            rectangle,
                                            observed_work_area,
                                            false,
                                        );
                                    if let Some(observed_fullscreen) = observed_fullscreen {
                                        changes.push(WindowChange::FullscreenObservation {
                                            window_id,
                                            observed_fullscreen,
                                        });
                                    }
                                    borderless
                                } else {
                                    None
                                };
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
                if self.records.contains_key(&window_id)
                    && let Some(title) = title
                {
                    Some(WindowChange::Title { window_id, title })
                } else {
                    None
                }
            }
            WindowNotification::ConstraintsChanged {
                window_id,
                constraints,
            } => {
                let tracked = self.records.contains_key(&window_id);
                tracing::trace!(window_handle = %window_id, operation = "accept_constraints", source = "constraints_changed", accepted = tracked, ?constraints, "Constraint observation classified");
                tracked.then_some(WindowChange::Constraints {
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
            operation = "compositor_shutdown",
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
                tracing::debug!(window_handle = %id, operation = "shutdown_recovery", reason = "logically_minimized", "Window recovery skipped");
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

            tracing::debug!(window_handle = %id, operation = "shutdown_recovery", accepted = ?accepted, target = ?record.placement_target, current_monitor = ?record.current_monitor, recovery_monitor = ?monitor.map(|monitor| monitor.handle), has_usable_dimensions, ?rectangle, unminimize, "Shutdown recovery placement selected");
            if unminimize && rectangle.is_none() {
                tracing::info!(window_handle = %id, operation = "shutdown_recovery", ?rectangle, unminimize, "Recovering native window on shutdown");
            }
            if let Some(rectangle) = rectangle {
                self.operations
                    .set_position(id, WindowOrder::Unchanged, rectangle);
            }
            if unminimize
                && let Err(failure) = self.operations.show_cmd(id, super::ShowCmd::Restore)
            {
                self.window_server
                    .handle_native_failure(id, failure, "shutdown_recovery");
            }
        }
    }

    async fn run_loop(&mut self) {
        let mut clock = tokio::time::interval(Duration::from_nanos(1_000_000_000 / 120));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        let mut stopped = self.stop.clone();
        loop {
            tokio::select! {
                biased;
                () = stopped.wait() => break,
                _ = clock.tick() => self.clock(Instant::now()),
                Some(notification) = self.notifications.recv() => {
                    self.notification(notification, Instant::now());
                }
                Some(_event) = self.display_events.recv() => self.start_monitor_read(),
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
                None => {
                    let was_managed = self.records.get(&handle).is_some_and(|record| {
                        matches!(
                            record.placement_target,
                            Some(PlacementTarget::Visible { .. })
                                | Some(PlacementTarget::Hidden { .. })
                        )
                    });
                    if was_managed && self.window_server.contains_window(handle) {
                        let record = &self.records[&handle];
                        tracing::info!(window_handle = %handle, previous_target = ?record.placement_target, hide_by_minimizing = record.hide_by_minimizing, recovery_rectangle = ?record.recovery_rectangle, operation = "management_release", "Releasing managed placement for unmanaged window");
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
                            if let Some(record) = self.records.get_mut(&handle) {
                                if record.placement_target.is_some() {
                                    tracing::debug!(window_handle = %handle, operation = "placement_target", reason = "no_workspace", previous = ?record.placement_target, "Clearing placement target");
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
                        tracing::debug!(window_handle = %handle, operation = "monitor_placement", ?previous_monitor, ?new_monitor, crossed_monitors, "Placement monitor changed");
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
                                        tracing::debug!(window_handle = %handle, operation = "map_float_to_monitor", source_work_area = ?src, destination_work_area = ?dst, ?previous_target, target = ?record.placement_target, "Floating placement mapped between monitors");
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
            if let Some(record) = self.records.get_mut(&handle) {
                let previous_target = record.placement_target;
                let previous_pending = record.pending_placement;
                if matches!(
                    previous_target,
                    Some(PlacementTarget::Uncontrolled { .. }) | None
                ) && matches!(
                    target,
                    Some(PlacementTarget::Visible { .. }) | Some(PlacementTarget::Hidden { .. })
                ) {
                    record.recovery_rectangle = record
                        .accepted_placement
                        .filter(|p| matches!(p, PlacementObservation::Visible(_)))
                        .map(|p| p.rectangle())
                        .filter(|r| r.width().value() > 0 && r.height().value() > 0);
                    tracing::debug!(window_handle = %handle, recovery_rectangle = ?record.recovery_rectangle, operation = "capture_recovery", "Recovery rectangle captured at management start");
                }
                record.set_placement_target(target);
                if restart_fullscreen {
                    record.pending_placement = Some(PendingPlacement::Destination);
                    record.placement_attempts = 0;
                }
                if previous_target != target {
                    tracing::debug!(window_handle = %handle, operation = "placement_target", ?previous_target, ?target, accepted = ?record.accepted_placement, ?previous_pending, pending = ?record.pending_placement, hide_attempts = record.hide_attempts, placement_attempts = record.placement_attempts, hide_by_minimizing = record.hide_by_minimizing, "Placement target changed");
                    let was_fullscreen = matches!(
                        previous_target,
                        Some(PlacementTarget::Visible {
                            mode: DisplayMode::Fullscreen,
                            ..
                        })
                    );
                    let fullscreen = matches!(
                        target,
                        Some(PlacementTarget::Visible {
                            mode: DisplayMode::Fullscreen,
                            ..
                        })
                    );
                    if was_fullscreen != fullscreen {
                        tracing::info!(window_handle = %handle, operation = "fullscreen_target", fullscreen, ?target, "Fullscreen placement transition");
                    }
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
                tracing::debug!(window_handle = %handle, operation = "native_representation", previous = ?record.presentation, ?presentation, target = ?record.placement_target, "Native representation changed");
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
            tracing::debug!(window_handle = %handle, ?command, reason = "unregistered", operation = "discrete_command", "Core command rejected");
            return;
        }
        let operation = match command {
            CompositorCommand::Close(_) => "close",
            CompositorCommand::Minimize(_) => "minimize",
            CompositorCommand::Restore(_) => "restore",
        };
        tracing::debug!(window_handle = %handle, ?command, operation, source = "core_command", result = "submitting", "Submitting Core command to native server");
        match command {
            CompositorCommand::Close(handle) => {
                if let Err(failure) = self.operations.close(handle) {
                    self.window_server
                        .handle_native_failure(handle, failure, "close");
                }
            }
            CompositorCommand::Minimize(handle) => {
                if let Err(failure) = self.operations.show_cmd(handle, super::ShowCmd::Minimize) {
                    self.window_server
                        .handle_native_failure(handle, failure, "minimize");
                }
            }
            CompositorCommand::Restore(handle) => {
                if let Err(failure) = self.operations.show_cmd(handle, super::ShowCmd::Restore) {
                    self.window_server
                        .handle_native_failure(handle, failure, "restore");
                }
            }
        }
    }

    fn submit_eligible_geometry(&mut self, now: Instant) {
        // Demote topmost tiled windows before placement.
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
            .filter_map(|(handle, _)| match self.operations.is_topmost(*handle) {
                Ok(true) => Some(*handle),
                Ok(false) => None,
                Err(failure) => {
                    self.window_server
                        .handle_native_failure(*handle, failure, "is_topmost");
                    None
                }
            })
            .collect();
        for handle in demotions {
            tracing::debug!(window_handle = %handle, operation = "set_z_order", reason = "topmost_tiled_window", order = ?WindowOrder::NotTopmost, "Submitting native order correction");
            if let Err(failure) = self.operations.set_z_order(handle, WindowOrder::NotTopmost) {
                self.window_server
                    .handle_native_failure(handle, failure, "set_z_order");
            }
        }

        let logical_monitors = self.logical.as_ref().map(|l| l.monitors.as_slice());
        let handles: Vec<WindowHandle> = self.records.keys().copied().collect();
        for handle in handles {
            let record = match self.records.get_mut(&handle) {
                Some(r) => r,
                None => continue,
            };
            if record.pending_placement.is_none() {
                continue;
            }
            if record.movement.blocks_placement()
                || (record.pending_placement == Some(PendingPlacement::Correction)
                    && record.geometry_suppressed(now))
            {
                continue;
            }
            match record.placement_target {
                Some(PlacementTarget::Hidden { .. }) => {
                    let use_minimize = record.hide_by_minimizing || record.hide_attempts >= 3;
                    if !record.hide_by_minimizing && use_minimize {
                        tracing::debug!(window_handle = %handle, operation = "hide_fallback", reason = "prospective_fourth_attempt", hide_attempts = record.hide_attempts, "Hiding will switch to native minimization");
                    }
                    let hide_attempts_before = record.hide_attempts;
                    tracing::debug!(window_handle = %handle, operation = "hide", target = ?record.placement_target, accepted = ?record.accepted_placement, hide_attempts_before, max_hide_attempts = crate::platform::native_control::MAX_HIDE_ATTEMPTS, use_minimize, suppressed_until = ?record.geometry_reports_suppressed_until, "Submitting hidden placement");
                    if use_minimize {
                        if let Err(failure) =
                            self.operations.show_cmd(handle, super::ShowCmd::Minimize)
                        {
                            self.window_server.handle_native_failure(
                                handle,
                                failure,
                                "hide_minimize",
                            );
                        }
                    } else {
                        if let Err(failure) = self.operations.move_offscreen(handle) {
                            self.window_server.handle_native_failure(
                                handle,
                                failure,
                                "move_offscreen",
                            );
                        }
                    }
                    record.hide_attempts = record.hide_attempts.saturating_add(1);
                    if use_minimize && !record.hide_by_minimizing {
                        record.hide_by_minimizing = true;
                    }
                    record.suppress_geometry_reports(now);
                    record.pending_placement = None;
                    tracing::trace!(window_handle = %handle, operation = "hide", result = "attempt_consumed", hide_attempts = record.hide_attempts, hide_by_minimizing = record.hide_by_minimizing, "Hide attempt consumed");
                }
                Some(PlacementTarget::Visible {
                    rectangle, mode, ..
                }) => {
                    let rectangle =
                        if matches!(record.presentation, NativeRepresentation::Thumbnail { .. }) {
                            PixelRect::new(
                                -32000,
                                -32000,
                                rectangle.width().value(),
                                rectangle.height().value(),
                            )
                        } else {
                            rectangle
                        };
                    if record.hide_by_minimizing
                        && let Err(failure) =
                            self.operations.show_cmd(handle, super::ShowCmd::Restore)
                    {
                        self.window_server.handle_native_failure(
                            handle,
                            failure,
                            "placement_restore",
                        );
                    }
                    let order = if mode == DisplayMode::Float {
                        WindowOrder::Topmost
                    } else {
                        WindowOrder::Unchanged
                    };
                    let landing_dpi = landing_monitor_dpi(rectangle, logical_monitors);
                    tracing::debug!(window_handle = %handle, operation = "place_window", target = ?record.placement_target, submitted_rectangle = ?rectangle, accepted = ?record.accepted_placement, pending = ?record.pending_placement, placement_attempts = record.placement_attempts, max_placement_attempts = crate::platform::native_control::MAX_PLACEMENT_ATTEMPTS, ?order, landing_dpi, suppressed_until = ?record.geometry_reports_suppressed_until, "Submitting visible placement");
                    let context = self
                        .window_server
                        .registry()
                        .borrow()
                        .placement_context(handle);
                    let result = context
                        .ok_or_else(|| {
                            super::NativeWindowFailure::Inconclusive(anyhow::anyhow!(
                                "unavailable access for {handle}"
                            ))
                        })
                        .and_then(|context| {
                            self.operations.place_window(
                                handle,
                                order,
                                rectangle,
                                landing_dpi,
                                context,
                            )
                        });
                    if let Err(failure) = result {
                        self.window_server
                            .handle_native_failure(handle, failure, "place_window");
                    }
                    record.placement_attempts = record.placement_attempts.saturating_add(1);
                    record.suppress_geometry_reports(now);
                    record.pending_placement = None;
                    tracing::trace!(window_handle = %handle, operation = "place_window", result = "attempt_consumed", placement_attempts = record.placement_attempts, pending = ?record.pending_placement, "Placement attempt consumed, native outcome requires observation");
                }
                _ => {}
            }
        }
    }

    fn check_focus_expiry(&mut self, now: Instant) {
        let deadline = match self.focus_reports_suppressed_until {
            Some(d) if now >= d => d,
            _ => return,
        };
        self.focus_reports_suppressed_until = None;
        let mut trace = dome_core::core_handle::FocusTrace::new("protection_expiry_poll", None);
        let _span = trace.span().entered();
        tracing::debug!(operation = "focus_suppression_expired", ?deadline, logical_selection = ?self.logical.as_ref().and_then(|state| state.selected_window), native_focus = ?self.native_focus, "Reading focus after suppression");
        trace.stage("focus_read_start", None);
        let focused = self.operations.read_current_focus();
        trace.stage("focus_read_completion", focused.map(|(window, _)| window));
        if let Some((focused, process_id)) = focused {
            trace.process_id = process_id;
            let unchanged = self.native_focus == Some(focused);
            tracing::trace!(window_handle = %focused, process_id = ?trace.process_id, matches_logical_selection = self.logical.as_ref().and_then(|state| state.selected_window) == Some(focused), "Native focus observed after protection expiry");
            self.update_native_focus(Some(focused));
            let _decision = tracing::debug_span!("focus_report", window_handle = %focused, process_id = ?trace.process_id,
                logical_selection = ?self.logical.as_ref().and_then(|state| state.selected_window),
                native_focus = ?self.native_focus, deadline = ?self.focus_reports_suppressed_until).entered();
            // Apply the same membership and suppression checks as ordinary
            // FocusChanged. An accepted activation request in this clock tick
            // can install a new deadline before expiry forwarding runs.
            if !self.records.contains_key(&focused) {
                tracing::debug!(reason = "not_tracked", "Focus report rejected");
                return;
            }
            if self.is_focus_suppressed(now) {
                tracing::debug!(reason = "protection_active", "Focus report suppressed");
                return;
            }
            tracing::debug!(
                unchanged,
                reason = "not_suppressed",
                "Native focus forwarded even when unchanged"
            );
            self.core_handle
                .window_focused_with_trace(focused, false, trace);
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
                    tracing::warn!(window_handle = %window, %error, operation = "update_native_appearance", "Native appearance update rejected");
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
                tracing::debug!(window_handle = %handle, operation = "geometry_suppression_expired", target = ?record.placement_target, accepted = ?record.accepted_placement, pending = ?record.pending_placement, "Scheduling placement read after suppression");
                expired.push(*handle);
            }
        }
        expired
    }

    fn is_logically_managed(&self, id: WindowHandle) -> bool {
        self.logical
            .as_ref()
            .is_some_and(|state| state.windows.contains_key(&id))
    }

    fn release_management(&mut self, id: WindowHandle, state: &PublishedState<Physical>) {
        let Some(record) = self.records.get_mut(&id) else {
            return;
        };
        let needs_unminimize = record.hide_by_minimizing;
        let monitor_handle = record.current_monitor;
        let accepted = record
            .accepted_placement
            .map_or(PixelRect::new(0, 0, 0, 0), |p| p.rectangle());
        record.placement_target = Some(PlacementTarget::Uncontrolled {
            rectangle: accepted,
        });
        record.pending_placement = None;
        record.placement_attempts = 0;
        record.hide_attempts = 0;
        record.hide_by_minimizing = false;
        record.recovery_rectangle = None;
        record.presentation = NativeRepresentation::RealWindow;

        if !needs_unminimize || !self.window_server.contains_window(id) {
            return;
        }
        let monitor = monitor_handle
            .and_then(|handle| state.monitors.iter().find(|m| m.handle == handle))
            .or_else(|| {
                state
                    .monitors
                    .iter()
                    .find(|m| m.handle == state.focused_monitor)
            });
        let has_usable_dimensions = accepted.width().value() > 0 && accepted.height().value() > 0;
        let rectangle = monitor.filter(|_| has_usable_dimensions).map(|monitor| {
            centered_position_physical(
                monitor.system_work_area,
                accepted.width(),
                accepted.height(),
            )
        });
        tracing::debug!(window_handle = %id, operation = "management_release_restore", ?rectangle, needs_unminimize, "Submitting restoration for released window");
        if let Some(rectangle) = rectangle {
            self.operations
                .set_position(id, WindowOrder::Unchanged, rectangle);
        }
        if let Err(failure) = self.operations.show_cmd(id, super::ShowCmd::Restore) {
            self.window_server
                .handle_native_failure(id, failure, "management_release_restore");
        }
    }

    fn coverage_sample_eligible(
        &self,
        window: WindowHandle,
        native_minimized: NativeMinimization,
        rectangle: PixelRect<Physical>,
    ) -> bool {
        if native_minimized != NativeMinimization::NonMinimized
            || self
                .logical
                .as_ref()
                .and_then(|state| state.windows.get(&window))
                .is_some_and(|window| window.minimized)
            || self.records.get(&window).is_none_or(|record| {
                matches!(
                    record.placement_target,
                    Some(PlacementTarget::Hidden { .. })
                )
            })
        {
            return false;
        }
        let monitors = self
            .logical
            .as_ref()
            .map(|state| state.monitors.as_slice())
            .unwrap_or(&[]);
        matches!(
            classify_native_placement(
                native_minimized,
                Some(rectangle),
                monitors
                    .iter()
                    .map(|monitor| PixelRect::from_dimension(monitor.bounds)),
                rectangle,
            ),
            Some(PlacementObservation::Visible(_))
        )
    }

    fn observed_borderless(
        &mut self,
        window: WindowHandle,
        rectangle: PixelRect<Physical>,
        work_area: Option<PixelRect<Physical>>,
        suppressed: bool,
    ) -> (Option<bool>, Option<bool>) {
        let observed = work_area.map(|area| is_borderless_fullscreen_at(rectangle, Some(area)));
        let Some(observed) = observed else {
            return (None, None);
        };
        let Some(record) = self.records.get_mut(&window) else {
            return (Some(observed), None);
        };
        let previous = record.observed_fullscreen.replace(observed);
        // Publication can lag a hook mode call. Report the observed transition and let
        // Hub::set_fullscreen apply the authoritative attached tiling-or-float check.
        let entered = record.attributes_ready && previous == Some(false) && observed;
        let borderless = if suppressed {
            None
        } else if entered {
            Some(true)
        } else if !observed {
            Some(false)
        } else {
            None
        };
        (Some(observed), borderless)
    }

    fn start_monitor_read(&self) {
        tracing::debug!(
            operation = "read_monitors",
            "Display change triggered topology read"
        );
        let operations = self.operations.clone();
        let sender = self.monitor_result_sender.clone();
        tokio::task::spawn_local(async move {
            let result = match operations.read_monitors().await {
                Ok(result) => result,
                Err(error) => {
                    tracing::warn!(%error, operation = "read_monitors", "Monitor enumeration failed");
                    None
                }
            };
            let _ = sender.send(result);
        });
    }

    fn finish_monitor_read(
        &self,
        result: Option<(Vec<dome_core::ReportedMonitor<Physical>>, MonitorHandle)>,
    ) {
        if let Some((monitors, primary)) = result {
            tracing::debug!(
                operation = "report_monitors",
                monitor_count = monitors.len(),
                ?primary,
                "Submitting topology observation to Core"
            );
            tracing::trace!(
                operation = "report_monitors",
                ?monitors,
                "Observed monitor inventory"
            );
            self.core_handle.apply_monitors(monitors, primary);
            let windows = self.window_server.registered_windows();
            self.window_server.request_constraints(windows);
        }
    }

    /// Filter and prepare changes for Core. Unmanageable windows are rejected
    /// here on the compositor side, so Core never sees them.
    fn prepare_changes_for_core(&mut self, changes: Vec<WindowChange>) -> Vec<WindowChange> {
        let mut core_changes = Vec::new();
        for change in changes {
            match &change {
                WindowChange::Tracked { .. } | WindowChange::AttributesReady { .. } => {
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
                WindowChange::Tracked { window_id, rect } => {
                    tracing::info!(window_handle = %window_id, operation = "track_window", result = "submitting", ?rect, "Submitting tracked window to Core");
                    self.core_handle.track_window(
                        window_id,
                        dome_core::InitialWindowObservation {
                            first_sight_border_box: Some(rect),
                            metadata: dome_core::PartialWindowMetadata::default(),
                        },
                    );
                }
                WindowChange::AttributesReady {
                    window,
                    elevated,
                    borderless,
                } => {
                    tracing::info!(window_handle = %window.id, process_id = window.pid, operation = "complete_window_attributes", result = "submitting", borderless, "Submitting window attributes to Core");
                    self.core_handle.complete_window_attributes(
                        window.id,
                        dome_core::WindowAttributes {
                            metadata: Box::new(window.metadata),
                            is_fullscreen: borderless,
                            is_root: Some(window.state.is_root),
                            elevated: Some(elevated),
                            native_fullscreen: None,
                        },
                    );
                    self.core_handle
                        .set_window_constraint(window.id, window.constraints);
                }
                // Core does not track corner radius, so there is nothing to forward.
                WindowChange::CornerRadius { .. } => {}
                WindowChange::Removed(id) => {
                    tracing::info!(window_handle = %id, operation = "report_removal", result = "submitting", "Submitting window removal to Core");
                    self.core_handle.window_destroyed(id);
                }
                WindowChange::Minimized(id) => {
                    tracing::info!(window_handle = %id, operation = "report_minimization", result = "submitting", "Submitting window minimization to Core");
                    self.core_handle.window_minimized(id);
                }
                WindowChange::Focus {
                    window_id,
                    was_minimized,
                    trace,
                } => {
                    let _span = trace.span().entered();
                    tracing::debug!(window_handle = %window_id, operation = "report_focus", was_minimized, result = "submitting", "Submitting focus to Core");
                    self.core_handle
                        .window_focused_with_trace(window_id, was_minimized, trace);
                }
                WindowChange::Movement {
                    window_id,
                    unminimized,
                    borderless,
                    constraints,
                } => {
                    if unminimized {
                        tracing::info!(window_handle = %window_id, operation = "report_restoration", result = "submitting", "Submitting restoration to Core");
                    }
                    tracing::trace!(window_handle = %window_id, operation = "report_movement", unminimized, ?borderless, ?constraints, result = "submitting", "Submitting movement to Core");
                    self.core_handle
                        .window_moved(window_id, unminimized, borderless, constraints);
                    if let Some(is_fullscreen) = borderless {
                        self.core_handle
                            .set_window_fullscreen_observation(window_id, is_fullscreen);
                    }
                }
                WindowChange::FullscreenObservation {
                    window_id,
                    observed_fullscreen,
                } => {
                    self.core_handle
                        .set_window_fullscreen_observation(window_id, observed_fullscreen);
                }
                WindowChange::Title { window_id, title } => {
                    self.core_handle.set_window_title(window_id, title);
                }
                WindowChange::Constraints {
                    window_id,
                    constraints,
                } => {
                    tracing::debug!(window_handle = %window_id, operation = "report_constraints", ?constraints, result = "submitting", "Submitting constraints to Core");
                    self.core_handle
                        .set_window_constraint(window_id, constraints);
                }
            }
        }
    }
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
        WindowNotification::Tracked { .. } => None,
        WindowNotification::ImmediateMovementObserved(observation) => observation.monitor,
        WindowNotification::WindowObserved { monitor, .. }
        | WindowNotification::PlacementChanged {
            placement: Some(super::observations::PlacementObservation::Visible { monitor, .. }),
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
