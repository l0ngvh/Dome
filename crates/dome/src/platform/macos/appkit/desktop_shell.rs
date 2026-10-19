use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dome_core::MonitorHandle;
use dome_core::WorkspaceId;
use objc2::rc::Retained;
use objc2_app_kit::NSImage;

use super::menu_bar::NativeMenuBar;
use crate::platform::macos::overlays::scene::{NativeAppearanceUpdate, OverlayScene};
use crate::platform::macos::overlays::{FrameTarget, NativeOverlays};
use crate::platform::scene::DesktopShellSceneUpdate;
use dome_core::Logical;
use tracing::Instrument;
use tracing::instrument::Instrumented;

pub(super) enum DesktopShellCommand {
    DeliverFrame(FrameTarget, Retained<objc2_io_surface::IOSurface>),
    RequestCaptureRecovery,
    NativePresentation(NativeAppearanceUpdate),
    SceneUpdate(DesktopShellSceneUpdate<Logical>),
    BorderSample(Option<crate::platform::macos::window_server::OrderedWindowSample>),
    SetOverlayFocus(bool),
    Stop,
}

#[derive(Clone)]
pub(super) struct DesktopShellSender {
    sender: tokio::sync::mpsc::UnboundedSender<Instrumented<DesktopShellCommand>>,
    wake: std::task::Waker,
}

impl DesktopShellSender {
    pub(super) fn channel(
        wake: std::task::Waker,
    ) -> (
        Self,
        tokio::sync::mpsc::UnboundedReceiver<Instrumented<DesktopShellCommand>>,
    ) {
        let (sender, commands) = tokio::sync::mpsc::unbounded_channel();
        (Self { sender, wake }, commands)
    }

