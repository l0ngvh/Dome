use super::compositor::Compositor;
use super::{AppObservation, ObservationInput, WindowNotification, WindowObservation};
use crate::platform::native_control::NativeMinimization;
use dome_core::{Dimension, FractionalLength, LimitObservation, Logical, PixelRect, WindowHandle};
use std::collections::{HashMap, HashSet};
use tokio::time::Instant;

pub(super) enum WindowChange {
    Tracked {
        window_id: WindowHandle,
        first_sight_border_box: Option<PixelRect<Logical>>,
        title: Option<String>,
    },
    AttributesReady {
        window: WindowObservation,
        is_fullscreen: bool,
    },
    CornerRadius {
        window_id: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    },
    Removed(WindowHandle),
    Minimized(WindowHandle),
    EnteredNativeFullscreen {
        window_id: WindowHandle,
        was_minimized: bool,
    },
    ExitedNativeFullscreen(WindowHandle),
    Constraint {
        window_id: WindowHandle,
        constraint: LimitObservation<Logical>,
    },
    Title {
        window_id: WindowHandle,
        title: String,
    },
    Role {
        window_id: WindowHandle,
        role: dome_core::AttributeValue<String>,
        subrole: dome_core::AttributeValue<String>,
    },
    FullscreenObservation {
        window_id: WindowHandle,
        is_fullscreen: bool,
    },
    Focus(WindowHandle, dome_core::core_handle::FocusTrace),
    Restored(WindowHandle),
}

