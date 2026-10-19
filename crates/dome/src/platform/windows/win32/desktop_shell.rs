use crate::platform::native_commands::{NativeCommand, NativeCommands};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Waker;

use dome_core::WindowHandle;

use super::message_only_window;
use super::taskbar::Taskbar;
use super::tray::{NativeTray, Tray};
use crate::platform::overlay_scene::{NativeAppearanceUpdate, OverlayScene};
use crate::platform::windows::overlays::{NativeOverlays, SinkInstructions};
use dome_core::{DomeUpdate, Physical};

#[derive(Clone)]
pub(in crate::platform::windows) struct DesktopShellHandle {
    transport: ShellTransport,
}

impl DesktopShellHandle {
    pub(in crate::platform::windows) fn focus_sink(&self) -> anyhow::Result<()> {
        let trace = dome_core::core_handle::FocusTrace::new(
            "empty_selection_sink",
            Some(std::process::id()),
        );
        trace.stage("activation_submission", None);
        let _span = trace.span().entered();
        self.send(DesktopShellCommand::FocusSink(trace))
            .map_err(|error| {
                tracing::warn!(%error, operation = "focus_sink", result = "rejected", "Native focus sink queue rejected request");
                anyhow::anyhow!("focus sink queue rejected: {error}")
            })?;
        tracing::debug!(
            operation = "focus_sink",
            result = "queued",
            "Native focus sink queued"
        );
        Ok(())
    }

    pub(in crate::platform::windows) fn remove_tab(&self, id: WindowHandle) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::DeleteTab { id })
    }

    pub(in crate::platform::windows) fn stop(&self) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::Stop)
    }

    pub(in crate::platform::windows) fn update_native_appearance(
        &self,
        update: NativeAppearanceUpdate<Physical>,
    ) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::NativePresentation(update))
    }

    pub(in crate::platform::windows) fn request_redraw(
        &self,
        viewport: egui::ViewportId,
        deadline: tokio::time::Instant,
    ) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::Repaint(viewport, deadline))
    }

    pub(super) fn new(window: WindowHandle) -> Self {
        Self {
            transport: ShellTransport::PostMessage(window),
        }
    }

    pub(in crate::platform::windows) fn from_sender(
        sender: tokio::sync::mpsc::UnboundedSender<DesktopShellCommand>,
    ) -> Self {
        Self {
            transport: ShellTransport::Channel(sender),
        }
    }

    pub(super) fn wake_frame(&self) -> anyhow::Result<()> {
        match &self.transport {
            ShellTransport::PostMessage(window) => message_only_window::wake_frame(*window),
            ShellTransport::Channel(_) => Ok(()),
        }
    }

    pub(super) fn native_window(&self) -> Option<WindowHandle> {
        match &self.transport {
            ShellTransport::PostMessage(window) => Some(*window),
            ShellTransport::Channel(_) => None,
        }
    }

    fn send(&self, command: DesktopShellCommand) -> anyhow::Result<()> {
        match &self.transport {
            ShellTransport::PostMessage(window) => {
                message_only_window::post_command(*window, command)
            }
            ShellTransport::Channel(sender) => sender
                .send(command)
                .map_err(|_| anyhow::anyhow!("native UI stopped")),
        }
    }
}

pub(in crate::platform::windows) enum DesktopShellCommand {
    DeleteTab { id: WindowHandle },
    Repaint(egui::ViewportId, tokio::time::Instant),
    NativePresentation(NativeAppearanceUpdate<Physical>),
    Activate(WindowHandle, dome_core::core_handle::FocusTrace),
    FocusSink(dome_core::core_handle::FocusTrace),
    NativeCommandsReady,
    Stop,
}

