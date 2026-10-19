use std::cell::RefCell;
use std::rc::{Rc, Weak};

use futures::future::LocalBoxFuture;
use rustc_hash::FxHashMap;
use tokio::time::Instant;

use super::allocator::{Allocator, NodeId};
use super::matcher::WindowMode;
use super::monitor::{MonitorArena, ReportedMonitor};
use super::node::{
    Container, ContainerId, DisplayMode, FractionalLength, Length, LimitObservation, MonitorId,
    PixelRect, Window, WindowId, WindowMetadata, WorkspaceId,
};
use super::partition_tree::Child;
use super::preferred_layout::{PreferredLayouts, PreferredWorkspace};
use super::slot::{SlotId, Slots};
use super::strategy::{StrategyAction, StrategySet, TilingAction};
use super::tiling::TilingConfig;
use super::workspace::Workspace;
use crate::action::Action;
use crate::config::{Config, Keystroke, LuaRuntime};
use crate::dome::PublicationRequester;
use crate::effects::{KeymapEffects, PlatformOperations};
use crate::geometry::ReservedArea;
use crate::publication::SizeLimits;

/// How long a Dome-driven selection change is protected from focus reports that
/// name another window.
const FOCUS_ADOPTION_GUARD: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::fixtures;

pub(crate) struct Hub<U: crate::UnitKind> {
    pub(super) access: HubAccess<U>,
    pub(super) strategies: StrategySet<U>,
    /// Restoring a window gives it back the display mode stored here.
    pub(super) minimized_windows: Vec<(WindowId, DisplayMode<U>)>,
    lua: LuaRuntime,
    config: Config,
    config_path: String,
    layout_path: String,
    platform_operations: PlatformOperations,
    keymaps: Box<dyn KeymapEffects>,
    commands: Vec<crate::CompositorCommand>,
    focus_authority: FocusAuthority,
    publication_requester: PublicationRequester<U>,
}