impl Compositor {
    pub(super) fn reconcile(
        &mut self,
        notification: WindowNotification,
        now: Instant,
    ) -> Vec<WindowChange> {
        let mut changes = Vec::new();
        match notification {
            WindowNotification::Tracked(track) => {
                if track.pid as u32 == std::process::id() {
                    tracing::debug!(window_handle = %track.id, process_id = track.pid, reason = "own_process", "Window tracking rejected");
                    let _ = self.window_server.forget_window(track.id);
                    return changes;
                }
                if self.window_server.process_id(track.id) != Some(track.pid) {
                    return changes;
                }
                changes.push(WindowChange::Tracked {
                    window_id: track.id,
                    first_sight_border_box: track.first_sight_border_box,
                    title: track.title,
                });
            }
            WindowNotification::AttributesReady(window) => {
                if self.window_server.process_id(window.id) != Some(window.pid) {
                    return changes;
                }
                let rect = window.rect.filter(|rect| !rect.is_empty());
                if let Some(rect) = rect
                    && !self.controls.contains_key(&window.id)
                {
                    let radius = window
                        .corner_radius
                        .unwrap_or(crate::platform::macos::accessibility::FALLBACK_CORNER_RADIUS);
                    self.install_control(window.id, window.pid, rect, radius);
                }
                let is_fullscreen = self.observed_fullscreen(rect, window.native_fullscreen);
                changes.push(WindowChange::AttributesReady {
                    window,
                    is_fullscreen,
                });
            }

            WindowNotification::ImmediateMovementObserved(ref observation) => {
                let id = observation.id;
                tracing::trace!(window_handle = %id, process_id = observation.pid, source_event = "immediate_movement_observed", observed_rectangle = ?observation.rect, minimized = ?observation.minimized, native_fullscreen = ?observation.native_fullscreen, "Native movement observation received");
                if self.window_server.process_id(id) != Some(observation.pid) {
                    return changes;
                }
                changes.push(WindowChange::FullscreenObservation {
                    window_id: id,
                    is_fullscreen: self
                        .observed_fullscreen(observation.rect, observation.native_fullscreen),
                });
                if !self.is_logically_managed(id) || !self.controls.contains_key(&id) {
                    return changes;
                }
                if self.controls.get(&id).map(|c| c.process_id) != Some(observation.pid) {
                    tracing::debug!(window_handle = %id, process_id = observation.pid, expected_process_id = ?self.controls.get(&id).map(|c| c.process_id), reason = "owner_mismatch", "Movement observation rejected");
                    return changes;
                }
                let native_minimized = match observation.minimized {
                    Some(true) => NativeMinimization::Minimized,
                    Some(false) => NativeMinimization::NonMinimized,
                    None => NativeMinimization::Unknown,
                };
                let visible_geometry = observation.rect.filter(|r| !r.is_empty());
                let input = self.accept_observation(
                    &notification,
                    id,
                    native_minimized,
                    visible_geometry,
                    observation.read_started_at,
                    now,
                );
                match input {
                    Some(ObservationInput::Minimization) => {
                        changes.push(WindowChange::Minimized(id));
                    }
                    Some(ObservationInput::Restoration(_rect)) => {
                        if let Some(radius) = observation.corner_radius {
                            changes.push(WindowChange::CornerRadius {
                                window_id: id,
                                corner_radius: radius,
                            });
                        }
                        changes.push(WindowChange::Restored(id));
                    }
                    Some(ObservationInput::AcceptedVisible { rectangle, .. }) => {
                        if let Some(radius) = observation.corner_radius {
                            changes.push(WindowChange::CornerRadius {
                                window_id: id,
                                corner_radius: radius,
                            });
                        }
                        let native_fullscreen = observation.native_fullscreen == Some(true);
                        changes.push(WindowChange::FullscreenObservation {
                            window_id: id,
                            is_fullscreen: self.observed_fullscreen(
                                Some(rectangle),
                                observation.native_fullscreen,
                            ),
                        });
                        if let Some(control) = self.controls.get(&id)
                            && native_fullscreen
                            && !control.native_fullscreen
                            && let Some(control) = self.controls.get_mut(&id)
                        {
                            changes.push(WindowChange::EnteredNativeFullscreen {
                                window_id: id,
                                was_minimized: control.enter_native_fullscreen(),
                            });
                        }
                    }
                    None => {}
                }
            }
            WindowNotification::Title { id, title } => {
                if self.window_server.contains_window(id)
                    && let Some(title) = title
                {
                    changes.push(WindowChange::Title {
                        window_id: id,
                        title,
                    });
                }
            }
            WindowNotification::AppWindows(ref app) => {
                self.window_server.observe_inventory_attributes(app);
                let read_started_at = app.read_started_at;
                let tracked = self.tracked_windows(Some(app.pid));
                self.apply_inventory(
                    &notification,
                    compare_inventory(app, &tracked),
                    read_started_at,
                    now,
                    &mut changes,
                );
            }
            WindowNotification::PostMovementGeometryObserved { ref app } => {
                let read_started_at = app.read_started_at;
                let tracked = self.tracked_windows(Some(app.pid));
                for (&id, window) in &app.requested {
                    if !tracked.contains_key(&id)
                        || !window.valid
                        || (!window.minimized.unwrap_or(false)
                            && window.native_fullscreen != Some(false))
                    {
                        continue;
                    }
                    let native_minimized = if window.minimized.unwrap_or(false) {
                        NativeMinimization::Minimized
                    } else {
                        NativeMinimization::NonMinimized
                    };
                    let input = self.accept_observation(
                        &notification,
                        id,
                        native_minimized,
                        window.rect,
                        read_started_at,
                        now,
                    );
                    match input {
                        Some(ObservationInput::AcceptedVisible {
                            rectangle,
                            constraint,
                        }) => {
                            if let Some(radius) = window.corner_radius {
                                changes.push(WindowChange::CornerRadius {
                                    window_id: id,
                                    corner_radius: radius,
                                });
                            }
                            let native_fullscreen =
                                self.controls.get(&id).is_some_and(|c| c.native_fullscreen);
                            changes.push(WindowChange::FullscreenObservation {
                                window_id: id,
                                is_fullscreen: self
                                    .observed_fullscreen(Some(rectangle), Some(native_fullscreen)),
                            });
                            let constraints_changed = if let Some(constraint) = constraint {
                                let changed = self.fullscreen_constraints_changed(id, constraint);
                                changes.push(WindowChange::Constraint {
                                    window_id: id,
                                    constraint,
                                });
                                changed
                            } else {
                                false
                            };
                            self.reconcile_settled_fullscreen(
                                id,
                                rectangle,
                                constraints_changed,
                                now,
                            );
                        }
                        Some(ObservationInput::Restoration(_rect)) => {
                            changes.push(WindowChange::Restored(id));
                        }
                        Some(ObservationInput::Minimization) => {
                            changes.push(WindowChange::Minimized(id));
                        }
                        _ => {}
                    }
                }
            }
            WindowNotification::AllWindows(ref system) => {
                for &pid in system.terminated_pids.iter().chain(&system.hidden_pids) {
                    self.remove_app(pid, &mut changes);
                }
                for app in &system.apps {
                    self.window_server.observe_inventory_attributes(app);
                    let tracked = self.tracked_windows(Some(app.pid));
                    self.apply_inventory(
                        &notification,
                        compare_inventory(app, &tracked),
                        app.read_started_at,
                        now,
                        &mut changes,
                    );
                }
            }
            WindowNotification::Focus {
                id,
                minimized,
                trace,
            } => {
                if self.window_server.process_id(id) != trace.process_id.map(|pid| pid as i32)
                    && trace.process_id.is_some()
                {
                    return changes;
                }
                if !self.window_server.contains_window(id) {
                    return changes;
                }
                let _span = trace.span().entered();
                let unchanged = self.native_focus == Some(id);
                let _decision = tracing::debug_span!("focus_report", window_handle = %id,
                    logical_selection = ?self.logical.as_ref().and_then(|state| state.selected_window),
                    native_focus = %id, previous_native_focus = ?self.native_focus,
                    deadline = ?self.focus_reports_suppressed_until).entered();
                tracing::trace!(stage = "compositor_delivery", origin = trace.origin, process_id = ?trace.process_id,
                    window_handle = %id, started_at = ?trace.started_at, minimized,
                    matches_logical_selection = self.logical.as_ref().and_then(|state| state.selected_window) == Some(id),
                    elapsed_ms = trace.started_at.elapsed().as_secs_f64() * 1000.0, "Native focus observation received");
                if !minimized {
                    self.update_native_focus(Some(id));
                    if !self.is_focus_suppressed(now) {
                        tracing::debug!(
                            unchanged,
                            reason = "not_suppressed",
                            "Native focus forwarded even when unchanged"
                        );
                        changes.push(WindowChange::Focus(id, trace));
                    } else {
                        tracing::debug!(
                            reason = "protection_active",
                            "Native focus report suppressed"
                        );
                    }
                } else {
                    tracing::debug!(reason = "minimized", "Native focus report suppressed");
                }
            }
            WindowNotification::NativeFullscreen(ref focused) => {
                let id = focused.id;
                tracing::trace!(window_handle = %id, process_id = focused.pid, native_fullscreen = ?focused.is_native_fullscreen, position = ?focused.position, size = ?focused.size, "Native fullscreen observation received");
                if self.window_server.process_id(id) != Some(focused.pid) {
                    return changes;
                }
                let rectangle = match (focused.position, focused.size) {
                    (Some(position), Some(size)) => Some(PixelRect::from_dimension(
                        Dimension::new(position.0, position.1, size.0, size.1),
                    )),
                    _ => None,
                };
                changes.push(WindowChange::FullscreenObservation {
                    window_id: id,
                    is_fullscreen: self
                        .observed_fullscreen(rectangle, focused.is_native_fullscreen),
                });
                if !self.is_logically_managed(id) || !self.controls.contains_key(&id) {
                } else if focused.is_native_fullscreen == Some(true) {
                    let logically_minimized = self
                        .logical
                        .as_ref()
                        .and_then(|s| s.windows.get(&id))
                        .is_some_and(|w| w.minimized);
                    if logically_minimized {
                        if let Some(control) = self.controls.get(&id) {
                            let requested: Vec<WindowHandle> =
                                self.controls.keys().copied().collect();
                            self.window_server.request_app_windows(
                                control.process_id,
                                requested,
                                now,
                            );
                        }
                    } else {
                        self.apply_inventory(
                            &notification,
                            [InventoryChange::EnteredNativeFullscreen(id)],
                            now,
                            now,
                            &mut changes,
                        );
                    }
                } else if focused.is_native_fullscreen == Some(false)
                    && let (Some(position), Some(size)) = (focused.position, focused.size)
                {
                    let rect = PixelRect::from_dimension(Dimension::new(
                        position.0, position.1, size.0, size.1,
                    ));
                    self.accept_observation(
                        &notification,
                        id,
                        NativeMinimization::Unknown,
                        Some(rect),
                        focused.read_started_at,
                        now,
                    );
                    if self.controls.get(&id).is_some_and(|c| c.native_fullscreen) {
                        if let Some(control) = self.controls.get_mut(&id) {
                            control.exit_native_fullscreen();
                        }
                        changes.push(WindowChange::ExitedNativeFullscreen(id));
                    }
                }
            }
            WindowNotification::AppRemoved { pid } => self.remove_app(pid, &mut changes),
            WindowNotification::WindowRemoved(id) => {
                self.remove_control(id);
                let _ = self.window_server.forget_window(id);
                changes.push(WindowChange::Removed(id));
            }
            WindowNotification::MovementStarted { pid } => {
                self.set_movement_blocking_for_process(pid, true, now);
            }
            WindowNotification::MovementStopped { pid } => {
                self.set_movement_blocking_for_process(pid, false, now);
            }
            WindowNotification::BorderSample(_) => {}
        }
        for change in &changes {
            if let WindowChange::CornerRadius {
                window_id,
                corner_radius,
            } = change
            {
                if self
                    .logical
                    .as_ref()
                    .and_then(|state| state.windows.get(window_id))
                    .is_some_and(|window| window.minimized)
                {
                    continue;
                }
                if let Some(control) = self.controls.get_mut(window_id) {
                    if control.native_minimized {
                        continue;
                    }
                    control.corner_radius = *corner_radius;
                    self.send_presentation_for_control(*window_id);
                }
            }
        }
        changes
    }

