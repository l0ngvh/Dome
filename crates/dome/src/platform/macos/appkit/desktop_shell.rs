use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dome_core::MonitorHandle;
use dome_core::WorkspaceId;
use objc2::rc::Retained;
use objc2_app_kit::NSImage;

use super::menu_bar::NativeMenuBar;
use crate::platform::macos::overlays::{FrameTarget, NativeOverlays};
use crate::platform::overlay_scene::{NativeAppearanceUpdate, OverlayScene};
use dome_core::{DomeUpdate, Logical};

pub(in crate::platform::macos) enum DesktopShellCommand {
    DeliverFrame(FrameTarget, Retained<objc2_io_surface::IOSurface>),
    RequestCaptureRecovery,
    NativePresentation(NativeAppearanceUpdate<Logical>),
    BorderSample(Option<crate::platform::macos::window_server::OrderedWindowSample>),
    SetOverlayFocus(bool),
    Stop,
}

#[derive(Clone)]
pub(super) struct DesktopShellSender {
    sender: tokio::sync::mpsc::UnboundedSender<DesktopShellCommand>,
    wake: std::task::Waker,
}

impl DesktopShellSender {
    pub(super) fn channel(
        wake: std::task::Waker,
    ) -> (
        Self,
        tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
    ) {
        let (sender, commands) = tokio::sync::mpsc::unbounded_channel();
        (Self { sender, wake }, commands)
    }

    pub(super) fn set_overlay_focus(&self, authorized: bool) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::SetOverlayFocus(authorized))
    }

    pub(super) fn source_waker(&self) -> std::task::Waker {
        self.wake.clone()
    }

    pub(super) fn send(&self, command: DesktopShellCommand) -> anyhow::Result<()> {
        self.sender
            .send(command)
            .map_err(|_| anyhow::anyhow!("native UI stopped"))?;
        self.wake.wake_by_ref();
        Ok(())
    }

    pub(super) fn send_presentation(
        &self,
        update: NativeAppearanceUpdate<Logical>,
    ) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::NativePresentation(update))
    }
}

#[derive(Clone)]
pub(in crate::platform::macos) struct DesktopShellHandle {
    commands: DesktopShellSender,
}

impl DesktopShellHandle {
    pub(super) fn new(commands: DesktopShellSender) -> Self {
        Self { commands }
    }

    pub(in crate::platform::macos) fn deliver_frame(
        &self,
        target: FrameTarget,
        surface: Retained<objc2_io_surface::IOSurface>,
    ) {
        if let Err(error) = self
            .commands
            .send(DesktopShellCommand::DeliverFrame(target, surface))
        {
            tracing::trace!(window_handle = %target.window, %error, reason = "native_ui_stopped", "Captured frame rejected");
        }
    }

    pub(in crate::platform::macos) fn request_capture_recovery(&self) {
        if let Err(error) = self
            .commands
            .send(DesktopShellCommand::RequestCaptureRecovery)
        {
            tracing::debug!(%error, "Capture recovery rejected");
        }
    }

    pub(in crate::platform::macos) fn stop(&self) {
        if let Err(error) = self.commands.send(DesktopShellCommand::Stop) {
            tracing::debug!(%error, "Native UI already stopped");
        }
    }

    pub(in crate::platform::macos) fn update_native_appearance(
        &self,
        update: NativeAppearanceUpdate<Logical>,
    ) {
        if let Err(error) = self.commands.send_presentation(update) {
            tracing::debug!(%error, "Presentation update rejected");
        }
    }

    pub(in crate::platform::macos) fn update_border_sample(
        &self,
        sample: Option<crate::platform::macos::window_server::OrderedWindowSample>,
    ) {
        if let Err(error) = self
            .commands
            .send(DesktopShellCommand::BorderSample(sample))
        {
            tracing::debug!(%error, "Border sample rejected");
        }
    }

    pub(in crate::platform::macos) fn set_overlay_focus(
        &self,
        authorized: bool,
    ) -> anyhow::Result<()> {
        self.commands.set_overlay_focus(authorized)
    }
}