impl<U: crate::UnitKind> Hub<U> {
    pub(crate) fn execute(
        &self,
        command: &str,
    ) -> LocalBoxFuture<'static, anyhow::Result<std::process::Output>> {
        (self.platform_operations.execute)(command, &self.config.env)
    }

    pub(crate) fn exit(&self) {
        tracing::info!("Core shutdown requested");
        (self.platform_operations.exit)();
    }

    pub(crate) fn close_focused_window(&mut self) {
        if let Some(id) = self.focused_window(self.current_workspace())
            && self.access.windows.contains(id)
        {
            tracing::debug!(window_handle = %self.window_handle(id), window_id = %id, "Core close command queued");
            self.commands
                .push(crate::CompositorCommand::Close(self.window_handle(id)));
        }
    }

    pub(crate) fn switch_mode(&mut self, name: &str) {
        self.keymaps.switch_mode(name);
    }

    pub(crate) fn published_state(&self) -> crate::publication::PublishedState<U> {
        self.build_published_state()
    }

    #[tracing::instrument(skip(self, now))]
    pub(crate) fn handle_tiling_action(
        &mut self,
        action: impl Into<TilingAction> + std::fmt::Debug,
        now: Instant,
    ) -> bool {
        match action.into() {
            TilingAction::Strategy(action) => {
                let ws_id = self.current_workspace();
                let selection_before = self.focused_window(ws_id);
                let mode_before = selection_before.map(|id| self.window_display_mode(id, ws_id));
                tracing::debug!(workspace = %ws_id, window_handle = selection_before.map(|id| tracing::field::display(self.window_handle(id))), "Core layout action dispatched");
                let result = self.strategies.for_workspace_mut(ws_id).handle_action(
                    &mut self.access,
                    ws_id,
                    action,
                    now,
                );
                self.reveal_selection(ws_id);
                if let Some(window_id) = selection_before {
                    let mode = self.window_display_mode(window_id, ws_id);
                    if Some(mode) != mode_before {
                        tracing::info!(window_handle = %self.window_handle(window_id), %window_id, workspace = %ws_id, prior_mode = ?mode_before, ?mode, "Core window display mode changed");
                    }
                }
                let selection_after = self.focused_window(ws_id);
                if selection_after != selection_before {
                    tracing::debug!(workspace = %ws_id, prior_window_handle = selection_before.map(|id| tracing::field::display(self.window_handle(id))), window_handle = selection_after.map(|id| tracing::field::display(self.window_handle(id))), "Core layout selection changed");
                }
                result
            }
            TilingAction::FocusWorkspace { name, monitor } => {
                self.focus_workspace(&name, monitor.as_deref(), now)
            }
            TilingAction::MoveToWorkspace { name, monitor } => {
                self.move_focused_to_workspace(&name, monitor.as_deref(), now);
                false
            }
            TilingAction::FocusMonitor { selector } => self.focus_monitor(&selector, now),
            TilingAction::MoveToMonitor { selector } => {
                self.move_focused_to_monitor(&selector, now);
                false
            }
        }
    }

    pub(crate) fn insert_window(
        &mut self,
        handle: crate::WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        rect: PixelRect<U>,
        now: Instant,
    ) -> bool {
        if self.window_id(handle).is_some() {
            return false;
        }
        if let Some(rule) = self
            .access
            .tiling
            .ignore
            .iter()
            .find(|r| metadata.matches_window_matcher(r))
        {
            tracing::debug!(%rule, "Core admission rejected by ignore rule");
            return false;
        }
        let slot = self.access.slots.find_free_slot(&*metadata);
        let target_workspace = slot
            .map(|id| self.access.slots.get(id).workspace)
            .unwrap_or_else(|| self.current_workspace());
        let window_id =
            self.access
                .windows
                .allocate(Window::new(handle, target_workspace, metadata));
        self.attach_window_to_layout(window_id, target_workspace, rect, slot, now);
        tracing::info!(%window_id, workspace = %target_workspace, "Core window admitted");

        true
    }

    pub(crate) fn window_id(&self, handle: crate::WindowHandle) -> Option<WindowId> {
        self.access.windows.find(|window| window.handle == handle)
    }

    /// `primary` must identify a monitor in `monitors`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn new(
        lua: LuaRuntime,
        config: Config,
        monitors: Vec<ReportedMonitor<U>>,
        primary: crate::MonitorHandle,
        preferred_layouts: PreferredLayouts,
        config_path: String,
        layout_path: String,
        platform_operations: PlatformOperations,
        keymaps: Box<dyn KeymapEffects>,
        publication_requester: PublicationRequester<U>,
    ) -> anyhow::Result<Rc<RefCell<Self>>> {
        let tiling = config.tiling.clone();
        let strategies = StrategySet::new(&tiling);

        let mut focus_authority = FocusAuthority::new();
        let mut hub = Self {
            access: HubAccess {
                monitors: MonitorArena::new(&mut focus_authority),
                focused_monitor: MonitorId::new(0),
                primary_monitor: MonitorId::new(0),
                tiling,
                preferred_layouts,
                workspaces: Allocator::new(),
                windows: Allocator::new(),
                containers: Allocator::new(),
                slots: Slots::new(),
                focus: FocusState::new(),
                focus_adoption_until: None,
            },
            strategies,
            minimized_windows: Vec::new(),
            lua,
            config,
            config_path,
            layout_path,
            platform_operations,
            keymaps,
            commands: Vec::new(),
            focus_authority,
            publication_requester,
        };

        hub.initialize_monitors(monitors, primary).await?;
        hub.create_named_workspaces();
        let mut construction_error = None;
        let hub = Rc::new_cyclic(|weak: &Weak<RefCell<Self>>| {
            if let Err(error) = hub
                .lua
                .bind_actions(weak.clone(), hub.publication_requester.clone())
            {
                construction_error = Some(error);
            }
            RefCell::new(hub)
        });
        if let Some(error) = construction_error {
            return Err(anyhow::anyhow!("{error}"));
        }
        let published = hub.borrow().lua.published_keymaps();
        hub.borrow_mut().keymaps.update_keymaps(published);
        hub.borrow().log_state();
        Ok(hub)
    }

    pub(crate) fn publication_requester(&self) -> PublicationRequester<U> {
        self.publication_requester.clone()
    }

    pub(crate) fn run_binding(
        &self,
        keymap: &str,
        keystroke: &Keystroke,
    ) -> LocalBoxFuture<'static, mlua::Result<()>> {
        tracing::debug!("Core binding dispatched");
        self.lua.run_binding(keymap, keystroke)
    }

    pub(crate) fn evaluate_reserved_areas(
        &self,
    ) -> LocalBoxFuture<'static, Vec<(String, ReservedArea)>> {
        self.lua.evaluate_reserved_areas(self.monitor_names())
    }

    pub(crate) fn save_layout(&self) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        (self.platform_operations.save_layout)(self.layout_path(), self.capture_live_layouts())
    }

    pub(crate) fn begin_apply_layout(
        &self,
        owner: Weak<RefCell<Self>>,
    ) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        let publication_requester = self.publication_requester.clone();
        let path = self.layout_path();
        let reading = self.read_file(path.clone());
        Box::pin(async move {
            let source = reading.await?;
            let layouts = PreferredLayouts::from_lua(&path, &source)?;
            let owner = owner
                .upgrade()
                .ok_or_else(|| anyhow::anyhow!("application stopped"))?;
            owner
                .try_borrow_mut()?
                .apply_preferred_layouts(layouts, Instant::now());
            publication_requester.request();
            Ok(())
        })
    }

    /// The read runs off Core's thread.
    pub(crate) fn read_file(
        &self,
        path: String,
    ) -> LocalBoxFuture<'static, anyhow::Result<String>> {
        (self.platform_operations.read_file)(path)
    }

    pub(crate) fn install_configuration(
        &mut self,
        runtime: LuaRuntime,
        config: Config,
        reserved_areas: Vec<(String, ReservedArea)>,
    ) -> Option<(LuaRuntime, Config)> {
        if !self.reserved_areas_are_current(&reserved_areas) {
            tracing::warn!("Config reload discarded");
            return None;
        }
        let retired = (
            std::mem::replace(&mut self.lua, runtime),
            std::mem::replace(&mut self.config, config),
        );
        let tiling = self.config.tiling.clone();
        self.sync_configuration(tiling);
        self.apply_reserved_areas(reserved_areas);
        let published = self.lua.published_keymaps();
        self.keymaps.update_keymaps(published);
        self.log_state();
        Some(retired)
    }

    pub(crate) fn handle_action(&mut self, action: &Action, now: Instant) -> anyhow::Result<()> {
        let workspace = self.current_workspace();
        let selection = self
            .focused_window(workspace)
            .map(|id| tracing::field::display(self.window_handle(id)));
        tracing::debug!(?action, %workspace, window_handle = selection, "Core action dispatched");
        match action {
            Action::Focus { target } => {
                self.handle_tiling_action(target, now);
            }
            Action::Move { target } => {
                self.handle_tiling_action(target, now);
            }
            Action::Toggle { target } => {
                self.handle_tiling_action(target, now);
            }
            Action::Master { target } => {
                self.handle_tiling_action(target, now);
            }
            Action::Grow => {
                self.handle_tiling_action(StrategyAction::Grow, now);
            }
            Action::Shrink => {
                self.handle_tiling_action(StrategyAction::Shrink, now);
            }
            Action::Execute { command } => self.launch(command),
            Action::Exit => self.exit(),
            Action::Close => self.close_focused_window(),
            Action::UnminimizeWindow { id } => {
                if let Some(window_id) = self.window_id(*id)
                    && self.is_minimized(window_id)
                {
                    tracing::debug!(window_handle = %id, %window_id, "Core restore command queued");
                    self.commands.push(crate::CompositorCommand::Restore(*id));
                }
            }
            Action::Mode { name } => self.switch_mode(name),
            Action::SaveLayout | Action::ApplyLayout => {
                unreachable!("Dome runs layout file actions before they reach Hub")
            }
        }
        Ok(())
    }

    pub(crate) fn window_destroyed(&mut self, id: crate::WindowHandle, now: Instant) {
        let Some(id) = self.window_id(id) else {
            return;
        };
        self.delete_window(id, now);
    }

    pub(crate) fn window_focused(
        &mut self,
        id: crate::WindowHandle,
        was_minimized: bool,
        now: Instant,
    ) {
        if was_minimized
            && let Some(window_id) = self.window_id(id)
            && self.is_minimized(window_id)
        {
            let guard = self.access.focus_adoption_until;
            self.unminimize_window(window_id, now);
            if guard.is_none_or(|deadline| now >= deadline) {
                self.access.focus_adoption_until = guard;
            }
        }
        let logical_selection = self
            .focused_window(self.current_workspace())
            .map(|window| tracing::field::display(self.window_handle(window)));
        let _span = tracing::debug_span!("focus_adoption", logical_selection).entered();
        let Some(window_id) = self.window_id(id) else {
            return;
        };
        if self.is_minimized(window_id) || self.is_selected(window_id) {
            return;
        }
        if let Some(deadline) = self.access.focus_adoption_until {
            if now < deadline {
                tracing::debug!("Core focus adoption suppressed and urgency marked");
                self.mark_urgent(window_id);
                return;
            }
            tracing::debug!("Core focus adoption guard expired");
            self.access.focus_adoption_until = None;
        }
        tracing::debug!("Core native focus adopted");
        let workspace = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        self.adopt_focus_child(workspace, Child::Window(window_id));
    }

    pub(crate) fn window_minimized(&mut self, id: crate::WindowHandle, now: Instant) {
        let Some(id) = self.window_id(id) else {
            return;
        };
        self.minimize_window(id, now);
    }

    pub(crate) fn window_restored(&mut self, id: crate::WindowHandle, now: Instant) {
        let Some(window_id) = self.window_id(id) else {
            return;
        };
        if !self.is_minimized(window_id) {
            return;
        }
        self.unminimize_window(window_id, now);
    }

    pub(crate) fn take_update(&mut self) -> crate::DomeUpdate<U> {
        crate::DomeUpdate {
            state: self.published_state(),
            commands: std::mem::take(&mut self.commands),
        }
    }

    pub(crate) fn apply_platform_settings(&self) {
        (self.platform_operations.set_log_level)(self.config.log_level);
        (self.platform_operations.sync_login_item)(self.config.start_at_login);
    }

    pub(crate) fn intent_set_focus(&mut self, id: crate::WindowHandle, now: Instant) {
        let Some(window_id) = self.window_id(id) else {
            tracing::debug!("Core focus intent rejected");
            return;
        };
        self.set_focus(window_id, now);
    }

    pub(crate) fn focus_tab(
        &mut self,
        container_id: ContainerId,
        child: crate::Child,
        now: Instant,
    ) {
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
            tracing::debug!("Core tab focus rejected for unknown container");
            return;
        }
        let container = self.access.containers.get(container_id);
        let Some(index) = container
            .children()
            .iter()
            .position(|entry| *entry == child)
        else {
            tracing::debug!("Core tab focus rejected for child outside container");
            return;
        };
        tracing::debug!("Core tab focus dispatched");
        let ws_id = container.workspace;
        self.strategies.for_workspace_mut(ws_id).handle_action(
            &mut self.access,
            ws_id,
            StrategyAction::TabClicked {
                container_id,
                index,
            },
            now,
        );
        self.reveal_selection(ws_id);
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
        window.metadata.set_title(title);
        true
    }

    pub(crate) fn set_window_constraint(
        &mut self,
        handle: crate::WindowHandle,
        observed: LimitObservation<U>,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            return;
        };
        if self.is_minimized(window_id) {
            return;
        }
        let ws_id = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        let prior_limits = self.access.windows.get(window_id).limits;
        self.strategies
            .for_workspace_mut(ws_id)
            .update_window_size_limits(&mut self.access, window_id, observed);
        let limits = self.access.windows.get(window_id).limits;
        if limits.min_width != prior_limits.min_width
            || limits.min_height != prior_limits.min_height
            || limits.max_width != prior_limits.max_width
            || limits.max_height != prior_limits.max_height
        {
            tracing::debug!(%observed, %prior_limits, %limits, "Core window size limits learned");
        }
    }

    pub(crate) fn config_path(&self) -> String {
        self.config_path.clone()
    }

    pub(crate) fn layout_path(&self) -> String {
        self.layout_path.clone()
    }

    pub(super) fn reveal_selection(&mut self, workspace: WorkspaceId) {
        if let Some(child) = self.access.focus_state().workspace(workspace).selected() {
            self.strategies.for_workspace_mut(workspace).reveal_focus(
                &self.access,
                workspace,
                child,
            );
        }
    }

    pub(super) fn register_focus_workspace(&mut self, workspace: WorkspaceId) {
        self.access.focus.register_workspace(workspace);
    }

    /// Use only while the initial topology is built, because no workspace exists
    /// yet to protect or reveal.
    pub(super) fn initialize_focused_monitor(&mut self, monitor: MonitorId) {
        self.focus_authority.set_focused_monitor(
            &mut self.access,
            monitor,
            SwitchProtection::Never,
        );
    }

    pub(super) fn set_focused_monitor_context(
        &mut self,
        monitor: MonitorId,
        protection: SwitchProtection,
    ) {
        self.focus_authority
            .set_focused_monitor(&mut self.access, monitor, protection);
        self.reveal_selection(self.current_workspace());
    }

    pub(super) fn set_monitor_active_workspace_context(
        &mut self,
        monitor: MonitorId,
        workspace: WorkspaceId,
        protection: SwitchProtection,
    ) {
        self.focus_authority.set_monitor_active_workspace(
            &mut self.access,
            monitor,
            workspace,
            protection,
        );
        self.reveal_selection(workspace);
    }

    pub(super) fn protect_focus_request(&mut self, now: Instant) {
        self.access.protect_active_selection(now);
    }

    pub(super) fn promote_mode_transition_target(
        &mut self,
        workspace: WorkspaceId,
        child: Child,
        now: Instant,
    ) {
        let before = self.access.focus.workspace(workspace).selected();
        self.access.focus.workspace_mut(workspace).select(child);
        // A display-mode transition is not a focus request, so reselecting the
        // same child does not start the focus-adoption guard.
        if before != Some(child) {
            self.access.protect_if_active(workspace, now);
        }
        self.reveal_selection(workspace);
    }

    pub(super) fn current_workspace(&self) -> WorkspaceId {
        self.access
            .monitors
            .get(self.access.focused_monitor())
            .active_workspace()
    }

    pub(super) fn export_workspace(&self, ws_id: WorkspaceId) -> PreferredWorkspace {
        self.strategies
            .for_workspace(ws_id)
            .export_workspace(&self.access, ws_id)
    }

    pub(super) fn monitor_id(&self, handle: crate::MonitorHandle) -> Option<MonitorId> {
        self.access
            .monitors
            .find(|monitor| monitor.handle == handle)
    }

    pub(super) fn window_handle(&self, id: WindowId) -> crate::WindowHandle {
        self.access.windows.get(id).handle
    }

    /// A geometry change makes the learned limits of every window invalid,
    /// minimized windows included.
    pub(super) fn clear_learned_limits(&mut self) {
        for id in self.access.windows.sorted_ids() {
            let window = self.access.windows.get_mut(id);
            window.limits = SizeLimits::default();
        }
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
        now: Instant,
    ) {
        let mode = slot
            .map(|id| self.access.slots.get(id).mode)
            .unwrap_or(WindowMode::Tiling);
        let (mode, tiling_slot) = match mode {
            WindowMode::Tiling => (DisplayMode::Tiling, slot),
            WindowMode::Float => (DisplayMode::Float { border_box: rect }, None),
            WindowMode::Fullscreen => (DisplayMode::Fullscreen, None),
        };
        tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace_id, %mode, %rect, ?tiling_slot, "Core window attached to layout");
        self.strategies
            .for_workspace_mut(workspace_id)
            .attach_window(
                &mut self.access,
                window_id,
                workspace_id,
                mode,
                tiling_slot,
                now,
            );
        self.access.register_window(workspace_id, window_id, now);
        if let Some(id) = slot {
            self.access.slots.hold(id, window_id);
        }
        self.reveal_selection(workspace_id);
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

    pub(super) fn log_state(&self) {
        for monitor_id in self.access.monitors.sorted_ids() {
            let monitor = self.access.monitors.get(monitor_id);
            tracing::debug!(monitor_handle = %monitor.handle, monitor = %monitor_id, name = %monitor.unique_name,
                bounds = %monitor.bounds, work_area = %monitor.work_area, scale = monitor.scale,
                workspace = %monitor.active_workspace(), "Core monitor state");
        }
        for workspace_id in self.access.workspaces.sorted_ids() {
            let workspace = self.access.workspaces.get(workspace_id);
            tracing::debug!(workspace = %workspace_id, name = %workspace.name,
                monitor_handle = %self.access.monitors.get(workspace.monitor).handle, "Core workspace state");
        }
        for window_id in self.access.windows.sorted_ids() {
            let window = self.access.windows.get(window_id);
            match window.workspace() {
                Some(workspace) => {
                    tracing::debug!(window_handle = %window.handle, %window_id, %workspace,
                    mode = %self.window_display_mode(window_id, workspace), limits = %window.limits,
                    "Core window state")
                }
                None => {
                    let mode = self
                        .minimized_windows
                        .iter()
                        .find(|&&(id, _)| id == window_id)
                        .map(|&(_, mode)| tracing::field::display(to_pub_display_mode(mode)));
                    tracing::debug!(window_handle = %window.handle, %window_id, mode,
                        limits = %window.limits, "Core minimized window state");
                }
            }
        }
    }

    #[tracing::instrument(skip(self, preferred_layouts, now))]
    fn apply_preferred_layouts(&mut self, preferred_layouts: PreferredLayouts, now: Instant) {
        tracing::info!("Core workspace layouts reset");
        self.access.preferred_layouts = preferred_layouts;
        let workspaces: Vec<_> = self
            .access
            .workspaces
            .sorted_ids()
            .into_iter()
            .map(|workspace_id| {
                self.access.clear_focus_history(workspace_id, now);
                let windows = self
                    .strategies
                    .for_workspace_mut(workspace_id)
                    .clear_workspace(&mut self.access, workspace_id);
                (workspace_id, windows)
            })
            .collect();
        self.access.slots.clear();
        for (workspace_id, windows) in workspaces {
            self.rebuild_workspace(workspace_id, windows, now);
        }
        self.create_named_workspaces();
    }

    fn launch(&self, command: &str) {
        (self.platform_operations.launch)(command, &self.config.env);
    }

    /// Adopting a focus change that the operating system reported never starts
    /// the focus-adoption guard.
    fn adopt_focus_child(&mut self, workspace: WorkspaceId, child: Child) {
        self.access.focus.workspace_mut(workspace).select(child);
        if let Child::Window(window) = child {
            self.clear_urgency(window);
        }
        let monitor = self.access.workspaces.get(workspace).monitor;
        self.set_focused_monitor_context(monitor, SwitchProtection::Never);
        self.set_monitor_active_workspace_context(monitor, workspace, SwitchProtection::Never);
        self.reveal_selection(workspace);
    }

    fn set_workspace_focus(&mut self, window_id: WindowId, now: Instant) {
        let ws = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        self.access.select(ws, Child::Window(window_id), now);
        self.reveal_selection(ws);
    }

    fn focused_window(&self, ws_id: WorkspaceId) -> Option<WindowId> {
        match self.access.focus_state().workspace(ws_id).selected()? {
            Child::Window(id) => Some(id),
            Child::Container(_) => None,
        }
    }

    fn set_focus(&mut self, window_id: WindowId, now: Instant) {
        let ws = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
        tracing::debug!(prior_workspace = %self.current_workspace(), workspace = %ws, "Core focus requested");
        self.set_workspace_focus(window_id, now);
        self.focus_workspace_with_id(ws);
        self.protect_focus_request(now);
    }

    fn visible_workspaces(&self) -> Vec<WorkspaceId> {
        self.access
            .monitors
            .sorted_ids()
            .into_iter()
            .map(|id| self.access.monitors.get(id).active_workspace())
            .collect()
    }

    fn sync_configuration(&mut self, tiling: TilingConfig) {
        self.access.tiling = tiling.clone();
        self.strategies.apply_config(&mut self.access, &tiling);
    }

    fn delete_window(&mut self, id: WindowId, now: Instant) {
        let window = self.access.windows.get(id);
        let prior_workspace = window.workspace().map(tracing::field::display);
        tracing::info!(
            prior_workspace,
            minimized = window.is_minimized(),
            "Core window removed"
        );
        if window.is_minimized() {
            self.minimized_windows.retain(|&(w, _)| w != id);
        } else {
            let ws_id = window
                .workspace()
                .expect("non-minimized window has a workspace");
            self.access
                .remove_focus_children(ws_id, &[Child::Window(id)], now);
            self.strategies
                .for_workspace_mut(ws_id)
                .detach_window(&mut self.access, id, now);
            self.reveal_selection(ws_id);
        }

        self.access.slots.release(id);
        self.access.windows.delete(id);
    }

    fn mark_urgent(&mut self, id: WindowId) {
        self.access.windows.get_mut(id).urgent = true;
    }

    fn clear_urgency(&mut self, id: WindowId) {
        self.access.windows.get_mut(id).urgent = false;
    }

    fn is_selected(&self, id: WindowId) -> bool {
        let ws = self.current_workspace();
        self.focused_window(ws) == Some(id)
    }

    fn build_published_state(&self) -> crate::publication::PublishedState<U> {
        use crate::publication::DisplayMode as PubDisplayMode;
        use crate::publication::{
            ManagedWindow, PublishedMonitor, PublishedState, PublishedWorkspace,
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
                let active_workspace = m.active_workspace();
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
                    active_workspace,
                    border_thickness: self.access.border(mid),
                    layout: self
                        .strategies
                        .for_workspace(active_workspace)
                        .collect_placements(
                            &self.access,
                            active_workspace,
                            active_workspace == current_ws,
                        ),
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

        let workspaces: Vec<PublishedWorkspace> = self
            .access
            .workspaces
            .sorted_ids()
            .into_iter()
            .filter_map(|ws_id| {
                let ws = self.access.workspaces.get(ws_id);
                if !visible_ws.contains(&ws_id) && !self.workspace_has_windows(ws_id) {
                    return None;
                }
                Some(PublishedWorkspace {
                    id: ws_id,
                    name: ws.name.clone(),
                    monitor: self.access.monitors.get(ws.monitor).handle,
                    attachment: ws.attachment.clone(),
                })
            })
            .collect();

        let focused_window = self
            .focused_window(current_ws)
            .map(|wid| self.window_handle(wid));

        PublishedState {
            appearance: self.config.appearance.clone(),
            animation_enabled: self.config.animation_enabled,
            monitors,
            workspaces,
            windows,
            selected_window: focused_window,
            focused_monitor: self
                .access
                .monitors
                .get(self.access.focused_monitor())
                .handle,
            focused_workspace: current_ws,
        }
    }
}

