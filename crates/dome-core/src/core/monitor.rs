use tokio::time::Instant;

use super::allocator::{Allocator, Node, NodeId};
use super::hub::{FocusAuthority, Hub, SwitchProtection};
use super::node::{Dimension, Length, MonitorId, PixelRect, WorkspaceId};
use crate::config::lua::deserializer::{FromLuaValue, LoadContext, as_table};
use crate::publication::Attachment;

/// What a platform reconcile reports for one monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportedMonitor<U> {
    pub handle: crate::MonitorHandle,
    pub device_name: String,
    pub bounds: Dimension<U>,
    pub work_area: PixelRect<U>,
    /// Observed physical pixels per logical point, finite and positive when present.
    pub scale: Option<f64>,
    pub cg_display_id: Option<u32>,
    pub gdi_device: Option<String>,
}

use crate::geometry::ReservedArea;

impl FromLuaValue for ReservedArea {
    fn from_lua_value(value: &mlua::Value, cx: &mut LoadContext) -> mlua::Result<Self> {
        let table = as_table(value, "a table of insets")?;
        Ok(ReservedArea {
            top: cx.field_or_else(table, "top", || Length::ZERO),
            bottom: cx.field_or_else(table, "bottom", || Length::ZERO),
            left: cx.field_or_else(table, "left", || Length::ZERO),
            right: cx.field_or_else(table, "right", || Length::ZERO),
        })
    }
}

/// Selects a monitor by direction from the focused one, or by its stable unique
/// name. The core counterpart to the wire `MonitorTarget`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MonitorSelector {
    Up,
    Down,
    Left,
    Right,
    Name(String),
}

impl From<&crate::action::MonitorTarget> for MonitorSelector {
    fn from(target: &crate::action::MonitorTarget) -> Self {
        use crate::action::MonitorTarget;

        match target {
            MonitorTarget::Up => Self::Up,
            MonitorTarget::Down => Self::Down,
            MonitorTarget::Left => Self::Left,
            MonitorTarget::Right => Self::Right,
            MonitorTarget::Name(name) => Self::Name(name.clone()),
        }
    }
}

