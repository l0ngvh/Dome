use futures::Stream;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Waker;

use dome_core::WindowHandle;

use super::message_only_window;
use super::taskbar::Taskbar;
use super::tray::{NativeTray, Tray};
use crate::platform::windows::overlays::scene::{NativeAppearanceUpdate, OverlayScene};
use crate::platform::windows::overlays::{NativeOverlays, SinkInstructions};
use dome_core::{DomeUpdate, Physical};

#[derive(Clone)]
pub(in crate::platform::windows) struct DesktopShellHandle {
    transport: ShellTransport,
}

impl DesktopShellHandle {
    pub(in crate::platform::windows) fn activate(
        &self,
        window: WindowHandle,
        trace: dome_core::core_handle::FocusTrace,
    ) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::Activate(window, trace))
            .map_err(|error| anyhow::anyhow!("activation queue rejected: {error}"))
    }

    pub(in crate::platform::windows) fn focus_sink(&self) -> anyhow::Result<()> {
        let trace = dome_core::core_handle::FocusTrace::new(tracing::debug_span!(
            "empty_selection_sink",
            process_id = std::process::id()
        ));
        let _span = trace.span().clone().entered();
        tracing::trace!("Activation submitted");
        self.send(DesktopShellCommand::FocusSink(trace))
            .map_err(|error| anyhow::anyhow!("focus sink queue rejected: {error}"))
    }

    pub(in crate::platform::windows) fn remove_tab(&self, id: WindowHandle) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::DeleteTab { id })
    }

    pub(in crate::platform::windows) fn stop(&self) -> anyhow::Result<()> {
        self.send(DesktopShellCommand::Stop)
    }

    pub(in crate::platform::windows) fn update_native_appearance(
        &self,
        update: NativeAppearanceUpdate,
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
    NativePresentation(NativeAppearanceUpdate),
    Activate(WindowHandle, dome_core::core_handle::FocusTrace),
    FocusSink(dome_core::core_handle::FocusTrace),
    NativeCommandsReady,
    Stop,
}

pub(super) struct DesktopShell {
    stopping: Cell<bool>,
    commands: ShellCommandQueues,
    overlays: RefCell<NativeOverlays>,
    tray: Rc<NativeTray>,
    taskbar: RefCell<Taskbar>,
    wake: DesktopShellHandle,
    renderer_waker: Waker,
    scene: Rc<RefCell<OverlayScene>>,
    renderer_updates: RefCell<Option<futures::stream::BoxStream<'static, DomeUpdate<Physical>>>>,
}

impl DesktopShell {
    pub(super) fn new(
        tray: Rc<NativeTray>,
        wake: DesktopShellHandle,
        overlays: NativeOverlays,
        renderer_updates: futures::stream::BoxStream<'static, DomeUpdate<Physical>>,
        native_stream: tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
    ) -> anyhow::Result<Self> {
        let taskbar = Taskbar::new()?;
        let stream_waker = Waker::from(Arc::new(NativeCommandsWake(wake.clone())));
        Ok(Self {
            stopping: Cell::new(false),
            commands: ShellCommandQueues::new(native_stream, stream_waker),
            tray,
            overlays: RefCell::new(overlays),
            taskbar: RefCell::new(taskbar),
            renderer_waker: Waker::from(Arc::new(RendererWake(wake.clone()))),
            wake,
            scene: Rc::new(RefCell::new(OverlayScene::new())),
            renderer_updates: RefCell::new(Some(renderer_updates)),
        })
    }

