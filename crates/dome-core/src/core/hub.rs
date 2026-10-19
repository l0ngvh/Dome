use std::cell::RefCell;
use std::rc::Rc;

use futures::future::LocalBoxFuture;

use super::allocator::{Allocator, NodeId};
use super::matcher::WindowMode;
use super::monitor::{Monitor, ReportedMonitor};
use super::node::{
    Container, ContainerId, Direction, DisplayMode, FractionalLength, Length, LimitObservation,
    Logical, MonitorId, PixelRect, SizeLimits, Window, WindowId, WindowMetadata, WorkspaceId,
};
use super::partition_tree::Child;
use super::preferred_layout::{PreferredLayouts, PreferredWorkspace};
use super::slot::{SlotId, Slots};
use super::strategy::{StrategyAction, StrategySet, TilingAction};
use super::tiling::TilingConfig;
use super::workspace::Workspace;
use crate::ReservedArea;
use crate::action::Action;
use crate::config::{Config, KeymapEffects, Keystroke, LuaRuntime};

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::fixtures;

#[derive(Clone, Copy, Debug)]
pub struct TilingWindowPlacement<U> {
    pub id: crate::WindowHandle,
    pub corner_radius: FractionalLength<Logical>,
    pub content_box: PixelRect<U>,
    pub visible_content_box: PixelRect<U>,
    /// Highlighting does not require keyboard focus.
    pub is_highlighted: bool,
    pub spawn_direction: Option<Direction>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatWindowPlacement {
    pub id: crate::WindowHandle,
    pub corner_radius: FractionalLength<Logical>,
    pub is_highlighted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabEntry {
    pub child: crate::Child,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct ContainerPlacement<U> {
    pub id: ContainerId,
    pub border_box: PixelRect<U>,
    pub visible_border_box: PixelRect<U>,
    /// The tab strip retains its configured height even when it exceeds `border_box`.
    /// It has zero height when the container is not tabbed.
    pub tab_bar_band: PixelRect<U>,
    /// `tab_bar_band` cut to `visible_border_box`, or `PixelRect::ZERO` when no part of the
    /// band is inside it.
    pub visible_tab_bar_band: PixelRect<U>,
    pub is_highlighted: bool,
    pub spawn_direction: Option<Direction>,
    pub is_tabbed: bool,
    pub active_tab_index: usize,
    pub tabs: Vec<TabEntry>,
}

pub enum MonitorLayout<U> {
    Normal {
        tiling_windows: Vec<TilingWindowPlacement<U>>,
        float_windows: Vec<FloatWindowPlacement>,
        containers: Vec<ContainerPlacement<U>>,
    },
    Fullscreen(crate::WindowHandle),
}

pub(crate) struct Hub<U: crate::UnitKind> {
    pub(super) access: HubAccess<U>,
    pub(super) strategies: StrategySet<U>,
    /// Each minimized window with the display mode it returns in.
    pub(super) minimized_windows: Vec<(WindowId, DisplayMode<U>)>,
    lua: LuaRuntime<U>,
    config: Config,
    keymaps: Box<dyn KeymapEffects>,
    commands: Vec<crate::CompositorCommand>,
    focus_adoption_until: Option<tokio::time::Instant>,
}

impl<U: crate::UnitKind> Hub<U> {
    pub fn current_workspace(&self) -> WorkspaceId {
        self.access
            .monitors
            .get(self.access.focused_monitor)
            .active_workspace
    }

    /// The window that has keyboard focus on the workspace, in any display mode. `None` when
    /// the workspace is empty, a container has focus, or tiling focus is still uninitialized
    /// and no float or fullscreen window has focus.
    pub fn focused_window(&self, ws_id: WorkspaceId) -> Option<WindowId> {
        match self.strategies.for_workspace(ws_id).focused_child(ws_id)? {
            Child::Window(id) => Some(id),
            Child::Container(_) => None,
        }
    }

    #[tracing::instrument(skip(self))]
    pub fn set_focus(&mut self, window_id: WindowId) {
        tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, prior_workspace = %self.current_workspace(), workspace = ?self.access.windows.get(window_id).workspace(), operation = "set_focus", "Core focus requested");
        let ws = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        self.set_workspace_focus(window_id);
        self.focus_workspace_with_id(ws);
    }

    pub fn visible_workspaces(&self) -> Vec<WorkspaceId> {
        self.access
            .monitors
            .sorted_ids()
            .into_iter()
            .map(|id| self.access.monitors.get(id).active_workspace)
            .collect()
    }

    pub fn export_workspace(&self, ws_id: WorkspaceId) -> PreferredWorkspace {
        self.strategies
            .for_workspace(ws_id)
            .export_workspace(&self.access, ws_id)
    }

    pub fn sync_configuration(&mut self, tiling: TilingConfig) {
        self.access.tiling = tiling.clone();
        self.strategies.apply_config(&mut self.access, &tiling);
    }

    /// Resets every workspace from `preferred_layouts`, including a workspace that no
    /// entry names. A workspace that an entry names but that does not exist yet is
    /// created from that entry.
    #[tracing::instrument(skip(self, preferred_layouts))]
    pub fn apply_preferred_layouts(&mut self, preferred_layouts: PreferredLayouts) {
        tracing::info!(operation = "apply_layout", "Core workspace layouts reset");
        self.access.preferred_layouts = preferred_layouts;
        let workspaces: Vec<_> = self
            .access
            .workspaces
            .sorted_ids()
            .into_iter()
            .map(|workspace_id| {
                let windows = self
                    .strategies
                    .for_workspace_mut(workspace_id)
                    .clear_workspace(&mut self.access, workspace_id);
                (workspace_id, windows)
            })
            .collect();
        self.access.slots.clear();
        for (workspace_id, windows) in workspaces {
            self.rebuild_workspace(workspace_id, windows);
        }
        self.create_named_workspaces();
    }

    #[tracing::instrument(skip_all, fields(window_handle = %handle))]
    pub fn insert_window(
        &mut self,
        handle: crate::WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        rect: PixelRect<U>,
        corner_radius: FractionalLength<Logical>,
    ) -> bool {
        if let Some(window_id) = self.window_id(handle) {
            tracing::debug!(window_handle = %handle, %window_id, operation = "insert_window", reason = "already_managed", "Core admission ignored");
            return false;
        }
        if let Some(r) = self
            .access
            .tiling
            .ignore
            .iter()
            .find(|r| metadata.matches_window_matcher(r))
        {
            tracing::debug!(window_handle = %handle, operation = "insert_window", reason = "ignore_rule", rule = ?r, "Core admission rejected");
            return false;
        }
        let slot = self.access.slots.find_free_slot(&*metadata);
        let target_workspace = slot
            .map(|id| self.access.slots.get(id).workspace)
            .unwrap_or_else(|| self.current_workspace());
        let window_id = self.access.windows.allocate(Window::new(
            handle,
            target_workspace,
            metadata,
            corner_radius,
        ));
        self.attach_window_to_layout(window_id, target_workspace, rect, slot);
        tracing::info!(window_handle = %handle, %window_id, workspace = %target_workspace, operation = "insert_window", "Core window admitted");
        tracing::debug!(window_handle = %handle, %window_id, ?rect, ?slot, "Core admission geometry and layout slot");

        true
    }

    #[tracing::instrument(skip(self))]
    pub fn delete_window(&mut self, id: WindowId) {
        let window = self.access.windows.get(id);
        tracing::info!(window_handle = %window.handle, window_id = %id, prior_workspace = ?window.workspace(), minimized = window.is_minimized(), operation = "delete_window", "Core window removed");
        if window.is_minimized() {
            self.minimized_windows.retain(|&(w, _)| w != id);
        } else {
            let ws_id = window
                .workspace()
                .expect("non-minimized window has a workspace");
            self.strategies
                .for_workspace_mut(ws_id)
                .detach_window(&mut self.access, id);
        }

        self.access.slots.release(id);
        self.access.windows.delete(id);
    }

    pub(crate) fn window_id(&self, handle: crate::WindowHandle) -> Option<WindowId> {
        self.access.windows.find(|window| window.handle == handle)
    }

    pub(crate) fn set_window_corner_radius(
        &mut self,
        handle: crate::WindowHandle,
        corner_radius: FractionalLength<Logical>,
    ) {
        if let Some(id) = self.window_id(handle)
            && !self.is_minimized(id)
        {
            self.access.windows.get_mut(id).corner_radius = corner_radius;
        }
    }

    pub(crate) fn monitor_id(&self, handle: crate::MonitorHandle) -> Option<MonitorId> {
        self.access
            .monitors
            .find(|monitor| monitor.handle == handle)
    }

    pub(crate) fn mark_urgent(&mut self, id: WindowId) {
        self.access.windows.get_mut(id).urgent = true;
    }

    pub(crate) fn clear_urgency(&mut self, id: WindowId) {
        self.access.windows.get_mut(id).urgent = false;
    }

    pub(crate) fn is_selected(&self, id: WindowId) -> bool {
        let ws = self.current_workspace();
        self.focused_window(ws) == Some(id)
    }

    pub(crate) fn window_handle(&self, id: WindowId) -> crate::WindowHandle {
        self.access.windows.get(id).handle
    }

    /// `primary` must identify a monitor in the snapshot.
    pub(crate) async fn new(
        lua: LuaRuntime<U>,
        config: Config,
        monitors: Vec<ReportedMonitor<U>>,
        primary: crate::MonitorHandle,
        preferred_layouts: PreferredLayouts,
        keymaps: Box<dyn KeymapEffects>,
    ) -> anyhow::Result<Rc<RefCell<Self>>> {
        let tiling = config.tiling.clone();
        let strategies = StrategySet::new(&tiling);

        let mut hub = Self {
            access: HubAccess {
                monitors: Allocator::new(),
                focused_monitor: MonitorId::new(0),
                primary_monitor: MonitorId::new(0),
                tiling,
                preferred_layouts,
                workspaces: Allocator::new(),
                windows: Allocator::new(),
                containers: Allocator::new(),
                slots: Slots::new(),
            },
            strategies,
            minimized_windows: Vec::new(),
            lua,
            config,
            keymaps,
            commands: Vec::new(),
            focus_adoption_until: None,
        };

        hub.initialize_monitors(monitors, primary).await?;
        hub.create_named_workspaces();
        let mut construction_error = None;
        let owner = Rc::new_cyclic(|weak| {
            if let Err(error) = hub.lua.bind_actions(weak.clone()) {
                construction_error = Some(error);
            }
            RefCell::new(hub)
        });
        if let Some(error) = construction_error {
            return Err(anyhow::anyhow!("{error}"));
        }
        let published = owner.borrow().lua.published_keymaps();
        owner.borrow_mut().keymaps.update_keymaps(published);
        Ok(owner)
    }

    pub(crate) fn run_binding(
        &self,
        keymap: &str,
        keystroke: &Keystroke,
    ) -> LocalBoxFuture<'static, mlua::Result<()>> {
        tracing::debug!(
            keymap,
            ?keystroke,
            operation = "run_binding",
            "Core binding dispatched"
        );
        self.lua.run_binding(keymap, keystroke)
    }

    pub(crate) fn evaluate_reserved_areas(
        &self,
    ) -> LocalBoxFuture<'static, Vec<(String, ReservedArea)>> {
        self.lua.evaluate_reserved_areas(self.monitor_names())
    }

