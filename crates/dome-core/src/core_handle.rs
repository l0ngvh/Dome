use tokio::sync::{mpsc, oneshot};

use crate::config::Keystroke;
use crate::dome::Operation;
use crate::{
    Child, ContainerId, FractionalLength, LimitObservation, Logical, MonitorHandle, Physical,
    PixelRect, ReportedMonitor, UnitKind, WindowHandle, WindowMetadata,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusTrace {
    pub origin: &'static str,
    pub started_at: tokio::time::Instant,
    pub process_id: Option<u32>,
}

impl FocusTrace {
    pub fn new(origin: &'static str, process_id: Option<u32>) -> Self {
        Self {
            origin,
            started_at: tokio::time::Instant::now(),
            process_id,
        }
    }

    pub fn stage(&self, stage: &'static str, window: Option<WindowHandle>) {
        tracing::trace!(origin = self.origin, process_id = ?self.process_id,
            window_handle = ?window, started_at = ?self.started_at,
            elapsed_ms = self.started_at.elapsed().as_secs_f64() * 1000.0,
            stage, "Focus diagnostic stage");
    }

    pub fn span(&self) -> tracing::Span {
        tracing::debug_span!("focus", origin = self.origin, process_id = ?self.process_id)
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
        corner_radius: FractionalLength<Logical>,
        borderless: bool,
    ) {
        self.send(Operation::InsertWindow {
            window,
            metadata,
            rectangle,
            corner_radius,
            borderless,
        });
    }

    pub fn window_destroyed(&self, window: WindowHandle) {
        self.send(Operation::WindowDestroyed(window));
    }

    pub fn window_minimized(&self, window: WindowHandle) {
        self.send(Operation::WindowMinimized(window));
    }

    pub fn window_restored(&self, window: WindowHandle) {
        self.send(Operation::WindowRestored(window));
    }

    /// When `was_minimized` is true, logical membership is restored before
    /// focus adoption. Adoption deadlines use dispatch time, not diagnostic timestamps.
    pub fn window_focused(&self, window: WindowHandle, was_minimized: bool) {
        self.window_focused_with_trace(
            window,
            was_minimized,
            FocusTrace::new("core_submission", None),
        );
    }

    pub fn window_focused_with_trace(
        &self,
        window: WindowHandle,
        was_minimized: bool,
        trace: FocusTrace,
    ) {
        let _span = trace.span().entered();
        trace.stage("core_enqueue", Some(window));
        self.send(Operation::WindowFocused {
            window,
            was_minimized,
            trace,
            enqueued_at: tokio::time::Instant::now(),
        });
    }

    /// When `was_minimized` is true, logical membership is restored before
    /// fullscreen entry.
    pub fn set_fullscreen(&self, window: WindowHandle, was_minimized: bool) {
        self.send(Operation::SetFullscreen {
            window,
            was_minimized,
        });
    }

    pub fn unset_fullscreen(&self, window: WindowHandle) {
        self.send(Operation::UnsetFullscreen(window));
    }

    pub fn set_window_title(&self, window: WindowHandle, title: String) {
        self.send(Operation::SetWindowTitle { window, title });
    }

    pub fn set_window_corner_radius(
        &self,
        window: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    ) {
        self.send(Operation::SetWindowCornerRadius {
            window,
            corner_radius,
        });
    }

    pub fn set_window_constraint(&self, window: WindowHandle, constraint: LimitObservation<U>) {
        self.send(Operation::SetWindowConstraint { window, constraint });
    }

    pub fn apply_monitors(&self, monitors: Vec<ReportedMonitor<U>>, primary: MonitorHandle) {
        self.send(Operation::ApplyMonitors { monitors, primary });
    }

    pub fn handle_action(&self, action: dome_ipc::action::Action) {
        tracing::debug!(
            ?action,
            operation = "enqueue_action",
            "Core action submission requested"
        );
        if let Err(mpsc::error::SendError(Operation::HandleAction(action))) =
            self.sender.send(Operation::HandleAction(action))
        {
            tracing::warn!(
                ?action,
                operation = "enqueue_action",
                reason = "channel_closed",
                "Core operation delivery failed"
            );
        }
    }

    pub fn set_focus(&self, window: WindowHandle) {
        tracing::debug!(window_handle = %window, operation = "enqueue_focus", "Core focus submission requested");
        if self.sender.send(Operation::SetFocus(window)).is_err() {
            tracing::warn!(window_handle = %window, operation = "enqueue_focus", reason = "channel_closed", "Core operation delivery failed");
        }
    }

    pub fn focus_tab(&self, container: ContainerId, child: Child) {
        tracing::debug!(
            ?container,
            ?child,
            operation = "enqueue_focus_tab",
            "Core tab focus submission requested"
        );
        if self
            .sender
            .send(Operation::FocusTab { container, child })
            .is_err()
        {
            tracing::warn!(
                ?container,
                ?child,
                operation = "enqueue_focus_tab",
                reason = "channel_closed",
                "Core operation delivery failed"
            );
        }
    }

    pub fn run_binding(&self, keymap: String, keystroke: Keystroke) {
        tracing::debug!(%keymap, ?keystroke, operation = "enqueue_binding", "Core binding submission requested");
        if let Err(mpsc::error::SendError(Operation::RunBinding { keymap, keystroke })) = self
            .sender
            .send(Operation::RunBinding { keymap, keystroke })
        {
            tracing::warn!(%keymap, ?keystroke, operation = "enqueue_binding", reason = "channel_closed", "Core operation delivery failed");
        }
    }

    /// Enqueues the action for Core-local execution and returns a future that
    /// resolves when Core completes the operation or when delivery fails.
    /// Dropping the future does not retract queued work.
    pub fn handle_action_with_completion(
        &self,
        action: dome_ipc::action::Action,
    ) -> impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static {
        let (sender, receiver) = oneshot::channel();
        tracing::debug!(
            ?action,
            operation = "enqueue_ipc_action",
            "Core action submission requested"
        );
        if let Err(mpsc::error::SendError(Operation::HandleActionWithCompletion {
            action, ..
        })) = self.sender.send(Operation::HandleActionWithCompletion {
            action,
            completion: sender,
        }) {
            tracing::warn!(
                ?action,
                operation = "enqueue_ipc_action",
                reason = "channel_closed",
                "Core operation delivery failed"
            );
        }
        async move {
            receiver
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("application stopped")))
        }
    }

    /// Enqueues a layout save and returns a future that resolves on completion
    /// or delivery failure.
    pub fn save_layout(
        &self,
    ) -> impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static {
        let (sender, receiver) = oneshot::channel();
        tracing::debug!(
            operation = "enqueue_save_layout",
            "Core layout save submission requested"
        );
        if self
            .sender
            .send(Operation::SaveLayout { completion: sender })
            .is_err()
        {
            tracing::warn!(
                operation = "enqueue_save_layout",
                reason = "channel_closed",
                "Core operation delivery failed"
            );
        }
        async move {
            receiver
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("application stopped")))
        }
    }

    /// Enqueues a layout application and returns a future that resolves on
    /// completion or delivery failure.
    pub fn apply_layout(
        &self,
    ) -> impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static {
        let (sender, receiver) = oneshot::channel();
        tracing::debug!(
            operation = "enqueue_apply_layout",
            "Core layout application submission requested"
        );
        if self
            .sender
            .send(Operation::ApplyLayout { completion: sender })
            .is_err()
        {
            tracing::warn!(
                operation = "enqueue_apply_layout",
                reason = "channel_closed",
                "Core operation delivery failed"
            );
        }
        async move {
            receiver
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("application stopped")))
        }
    }

    pub(super) fn new(sender: mpsc::UnboundedSender<Operation<U>>) -> Self {
        Self { sender }
    }

    fn send(&self, operation: Operation<U>) {
        let (source, window_handle) = operation.diagnostics();
        if self.sender.send(operation).is_err() {
            tracing::warn!(
                source,
                ?window_handle,
                operation = "enqueue_operation",
                reason = "channel_closed",
                "Core operation delivery failed"
            );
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
        self.send(Operation::WindowMoved {
            window,
            unminimized,
            borderless,
            constraints,
        });
    }
}