    pub(super) fn dispatch(&self, command: DesktopShellCommand) {
        self.commands.dispatch(command, self);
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
            let mut context = std::task::Context::from_waker(&self.renderer_waker);
            let mut received = Vec::new();
            while let std::task::Poll::Ready(Some(update)) =
                std::pin::Pin::new(&mut *receiver).poll_next(&mut context)
            {
                received.push(update);
            }
            received
        };
        let mut scene = self.scene.borrow_mut();
        for update in updates {
            scene.replace_publication(update.state);
        }
    }

    pub(super) fn on_frame(&self) {
        if self.stopping.get() || !self.commands.painting_started() {
            return;
        }
        self.draw_frame();
        self.commands.painting_finished(self);
    }

    pub(super) fn receive_native_commands(&self) {
        self.commands.receive(self);
    }

    pub(super) fn native_commands_drained(&self) -> bool {
        self.commands.native_work_drained(self)
    }

    pub(super) fn stop_rendering(&self) {
        self.stopping.set(true);
        self.renderer_updates.borrow_mut().take();
    }

    pub(super) fn teardown(&self) {
        self.commands.close_stream();
        self.taskbar.borrow_mut().restore();
        let windows = self.overlays.borrow_mut().take_windows();
        drop(windows);
    }

    fn draw_frame(&self) {
        self.taskbar.borrow_mut().attempt_pending_removals();
        let dirty = self.scene.borrow_mut().take_redraw_pending();
        if !dirty {
            self.overlays.borrow_mut().paint_retained();
            return;
        }
        let scene = self.scene.borrow();
        let Some(inputs) = scene.render_inputs() else {
            return;
        };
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
        overlays.reconcile_tabs_from_logical(&inputs.tabs, &inputs.appearance);
        if let Err(error) = overlays.reconcile(
            &inputs.overlays,
            &inputs.appearance,
            &sink,
            &inputs.reported_frames,
        ) {
            tracing::warn!(%error, "Failed to apply overlays");
        }
    }

    fn execute_sink_focus(&self) {
        let hwnd = self.overlays.borrow().sink_hwnd();
        if let Some(hwnd) = hwnd {
            super::foreground::force_set_foreground(hwnd);
        } else {
            tracing::debug!("Focus sink activation skipped without sink window");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeBlocker {
    MenuTracking,
    OverlayBorrowed,
}

struct ShellCommandQueues {
    general: RefCell<VecDeque<DesktopShellCommand>>,
    native: RefCell<VecDeque<DesktopShellCommand>>,
    stream: RefCell<Option<tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>>>,
    stream_waker: Waker,
    receiving_general: Cell<bool>,
    draining_native: Cell<bool>,
    painting: Cell<bool>,
}

trait ShellCommandEffects {
    fn apply_general(&self, command: DesktopShellCommand);
    fn native_blocker(&self) -> Option<NativeBlocker>;
    fn execute_native(&self, command: DesktopShellCommand);
    fn wake_native_commands(&self);
}

impl ShellCommandQueues {
    fn new(
        stream: tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
        stream_waker: Waker,
    ) -> Self {
        Self {
            general: RefCell::new(VecDeque::new()),
            native: RefCell::new(VecDeque::new()),
            stream: RefCell::new(Some(stream)),
            stream_waker,
            receiving_general: Cell::new(false),
            draining_native: Cell::new(false),
            painting: Cell::new(false),
        }
    }

    fn dispatch(&self, command: DesktopShellCommand, effects: &impl ShellCommandEffects) {
        match command {
            DesktopShellCommand::Activate(window, trace) => {
                trace.span().in_scope(|| {
                    tracing::trace!(window_handle = %window, "Activation delivered to desktop shell")
                });
                self.native
                    .borrow_mut()
                    .push_back(DesktopShellCommand::Activate(window, trace));
            }
            DesktopShellCommand::FocusSink(trace) => {
                trace
                    .span()
                    .in_scope(|| tracing::trace!("Activation delivered to desktop shell"));
                self.native
                    .borrow_mut()
                    .push_back(DesktopShellCommand::FocusSink(trace));
            }
            DesktopShellCommand::Stop => unreachable!("RunLoop handles native stop"),
            _ => self.general.borrow_mut().push_back(command),
        }
        self.drain(effects);
    }

    fn receive(&self, effects: &impl ShellCommandEffects) {
        let received = {
            let mut holder = self.stream.borrow_mut();
            let Some(stream) = holder.as_mut() else {
                return;
            };
            let count = stream.len().max(1);
            let mut context = std::task::Context::from_waker(&self.stream_waker);
            let mut received = Vec::new();
            for _ in 0..count {
                match stream.poll_recv(&mut context) {
                    std::task::Poll::Ready(Some(command)) => received.push(command),
                    _ => break,
                }
            }
            if received.len() == count {
                self.stream_waker.wake_by_ref();
            }
            received
        };
        for command in received {
            match command {
                DesktopShellCommand::Activate(window, trace) => {
                    trace.span().in_scope(|| {
                        tracing::trace!(window_handle = %window, "Activation delivered to desktop shell")
                    });
                    self.native
                        .borrow_mut()
                        .push_back(DesktopShellCommand::Activate(window, trace));
                }
                DesktopShellCommand::FocusSink(trace) => {
                    trace
                        .span()
                        .in_scope(|| tracing::trace!("Activation delivered to desktop shell"));
                    self.native
                        .borrow_mut()
                        .push_back(DesktopShellCommand::FocusSink(trace));
                }
                DesktopShellCommand::Stop => unreachable!("native stream excludes stop"),
                _ => self.general.borrow_mut().push_back(command),
            }
        }
        self.drain(effects);
    }

    fn drain(&self, effects: &impl ShellCommandEffects) {
        if !self.painting.get() && !self.receiving_general.replace(true) {
            let count = self.general.borrow().len();
            for _ in 0..count {
                let command = self.general.borrow_mut().pop_front();
                if let Some(command) = command {
                    effects.apply_general(command);
                }
            }
            self.receiving_general.set(false);
            if !self.general.borrow().is_empty() {
                effects.wake_native_commands();
            }
        }
        if self.painting.get() || self.draining_native.replace(true) {
            return;
        }
        let count = self.native.borrow().len();
        for _ in 0..count {
            if let Some(blocker) = effects.native_blocker() {
                tracing::debug!(?blocker, "Native command execution deferred");
                break;
            }
            let command = self.native.borrow_mut().pop_front();
            if let Some(command) = command {
                effects.execute_native(command);
            }
        }
        self.draining_native.set(false);
        if !self.native.borrow().is_empty()
            && !matches!(effects.native_blocker(), Some(NativeBlocker::MenuTracking))
        {
            effects.wake_native_commands();
        }
    }

    fn painting_started(&self) -> bool {
        !self.painting.replace(true)
    }
    fn painting_finished(&self, effects: &impl ShellCommandEffects) {
        self.painting.set(false);
        if !self.general.borrow().is_empty() || !self.native.borrow().is_empty() {
            effects.wake_native_commands();
        }
    }
    fn close_stream(&self) {
        self.stream.borrow_mut().take();
    }
    fn native_work_drained(&self, effects: &impl ShellCommandEffects) -> bool {
        !self.painting.get()
            && !self.receiving_general.get()
            && !self.draining_native.get()
            && effects.native_blocker().is_none()
            && self.general.borrow().is_empty()
            && self.native.borrow().is_empty()
            && self
                .stream
                .borrow()
                .as_ref()
                .is_none_or(|stream| stream.is_closed() && stream.is_empty())
    }
}

impl ShellCommandEffects for DesktopShell {
    fn apply_general(&self, command: DesktopShellCommand) {
        match command {
            DesktopShellCommand::DeleteTab { id } => self.taskbar.borrow_mut().remove(id),
            DesktopShellCommand::Repaint(viewport, deadline) => {
                self.overlays.borrow_mut().repaint(viewport, deadline)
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
            DesktopShellCommand::NativeCommandsReady => {
                self.receive_updates();
                self.commands.receive(self);
            }
            _ => unreachable!("general queue contains only general commands"),
        }
    }

    fn native_blocker(&self) -> Option<NativeBlocker> {
        if self.tray.is_tracking_menu() {
            Some(NativeBlocker::MenuTracking)
        } else if self.overlays.try_borrow().is_err() {
            Some(NativeBlocker::OverlayBorrowed)
        } else {
            None
        }
    }

    fn execute_native(&self, command: DesktopShellCommand) {
        match command {
            DesktopShellCommand::Activate(window, trace) => {
                let _span = trace.span().enter();
                tracing::trace!(window_handle = %window, "Activation started");
                super::foreground::force_set_foreground(super::hwnd(window));
                tracing::trace!(window_handle = %window, "Activation setter returned");
            }
            DesktopShellCommand::FocusSink(trace) => {
                let _span = trace.span().enter();
                tracing::trace!("Activation started");
                self.execute_sink_focus();
                tracing::trace!("Activation setter returned");
            }
            _ => unreachable!("native queue contains only native commands"),
        }
    }

    fn wake_native_commands(&self) {
        if let Some(window) = self.wake.native_window() {
            message_only_window::wake_native_commands(window);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct WakeCount(AtomicUsize);

    impl WakeCount {
        fn count(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }

        fn take(&self) -> usize {
            self.0.swap(0, Ordering::SeqCst)
        }
    }

    impl std::task::Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct TestEffects<'a> {
        queue: Cell<Option<&'a ShellCommandQueues>>,
        blocker: Cell<Option<NativeBlocker>>,
        publication_revision: Cell<usize>,
        foreground: Cell<Option<WindowHandle>>,
        sink_focused: Cell<bool>,
        presentation_count: Cell<usize>,
        general_work_count: Cell<usize>,
        events: RefCell<Vec<String>>,
        wake: Arc<WakeCount>,
        reentrant: RefCell<Option<DesktopShellCommand>>,
        blocker_after_execute: Cell<Option<NativeBlocker>>,
    }

    impl<'a> TestEffects<'a> {
        fn new(queue: &'a ShellCommandQueues, wake: Arc<WakeCount>) -> Self {
            Self {
                queue: Cell::new(Some(queue)),
                blocker: Cell::new(None),
                publication_revision: Cell::new(0),
                foreground: Cell::new(None),
                sink_focused: Cell::new(false),
                presentation_count: Cell::new(0),
                general_work_count: Cell::new(0),
                events: RefCell::new(Vec::new()),
                wake,
                reentrant: RefCell::new(None),
                blocker_after_execute: Cell::new(None),
            }
        }
    }

    impl ShellCommandEffects for TestEffects<'_> {
        fn apply_general(&self, command: DesktopShellCommand) {
            match command {
                DesktopShellCommand::NativeCommandsReady => {
                    self.publication_revision
                        .set(self.publication_revision.get() + 1);
                    self.events.borrow_mut().push("renderer_poll".into());
                    self.queue.get().unwrap().receive(self);
                }
                DesktopShellCommand::NativePresentation(_) => {
                    self.presentation_count
                        .set(self.presentation_count.get() + 1);
                    self.events.borrow_mut().push("presentation".into());
                }
                DesktopShellCommand::DeleteTab { .. } => {
                    self.general_work_count
                        .set(self.general_work_count.get() + 1);
                    self.events.borrow_mut().push("general".into());
                }
                DesktopShellCommand::Repaint(..) => {
                    self.events.borrow_mut().push("repaint".into());
                }
                _ => unreachable!("general queue contains only general commands"),
            }
        }

        fn native_blocker(&self) -> Option<NativeBlocker> {
            self.blocker.get()
        }

        fn execute_native(&self, command: DesktopShellCommand) {
            match command {
                DesktopShellCommand::Activate(window, _) => {
                    self.foreground.set(Some(window));
                    self.sink_focused.set(false);
                    self.events.borrow_mut().push(format!("activate:{window}"));
                }
                DesktopShellCommand::FocusSink(_) => {
                    self.foreground.set(None);
                    self.sink_focused.set(true);
                    self.events.borrow_mut().push("sink".into());
                }
                _ => unreachable!("native queue contains only native commands"),
            }
            if let Some(blocker) = self.blocker_after_execute.get() {
                self.blocker.set(Some(blocker));
            }
            if let Some(command) = self.reentrant.borrow_mut().take() {
                self.queue.get().unwrap().dispatch(command, self);
            }
        }

        fn wake_native_commands(&self) {
            self.wake.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn activation(window: isize) -> DesktopShellCommand {
        DesktopShellCommand::Activate(
            WindowHandle::new(window),
            dome_core::core_handle::FocusTrace::new(tracing::Span::none()),
        )
    }

    fn presentation(window: isize) -> DesktopShellCommand {
        DesktopShellCommand::NativePresentation(NativeAppearanceUpdate::Registered {
            window: WindowHandle::new(window),
            appearance: crate::platform::windows::overlays::scene::NativeAppearance {
                actual_frame: dome_core::PixelRect::new(10, 20, 300, 200),
                corner_radius: dome_core::FractionalLength::ZERO,
                native_focused: false,
                representation:
                    crate::platform::windows::overlays::scene::NativeRepresentation::RealWindow,
            },
        })
    }

    fn queue() -> (
        tokio::sync::mpsc::UnboundedSender<DesktopShellCommand>,
        ShellCommandQueues,
        Arc<WakeCount>,
    ) {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        let wake = Arc::new(WakeCount(AtomicUsize::new(0)));
        let commands = ShellCommandQueues::new(receiver, Waker::from(wake.clone()));
        (sender, commands, wake)
    }

    fn drive_recorded_wake(
        commands: &ShellCommandQueues,
        effects: &TestEffects<'_>,
        wake: &WakeCount,
    ) {
        assert!(
            wake.take() > 0,
            "the fixture must dispatch only recorded wakes"
        );
        commands.dispatch(DesktopShellCommand::NativeCommandsReady, effects);
    }

    fn register_stream_waker(commands: &ShellCommandQueues, effects: &TestEffects<'_>) {
        commands.dispatch(DesktopShellCommand::NativeCommandsReady, effects);
        effects.events.borrow_mut().clear();
    }

    #[test]
    fn handle_submits_activation_and_focus_sink_and_reports_rejection() {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let handle = DesktopShellHandle::from_sender(sender);
        let trace = dome_core::core_handle::FocusTrace::new(tracing::Span::none());
        handle.activate(WindowHandle::new(7), trace).unwrap();
        handle.focus_sink().unwrap();
        assert!(matches!(
            receiver.try_recv(),
            Ok(DesktopShellCommand::Activate(window, _)) if window == WindowHandle::new(7)
        ));
        assert!(matches!(
            receiver.try_recv(),
            Ok(DesktopShellCommand::FocusSink(_))
        ));

        drop(receiver);
        assert!(
            handle
                .activate(
                    WindowHandle::new(8),
                    dome_core::core_handle::FocusTrace::new(tracing::Span::none())
                )
                .is_err()
        );
        assert!(handle.focus_sink().is_err());
    }

    #[test]
    fn menu_completion_preserves_native_order_and_allows_general_work() {
        let (sender, commands, wake) = queue();
        drop(sender);
        let effects = TestEffects::new(&commands, wake.clone());
        effects.blocker.set(Some(NativeBlocker::MenuTracking));
        commands.dispatch(activation(1), &effects);
        commands.dispatch(
            DesktopShellCommand::FocusSink(dome_core::core_handle::FocusTrace::new(
                tracing::Span::none(),
            )),
            &effects,
        );
        commands.dispatch(
            DesktopShellCommand::DeleteTab {
                id: WindowHandle::new(9),
            },
            &effects,
        );
        commands.dispatch(activation(2), &effects);
        assert_eq!(*effects.events.borrow(), ["general"]);
        assert_eq!(effects.general_work_count.get(), 1);
        assert_eq!(effects.foreground.get(), None);
        assert_eq!(wake.count(), 0, "menu completion supplies the wake");

        effects.blocker.set(None);
        effects.wake_native_commands();
        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(
            *effects.events.borrow(),
            [
                "general",
                "renderer_poll",
                "activate:1",
                "sink",
                "activate:2"
            ]
        );
        assert_eq!(effects.foreground.get(), Some(WindowHandle::new(2)));
        assert!(!effects.sink_focused.get());
        assert_eq!(effects.publication_revision.get(), 1);
        assert!(commands.native_work_drained(&effects));
    }

    #[test]
    fn reentrant_native_work_waits_for_a_recorded_next_prefix_wake() {
        let (sender, commands, wake) = queue();
        drop(sender);
        let effects = TestEffects::new(&commands, wake.clone());
        effects.reentrant.borrow_mut().replace(activation(3));

        commands.dispatch(activation(1), &effects);
        assert_eq!(*effects.events.borrow(), ["activate:1"]);
        assert_eq!(wake.count(), 1);
        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(
            *effects.events.borrow(),
            ["activate:1", "renderer_poll", "activate:3"]
        );
        assert!(commands.native_work_drained(&effects));
    }

    #[test]
    fn menu_started_during_activation_holds_the_remaining_prefix() {
        let (_sender, commands, wake) = queue();
        let effects = TestEffects::new(&commands, wake.clone());
        assert!(commands.painting_started());
        commands.dispatch(activation(1), &effects);
        commands.dispatch(activation(2), &effects);
        commands.painting_finished(&effects);
        effects
            .blocker_after_execute
            .set(Some(NativeBlocker::MenuTracking));

        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(*effects.events.borrow(), ["renderer_poll", "activate:1"]);
        assert_eq!(wake.count(), 0, "menu tracking suppresses native retry");

        effects.blocker.set(None);
        effects.blocker_after_execute.set(None);
        effects.wake_native_commands();
        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(
            *effects.events.borrow(),
            ["renderer_poll", "activate:1", "renderer_poll", "activate:2"]
        );
    }

    #[test]
    fn overlay_borrowing_records_a_retry_wake() {
        let (_sender, commands, wake) = queue();
        let effects = TestEffects::new(&commands, wake.clone());
        effects.blocker.set(Some(NativeBlocker::OverlayBorrowed));
        commands.dispatch(activation(1), &effects);
        assert!(effects.events.borrow().is_empty());
        assert_eq!(wake.count(), 1);

        effects.blocker.set(None);
        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(*effects.events.borrow(), ["renderer_poll", "activate:1"]);
    }

    #[test]
    fn readiness_polls_renderer_before_native_and_presentation_and_recurs() {
        let (sender, commands, wake) = queue();
        let effects = TestEffects::new(&commands, wake.clone());
        register_stream_waker(&commands, &effects);
        sender.send(activation(1)).unwrap();
        sender.send(presentation(1)).unwrap();

        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(*effects.events.borrow(), ["renderer_poll", "activate:1"]);
        assert!(wake.count() > 0, "a full prefix and backlog recur");

        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(
            *effects.events.borrow(),
            [
                "renderer_poll",
                "activate:1",
                "presentation",
                "renderer_poll"
            ]
        );
        assert_eq!(effects.presentation_count.get(), 1);
        assert_eq!(effects.publication_revision.get(), 2);
    }

    #[test]
    fn closed_stream_drains_after_menu_completion() {
        let (sender, commands, wake) = queue();
        let effects = TestEffects::new(&commands, wake.clone());
        register_stream_waker(&commands, &effects);
        effects.blocker.set(Some(NativeBlocker::MenuTracking));
        sender.send(activation(1)).unwrap();
        drop(sender);
        drive_recorded_wake(&commands, &effects, &wake);
        assert!(!commands.native_work_drained(&effects));
        assert_eq!(wake.count(), 1, "the captured full prefix recurs");

        effects.blocker.set(None);
        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(
            *effects.events.borrow(),
            ["renderer_poll", "renderer_poll", "activate:1"]
        );
        assert!(commands.native_work_drained(&effects));
    }

    #[test]
    fn painting_finished_wakes_deferred_work_without_draining_it() {
        let (_sender, commands, wake) = queue();
        let effects = TestEffects::new(&commands, wake.clone());
        assert!(commands.painting_started());
        commands.dispatch(activation(1), &effects);
        assert!(effects.events.borrow().is_empty());

        commands.painting_finished(&effects);
        assert!(effects.events.borrow().is_empty());
        assert_eq!(wake.count(), 1);
        drive_recorded_wake(&commands, &effects, &wake);
        assert_eq!(*effects.events.borrow(), ["renderer_poll", "activate:1"]);
    }
}