    fn observed_fullscreen(
        &self,
        rect: Option<PixelRect<Logical>>,
        native_fullscreen: Option<bool>,
    ) -> bool {
        native_fullscreen == Some(true)
            || rect
                .filter(|rect| !rect.is_empty())
                .is_some_and(|rect| is_borderless_fullscreen_at(&self.published_monitors(), rect))
    }

    fn tracked_windows(&self, pid: Option<i32>) -> HashMap<WindowHandle, TrackedWindow> {
        self.window_server
            .tracked_processes()
            .into_iter()
            .filter(|(_, process_id)| pid.is_none_or(|pid| *process_id == pid))
            .map(|(id, process_id)| {
                let control = self.controls.get(&id);
                (
                    id,
                    TrackedWindow {
                        process_id,
                        native_minimized: control.is_some_and(|control| control.native_minimized),
                        native_fullscreen: control.is_some_and(|control| control.native_fullscreen),
                    },
                )
            })
            .collect()
    }

    fn remove_tracked(&mut self, id: WindowHandle, changes: &mut Vec<WindowChange>) {
        self.remove_control(id);
        let _ = self.window_server.forget_window(id);
        if !changes
            .iter()
            .any(|change| matches!(change, WindowChange::Removed(removed) if *removed == id))
        {
            changes.push(WindowChange::Removed(id));
        }
    }