impl<U: crate::UnitKind> Hub<U> {
    /// Applies a complete, nonempty snapshot of distinct monitor handles.
    /// `primary` must identify a monitor in the snapshot. Invalid runtime
    /// input is logged and leaves the prior topology untouched.
    pub(crate) fn apply_monitors(
        &mut self,
        monitors: Vec<ReportedMonitor<U>>,
        primary: crate::MonitorHandle,
        now: Instant,
    ) {
        if let Err(reason) = validate_runtime_monitors(&monitors, primary) {
            tracing::warn!(operation = "apply_monitors", monitor_handle = %primary, reason, "Core monitor batch rejected");
            return;
        }
        let old_geometry: Vec<_> = self
            .access
            .monitors
            .sorted_ids()
            .into_iter()
            .map(|id| {
                let m = self.access.monitors.get(id);
                (m.handle, m.bounds, m.system_work_area, m.scale)
            })
            .collect();
        let monitors: Vec<_> = monitors
            .into_iter()
            .map(|reported| {
                let id = self
                    .monitor_id(reported.handle)
                    .unwrap_or_else(|| self.access.monitors.reserve());
                (id, reported)
            })
            .collect();
        let new_geometry: Vec<_> = monitors
            .iter()
            .map(|(_, r)| (r.handle, r.bounds, r.work_area, r.scale))
            .collect();
        let primary_id = monitors
            .iter()
            .find(|(_, r)| r.handle == primary)
            .expect("validated primary handle")
            .0;
        let inputs = NamedMonitor::derive_names(monitors);
        let reserved_areas: Vec<_> = self
            .access
            .monitors
            .sorted_ids()
            .into_iter()
            .map(|id| (id, self.access.monitors.get(id).reserved_area))
            .collect();
        let previous_primary = self.access.primary_monitor;
        if primary_id != previous_primary {
            tracing::info!(prior_monitor_handle = %self.access.monitors.get(previous_primary).handle, monitor_handle = %primary, operation = "apply_monitors", "Core primary monitor changed");
            let focused_primary = self.access.focused_monitor() == previous_primary;
            if self.access.monitors.contains(primary_id) {
                self.remove_monitor(primary_id, now);
            }
            let carried = self.access.monitors.get(previous_primary).clone();
            self.access.monitors.delete(previous_primary);
            self.access.monitors.insert(primary_id, carried);
            for id in self.access.workspaces.sorted_ids() {
                let workspace = self.access.workspaces.get_mut(id);
                if workspace.monitor == previous_primary {
                    workspace.monitor = primary_id;
                }
            }
            if focused_primary {
                // The carried monitor keeps its active workspace, so the
                // selection does not change. The old identity is gone, so it
                // cannot be read for a comparison either.
                self.set_focused_monitor_context(primary_id, SwitchProtection::Never);
            }
            self.access.primary_monitor = primary_id;
        }
        for id in self.access.monitors.sorted_ids() {
            if !inputs.iter().any(|input| input.id == id) {
                self.remove_monitor(id, now);
            }
        }
        let geometry_changed = {
            let mut old_sorted = old_geometry;
            let mut new_sorted = new_geometry;
            old_sorted.sort_by_key(|(h, _, _, _)| *h);
            new_sorted.sort_by_key(|(h, _, _, _)| *h);
            old_sorted.len() != new_sorted.len()
                || old_sorted.iter().zip(new_sorted.iter()).any(
                    |((oh, ob, ow, os), (nh, nb, nw, ns))| {
                        oh != nh || ob != nb || ow != nw || !scale_eq(*os, *ns)
                    },
                )
        };
        let mut added = Vec::new();
        for input in inputs {
            let reserved_area = reserved_areas
                .iter()
                .find(|(id, _)| *id == input.id)
                .map(|(_, area)| *area)
                .unwrap_or(ReservedArea::ZERO);
            if self.access.monitors.contains(input.id) {
                let monitor = self.access.monitors.get_mut(input.id);
                if monitor.bounds != input.reported.bounds
                    || monitor.system_work_area != input.reported.work_area
                    || !scale_eq(monitor.scale, input.reported.scale)
                {
                    tracing::debug!(operation = "apply_monitors", monitor_handle = %input.reported.handle,
                        prior_bounds = ?monitor.bounds, bounds = ?input.reported.bounds,
                        prior_work_area = ?monitor.system_work_area, work_area = ?input.reported.work_area,
                        prior_scale = ?monitor.scale, scale = ?input.reported.scale,
                        "Core monitor geometry changed");
                }
                monitor.handle = input.reported.handle;
                monitor.device_name = input.reported.device_name;
                monitor.unique_name = input.unique_name;
                monitor.cg_display_id = input.reported.cg_display_id;
                monitor.gdi_device = input.reported.gdi_device;
                monitor.bounds = input.reported.bounds;
                monitor.system_work_area = input.reported.work_area;
                monitor.scale = input.reported.scale;
                monitor.reserved_area = reserved_area;
                monitor.work_area =
                    reserved_area.subtract_from(monitor.system_work_area, monitor.layout_scale());
                if geometry_changed {
                    self.compute_monitor_placements(input.id);
                }
            } else {
                self.insert_monitor(input.id, input.reported, input.unique_name, reserved_area);
                added.push(input.id);
            }
        }
        for id in added {
            self.initialize_monitor_workspaces(id, SwitchProtection::OnSelectionChange(now));
        }
        self.create_named_workspaces();
        if geometry_changed {
            tracing::debug!(
                operation = "apply_monitors",
                reason = "geometry_changed",
                "Core learned window limits cleared"
            );
            self.clear_learned_limits();
        }
    }

