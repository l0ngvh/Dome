use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures::future::LocalBoxFuture;
use rustc_hash::FxHashMap;
use tokio::time::Instant;

use super::allocator::{Allocator, NodeId};
use super::matcher::{WindowMatcher, WindowMode};
use super::monitor::{MonitorArena, ReportedMonitor};
use super::node::{
    AttributeValue, Container, ContainerId, DisplayMode, FractionalLength,
    InitialWindowObservation, LayoutMembership, Length, LimitObservation, MonitorId, PixelRect,
    Window, WindowAttributes, WindowHookFields, WindowId, WindowMetadataState, WindowSnapshot,
    WorkspaceId,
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

/// A hook invocation built while Hub is borrowed and handed to `Dome` to run.
pub(crate) struct PendingHook {
    future: LocalBoxFuture<'static, ()>,
}

impl PendingHook {
    pub(crate) fn into_future(self) -> LocalBoxFuture<'static, ()> {
        self.future
    }
}

pub(crate) struct Hub<U: crate::UnitKind> {
    pub(super) access: HubAccess<U>,
    pub(super) strategies: StrategySet<U>,
    lua: LuaRuntime,
    config: Config,
    keymaps: Box<dyn KeymapEffects>,
    commands: Vec<crate::CompositorCommand>,
    focus_authority: FocusAuthority,
    /// An unmanaged or still-detecting window that Dome selected. It holds no layout
    /// slot, so it overrides the selection of the current workspace until another
    /// selection replaces it.
    pub(super) unmanaged_selection: Option<WindowId>,
    detected_default_matchers: Rc<Vec<WindowMatcher>>,
    pending_hooks: Vec<PendingHook>,
    /// The `Rc` that owns this Hub, which hook runs reach it through.
    owner: Weak<RefCell<Hub<U>>>,
}

impl<U: crate::UnitKind> Hub<U> {
    #[tracing::instrument(skip_all, fields(window_handle = %handle))]
    pub(crate) fn track_window(
        &mut self,
        handle: crate::WindowHandle,
        initial: InitialWindowObservation<U>,
    ) -> WindowId {
        if let Some(window_id) = self.window_id(handle) {
            return window_id;
        }
        let window_id = self.access.windows.allocate(Window::new(
            handle,
            LayoutMembership::Unmanaged,
            WindowMetadataState::Pending(initial.metadata),
            false,
            SizeLimits::default(),
            initial.first_sight_border_box,
        ));
        tracing::info!(window_handle = %handle, %window_id, operation = "track_window", "Core window lifetime tracked");
        window_id
    }