/// Model state that can be borrowed independently of the active strategy.
pub(super) struct HubAccess<U: crate::UnitKind> {
    pub(super) monitors: MonitorArena<U>,
    focused_monitor: MonitorId,
    pub(super) primary_monitor: MonitorId,
    pub(super) tiling: TilingConfig,
    pub(super) preferred_layouts: PreferredLayouts,
    pub(super) workspaces: Allocator<Workspace>,
    pub(super) windows: Allocator<Window<U>>,
    pub(super) containers: Allocator<Container>,
    pub(super) slots: Slots,
    focus: FocusState,
    /// Until this time, a focus report naming another window marks that window
    /// urgent instead of being adopted.
    focus_adoption_until: Option<Instant>,
}

pub(super) struct FocusAuthority {
    _private: (),
}

#[derive(Debug)]
pub(super) struct WorkspaceFocus {
    history: Vec<Child>,
}

impl WorkspaceFocus {
    pub(super) fn selected(&self) -> Option<Child> {
        self.history.first().copied()
    }

    pub(super) fn history(&self) -> impl Iterator<Item = Child> + '_ {
        self.history.iter().copied()
    }

    pub(super) fn last_window_in(&self, members: &[WindowId]) -> Option<WindowId> {
        self.history().find_map(|child| match child {
            Child::Window(window) if members.contains(&window) => Some(window),
            Child::Window(_) | Child::Container(_) => None,
        })
    }

    fn new() -> Self {
        Self {
            history: Vec::new(),
        }
    }

    fn register(&mut self, child: Child) {
        if !self.history.contains(&child) {
            self.history.push(child);
        }
    }

    fn select(&mut self, child: Child) {
        self.history.retain(|candidate| *candidate != child);
        self.history.insert(0, child);
    }

    fn remove(&mut self, children: &[Child]) {
        self.history
            .retain(|candidate| !children.contains(candidate));
    }
}