    pub(crate) fn config_path(&self) -> String {
        self.lua.config_path().to_owned()
    }

    pub(crate) fn layout_path(&self) -> String {
        self.lua.layout_path().to_owned()
    }

    pub(crate) fn save_layout(&self) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        (self.lua.platform_operations().save_layout)(
            self.layout_path(),
            self.capture_live_layouts(),
        )
    }

    pub(crate) fn apply_layout(&self) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        let path = self.layout_path();
        let owner = self.lua.dome();
        let reading = (self.lua.platform_operations().read_file)(path.clone());
        Box::pin(async move {
            let source = reading.await?;
            let layouts = PreferredLayouts::from_lua(&path, &source)?;
            let owner = owner
                .upgrade()
                .ok_or_else(|| anyhow::anyhow!("application stopped"))?;
            owner.borrow_mut().apply_preferred_layouts(layouts);
            Ok(())
        })
    }

    pub(crate) fn reload(&self) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        let config_path = self.config_path();
        let layout_path = self.layout_path();
        let owner = self.lua.dome();
        let reading = (self.lua.platform_operations().read_file)(config_path.clone());
        Box::pin(async move {
            let source = reading.await?;
            let (mut runtime, config) =
                LuaRuntime::load(config_path, layout_path, Ok(source)).await?;
            runtime
                .bind_actions(owner.clone())
                .map_err(|error| anyhow::anyhow!("{error}"))?;
            let names = {
                let owner = owner
                    .upgrade()
                    .ok_or_else(|| anyhow::anyhow!("application stopped"))?;
                owner.borrow().monitor_names()
            };
            let reserved_areas = runtime.evaluate_reserved_areas(names).await;
            let owner = owner
                .upgrade()
                .ok_or_else(|| anyhow::anyhow!("application stopped"))?;
            let retired = {
                let mut dome = owner.borrow_mut();
                if !dome.reserved_areas_are_current(&reserved_areas) {
                    tracing::debug!(
                        operation = "reload_config",
                        reason = "monitor_topology_changed",
                        result = "not_applied",
                        "Config reload discarded"
                    );
                    return Ok(());
                }
                let operations = dome.lua.take_platform_operations();
                let retired = (
                    std::mem::replace(&mut dome.lua, runtime),
                    std::mem::replace(&mut dome.config, config),
                );
                dome.lua.set_platform_operations(operations);
                let tiling = dome.config.tiling.clone();
                dome.sync_configuration(tiling);
                dome.apply_reserved_areas(reserved_areas);
                let published = dome.lua.published_keymaps();
                dome.keymaps.update_keymaps(published);
                retired
            };
            drop(retired);
            let dome = owner.borrow();
            (dome.lua.platform_operations().set_log_level)(dome.config.log_level);
            (dome.lua.platform_operations().sync_login_item)(dome.config.start_at_login);
            tracing::info!(operation = "reload_config", path = %dome.config_path(), "Config reloaded");
            Ok(())
        })
    }

    #[tracing::instrument(skip(self, now))]
    pub(crate) fn handle_action(
        &mut self,
        action: &Action,
        now: tokio::time::Instant,
    ) -> anyhow::Result<()> {
        let selection_before = self.focused_window(self.current_workspace());
        tracing::debug!(?action, workspace = %self.current_workspace(), window_handle = ?selection_before.map(|id| self.window_handle(id)), operation = "handle_action", "Core action dispatched");
        match action {
            Action::Focus { target } => {
                self.handle_tiling_action(target);
            }
            Action::Move { target } => {
                self.handle_tiling_action(target);
            }
            Action::Toggle { target } => {
                self.handle_tiling_action(target);
            }
            Action::Master { target } => {
                self.handle_tiling_action(target);
            }
            Action::Grow => {
                self.handle_tiling_action(StrategyAction::Grow);
            }
            Action::Shrink => {
                self.handle_tiling_action(StrategyAction::Shrink);
            }
            Action::Execute { command } => drop(self.execute(command)),
            Action::Exit => {
                tracing::info!(operation = "exit", "Core shutdown requested");
                (self.lua.platform_operations().exit)();
            }
            Action::Close => {
                if let Some(id) = self.focused_window(self.current_workspace())
                    && self.access.windows.contains(id)
                {
                    tracing::debug!(window_handle = %self.window_handle(id), window_id = %id, operation = "close", result = "queued", "Core compositor command queued");
                    self.commands
                        .push(crate::CompositorCommand::Close(self.window_handle(id)));
                } else {
                    tracing::debug!(
                        operation = "close",
                        reason = "no_managed_selection",
                        "Core close request ignored"
                    );
                }
            }
            Action::UnminimizeWindow { id } => {
                if self.window_id(*id).is_some_and(|id| self.is_minimized(id)) {
                    tracing::debug!(window_handle = %id, window_id = ?self.window_id(*id), operation = "restore", result = "queued", "Core compositor command queued");
                    self.commands.push(crate::CompositorCommand::Restore(*id));
                } else {
                    tracing::debug!(window_handle = %id, window_id = ?self.window_id(*id), operation = "restore", reason = "unknown_or_not_minimized", "Core restore request ignored");
                }
            }
            Action::Mode { name } => self.keymaps.switch_mode(name),
        }
        let selection_after = self.focused_window(self.current_workspace());
        if selection_after != selection_before {
            if let Some(id) = selection_after {
                self.clear_urgency(id);
            }
            self.focus_adoption_until = Some(now + std::time::Duration::from_millis(500));
            tracing::debug!(prior_window_handle = ?selection_before.map(|id| self.window_handle(id)), window_handle = ?selection_after.map(|id| self.window_handle(id)), focus_adoption_until = ?self.focus_adoption_until, operation = "handle_action", "Core selection changed and focus adoption guard armed");
        }
        Ok(())
    }

    pub(crate) fn launch_completion(
        &self,
        command: &str,
    ) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        (self.lua.platform_operations().launch_completion)(command, &self.config.env)
    }

    pub(crate) fn execute(
        &self,
        command: &str,
    ) -> LocalBoxFuture<'static, anyhow::Result<std::process::Output>> {
        (self.lua.platform_operations().execute)(command, &self.config.env)
    }

    pub(crate) fn window_destroyed(&mut self, id: crate::WindowHandle) {
        let Some(id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_destroyed", reason = "unknown_window", "Core observation ignored");
            return;
        };
        self.delete_window(id);
    }

    pub(crate) fn window_focused(&mut self, id: crate::WindowHandle, now: tokio::time::Instant) {
        let _span = tracing::debug_span!("focus_adoption", window_handle = %id,
            logical_selection = ?self.focused_window(self.current_workspace()).map(|window| self.window_handle(window)),
            native_focus = %id, deadline = ?self.focus_adoption_until).entered();
        let Some(window_id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_focused", reason = "unknown_window", "Core focus observation ignored");
            return;
        };
        if self.is_minimized(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "minimized", "Core focus observation ignored");
            return;
        }
        if self.is_selected(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "already_selected", "Core focus observation ignored");
            return;
        }
        if let Some(deadline) = self.focus_adoption_until {
            if now < deadline {
                tracing::trace!(
                    remaining_ms = deadline.duration_since(now).as_secs_f64() * 1000.0,
                    "Core focus adoption guard remaining"
                );
                tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "focus_adoption_guard", "Core focus adoption suppressed and urgency marked");
                self.mark_urgent(window_id);
                return;
            }
            tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", "Core focus adoption guard expired");
            self.focus_adoption_until = None;
        }
        tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "no_active_adoption_guard", "Core native focus adopted");
        self.clear_urgency(window_id);
        self.set_focus(window_id);
    }

    pub(crate) fn window_minimized(&mut self, id: crate::WindowHandle) {
        let Some(id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_minimized", reason = "unknown_window", "Core observation ignored");
            return;
        };
        self.minimize_window(id);
    }

    pub(crate) fn window_restored(&mut self, id: crate::WindowHandle) {
        let Some(window_id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_restored", reason = "unknown_window", "Core observation ignored");
            return;
        };
        if !self.is_minimized(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_restored", reason = "not_minimized", "Core observation ignored");
            return;
        }
        self.unminimize_window(window_id);
    }

    pub(crate) fn take_update(&mut self) -> crate::DomeUpdate<U> {
        crate::DomeUpdate {
            state: self.published_state(),
            commands: std::mem::take(&mut self.commands),
        }
    }

    pub(crate) fn apply_initial_settings(&self) {
        (self.lua.platform_operations().set_log_level)(self.config.log_level);
        (self.lua.platform_operations().sync_login_item)(self.config.start_at_login);
    }

    pub(crate) fn intent_set_focus(&mut self, id: crate::WindowHandle, now: tokio::time::Instant) {
        tracing::debug!(window_handle = %id, operation = "set_focus", "Core focus intent dispatched");
        let Some(window_id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "set_focus", reason = "unknown_window", "Core focus intent rejected");
            return;
        };
        let selection_before = self.focused_window(self.current_workspace());
        self.clear_urgency(window_id);
        self.set_focus(window_id);
        let selection_after = self.focused_window(self.current_workspace());
        if selection_after != selection_before {
            self.focus_adoption_until = Some(now + std::time::Duration::from_millis(500));
        }
    }

    #[tracing::instrument(skip(self))]
    pub(crate) fn handle_tiling_action(
        &mut self,
        action: impl Into<TilingAction> + std::fmt::Debug,
    ) -> bool {
        match action.into() {
            TilingAction::Strategy(action) => {
                let ws_id = self.current_workspace();
                let selection_before = self.focused_window(ws_id);
                let mode_before = selection_before.map(|id| self.window_display_mode(id, ws_id));
                tracing::debug!(?action, workspace = %ws_id, window_handle = ?selection_before.map(|id| self.window_handle(id)), "Core layout action dispatched");
                let result = self.strategies.for_workspace_mut(ws_id).handle_action(
                    &mut self.access,
                    ws_id,
                    action,
                );
                if let Some(window_id) = selection_before {
                    let mode = self.window_display_mode(window_id, ws_id);
                    if Some(mode) != mode_before {
                        tracing::info!(window_handle = %self.window_handle(window_id), %window_id, workspace = %ws_id, prior_mode = ?mode_before, ?mode, "Core window display mode changed");
                    }
                }
                let selection_after = self.focused_window(ws_id);
                if selection_after != selection_before {
                    tracing::debug!(workspace = %ws_id, prior_window_handle = ?selection_before.map(|id| self.window_handle(id)), window_handle = ?selection_after.map(|id| self.window_handle(id)), "Core layout selection changed");
                }
                tracing::debug!(workspace = %ws_id, result, "Core layout action returned");
                result
            }
            TilingAction::FocusWorkspace { name, monitor } => {
                self.focus_workspace(&name, monitor.as_deref())
            }
            TilingAction::MoveToWorkspace { name, monitor } => {
                self.move_focused_to_workspace(&name, monitor.as_deref());
                false
            }
            TilingAction::FocusMonitor { selector } => self.focus_monitor(&selector),
            TilingAction::MoveToMonitor { selector } => {
                self.move_focused_to_monitor(&selector);
                false
            }
        }
    }

    #[tracing::instrument(skip(self, now))]
    pub(crate) fn focus_tab(
        &mut self,
        container_id: ContainerId,
        child: crate::Child,
        now: tokio::time::Instant,
    ) {
        tracing::debug!(
            container = ?container_id,
            ?child,
            operation = "focus_tab",
            "Core tab focus requested"
        );
        let child = match child {
            crate::Child::Window(handle) => {
                let Some(id) = self.window_id(handle) else {
                    return;
                };
                Child::Window(id)
            }
            crate::Child::Container(id) => Child::Container(id),
        };
        if !self.access.containers.contains(container_id) {
            tracing::debug!(%container_id, ?child, operation = "focus_tab", reason = "unknown_container", "Core tab focus rejected");
            return;
        }
        let container = self.access.containers.get(container_id);
        let Some(index) = container
            .children()
            .iter()
            .position(|entry| *entry == child)
        else {
            tracing::debug!(%container_id, ?child, operation = "focus_tab", reason = "child_not_in_container", "Core tab focus rejected");
            return;
        };
        tracing::debug!(%container_id, ?child, operation = "focus_tab", "Core tab focus dispatched");
        let ws_id = container.workspace;
        let selection_before = self.focused_window(self.current_workspace());
        self.strategies.for_workspace_mut(ws_id).handle_action(
            &mut self.access,
            ws_id,
            StrategyAction::TabClicked {
                container_id,
                index,
            },
        );
        let selection_after = self.focused_window(self.current_workspace());
        if selection_after != selection_before {
            if let Some(id) = selection_after {
                self.clear_urgency(id);
            }
            self.focus_adoption_until = Some(now + std::time::Duration::from_millis(500));
        }
    }

    pub(crate) fn contains_window(&self, handle: crate::WindowHandle) -> bool {
        self.window_id(handle).is_some()
    }

    pub(crate) fn set_window_title(&mut self, handle: crate::WindowHandle, title: String) -> bool {
        let Some(window_id) = self.window_id(handle) else {
            return false;
        };
        if self.is_minimized(window_id) {
            return false;
        }
        let window = self.access.windows.get_mut(window_id);
        if window.metadata.title() == Some(&title) {
            return false;
        }
        tracing::trace!(window_handle = %window.handle, %window_id, operation = "set_window_title", "Core window title changed");
        window.metadata.set_title(title);
        true
    }

    #[tracing::instrument(skip(self, handle), fields(window_handle = %handle))]
    pub(crate) fn set_window_constraint(
        &mut self,
        handle: crate::WindowHandle,
        observed: LimitObservation<U>,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            tracing::trace!(window_handle = %handle, ?observed, operation = "set_window_constraint", reason = "unknown_window", "Core observation ignored");
            return;
        };
        if self.is_minimized(window_id) {
            tracing::trace!(window_handle = %handle, %window_id, ?observed, operation = "set_window_constraint", reason = "minimized", "Core observation ignored");
            return;
        }
        let ws_id = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        self.strategies
            .for_workspace_mut(ws_id)
            .update_window_size_limits(&mut self.access, window_id, observed);
        tracing::trace!(window_handle = %self.window_handle(window_id), %window_id, ?observed, limits = ?self.access.windows.get(window_id).limits, operation = "set_window_constraint", "Core window constraints applied");
    }

    /// Geometry changes invalidate learned limits, including those of minimized windows.
    pub(crate) fn clear_learned_limits(&mut self) {
        for id in self.access.windows.sorted_ids() {
            let window = self.access.windows.get_mut(id);
            window.limits = SizeLimits::default();
        }
    }

    pub(crate) fn published_state(&self) -> crate::publication::PublishedState<U> {
        use crate::publication::DisplayMode as PubDisplayMode;
        use crate::publication::{
            Attachment, ManagedWindow, PublishedMonitor, PublishedState, PublishedWorkspace,
        };

        let current_ws = self.current_workspace();
        let visible_ws: Vec<WorkspaceId> = self.visible_workspaces();

        let monitors: Vec<PublishedMonitor<U>> = self
            .access
            .monitors
            .sorted_ids()
            .into_iter()
            .map(|mid| {
                let m = self.access.monitors.get(mid);
                PublishedMonitor {
                    handle: m.handle,
                    device_name: m.device_name.clone(),
                    unique_name: m.unique_name.clone(),
                    cg_display_id: m.cg_display_id,
                    gdi_device: m.gdi_device.clone(),
                    bounds: m.bounds,
                    system_work_area: m.system_work_area,
                    work_area: m.work_area,
                    scale: m.scale,
                    active_workspace: m.active_workspace,
                    border_thickness: self.access.border(mid),
                }
            })
            .collect();

        let mut windows = std::collections::HashMap::new();
        for wid in self.access.windows.sorted_ids() {
            let w = self.access.windows.get(wid);
            let minimized = w.is_minimized();
            let display_mode = if minimized {
                self.minimized_windows
                    .iter()
                    .find(|&&(id, _)| id == wid)
                    .map(|&(_, mode)| to_pub_display_mode(mode))
                    .unwrap_or(PubDisplayMode::Tiling)
            } else {
                let ws = w.workspace().expect("non-minimized window has a workspace");
                self.window_display_mode(wid, ws)
            };
            windows.insert(
                w.handle,
                ManagedWindow {
                    metadata: w.metadata.clone_box(),
                    workspace: w.workspace(),
                    display_mode,
                    minimized,
                    urgent: w.urgent,
                },
            );
        }

        let workspaces: Vec<PublishedWorkspace<U>> = self
            .access
            .workspaces
            .sorted_ids()
            .into_iter()
            .filter_map(|ws_id| {
                let ws = self.access.workspaces.get(ws_id);
                let is_visible = visible_ws.contains(&ws_id);
                if !is_visible && !self.workspace_has_windows(ws_id) {
                    return None;
                }

                let attachment = match &ws.attachment {
                    super::workspace::Attachment::Attached => Attachment::Attached,
                    super::workspace::Attachment::Parked { origin } => Attachment::Parked {
                        origin: origin.clone(),
                    },
                };

                let members: Vec<crate::WindowHandle> = self
                    .access
                    .windows
                    .sorted_ids()
                    .into_iter()
                    .filter(|&wid| self.access.windows.get(wid).workspace() == Some(ws_id))
                    .map(|wid| self.access.windows.get(wid).handle)
                    .collect();

                let selected_window = self
                    .focused_window(ws_id)
                    .map(|wid| self.window_handle(wid));

                let (layout, containers, fullscreen) = if is_visible {
                    let monitor_id = ws.monitor;
                    let monitor = self.access.monitors.get(monitor_id);
                    let placements = self.strategies.for_workspace(ws_id).collect_placements(
                        &self.access,
                        ws_id,
                        ws_id == current_ws,
                    );
                    convert_layout(placements, monitor.work_area, &self.access)
                } else {
                    (Vec::new(), Vec::new(), None)
                };

                Some(PublishedWorkspace {
                    id: ws_id,
                    name: ws.name.clone(),
                    monitor: self.access.monitors.get(ws.monitor).handle,
                    attachment,
                    members,
                    selected_window,
                    fullscreen,
                    layout,
                    containers,
                })
            })
            .collect();

        let focused_window = self
            .focused_window(current_ws)
            .map(|wid| self.window_handle(wid));

        PublishedState {
            appearance: self.config.appearance.clone(),
            monitors,
            workspaces,
            windows,
            selected_window: focused_window,
            focused_monitor: self.access.monitors.get(self.access.focused_monitor).handle,
            focused_workspace: current_ws,
        }
    }

    pub(super) fn focused_fullscreen_window(&self, ws_id: WorkspaceId) -> Option<WindowId> {
        self.focused_window(ws_id).filter(|&id| {
            self.window_display_mode(id, ws_id) == crate::publication::DisplayMode::Fullscreen
        })
    }

    /// Focus `window_id` within its own workspace, without switching workspace.
    pub(super) fn set_workspace_focus(&mut self, window_id: WindowId) {
        let ws = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        self.strategies
            .for_workspace_mut(ws)
            .set_focus(&mut self.access, window_id);
    }

    pub(super) fn workspace_has_windows(&self, ws_id: WorkspaceId) -> bool {
        self.access
            .windows
            .sorted_ids()
            .into_iter()
            .any(|id| self.access.windows.get(id).workspace() == Some(ws_id))
    }

    pub(super) fn attach_window_to_layout(
        &mut self,
        window_id: WindowId,
        workspace_id: WorkspaceId,
        rect: PixelRect<U>,
        slot: Option<SlotId>,
    ) {
        let mode = slot
            .map(|id| self.access.slots.get(id).mode)
            .unwrap_or(WindowMode::Tiling);
        let (mode, tiling_slot) = match mode {
            WindowMode::Tiling => (DisplayMode::Tiling, slot),
            WindowMode::Float => (DisplayMode::Float { border_box: rect }, None),
            WindowMode::Fullscreen => (DisplayMode::Fullscreen, None),
        };
        tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace_id, ?mode, ?rect, ?tiling_slot, operation = "attach_window", "Core window attached to layout");
        self.strategies
            .for_workspace_mut(workspace_id)
            .attach_window(&mut self.access, window_id, workspace_id, mode, tiling_slot);
        if let Some(id) = slot {
            self.access.slots.hold(id, window_id);
        }
    }

    pub(super) fn window_display_mode(
        &self,
        wid: WindowId,
        ws_id: WorkspaceId,
    ) -> crate::publication::DisplayMode {
        self.strategies
            .for_workspace(ws_id)
            .window_display_mode(ws_id, wid)
    }
}