pub(super) struct DesktopShell {
    stopping: std::cell::Cell<bool>,
    painting: std::cell::Cell<bool>,
    receiving: std::cell::Cell<bool>,
    pending_commands: RefCell<std::collections::VecDeque<DesktopShellCommand>>,
    overlays: RefCell<NativeOverlays>,
    menu_bar: Rc<NativeMenuBar>,
    native_sample: RefCell<Option<crate::platform::macos::window_server::OrderedWindowSample>>,
    overlay_focus_authorized: Cell<bool>,
    applied_overlay_focus: Cell<Option<(MonitorHandle, WorkspaceId)>>,
    scene: Rc<RefCell<OverlayScene<Logical>>>,
}

impl DesktopShell {
    pub(super) fn new(
        icon: Retained<NSImage>,
        core_handle: dome_core::CoreHandle<dome_core::Logical>,
        overlays: NativeOverlays,
        wake: DesktopShellSender,
    ) -> Self {
        let menu_shutdown = wake.clone();
        let menu_bar = Rc::new(NativeMenuBar::new(
            &icon,
            menu_action_handler(core_handle, move |command| menu_shutdown.send(command)),
        ));
        Self {
            stopping: std::cell::Cell::new(false),
            painting: std::cell::Cell::new(false),
            receiving: std::cell::Cell::new(false),
            pending_commands: RefCell::new(std::collections::VecDeque::new()),
            menu_bar,
            native_sample: RefCell::new(None),
            overlay_focus_authorized: Cell::new(true),
            applied_overlay_focus: Cell::new(None),
            overlays: RefCell::new(overlays),
            scene: Rc::new(RefCell::new(OverlayScene::new())),
        }
    }

    pub(super) fn stop_rendering(&self) {
        self.stopping.set(true);
    }

    pub(super) fn teardown(&self) {
        let windows = self.overlays.borrow_mut().take_windows();
        drop(windows);
    }

    pub(super) fn receive(&self, command: DesktopShellCommand) {
        self.pending_commands.borrow_mut().push_back(command);
        if self.painting.get() || self.receiving.replace(true) {
            return;
        }
        let count = self.pending_commands.borrow().len();
        for _ in 0..count {
            let command = self.pending_commands.borrow_mut().pop_front();
            if let Some(command) = command {
                self.apply_command(command);
            }
        }
        self.receiving.set(false);
    }

    pub(super) fn has_pending_commands(&self) -> bool {
        !self.pending_commands.borrow().is_empty()
    }

    pub(super) fn apply_published_updates(&self, updates: Vec<DomeUpdate<Logical>>) {
        if self.stopping.get() {
            return;
        }
        let mut scene = self.scene.borrow_mut();
        for update in updates {
            scene.replace_logical_state(update.state);
        }
    }

    pub(super) fn on_frame(&self) {
        if self.stopping.get() || self.painting.replace(true) {
            return;
        }
        self.draw_frame();
        self.painting.set(false);
    }

    fn apply_command(&self, command: DesktopShellCommand) {
        match command {
            DesktopShellCommand::DeliverFrame(target, surface) => {
                self.overlays.borrow_mut().deliver_frame(&target, &surface);
            }
            DesktopShellCommand::RequestCaptureRecovery => {
                self.overlays.borrow().request_capture_recovery();
            }
            DesktopShellCommand::NativePresentation(update) => {
                if let NativeAppearanceUpdate::Retired(window) = &update {
                    let retired = self.overlays.borrow_mut().retire(*window);
                    drop(retired);
                }
                self.scene.borrow_mut().update_native_appearance(update);
            }
            DesktopShellCommand::BorderSample(sample) => {
                if *self.native_sample.borrow() == sample {
                    return;
                }
                self.native_sample.replace(sample);
                let monitors: Vec<_> = self
                    .scene
                    .borrow()
                    .logical()
                    .map(|s| s.monitors.iter().map(|m| m.handle).collect())
                    .unwrap_or_default();
                for monitor in monitors {
                    self.scene.borrow_mut().request_redraw(monitor);
                }
            }
            DesktopShellCommand::SetOverlayFocus(authorized) => {
                if self.overlay_focus_authorized.get() != authorized {
                    tracing::debug!(authorized, "Overlay focus authorization changed");
                }
                self.overlay_focus_authorized.set(authorized);
                let monitor = self
                    .scene
                    .borrow()
                    .logical()
                    .map(|state| state.focused_monitor);
                if let Some(monitor) = monitor {
                    self.scene.borrow_mut().request_redraw(monitor);
                }
            }
            DesktopShellCommand::Stop => {
                unreachable!("application delegate handles lifecycle")
            }
        }
    }

