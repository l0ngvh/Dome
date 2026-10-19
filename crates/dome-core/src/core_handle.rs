use tokio::sync::mpsc;

use crate::config::Keystroke;
use crate::dome::Operation;
use crate::{
    Child, ContainerId, LimitObservation, MonitorHandle, Physical, PixelRect, ReportedMonitor,
    UnitKind, WindowHandle, WindowMetadata,
};

/// Carries the span created where a focus request starts, so every thread
/// that handles the request logs inside it.
#[derive(Clone, Debug)]
pub struct FocusTrace {
    span: tracing::Span,
}

impl FocusTrace {
    pub fn new(span: tracing::Span) -> Self {
        Self { span }
    }

    pub fn span(&self) -> &tracing::Span {
        &self.span
    }
}

#[derive(Clone)]
pub struct CoreHandle<U: UnitKind> {
    sender: mpsc::UnboundedSender<Operation<U>>,
}

impl<U: UnitKind> CoreHandle<U> {
    /// Stops after operations already queued ahead of this request.
    pub fn request_stop(&self) {
        self.send(Operation::Stop);
    }

    pub fn reload(&self) {
        self.send(Operation::Reload);
    }

    /// The `borderless` flag is applied only after admission. Existing
    /// handles are ignored.
    pub fn insert_window(
        &self,
        window: WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        rectangle: PixelRect<U>,
        borderless: bool,
    ) {
        self.send_for_window(
            window,
            Operation::InsertWindow {
                window,
                metadata,
                rectangle,
                borderless,
            },
        );
    }

    pub fn window_destroyed(&self, window: WindowHandle) {
        self.send_for_window(window, Operation::WindowDestroyed(window));
    }

    pub fn window_minimized(&self, window: WindowHandle) {
        self.send_for_window(window, Operation::WindowMinimized(window));
    }

    pub fn window_restored(&self, window: WindowHandle) {
        self.send_for_window(window, Operation::WindowRestored(window));
    }

    pub fn window_focused_with_trace(
        &self,
        window: WindowHandle,
        was_minimized: bool,
        trace: FocusTrace,
    ) {
        let _span = trace.span().clone().entered();
        self.send_for_window(
            window,
            Operation::WindowFocused {
                window,
                was_minimized,
                trace,
            },
        );
    }

    /// When `was_minimized` is true, logical membership is restored before
    /// fullscreen entry.
    pub fn set_fullscreen(&self, window: WindowHandle, was_minimized: bool) {
        self.send_for_window(
            window,
            Operation::SetFullscreen {
                window,
                was_minimized,
            },
        );
    }

    pub fn unset_fullscreen(&self, window: WindowHandle) {
        self.send_for_window(window, Operation::UnsetFullscreen(window));
    }

    pub fn set_window_title(&self, window: WindowHandle, title: String) {
        self.send_for_window(window, Operation::SetWindowTitle { window, title });
    }

    pub fn set_window_constraint(&self, window: WindowHandle, constraint: LimitObservation<U>) {
        self.send_for_window(
            window,
            Operation::SetWindowConstraint { window, constraint },
        );
    }

    pub fn apply_monitors(&self, monitors: Vec<ReportedMonitor<U>>, primary: MonitorHandle) {
        self.send(Operation::ApplyMonitors { monitors, primary });
    }

    pub fn handle_action(&self, action: dome_ipc::action::Action) {
        if let Err(mpsc::error::SendError(Operation::HandleAction(action))) =
            self.sender.send(Operation::HandleAction(action))
        {
            tracing::debug!(?action, "Core action delivery failed");
        }
    }

    pub fn set_focus(&self, window: WindowHandle) {
        if self.sender.send(Operation::SetFocus(window)).is_err() {
            tracing::debug!(window_handle = %window, "Core focus delivery failed");
        }
    }

    pub fn focus_tab(&self, container: ContainerId, child: Child) {
        if self
            .sender
            .send(Operation::FocusTab { container, child })
            .is_err()
        {
            tracing::debug!(%container, %child, "Core tab focus delivery failed");
        }
    }

    pub fn run_binding(&self, keymap: String, keystroke: Keystroke) {
        if let Err(mpsc::error::SendError(Operation::RunBinding { keymap, keystroke })) = self
            .sender
            .send(Operation::RunBinding { keymap, keystroke })
        {
            tracing::debug!(%keymap, %keystroke, "Core binding delivery failed");
        }
    }

    pub(super) fn new(sender: mpsc::UnboundedSender<Operation<U>>) -> Self {
        Self { sender }
    }

    fn send(&self, operation: Operation<U>) {
        if self.sender.send(operation).is_err() {
            tracing::debug!("Core operation delivery failed");
        }
    }

    fn send_for_window(&self, window: WindowHandle, operation: Operation<U>) {
        if self.sender.send(operation).is_err() {
            tracing::debug!(window_handle = %window, "Core window operation delivery failed");
        }
    }
}

impl CoreHandle<Physical> {
    /// Windows-specific compound movement combining restoration, borderless
    /// classification and constraints in one operation.
    pub fn window_moved(
        &self,
        window: WindowHandle,
        unminimized: bool,
        borderless: Option<bool>,
        constraints: Option<LimitObservation<Physical>>,
    ) {
        self.send_for_window(
            window,
            Operation::WindowMoved {
                window,
                unminimized,
                borderless,
                constraints,
            },
        );
    }
}