/// Model state that can be borrowed independently of the active strategy.
pub(super) struct HubAccess<U: crate::UnitKind> {
    pub(super) monitors: Allocator<Monitor<U>>,
    pub(super) focused_monitor: MonitorId,
    pub(super) primary_monitor: MonitorId,
    pub(super) tiling: TilingConfig,
    pub(super) preferred_layouts: PreferredLayouts,
    pub(super) workspaces: Allocator<Workspace>,
    pub(super) windows: Allocator<Window<U>>,
    pub(super) containers: Allocator<Container>,
    pub(super) slots: Slots,
}

impl<U: crate::UnitKind> HubAccess<U> {
    /// The monitor name a workspace's layout entry is keyed under.
    ///
    /// For a parked workspace this is the origin monitor recorded at unplug,
    /// not the monitor now hosting it.
    pub(super) fn origin_monitor_name(&self, ws_id: WorkspaceId) -> String {
        let ws = self.workspaces.get(ws_id);
        match ws.origin() {
            Some(origin) => origin.to_string(),
            None => self.monitors.get(ws.monitor).unique_name.clone(),
        }
    }

    pub(super) fn allocate_container(
        &mut self,
        children: Vec<Child>,
        workspace: WorkspaceId,
    ) -> ContainerId {
        self.containers.allocate(Container {
            children,
            workspace,
        })
    }

