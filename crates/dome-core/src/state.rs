use std::cell::RefCell;
use std::rc::Rc;

use futures::future::LocalBoxFuture;

use crate::action::Action;
use crate::config::{Config, KeymapEffects, Keystroke, LuaRuntime};
use crate::core::{Hub, StrategyAction};
use crate::{
    Child, ContainerId, FractionalLength, LimitObservation, Logical, MonitorHandle, PixelRect,
    PreferredLayouts, ReportedMonitor, ReservedArea, UnitKind, WindowHandle, WindowMetadata,
};

pub(crate) struct DomeState<U: UnitKind> {
    hub: Hub<U>,
    lua: LuaRuntime<U>,
    config: Config,
    keymaps: Box<dyn KeymapEffects>,
    commands: Vec<crate::CompositorCommand>,
    focus_adoption_until: Option<std::time::Instant>,
}

impl<U: UnitKind> DomeState<U> {
    /// `primary` must identify a monitor in the snapshot.
    pub(crate) async fn new(
        mut lua: LuaRuntime<U>,
        config: Config,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
        layouts: PreferredLayouts,
        keymaps: Box<dyn KeymapEffects>,
    ) -> anyhow::Result<Rc<RefCell<Self>>> {
        let hub = Hub::new(monitors, primary, config.tiling.clone(), layouts, |names| {
            lua.evaluate_reserved_areas(names)
        })
        .await?;
        let mut construction_error = None;
        let owner = Rc::new_cyclic(|weak| {
            if let Err(error) = lua.bind_actions(weak.clone()) {
                construction_error = Some(error);
            }
            RefCell::new(Self {
                hub,
                lua,
                config,
                keymaps,
                commands: Vec::new(),
                focus_adoption_until: None,
            })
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

    pub(crate) fn monitor_names(&self) -> Vec<String> {
        self.hub.monitor_names()
    }

    pub(crate) fn reserved_areas_are_current(
        &self,
        reserved_areas: &[(String, ReservedArea)],
    ) -> bool {
        self.hub.reserved_areas_are_current(reserved_areas)
    }

    pub(crate) fn apply_reserved_areas(
        &mut self,
        reserved_areas: Vec<(String, ReservedArea)>,
    ) -> bool {
        self.hub.apply_reserved_areas(reserved_areas)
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
                dome.hub.sync_configuration(tiling);
                dome.hub.apply_reserved_areas(reserved_areas);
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
        now: std::time::Instant,
    ) -> anyhow::Result<()> {
        let selection_before = self.hub.focused_window(self.hub.current_workspace());
        tracing::debug!(?action, workspace = %self.hub.current_workspace(), window_handle = ?selection_before.map(|id| self.hub.window_handle(id)), operation = "handle_action", "Core action dispatched");
        match action {
            Action::Focus { target } => {
                self.hub.handle_tiling_action(target);
            }
            Action::Move { target } => {
                self.hub.handle_tiling_action(target);
            }
            Action::Toggle { target } => {
                self.hub.handle_tiling_action(target);
            }
            Action::Master { target } => {
                self.hub.handle_tiling_action(target);
            }
            Action::Grow => {
                self.hub.handle_tiling_action(StrategyAction::Grow);
            }
            Action::Shrink => {
                self.hub.handle_tiling_action(StrategyAction::Shrink);
            }
            Action::Execute { command } => drop(self.execute(command)),
            Action::Exit => {
                tracing::info!(operation = "exit", "Core shutdown requested");
                (self.lua.platform_operations().exit)();
            }
            Action::Close => {
                if let Some(id) = self.hub.focused_window(self.hub.current_workspace())
                    && self.hub.contains_window(id)
                {
                    tracing::debug!(window_handle = %self.hub.window_handle(id), window_id = %id, operation = "close", result = "queued", "Core compositor command queued");
                    self.commands
                        .push(crate::CompositorCommand::Close(self.hub.window_handle(id)));
                } else {
                    tracing::debug!(
                        operation = "close",
                        reason = "no_managed_selection",
                        "Core close request ignored"
                    );
                }
            }
            Action::UnminimizeWindow { id } => {
                if self
                    .hub
                    .window_id(*id)
                    .is_some_and(|id| self.hub.is_minimized(id))
                {
                    tracing::debug!(window_handle = %id, window_id = ?self.hub.window_id(*id), operation = "restore", result = "queued", "Core compositor command queued");
                    self.commands.push(crate::CompositorCommand::Restore(*id));
                } else {
                    tracing::debug!(window_handle = %id, window_id = ?self.hub.window_id(*id), operation = "restore", reason = "unknown_or_not_minimized", "Core restore request ignored");
                }
            }
            Action::Mode { name } => self.keymaps.switch_mode(name),
        }
        let selection_after = self.hub.focused_window(self.hub.current_workspace());
        if selection_after != selection_before {
            if let Some(id) = selection_after {
                self.hub.clear_urgency(id);
            }
            self.focus_adoption_until = Some(now + std::time::Duration::from_millis(500));
            tracing::debug!(prior_window_handle = ?selection_before.map(|id| self.hub.window_handle(id)), window_handle = ?selection_after.map(|id| self.hub.window_handle(id)), focus_adoption_until = ?self.focus_adoption_until, operation = "handle_action", "Core selection changed and focus adoption guard armed");
        }
        Ok(())
    }

    pub(crate) fn launch_completion(
        &self,
        command: &str,
    ) -> futures::future::LocalBoxFuture<'static, anyhow::Result<()>> {
        (self.lua.platform_operations().launch_completion)(command, &self.config.env)
    }

    pub(crate) fn execute(
        &self,
        command: &str,
    ) -> LocalBoxFuture<'static, anyhow::Result<std::process::Output>> {
        (self.lua.platform_operations().execute)(command, &self.config.env)
    }

    /// Applies a complete, nonempty snapshot of distinct monitor handles.
    /// `primary` must identify a monitor in the snapshot. Invalid runtime
    /// input is logged and leaves the prior topology untouched.
    pub(crate) fn apply_monitors(
        &mut self,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
    ) {
        self.hub.apply_monitors(monitors, primary)
    }

    pub(crate) fn insert_window(
        &mut self,
        id: WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        rect: PixelRect<U>,
        corner_radius: FractionalLength<Logical>,
    ) -> bool {
        self.hub.insert_window(id, metadata, rect, corner_radius)
    }

    pub(crate) fn set_window_corner_radius(
        &mut self,
        handle: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    ) {
        if let Some(id) = self.hub.window_id(handle)
            && !self.hub.is_minimized(id)
        {
            self.hub.set_window_corner_radius(id, corner_radius);
        }
    }

    pub(crate) fn contains_window(&self, id: WindowHandle) -> bool {
        self.hub.window_id(id).is_some()
    }

    pub(crate) fn window_destroyed(&mut self, id: WindowHandle) {
        let Some(id) = self.hub.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_destroyed", reason = "unknown_window", "Core observation ignored");
            return;
        };
        self.hub.delete_window(id);
    }

    pub(crate) fn window_focused(&mut self, id: WindowHandle, now: std::time::Instant) {
        let _span = tracing::debug_span!("focus_adoption", window_handle = %id,
            logical_selection = ?self.hub.focused_window(self.hub.current_workspace()).map(|window| self.hub.window_handle(window)),
            native_focus = %id, deadline = ?self.focus_adoption_until).entered();
        let Some(window_id) = self.hub.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_focused", reason = "unknown_window", "Core focus observation ignored");
            return;
        };
        if self.hub.is_minimized(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "minimized", "Core focus observation ignored");
            return;
        }
        if self.hub.is_selected(window_id) {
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
                self.hub.mark_urgent(window_id);
                return;
            }
            tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", "Core focus adoption guard expired");
            self.focus_adoption_until = None;
        }
        tracing::debug!(window_handle = %id, %window_id, operation = "window_focused", reason = "no_active_adoption_guard", "Core native focus adopted");
        self.hub.clear_urgency(window_id);
        self.hub.set_focus(window_id);
    }

    pub(crate) fn window_minimized(&mut self, id: WindowHandle) {
        let Some(id) = self.hub.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_minimized", reason = "unknown_window", "Core observation ignored");
            return;
        };
        self.hub.minimize_window(id);
    }

    pub(crate) fn window_restored(&mut self, id: WindowHandle) {
        let Some(window_id) = self.hub.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "window_restored", reason = "unknown_window", "Core observation ignored");
            return;
        };
        if !self.hub.is_minimized(window_id) {
            tracing::debug!(window_handle = %id, %window_id, operation = "window_restored", reason = "not_minimized", "Core observation ignored");
            return;
        }
        self.hub.unminimize_window(window_id);
    }

    pub(crate) fn focus_tab(
        &mut self,
        container: ContainerId,
        child: Child,
        now: std::time::Instant,
    ) {
        tracing::debug!(
            ?container,
            ?child,
            operation = "focus_tab",
            "Core tab focus requested"
        );
        let child = match child {
            Child::Window(handle) => {
                let Some(id) = self.hub.window_id(handle) else {
                    return;
                };
                crate::core::Child::Window(id)
            }
            Child::Container(id) => crate::core::Child::Container(id),
        };
        let selection_before = self.hub.focused_window(self.hub.current_workspace());
        self.hub.focus_tab(container, child);
        let selection_after = self.hub.focused_window(self.hub.current_workspace());
        if selection_after != selection_before {
            if let Some(id) = selection_after {
                self.hub.clear_urgency(id);
            }
            self.focus_adoption_until = Some(now + std::time::Duration::from_millis(500));
        }
    }

    pub(crate) fn set_window_title(&mut self, id: WindowHandle, title: String) -> bool {
        let Some(id) = self.hub.window_id(id) else {
            return false;
        };
        if self.hub.is_minimized(id) {
            return false;
        }
        self.hub.set_window_title(id, title)
    }

    pub(crate) fn set_window_constraint(
        &mut self,
        id: WindowHandle,
        observed: LimitObservation<U>,
    ) {
        let Some(id) = self.hub.window_id(id) else {
            tracing::trace!(window_handle = %id, ?observed, operation = "set_window_constraint", reason = "unknown_window", "Core observation ignored");
            return;
        };
        if self.hub.is_minimized(id) {
            tracing::trace!(window_handle = %self.hub.window_handle(id), window_id = %id, ?observed, operation = "set_window_constraint", reason = "minimized", "Core observation ignored");
            return;
        }
        self.hub.set_window_constraint(id, observed);
    }

    pub(crate) fn set_fullscreen(&mut self, id: WindowHandle) {
        let Some(id) = self.hub.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "set_fullscreen", reason = "unknown_window", "Core observation ignored");
            return;
        };
        if self.hub.is_minimized(id) {
            tracing::debug!(window_handle = %self.hub.window_handle(id), window_id = %id, operation = "set_fullscreen", reason = "minimized", "Core observation ignored");
            return;
        }
        self.hub.set_fullscreen(id);
    }

    pub(crate) fn unset_fullscreen(&mut self, id: WindowHandle) {
        let Some(id) = self.hub.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "unset_fullscreen", reason = "unknown_window", "Core observation ignored");
            return;
        };
        if self.hub.is_minimized(id) {
            tracing::debug!(window_handle = %self.hub.window_handle(id), window_id = %id, operation = "unset_fullscreen", reason = "minimized", "Core observation ignored");
            return;
        }
        self.hub.unset_fullscreen(id);
    }

    pub(crate) fn apply_preferred_layouts(&mut self, layouts: PreferredLayouts) {
        self.hub.apply_preferred_layouts(layouts);
    }

    pub(crate) fn capture_live_layouts(&self) -> PreferredLayouts {
        self.hub.capture_live_layouts()
    }

    pub(crate) fn take_update(&mut self) -> crate::DomeUpdate<U> {
        crate::DomeUpdate {
            state: self.hub.published_state(&self.config),
            commands: std::mem::take(&mut self.commands),
        }
    }

    pub(crate) fn apply_initial_settings(&self) {
        (self.lua.platform_operations().set_log_level)(self.config.log_level);
        (self.lua.platform_operations().sync_login_item)(self.config.start_at_login);
    }

    pub(crate) fn window_id(&self, window: WindowHandle) -> Option<crate::core::WindowId> {
        self.hub.window_id(window)
    }

    pub(crate) fn intent_set_focus(&mut self, id: WindowHandle, now: std::time::Instant) {
        tracing::debug!(window_handle = %id, operation = "set_focus", "Core focus intent dispatched");
        let Some(window_id) = self.hub.window_id(id) else {
            tracing::debug!(window_handle = %id, operation = "set_focus", reason = "unknown_window", "Core focus intent rejected");
            return;
        };
        let selection_before = self.hub.focused_window(self.hub.current_workspace());
        self.hub.clear_urgency(window_id);
        self.hub.set_focus(window_id);
        let selection_after = self.hub.focused_window(self.hub.current_workspace());
        if selection_after != selection_before {
            self.focus_adoption_until = Some(now + std::time::Duration::from_millis(500));
        }
    }
}

