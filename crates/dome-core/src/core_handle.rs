use tokio::sync::{mpsc, oneshot};
use tracing::Instrument;
use tracing::instrument::Instrumented;

use crate::config::Keystroke;
use crate::dome::Operation;
use crate::{
    Child, ContainerId, LimitObservation, MonitorHandle, Physical, PixelRect, ReportedMonitor,
    UnitKind, WindowHandle, WindowMetadata,
};

#[derive(Debug)]
pub struct CoreStopped;

impl std::fmt::Display for CoreStopped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Dome Core has stopped")
    }
}

impl std::error::Error for CoreStopped {}

/// Each operation carries the tracing span that was current where it was sent.
#[derive(Clone)]
pub struct CoreHandle<U: UnitKind> {
    sender: mpsc::UnboundedSender<Instrumented<Operation<U>>>,
}

impl<U: UnitKind> CoreHandle<U> {
    /// Asks Core to stop once Core has processed the operations queued ahead of
    /// this request.
    pub fn request_stop(&self) {
        self.send(Operation::Stop);
    }

    pub fn reload(&self) {
        self.send(Operation::Reload);
    }

    /// Returns Core's live logical state after operations accepted earlier.
    pub fn published_state(
        &self,
    ) -> impl Future<Output = Result<crate::PublishedState<U>, CoreStopped>> + use<U> {
        let (reply, response) = oneshot::channel();
        let sent = self
            .sender
            .send(Operation::QueryPublishedState(reply).in_current_span())
            .is_ok();
        async move {
            if !sent {
                return Err(CoreStopped);
            }
            response.await.map_err(|_| CoreStopped)
        }
    }

    /// Core ignores a `window` it already manages. A `borderless` window
    /// enters fullscreen only when Core admits it.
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

    pub fn window_focused(&self, window: WindowHandle, was_minimized: bool) {
        self.send_for_window(
            window,
            Operation::WindowFocused {
                window,
                was_minimized,
            },
        );
    }

    /// When `was_minimized` is true, Core restores the window from minimized
    /// before it enters fullscreen.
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
        if let Err(mpsc::error::SendError(operation)) = self
            .sender
            .send(Operation::HandleAction(action).in_current_span())
            && let Operation::HandleAction(action) = operation.into_inner()
        {
            tracing::debug!(?action, "Core action delivery failed");
        }
    }

    pub fn set_focus(&self, window: WindowHandle) {
        if self
            .sender
            .send(Operation::SetFocus(window).in_current_span())
            .is_err()
        {
            tracing::debug!(window_handle = %window, "Core focus delivery failed");
        }
    }

    pub fn focus_tab(&self, container: ContainerId, child: Child) {
        if self
            .sender
            .send(Operation::FocusTab { container, child }.in_current_span())
            .is_err()
        {
            tracing::debug!(%container, %child, "Core tab focus delivery failed");
        }
    }

    pub fn run_binding(&self, keymap: String, keystroke: Keystroke) {
        if let Err(mpsc::error::SendError(operation)) = self
            .sender
            .send(Operation::RunBinding { keymap, keystroke }.in_current_span())
            && let Operation::RunBinding { keymap, keystroke } = operation.into_inner()
        {
            tracing::debug!(%keymap, %keystroke, "Core binding delivery failed");
        }
    }

    pub(super) fn new(sender: mpsc::UnboundedSender<Instrumented<Operation<U>>>) -> Self {
        Self { sender }
    }

    fn send(&self, operation: Operation<U>) {
        if self.sender.send(operation.in_current_span()).is_err() {
            tracing::debug!("Core operation delivery failed");
        }
    }

    fn send_for_window(&self, window: WindowHandle, operation: Operation<U>) {
        if self.sender.send(operation.in_current_span()).is_err() {
            tracing::debug!(window_handle = %window, "Core window operation delivery failed");
        }
    }
}

impl CoreHandle<Physical> {
    /// A `None` observation leaves the matching window state unchanged.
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