    pub(super) fn free_container(&mut self, id: ContainerId) {
        self.containers.delete(id);
    }

    pub(super) fn containers_preorder(&self, root: ContainerId) -> Vec<ContainerId> {
        let mut stack = vec![root];
        let mut order = Vec::new();
        for _ in super::bounded_loop() {
            let Some(id) = stack.pop() else { break };
            order.push(id);
            for &child in &self.containers.get(id).children {
                if let Child::Container(child_id) = child {
                    stack.push(child_id);
                }
            }
        }
        order
    }

    pub(super) fn children_dfs(&self, root: Child) -> Vec<Child> {
        let mut stack = vec![root];
        let mut order = Vec::new();
        for _ in super::bounded_loop() {
            let Some(child) = stack.pop() else { break };
            order.push(child);
            if let Child::Container(cid) = child {
                for &c in &self.containers.get(cid).children {
                    stack.push(c);
                }
            }
        }
        order
    }

    pub(super) fn take_windows(&mut self, root: Child) -> Vec<WindowId> {
        let mut windows = Vec::new();
        for child in self.children_dfs(root) {
            match child {
                Child::Window(wid) => windows.push(wid),
                Child::Container(cid) => self.free_container(cid),
            }
        }
        windows
    }
}

impl<U: crate::UnitKind> HubAccess<U> {
    pub(super) fn border(&self, monitor: MonitorId) -> Length<U> {
        self.border_for_scale(self.monitors.get(monitor).layout_scale())
    }

