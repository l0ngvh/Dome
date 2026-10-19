use std::cell::RefCell;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures::Stream;
use tokio::sync::{mpsc, oneshot};

use crate::config::{Keystroke, LuaRuntime};
use crate::core_handle::FocusTrace;
use crate::state::DomeState;
use crate::{
    Child, ContainerId, CoreHandle, DomeUpdate, FractionalLength, KeymapEffects, LimitObservation,
    Logical, MonitorHandle, PixelRect, PlatformOperations, PreferredLayouts, ReportedMonitor,
    UnitKind, WindowHandle, WindowMetadata,
};

#[cfg(test)]
mod tests;

/// Initialized Core owner. Construct and run on the Core local executor.
pub struct Dome<U: UnitKind> {
    state: Rc<RefCell<DomeState<U>>>,
    receiver: mpsc::UnboundedReceiver<Operation<U>>,
    subscribers: Vec<mpsc::UnboundedSender<DomeUpdate<U>>>,
}

impl<U: UnitKind> Dome<U> {
    /// `primary` must identify a monitor in the snapshot.
    pub async fn new(
        config_path: String,
        layout_path: String,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
        operations: PlatformOperations,
        keymaps: Box<dyn KeymapEffects>,
    ) -> anyhow::Result<(Self, CoreHandle<U>)> {
        let source = (operations.read_file)(config_path.clone()).await;
        let (mut lua, config) = match LuaRuntime::load(
            config_path.clone(),
            layout_path.clone(),
            source,
        )
        .await
        {
            Ok(loaded) => loaded,
            Err(error) => {
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                {
                    tracing::info!(operation = "load_config", path = %config_path, reason = "not_found", "Config file not found, using defaults");
                } else {
                    tracing::warn!(operation = "load_config", path = %config_path, error = %format!("{error:#}"), "Failed to load config, using defaults");
                }
                LuaRuntime::load(
                    config_path,
                    layout_path.clone(),
                    Ok("return dome.defaults()".to_owned()),
                )
                .await?
            }
        };
        let layouts = PreferredLayouts::load_or_default(
            &layout_path,
            (operations.read_file)(layout_path.clone()).await,
        );
        lua.set_platform_operations(operations);
        let state = DomeState::new(lua, config, monitors, primary, layouts, keymaps).await?;
        state.borrow().apply_initial_settings();
        let (sender, receiver) = mpsc::unbounded_channel();
        Ok((
            Self {
                state,
                receiver,
                subscribers: Vec::new(),
            },
            CoreHandle::new(sender),
        ))
    }

    /// Subscribe before running. After yielding the updates queued at the start
    /// of a batch, the stream returns Pending and wakes the reader for another poll.
    pub fn subscribe(&mut self) -> impl Stream<Item = DomeUpdate<U>> + Unpin + 'static + use<U> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.subscribers.push(sender);
        Subscription {
            receiver,
            remaining: None,
        }
    }

    pub async fn run(mut self) {
        let mut clock = tokio::time::interval(std::time::Duration::from_nanos(1_000_000_000 / 120));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = clock.tick() => {
                    let update = self.state.borrow_mut().take_update();
                    for (subscriber, sender) in self.subscribers.iter().enumerate() {
                        if sender.send(update.clone()).is_err() {
                            for command in &update.commands {
                                let (operation, window_handle) = command_details(command);
                                tracing::error!(operation, %window_handle, subscriber, reason = "channel_closed", result = "not_submitted", "Core command publication failed");
                            }
                            tracing::error!(operation = "publish", subscriber, "Required Core subscription closed, stopping Core");
                            return;
                        }
                        for command in &update.commands {
                            let (operation, window_handle) = command_details(command);
                            tracing::debug!(operation, %window_handle, subscriber, result = "submitted", "Core command submitted to subscription");
                        }
                    }
                }
                operation = self.receiver.recv() => {
                    match operation {
                        Some(Operation::Stop) | None => break,
                        Some(operation) => handle_operation(&self.state, operation),
                    }
                }
            }
        }
    }
}

fn command_details(command: &crate::CompositorCommand) -> (&'static str, WindowHandle) {
    match command {
        crate::CompositorCommand::Close(window) => ("close", *window),
        crate::CompositorCommand::Minimize(window) => ("minimize", *window),
        crate::CompositorCommand::Restore(window) => ("restore", *window),
    }
}

struct Subscription<U> {
    receiver: mpsc::UnboundedReceiver<DomeUpdate<U>>,
    remaining: Option<usize>,
}

impl<U> Stream for Subscription<U> {
    type Item = DomeUpdate<U>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.remaining == Some(0) {
            this.remaining = None;
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        let remaining = this
            .remaining
            .get_or_insert_with(|| this.receiver.len().max(1));
        match this.receiver.poll_recv(context) {
            Poll::Ready(Some(update)) => {
                *remaining -= 1;
                Poll::Ready(Some(update))
            }
            result => {
                this.remaining = None;
                result
            }
        }
    }
}