#[derive(Debug)]
pub(super) struct FocusState {
    workspaces: FxHashMap<WorkspaceId, WorkspaceFocus>,
}

impl FocusState {
    pub(super) fn workspace(&self, workspace: WorkspaceId) -> &WorkspaceFocus {
        self.workspaces
            .get(&workspace)
            .expect("workspace focus is registered")
    }

    fn new() -> Self {
        Self {
            workspaces: FxHashMap::default(),
        }
    }

    fn register_workspace(&mut self, workspace: WorkspaceId) {
        assert!(
            self.workspaces
                .insert(workspace, WorkspaceFocus::new())
                .is_none(),
            "workspace focus is already registered"
        );
    }

    fn workspace_mut(&mut self, workspace: WorkspaceId) -> &mut WorkspaceFocus {
        self.workspaces
            .get_mut(&workspace)
            .expect("workspace focus is registered")
    }
}

/// The rule for whether a change of the focused monitor, or of a monitor's
/// active workspace, protects the resulting selection with the focus-adoption
/// guard.
#[derive(Clone, Copy, Debug)]
pub(super) enum SwitchProtection {
    OnSelectionChange(Instant),
    Never,
}

impl FocusAuthority {
    fn new() -> Self {
        Self { _private: () }
    }

    fn set_focused_monitor<U: crate::UnitKind>(
        &mut self,
        access: &mut HubAccess<U>,
        monitor: MonitorId,
        protection: SwitchProtection,
    ) {
        let before = protection
            .reads_selection()
            .then(|| access.active_selection());
        access.focused_monitor = monitor;
        protection.apply(access, before);
    }