#[cfg(test)]
pub(crate) use tests::fixtures;

#[cfg(test)]
mod tests {
    pub(crate) mod fixtures;

    use super::DomeState;
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::action::{Action, FocusTarget, MonitorTarget, MoveTarget};
    use crate::config::{LogLevel, LuaRuntime};
    use crate::publication::{Attachment, CompositorCommand};
    use crate::tests::fixtures::configuration::config_source;
    use crate::tests::fixtures::effects::{ConfigurationEffect, RecordingEffects};
    use crate::tests::fixtures::keymap::RecordingKeymap;
    use crate::tests::fixtures::test_dome::TestMetadata;
    use crate::{
        FractionalLength, Logical, MonitorHandle, PixelRect, PreferredLayouts, ReportedMonitor,
        WindowHandle,
    };
    use crate::{LimitObservation, LimitUpdate};

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_topology_selects_primary_and_exposes_every_monitor() {
        let mut east = reported("east", 100, 21);
        east.cg_display_id = Some(21);
        east.gdi_device = Some("DISPLAY21".into());
        let core = boot_with_topology(
            Rc::new(RefCell::new(RecordingEffects::default())),
            Ok(config_source("return {}")),
            vec![east, reported("primary", 0, 22), reported("west", -100, 23)],
            MonitorHandle::new(22),
            PreferredLayouts::default(),
        )
        .await;
        let state = core.borrow_mut().take_update().state;
        assert_eq!(state.focused_monitor, MonitorHandle::new(22));
        assert_eq!(state.monitors.len(), 3);
        for (name, x, display_id, device) in [
            ("east", 100, Some(21), Some("DISPLAY21")),
            ("primary", 0, None, None),
            ("west", -100, None, None),
        ] {
            let monitor = state
                .monitors
                .iter()
                .find(|monitor| monitor.unique_name == name)
                .unwrap();
            assert_eq!(monitor.work_area.x().value(), x);
            assert_eq!(monitor.cg_display_id, display_id);
            assert_eq!(monitor.gdi_device.as_deref(), device);
        }
        let placements = core.borrow().hub.get_visible_placements();
        assert_eq!(placements.focused_monitor, MonitorHandle::new(22));
        assert_eq!(
            placements
                .monitors
                .iter()
                .map(|monitor| (monitor.monitor_id, monitor.work_area))
                .collect::<Vec<_>>(),
            [
                (MonitorHandle::new(21), PixelRect::new(100, 0, 100, 80)),
                (MonitorHandle::new(22), PixelRect::new(0, 0, 100, 80)),
                (MonitorHandle::new(23), PixelRect::new(-100, 0, 100, 80)),
            ]
        );
        let workspaces = &state.workspaces;
        assert_eq!(workspaces.len(), 3);
        assert!(workspaces.iter().all(|workspace| {
            workspace.name == "0"
                && state
                    .monitors
                    .iter()
                    .any(|monitor| monitor.active_workspace == workspace.id)
                && workspace.attachment == Attachment::Attached
        }));
        assert_eq!(
            workspaces
                .iter()
                .find(|workspace| workspace.id == state.focused_workspace)
                .unwrap()
                .monitor,
            MonitorHandle::new(22)
        );
        open_focused(&mut core.borrow_mut(), 1);
        for (name, id) in [("east", 2), ("west", 3)] {
            core.borrow_mut()
                .handle_action(
                    &Action::Focus {
                        target: FocusTarget::Monitor {
                            target: MonitorTarget::Name(name.into()),
                        },
                    },
                    tokio::time::Instant::now().into_std(),
                )
                .unwrap();
            open_focused(&mut core.borrow_mut(), id);
        }
        let placements = core.borrow().hub.get_visible_placements();
        for (monitor, window) in placements.monitors.iter().zip([2, 1, 3]) {
            let crate::core::MonitorLayout::Normal { tiling_windows, .. } = &monitor.layout else {
                panic!("normal layout expected");
            };
            assert_eq!(tiling_windows.len(), 1);
            assert_eq!(tiling_windows[0].id, WindowHandle::new(window));
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_duplicate_names_load_default_and_named_saved_workspaces() {
        let layouts = PreferredLayouts::from_lua(
            "layout.lua",
            r#"
            return {
                ["same #1"] = {
                    ["0"] = { layout = "partition_tree", tree = { title = "window 1" } },
                    code = { layout = "partition_tree", tree = { title = "window 3" } },
                },
                ["same #2"] = {
                    ["0"] = { layout = "partition_tree", tree = { title = "window 2" } },
                    code = { layout = "partition_tree", tree = { title = "window 4" } },
                },
                same = { ["0"] = { layout = "partition_tree", tree = { title = "window 5" } } },
            }
        "#,
        )
        .unwrap();
        let core = boot_with_topology(
            Rc::new(RefCell::new(RecordingEffects::default())),
            Ok(config_source("return {}")),
            vec![reported("same", 100, 31), reported("same", 0, 32)],
            MonitorHandle::new(31),
            layouts,
        )
        .await;
        assert_eq!(core.borrow().monitor_names(), ["same #2", "same #1"]);
        for (window, handle, workspace) in
            [(1, 32, "0"), (2, 31, "0"), (3, 32, "code"), (4, 31, "code")]
        {
            open_focused(&mut core.borrow_mut(), window);
            let placements = core.borrow().hub.get_visible_placements();
            assert_eq!(placements.focused_monitor, MonitorHandle::new(handle));
            assert_eq!(placements.focused_window, Some(WindowHandle::new(window)));
            let state = core.borrow_mut().take_update().state;
            assert_eq!(
                state
                    .workspaces
                    .iter()
                    .find(|workspace| workspace.id == state.focused_workspace)
                    .unwrap()
                    .name,
                workspace
            );
        }
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Monitor {
                        target: MonitorTarget::Name("same #1".into()),
                    },
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        tokio::time::advance(std::time::Duration::from_millis(500)).await;
        open_focused(&mut core.borrow_mut(), 5);
        let placements = core.borrow().hub.get_visible_placements();
        assert_eq!(placements.focused_monitor, MonitorHandle::new(32));
        assert_eq!(placements.focused_window, Some(WindowHandle::new(5)));
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_reserved_areas_receive_final_names_once_per_monitor() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_topology(
            effects.clone(),
            Ok(config_source(r#"
                local calls = {}
                local tops = { ["same #1"] = 3, ["same #2"] = 7, other = 11 }
                return {
                    reserved_area = function(monitor)
                        table.insert(calls, monitor.name)
                        coroutine.yield()
                        return { top = tops[monitor.name] }
                    end,
                    keymaps = { main = { x = function(a) a.execute(table.concat(calls, ',')) end } },
                }
            "#)),
            vec![reported("same", 100, 41), reported("other", 200, 42), reported("same", 0, 43)],
            MonitorHandle::new(42),
            PreferredLayouts::default(),
        ).await;
        let binding = core.borrow().run_binding("main", &"x".parse().unwrap());
        binding.await.unwrap();
        assert_eq!(effects.borrow().executed, ["same #2,other,same #1"]);
        assert_eq!(
            core.borrow()
                .hub
                .get_visible_placements()
                .monitors
                .iter()
                .map(|monitor| monitor.work_area)
                .collect::<Vec<_>>(),
            [
                PixelRect::new(100, 7, 100, 73),
                PixelRect::new(200, 11, 100, 69),
                PixelRect::new(0, 3, 100, 77)
            ]
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn monitor_batch_placements_keep_caller_handles_and_initial_primary() {
        let core = boot().await;
        let primary = MonitorHandle::new(132);
        open_focused(&mut core.borrow_mut(), 1);
        let assigned = apply(
            &core,
            vec![
                (None, reported("east", 100, 100)),
                (Some(primary), reported("primary", 0, 101)),
                (None, reported("west", -100, 102)),
            ],
            primary,
        )
        .await;
        let placements = core.borrow().hub.get_visible_placements();
        for (id, x) in assigned.iter().zip([100, 0, -100]) {
            let monitor = placements
                .monitors
                .iter()
                .find(|monitor| monitor.monitor_id == *id)
                .unwrap();
            assert_eq!(monitor.work_area, PixelRect::new(x, 0, 100, 80));
        }
        assert_eq!(placements.focused_monitor, primary);
        assert!(placements.contains_window(WindowHandle::new(1)));
        apply(
            &core,
            vec![
                (Some(assigned[2]), reported("west", -200, 103)),
                (Some(assigned[0]), reported("east", 200, 104)),
                (Some(primary), reported("primary", 0, 105)),
            ],
            primary,
        )
        .await;
        let placements = core.borrow().hub.get_visible_placements();
        for (id, x) in [assigned[2], assigned[0], primary]
            .into_iter()
            .zip([-200, 200, 0])
        {
            let monitor = placements
                .monitors
                .iter()
                .find(|monitor| monitor.monitor_id == id)
                .unwrap();
            assert_eq!(monitor.work_area, PixelRect::new(x, 0, 100, 80));
        }
        assert_eq!(core.borrow_mut().take_update().state.workspaces.len(), 3);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn primary_role_moves_to_fresh_identity_with_layout_and_parked_workspaces() {
        let core = boot().await;
        let old_primary = MonitorHandle::new(132);
        apply(
            &core,
            vec![
                (Some(old_primary), reported("primary", 0, 106)),
                (None, reported("east", 100, 107)),
            ],
            old_primary,
        )
        .await;
        open_focused(&mut core.borrow_mut(), 1);
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Monitor {
                        target: MonitorTarget::Name("east".into()),
                    },
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        open_focused(&mut core.borrow_mut(), 2);
        let fresh_primary = apply(
            &core,
            vec![(None, reported("east", 0, 108))],
            MonitorHandle::new(108),
        )
        .await[0];
        assert_eq!(
            core.borrow_mut().take_update().state.focused_monitor,
            fresh_primary
        );
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(1))
        );
        let workspaces = core.borrow_mut().take_update().state.workspaces;
        assert_eq!(workspaces.len(), 2);
        assert!(workspaces.iter().any(|workspace| workspace.attachment
            == Attachment::Parked {
                origin: "east".into()
            }));
        let returned = apply(
            &core,
            vec![
                (Some(fresh_primary), reported("primary", 0, 109)),
                (None, reported("east", 100, 110)),
            ],
            fresh_primary,
        )
        .await[1];
        let placements = core.borrow().hub.get_visible_placements();
        let east = placements
            .monitors
            .iter()
            .find(|monitor| monitor.monitor_id == returned)
            .unwrap();
        let crate::core::MonitorLayout::Normal { tiling_windows, .. } = &east.layout else {
            panic!("normal layout expected");
        };
        assert_eq!(tiling_windows.len(), 1);
        assert_eq!(tiling_windows[0].id, WindowHandle::new(2));
        assert!(
            core.borrow_mut()
                .take_update()
                .state
                .workspaces
                .iter()
                .all(|workspace| workspace.attachment == Attachment::Attached)
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn monitor_batch_names_use_the_complete_desired_set() {
        let core = boot().await;
        let primary = MonitorHandle::new(132);
        let assigned = apply(
            &core,
            vec![
                (None, reported("same", 100, 111)),
                (Some(primary), reported("primary", 0, 112)),
                (None, reported("same", 100, 113)),
            ],
            primary,
        )
        .await;
        let first = assigned[0];
        let names = core.borrow().monitor_names();
        assert_eq!(names.len(), 3);
        for name in ["primary", "same #1", "same #2"] {
            assert!(names.iter().any(|actual| actual == name));
        }
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Monitor {
                        target: MonitorTarget::Name("same #2".into()),
                    },
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        open_focused(&mut core.borrow_mut(), 1);
        apply(
            &core,
            vec![
                (Some(primary), reported("primary", 0, 114)),
                (Some(first), reported("same", 100, 115)),
            ],
            primary,
        )
        .await;
        assert!(
            core.borrow_mut()
                .take_update()
                .state
                .workspaces
                .iter()
                .any(|workspace| workspace.attachment
                    == Attachment::Parked {
                        origin: "same #2".into()
                    })
        );
        apply(
            &core,
            vec![
                (None, reported("same", 100, 116)),
                (Some(first), reported("same", 100, 117)),
                (Some(primary), reported("primary", 0, 118)),
            ],
            primary,
        )
        .await;
        assert!(
            core.borrow_mut()
                .take_update()
                .state
                .workspaces
                .iter()
                .all(|workspace| workspace.attachment == Attachment::Attached)
        );
        assert!(
            core.borrow()
                .hub
                .get_visible_placements()
                .contains_window(WindowHandle::new(1))
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn apply_reserved_areas_rejects_a_changed_complete_name_set() {
        for replacement_names in [
            vec!["primary"],
            vec!["primary", "renamed"],
            vec!["primary", "east", "new"],
        ] {
            let core = boot_with_effects(
            Rc::new(RefCell::new(RecordingEffects::default())),
            Ok(config_source(
                "local calls = 0\nreturn { reserved_area = function() calls += 1 local top = calls coroutine.yield() return { top = top } end }",
            )),
        )
        .await;
            let primary = MonitorHandle::new(132);
            let east = apply(
                &core,
                vec![
                    (Some(primary), reported("primary", 0, 119)),
                    (None, reported("east", 100, 120)),
                ],
                primary,
            )
            .await[1];
            open_focused(&mut core.borrow_mut(), 1);
            let mut evaluation = core.borrow().evaluate_reserved_areas();
            assert!(futures::poll!(evaluation.as_mut()).is_pending());
            let inputs = inputs(
                replacement_names
                    .into_iter()
                    .zip([Some(primary), Some(east), None])
                    .enumerate()
                    .map(|(index, (name, id))| (id, reported(name, index as i32 * 100, 121)))
                    .collect(),
            );
            core.borrow_mut().apply_monitors(inputs, primary);
            let monitors = core.borrow_mut().take_update().state.monitors;
            let placements = frames(&core.borrow());
            let margins = evaluation.await;
            assert!(!core.borrow_mut().apply_reserved_areas(margins));
            assert_eq!(core.borrow_mut().take_update().state.monitors, monitors);
            assert_eq!(frames(&core.borrow()), placements);
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn apply_reserved_areas_allows_geometry_changes_and_out_of_order_completions() {
        let core = boot_with_effects(
        Rc::new(RefCell::new(RecordingEffects::default())),
        Ok(config_source("local calls = 0\nreturn { reserved_area = function() calls += 1 local top = calls coroutine.yield() return { top = top } end }")),
    ).await;
        let primary = MonitorHandle::new(132);
        open_focused(&mut core.borrow_mut(), 1);
        let mut older = core.borrow().evaluate_reserved_areas();
        assert!(futures::poll!(older.as_mut()).is_pending());
        let mut changed = reported("primary", 20, 122);
        changed.work_area = PixelRect::new(20, 30, 180, 90);
        core.borrow_mut()
            .apply_monitors(inputs(vec![(Some(primary), changed)]), primary);
        let newer = core.borrow().evaluate_reserved_areas();
        let newer = newer.await;
        assert!(core.borrow_mut().apply_reserved_areas(newer));
        assert_eq!(
            core.borrow().hub.get_visible_placements().monitors[0].work_area,
            PixelRect::new(20, 33, 180, 87)
        );
        let newer_frames = frames(&core.borrow());
        let older = older.await;
        assert!(core.borrow_mut().apply_reserved_areas(older));
        let placements = core.borrow().hub.get_visible_placements();
        assert_eq!(placements.monitors[0].monitor_id, primary);
        assert_eq!(
            placements.monitors[0].work_area,
            PixelRect::new(20, 32, 180, 88)
        );
        assert_ne!(frames(&core.borrow()), newer_frames);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn apply_reserved_areas_remaps_same_names_to_current_monitor_ids() {
        let core = boot_with_effects(
        Rc::new(RefCell::new(RecordingEffects::default())),
        Ok(config_source("return { reserved_area = function(monitor) coroutine.yield() return { top = if monitor.name == 'primary' then 3 else 7 } end }")),
    ).await;
        let primary = MonitorHandle::new(132);
        apply(
            &core,
            vec![
                (Some(primary), reported("primary", 0, 123)),
                (None, reported("east", 100, 124)),
            ],
            primary,
        )
        .await;
        open_focused(&mut core.borrow_mut(), 1);
        let mut evaluation = core.borrow().evaluate_reserved_areas();
        assert!(futures::poll!(evaluation.as_mut()).is_pending());
        let reports = inputs(vec![
            (None, reported("east", 300, 125)),
            (None, reported("primary", 200, 126)),
        ]);
        let assigned: Vec<_> = reports.iter().map(|report| report.handle).collect();
        core.borrow_mut()
            .apply_monitors(reports, MonitorHandle::new(126));
        let current_east = assigned[0];
        let current_primary = assigned[1];
        let margins = evaluation.await;
        assert!(core.borrow_mut().apply_reserved_areas(margins));
        assert_eq!(
            core.borrow_mut().take_update().state.focused_monitor,
            current_primary
        );
        let placements = core.borrow().hub.get_visible_placements();
        assert_eq!(
            placements
                .monitors
                .iter()
                .map(|monitor| (monitor.monitor_id, monitor.work_area))
                .collect::<Vec<_>>(),
            vec![
                (current_east, PixelRect::new(300, 7, 100, 73)),
                (current_primary, PixelRect::new(200, 3, 100, 77)),
            ]
        );
        assert!(placements.contains_window(WindowHandle::new(1)));
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn apply_topology_preserves_margins_by_existing_id_through_rename_and_primary_change() {
        let core = boot_with_effects(
        Rc::new(RefCell::new(RecordingEffects::default())),
        Ok(config_source("return { reserved_area = function(monitor) return { top = if monitor.name == 'primary' then 3 else 7 } end }")),
    ).await;
        let primary = MonitorHandle::new(132);
        let east = apply(
            &core,
            vec![
                (Some(primary), reported("primary", 0, 127)),
                (None, reported("east", 100, 128)),
            ],
            primary,
        )
        .await[1];
        open_focused(&mut core.borrow_mut(), 1);
        let reports = inputs(vec![
            (Some(east), reported("renamed", 200, 129)),
            (None, reported("new", 300, 130)),
        ]);
        let added = reports[1].handle;
        core.borrow_mut().apply_monitors(reports, east);
        let placements = core.borrow().hub.get_visible_placements();
        assert_eq!(
            placements
                .monitors
                .iter()
                .map(|monitor| (monitor.monitor_id, monitor.work_area))
                .collect::<Vec<_>>(),
            vec![
                (east, PixelRect::new(200, 7, 100, 73)),
                (added, PixelRect::new(300, 0, 100, 80)),
            ]
        );
        assert!(placements.contains_window(WindowHandle::new(1)));
        core.borrow_mut().apply_monitors(
            inputs(vec![(None, reported("renamed", 400, 131))]),
            MonitorHandle::new(131),
        );
        assert_eq!(
            core.borrow().hub.get_visible_placements().monitors[0].work_area,
            PixelRect::new(400, 0, 100, 80)
        );
        assert!(
            core.borrow()
                .hub
                .get_visible_placements()
                .contains_window(WindowHandle::new(1))
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn save_captures_before_waiting_and_apply_restores_the_saved_frames() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
        open_focused(&mut core.borrow_mut(), 1);
        open_focused(&mut core.borrow_mut(), 2);
        let original = frames(&core.borrow());
        let (finished, completion) = futures::channel::oneshot::channel();
        effects
            .borrow_mut()
            .layout_save_completions
            .push_back(Box::pin(async { completion.await? }));
        let mut saving = core.borrow().save_layout();
        assert_eq!(effects.borrow().layout_saves.len(), 1);
        std::future::poll_fn(|context| {
            assert!(saving.as_mut().poll(context).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        core.borrow_mut()
            .handle_action(
                &Action::Move {
                    target: MoveTarget::Left,
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        assert_ne!(frames(&core.borrow()), original);
        finished.send(Ok(())).unwrap();
        saving.await.unwrap();

        let (path, saved) = effects.borrow_mut().layout_saves.pop().unwrap();
        assert_eq!(path, "chosen-layout.lua");
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("layout.lua");
        saved.save(&file).unwrap();
        let source = std::fs::read_to_string(file).unwrap();
        effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async { Ok(source) }));
        let applying = core.borrow().apply_layout();
        applying.await.unwrap();
        assert_eq!(frames(&core.borrow()), original);
        assert_eq!(effects.borrow().file_reads, ["chosen-layout.lua"]);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn pending_apply_releases_the_borrow_and_does_not_retain_the_owner() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
        open_focused(&mut core.borrow_mut(), 1);
        open_focused(&mut core.borrow_mut(), 2);
        let (finished, completion) = futures::channel::oneshot::channel();
        effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async { completion.await? }));
        let original = frames(&core.borrow());
        let mut applying = core.borrow().apply_layout();
        std::future::poll_fn(|context| {
            assert!(applying.as_mut().poll(context).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        assert_eq!(frames(&core.borrow()), original);
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Left,
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(1))
        );
        let owner = Rc::downgrade(&core);
        drop(core);
        assert!(owner.upgrade().is_none());
        finished.send(Ok("return {}".to_owned())).unwrap();
        assert_eq!(
            applying.await.unwrap_err().to_string(),
            "application stopped"
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn explicit_layout_failures_leave_live_frames_untouched() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
        open_focused(&mut core.borrow_mut(), 1);
        open_focused(&mut core.borrow_mut(), 2);
        let original = frames(&core.borrow());
        let (sender, canceled) = futures::channel::oneshot::channel::<anyhow::Result<String>>();
        drop(sender);
        effects.borrow_mut().file_sources.extend([
            Box::pin(async { Err(anyhow::anyhow!("read failed")) })
                as futures::future::LocalBoxFuture<'static, anyhow::Result<String>>,
            Box::pin(async { Ok("error('invalid layout')".to_owned()) }),
            Box::pin(async { canceled.await? }),
        ]);
        for expected in ["read failed", "chosen-layout.lua", "canceled"] {
            let applying = core.borrow().apply_layout();
            let error = applying.await.unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            assert_eq!(frames(&core.borrow()), original);
        }
        effects
            .borrow_mut()
            .layout_save_completions
            .push_back(Box::pin(async { Err(anyhow::anyhow!("save failed")) }));
        let saving = core.borrow().save_layout();
        assert_eq!(saving.await.unwrap_err().to_string(), "save failed");
        assert_eq!(frames(&core.borrow()), original);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn reload_preserves_layout_path_and_apply_owner() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
        let saving = core.borrow().save_layout();
        saving.await.unwrap();
        assert_eq!(effects.borrow().layout_saves[0].0, "chosen-layout.lua");
        effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async { Ok(config_source("return {}")) }));
        let reloading = core.borrow().reload();
        reloading.await.unwrap();
        assert_eq!(effects.borrow().file_reads, ["config.lua"]);
        open_focused(&mut core.borrow_mut(), 1);
        open_focused(&mut core.borrow_mut(), 2);
        let before = frames(&core.borrow());
        effects.borrow_mut().file_sources.push_back(Box::pin(async {
        Ok(r#"return { primary = { ["0"] = { layout = "partition_tree", tree = { split = "vertical", children = { { title = "window 1" }, { title = "window 2" } } } } } }"#.to_owned())
    }));
        let applying = core.borrow().apply_layout();
        applying.await.unwrap();
        assert_ne!(frames(&core.borrow()), before);
        assert_eq!(
            effects.borrow().file_reads,
            ["config.lua", "chosen-layout.lua"]
        );
        assert_eq!(core.borrow().config_path(), "config.lua");
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn launch_completion_waits_for_launch_without_retaining_core_or_waiting_for_exit() {
        for succeeds in [false, true] {
            let effects = Rc::new(RefCell::new(RecordingEffects::default()));
            let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
            let (finish, finished) = futures::channel::oneshot::channel();
            effects
                .borrow_mut()
                .launch_completions
                .push_back(Box::pin(async move { finished.await? }));
            let mut launching = core.borrow_mut().launch_completion("launch-only");
            assert_eq!(effects.borrow().launched, ["launch-only"]);
            assert!(effects.borrow().executed.is_empty());
            assert!(futures::poll!(&mut launching).is_pending());
            let weak = Rc::downgrade(&core);
            drop(core);
            assert!(weak.upgrade().is_none());
            finish
                .send(if succeeds {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!("launch failed"))
                })
                .unwrap();
            let result = launching.await;
            if succeeds {
                result.unwrap();
            } else {
                assert_eq!(result.unwrap_err().to_string(), "launch failed");
            }
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn action_effects_are_immediate_and_propagate_errors() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
        core.borrow_mut()
            .handle_action(&Action::Grow, tokio::time::Instant::now().into_std())
            .unwrap();
        open_focused(&mut core.borrow_mut(), 1);
        core.borrow_mut()
            .handle_action(&Action::Close, tokio::time::Instant::now().into_std())
            .unwrap();
        drop(core.borrow().launch_completion("launch-only"));
        core.borrow_mut()
            .handle_action(
                &Action::Execute {
                    command: "captured-and-dropped".to_owned(),
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        core.borrow_mut()
            .handle_action(&Action::Exit, tokio::time::Instant::now().into_std())
            .unwrap();
        assert_eq!(effects.borrow().launched, ["launch-only"]);
        assert_eq!(effects.borrow().executed, ["captured-and-dropped"]);
        assert!(effects.borrow().exited);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn admission_and_readmission_use_handles_and_stale_observations_do_nothing() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(
            effects.clone(),
            Ok(config_source(
                "return { ignore = { { title = 'ignored' } } }",
            )),
        )
        .await;
        let handle = WindowHandle::new(isize::MAX);
        let frame = PixelRect::<Logical>::new(0, 0, 100, 80);
        let insert = |core: &mut DomeState<Logical>, title: &str| {
            core.insert_window(
                handle,
                Box::new(TestMetadata {
                    title: Some(title.to_owned()),
                    process: None,
                }),
                frame,
                FractionalLength::ZERO,
            )
        };
        assert!(!insert(&mut core.borrow_mut(), "ignored"));
        core.borrow_mut()
            .set_window_corner_radius(handle, FractionalLength::new(12.0));
        assert!(!core.borrow().contains_window(handle));
        assert_eq!(
            core.borrow_mut()
                .take_update()
                .state
                .windows
                .get(&handle)
                .map(|window| window.minimized),
            None
        );
        assert!(insert(&mut core.borrow_mut(), "first"));
        assert!(!insert(&mut core.borrow_mut(), "duplicate"));
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            None
        );
        core.borrow_mut()
            .window_focused(handle, tokio::time::Instant::now().into_std());
        core.borrow_mut().window_minimized(handle);
        {
            let core = core.borrow();
            let state = core.hub.published_state(&core.config);
            assert!(state.windows[&handle].minimized);
            assert_eq!(state.windows[&handle].metadata.title(), Some("first"));
        }
        core.borrow_mut().window_destroyed(handle);
        {
            let mut core = core.borrow_mut();
            core.window_destroyed(handle);
            core.set_window_corner_radius(handle, FractionalLength::new(12.0));
            core.window_focused(handle, tokio::time::Instant::now().into_std());
            core.window_focused(handle, tokio::time::Instant::now().into_std());
            assert!(!core.set_window_title(handle, "stale".to_owned()));
            core.set_window_constraint(handle, crate::LimitObservation::default());
            core.window_minimized(handle);
            core.window_restored(handle);
            core.set_fullscreen(handle);
            core.unset_fullscreen(handle);
            core.handle_action(
                &Action::UnminimizeWindow { id: handle },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        }
        assert!(!core.borrow().contains_window(handle));
        assert!(insert(&mut core.borrow_mut(), "replacement"));
        let visible = core.borrow().hub.get_visible_placements();
        let crate::core::MonitorLayout::Normal { tiling_windows, .. } = &visible.monitors[0].layout
        else {
            panic!("normal layout expected");
        };
        assert_eq!(tiling_windows[0].corner_radius, FractionalLength::ZERO);
        core.borrow_mut().window_minimized(handle);
        {
            let core = core.borrow();
            let state = core.hub.published_state(&core.config);
            assert!(state.windows[&handle].minimized);
            assert_eq!(state.windows[&handle].metadata.title(), Some("replacement"));
            assert_eq!(
                state
                    .windows
                    .values()
                    .filter(|window| window.minimized)
                    .count(),
                1
            );
        }
        core.borrow_mut()
            .handle_action(
                &Action::UnminimizeWindow { id: handle },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        assert_eq!(
            core.borrow().commands,
            &[CompositorCommand::Restore(handle)]
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn immediate_window_effects_validate_membership_without_changing_it() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
        let id = WindowHandle::new(1);
        let restore = Action::UnminimizeWindow { id };
        core.borrow_mut()
            .handle_action(&Action::Close, tokio::time::Instant::now().into_std())
            .unwrap();
        core.borrow_mut()
            .handle_action(&restore, tokio::time::Instant::now().into_std())
            .unwrap();
        assert!(core.borrow().commands.is_empty());
        open_focused(&mut core.borrow_mut(), 1);
        core.borrow_mut()
            .handle_action(&restore, tokio::time::Instant::now().into_std())
            .unwrap();
        assert!(core.borrow().commands.is_empty());
        core.borrow_mut()
            .handle_action(&Action::Close, tokio::time::Instant::now().into_std())
            .unwrap();
        assert_eq!(core.borrow().commands, &[CompositorCommand::Close(id)]);
        assert!(
            core.borrow()
                .hub
                .get_visible_placements()
                .contains_window(id)
        );
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Workspace {
                        name: "other".into(),
                        monitor: None,
                    },
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        core.borrow_mut()
            .handle_action(&restore, tokio::time::Instant::now().into_std())
            .unwrap();
        assert!(
            !core
                .borrow()
                .commands
                .iter()
                .any(|c| matches!(c, CompositorCommand::Restore(_)))
        );
        core.borrow_mut().window_minimized(id);
        core.borrow_mut().take_update();
        core.borrow_mut()
            .handle_action(&restore, tokio::time::Instant::now().into_std())
            .unwrap();
        core.borrow_mut()
            .handle_action(&restore, tokio::time::Instant::now().into_std())
            .unwrap();
        assert_eq!(
            core.borrow()
                .commands
                .iter()
                .filter(|c| matches!(c, CompositorCommand::Restore(_)))
                .count(),
            2
        );
        {
            let core = core.borrow();
            assert!(core.hub.published_state(&core.config).windows[&id].minimized);
        }
        core.borrow_mut().window_restored(id);
        core.borrow_mut()
            .handle_action(&restore, tokio::time::Instant::now().into_std())
            .unwrap();
        assert_eq!(
            core.borrow()
                .commands
                .iter()
                .filter(|c| matches!(c, CompositorCommand::Restore(_)))
                .count(),
            2
        );
        core.borrow_mut().window_minimized(id);
        core.borrow_mut().window_destroyed(id);
        core.borrow_mut()
            .handle_action(&restore, tokio::time::Instant::now().into_std())
            .unwrap();
        assert_eq!(
            core.borrow()
                .commands
                .iter()
                .filter(|c| matches!(c, CompositorCommand::Restore(_)))
                .count(),
            2
        );
        {
            let core = core.borrow();
            assert!(
                core.hub
                    .published_state(&core.config)
                    .windows
                    .values()
                    .all(|window| !window.minimized)
            );
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn reload_installs_layout_bindings_and_platform_configuration_together() {
        let (core, effects, keymaps) = reload_fixture().await;
        let original = frames(&core.borrow());
        effects.borrow_mut().file_sources.push_back(Box::pin(async {
            Ok(config_source(
                "return {
                border_size = 3, log_level = 'debug', start_at_login = true,
                theme = 'latte', env = { DOME_TEST = 'new' },
                reserved_area = function() coroutine.yield() return { top = 9 } end,
                keymaps = { main = { y = function(a) a.execute('new') end } },
            }",
            ))
        }));
        let mut reloading = core.borrow().reload();
        assert!(futures::poll!(reloading.as_mut()).is_pending());
        assert_eq!(frames(&core.borrow()), original);
        assert_eq!(keymaps.borrow().published(), ["main x"]);
        assert!(effects.borrow().configuration_effects.is_empty());
        reloading.await.unwrap();
        assert_ne!(frames(&core.borrow()), original);
        assert_eq!(keymaps.borrow().published(), ["main y"]);
        assert_eq!(keymaps.borrow().publications, 2);
        let old = core.borrow().run_binding("main", &"x".parse().unwrap());
        old.await.unwrap();
        assert!(effects.borrow().executed.is_empty());
        let new = core.borrow().run_binding("main", &"y".parse().unwrap());
        new.await.unwrap();
        let effects = effects.borrow();
        assert_eq!(effects.file_reads, ["config.lua"]);
        assert_eq!(effects.executed, ["new"]);
        assert_eq!(effects.execute_environments[0]["DOME_TEST"], "new");
        assert!(matches!(
            effects.configuration_effects.as_slice(),
            [
                ConfigurationEffect::SetLogLevel(LogLevel::Debug),
                ConfigurationEffect::SyncLoginItem(true),
            ]
        ));
        let core = core.borrow();
        let configuration = &core.config;
        assert_eq!(configuration.log_level.as_str(), "debug");
        assert!(configuration.start_at_login);
        assert_eq!(configuration.env["DOME_TEST"], "new");
        assert_eq!(configuration.appearance.theme, crate::theme::Flavor::Latte);
        assert_eq!(effects.configured_placements.len(), 2);
        for placements in &effects.configured_placements {
            let monitor = &placements.monitors[0];
            assert_eq!(monitor.work_area, PixelRect::new(0, 9, 100, 71));
            assert_eq!(monitor.border_thickness, crate::Length::new(3));
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn reload_read_and_load_failures_leave_every_installed_consumer_unchanged() {
        let (core, effects, keymaps) = reload_fixture().await;
        let original = frames(&core.borrow());
        effects.borrow_mut().file_sources.extend([
            Box::pin(async { Err(anyhow::anyhow!("read failed")) })
                as futures::future::LocalBoxFuture<'static, anyhow::Result<String>>,
            Box::pin(async { Ok("value = 'candidate' error('invalid config')".to_owned()) }),
            Box::pin(async { Ok("return 42".to_owned()) }),
        ]);
        for expected in ["read failed", "config.lua", "config"] {
            let reloading = core.borrow().reload();
            let error = reloading.await.unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            assert_eq!(frames(&core.borrow()), original);
            assert_eq!(keymaps.borrow().published(), ["main x"]);
            assert_eq!(keymaps.borrow().publications, 1);
            assert!(effects.borrow().configuration_effects.is_empty());
            let installed = core.borrow().run_binding("main", &"x".parse().unwrap());
            installed.await.unwrap();
        }
        assert_eq!(effects.borrow().executed, ["old", "old", "old"]);
        assert!(
            effects
                .borrow()
                .execute_environments
                .iter()
                .all(|env| env["DOME_TEST"] == "old")
        );
        assert_eq!(
            effects.borrow().file_reads,
            ["config.lua", "config.lua", "config.lua"]
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn reload_discards_changed_monitor_names_without_retry_or_effects() {
        for monitors in [
            vec![reported("primary", 0, 132), reported("east", 100, 133)],
            vec![reported("renamed", 0, 132)],
        ] {
            let (core, effects, keymaps) = reload_fixture().await;
            effects.borrow_mut().file_sources.push_back(Box::pin(async {
                Ok(config_source(
                    "return {
                    border_size = 7, env = { DOME_TEST = 'candidate' },
                    reserved_area = function() coroutine.yield() return { top = 9 } end,
                    keymaps = { main = { y = function(a) a.execute('candidate') end } },
                }",
                ))
            }));
            let mut reloading = core.borrow().reload();
            assert!(futures::poll!(reloading.as_mut()).is_pending());
            core.borrow_mut()
                .apply_monitors(monitors, MonitorHandle::new(132));
            let after_monitor_change = frames(&core.borrow());
            let monitors = core.borrow_mut().take_update().state.monitors;
            assert!(matches!(
                futures::poll!(reloading.as_mut()),
                std::task::Poll::Ready(Ok(()))
            ));
            assert_eq!(frames(&core.borrow()), after_monitor_change);
            assert_eq!(core.borrow_mut().take_update().state.monitors, monitors);
            assert_eq!(keymaps.borrow().published(), ["main x"]);
            assert_eq!(keymaps.borrow().publications, 1);
            assert_eq!(effects.borrow().file_reads, ["config.lua"]);
            assert!(effects.borrow().file_sources.is_empty());
            assert!(effects.borrow().configuration_effects.is_empty());
            let binding = core.borrow().run_binding("main", &"x".parse().unwrap());
            binding.await.unwrap();
            assert_eq!(effects.borrow().executed, ["old"]);
            assert_eq!(effects.borrow().execute_environments[0]["DOME_TEST"], "old");
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn reload_uses_current_geometry_when_monitor_names_stay_the_same() {
        let (core, effects, _) = reload_fixture().await;
        effects.borrow_mut().file_sources.push_back(Box::pin(async {
            Ok(config_source(
                "return {
                reserved_area = function() coroutine.yield() return { top = 9 } end,
            }",
            ))
        }));
        let mut reloading = core.borrow().reload();
        assert!(futures::poll!(reloading.as_mut()).is_pending());
        let mut monitor = reported("primary", 20, 132);
        monitor.work_area = PixelRect::new(20, 30, 180, 90);
        core.borrow_mut()
            .apply_monitors(vec![monitor], MonitorHandle::new(132));
        reloading.await.unwrap();
        let effects = effects.borrow();
        assert!(matches!(
            effects.configuration_effects.as_slice(),
            [
                ConfigurationEffect::SetLogLevel(_),
                ConfigurationEffect::SyncLoginItem(_),
            ]
        ));
        assert_eq!(effects.configured_placements.len(), 2);
        for placements in &effects.configured_placements {
            assert_eq!(
                placements.monitors[0].work_area,
                PixelRect::new(20, 39, 180, 81),
            );
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn overlapping_reloads_install_in_completion_order() {
        let (core, effects, keymaps) = reload_fixture().await;
        effects.borrow_mut().file_sources.extend([
            Box::pin(async {
                Ok(config_source(
                    "return {
                env = { DOME_TEST = 'first' }, log_level = 'debug', start_at_login = true,
                reserved_area = function() coroutine.yield() return { top = 5 } end,
                keymaps = { main = { x = function(a) a.execute('first') end } },
            }",
                ))
            }) as futures::future::LocalBoxFuture<'static, anyhow::Result<String>>,
            Box::pin(async {
                Ok(config_source(
                    "return {
                env = { DOME_TEST = 'second' }, log_level = 'warn', start_at_login = false,
                reserved_area = function() return { top = 11 } end,
                keymaps = { main = { y = function(a) a.execute('second') end } },
            }",
                ))
            }),
        ]);
        let mut first = core.borrow().reload();
        assert!(futures::poll!(first.as_mut()).is_pending());
        let second = core.borrow().reload();
        second.await.unwrap();
        assert_eq!(keymaps.borrow().published(), ["main y"]);
        assert_eq!(
            core.borrow().hub.get_visible_placements().monitors[0].work_area,
            PixelRect::new(0, 11, 100, 69)
        );
        let binding = core.borrow().run_binding("main", &"y".parse().unwrap());
        binding.await.unwrap();
        first.await.unwrap();
        assert_eq!(keymaps.borrow().published(), ["main x"]);
        assert_eq!(keymaps.borrow().publications, 3);
        assert_eq!(
            core.borrow().hub.get_visible_placements().monitors[0].work_area,
            PixelRect::new(0, 5, 100, 75)
        );
        let binding = core.borrow().run_binding("main", &"x".parse().unwrap());
        binding.await.unwrap();
        let effects = effects.borrow();
        assert_eq!(effects.executed, ["second", "first"]);
        assert!(matches!(
            effects.configuration_effects.as_slice(),
            [
                ConfigurationEffect::SetLogLevel(LogLevel::Warn),
                ConfigurationEffect::SyncLoginItem(false),
                ConfigurationEffect::SetLogLevel(LogLevel::Debug),
                ConfigurationEffect::SyncLoginItem(true),
            ]
        ));
        assert_eq!(
            effects
                .execute_environments
                .iter()
                .map(|environment| environment["DOME_TEST"].as_str())
                .collect::<Vec<_>>(),
            ["second", "first"]
        );
        assert_eq!(effects.file_reads, ["config.lua", "config.lua"]);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn binding_captured_before_reload_keeps_its_generation_until_first_poll() {
        let (core, effects, _) = reload_fixture().await;
        let pending = core.borrow().run_binding("main", &"x".parse().unwrap());
        effects.borrow_mut().file_sources.push_back(Box::pin(async {
            Ok(config_source(
                "return {
                env = { DOME_TEST = 'new' },
                keymaps = { main = { x = function(a) a.execute('new') end } },
            }",
            ))
        }));
        let reloading = core.borrow().reload();
        reloading.await.unwrap();
        pending.await.unwrap();
        let current = core.borrow().run_binding("main", &"x".parse().unwrap());
        current.await.unwrap();
        let effects = effects.borrow();
        assert_eq!(effects.executed, ["old", "new"]);
        assert!(
            effects
                .execute_environments
                .iter()
                .all(|environment| environment["DOME_TEST"] == "new")
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn pending_reload_read_does_not_borrow_or_retain_core_or_effects() {
        let (core, effects, _) = reload_fixture().await;
        let (finished, completion) = futures::channel::oneshot::channel();
        effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async { completion.await? }));
        let mut reloading = core.borrow().reload();
        assert!(futures::poll!(reloading.as_mut()).is_pending());
        drop(core.borrow().launch_completion("during read"));
        assert_eq!(effects.borrow().launch_environments[0]["DOME_TEST"], "old");
        let owner = Rc::downgrade(&core);
        let platform = Rc::downgrade(&effects);
        drop(core);
        drop(effects);
        assert!(owner.upgrade().is_none());
        assert!(platform.upgrade().is_none());
        finished.send(Ok(config_source("return {}"))).unwrap();
        assert_eq!(
            reloading.await.unwrap_err().to_string(),
            "application stopped"
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn pending_lua_load_and_reserved_area_do_not_borrow_or_retain_core_or_effects() {
        for source in [
            "coroutine.yield() return {}",
            "return { reserved_area = function() coroutine.yield() return { top = 9 } end }",
        ] {
            let (core, effects, _) = reload_fixture().await;
            let source = config_source(source);
            effects
                .borrow_mut()
                .file_sources
                .push_back(Box::pin(async { Ok(source) }));
            let mut reloading = core.borrow().reload();
            assert!(futures::poll!(reloading.as_mut()).is_pending());
            drop(core.borrow().launch_completion("during Lua"));
            assert_eq!(effects.borrow().launch_environments[0]["DOME_TEST"], "old");
            let owner = Rc::downgrade(&core);
            let platform = Rc::downgrade(&effects);
            drop(core);
            drop(effects);
            assert!(owner.upgrade().is_none());
            assert!(platform.upgrade().is_none());
            assert_eq!(
                reloading.await.unwrap_err().to_string(),
                "application stopped"
            );
        }
    }

    async fn reload_fixture() -> (
        Rc<RefCell<DomeState<Logical>>>,
        Rc<RefCell<RecordingEffects>>,
        Rc<RefCell<RecordingKeymap>>,
    ) {
        let (runtime, config) = LuaRuntime::load(
            "config.lua".to_owned(),
            "chosen-layout.lua".to_owned(),
            Ok(config_source(
                "return {
                env = { DOME_TEST = 'old' },
                reserved_area = function() return { top = 2 } end,
                keymaps = { main = { x = function(a) a.execute('old') end } },
            }",
            )),
        )
        .await
        .unwrap();
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let keymaps = Rc::new(RefCell::new(RecordingKeymap::default()));
        let mut runtime_with_operations = runtime;
        runtime_with_operations
            .set_platform_operations(RecordingEffects::platform_operations(effects.clone()));
        let core = DomeState::new(
            runtime_with_operations,
            config,
            vec![reported("primary", 0, 132)],
            MonitorHandle::new(132),
            PreferredLayouts::default(),
            Box::new(keymaps.clone()),
        )
        .await
        .unwrap();
        effects.borrow_mut().owner = Rc::downgrade(&core);
        open_focused(&mut core.borrow_mut(), 1);
        open_focused(&mut core.borrow_mut(), 2);
        (core, effects, keymaps)
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn execution_uses_the_environment_committed_at_each_invocation() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(
            effects.clone(),
            Ok(config_source("return { env = { DOME_TEST = 'old' } }")),
        )
        .await;
        let (finished, completion) = futures::channel::oneshot::channel();
        effects
            .borrow_mut()
            .file_sources
            .push_back(Box::pin(async { completion.await? }));
        let mut reloading = core.borrow().reload();
        std::future::poll_fn(|context| {
            assert!(reloading.as_mut().poll(context).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        let completion = core.borrow_mut().execute("before");
        completion.await.unwrap();
        drop(core.borrow().launch_completion("before"));
        finished
            .send(Ok(config_source("return { env = { DOME_TEST = 'new' } }")))
            .unwrap();
        reloading.await.unwrap();
        let completion = core.borrow_mut().execute("after");
        completion.await.unwrap();
        drop(core.borrow().launch_completion("after"));
        let effects = effects.borrow();
        assert_eq!(effects.executed, ["before", "after"]);
        assert_eq!(effects.launched, ["before", "after"]);
        for environments in [&effects.execute_environments, &effects.launch_environments] {
            assert_eq!(
                environments
                    .iter()
                    .map(|environment| environment["DOME_TEST"].as_str())
                    .collect::<Vec<_>>(),
                ["old", "new"]
            );
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn tab_targets_survive_sibling_removal_and_reject_a_different_parent() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source("return {}"))).await;
        for id in 1..=4 {
            open_focused(&mut core.borrow_mut(), id);
        }
        core.borrow_mut()
            .handle_action(
                &Action::Toggle {
                    target: crate::action::ToggleTarget::Layout,
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        let placements = core.borrow().hub.get_visible_placements();
        let crate::core::MonitorLayout::Normal { containers, .. } = &placements.monitors[0].layout
        else {
            panic!("normal layout expected");
        };
        let container = &containers[0];
        let target = container.tabs[2].child;
        assert_eq!(target, crate::Child::Window(WindowHandle::new(3)));
        core.borrow_mut().window_destroyed(WindowHandle::new(1));
        core.borrow_mut()
            .focus_tab(container.id, target, tokio::time::Instant::now().into_std());
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(3))
        );
        core.borrow_mut()
            .handle_action(
                &Action::Move {
                    target: MoveTarget::Workspace {
                        name: "other".into(),
                        monitor: None,
                    },
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        let before = core.borrow().hub.get_visible_placements();
        let crate::core::MonitorLayout::Normal { containers, .. } = &before.monitors[0].layout
        else {
            panic!("normal layout expected");
        };
        assert!(containers.iter().any(|current| current.id == container.id));
        core.borrow_mut()
            .focus_tab(container.id, target, tokio::time::Instant::now().into_std());
        core.borrow_mut().focus_tab(
            container.id,
            crate::Child::Window(WindowHandle::new(1)),
            tokio::time::Instant::now().into_std(),
        );
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            before.focused_window
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn corner_radius_follows_windows_through_minimization_and_display_modes() {
        for layout in ["partition_tree", "master", "scrolling"] {
            let core = boot_with_effects(
                Rc::new(RefCell::new(RecordingEffects::default())),
                Ok(config_source(&format!("return {{ layout = '{layout}' }}"))),
            )
            .await;
            let handle = WindowHandle::new(1);
            assert!(core.borrow_mut().insert_window(
                handle,
                Box::new(TestMetadata {
                    title: Some("rounded".into()),
                    process: None
                }),
                PixelRect::new(0, 0, 100, 80),
                FractionalLength::new(8.0),
            ));
            for radius in [8.0, 4.0] {
                if radius == 4.0 {
                    core.borrow_mut()
                        .set_window_corner_radius(handle, FractionalLength::new(radius));
                }
                let visible = core.borrow().hub.get_visible_placements();
                let crate::core::MonitorLayout::Normal { tiling_windows, .. } =
                    &visible.monitors[0].layout
                else {
                    panic!("normal layout expected");
                };
                assert_eq!(tiling_windows.len(), 1, "{layout}");
                assert_eq!(tiling_windows[0].id, handle);
                assert_eq!(
                    tiling_windows[0].corner_radius,
                    FractionalLength::new(radius)
                );
            }
            core.borrow_mut().window_minimized(handle);
            core.borrow_mut()
                .set_window_corner_radius(handle, FractionalLength::ZERO);
            assert!(
                !core
                    .borrow()
                    .hub
                    .get_visible_placements()
                    .contains_window(handle)
            );
            let published = core.borrow_mut().take_update().state;
            assert_eq!(
                published.windows.keys().copied().collect::<Vec<_>>(),
                [handle]
            );
            assert_eq!(
                published
                    .windows
                    .get(&handle)
                    .map(|window| window.minimized),
                Some(true)
            );
            core.borrow_mut().window_restored(handle);
            let visible = core.borrow().hub.get_visible_placements();
            let crate::core::MonitorLayout::Normal { tiling_windows, .. } =
                &visible.monitors[0].layout
            else {
                panic!("normal layout expected");
            };
            assert_eq!(tiling_windows[0].corner_radius, FractionalLength::new(4.0));
            assert_eq!(
                core.borrow_mut()
                    .take_update()
                    .state
                    .windows
                    .get(&handle)
                    .map(|window| window.minimized),
                Some(false)
            );
            core.borrow_mut()
                .window_focused(handle, tokio::time::Instant::now().into_std());
            core.borrow_mut()
                .handle_action(
                    &Action::Toggle {
                        target: crate::action::ToggleTarget::Float,
                    },
                    tokio::time::Instant::now().into_std(),
                )
                .unwrap();
            let visible = core.borrow().hub.get_visible_placements();
            let crate::core::MonitorLayout::Normal { float_windows, .. } =
                &visible.monitors[0].layout
            else {
                panic!("normal layout expected");
            };
            assert_eq!(float_windows.len(), 1, "{layout}");
            assert_eq!(float_windows[0].id, handle);
            assert_eq!(float_windows[0].corner_radius, FractionalLength::new(4.0));
            core.borrow_mut()
                .set_window_corner_radius(handle, FractionalLength::new(3.0));
            let visible = core.borrow().hub.get_visible_placements();
            let crate::core::MonitorLayout::Normal { float_windows, .. } =
                &visible.monitors[0].layout
            else {
                panic!("normal layout expected");
            };
            assert_eq!(float_windows[0].corner_radius, FractionalLength::new(3.0));
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn managed_handles_include_hidden_and_minimized_windows_until_removal() {
        let core = boot().await;
        open_focused(&mut core.borrow_mut(), 1);
        let hidden = WindowHandle::new(1);
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Workspace {
                        name: "other".into(),
                        monitor: None,
                    },
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        open_focused(&mut core.borrow_mut(), 2);
        let minimized = WindowHandle::new(2);
        core.borrow_mut().window_minimized(minimized);
        let published = core.borrow_mut().take_update().state;
        let mut handles = published.windows.keys().copied().collect::<Vec<_>>();
        handles.sort();
        assert_eq!(handles, [hidden, minimized]);
        let visible = core.borrow().hub.get_visible_placements();
        assert!(!visible.contains_window(hidden));
        assert!(!visible.contains_window(minimized));
        assert_eq!(
            published
                .windows
                .get(&hidden)
                .map(|window| window.minimized),
            Some(false)
        );
        assert_eq!(
            published
                .windows
                .get(&minimized)
                .map(|window| window.minimized),
            Some(true)
        );
        core.borrow_mut().set_fullscreen(hidden);
        core.borrow_mut().set_fullscreen(hidden);
        assert!(core.borrow().contains_window(hidden));
        core.borrow_mut().window_destroyed(hidden);
        core.borrow_mut().window_destroyed(minimized);
        let published = core.borrow_mut().take_update().state;
        assert!(published.windows.is_empty());
        for handle in [hidden, minimized] {
            assert_eq!(
                published
                    .windows
                    .get(&handle)
                    .map(|window| window.minimized),
                None
            );
            assert!(!core.borrow().contains_window(handle));
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn absent_scale_uses_layout_fallback_without_publishing_an_observation() {
        for layout in ["partition_tree", "master", "scrolling"] {
            let source = config_source(&format!(
                "return {{ layout = '{layout}', border_size = 4, reserved_area = function() return {{ top = 10 }} end }}"
            ));
            let mut missing = reported("primary", 0, 132);
            missing.scale = None;
            let core = boot_with_topology(
                Rc::new(RefCell::new(RecordingEffects::default())),
                Ok(source),
                vec![missing.clone()],
                MonitorHandle::new(132),
                PreferredLayouts::default(),
            )
            .await;
            open_focused(&mut core.borrow_mut(), 1);
            open_focused(&mut core.borrow_mut(), 2);
            let fallback_frames = frames(&core.borrow());
            let visible = core.borrow().hub.get_visible_placements();
            assert_eq!(visible.monitors[0].scale, None);
            assert_eq!(
                visible.monitors[0].work_area,
                PixelRect::new(0, 10, 100, 70)
            );
            assert_eq!(visible.monitors[0].border_thickness, crate::Length::new(4));
            let mut observed = missing.clone();
            observed.scale = Some(1.0);
            core.borrow_mut()
                .apply_monitors(vec![observed.clone()], MonitorHandle::new(132));
            assert_eq!(frames(&core.borrow()), fallback_frames, "{layout}");
            assert_eq!(
                core.borrow().hub.get_visible_placements().monitors[0].scale,
                Some(1.0)
            );
            observed.scale = Some(2.0);
            core.borrow_mut()
                .apply_monitors(vec![observed], MonitorHandle::new(132));
            let dense = core.borrow().hub.get_visible_placements();
            assert_eq!(dense.monitors[0].scale, Some(2.0));
            #[cfg(not(target_os = "windows"))]
            {
                assert_eq!(frames(&core.borrow()), fallback_frames, "{layout}");
                assert_eq!(dense.monitors[0].border_thickness, crate::Length::new(4));
                assert_eq!(dense.monitors[0].work_area, PixelRect::new(0, 10, 100, 70));
            }
            #[cfg(target_os = "windows")]
            {
                assert_ne!(frames(&core.borrow()), fallback_frames, "{layout}");
                assert_eq!(dense.monitors[0].border_thickness, crate::Length::new(8));
                assert_eq!(dense.monitors[0].work_area, PixelRect::new(0, 20, 100, 60));
            }
            core.borrow_mut()
                .apply_monitors(vec![missing], MonitorHandle::new(132));
            let evaluation = core.borrow().evaluate_reserved_areas();
            let reserved_areas = evaluation.await;
            assert!(core.borrow_mut().apply_reserved_areas(reserved_areas));
            assert_eq!(frames(&core.borrow()), fallback_frames, "{layout}");
            assert_eq!(
                core.borrow().hub.get_visible_placements().monitors[0].scale,
                None
            );
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn full_bounds_survive_work_area_reservation_fullscreen_and_topology_changes() {
        let mut primary = reported("primary", 0, 132);
        primary.bounds.height = FractionalLength::new(900.5);
        primary.bounds.x = crate::FractionalCoordinate::new(-0.25);
        primary.work_area = PixelRect::new(0, 20, 100, 60);
        primary.scale = Some(2.0);
        let secondary = reported("secondary", 100, 133);
        let core = boot_with_topology(
            Rc::new(RefCell::new(RecordingEffects::default())),
            Ok(config_source("return {}")),
            vec![primary.clone(), secondary.clone()],
            MonitorHandle::new(132),
            PreferredLayouts::default(),
        )
        .await;
        open_focused(&mut core.borrow_mut(), 1);
        let handle = WindowHandle::new(1);
        core.borrow_mut().set_fullscreen(handle);
        let fullscreen = core.borrow().hub.get_visible_placements();
        let monitor = fullscreen
            .monitors
            .iter()
            .find(|monitor| monitor.monitor_id == primary.handle)
            .unwrap();
        assert_eq!(monitor.bounds, primary.bounds);
        assert_eq!(monitor.scale, Some(2.0));
        assert_eq!(monitor.work_area, primary.work_area);
        assert!(
            matches!(monitor.layout, crate::core::MonitorLayout::Fullscreen(id) if id == handle)
        );
        assert!(core.borrow_mut().apply_reserved_areas(vec![
            (
                "primary".into(),
                crate::ReservedArea {
                    top: crate::Length::new(1000),
                    ..crate::ReservedArea::ZERO
                }
            ),
            ("secondary".into(), crate::ReservedArea::ZERO),
        ]));
        let empty = core.borrow().hub.get_visible_placements();
        assert_eq!(empty.monitors.len(), 2);
        let monitor = empty
            .monitors
            .iter()
            .find(|monitor| monitor.monitor_id == primary.handle)
            .unwrap();
        assert!(monitor.work_area.is_empty());
        assert_eq!(monitor.bounds, primary.bounds);
        assert_eq!(monitor.scale, Some(2.0));
        assert!(core.borrow_mut().apply_reserved_areas(vec![
            ("primary".into(), crate::ReservedArea::ZERO),
            ("secondary".into(), crate::ReservedArea::ZERO),
        ]));
        assert_eq!(
            core.borrow().hub.get_visible_placements().monitors[0].work_area,
            primary.work_area
        );
        core.borrow_mut()
            .apply_monitors(vec![primary.clone()], primary.handle);
        assert_eq!(core.borrow().hub.get_visible_placements().monitors.len(), 1);
        let mut returned = secondary;
        returned.bounds.height = FractionalLength::new(800.25);
        returned.scale = None;
        core.borrow_mut()
            .apply_monitors(vec![primary, returned.clone()], returned.handle);
        let visible = core.borrow().hub.get_visible_placements();
        let monitor = visible
            .monitors
            .iter()
            .find(|monitor| monitor.monitor_id == returned.handle)
            .unwrap();
        assert_eq!(monitor.bounds, returned.bounds);
        assert_eq!(monitor.scale, None);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_topology_rejects_invalid_observed_scale() {
        let mut invalid = reported("primary", 0, 132);
        invalid.scale = Some(f64::NAN);
        let (runtime, config) = LuaRuntime::load(
            "config.lua".to_owned(),
            "chosen-layout.lua".to_owned(),
            Ok(config_source("return {}")),
        )
        .await
        .unwrap();
        let result = DomeState::new(
            runtime,
            config,
            vec![invalid],
            MonitorHandle::new(132),
            PreferredLayouts::default(),
            Box::new(Rc::new(RefCell::new(RecordingKeymap::default()))),
        )
        .await;
        let error = result.err().expect("invalid scale should be rejected");
        assert!(
            error
                .to_string()
                .contains("observed monitor scale must be finite and positive"),
            "unexpected error: {error}",
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_topology_rejects_empty_monitor_set() {
        let (runtime, config) = LuaRuntime::<Logical>::load(
            "config.lua".to_owned(),
            "chosen-layout.lua".to_owned(),
            Ok(config_source("return {}")),
        )
        .await
        .unwrap();
        let result = DomeState::new(
            runtime,
            config,
            vec![],
            MonitorHandle::new(1),
            PreferredLayouts::default(),
            Box::new(Rc::new(RefCell::new(RecordingKeymap::default()))),
        )
        .await;
        let error = result.err().expect("empty set should be rejected");
        assert!(
            error.to_string().contains("empty"),
            "unexpected error: {error}",
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_topology_rejects_missing_primary() {
        let (runtime, config) = LuaRuntime::load(
            "config.lua".to_owned(),
            "chosen-layout.lua".to_owned(),
            Ok(config_source("return {}")),
        )
        .await
        .unwrap();
        let result = DomeState::new(
            runtime,
            config,
            vec![reported("only", 0, 132)],
            MonitorHandle::new(999),
            PreferredLayouts::default(),
            Box::new(Rc::new(RefCell::new(RecordingKeymap::default()))),
        )
        .await;
        let error = result.err().expect("missing primary should be rejected");
        assert!(
            error.to_string().contains("primary handle"),
            "unexpected error: {error}",
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_topology_rejects_duplicate_handles() {
        let (runtime, config) = LuaRuntime::load(
            "config.lua".to_owned(),
            "chosen-layout.lua".to_owned(),
            Ok(config_source("return {}")),
        )
        .await
        .unwrap();
        let result = DomeState::new(
            runtime,
            config,
            vec![reported("a", 0, 132), reported("b", 100, 132)],
            MonitorHandle::new(132),
            PreferredLayouts::default(),
            Box::new(Rc::new(RefCell::new(RecordingKeymap::default()))),
        )
        .await;
        let error = result.err().expect("duplicate handles should be rejected");
        assert!(
            error.to_string().contains("duplicate"),
            "unexpected error: {error}",
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn invalid_runtime_scale_rejects_the_whole_batch_before_applying_topology() {
        let core = boot().await;
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut invalid = reported("invalid", 100, 133);
            invalid.scale = Some(scale);
            core.borrow_mut().apply_monitors(
                vec![reported("changed", 20, 132), invalid],
                MonitorHandle::new(133),
            );
            assert_eq!(core.borrow().monitor_names(), ["primary"]);
            let visible = core.borrow().hub.get_visible_placements();
            assert_eq!(visible.monitors.len(), 1);
            assert_eq!(
                visible.monitors[0].bounds,
                PixelRect::new(0, 0, 100, 80).to_dimension()
            );
            assert_eq!(visible.monitors[0].scale, Some(1.0));
            assert_eq!(visible.focused_monitor, MonitorHandle::new(132));
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn invalid_runtime_topology_logs_rejection_without_partial_mutation() {
        let core = boot().await;
        let original_primary = MonitorHandle::new(132);
        let original_names = core.borrow().monitor_names();

        core.borrow_mut()
            .apply_monitors(vec![], MonitorHandle::new(132));
        assert_eq!(core.borrow().monitor_names(), original_names);
        assert_eq!(
            core.borrow_mut().take_update().state.focused_monitor,
            original_primary
        );

        core.borrow_mut()
            .apply_monitors(vec![reported("changed", 20, 132)], MonitorHandle::new(999));
        assert_eq!(core.borrow().monitor_names(), original_names);
        assert_eq!(
            core.borrow_mut().take_update().state.focused_monitor,
            original_primary
        );

        core.borrow_mut().apply_monitors(
            vec![reported("left", 0, 50), reported("right", 100, 50)],
            MonitorHandle::new(50),
        );
        assert_eq!(core.borrow().monitor_names(), original_names);
        assert_eq!(
            core.borrow_mut().take_update().state.focused_monitor,
            original_primary
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn reserved_area_completion_does_not_clear_limits() {
        let primary = reported("primary", 0, 132);
        let core = boot_with_topology(
            Rc::new(RefCell::new(RecordingEffects::default())),
            Ok(config_source("return {}")),
            vec![primary.clone()],
            MonitorHandle::new(132),
            PreferredLayouts::default(),
        )
        .await;
        let handle = WindowHandle::new(1);
        open_focused(&mut core.borrow_mut(), 1);
        core.borrow_mut().set_window_constraint(
            handle,
            LimitObservation {
                max_width: LimitUpdate::Set(FractionalLength::new(50.0)),
                ..Default::default()
            },
        );

        assert!(core.borrow_mut().apply_reserved_areas(vec![(
            "primary".into(),
            crate::ReservedArea {
                top: crate::Length::new(10),
                ..crate::ReservedArea::ZERO
            },
        ),]));

        core.borrow_mut().set_fullscreen(handle);
        let new_work_area = core.borrow().hub.get_visible_placements().monitors[0].work_area;
        let (rect, _) = fullscreen_entry(&core, handle);
        assert!(
            rect.width() < new_work_area.width(),
            "reserved area must not clear learned limits"
        );
    }

    fn fullscreen_entry(
        core: &RefCell<DomeState<Logical>>,
        window: WindowHandle,
    ) -> (PixelRect<Logical>, crate::SizeLimits<Logical>) {
        let update = core.borrow_mut().take_update();
        for workspace in &update.state.workspaces {
            for (handle, entry) in &workspace.layout {
                if *handle == window {
                    match entry {
                        crate::publication::WorkspaceEntry::Fullscreen { rectangle, limits } => {
                            return (*rectangle, *limits);
                        }
                        other => panic!("expected fullscreen entry, got {other:?}"),
                    }
                }
            }
        }
        panic!("window {window:?} not in any fullscreen layout");
    }

    fn frames(core: &DomeState<Logical>) -> Vec<(WindowHandle, PixelRect<Logical>)> {
        let placements = core.hub.get_visible_placements();
        let crate::core::MonitorLayout::Normal { tiling_windows, .. } =
            &placements.monitors[0].layout
        else {
            panic!("normal layout expected");
        };
        let mut frames: Vec<_> = tiling_windows
            .iter()
            .map(|window| (window.id, window.content_box))
            .collect();
        frames.sort_by_key(|(id, _)| *id);
        frames
    }

    async fn boot() -> Rc<RefCell<DomeState<Logical>>> {
        boot_with_effects(
            Rc::new(RefCell::new(RecordingEffects::default())),
            Ok(config_source("return {}")),
        )
        .await
    }

    async fn boot_with_effects(
        effects: Rc<RefCell<RecordingEffects>>,
        source: anyhow::Result<String>,
    ) -> Rc<RefCell<DomeState<Logical>>> {
        boot_with_topology(
            effects,
            source,
            vec![reported("primary", 0, 132)],
            MonitorHandle::new(132),
            PreferredLayouts::default(),
        )
        .await
    }

    async fn boot_with_topology(
        effects: Rc<RefCell<RecordingEffects>>,
        source: anyhow::Result<String>,
        monitors: Vec<ReportedMonitor<Logical>>,
        primary: MonitorHandle,
        layouts: PreferredLayouts,
    ) -> Rc<RefCell<DomeState<Logical>>> {
        let (runtime, config) = LuaRuntime::load(
            "config.lua".to_owned(),
            "chosen-layout.lua".to_owned(),
            source,
        )
        .await
        .unwrap();
        let owner = {
            let mut runtime_with_operations = runtime;
            runtime_with_operations
                .set_platform_operations(RecordingEffects::platform_operations(effects.clone()));
            DomeState::new(
                runtime_with_operations,
                config,
                monitors,
                primary,
                layouts,
                Box::new(Rc::new(RefCell::new(RecordingKeymap::default()))),
            )
            .await
            .unwrap()
        };
        effects.borrow_mut().owner = Rc::downgrade(&owner);
        owner
    }

    async fn apply(
        core: &RefCell<DomeState<Logical>>,
        desired: Vec<(Option<MonitorHandle>, ReportedMonitor<Logical>)>,
        primary: MonitorHandle,
    ) -> Vec<MonitorHandle> {
        let reports = inputs(desired);
        let assigned_ids = reports.iter().map(|report| report.handle).collect();
        core.borrow_mut().apply_monitors(reports, primary);
        let evaluation = core.borrow().evaluate_reserved_areas();
        let reserved_areas = evaluation.await;
        assert!(core.borrow_mut().apply_reserved_areas(reserved_areas));
        assigned_ids
    }

    fn inputs(
        desired: Vec<(Option<MonitorHandle>, ReportedMonitor<Logical>)>,
    ) -> Vec<ReportedMonitor<Logical>> {
        desired
            .into_iter()
            .map(|(id, mut reported)| {
                if let Some(handle) = id {
                    reported.handle = handle;
                }
                reported
            })
            .collect()
    }

    fn reported(name: &str, x: i32, handle: isize) -> ReportedMonitor<Logical> {
        ReportedMonitor {
            handle: MonitorHandle::new(handle),
            device_name: name.to_owned(),
            bounds: PixelRect::<Logical>::new(x, 0, 100, 80).to_dimension(),
            work_area: PixelRect::<Logical>::new(x, 0, 100, 80),
            scale: Some(1.0),
            cg_display_id: None,
            gdi_device: None,
        }
    }

    fn open(core: &mut DomeState<Logical>, id: isize) {
        core.insert_window(
            WindowHandle::new(id),
            Box::new(TestMetadata {
                title: Some(format!("window {id}")),
                process: None,
            }),
            PixelRect::<Logical>::new(0, 0, 100, 80),
            FractionalLength::ZERO,
        );
    }

    fn open_focused(core: &mut DomeState<Logical>, id: isize) {
        open(core, id);
        core.window_focused(
            WindowHandle::new(id),
            tokio::time::Instant::now().into_std(),
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn raw_open_focused_respects_guard_and_expiry_requires_a_new_observation() {
        let core = boot().await;
        let first = WindowHandle::new(1);
        let second = WindowHandle::new(2);
        let third = WindowHandle::new(3);
        open_focused(&mut core.borrow_mut(), 1);
        open_focused(&mut core.borrow_mut(), 2);
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Left,
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();

        open_focused(&mut core.borrow_mut(), 3);
        core.borrow_mut()
            .window_focused(second, tokio::time::Instant::now().into_std());
        let guarded = core.borrow_mut().take_update();
        assert_eq!(guarded.state.selected_window, Some(first));
        assert!(guarded.state.windows[&second].urgent);
        assert!(guarded.state.windows[&third].urgent);

        tokio::time::advance(std::time::Duration::from_millis(499)).await;
        core.borrow_mut()
            .window_focused(second, tokio::time::Instant::now().into_std());
        let before_expiry = core.borrow_mut().take_update();
        assert_eq!(before_expiry.state.selected_window, Some(first));
        assert!(before_expiry.state.windows[&second].urgent);

        tokio::time::advance(std::time::Duration::from_millis(1)).await;
        let expired = core.borrow_mut().take_update();
        assert_eq!(expired.state.selected_window, Some(first));
        assert!(expired.state.windows[&second].urgent);
        assert!(expired.state.windows[&third].urgent);
        assert!(expired.commands.is_empty());

        core.borrow_mut()
            .window_focused(second, tokio::time::Instant::now().into_std());
        let adopted = core.borrow_mut().take_update();
        assert_eq!(adopted.state.selected_window, Some(second));
        assert!(!adopted.state.windows[&second].urgent);
        assert!(adopted.state.windows[&third].urgent);

        core.borrow_mut()
            .window_focused(third, tokio::time::Instant::now().into_std());
        let next_observation = core.borrow_mut().take_update();
        assert_eq!(next_observation.state.selected_window, Some(third));
        assert!(!next_observation.state.windows[&third].urgent);
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn current_workspace_focus_binding_completes_after_await_without_changing_selection() {
        let effects = Rc::new(RefCell::new(RecordingEffects::default()));
        let core = boot_with_effects(effects.clone(), Ok(config_source(
        "return { keymaps = { main = { x = function(a) a.execute('wait'):await() a.focus_workspace('0') end } } }",
    ))).await;
        open_focused(&mut core.borrow_mut(), 1);
        let (finished, completion) = futures::channel::oneshot::channel();
        effects.borrow_mut().completions.push_back(completion);
        let mut binding = core.borrow().run_binding("main", &"x".parse().unwrap());
        std::future::poll_fn(|context| {
            assert!(binding.as_mut().poll(context).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        assert_eq!(effects.borrow().executed, ["wait"]);
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(1))
        );
        finished
            .send(Ok(std::process::Output {
                status: std::process::ExitStatus::default(),
                stdout: Vec::new(),
                stderr: Vec::new(),
            }))
            .unwrap();
        binding.await.unwrap();
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(1))
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn missing_monitor_and_window_focus_targets_preserve_selection() {
        let core = boot().await;
        open_focused(&mut core.borrow_mut(), 1);
        core.borrow_mut()
            .handle_action(
                &Action::Focus {
                    target: FocusTarget::Monitor {
                        target: MonitorTarget::Name("missing".into()),
                    },
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(1))
        );
        core.borrow_mut().window_focused(
            WindowHandle::new(99),
            tokio::time::Instant::now().into_std(),
        );
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(1))
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn fullscreen_covered_tab_click_preserves_selection_through_reveal() {
        for layout in ["partition_tree", "master"] {
            let (core, container) = tabbed_focus_fixture(layout).await;
            let now = tokio::time::Instant::now().into_std();
            core.borrow_mut().set_fullscreen(WindowHandle::new(3));
            let covered = core.borrow_mut().take_update();
            assert_eq!(covered.state.selected_window, Some(WindowHandle::new(1)));
            assert_eq!(
                covered.state.workspaces[0].fullscreen,
                Some(WindowHandle::new(3))
            );
            core.borrow_mut()
                .focus_tab(container, crate::Child::Window(WindowHandle::new(2)), now);
            let discarded = core.borrow_mut().take_update();
            assert_eq!(
                discarded.state.selected_window,
                Some(WindowHandle::new(1)),
                "{layout}"
            );
            assert_eq!(
                discarded.state.workspaces[0].selected_window,
                Some(WindowHandle::new(1))
            );
            assert_eq!(
                discarded.state.workspaces[0].fullscreen,
                Some(WindowHandle::new(3))
            );
            assert!(discarded.state.workspaces[0].containers.is_empty());
            core.borrow_mut().window_destroyed(WindowHandle::new(3));
            let revealed = core.borrow_mut().take_update();
            assert_eq!(revealed.state.selected_window, Some(WindowHandle::new(1)));
            let tabs = revealed.state.workspaces[0]
                .containers
                .iter()
                .find(|current| current.id == container)
                .expect("remaining tiled windows keep their tab bar");
            assert_eq!(
                tabs.tabs[tabs.active_tab_index].child,
                crate::Child::Window(WindowHandle::new(1))
            );
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn untabbed_layout_rejects_tab_click_without_changing_selection() {
        for layout in ["partition_tree", "master"] {
            let (core, container) = tabbed_focus_fixture(layout).await;
            core.borrow_mut()
                .handle_action(
                    &Action::Toggle {
                        target: crate::action::ToggleTarget::Layout,
                    },
                    tokio::time::Instant::now().into_std(),
                )
                .unwrap();
            let placements = core.borrow().hub.get_visible_placements();
            let crate::core::MonitorLayout::Normal {
                containers,
                tiling_windows,
                ..
            } = &placements.monitors[0].layout
            else {
                panic!("normal layout expected");
            };
            assert!(containers.iter().all(|current| !current.is_tabbed));
            assert!(
                tiling_windows
                    .iter()
                    .any(|window| window.id == WindowHandle::new(2))
            );
            core.borrow_mut().focus_tab(
                container,
                crate::Child::Window(WindowHandle::new(2)),
                tokio::time::Instant::now().into_std(),
            );
            assert_eq!(
                core.borrow().hub.get_visible_placements().focused_window,
                Some(WindowHandle::new(1)),
                "{layout}"
            );
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn singleton_master_tab_click_keeps_remaining_window_selected() {
        let (core, container) = tabbed_focus_fixture("master").await;
        core.borrow_mut().window_destroyed(WindowHandle::new(1));
        core.borrow_mut().window_destroyed(WindowHandle::new(3));
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(2))
        );
        core.borrow_mut().focus_tab(
            container,
            crate::Child::Window(WindowHandle::new(2)),
            tokio::time::Instant::now().into_std(),
        );
        assert_eq!(
            core.borrow().hub.get_visible_placements().focused_window,
            Some(WindowHandle::new(2))
        );
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn selected_tab_click_preserves_selection() {
        for layout in ["partition_tree", "master"] {
            let (core, container) = tabbed_focus_fixture(layout).await;
            core.borrow_mut().focus_tab(
                container,
                crate::Child::Window(WindowHandle::new(1)),
                tokio::time::Instant::now().into_std(),
            );
            assert_eq!(
                core.borrow().hub.get_visible_placements().focused_window,
                Some(WindowHandle::new(1)),
                "{layout}"
            );
        }
    }

    async fn tabbed_focus_fixture(
        layout: &str,
    ) -> (Rc<RefCell<DomeState<Logical>>>, crate::ContainerId) {
        let source = config_source(&format!(
            "return {{ layout = '{layout}', master = {{ master_count = 3 }} }}"
        ));
        let core = boot_with_effects(
            Rc::new(RefCell::new(RecordingEffects::default())),
            Ok(source),
        )
        .await;
        for id in 1..=3 {
            open_focused(&mut core.borrow_mut(), id);
        }
        core.borrow_mut()
            .window_focused(WindowHandle::new(1), tokio::time::Instant::now().into_std());
        core.borrow_mut()
            .handle_action(
                &Action::Toggle {
                    target: crate::action::ToggleTarget::Layout,
                },
                tokio::time::Instant::now().into_std(),
            )
            .unwrap();
        let placements = core.borrow().hub.get_visible_placements();
        let crate::core::MonitorLayout::Normal { containers, .. } = &placements.monitors[0].layout
        else {
            panic!("normal layout expected");
        };
        let container = containers
            .iter()
            .find(|container| container.is_tabbed)
            .unwrap();
        assert_eq!(container.tabs.len(), 3);
        assert_eq!(placements.focused_window, Some(WindowHandle::new(1)));
        (core, container.id)
    }
}