    fn remove_app(&mut self, pid: i32, changes: &mut Vec<WindowChange>) {
        tracing::debug!(
            process_id = pid,
            reason = "application_removed_or_hidden",
            "Removing application windows from compositor"
        );
        let ids: Vec<_> = self
            .window_server
            .tracked_processes()
            .into_iter()
            .filter_map(|(id, process_id)| (process_id == pid).then_some(id))
            .collect();
        for id in ids {
            self.remove_tracked(id, changes);
        }
    }

    fn apply_inventory(
        &mut self,
        notification: &WindowNotification,
        inventory: impl IntoIterator<Item = InventoryChange>,
        read_started_at: Instant,
        now: Instant,
        changes: &mut Vec<WindowChange>,
    ) {
        for change in inventory {
            let still_tracked = |id: WindowHandle| {
                self.window_server.contains_window(id)
                    && !changes.iter().any(
                        |change| matches!(change, WindowChange::Removed(removed) if *removed == id),
                    )
            };
            match change {
                InventoryChange::Refreshed {
                    window_id,
                    corner_radius,
                } => {
                    if still_tracked(window_id)
                        && let Some(corner_radius) = corner_radius
                    {
                        changes.push(WindowChange::CornerRadius {
                            window_id,
                            corner_radius,
                        });
                    }
                }
                InventoryChange::Removed(id) => {
                    if still_tracked(id) {
                        self.remove_control(id);
                        let _ = self.window_server.forget_window(id);
                        changes.push(WindowChange::Removed(id));
                    }
                }
                InventoryChange::Minimized(id) => {
                    if still_tracked(id) {
                        let input = self.accept_observation(
                            notification,
                            id,
                            NativeMinimization::Minimized,
                            None,
                            read_started_at,
                            now,
                        );
                        if matches!(input, Some(ObservationInput::Minimization)) {
                            changes.push(WindowChange::Minimized(id));
                        }
                    }
                }
                InventoryChange::Restored { window_id, rect } => {
                    if still_tracked(window_id) {
                        let input = self.accept_observation(
                            notification,
                            window_id,
                            NativeMinimization::NonMinimized,
                            Some(rect),
                            read_started_at,
                            now,
                        );
                        match input {
                            Some(ObservationInput::AcceptedVisible {
                                rectangle,
                                constraint,
                            }) => {
                                let native_fullscreen = self
                                    .controls
                                    .get(&window_id)
                                    .is_some_and(|c| c.native_fullscreen);
                                changes.push(WindowChange::FullscreenObservation {
                                    window_id,
                                    is_fullscreen: self.observed_fullscreen(
                                        Some(rectangle),
                                        Some(native_fullscreen),
                                    ),
                                });
                                let constraints_changed = if let Some(constraint) = constraint {
                                    let changed =
                                        self.fullscreen_constraints_changed(window_id, constraint);
                                    changes.push(WindowChange::Constraint {
                                        window_id,
                                        constraint,
                                    });
                                    changed
                                } else {
                                    false
                                };
                                self.reconcile_settled_fullscreen(
                                    window_id,
                                    rectangle,
                                    constraints_changed,
                                    now,
                                );
                            }
                            Some(ObservationInput::Restoration(_rect)) => {
                                changes.push(WindowChange::Restored(window_id));
                            }
                            _ => {}
                        }
                    }
                }
                InventoryChange::FullscreenObserved {
                    window_id,
                    rect,
                    native_fullscreen,
                } => {
                    if still_tracked(window_id) {
                        changes.push(WindowChange::FullscreenObservation {
                            window_id,
                            is_fullscreen: self.observed_fullscreen(rect, native_fullscreen),
                        });
                    }
                }
                InventoryChange::Role {
                    window_id,
                    role,
                    subrole,
                } => {
                    if still_tracked(window_id) {
                        let role = role.into_attribute_value();
                        let subrole = subrole.into_attribute_value();
                        if let (Some(role), Some(subrole)) = (role, subrole) {
                            changes.push(WindowChange::Role {
                                window_id,
                                role,
                                subrole,
                            });
                        }
                    }
                }
                InventoryChange::Observed {
                    window_id,
                    minimized,
                    rect,
                } => {
                    if still_tracked(window_id) {
                        let native_minimized = if minimized {
                            NativeMinimization::Minimized
                        } else {
                            NativeMinimization::NonMinimized
                        };
                        let input = self.accept_observation(
                            notification,
                            window_id,
                            native_minimized,
                            rect,
                            read_started_at,
                            now,
                        );
                        match input {
                            Some(ObservationInput::AcceptedVisible {
                                rectangle,
                                constraint,
                            }) => {
                                let native_fullscreen = self
                                    .controls
                                    .get(&window_id)
                                    .is_some_and(|c| c.native_fullscreen);
                                changes.push(WindowChange::FullscreenObservation {
                                    window_id,
                                    is_fullscreen: self.observed_fullscreen(
                                        Some(rectangle),
                                        Some(native_fullscreen),
                                    ),
                                });
                                let constraints_changed = if let Some(constraint) = constraint {
                                    let changed =
                                        self.fullscreen_constraints_changed(window_id, constraint);
                                    changes.push(WindowChange::Constraint {
                                        window_id,
                                        constraint,
                                    });
                                    changed
                                } else {
                                    false
                                };
                                self.reconcile_settled_fullscreen(
                                    window_id,
                                    rectangle,
                                    constraints_changed,
                                    now,
                                );
                            }
                            Some(ObservationInput::Minimization) => {
                                changes.push(WindowChange::Minimized(window_id));
                            }
                            Some(ObservationInput::Restoration(_)) => {
                                changes.push(WindowChange::Restored(window_id));
                            }
                            None => {}
                        }
                    }
                }
                InventoryChange::EnteredNativeFullscreen(id) => {
                    if still_tracked(id)
                        && let Some(control) = self.controls.get_mut(&id)
                    {
                        changes.push(WindowChange::EnteredNativeFullscreen {
                            window_id: id,
                            was_minimized: control.enter_native_fullscreen(),
                        });
                    }
                }
                InventoryChange::ExitedNativeFullscreen {
                    window_id,
                    corner_radius,
                } => {
                    if still_tracked(window_id)
                        && self
                            .controls
                            .get(&window_id)
                            .is_some_and(|c| c.native_fullscreen)
                    {
                        if let Some(corner_radius) = corner_radius {
                            changes.push(WindowChange::CornerRadius {
                                window_id,
                                corner_radius,
                            });
                        }
                        if let Some(control) = self.controls.get_mut(&window_id) {
                            control.exit_native_fullscreen();
                        }
                        changes.push(WindowChange::ExitedNativeFullscreen(window_id));
                    }
                }
            }
        }
    }
}