    pub(crate) fn apply_reserved_areas(
        &mut self,
        reserved_areas: Vec<(String, ReservedArea)>,
    ) -> bool {
        if !self.reserved_areas_are_current(&reserved_areas) {
            return false;
        }
        for id in self.access.monitors.sorted_ids() {
            let monitor = self.access.monitors.get_mut(id);
            let reserved_area = reserved_areas
                .iter()
                .find(|(name, _)| *name == monitor.unique_name)
                .expect("current monitor has evaluated reserved area")
                .1;
            if monitor.reserved_area != reserved_area {
                tracing::debug!(operation = "apply_reserved_areas", monitor_handle = %monitor.handle,
                    prior_reserved_area = ?monitor.reserved_area, ?reserved_area,
                    "Core monitor reserved area changed");
            }
            monitor.reserved_area = reserved_area;
            monitor.work_area =
                reserved_area.subtract_from(monitor.system_work_area, monitor.layout_scale());
            self.compute_monitor_placements(id);
        }
        true
    }

    pub(crate) fn monitor_names(&self) -> Vec<String> {
        self.access
            .monitors
            .sorted_ids()
            .into_iter()
            .map(|id| self.access.monitors.get(id).unique_name.clone())
            .collect()
    }

    pub(super) fn reserved_areas_are_current(
        &self,
        reserved_areas: &[(String, ReservedArea)],
    ) -> bool {
        let current: std::collections::HashSet<_> = self
            .access
            .monitors
            .sorted_ids()
            .into_iter()
            .map(|id| self.access.monitors.get(id).unique_name.as_str())
            .collect();
        let evaluated: std::collections::HashSet<_> = reserved_areas
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        current == evaluated
    }

    pub(super) fn monitor_id_by_disambiguated_name(&self, name: &str) -> Option<MonitorId> {
        self.access
            .monitors
            .sorted_ids()
            .into_iter()
            .find(|&id| self.access.monitors.get(id).unique_name == *name)
    }

    #[tracing::instrument(skip(self, now))]
    pub(super) fn focus_monitor(&mut self, target: &MonitorSelector, now: Instant) -> bool {
        let Some(target_id) = self.find_monitor_by_target(target) else {
            tracing::debug!(
                ?target,
                operation = "focus_monitor",
                reason = "unknown_monitor",
                "Core monitor focus rejected"
            );
            return false;
        };
        tracing::debug!(prior_monitor_handle = %self.access.monitors.get(self.access.focused_monitor()).handle, monitor_handle = %self.access.monitors.get(target_id).handle, operation = "focus_monitor", "Core monitor focus requested");
        self.unmanaged_selection = None;
        self.set_focused_monitor_context(target_id, SwitchProtection::Never);
        self.protect_focus_request(now);
        true
    }

    #[tracing::instrument(skip(self, now))]
    pub(super) fn move_focused_to_monitor(&mut self, target: &MonitorSelector, now: Instant) {
        if let Some(id) = self.unmanaged_selection {
            tracing::debug!(window_handle = %self.window_handle(id), %id, membership = ?self.access.windows.get(id).membership, ?target, operation = "move_to_monitor", "Core monitor move skipped for unmanaged selection");
            return;
        }
        let Some(target_id) = self.find_monitor_by_target(target) else {
            tracing::debug!(
                ?target,
                operation = "move_to_monitor",
                reason = "unknown_monitor",
                "Core monitor move rejected"
            );
            return;
        };
        if target_id == self.access.focused_monitor() {
            tracing::debug!(
                ?target,
                operation = "move_to_monitor",
                reason = "same_monitor",
                "Core monitor move ignored"
            );
            return;
        }

        let target_ws = self.access.monitors.get(target_id).active_workspace();
        tracing::debug!(monitor_handle = %self.access.monitors.get(target_id).handle, workspace = %target_ws, operation = "move_to_monitor", "Core monitor move requested");
        let current_ws = self.current_workspace();
        self.move_focused_across_workspaces(current_ws, target_ws, now);
    }