pub(super) enum Operation<U: UnitKind> {
    InsertWindow {
        window: WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        rectangle: PixelRect<U>,
        corner_radius: FractionalLength<Logical>,
        borderless: bool,
    },
    WindowDestroyed(WindowHandle),
    WindowMinimized(WindowHandle),
    WindowRestored(WindowHandle),
    WindowFocused {
        window: WindowHandle,
        was_minimized: bool,
        trace: FocusTrace,
        enqueued_at: std::time::Instant,
    },
    SetFullscreen {
        window: WindowHandle,
        was_minimized: bool,
    },
    UnsetFullscreen(WindowHandle),
    SetWindowTitle {
        window: WindowHandle,
        title: String,
    },
    SetWindowCornerRadius {
        window: WindowHandle,
        corner_radius: FractionalLength<Logical>,
    },
    SetWindowConstraint {
        window: WindowHandle,
        constraint: LimitObservation<U>,
    },
    ApplyMonitors {
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
    },
    WindowMoved {
        window: WindowHandle,
        unminimized: bool,
        borderless: Option<bool>,
        constraints: Option<LimitObservation<U>>,
    },

    HandleAction(dome_ipc::action::Action),
    SetFocus(WindowHandle),
    FocusTab {
        container: ContainerId,
        child: Child,
    },
    RunBinding {
        keymap: String,
        keystroke: Keystroke,
    },

    HandleActionWithCompletion {
        action: dome_ipc::action::Action,
        completion: oneshot::Sender<anyhow::Result<()>>,
    },
    SaveLayout {
        completion: oneshot::Sender<anyhow::Result<()>>,
    },
    ApplyLayout {
        completion: oneshot::Sender<anyhow::Result<()>>,
    },
    Reload,
    Stop,
}

impl<U: UnitKind> Operation<U> {
    pub(super) fn diagnostics(&self) -> (&'static str, Option<WindowHandle>) {
        match self {
            Operation::InsertWindow { window, .. } => ("InsertWindow", Some(*window)),
            Operation::WindowDestroyed(window) => ("WindowDestroyed", Some(*window)),
            Operation::WindowMinimized(window) => ("WindowMinimized", Some(*window)),
            Operation::WindowRestored(window) => ("WindowRestored", Some(*window)),
            Operation::WindowFocused { window, .. } => ("WindowFocused", Some(*window)),
            Operation::SetFullscreen { window, .. } => ("SetFullscreen", Some(*window)),
            Operation::UnsetFullscreen(window) => ("UnsetFullscreen", Some(*window)),
            Operation::SetWindowTitle { window, .. } => ("SetWindowTitle", Some(*window)),
            Operation::SetWindowCornerRadius { window, .. } => {
                ("SetWindowCornerRadius", Some(*window))
            }
            Operation::SetWindowConstraint { window, .. } => ("SetWindowConstraint", Some(*window)),
            Operation::ApplyMonitors { .. } => ("ApplyMonitors", None),
            Operation::WindowMoved { window, .. } => ("WindowMoved", Some(*window)),
            Operation::HandleAction(_) => ("HandleAction", None),
            Operation::SetFocus(window) => ("SetFocus", Some(*window)),
            Operation::FocusTab { .. } => ("FocusTab", None),
            Operation::RunBinding { .. } => ("RunBinding", None),
            Operation::HandleActionWithCompletion { .. } => ("HandleActionWithCompletion", None),
            Operation::SaveLayout { .. } => ("SaveLayout", None),
            Operation::ApplyLayout { .. } => ("ApplyLayout", None),
            Operation::Reload => ("Reload", None),
            Operation::Stop => ("Stop", None),
        }
    }
}