fn is_borderless_fullscreen_at(
    monitors: &[dome_core::ReportedMonitor<Logical>],
    rect: PixelRect<Logical>,
) -> bool {
    let point = Dimension::new(
        dome_core::FractionalCoordinate::from_pixels(rect.x()),
        dome_core::FractionalCoordinate::from_pixels(rect.y()),
        FractionalLength::new(1.0),
        FractionalLength::new(1.0),
    );
    find_closest_monitor(monitors, point).is_some_and(|monitor| {
        let area = monitor.work_area;
        let tolerance = dome_core::Length::new(2);
        rect.x() <= area.x() + tolerance
            && rect.y() <= area.y() + tolerance
            && rect.right() >= area.right() - tolerance
            && rect.bottom() >= area.bottom() - tolerance
    })
}

struct TrackedWindow {
    process_id: i32,
    native_minimized: bool,
    native_fullscreen: bool,
}

enum InventoryChange {
    Refreshed {
        window_id: WindowHandle,
        corner_radius: Option<FractionalLength<Logical>>,
    },
    Removed(WindowHandle),
    Minimized(WindowHandle),
    Restored {
        window_id: WindowHandle,
        rect: PixelRect<Logical>,
    },
    FullscreenObserved {
        window_id: WindowHandle,
        rect: Option<PixelRect<Logical>>,
        native_fullscreen: Option<bool>,
    },
    Role {
        window_id: WindowHandle,
        role: super::AttributeOutcome<String>,
        subrole: super::AttributeOutcome<String>,
    },
    Observed {
        window_id: WindowHandle,
        minimized: bool,
        rect: Option<PixelRect<Logical>>,
    },
    EnteredNativeFullscreen(WindowHandle),
    ExitedNativeFullscreen {
        window_id: WindowHandle,
        corner_radius: Option<FractionalLength<Logical>>,
    },
}