    pub(super) async fn initialize_monitors(
        &mut self,
        monitors: Vec<ReportedMonitor<U>>,
        primary: crate::MonitorHandle,
    ) -> anyhow::Result<()> {
        validate_monitors(&monitors, primary)?;
        let monitors: Vec<_> = monitors
            .into_iter()
            .map(|reported| (self.access.monitors.reserve(), reported))
            .collect();
        let primary_id = monitors
            .iter()
            .find(|(_, r)| r.handle == primary)
            .expect("validated primary handle")
            .0;
        for input in NamedMonitor::derive_names(monitors) {
            self.insert_monitor(
                input.id,
                input.reported,
                input.unique_name,
                ReservedArea::ZERO,
            );
        }
        self.initialize_focused_monitor(primary_id);
        self.access.primary_monitor = primary_id;
        let reserved_areas = self.evaluate_reserved_areas().await;
        assert!(
            self.reserved_areas_are_current(&reserved_areas),
            "initial monitors must have evaluated reserved areas"
        );
        for id in self.access.monitors.sorted_ids() {
            let monitor = self.access.monitors.get_mut(id);
            monitor.reserved_area = reserved_areas
                .iter()
                .find(|(name, _)| *name == monitor.unique_name)
                .expect("initial monitor has evaluated reserved area")
                .1;
            monitor.work_area = monitor
                .reserved_area
                .subtract_from(monitor.system_work_area, monitor.layout_scale());
            self.initialize_monitor_workspaces(id, SwitchProtection::Never);
        }
        Ok(())
    }

    pub(super) fn monitor_id_by_selector(&self, selector: &str) -> Option<MonitorId> {
        let mut ids = self.access.monitors.sorted_ids();
        ids.sort_by_key(|&id| {
            let system_work_area = self.access.monitors.get(id).system_work_area;
            (system_work_area.x(), system_work_area.y())
        });
        ids.into_iter().find(|&id| {
            let monitor = self.access.monitors.get(id);
            monitor.unique_name == selector
                || monitor
                    .cg_display_id
                    .is_some_and(|id| id.to_string() == selector)
                || monitor.gdi_device.as_deref() == Some(selector)
        })
    }

    fn insert_monitor(
        &mut self,
        monitor_id: MonitorId,
        reported: ReportedMonitor<U>,
        unique_name: String,
        reserved_area: ReservedArea,
    ) {
        let mut monitor = Monitor {
            handle: reported.handle,
            device_name: reported.device_name,
            unique_name,
            cg_display_id: reported.cg_display_id,
            gdi_device: reported.gdi_device,
            bounds: reported.bounds,
            work_area: reported.work_area,
            system_work_area: reported.work_area,
            reserved_area,
            scale: reported.scale,
            active_workspace: WorkspaceId::new(0),
        };
        monitor.work_area =
            reserved_area.subtract_from(monitor.system_work_area, monitor.layout_scale());
        tracing::info!(monitor_handle = %monitor.handle, %monitor_id, name = %monitor.unique_name, operation = "insert_monitor", "Core monitor admitted");
        tracing::debug!(monitor_handle = %monitor.handle, bounds = ?monitor.bounds, work_area = ?monitor.work_area, scale = ?monitor.scale, "Core monitor geometry");
        self.access.monitors.insert(monitor_id, monitor);
    }