fn handle_operation<U: UnitKind>(core: &Rc<RefCell<DomeState<U>>>, operation: Operation<U>) {
    let (source, window_handle) = operation.diagnostics();
    let mut dome = core.borrow_mut();
    let window_id = window_handle.and_then(|handle| dome.window_id(handle));
    let _span = tracing::info_span!("core_operation", source, ?window_handle, ?window_id).entered();
    match operation {
        Operation::Stop => unreachable!("run consumes Stop before dispatch"),
        Operation::InsertWindow {
            window,
            metadata,
            rectangle,
            corner_radius,
            borderless,
        } => {
            tracing::trace!(window_handle = %window, ?rectangle, ?corner_radius, borderless, "Core admission observation");
            if dome.contains_window(window) {
                tracing::debug!(window_handle = %window, ?window_id, operation = "insert_window", reason = "already_managed", "Core admission ignored");
            }
            if !dome.contains_window(window)
                && dome.insert_window(window, metadata, rectangle, corner_radius)
                && borderless
            {
                dome.set_fullscreen(window);
            }
        }
        Operation::WindowDestroyed(window) => {
            dome.window_destroyed(window);
        }
        Operation::WindowMinimized(window) => {
            dome.window_minimized(window);
        }
        Operation::WindowRestored(window) => {
            dome.window_restored(window);
        }
        Operation::WindowFocused {
            window,
            was_minimized,
            trace,
            enqueued_at,
        } => {
            let _span = trace.span().entered();
            tracing::trace!(stage = "core_dispatch", window_handle = %window, was_minimized,
                    started_at = ?trace.started_at,
                    elapsed_ms = trace.started_at.elapsed().as_secs_f64() * 1000.0,
                    queue_wait_ms = enqueued_at.elapsed().as_secs_f64() * 1000.0, "Core focus observation");
            if was_minimized {
                dome.window_restored(window);
            }
            dome.window_focused(window, std::time::Instant::now());
        }
        Operation::SetFullscreen {
            window,
            was_minimized,
        } => {
            tracing::trace!(window_handle = %window, was_minimized, "Core fullscreen observation");
            if was_minimized {
                dome.window_restored(window);
            }
            dome.set_fullscreen(window);
        }
        Operation::UnsetFullscreen(window) => {
            dome.unset_fullscreen(window);
        }
        Operation::SetWindowTitle { window, title } => {
            dome.set_window_title(window, title);
        }
        Operation::SetWindowCornerRadius {
            window,
            corner_radius,
        } => {
            dome.set_window_corner_radius(window, corner_radius);
        }
        Operation::SetWindowConstraint { window, constraint } => {
            tracing::trace!(window_handle = %window, ?constraint, "Core constraint observation");
            dome.set_window_constraint(window, constraint);
        }
        Operation::ApplyMonitors { monitors, primary } => {
            tracing::trace!(?monitors, %primary, "Core monitor observations");
            dome.apply_monitors(monitors, primary);
            let evaluation = dome.evaluate_reserved_areas();
            let weak = Rc::downgrade(core);
            drop(dome);
            tokio::task::spawn_local(async move {
                let margins = evaluation.await;
                if let Some(core) = weak.upgrade() {
                    core.borrow_mut().apply_reserved_areas(margins);
                }
            });
        }
        Operation::WindowMoved {
            window,
            unminimized,
            borderless,
            constraints,
        } => {
            tracing::trace!(window_handle = %window, unminimized, ?borderless, ?constraints, "Core compound movement observation");
            if unminimized {
                dome.window_restored(window);
            }
            match borderless {
                Some(true) => dome.set_fullscreen(window),
                Some(false) => dome.unset_fullscreen(window),
                None => {}
            }
            if let Some(constraints) = constraints {
                dome.set_window_constraint(window, constraints);
            }
        }
        Operation::HandleAction(action) => {
            if let Err(error) = dome.handle_action(&action, std::time::Instant::now()) {
                tracing::warn!(?action, operation = "handle_action", %error, "Core action failed");
            }
        }
        Operation::SetFocus(window) => {
            dome.intent_set_focus(window, std::time::Instant::now());
        }
        Operation::FocusTab { container, child } => {
            dome.focus_tab(container, child, std::time::Instant::now());
        }
        Operation::RunBinding { keymap, keystroke } => {
            let binding = dome.run_binding(&keymap, &keystroke);
            drop(dome);
            tokio::task::spawn_local(async move {
                if let Err(error) = binding.await {
                    tracing::warn!(%error, "Binding failed");
                }
            });
        }
        Operation::Reload => {
            let reload = dome.reload();
            drop(dome);
            tokio::task::spawn_local(async move {
                if let Err(error) = reload.await {
                    tracing::warn!(%error, "Failed to reload configuration");
                }
            });
        }
        Operation::HandleActionWithCompletion { action, completion } => match action {
            crate::action::Action::Execute { command } => {
                let launching = dome.launch_completion(&command);
                drop(dome);
                tokio::task::spawn_local(async move {
                    let result = launching.await;
                    let _ = completion.send(result);
                });
            }
            action => {
                let result = dome.handle_action(&action, std::time::Instant::now());
                if let Err(ref error) = result {
                    tracing::warn!(%error, "IPC action failed");
                }
                let _ = completion.send(result);
            }
        },
        Operation::SaveLayout { completion } => {
            let saving = dome.save_layout();
            drop(dome);
            tokio::task::spawn_local(async move {
                let result = saving.await;
                if let Err(ref error) = result {
                    tracing::warn!(%error, "IPC save layout failed");
                }
                let _ = completion.send(result);
            });
        }
        Operation::ApplyLayout { completion } => {
            let applying = dome.apply_layout();
            drop(dome);
            tokio::task::spawn_local(async move {
                let result = applying.await;
                if let Err(ref error) = result {
                    tracing::warn!(%error, "IPC apply layout failed");
                }
                let _ = completion.send(result);
            });
        }
    }
}