fn compare_inventory(
    app: &AppObservation,
    tracked: &HashMap<WindowHandle, TrackedWindow>,
) -> Vec<InventoryChange> {
    let listed: HashSet<_> = app.listed.iter().map(|window| window.id).collect();
    let mut refresh = HashSet::new();
    let mut removed = Vec::new();
    let mut minimized = Vec::new();
    let mut fullscreen_observed = Vec::new();
    let mut entered = Vec::new();
    let mut exited = Vec::new();
    let mut roles = Vec::new();
    let mut observed = Vec::new();
    for (&id, entry) in tracked.iter().filter(|(id, entry)| {
        entry.process_id == app.pid && (app.requested_ids.contains(id) || listed.contains(id))
    }) {
        let Some(window) = app.requested.get(&id) else {
            if listed.contains(&id) {
                refresh.insert(id);
            } else {
                tracing::debug!(window_handle = %id, process_id = app.pid, reason = "missing_requested_and_listed_observation", "Inventory classified removal");
                removed.push(InventoryChange::Removed(id));
            }
            continue;
        };
        if !window.valid {
            if listed.contains(&id) {
                refresh.insert(id);
            } else {
                tracing::debug!(window_handle = %id, process_id = app.pid, reason = "invalid_requested_and_missing_listed_observation", "Inventory classified removal");
                removed.push(InventoryChange::Removed(id));
            }
            continue;
        }
        roles.push(InventoryChange::Role {
            window_id: id,
            role: window.role.clone(),
            subrole: window.subrole.clone(),
        });
        if window.minimized.unwrap_or(false) {
            minimized.push(InventoryChange::Minimized(id));
            continue;
        }
        fullscreen_observed.push(InventoryChange::FullscreenObserved {
            window_id: id,
            rect: window.rect,
            native_fullscreen: window.native_fullscreen,
        });
        if entry.native_minimized {
            if !window.minimized.unwrap_or(false)
                && let Some(rect) = window.rect
            {
                tracing::debug!(window_handle = %id, process_id = app.pid, observed_rectangle = ?rect, reason = "inventory_non_minimized", "Inventory classified restoration");
                minimized.push(InventoryChange::Restored {
                    window_id: id,
                    rect,
                });
            }
            continue;
        }
        if !entry.native_fullscreen && window.native_fullscreen == Some(true) {
            tracing::debug!(window_handle = %id, process_id = app.pid, native_fullscreen = ?window.native_fullscreen, "Inventory classified native fullscreen entry");
            entered.push(InventoryChange::EnteredNativeFullscreen(id));
        } else if entry.native_fullscreen
            && window.native_fullscreen == Some(false)
            && let Some(rect) = window.rect
        {
            tracing::debug!(window_handle = %id, process_id = app.pid, observed_rectangle = ?rect, "Inventory classified native fullscreen exit");
            exited.push(InventoryChange::ExitedNativeFullscreen {
                window_id: id,
                corner_radius: window.corner_radius,
            });
        } else if !entry.native_fullscreen && window.native_fullscreen != Some(true) {
            observed.push(InventoryChange::Observed {
                window_id: id,
                minimized: window.minimized.unwrap_or(false),
                rect: window.rect,
            });
        }
    }
    let mut refreshed = Vec::new();
    for window in &app.listed {
        let id = window.id;
        if refresh.contains(&id) {
            refreshed.push(InventoryChange::Refreshed {
                window_id: id,
                corner_radius: window.corner_radius,
            });
        }
    }
    refreshed
        .into_iter()
        .chain(removed)
        .chain(fullscreen_observed)
        .chain(roles)
        .chain(minimized)
        .chain(entered)
        .chain(exited)
        .chain(observed)
        .collect()
}

fn find_closest_monitor(
    monitors: &[dome_core::ReportedMonitor<Logical>],
    dimension: Dimension<Logical>,
) -> Option<&dome_core::ReportedMonitor<Logical>> {
    let mut best: Option<(&dome_core::ReportedMonitor<Logical>, f64)> = None;
    for monitor in monitors {
        let bounds = monitor.bounds;
        let width = ((dimension.x + dimension.width)
            .value()
            .min((bounds.x + bounds.width).value())
            - dimension.x.value().max(bounds.x.value()))
        .max(0.0);
        let height = ((dimension.y + dimension.height)
            .value()
            .min((bounds.y + bounds.height).value())
            - dimension.y.value().max(bounds.y.value()))
        .max(0.0);
        let area = width * height;
        if area > 0.0 && best.is_none_or(|(_, previous)| area > previous) {
            best = Some((monitor, area));
        }
    }
    best.map(|(monitor, _)| monitor)
}
