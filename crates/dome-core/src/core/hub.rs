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
use crate::config::{ActionTarget, Config, KeymapEffects, Keystroke, LuaRuntime};
use crate::geometry::ReservedArea;
use crate::publication::SizeLimits;

/// How long a Dome-driven selection change protects itself from focus
/// observations that name another window.
const FOCUS_ADOPTION_GUARD: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::fixtures;

pub(crate) struct Hub<U: crate::UnitKind> {
    pub(super) access: HubAccess<U>,
    pub(super) strategies: StrategySet<U>,
    /// Each minimized window with the display mode it returns in.
    pub(super) minimized_windows: Vec<(WindowId, DisplayMode<U>)>,
    lua: LuaRuntime,
    config: Config,
    keymaps: Box<dyn KeymapEffects>,
    commands: Vec<crate::CompositorCommand>,
    focus_authority: FocusAuthority,
}

impl<U: crate::UnitKind> Hub<U> {
    #[tracing::instrument(skip_all, fields(window_handle = %handle))]
    pub(crate) fn insert_window(
        &mut self,
        handle: crate::WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        rect: PixelRect<U>,
        now: Instant,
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
        let window_id =
            self.access
                .windows
                .allocate(Window::new(handle, target_workspace, metadata));
        self.attach_window_to_layout(window_id, target_workspace, rect, slot, now);
        tracing::info!(window_handle = %handle, %window_id, workspace = %target_workspace, operation = "insert_window", "Core window admitted");
        tracing::debug!(window_handle = %handle, %window_id, ?rect, ?slot, "Core admission geometry and layout slot");

        true
    }

    pub(crate) fn window_id(&self, handle: crate::WindowHandle) -> Option<WindowId> {
        self.access.windows.find(|window| window.handle == handle)
    }

    /// `primary` must identify a monitor in the snapshot.
    pub(crate) async fn new(
        lua: LuaRuntime,
        config: Config,
        monitors: Vec<ReportedMonitor<U>>,
        primary: crate::MonitorHandle,
        preferred_layouts: PreferredLayouts,
        keymaps: Box<dyn KeymapEffects>,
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
            keymaps,
            commands: Vec::new(),
            focus_authority,
        };

        hub.initialize_monitors(monitors, primary).await?;
        hub.create_named_workspaces();
        let mut construction_error = None;
        let owner = Rc::new_cyclic(|weak: &Weak<RefCell<Self>>| {
            let target: Rc<dyn ActionTarget> = Rc::new(weak.clone());
            if let Err(error) = hub.lua.bind_actions(target) {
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

    pub(crate) fn save_layout(&self) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        (self.lua.platform_operations().save_layout)(
            self.layout_path(),
            self.capture_live_layouts(),
        )
    }

    /// Starts reading a file through the platform, off Core's thread.
    pub(crate) fn read_file(
        &self,
        path: String,
    ) -> LocalBoxFuture<'static, anyhow::Result<String>> {
        (self.lua.platform_operations().read_file)(path)
    }

    /// Installs a reloaded configuration whose reserved areas were evaluated
    /// for the current monitors, and returns the runtime and configuration it
    /// replaces, which the caller drops after its Hub borrow ends. Returns
    /// `None` without changing anything when the monitors changed during the
    /// evaluation.
    pub(crate) fn install_configuration(
        &mut self,
        runtime: LuaRuntime,
        config: Config,
        reserved_areas: Vec<(String, ReservedArea)>,
    ) -> Option<(LuaRuntime, Config)> {
        if !self.reserved_areas_are_current(&reserved_areas) {
            tracing::debug!(
                operation = "reload_config",
                reason = "monitor_topology_changed",
                result = "not_applied",
                "Config reload discarded"
            );
            return None;
        }
        let operations = self.lua.take_platform_operations();
        let retired = (
            std::mem::replace(&mut self.lua, runtime),
            std::mem::replace(&mut self.config, config),
        );
        self.lua.set_platform_operations(operations);
        let tiling = self.config.tiling.clone();
        self.sync_configuration(tiling);
        self.apply_reserved_areas(reserved_areas);
        let published = self.lua.published_keymaps();
        self.keymaps.update_keymaps(published);
        Some(retired)
    }

    #[tracing::instrument(skip(self))]
    pub(crate) fn handle_action(&mut self, action: &Action, now: Instant) -> anyhow::Result<()> {
        tracing::debug!(?action, workspace = %self.current_workspace(), window_handle = ?self.focused_window(self.current_workspace()).map(|id| self.window_handle(id)), operation = "handle_action", "Core action dispatched");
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
            Action::Execute { command } => drop(self.execute(command)),
            Action::Exit => self.exit(),
            Action::Close => self.close_focused_window(),
            Action::UnminimizeWindow { id } => {
                if self.window_id(*id).is_some_and(|id| self.is_minimized(id)) {
                    tracing::debug!(window_handle = %id, window_id = ?self.window_id(*id), operation = "restore", result = "queued", "Core compositor command queued");
                    self.commands.push(crate::CompositorCommand::Restore(*id));
                } else {
                    tracing::debug!(window_handle = %id, window_id = ?self.window_id(*id), operation = "restore", reason = "unknown_or_not_minimized", "Core restore request ignored");
                }
            }
            Action::Mode { name } => self.switch_mode(name),
        }
        Ok(())
    }