pub(in crate::platform::windows) struct DesktopShell {
    stopping: std::cell::Cell<bool>,
    painting: std::cell::Cell<bool>,
    receiving: std::cell::Cell<bool>,
    pending_commands: RefCell<std::collections::VecDeque<DesktopShellCommand>>,
    overlays: RefCell<NativeOverlays>,
    tray: Rc<NativeTray>,
    native_commands: NativeCommands,
    native_stream: RefCell<Option<tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>>>,
    native_waker: Waker,
    taskbar: RefCell<Taskbar>,
    wake: DesktopShellHandle,
    renderer_waker: Waker,
    scene: Rc<RefCell<OverlayScene<Physical>>>,
    renderer_updates: RefCell<Option<futures::stream::BoxStream<'static, DomeUpdate<Physical>>>>,
}

impl DesktopShell {
    pub(in crate::platform::windows) fn new(
        tray: Rc<NativeTray>,
        wake: DesktopShellHandle,
        overlays: NativeOverlays,
        renderer_updates: futures::stream::BoxStream<'static, DomeUpdate<Physical>>,
        native_stream: tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
    ) -> anyhow::Result<Self> {
        let taskbar = Taskbar::new()?;
        Ok(Self {
            stopping: std::cell::Cell::new(false),
            painting: std::cell::Cell::new(false),
            receiving: std::cell::Cell::new(false),
            pending_commands: RefCell::new(std::collections::VecDeque::new()),
            tray,
            overlays: RefCell::new(overlays),
            native_commands: NativeCommands::default(),
            native_stream: RefCell::new(Some(native_stream)),
            native_waker: Waker::from(Arc::new(NativeCommandsWake(wake.clone()))),
            taskbar: RefCell::new(taskbar),
            renderer_waker: Waker::from(Arc::new(RendererWake(wake.clone()))),
            wake,
            scene: Rc::new(RefCell::new(OverlayScene::new())),
            renderer_updates: RefCell::new(Some(renderer_updates)),
        })
    }

    pub(super) fn dispatch(&self, command: DesktopShellCommand) {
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
        if !self.pending_commands.borrow().is_empty() {
            self.native_waker.wake_by_ref();
        }
    }

    pub(super) fn receive_updates(&self) {
        if self.stopping.get() {
            return;
        }
        let updates = {
            let mut receiver = self.renderer_updates.borrow_mut();
            let Some(receiver) = receiver.as_mut() else {
                return;
            };
            crate::platform::overlay_scene::receive_updates(receiver, &self.renderer_waker)
        };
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
        if !self.pending_commands.borrow().is_empty() {
            self.native_waker.wake_by_ref();
        }
    }

    pub(super) fn receive_native_commands(&self) {
        {
            let mut stream = self.native_stream.borrow_mut();
            if let Some(stream) = stream.as_mut() {
                receive_native_prefix(
                    stream,
                    &self.native_commands,
                    &self.native_waker,
                    |update| {
                        self.dispatch(DesktopShellCommand::NativePresentation(update));
                    },
                );
            }
        }
        self.drain_native_commands();
    }

    pub(super) fn native_commands_drained(&self) -> bool {
        !self.painting.get()
            && !self.receiving.get()
            && !self.tray.is_tracking_menu()
            && self.pending_commands.borrow().is_empty()
            && self.native_commands.is_idle()
            && self
                .native_stream
                .borrow()
                .as_ref()
                .is_none_or(|stream| stream.is_closed() && stream.is_empty())
    }

    pub(super) fn stop_rendering(&self) {
        self.stopping.set(true);
        self.renderer_updates.borrow_mut().take();
    }

    pub(super) fn teardown(&self) {
        tracing::info!(
            operation = "desktop_shell_teardown",
            "Restoring taskbar entries and retiring native overlays"
        );
        self.native_stream.borrow_mut().take();
        self.taskbar.borrow_mut().restore();
        let windows = self.overlays.borrow_mut().take_windows();
        drop(windows);
    }