    fn set_monitor_active_workspace<U: crate::UnitKind>(
        &mut self,
        access: &mut HubAccess<U>,
        monitor: MonitorId,
        workspace: WorkspaceId,
        protection: SwitchProtection,
    ) {
        let before = protection
            .reads_selection()
            .then(|| access.active_selection());
        access
            .monitors
            .set_active_workspace(self, monitor, workspace);
        protection.apply(access, before);
    }
}

impl SwitchProtection {
    fn reads_selection(self) -> bool {
        matches!(self, Self::OnSelectionChange(_))
    }

    fn apply<U: crate::UnitKind>(self, access: &mut HubAccess<U>, before: Option<Option<Child>>) {
        if let (Self::OnSelectionChange(now), Some(before)) = (self, before)
            && access.active_selection() != before
        {
            access.protect_active_selection(now);
        }
    }
}

impl<U: crate::UnitKind> HubAccess<U> {
    pub(super) fn register_window(
        &mut self,
        workspace: WorkspaceId,
        window: WindowId,
        now: Instant,
    ) {
        let history = self.focus.workspace_mut(workspace);
        let was_empty = history.selected().is_none();
        history.register(Child::Window(window));
        if was_empty {
            self.protect_if_active(workspace, now);
        }
    }

    pub(super) fn select(&mut self, workspace: WorkspaceId, child: Child, now: Instant) {
        self.focus.workspace_mut(workspace).select(child);
        self.protect_if_active(workspace, now);
    }