    fn initialize_monitor_workspaces(
        &mut self,
        monitor_id: MonitorId,
        protection: SwitchProtection,
    ) {
        let origin_name = self.access.monitors.get(monitor_id).unique_name.clone();
        let mut returning: Vec<WorkspaceId> = self
            .access
            .workspaces
            .sorted_ids()
            .into_iter()
            .filter(|&ws_id| {
                self.access.workspaces.get(ws_id).origin() == Some(origin_name.as_str())
            })
            .collect();
        returning.sort_by_key(|ws_id| self.access.workspaces.get(*ws_id).name.clone());

        let host = self.access.monitors.get(monitor_id);
        let (work_area, scale) = (host.work_area, host.layout_scale());
        for &ws_id in &returning {
            let ws = self.access.workspaces.get_mut(ws_id);
            // A parked workspace still belongs to its temporary host.
            let previous_host = ws.monitor;
            ws.attachment = Attachment::Attached;
            ws.monitor = monitor_id;
            tracing::info!(workspace = %ws_id, prior_monitor_handle = %self.access.monitors.get(previous_host).handle, monitor_handle = %self.access.monitors.get(monitor_id).handle, operation = "reattach_workspace", "Core parked workspace reattached");
            self.strategies.for_workspace_mut(ws_id).update_work_area(
                &self.access,
                ws_id,
                work_area,
                scale,
            );
            if self.access.monitors.get(previous_host).active_workspace() == ws_id {
                let own = self
                    .access
                    .workspaces
                    .sorted_ids()
                    .into_iter()
                    .find(|&ws_id| {
                        let ws = self.access.workspaces.get(ws_id);
                        ws.monitor == previous_host && ws.is_attached()
                    });
                if let Some(own_id) = own {
                    tracing::info!(prior_workspace = %ws_id, workspace = %own_id, monitor_handle = %self.access.monitors.get(previous_host).handle, operation = "reattach_workspace", "Core active workspace changed");
                    self.set_monitor_active_workspace_context(previous_host, own_id, protection);
                }
            }
        }

        let returning_active = returning
            .iter()
            .find(|&&ws_id| self.workspace_has_windows(ws_id))
            .or(returning.first())
            .copied();

        // A new default alongside returning workspaces could duplicate the name "0".
        let active = match returning_active {
            Some(ws_id) => ws_id,
            None => self.create_workspace("0".to_string(), monitor_id),
        };
        tracing::info!(workspace = %active, monitor_handle = %self.access.monitors.get(monitor_id).handle, operation = "initialize_monitor_workspaces", "Core monitor workspace selected");
        self.set_monitor_active_workspace_context(monitor_id, active, protection);
    }

    fn remove_monitor(&mut self, monitor_id: MonitorId, now: Instant) {
        let primary = self.access.primary_monitor;

        assert!(
            monitor_id != primary,
            "removed monitor must not be the rental host primary"
        );

        // Current workspace follows the focused monitor.
        if self.access.focused_monitor() == monitor_id {
            self.set_focused_monitor_context(primary, SwitchProtection::OnSelectionChange(now));
        }

        // Attached workspaces have no origin until their monitor departs.
        let this_origin = self.access.monitors.get(monitor_id).unique_name.clone();
        tracing::info!(monitor_handle = %self.access.monitors.get(monitor_id).handle, %monitor_id, operation = "remove_monitor", "Core monitor removed");
        let ws_on_this: Vec<WorkspaceId> = self
            .access
            .workspaces
            .sorted_ids()
            .into_iter()
            .filter(|&ws_id| self.access.workspaces.get(ws_id).monitor == monitor_id)
            .collect();

        let host = self.access.monitors.get(primary);
        let (work_area, scale) = (host.work_area, host.layout_scale());
        // Parked workspaces belong to the primary, so all workspaces here are attached.
        for ws_id in ws_on_this {
            let ws = self.access.workspaces.get_mut(ws_id);
            ws.monitor = primary;
            ws.attachment = Attachment::Parked {
                origin: this_origin.clone(),
            };
            tracing::info!(workspace = %ws_id, prior_monitor_handle = %self.access.monitors.get(monitor_id).handle, monitor_handle = %self.access.monitors.get(primary).handle, origin = %this_origin, operation = "park_workspace", "Core workspace parked on primary monitor");
            self.strategies.for_workspace_mut(ws_id).update_work_area(
                &self.access,
                ws_id,
                work_area,
                scale,
            );
        }

        self.access.monitors.delete(monitor_id);
    }

    fn compute_monitor_placements(&mut self, monitor_id: MonitorId) {
        let host = self.access.monitors.get(monitor_id);
        let (work_area, scale) = (host.work_area, host.layout_scale());
        let ws_ids: Vec<WorkspaceId> = self
            .access
            .workspaces
            .sorted_ids()
            .into_iter()
            .filter(|&ws_id| self.access.workspaces.get(ws_id).monitor == monitor_id)
            .collect();
        for ws_id in ws_ids {
            self.strategies.for_workspace_mut(ws_id).update_work_area(
                &self.access,
                ws_id,
                work_area,
                scale,
            );
        }
    }