    pub(crate) fn complete_window_attributes(
        &mut self,
        handle: crate::WindowHandle,
        attributes: WindowAttributes,
        now: Instant,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            return;
        };
        if !matches!(
            self.access.windows.get(window_id).metadata,
            WindowMetadataState::Pending(_)
        ) {
            return;
        }
        let WindowAttributes {
            metadata,
            is_fullscreen,
            is_root,
            elevated,
            native_fullscreen,
        } = attributes;
        let pending = match std::mem::replace(
            &mut self.access.windows.get_mut(window_id).metadata,
            WindowMetadataState::Detected(metadata),
        ) {
            WindowMetadataState::Pending(pending) => pending,
            WindowMetadataState::Detected(_) => unreachable!(),
        };
        let window = self.access.windows.get_mut(window_id);
        if let Some(title) = pending.title {
            window
                .metadata_mut()
                .expect("completion installed metadata")
                .set_title(title);
        }
        let pending_role = pending.macos_role;
        let pending_subrole = pending.macos_subrole;
        if pending_role.is_some() || pending_subrole.is_some() {
            let fields = window.require_metadata().hook_fields();
            let (current_role, current_subrole) = match fields.platform {
                Some(super::node::WindowHookPlatformFields::Macos { role, subrole, .. }) => {
                    (role, subrole)
                }
                _ => (AttributeValue::Absent, AttributeValue::Absent),
            };
            window
                .metadata_mut()
                .expect("completion installed metadata")
                .set_macos_role(
                    pending_role.unwrap_or(current_role),
                    pending_subrole.unwrap_or(current_subrole),
                );
        }
        window.is_fullscreen = is_fullscreen;
        let fields = window.require_metadata().hook_fields();
        let limits = window.limits;
        self.start_window_detection(
            window_id,
            WindowDetection {
                fields,
                is_fullscreen,
                limits,
                is_root,
                elevated,
                native_fullscreen,
            },
            now,
        );
    }

    #[tracing::instrument(skip_all, fields(window_handle = %handle))]
    pub(crate) fn insert_window(
        &mut self,
        handle: crate::WindowHandle,
        snapshot: WindowSnapshot<U>,
        rect: PixelRect<U>,
        now: Instant,
    ) -> bool {
        if let Some(window_id) = self.window_id(handle) {
            tracing::debug!(window_handle = %handle, %window_id, operation = "insert_window", reason = "already_managed", "Core admission ignored");
            return false;
        }
        let hook_fields = snapshot.metadata.hook_fields();
        let is_fullscreen = snapshot.is_fullscreen;
        let limits = snapshot.limits;
        let window_id = self.access.windows.allocate(Window::new(
            handle,
            LayoutMembership::Unmanaged,
            WindowMetadataState::Detected(snapshot.metadata),
            is_fullscreen,
            limits,
            Some(rect),
        ));
        tracing::info!(window_handle = %handle, %window_id, operation = "insert_window", "Core window detection allocated");

        self.start_window_detection(
            window_id,
            WindowDetection {
                fields: hook_fields,
                is_fullscreen,
                limits,
                is_root: None,
                elevated: None,
                native_fullscreen: None,
            },
            now,
        );
        true
    }

    /// Takes every hook invocation built by the last operation so the caller can
    /// start it after releasing the active Hub borrow.
    pub(crate) fn take_pending_hooks(&mut self) -> Vec<PendingHook> {
        std::mem::take(&mut self.pending_hooks)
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
        let detected_default_matchers = Rc::new(Config::bundled_detected_unmanage());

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
            lua,
            config,
            keymaps,
            commands: Vec::new(),
            focus_authority,
            unmanaged_selection: None,
            detected_default_matchers,
            pending_hooks: Vec::new(),
            owner: Weak::new(),
        };

        hub.initialize_monitors(monitors, primary).await?;
        hub.create_named_workspaces();
        let mut construction_error = None;
        let owner = Rc::new_cyclic(|weak: &Weak<RefCell<Self>>| {
            let target: Rc<dyn ActionTarget> = Rc::new(weak.clone());
            if let Err(error) = hub.lua.bind_actions(target) {
                construction_error = Some(error);
            }
            hub.owner = weak.clone();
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
        tracing::debug!(?action, workspace = %self.current_workspace(), window_handle = ?self.selected_window().map(|id| self.window_handle(id)), operation = "handle_action", "Core action dispatched");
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

    /// Ends the window's lifetime. A suspended hook keeps its frozen reads, but
    /// later mode calls fail because its private window identity no longer exists.
    pub(crate) fn retire_window(&mut self, handle: crate::WindowHandle, now: Instant) {
        let Some(id) = self.window_id(handle) else {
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
            logical_selection = ?self.selected_window().map(|window| self.window_handle(window)),
            native_focus = %id, deadline = ?self.access.focus_adoption_until)
        .entered();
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
        match self.access.windows.get(window_id).membership {
            LayoutMembership::Attached { workspace } => {
                self.unmanaged_selection = None;
                self.adopt_focus_child(workspace, Child::Window(window_id));
            }
            LayoutMembership::Unmanaged => {
                self.clear_urgency(window_id);
                self.unmanaged_selection = Some(window_id);
            }
            LayoutMembership::Minimized { .. } => unreachable!("minimized reports return above"),
        }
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
        let accepted = self.strategies.for_workspace_mut(ws_id).handle_action(
            &mut self.access,
            ws_id,
            StrategyAction::TabClicked {
                container_id,
                index,
            },
            now,
        );
        if accepted {
            self.unmanaged_selection = None;
        }
        self.reveal_selection(ws_id);
    }

    pub(crate) fn contains_window(&self, handle: crate::WindowHandle) -> bool {
        self.window_id(handle).is_some()
    }

    /// A title change after detection runs the changed hook. A window still
    /// detecting keeps the title for its detection.
    pub(crate) fn set_window_title(
        &mut self,
        handle: crate::WindowHandle,
        title: String,
        now: Instant,
    ) -> bool {
        let Some(window_id) = self.window_id(handle) else {
            return false;
        };
        let window = self.access.windows.get_mut(window_id);
        let changed_after_detection = match &mut window.metadata {
            WindowMetadataState::Pending(metadata) => {
                if metadata.title.as_deref() == Some(&title) {
                    return false;
                }
                metadata.title = Some(title);
                false
            }
            WindowMetadataState::Detected(metadata) => {
                if metadata.title() == Some(&title) {
                    return false;
                }
                metadata.set_title(title);
                true
            }
        };
        tracing::trace!(window_handle = %window.handle, %window_id, operation = "set_window_title", "Core window title changed");
        if changed_after_detection {
            self.enqueue_changed_hook(window_id, now);
        }
        true
    }

    /// Learned limits change a window's hook inputs, so a change runs the changed hook.
    #[tracing::instrument(skip(self, handle, now), fields(window_handle = %handle))]
    pub(crate) fn set_window_constraint(
        &mut self,
        handle: crate::WindowHandle,
        observed: LimitObservation<U>,
        now: Instant,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            tracing::trace!(window_handle = %handle, ?observed, operation = "set_window_constraint", reason = "unknown_window", "Core observation ignored");
            return;
        };
        let prior = self.access.windows.get(window_id).limits;
        let window = self.access.windows.get(window_id);
        match window.workspace().filter(|_| window.is_managed()) {
            Some(ws_id) => self
                .strategies
                .for_workspace_mut(ws_id)
                .update_window_size_limits(&mut self.access, window_id, observed),
            None => self
                .access
                .windows
                .get_mut(window_id)
                .limits
                .apply_observation(observed),
        }
        let current = self.access.windows.get(window_id).limits;
        tracing::trace!(window_handle = %self.window_handle(window_id), %window_id, ?observed, limits = ?current, operation = "set_window_constraint", "Core window constraints applied");
        if prior != current
            && matches!(
                self.access.windows.get(window_id).metadata,
                WindowMetadataState::Detected(_)
            )
        {
            self.enqueue_changed_hook(window_id, now);
        }
    }

    /// macOS re-reads role and subrole during its periodic inventory. A change runs
    /// the changed hook.
    pub(crate) fn set_window_role(
        &mut self,
        handle: crate::WindowHandle,
        role: AttributeValue<String>,
        subrole: AttributeValue<String>,
        now: Instant,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            tracing::trace!(window_handle = %handle, ?role, ?subrole, operation = "set_window_role", reason = "unknown_window", "Core observation ignored");
            return;
        };
        let window = self.access.windows.get_mut(window_id);
        let (changed, changed_after_detection) = match &mut window.metadata {
            WindowMetadataState::Pending(metadata) => {
                let role_changed = metadata.macos_role.as_ref() != Some(&role);
                let subrole_changed = metadata.macos_subrole.as_ref() != Some(&subrole);
                metadata.macos_role = Some(role);
                metadata.macos_subrole = Some(subrole);
                let changed = role_changed || subrole_changed;
                (changed, false)
            }
            WindowMetadataState::Detected(metadata) => {
                let changed = metadata.set_macos_role(role, subrole);
                (changed, true)
            }
        };
        if changed {
            tracing::debug!(window_handle = %handle, %window_id, operation = "set_window_role", "Core window role or subrole changed");
            if changed_after_detection {
                self.enqueue_changed_hook(window_id, now);
            }
        }
    }

    /// Records the `is_fullscreen` flag hooks read. A change runs no hook, because
    /// Dome's own placements change it.
    pub(crate) fn set_window_fullscreen_observation(
        &mut self,
        handle: crate::WindowHandle,
        value: bool,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            tracing::trace!(window_handle = %handle, is_fullscreen = value, operation = "set_window_fullscreen_observation", reason = "unknown_window", "Core observation ignored");
            return;
        };
        let window = self.access.windows.get_mut(window_id);
        if window.is_fullscreen != value {
            tracing::debug!(window_handle = %handle, %window_id, prior = window.is_fullscreen, observed = value, operation = "set_window_fullscreen_observation", "Core window fullscreen observation changed");
            window.is_fullscreen = value;
        }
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
        self.unmanaged_selection = None;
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
        self.access.windows.sorted_ids().into_iter().any(|id| {
            let w = self.access.windows.get(id);
            w.is_managed() && w.workspace() == Some(ws_id)
        })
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
        let (display_mode, tiling_slot) = match mode {
            WindowMode::Tiling => (DisplayMode::Tiling, slot),
            WindowMode::Float => (DisplayMode::Float { border_box: rect }, None),
            WindowMode::Fullscreen => (DisplayMode::Fullscreen, None),
        };
        tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace_id, ?display_mode, ?rect, ?tiling_slot, operation = "attach_window", "Core window attached to layout");
        self.strategies
            .for_workspace_mut(workspace_id)
            .attach_window(
                &mut self.access,
                window_id,
                workspace_id,
                display_mode,
                tiling_slot,
                now,
            );
        self.access.register_window(workspace_id, window_id, now);
        if let Some(id) = slot {
            self.access.slots.hold(id, window_id);
        }
        self.reveal_selection(workspace_id);
        self.keep_selection_on_attached(window_id);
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
    fn start_window_detection(
        &mut self,
        window_id: WindowId,
        detection: WindowDetection<U>,
        now: Instant,
    ) {
        let WindowDetection {
            fields,
            is_fullscreen,
            limits,
            is_root,
            elevated,
            native_fullscreen,
        } = detection;
        let slot = self.access.slots.find_free_slot(
            self.access
                .windows
                .get(window_id)
                .metadata()
                .expect("detected window has metadata"),
        );
        if let Some(slot) = slot {
            let workspace = self.access.slots.get(slot).workspace;
            let mode = self.access.slots.get(slot).mode;
            let rect = self.recovery_geometry(window_id, workspace);
            if self.access.windows.get(window_id).is_minimized() {
                let display_mode = window_mode_to_display_mode(mode, rect);
                let window = self.access.windows.get_mut(window_id);
                window.membership = LayoutMembership::Minimized {
                    resume: Some(display_mode),
                };
                self.access.slots.hold(slot, window_id);
            } else {
                self.attach_window_to_layout(window_id, workspace, rect, Some(slot), now);
            }
        }

        let (snapshot_mode, snapshot_workspace) = self.hook_mode_and_workspace(window_id);
        let bundled_match = {
            let metadata = self
                .access
                .windows
                .get(window_id)
                .metadata()
                .expect("detected window has metadata");
            self.detected_default_matchers
                .iter()
                .any(|matcher| metadata.matches_window_matcher(matcher))
        };
        let unmanage = crate::config::lua::hooks::should_detected_default_unmanage(
            &fields,
            is_fullscreen,
            is_root,
            elevated,
            native_fullscreen,
            bundled_match,
        );
        let default_result = if unmanage {
            self.set_window_mode(window_id, HookWindowMode::Unmanaged, now)
        } else if slot.is_none() {
            let mode = if is_fullscreen {
                HookWindowMode::Fullscreen
            } else {
                HookWindowMode::Tiling
            };
            self.set_window_mode(window_id, mode, now)
        } else {
            Ok(())
        };
        if let Err(error) = default_result {
            tracing::warn!(%window_id, %error, operation = "detected_default", "Detected default failed; configured hook skipped");
            return;
        }

        if self.lua.on_window_detected().is_some() {
            let active = Rc::new(Cell::new(true));
            let snapshot = crate::config::lua::hooks::HookWindowSnapshot {
                fields,
                mode: snapshot_mode,
                workspace: snapshot_workspace,
                is_fullscreen,
                limits: hook_limit_values(limits),
            };
            let future = self.build_detected_user_hook(window_id, snapshot, active.clone());
            self.pending_hooks.push(PendingHook { future });
        }
    }

    fn set_window_mode(
        &mut self,
        window_id: WindowId,
        mode: HookWindowMode,
        now: Instant,
    ) -> mlua::Result<()> {
        if !self.access.windows.contains(window_id) {
            return Err(mlua::Error::runtime("window no longer exists"));
        }
        let handle = self.access.windows.get(window_id).handle;
        let Some(requested) = mode.managed() else {
            self.unmanage_window(window_id, now);
            return Ok(());
        };

        let membership = self.access.windows.get(window_id).membership;
        match membership {
            LayoutMembership::Minimized { resume } => {
                if resume.is_some_and(|mode| display_mode_matches_window_mode(mode, requested)) {
                    return Ok(());
                }
                let workspace = self.current_workspace();
                let recovery_geometry = self.recovery_geometry(window_id, workspace);
                self.access.windows.get_mut(window_id).membership = LayoutMembership::Minimized {
                    resume: Some(window_mode_to_display_mode(requested, recovery_geometry)),
                };
                tracing::debug!(window_handle = %handle, %window_id, ?requested, operation = "set_window_mode", result = "resume_updated", "Minimized window mode updated");
            }
            LayoutMembership::Unmanaged => {
                let workspace = self.current_workspace();
                self.attach_with_mode(window_id, workspace, requested, now);
                tracing::info!(window_handle = %handle, %window_id, workspace = %workspace, ?requested, operation = "set_window_mode", result = "attached", "Window mode applied");
            }
            LayoutMembership::Attached { workspace } => {
                let current = self.window_display_mode(window_id, workspace);
                let requested_display = match requested {
                    WindowMode::Tiling => crate::publication::DisplayMode::Tiling,
                    WindowMode::Float => crate::publication::DisplayMode::Float,
                    WindowMode::Fullscreen => crate::publication::DisplayMode::Fullscreen,
                };
                if current == requested_display {
                    return Ok(());
                }
                let fallback_float_border_box = self.recovery_geometry(window_id, workspace);
                self.strategies
                    .for_workspace_mut(workspace)
                    .change_window_mode(
                        &mut self.access,
                        window_id,
                        requested,
                        fallback_float_border_box,
                        now,
                    );
                self.reveal_selection(workspace);
                tracing::info!(window_handle = %handle, %window_id, workspace = %workspace, ?requested, operation = "set_window_mode", result = "replaced", "Window mode applied");
            }
        }
        Ok(())
    }

    fn unmanage_window(&mut self, window_id: WindowId, now: Instant) {
        let window = self.access.windows.get(window_id);
        let handle = window.handle;
        match window.membership {
            LayoutMembership::Unmanaged | LayoutMembership::Minimized { resume: None } => {
                tracing::debug!(window_handle = %handle, %window_id, operation = "unmanage_window", reason = "already_unmanaged", "Unmanage request ignored");
            }
            LayoutMembership::Attached { .. } | LayoutMembership::Minimized { resume: Some(_) } => {
                let was_selected = self.selected_window() == Some(window_id);
                let guard = self.access.focus_adoption_until;
                if self.access.windows.get(window_id).is_minimized() {
                    self.access.windows.get_mut(window_id).membership =
                        LayoutMembership::Minimized { resume: None };
                } else if let Some(ws_id) = self.access.windows.get(window_id).workspace() {
                    self.access
                        .remove_focus_children(ws_id, &[Child::Window(window_id)], now);
                    self.strategies.for_workspace_mut(ws_id).detach_window(
                        &mut self.access,
                        window_id,
                        now,
                    );
                    self.reveal_selection(ws_id);
                    self.access.windows.get_mut(window_id).membership = LayoutMembership::Unmanaged;
                }
                self.access.slots.release(window_id);
                if was_selected {
                    // The window stays selected through the unmanaged override,
                    // so its removal from the layout protects nothing.
                    self.unmanaged_selection = Some(window_id);
                    self.access.focus_adoption_until = guard;
                }
                tracing::info!(window_handle = %handle, %window_id, operation = "unmanage_window", "Window unmanaged from managed");
            }
        }
    }

    /// The logical selection: the selected unmanaged window, otherwise the focused
    /// window of the current workspace.
    fn selected_window(&self) -> Option<WindowId> {
        self.unmanaged_selection
            .or_else(|| self.focused_window(self.current_workspace()))
    }

    fn recovery_geometry(&self, window_id: WindowId, workspace: WorkspaceId) -> PixelRect<U> {
        let first_sight_border_box = self.access.windows.get(window_id).first_sight_border_box;
        let monitor = self.access.workspaces.get(workspace).monitor;
        recovery_geometry(
            first_sight_border_box,
            self.access.monitors.get(monitor).work_area,
        )
    }

    /// Attaches a window to `workspace` in `mode` without a layout slot, using the
    /// first-sight rectangle or the target work area for a float.
    fn attach_with_mode(
        &mut self,
        window_id: WindowId,
        workspace: WorkspaceId,
        mode: WindowMode,
        now: Instant,
    ) {
        self.access
            .windows
            .get_mut(window_id)
            .set_workspace(Some(workspace));
        let rect = self.recovery_geometry(window_id, workspace);
        let display_mode = window_mode_to_display_mode(mode, rect);
        self.strategies.for_workspace_mut(workspace).attach_window(
            &mut self.access,
            window_id,
            workspace,
            display_mode,
            None,
            now,
        );
        self.access.register_window(workspace, window_id, now);
        self.reveal_selection(workspace);
        self.keep_selection_on_attached(window_id);
    }

    /// A selected unmanaged window that joins the layout stays selected through
    /// its workspace's selection rather than the unmanaged override. The
    /// selected window does not change, so nothing is protected.
    fn keep_selection_on_attached(&mut self, window_id: WindowId) {
        if self.unmanaged_selection == Some(window_id) {
            self.unmanaged_selection = None;
            let workspace = self
                .access
                .windows
                .get(window_id)
                .workspace()
                .expect("attached window has a workspace");
            self.adopt_focus_child(workspace, Child::Window(window_id));
        }
    }

    fn hook_mode_and_workspace(
        &self,
        window_id: WindowId,
    ) -> (
        &'static str,
        Option<crate::config::lua::hooks::HookWorkspace>,
    ) {
        let window = self.access.windows.get(window_id);
        let mode = match window.membership {
            LayoutMembership::Unmanaged | LayoutMembership::Minimized { resume: None } => {
                "unmanaged"
            }
            LayoutMembership::Attached { workspace } => {
                match self.window_display_mode(window_id, workspace) {
                    crate::publication::DisplayMode::Tiling => "tiling",
                    crate::publication::DisplayMode::Float => "float",
                    crate::publication::DisplayMode::Fullscreen => "fullscreen",
                }
            }
            LayoutMembership::Minimized { resume: Some(mode) } => match mode {
                DisplayMode::Tiling => "tiling",
                DisplayMode::Float { .. } => "float",
                DisplayMode::Fullscreen => "fullscreen",
            },
        };
        let workspace_id = window.workspace().or_else(|| {
            self.access
                .slots
                .held_slot(window_id)
                .map(|slot| self.access.slots.get(slot).workspace)
        });
        let workspace = workspace_id.map(|workspace_id| {
            let workspace = self.access.workspaces.get(workspace_id);
            crate::config::lua::hooks::HookWorkspace {
                name: workspace.name.clone(),
                monitor: self.access.origin_monitor_name(workspace_id),
            }
        });
        (mode, workspace)
    }

    fn build_detected_user_hook(
        &self,
        window_id: WindowId,
        snapshot: crate::config::lua::hooks::HookWindowSnapshot,
        active: Rc<Cell<bool>>,
    ) -> LocalBoxFuture<'static, ()> {
        let owner = self.owner.clone();
        let lua = self.lua.lua_vm().clone();
        let configured = self.lua.on_window_detected().cloned();

        Box::pin(async move {
            if let Some(configured) = configured {
                let mode_callback = hook_mode_callback(
                    owner.clone(),
                    active.clone(),
                    window_id,
                    Hub::set_window_mode,
                );
                let window = crate::config::lua::hooks::HookWindow::new(
                    snapshot,
                    active.clone(),
                    window_id,
                    mode_callback,
                );
                match lua.create_userdata(window) {
                    Ok(window) => {
                        if let Err(error) = configured.call_async::<()>(window).await {
                            tracing::warn!(%window_id, %error, operation = "on_window_detected", "Detected hook failed");
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%window_id, %error, operation = "on_window_detected", "Failed to create hook window");
                    }
                }
            }

            active.set(false);
            drop(lua);
        })
    }

    fn enqueue_changed_hook(&mut self, window_id: WindowId, now: Instant) {
        let (fields, is_fullscreen, limits) = self.window_hook_snapshot(window_id);
        let (snapshot_mode, snapshot_workspace) = self.hook_mode_and_workspace(window_id);
        if crate::config::lua::hooks::should_changed_default_unmanage(&fields) {
            if let Err(error) = self.set_window_mode(window_id, HookWindowMode::Unmanaged, now) {
                tracing::warn!(%window_id, %error, operation = "changed_default", "Changed default failed; configured hook skipped");
                return;
            }
            tracing::debug!(%window_id, operation = "changed_default", result = "unmanaged", "Changed default unmanaged window");
        }

        if self.lua.on_window_state_changed().is_some() {
            let active = Rc::new(Cell::new(true));
            let snapshot = crate::config::lua::hooks::HookWindowSnapshot {
                fields,
                mode: snapshot_mode,
                workspace: snapshot_workspace,
                is_fullscreen,
                limits,
            };
            let future = self.build_changed_user_hook(window_id, snapshot, active.clone());
            self.pending_hooks.push(PendingHook { future });
        }
    }

    fn build_changed_user_hook(
        &self,
        window_id: WindowId,
        snapshot: crate::config::lua::hooks::HookWindowSnapshot,
        active: Rc<Cell<bool>>,
    ) -> LocalBoxFuture<'static, ()> {
        let owner = self.owner.clone();
        let lua = self.lua.lua_vm().clone();
        let configured = self.lua.on_window_state_changed().cloned();

        Box::pin(async move {
            if let Some(configured) = configured {
                let mode_callback = hook_mode_callback(
                    owner.clone(),
                    active.clone(),
                    window_id,
                    Hub::set_window_mode,
                );
                let window = crate::config::lua::hooks::HookWindow::new(
                    snapshot,
                    active.clone(),
                    window_id,
                    mode_callback,
                );
                match lua.create_userdata(window) {
                    Ok(window) => {
                        if let Err(error) = configured.call_async::<()>(window).await {
                            tracing::warn!(%window_id, %error, operation = "on_window_state_changed", "Changed hook failed");
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%window_id, %error, operation = "on_window_state_changed", "Failed to create hook window");
                    }
                }
            }

            active.set(false);
            drop(lua);
        })
    }

    fn window_hook_snapshot(
        &self,
        window_id: WindowId,
    ) -> (WindowHookFields, bool, [Option<f64>; 4]) {
        let window = self.access.windows.get(window_id);
        (
            window
                .metadata()
                .expect("detected window has metadata")
                .hook_fields(),
            window.is_fullscreen,
            hook_limit_values(window.limits),
        )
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
        if let Some(id) = self.selected_window()
            && self.access.windows.contains(id)
        {
            tracing::debug!(window_handle = %self.window_handle(id), window_id = %id, operation = "close", result = "queued", "Core compositor command queued");
            self.commands
                .push(crate::CompositorCommand::Close(self.window_handle(id)));
        } else {
            tracing::debug!(
                operation = "close",
                reason = "no_selection",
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
        let window = self.access.windows.get(window_id);
        tracing::debug!(window_handle = %window.handle, %window_id, prior_workspace = %self.current_workspace(), workspace = ?window.workspace(), detected = window.is_detected(), operation = "set_focus", "Core focus requested");
        match window.membership {
            LayoutMembership::Attached { workspace } => {
                self.unmanaged_selection = None;
                self.set_workspace_focus(window_id, now);
                self.focus_workspace_with_id(workspace);
                self.protect_focus_request(now);
            }
            LayoutMembership::Unmanaged => {
                self.unmanaged_selection = Some(window_id);
                self.clear_urgency(window_id);
                self.access.focus_adoption_until = Some(now + FOCUS_ADOPTION_GUARD);
            }
            LayoutMembership::Minimized { .. } => {}
        }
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
        tracing::info!(window_handle = %window.handle, window_id = %id, detected = window.is_detected(), prior_workspace = ?window.workspace(), minimized = window.is_minimized(), operation = "delete_window", "Core window removed");
        match window.membership {
            LayoutMembership::Unmanaged | LayoutMembership::Minimized { .. } => {
                // Neither state participates in a strategy.
            }
            LayoutMembership::Attached { workspace } => {
                self.access
                    .remove_focus_children(workspace, &[Child::Window(id)], now);
                self.strategies.for_workspace_mut(workspace).detach_window(
                    &mut self.access,
                    id,
                    now,
                );
                self.reveal_selection(workspace);
            }
        }

        self.access.slots.release(id);
        self.access.windows.delete(id);

        if self.unmanaged_selection == Some(id) {
            self.unmanaged_selection = None;
        }
    }

    fn mark_urgent(&mut self, id: WindowId) {
        self.access.windows.get_mut(id).urgent = true;
    }

    fn clear_urgency(&mut self, id: WindowId) {
        self.access.windows.get_mut(id).urgent = false;
    }

    fn is_selected(&self, id: WindowId) -> bool {
        self.selected_window() == Some(id)
    }

    #[tracing::instrument(skip(self, now))]
    fn handle_tiling_action(
        &mut self,
        action: impl Into<TilingAction> + std::fmt::Debug,
        now: Instant,
    ) -> bool {
        match action.into() {
            TilingAction::Strategy(action) => {
                if let Some(id) = self.unmanaged_selection {
                    tracing::debug!(?action, window_handle = %self.window_handle(id), %id, membership = ?self.access.windows.get(id).membership, "Core layout action skipped for unmanaged selection");
                    return false;
                }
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
            if matches!(w.metadata, WindowMetadataState::Pending(_)) || !w.is_managed() {
                continue;
            }
            let minimized = w.is_minimized();
            let display_mode = if minimized {
                match w.membership {
                    LayoutMembership::Minimized { resume: Some(mode) } => {
                        Some(to_pub_display_mode(mode))
                    }
                    LayoutMembership::Minimized { resume: None } => None,
                    _ => unreachable!(),
                }
            } else {
                let ws = w
                    .workspace()
                    .expect("managed non-minimized window has a workspace");
                Some(self.window_display_mode(wid, ws))
            };
            windows.insert(
                w.handle,
                ManagedWindow {
                    metadata: w
                        .metadata()
                        .expect("detected window has metadata")
                        .clone_box(),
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

        let selected_window = self.selected_window().map(|wid| self.window_handle(wid));

        PublishedState {
            appearance: self.config.appearance.clone(),
            monitors,
            workspaces,
            windows,
            selected_window,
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

struct WindowDetection<U> {
    fields: WindowHookFields,
    is_fullscreen: bool,
    limits: SizeLimits<U>,
    is_root: Option<bool>,
    elevated: Option<bool>,
    native_fullscreen: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HookWindowMode {
    Tiling,
    Float,
    Fullscreen,
    Unmanaged,
}

impl From<Option<WindowMode>> for HookWindowMode {
    fn from(mode: Option<WindowMode>) -> Self {
        match mode {
            Some(WindowMode::Tiling) => Self::Tiling,
            Some(WindowMode::Float) => Self::Float,
            Some(WindowMode::Fullscreen) => Self::Fullscreen,
            None => Self::Unmanaged,
        }
    }
}

impl HookWindowMode {
    fn managed(self) -> Option<WindowMode> {
        match self {
            Self::Tiling => Some(WindowMode::Tiling),
            Self::Float => Some(WindowMode::Float),
            Self::Fullscreen => Some(WindowMode::Fullscreen),
            Self::Unmanaged => None,
        }
    }
}

fn recovery_geometry<U: Copy>(
    first_sight_border_box: Option<PixelRect<U>>,
    target_work_area: PixelRect<U>,
) -> PixelRect<U> {
    first_sight_border_box.unwrap_or(target_work_area)
}

fn display_mode_matches_window_mode<U>(display_mode: DisplayMode<U>, mode: WindowMode) -> bool {
    matches!(
        (display_mode, mode),
        (DisplayMode::Tiling, WindowMode::Tiling)
            | (DisplayMode::Float { .. }, WindowMode::Float)
            | (DisplayMode::Fullscreen, WindowMode::Fullscreen)
    )
}

fn window_mode_to_display_mode<U: Copy>(
    mode: WindowMode,
    border_box: PixelRect<U>,
) -> DisplayMode<U> {
    match mode {
        WindowMode::Tiling => DisplayMode::Tiling,
        WindowMode::Float => DisplayMode::Float { border_box },
        WindowMode::Fullscreen => DisplayMode::Fullscreen,
    }
}

/// Minimum width, minimum height, maximum width and maximum height, as hooks read them.
fn hook_limit_values<U>(limits: SizeLimits<U>) -> [Option<f64>; 4] {
    [
        limits.min_width.map(|limit| limit.value()),
        limits.min_height.map(|limit| limit.value()),
        limits.max_width.map(|limit| limit.value()),
        limits.max_height.map(|limit| limit.value()),
    ]
}

/// The mode setter a hook window calls. It refuses after the invocation ends, after
/// Dome stops, or after the window is gone.
fn hook_mode_callback<U: crate::UnitKind>(
    owner: Weak<RefCell<Hub<U>>>,
    active: Rc<Cell<bool>>,
    window_id: WindowId,
    apply: fn(&mut Hub<U>, WindowId, HookWindowMode, Instant) -> mlua::Result<()>,
) -> crate::config::lua::hooks::ModeCallback {
    Rc::new(move |mode| {
        if !active.get() {
            return Err("hook invocation has ended".to_string());
        }
        let Some(owner) = owner.upgrade() else {
            return Err("Dome has stopped".to_string());
        };
        // Lua calls this during a poll, which carries no time.
        apply(
            &mut owner.borrow_mut(),
            window_id,
            mode.into(),
            Instant::now(),
        )
        .map_err(|error| error.to_string())
    })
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