    pub(super) fn remove_focus_children(
        &mut self,
        workspace: WorkspaceId,
        children: &[Child],
        now: Instant,
    ) {
        let history = self.focus.workspace_mut(workspace);
        let before = history.selected();
        history.remove(children);
        if history.selected() != before {
            self.protect_if_active(workspace, now);
        }
    }

    pub(super) fn focused_monitor(&self) -> MonitorId {
        self.focused_monitor
    }

    pub(super) fn focus_state(&self) -> &FocusState {
        &self.focus
    }

    fn clear_focus_history(&mut self, workspace: WorkspaceId, now: Instant) {
        let history = self.focus.workspace_mut(workspace);
        let had_selection = history.selected().is_some();
        history.history.clear();
        if had_selection {
            self.protect_if_active(workspace, now);
        }
    }

    fn active_selection(&self) -> Option<Child> {
        let workspace = self.monitors.get(self.focused_monitor).active_workspace();
        self.focus.workspace(workspace).selected()
    }

    fn protect_if_active(&mut self, workspace: WorkspaceId, now: Instant) {
        if workspace == self.monitors.get(self.focused_monitor).active_workspace() {
            self.protect_active_selection(now);
        }
    }

    fn protect_active_selection(&mut self, now: Instant) {
        let selection = self.active_selection();
        if let Some(Child::Window(window)) = selection {
            self.windows.get_mut(window).urgent = false;
            tracing::debug!(window_handle = %self.windows.get(window).handle, window_id = %window, "Core focus adoption guard started");
        } else {
            tracing::debug!("Core focus adoption guard started");
        }
        self.focus_adoption_until = Some(now + FOCUS_ADOPTION_GUARD);
    }
}

impl<U: crate::UnitKind> HubAccess<U> {
    /// The name of the monitor whose layout entry holds the workspace, which for a
    /// parked workspace is the monitor it was unplugged from rather than its host.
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

    /// Every edge uses this one rounded thickness, so opposite edges never
    /// differ by a pixel.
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