    fn apply_command(&self, command: DesktopShellCommand) {
        match command {
            DesktopShellCommand::DeleteTab { id } => self.taskbar.borrow_mut().remove(id),
            DesktopShellCommand::Repaint(viewport, deadline) => {
                self.overlays.borrow_mut().repaint(viewport, deadline);
            }
            DesktopShellCommand::NativePresentation(update) => {
                if self.stopping.get() {
                    return;
                }
                if let NativeAppearanceUpdate::Retired(window) = &update {
                    let retired = self.overlays.borrow_mut().retire(*window);
                    drop(retired);
                }
                self.scene.borrow_mut().update_native_appearance(update);
            }
            DesktopShellCommand::Activate(window, trace) => {
                trace.stage("activation_shell_delivery", Some(window));
                self.native_commands
                    .push(NativeCommand::Activate(window, trace));
                self.drain_native_commands();
            }
            DesktopShellCommand::FocusSink(trace) => {
                trace.stage("activation_shell_delivery", None);
                self.native_commands.push(NativeCommand::FocusSink(trace));
                self.drain_native_commands();
            }
            DesktopShellCommand::NativeCommandsReady => {
                self.receive_updates();
                self.receive_native_commands();
            }
            DesktopShellCommand::Stop => unreachable!("RunLoop handles native stop"),
        }
    }

    fn draw_frame(&self) {
        self.taskbar.borrow_mut().attempt_pending_removals();
        let dirty = !self.scene.borrow_mut().take_pending_redraws().is_empty();
        if !dirty {
            self.overlays.borrow_mut().paint_retained();
            return;
        }
        let scene = self.scene.borrow();
        let Some(logical) = scene.logical() else {
            return;
        };
        let Some(inputs) = crate::platform::windows::overlays::scene::render_inputs(&scene) else {
            return;
        };
        let tabs = crate::platform::windows::overlays::scene::tab_placements_from_logical(logical);
        let coverage_scene = self.scene.clone();
        let coverage_check: Rc<dyn Fn(dome_core::ContainerId) -> bool> =
            Rc::new(move |container| {
                coverage_scene
                    .borrow()
                    .is_container_covered_by_fullscreen(container)
            });
        self.taskbar.borrow_mut().reconcile(&inputs.taskbar);
        self.tray.update_workspaces(&inputs.workspaces);
        let sink = SinkInstructions {
            order: inputs.sink_order,
            parked_windows: inputs
                .taskbar
                .iter()
                .filter_map(|(&id, &visible)| (!visible).then_some(id))
                .collect(),
        };
        let mut overlays = self.overlays.borrow_mut();
        overlays.reconcile_tabs_from_logical(&tabs, &logical.appearance, coverage_check);
        if let Err(error) = overlays.reconcile(
            &inputs.overlays,
            &logical.appearance,
            &sink,
            &inputs.reported_frames,
        ) {
            tracing::warn!(%error, "Failed to apply overlays");
        }
    }

    fn drain_native_commands(&self) {
        self.native_commands.drain(
            || {
                let menu_tracking = self.tray.is_tracking_menu();
                let blocked = menu_tracking || self.overlays.try_borrow().is_err();
                if blocked {
                    tracing::trace!(
                        operation = "drain_native_commands",
                        menu_tracking,
                        reason = "native_owner_busy",
                        "Native command execution deferred"
                    );
                }
                blocked
            },
            |command| match command {
                NativeCommand::Activate(window, trace) => {
                    let _span = trace.span().entered();
                    trace.stage("activation_execution", Some(window));
                    super::foreground::force_set_foreground(super::hwnd(window));
                    trace.stage("activation_setter_return", Some(window));
                }
                NativeCommand::FocusSink(trace) => {
                    let _span = trace.span().entered();
                    trace.stage("activation_execution", None);
                    self.execute_sink_focus();
                    trace.stage("activation_handler_return", None);
                }
            },
        );
        if self.native_commands.has_pending()
            && !self.tray.is_tracking_menu()
            && let Some(window) = self.wake.native_window()
        {
            message_only_window::wake_native_commands(window);
        }
    }