    fn draw_frame(&self) {
        let dirty = !self.scene.borrow_mut().take_pending_redraws().is_empty();
        if !dirty {
            self.overlays.borrow_mut().paint_retained();
            return;
        }
        let scene = self.scene.borrow();
        let Some(logical) = scene.logical() else {
            return;
        };
        let placements =
            crate::platform::macos::overlays::scene::overlay_placements(logical, &scene);
        let tabs = crate::platform::macos::dome::layout::tab_placements_from_logical(logical);
        let coverage_scene = self.scene.clone();
        let coverage_check: Rc<dyn Fn(dome_core::ContainerId) -> bool> =
            Rc::new(move |container| {
                coverage_scene
                    .borrow()
                    .is_container_covered_by_fullscreen(container)
            });
        let sample = self.native_sample.borrow();
        let mut overlays = self.overlays.borrow_mut();
        overlays.reconcile_tabs(&tabs, &logical.appearance, coverage_check);
        if let Err(error) = overlays.reconcile(&placements, &logical.appearance, sample.as_ref()) {
            tracing::warn!(%error, "Overlay reconciliation failed");
        }
        let authorized = self.overlay_focus_authorized.get();
        let focus = logical
            .selected_window
            .is_none()
            .then_some((logical.focused_monitor, logical.focused_workspace))
            .filter(|_| authorized);
        if focus != self.applied_overlay_focus.get() {
            tracing::debug!(authorized, previous_focus = ?self.applied_overlay_focus.get(), focus = ?focus, "Overlay focus target changed");
            self.applied_overlay_focus.set(focus);
            if let Some((monitor, _)) = focus {
                overlays.focus_tiling(monitor);
            }
        }
        drop(overlays);
        self.menu_bar.update_workspaces(
            &crate::platform::macos::overlays::scene::workspaces_from_published(logical),
        );
    }
}

fn menu_action_handler(
    core_handle: dome_core::CoreHandle<dome_core::Logical>,
    send_native_command: impl Fn(DesktopShellCommand) -> anyhow::Result<()> + 'static,
) -> Rc<dyn Fn(crate::action::Action)> {
    Rc::new(move |action| {
        if matches!(action, crate::action::Action::Exit) {
            if let Err(error) = send_native_command(DesktopShellCommand::Stop) {
                tracing::debug!(%error, reason = "native_ui_stopped", "Native stop rejected");
            }
        } else {
            core_handle.handle_action(action);
        }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dome_core::test_harness::{TestEffects, TestOwner};
    use dome_core::{Logical, MonitorHandle, PixelRect, ReportedMonitor};

    use super::*;

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn route_menu_exit_to_native_stop_without_core_processing() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let monitor = MonitorHandle::new(1);
                let effects = Rc::new(RefCell::new(TestEffects::default()));
                effects
                    .borrow_mut()
                    .files
                    .insert("menu-test.lua".into(), "return {}".into());
                let mut owner = TestOwner::<Logical>::new(
                    "menu-test.lua".into(),
                    "layout.lua".into(),
                    vec![ReportedMonitor {
                        handle: monitor,
                        device_name: "screen-1".into(),
                        bounds: PixelRect::new(0, 0, 1920, 1080).to_dimension(),
                        work_area: PixelRect::new(0, 25, 1920, 1055),
                        scale: Some(2.0),
                        cg_display_id: Some(1),
                        gdi_device: None,
                    }],
                    monitor,
                    effects.clone(),
                )
                .await
                .unwrap();
                owner.start().await;

                let (native, mut received_native) = tokio::sync::mpsc::unbounded_channel();
                let handler = menu_action_handler(owner.handle(), move |command| {
                    native
                        .send(command)
                        .map_err(|_| anyhow::anyhow!("native UI stopped"))
                });
                handler(crate::action::Action::Exit);

                assert!(matches!(
                    received_native.try_recv(),
                    Ok(DesktopShellCommand::Stop)
                ));
                owner.step().await;
                assert!(!effects.borrow().exited, "menu Exit must not reach Core");
                owner.stop().await;
            })
            .await;
    }
}