    fn find_monitor_by_target(&self, target: &MonitorSelector) -> Option<MonitorId> {
        match target {
            MonitorSelector::Name(name) => self.monitor_id_by_selector(name),
            direction => {
                let current = self
                    .access
                    .monitors
                    .get(self.access.focused_monitor())
                    .work_area;
                // Doubled centres, so an odd extent does not lose half a unit to integer
                // division. Only differences of centres are used, so the factor cancels.
                let cx2 = 2 * current.x().offset() + current.width().offset();
                let cy2 = 2 * current.y().offset() + current.height().offset();

                self.access
                    .monitors
                    .sorted_ids()
                    .into_iter()
                    .filter(|&id| id != self.access.focused_monitor())
                    .filter_map(|id| {
                        let m = self.access.monitors.get(id).work_area;
                        let dx = 2 * m.x().offset() + m.width().offset() - cx2;
                        let dy = 2 * m.y().offset() + m.height().offset() - cy2;

                        let valid = match direction {
                            MonitorSelector::Left => dx < crate::Offset::ZERO,
                            MonitorSelector::Right => dx > crate::Offset::ZERO,
                            MonitorSelector::Up => dy < crate::Offset::ZERO,
                            MonitorSelector::Down => dy > crate::Offset::ZERO,
                            MonitorSelector::Name(_) => false,
                        };
                        let dx = i128::from(dx.value());
                        let dy = i128::from(dy.value());
                        valid.then_some((id, dx * dx + dy * dy))
                    })
                    .min_by_key(|(_, dist_sq)| *dist_sq)
                    .map(|(id, _)| id)
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct MonitorArena<U: crate::UnitKind> {
    monitors: Allocator<Monitor<U>>,
}

impl<U: crate::UnitKind> MonitorArena<U> {
    pub(super) fn new(_authority: &mut FocusAuthority) -> Self {
        Self {
            monitors: Allocator::new(),
        }
    }

    pub(super) fn get(&self, id: MonitorId) -> &Monitor<U> {
        self.monitors.get(id)
    }

    pub(super) fn sorted_ids(&self) -> Vec<MonitorId> {
        self.monitors.sorted_ids()
    }

    pub(super) fn find(&self, predicate: impl Fn(&Monitor<U>) -> bool) -> Option<MonitorId> {
        self.monitors.find(predicate)
    }

    pub(super) fn set_active_workspace(
        &mut self,
        authority: &mut FocusAuthority,
        monitor: MonitorId,
        workspace: WorkspaceId,
    ) {
        self.monitors
            .get_mut(monitor)
            .set_active_workspace(authority, workspace);
    }

    fn contains(&self, id: MonitorId) -> bool {
        self.monitors.contains(id)
    }

    fn reserve(&mut self) -> MonitorId {
        self.monitors.reserve()
    }

    fn insert(&mut self, id: MonitorId, monitor: Monitor<U>) {
        self.monitors.insert(id, monitor);
    }

    fn delete(&mut self, id: MonitorId) {
        self.monitors.delete(id);
    }

    fn get_mut(&mut self, id: MonitorId) -> &mut Monitor<U> {
        self.monitors.get_mut(id)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Monitor<U> {
    pub(super) handle: crate::MonitorHandle,
    /// Raw name the platform reports, never suffixed.
    pub(super) device_name: String,
    /// Stable name Dome derives for this monitor. No platform handle is stable
    /// across platforms, so Dome uses `device_name` when it is unique among
    /// active monitors. On a collision it appends `#N` by `system_work_area`
    /// position, left to right. The same arrangement always yields the same
    /// names.
    pub(super) unique_name: String,
    /// `CGDirectDisplayID`. Windows has no stable counterpart, so `None` there.
    pub(super) cg_display_id: Option<u32>,
    /// Win32 szDevice (`\\.\DISPLAY1`). `None` on macOS. Restamped every
    /// reconcile because Windows can move it to another display.
    pub(super) gdi_device: Option<String>,
    pub(super) bounds: Dimension<U>,
    /// `system_work_area` minus `reserved_area`.
    pub(super) work_area: PixelRect<U>,
    /// The work area the operating system reports, before the reserved area.
    pub(super) system_work_area: PixelRect<U>,
    /// The inset set the config's `reserved_area` function last returned for
    /// this monitor.
    reserved_area: ReservedArea,
    pub(super) scale: Option<f64>,
    active_workspace: WorkspaceId,
}

impl<U> Monitor<U> {
    pub(super) fn active_workspace(&self) -> WorkspaceId {
        self.active_workspace
    }

    pub(super) fn layout_scale(&self) -> f64 {
        self.scale.unwrap_or(1.0)
    }

    fn set_active_workspace(
        &mut self,
        _authority: &mut super::hub::FocusAuthority,
        workspace: WorkspaceId,
    ) {
        self.active_workspace = workspace;
    }
}

impl<U: Clone> Node for Monitor<U> {
    type Id = MonitorId;
}

fn validate_monitors<U>(
    monitors: &[ReportedMonitor<U>],
    primary: crate::MonitorHandle,
) -> anyhow::Result<()> {
    anyhow::ensure!(!monitors.is_empty(), "a monitor batch must not be empty");
    anyhow::ensure!(
        monitors.iter().any(|m| m.handle == primary),
        "primary handle must be in the batch"
    );
    let mut handles = std::collections::HashSet::new();
    for reported in monitors {
        anyhow::ensure!(handles.insert(reported.handle), "duplicate monitor handle");
        anyhow::ensure!(
            reported
                .scale
                .is_none_or(|scale| scale.is_finite() && scale > 0.0),
            "observed monitor scale must be finite and positive"
        );
    }
    Ok(())
}

fn validate_runtime_monitors<U>(
    monitors: &[ReportedMonitor<U>],
    primary: crate::MonitorHandle,
) -> Result<(), &'static str> {
    if monitors.is_empty() {
        return Err("empty monitor batch");
    }
    if !monitors.iter().any(|m| m.handle == primary) {
        return Err("primary handle not in the batch");
    }
    let mut handles = std::collections::HashSet::new();
    for reported in monitors {
        if !handles.insert(reported.handle) {
            return Err("duplicate monitor handle");
        }
        if !reported
            .scale
            .is_none_or(|scale| scale.is_finite() && scale > 0.0)
        {
            return Err("nonpositive or nonfinite observed scale");
        }
    }
    Ok(())
}

/// Two optional scales are equal when both absent or both present with identical
/// bit patterns.
fn scale_eq(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.to_bits() == b.to_bits(),
        _ => false,
    }
}

struct NamedMonitor<U> {
    id: MonitorId,
    reported: ReportedMonitor<U>,
    unique_name: String,
}

impl<U: Clone> NamedMonitor<U> {
    fn derive_names(mut monitors: Vec<(MonitorId, ReportedMonitor<U>)>) -> Vec<Self> {
        monitors.sort_by_key(|(id, _)| id.get());
        monitors
            .iter()
            .map(|(id, reported)| {
                let mut colliders: Vec<_> = monitors
                    .iter()
                    .filter(|(_, other)| other.device_name == reported.device_name)
                    .collect();
                let unique_name = if colliders.len() == 1 {
                    reported.device_name.clone()
                } else {
                    colliders.sort_by_key(|(id, other)| {
                        (other.work_area.x(), other.work_area.y(), id.get())
                    });
                    let rank = colliders
                        .iter()
                        .position(|(other, _)| other == id)
                        .expect("self in desired monitors");
                    format!("{} #{}", reported.device_name, rank + 1)
                };
                Self {
                    id: *id,
                    reported: reported.clone(),
                    unique_name,
                }
            })
            .collect()
    }
}