    fn set_overlay_focus(&self, authorized: bool) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::SetOverlayFocus(authorized))
    }

    fn send(&self, command: DesktopShellCommand) -> anyhow::Result<()> {
        self.sender
            .send(command.in_current_span())
            .map_err(|_| anyhow::anyhow!("native UI stopped"))?;
        self.wake.wake_by_ref();
        Ok(())
    }

    fn send_presentation(&self, update: NativeAppearanceUpdate) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::NativePresentation(update))
    }

    fn send_scene_update(&self, update: DesktopShellSceneUpdate<Logical>) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::SceneUpdate(update))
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
        let _ = self
            .commands
            .send(DesktopShellCommand::DeliverFrame(target, surface));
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
        update: NativeAppearanceUpdate,
    ) {
        if let Err(error) = self.commands.send_presentation(update) {
            tracing::debug!(%error, "Presentation update rejected");
        }
    }

    pub(in crate::platform::macos) fn update_scene(
        &self,
        update: DesktopShellSceneUpdate<Logical>,
    ) {
        if let Err(error) = self.commands.send_scene_update(update) {
            tracing::debug!(%error, "Scene update rejected");
        }
    }

    pub(in crate::platform::macos) fn update_border_sample(
        &self,
        sample: Option<crate::platform::macos::window_server::OrderedWindowSample>,
    ) {
        let _ = self
            .commands
            .send(DesktopShellCommand::BorderSample(sample));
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
    pending_commands: RefCell<std::collections::VecDeque<Instrumented<DesktopShellCommand>>>,
    overlays: RefCell<NativeOverlays>,
    menu_bar: Rc<NativeMenuBar>,
    native_sample: RefCell<Option<crate::platform::macos::window_server::OrderedWindowSample>>,
    overlay_focus_authorized: Cell<bool>,
    applied_overlay_focus: Cell<Option<(MonitorHandle, WorkspaceId)>>,
    scene: Rc<RefCell<OverlayScene>>,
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

    /// Applies the command inside the span it was sent in. A command that arrives while a
    /// frame paints waits in the queue with that span.
    pub(super) fn receive(&self, command: Instrumented<DesktopShellCommand>) {
        self.pending_commands.borrow_mut().push_back(command);
        if self.painting.get() || self.receiving.replace(true) {
            return;
        }
        let count = self.pending_commands.borrow().len();
        for _ in 0..count {
            let command = self.pending_commands.borrow_mut().pop_front();
            if let Some(command) = command {
                let span = command.span().clone();
                span.in_scope(|| self.apply_command(command.into_inner()));
            }
        }
        self.receiving.set(false);
    }

    pub(super) fn has_pending_commands(&self) -> bool {
        !self.pending_commands.borrow().is_empty()
    }

    pub(super) fn on_frame(&self) {
        if self.stopping.get() || self.painting.replace(true) {
            return;
        }
        self.draw_frame();
        self.painting.set(false);
    }

    fn apply_command(&self, command: DesktopShellCommand) {
        if self.stopping.get() {
            return;
        }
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
            DesktopShellCommand::SceneUpdate(update) => {
                self.scene.borrow_mut().apply_scene_update(update);
            }
            DesktopShellCommand::BorderSample(sample) => {
                if *self.native_sample.borrow() == sample {
                    return;
                }
                self.native_sample.replace(sample);
                if self.scene.borrow().has_publication() {
                    self.scene.borrow_mut().request_redraw();
                }
            }
            DesktopShellCommand::SetOverlayFocus(authorized) => {
                if self.overlay_focus_authorized.get() != authorized {
                    tracing::debug!(authorized, "Overlay focus authorization changed");
                }
                self.overlay_focus_authorized.set(authorized);
                if self.scene.borrow().has_publication() {
                    self.scene.borrow_mut().request_redraw();
                }
            }
            DesktopShellCommand::Stop => {
                unreachable!("application delegate handles lifecycle")
            }
        }
    }

    fn draw_frame(&self) {
        let dirty = self.scene.borrow_mut().take_redraw_pending();
        if !dirty {
            self.overlays.borrow_mut().paint_retained();
            return;
        }
        let scene = self.scene.borrow();
        let Some(inputs) = scene.render_inputs() else {
            return;
        };
        let sample = self.native_sample.borrow();
        let mut overlays = self.overlays.borrow_mut();
        overlays.reconcile_tabs(&inputs.tabs, &inputs.appearance);
        if let Err(error) =
            overlays.reconcile(&inputs.overlays, &inputs.appearance, sample.as_ref())
        {
            tracing::warn!(%error, "Overlay reconciliation failed");
        }
        let authorized = self.overlay_focus_authorized.get();
        let focus = inputs.overlay_focus_candidate.filter(|_| authorized);
        if focus != self.applied_overlay_focus.get() {
            tracing::debug!(authorized, previous_focus = ?self.applied_overlay_focus.get(), focus = ?focus, "Overlay focus target changed");
            self.applied_overlay_focus.set(focus);
            if let Some((monitor, _)) = focus {
                overlays.focus_tiling(monitor);
            }
        }
        drop(overlays);
        self.menu_bar.update_workspaces(&inputs.workspaces);
    }
}

fn menu_action_handler(
    core_handle: dome_core::CoreHandle<dome_core::Logical>,
    send_native_command: impl Fn(DesktopShellCommand) -> anyhow::Result<()> + 'static,
) -> Rc<dyn Fn(crate::action::Action)> {
    Rc::new(move |action| {
        if matches!(action, crate::action::Action::Exit) {
            if let Err(error) = send_native_command(DesktopShellCommand::Stop) {
                tracing::debug!(%error, "Native stop rejected");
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

    use dome_core::test_harness::{TestCore, TestEffects};
    use dome_core::{Logical, MonitorHandle, PixelRect, ReportedMonitor};

    use super::*;

    #[test]
    fn route_menu_exit_to_native_stop_without_core_processing() {
        let monitor = MonitorHandle::new(1);
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        effects
            .borrow_mut()
            .files
            .insert("menu-test.lua".into(), "return {}".into());
        let mut core = futures::executor::block_on(TestCore::<Logical>::new(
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
        ))
        .unwrap();
        let now = tokio::time::Instant::now();
        core.step(now);

        let (native, mut received_native) = tokio::sync::mpsc::unbounded_channel();
        let handler = menu_action_handler(core.handle(), move |command| {
            native
                .send(command)
                .map_err(|_| anyhow::anyhow!("native UI stopped"))
        });
        handler(crate::action::Action::Exit);

        assert!(matches!(
            received_native.try_recv(),
            Ok(DesktopShellCommand::Stop)
        ));
        core.step(now);
        assert!(!effects.borrow().exited, "menu Exit must not reach Core");
        core.stop(now);
    }
}