    pub(crate) fn launch_completion(
        &self,
        command: &str,
    ) -> LocalBoxFuture<'static, anyhow::Result<()>> {
        (self.lua.platform_operations().launch_completion)(command, &self.config.env)
    }

    pub(crate) fn window_destroyed(&mut self, id: crate::WindowHandle, now: Instant) {
        let Some(id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_destroyed", reason = "unknown_window", "Core observation ignored");
            return;
        };
        self.delete_window(id, now);
    }

    /// Handles an operating-system focus report. A report for a window the
    /// operating system also restored first restores it. When the report is
    /// then adopted, the restoration is part of that adoption and leaves the
    /// guard as it was. During the guard it is an ordinary restoration.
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
        let _span = tracing::debug_span!("focus_adoption", window_handle = %id,
            logical_selection = ?self.focused_window(self.current_workspace()).map(|window| self.window_handle(window)),
            native_focus = %id, deadline = ?self.access.focus_adoption_until).entered();
        let Some(window_id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_focused", reason = "unknown_window", "Core focus observation ignored");
            return;
        };
        if self.is_minimized(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "minimized", "Core focus observation ignored");
            return;
        }
        if self.is_selected(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "already_selected", "Core focus observation accepted without changing selection");
            return;
        }
        if let Some(deadline) = self.access.focus_adoption_until {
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
            self.access.focus_adoption_until = None;
        }
        tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "no_active_adoption_guard", "Core native focus adopted");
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
            tracing::debug!(window_handle = %id, operation = "window_minimized", reason = "unknown_window", "Core observation ignored");
            return;
        };
        self.minimize_window(id, now);
    }

    pub(crate) fn window_restored(&mut self, id: crate::WindowHandle, now: Instant) {
        let Some(window_id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_restored", reason = "unknown_window", "Core observation ignored");
            return;
        };
        if !self.is_minimized(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_restored", reason = "not_minimized", "Core observation ignored");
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

    /// Hands the configured log level and login item setting to the platform.
    pub(crate) fn apply_platform_settings(&self) {
        (self.lua.platform_operations().set_log_level)(self.config.log_level);
        (self.lua.platform_operations().sync_login_item)(self.config.start_at_login);
    }

    pub(crate) fn intent_set_focus(&mut self, id: crate::WindowHandle, now: Instant) {
        tracing::debug!(window_handle = %id, operation = "set_focus", "Core focus intent dispatched");
        let Some(window_id) = self.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "set_focus", reason = "unknown_window", "Core focus intent rejected");
            return;
        };
        self.set_focus(window_id, now);
    }

    #[tracing::instrument(skip(self))]
    pub(crate) fn focus_tab(
        &mut self,
        container_id: ContainerId,
        child: crate::Child,
        now: Instant,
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

    /// Resets every workspace from `preferred_layouts`, including a workspace that no
    /// entry names. A workspace that an entry names but that does not exist yet is
    /// created from that entry.
    #[tracing::instrument(skip(self, preferred_layouts, now))]
    pub(crate) fn apply_preferred_layouts(
        &mut self,
        preferred_layouts: PreferredLayouts,
        now: Instant,
    ) {
        tracing::info!(operation = "apply_layout", "Core workspace layouts reset");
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

    pub(crate) fn config_path(&self) -> String {
        self.lua.config_path().to_owned()
    }

    pub(crate) fn layout_path(&self) -> String {
        self.lua.layout_path().to_owned()
    }

    /// Lets the workspace's strategy bring its selection into view, such as by
    /// scrolling to it, activating its tab or raising it as a float.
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

    /// Sets the focused monitor while the initial topology is built, before
    /// any workspace exists to protect or reveal.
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

    /// A focus request that names or resolves a workspace or monitor protects
    /// the resulting selection, even when it was already selected.
    pub(super) fn protect_focus_request(&mut self, now: Instant) {
        self.access.protect_active_selection(now);
    }

    /// Selects the target a display-mode transition defines. Only a change of
    /// the active selection is protected, because the transition is not a
    /// focus request.
    pub(super) fn promote_mode_transition_target(
        &mut self,
        workspace: WorkspaceId,
        child: Child,
        now: Instant,
    ) {
        let before = self.access.focus.workspace(workspace).selected();
        self.access.focus.workspace_mut(workspace).select(child);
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

    /// Geometry changes invalidate learned limits, including those of minimized windows.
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
        tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace_id, ?mode, ?rect, ?tiling_slot, operation = "attach_window", "Core window attached to layout");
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

    fn execute(
        &self,
        command: &str,
    ) -> LocalBoxFuture<'static, anyhow::Result<std::process::Output>> {
        (self.lua.platform_operations().execute)(command, &self.config.env)
    }

    fn exit(&self) {
        tracing::info!(operation = "exit", "Core shutdown requested");
        (self.lua.platform_operations().exit)();
    }

    fn close_focused_window(&mut self) {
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

    fn switch_mode(&mut self, name: &str) {
        self.keymaps.switch_mode(name);
    }

    /// Adopts an operating-system focus report. Adoption never starts the
    /// guard, including the workspace or monitor switch it needs.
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

    /// Focus `window_id` within its own workspace, without switching workspace.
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

    /// The window that has keyboard focus on the workspace, in any display mode. `None` when
    /// the workspace is empty, a container has focus, or tiling focus is still uninitialized
    /// and no float or fullscreen window has focus.
    fn focused_window(&self, ws_id: WorkspaceId) -> Option<WindowId> {
        match self.access.focus_state().workspace(ws_id).selected()? {
            Child::Window(id) => Some(id),
            Child::Container(_) => None,
        }
    }

    #[tracing::instrument(skip(self, now))]
    fn set_focus(&mut self, window_id: WindowId, now: Instant) {
        tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, prior_workspace = %self.current_workspace(), workspace = ?self.access.windows.get(window_id).workspace(), operation = "set_focus", "Core focus requested");
        let ws = self
            .access
            .windows
            .get(window_id)
            .workspace()
            .expect("non-minimized window has a workspace");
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

    #[tracing::instrument(skip(self, now))]
    fn delete_window(&mut self, id: WindowId, now: Instant) {
        let window = self.access.windows.get(id);
        tracing::info!(window_handle = %window.handle, window_id = %id, prior_workspace = ?window.workspace(), minimized = window.is_minimized(), operation = "delete_window", "Core window removed");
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

    #[tracing::instrument(skip(self, now))]
    fn handle_tiling_action(
        &mut self,
        action: impl Into<TilingAction> + std::fmt::Debug,
        now: Instant,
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
                    tracing::debug!(workspace = %ws_id, prior_window_handle = ?selection_before.map(|id| self.window_handle(id)), window_handle = ?selection_after.map(|id| self.window_handle(id)), "Core layout selection changed");
                }
                tracing::debug!(workspace = %ws_id, result, "Core layout action returned");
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

    fn published_state(&self) -> crate::publication::PublishedState<U> {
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

/// Whether a change of the focused monitor, or of a monitor's active
/// workspace, protects the resulting selection with the focus-adoption guard.
/// A focus request protects its result separately, through
/// [`Hub::protect_focus_request`], because it does so even when nothing changes.
#[derive(Clone, Copy, Debug)]
pub(super) enum SwitchProtection {
    /// Protects the result when the focused monitor's active selection changes,
    /// as a monitor topology change does.
    OnSelectionChange(Instant),
    /// Initialization, adoption of an operating-system focus report, and a
    /// switch whose caller protects the result itself.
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
    /// Adds `window` to the workspace's history behind its selection. A window
    /// that becomes the selection of the focused monitor's active workspace is
    /// protected like any other change of that selection.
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

    /// Selects `child` in the workspace. On the focused monitor's active
    /// workspace this clears the window's urgency and starts the focus-adoption
    /// guard, even when `child` was already selected.
    pub(super) fn select(&mut self, workspace: WorkspaceId, child: Child, now: Instant) {
        self.focus.workspace_mut(workspace).select(child);
        self.protect_if_active(workspace, now);
    }

    /// Removes every one of `children` from the workspace's history in one
    /// step. When that changes the selection of the focused monitor's active
    /// workspace, the new selection is protected.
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

    /// Clears the urgency of the focused monitor's active selection and starts
    /// the focus-adoption guard.
    fn protect_active_selection(&mut self, now: Instant) {
        if let Some(Child::Window(window)) = self.active_selection() {
            self.windows.get_mut(window).urgent = false;
        }
        self.focus_adoption_until = Some(now + FOCUS_ADOPTION_GUARD);
    }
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

/// Lua actions reach the live Hub through its weak owner, so a binding from a
/// replaced VM acts on the current configuration. The Lua actions supply the
/// time, so nothing here reads the clock.
impl<U: crate::UnitKind> ActionTarget for Weak<RefCell<Hub<U>>> {
    fn handle_tiling_action(&self, action: TilingAction, now: Instant) -> anyhow::Result<()> {
        mutate(self, |hub| {
            hub.handle_tiling_action(action, now);
        })
    }

    fn close(&self) -> anyhow::Result<()> {
        mutate(self, |hub| hub.close_focused_window())
    }

    fn exit(&self) -> anyhow::Result<()> {
        running(self)?.borrow().exit();
        Ok(())
    }

    fn switch_mode(&self, name: &str) -> anyhow::Result<()> {
        mutate(self, |hub| hub.switch_mode(name))
    }

    fn execute(
        &self,
        command: &str,
    ) -> anyhow::Result<LocalBoxFuture<'static, anyhow::Result<std::process::Output>>> {
        Ok(running(self)?.borrow().execute(command))
    }
}

fn running<U: crate::UnitKind>(
    owner: &Weak<RefCell<Hub<U>>>,
) -> anyhow::Result<Rc<RefCell<Hub<U>>>> {
    owner
        .upgrade()
        .ok_or_else(|| anyhow::anyhow!("Dome has stopped"))
}

fn mutate<U: crate::UnitKind>(
    owner: &Weak<RefCell<Hub<U>>>,
    operation: impl FnOnce(&mut Hub<U>),
) -> anyhow::Result<()> {
    let owner = running(owner)?;
    let mut hub = owner.borrow_mut();
    operation(&mut hub);
    Ok(())
}