    fn execute_sink_focus(&self) {
        let hwnd = self.overlays.borrow().sink_hwnd();
        if let Some(hwnd) = hwnd {
            tracing::debug!(window_handle = %super::window_handle(hwnd), operation = "focus_sink", "Activating native focus sink");
            super::foreground::force_set_foreground(hwnd);
        } else {
            tracing::debug!(
                operation = "focus_sink",
                reason = "sink_unavailable",
                "Sink focus skipped"
            );
        }
    }
}

#[derive(Clone)]
enum ShellTransport {
    PostMessage(WindowHandle),
    Channel(tokio::sync::mpsc::UnboundedSender<DesktopShellCommand>),
}

struct RendererWake(DesktopShellHandle);
impl std::task::Wake for RendererWake {
    fn wake(self: Arc<Self>) {
        if let Some(window) = self.0.native_window() {
            message_only_window::wake_native_commands(window);
        }
    }
}

struct NativeCommandsWake(DesktopShellHandle);
impl std::task::Wake for NativeCommandsWake {
    fn wake(self: Arc<Self>) {
        if let Some(window) = self.0.native_window() {
            message_only_window::wake_native_commands(window);
        }
    }
}

fn receive_native_prefix(
    stream: &mut tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
    commands: &NativeCommands,
    waker: &Waker,
    mut receive_presentation: impl FnMut(NativeAppearanceUpdate<Physical>),
) {
    let received = crate::platform::overlay_scene::receive_prefix(stream, waker);
    for command in received {
        match command {
            DesktopShellCommand::Activate(window, trace) => {
                trace.stage("activation_shell_delivery", Some(window));
                commands.push(NativeCommand::Activate(window, trace));
            }
            DesktopShellCommand::FocusSink(trace) => {
                trace.stage("activation_shell_delivery", None);
                commands.push(NativeCommand::FocusSink(trace));
            }
            DesktopShellCommand::NativePresentation(update) => receive_presentation(update),
            _ => {
                unreachable!("native stream carries presentation and activation")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_presentation_wakes_the_shell_and_reaches_the_retained_scene() {
        use crate::platform::overlay_scene::{NativeAppearance, NativeRepresentation};
        use std::sync::atomic::{AtomicBool, Ordering};

        struct ShellWake(AtomicBool);
        impl std::task::Wake for ShellWake {
            fn wake(self: Arc<Self>) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let wake = Arc::new(ShellWake(AtomicBool::new(false)));
        let waker = Waker::from(wake.clone());
        let (sender, mut stream) = tokio::sync::mpsc::unbounded_channel();
        let commands = NativeCommands::default();
        let mut scene = OverlayScene::new();
        receive_native_prefix(&mut stream, &commands, &waker, |update| {
            scene.update_native_appearance(update)
        });
        let window = WindowHandle::new(1);
        let mut presentation = NativeAppearance {
            actual_frame: dome_core::PixelRect::new(10, 20, 300, 200),
            corner_radius: dome_core::FractionalLength::ZERO,
            native_focused: false,
            representation: NativeRepresentation::RealWindow,
        };
        sender
            .send(DesktopShellCommand::NativePresentation(
                NativeAppearanceUpdate::Registered {
                    window,
                    appearance: presentation.clone(),
                },
            ))
            .unwrap();
        assert!(wake.0.swap(false, Ordering::SeqCst));
        receive_native_prefix(&mut stream, &commands, &waker, |update| {
            scene.update_native_appearance(update)
        });
        assert_eq!(scene.native_appearance(&window), Some(&presentation));
        receive_native_prefix(&mut stream, &commands, &waker, |_| {
            panic!("mailbox should be idle")
        });
        wake.0.store(false, Ordering::SeqCst);
        presentation.actual_frame = dome_core::PixelRect::new(40, 50, 400, 300);
        sender
            .send(DesktopShellCommand::NativePresentation(
                NativeAppearanceUpdate::Changed {
                    window,
                    appearance: presentation.clone(),
                },
            ))
            .unwrap();
        assert!(wake.0.swap(false, Ordering::SeqCst));
        receive_native_prefix(&mut stream, &commands, &waker, |update| {
            scene.update_native_appearance(update)
        });
        assert_eq!(scene.native_appearance(&window), Some(&presentation));
        receive_native_prefix(&mut stream, &commands, &waker, |_| {
            panic!("mailbox should be idle")
        });
        wake.0.store(false, Ordering::SeqCst);
        sender
            .send(DesktopShellCommand::NativePresentation(
                NativeAppearanceUpdate::Retired(window),
            ))
            .unwrap();
        assert!(wake.0.load(Ordering::SeqCst));
        receive_native_prefix(&mut stream, &commands, &waker, |update| {
            scene.update_native_appearance(update)
        });
        assert!(scene.native_appearance(&window).is_none());
    }

    #[test]
    fn closed_native_stream_drains_submitted_commands_after_menu_completion() {
        let (sender, mut stream) = tokio::sync::mpsc::unbounded_channel();
        let trace = dome_core::core_handle::FocusTrace {
            origin: "synthetic_activation",
            process_id: Some(42),
            started_at: tokio::time::Instant::now() - std::time::Duration::from_secs(2),
        };
        sender
            .send(DesktopShellCommand::Activate(WindowHandle::new(1), trace))
            .unwrap();
        sender.send(DesktopShellCommand::FocusSink(trace)).unwrap();
        drop(sender);
        let commands = NativeCommands::default();
        receive_native_prefix(&mut stream, &commands, Waker::noop(), |_| {
            panic!("unexpected presentation")
        });
        commands.drain(|| true, |_| panic!("menu tracking"));
        assert!(stream.is_closed() && stream.is_empty());
        assert!(!commands.is_idle());
        let mut executed = Vec::new();
        commands.drain(|| false, |command| executed.push(command));
        assert_eq!(
            executed,
            [
                NativeCommand::Activate(WindowHandle::new(1), trace),
                NativeCommand::FocusSink(trace)
            ]
        );
        assert!(commands.is_idle());
    }

    #[test]
    fn closed_native_stream_waits_for_reentrant_and_menu_deferred_commands() {
        let (sender, mut stream) = tokio::sync::mpsc::unbounded_channel();
        let last_producer = sender.clone();
        let trace = dome_core::core_handle::FocusTrace::new("queued_before_stop", None);
        let first = WindowHandle::new(1);
        let second = WindowHandle::new(2);
        sender
            .send(DesktopShellCommand::Activate(first, trace))
            .unwrap();
        drop(sender);
        let commands = NativeCommands::default();
        receive_native_prefix(&mut stream, &commands, Waker::noop(), |_| {});
        assert!(!stream.is_closed());
        let mut producer = Some(last_producer);
        let mut executed = Vec::new();
        let menu = std::cell::Cell::new(false);
        commands.drain(
            || menu.get(),
            |command| {
                executed.push(command);
                producer
                    .take()
                    .unwrap()
                    .send(DesktopShellCommand::Activate(second, trace))
                    .unwrap();
                receive_native_prefix(&mut stream, &commands, Waker::noop(), |_| {});
                assert!(stream.is_closed() && stream.is_empty());
                assert!(!commands.is_idle());
                commands.drain(|| false, |_| panic!("reentrant execution"));
                menu.set(true);
            },
        );
        commands.drain(|| menu.get(), |_| panic!("menu still active"));
        assert!(!commands.is_idle());
        assert_eq!(executed, [NativeCommand::Activate(first, trace)]);
        menu.set(false);
        commands.drain(
            || menu.get(),
            |command| {
                assert!(
                    !commands.is_idle(),
                    "active execution still owns native resources"
                );
                executed.push(command);
            },
        );
        assert_eq!(
            executed,
            [
                NativeCommand::Activate(first, trace),
                NativeCommand::Activate(second, trace)
            ]
        );
        assert!(stream.is_closed() && stream.is_empty() && commands.is_idle());
    }
}