    /// Rounds thickness once so opposite edges do not round apart by a pixel.
    pub(super) fn border_for_scale(&self, scale: f64) -> Length<U> {
        Length::round(FractionalLength::from_pixels(self.tiling.border_size).to_unit::<U>(scale))
    }
}

fn to_pub_display_mode<U>(mode: DisplayMode<U>) -> crate::publication::DisplayMode {
    match mode {
        DisplayMode::Tiling => crate::publication::DisplayMode::Tiling,
        DisplayMode::Float { .. } => crate::publication::DisplayMode::Float,
        DisplayMode::Fullscreen => crate::publication::DisplayMode::Fullscreen,
    }
}

type ConvertedLayout<U> = (
    Vec<(crate::WindowHandle, crate::publication::WorkspaceEntry<U>)>,
    Vec<crate::publication::ContainerPlacement<U>>,
    Option<crate::WindowHandle>,
);

fn convert_layout<U: crate::UnitKind>(
    layout: MonitorLayout<U>,
    work_area: PixelRect<U>,
    hub: &HubAccess<U>,
) -> ConvertedLayout<U> {
    use crate::publication::ContainerPlacement as PubContainer;
    use crate::publication::WorkspaceEntry;

    match layout {
        MonitorLayout::Fullscreen(handle) => {
            let limits = hub
                .windows
                .find(|window| window.handle == handle)
                .map(|window| hub.windows.get(window).limits)
                .unwrap_or_default();
            let rectangle = fitted_fullscreen_rectangle(work_area, limits);
            let limits = crate::publication::SizeLimits {
                min_width: limits.min_width,
                min_height: limits.min_height,
                max_width: limits.max_width,
                max_height: limits.max_height,
            };
            let layout_entries = vec![(handle, WorkspaceEntry::Fullscreen { rectangle, limits })];
            (layout_entries, Vec::new(), Some(handle))
        }
        MonitorLayout::Normal {
            tiling_windows,
            float_windows,
            containers,
        } => {
            let mut layout_entries = Vec::new();
            for tw in &tiling_windows {
                layout_entries.push((
                    tw.id,
                    WorkspaceEntry::Tiling {
                        rectangle: tw.content_box,
                        visible_rectangle: tw.visible_content_box,
                        is_highlighted: tw.is_highlighted,
                        spawn_direction: tw.spawn_direction,
                        corner_radius: tw.corner_radius,
                    },
                ));
            }
            for fw in &float_windows {
                layout_entries.push((
                    fw.id,
                    WorkspaceEntry::Float {
                        is_highlighted: fw.is_highlighted,
                        corner_radius: fw.corner_radius,
                    },
                ));
            }
            let pub_containers: Vec<PubContainer<U>> = containers
                .into_iter()
                .map(|c| PubContainer {
                    id: c.id,
                    border_box: c.border_box,
                    visible_border_box: c.visible_border_box,
                    tab_bar_band: c.tab_bar_band,
                    visible_tab_bar_band: c.visible_tab_bar_band,
                    is_highlighted: c.is_highlighted,
                    spawn_direction: c.spawn_direction,
                    is_tabbed: c.is_tabbed,
                    active_tab_index: c.active_tab_index,
                    tabs: c.tabs,
                })
                .collect();
            (layout_entries, pub_containers, None)
        }
    }
}

fn fitted_fullscreen_rectangle<U: crate::UnitKind>(
    work_area: PixelRect<U>,
    limits: crate::core::node::SizeLimits<U>,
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
