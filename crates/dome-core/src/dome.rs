use std::cell::RefCell;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use futures::future::LocalBoxFuture;
use futures::stream::FuturesUnordered;
use futures::task::{ArcWake, AtomicWaker};
use futures::{Stream, StreamExt};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::config::{ActionTarget, Keystroke, LuaRuntime};
use crate::core::Hub;
use crate::core_handle::FocusTrace;
use crate::{
    Child, ContainerId, CoreHandle, DomeUpdate, InitialWindowObservation, KeymapEffects,
    LimitObservation, MonitorHandle, PixelRect, PlatformOperations, PreferredLayouts,
    ReportedMonitor, UnitKind, WindowAttributes, WindowHandle, WindowSnapshot,
};

#[cfg(test)]
mod tests;

const PUBLICATION_PERIOD: std::time::Duration =
    std::time::Duration::from_nanos(1_000_000_000 / 120);

/// Initialized Core owner. Construct and run on the Core local executor.
///
/// Whoever drives Core supplies the processing time: [`Dome::run`] reads the
/// real clock, and tests pass any instant they choose. Hub never reads the
/// clock. Lua actions and Core's own tasks apply their changes during a poll,
/// which carries no time, so they read the clock and pass the time to Hub.
pub struct Dome<U: UnitKind> {
    state: Rc<RefCell<Hub<U>>>,
    receiver: mpsc::UnboundedReceiver<Operation<U>>,
    /// An operation that [`Dome::run`] received while waiting for work.
    received: Option<Operation<U>>,
    subscribers: Vec<mpsc::UnboundedSender<DomeUpdate<U>>>,
    /// Bindings, window hook runs, reloads, layout saves and applications,
    /// launches and reserved-area evaluations that are waiting on an external
    /// effect.
    tasks: FuturesUnordered<LocalBoxFuture<'static, ()>>,
    task_wake: Arc<TaskWake>,
    stopped: bool,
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
                    Ok(crate::config::defaults::BUNDLED_SOURCE.to_owned()),
                )
                .await?
            }
        };
        let layouts = PreferredLayouts::load_or_default(
            &layout_path,
            (operations.read_file)(layout_path.clone()).await,
        );
        lua.set_platform_operations(operations);
        let state = Hub::new(lua, config, monitors, primary, layouts, keymaps).await?;
        state.borrow().apply_platform_settings();
        let (sender, receiver) = mpsc::unbounded_channel();
        Ok((
            Self {
                state,
                receiver,
                received: None,
                subscribers: Vec::new(),
                tasks: FuturesUnordered::new(),
                task_wake: Arc::default(),
                stopped: false,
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

    /// Production driver and the only caller that reads the real clock.
    ///
    /// Input and woken tasks are processed as they arrive, and each 120 Hz tick
    /// publishes. A late tick only delays a publication, because no decision
    /// counts ticks.
    pub async fn run(mut self) {
        let mut clock = tokio::time::interval(PUBLICATION_PERIOD);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = clock.tick() => {
                    if self.step(Instant::now()).is_none() {
                        return;
                    }
                }
                () = work_ready(&mut self.receiver, &mut self.received, &self.task_wake) => {
                    if !self.process(Instant::now()) {
                        return;
                    }
                }
            }
        }
    }

    /// Process anything still queued at `now`, then build this tick's
    /// publication and send it to every subscription. Returns `None` once Core
    /// has stopped, through a queued stop or because a subscription closed.
    pub(crate) fn step(&mut self, now: Instant) -> Option<DomeUpdate<U>> {
        if !self.process(now) {
            return None;
        }
        let update = self.state.borrow_mut().take_update();
        let mut closed = None;
        for (subscriber, sender) in self.subscribers.iter().enumerate() {
            if sender.send(update.clone()).is_err() {
                closed = Some(subscriber);
                break;
            }
            for command in &update.commands {
                let (operation, window_handle) = command_details(command);
                tracing::debug!(operation, %window_handle, subscriber, result = "submitted", "Core command submitted to subscription");
            }
        }
        if let Some(subscriber) = closed {
            for command in &update.commands {
                let (operation, window_handle) = command_details(command);
                tracing::error!(operation, %window_handle, subscriber, reason = "channel_closed", result = "not_submitted", "Core command publication failed");
            }
            tracing::error!(
                operation = "publish",
                subscriber,
                "Required Core subscription closed, stopping Core"
            );
            self.shut_down();
            return None;
        }
        Some(update)
    }

    /// Handle every queued operation with `now` as Core's processing time,
    /// then poll Core's own tasks until none of them has been woken.
    /// Operations that arrive while the tasks run are handled in the same
    /// call. Returns false once Core has stopped.
    fn process(&mut self, now: Instant) -> bool {
        if self.stopped {
            return false;
        }
        loop {
            while let Some(operation) = self.next_operation() {
                if let Operation::Stop = operation {
                    self.shut_down();
                    return false;
                }
                if let Some(task) = handle_operation(&self.state, operation, now) {
                    self.tasks.push(task);
                }
                self.take_pending_hooks();
            }
            self.task_wake.woken.store(false, Ordering::Release);
            let waker = futures::task::waker_ref(&self.task_wake);
            let mut context = Context::from_waker(&waker);
            while let Poll::Ready(Some(())) = self.tasks.poll_next_unpin(&mut context) {}
            if !self.task_wake.woken.load(Ordering::Acquire) && self.receiver.is_empty() {
                return true;
            }
        }
    }

    fn next_operation(&mut self) -> Option<Operation<U>> {
        if let Some(operation) = self.received.take() {
            return Some(operation);
        }
        match self.receiver.try_recv() {
            Ok(operation) => Some(operation),
            Err(mpsc::error::TryRecvError::Empty) => None,
            Err(mpsc::error::TryRecvError::Disconnected) => Some(Operation::Stop),
        }
    }

    /// Adds the window hook runs built by the last operation to Core's ordinary
    /// task set. Only window observations build hook runs.
    fn take_pending_hooks(&mut self) {
        let pending = self.state.borrow_mut().take_pending_hooks();
        self.tasks
            .extend(pending.into_iter().map(|hook| hook.into_future()));
    }

    /// Drop later operations, Core's ordinary tasks and every subscription, so
    /// pending completions report that the application stopped.
    fn shut_down(&mut self) {
        self.stopped = true;
        self.receiver.close();
        self.received = None;
        while self.receiver.try_recv().is_ok() {}
        self.tasks.clear();
        self.subscribers.clear();
    }
}

pub(super) enum Operation<U: UnitKind> {
    TrackWindow {
        window: WindowHandle,
        initial: InitialWindowObservation<U>,
    },
    CompleteWindowAttributes {
        window: WindowHandle,
        attributes: WindowAttributes,
    },
    InsertWindow {
        window: WindowHandle,
        snapshot: WindowSnapshot<U>,
        rectangle: PixelRect<U>,
    },
    WindowDestroyed(WindowHandle),
    WindowMinimized(WindowHandle),
    WindowRestored(WindowHandle),
    WindowFocused {
        window: WindowHandle,
        was_minimized: bool,
        trace: FocusTrace,
        enqueued_at: tokio::time::Instant,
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
    SetWindowConstraint {
        window: WindowHandle,
        constraint: LimitObservation<U>,
    },
    SetWindowRole {
        window: WindowHandle,
        role: crate::AttributeValue<String>,
        subrole: crate::AttributeValue<String>,
    },
    SetWindowFullscreenObservation {
        window: WindowHandle,
        value: bool,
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
            Operation::TrackWindow { window, .. } => ("TrackWindow", Some(*window)),
            Operation::CompleteWindowAttributes { window, .. } => {
                ("CompleteWindowAttributes", Some(*window))
            }
            Operation::InsertWindow { window, .. } => ("InsertWindow", Some(*window)),
            Operation::WindowDestroyed(window) => ("WindowDestroyed", Some(*window)),
            Operation::WindowMinimized(window) => ("WindowMinimized", Some(*window)),
            Operation::WindowRestored(window) => ("WindowRestored", Some(*window)),
            Operation::WindowFocused { window, .. } => ("WindowFocused", Some(*window)),
            Operation::SetFullscreen { window, .. } => ("SetFullscreen", Some(*window)),
            Operation::UnsetFullscreen(window) => ("UnsetFullscreen", Some(*window)),
            Operation::SetWindowTitle { window, .. } => ("SetWindowTitle", Some(*window)),
            Operation::SetWindowConstraint { window, .. } => ("SetWindowConstraint", Some(*window)),
            Operation::SetWindowRole { window, .. } => ("SetWindowRole", Some(*window)),
            Operation::SetWindowFullscreenObservation { window, .. } => {
                ("SetWindowFullscreenObservation", Some(*window))
            }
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

fn command_details(command: &crate::CompositorCommand) -> (&'static str, WindowHandle) {
    match command {
        crate::CompositorCommand::Close(window) => ("close", *window),
        crate::CompositorCommand::Minimize(window) => ("minimize", *window),
        crate::CompositorCommand::Restore(window) => ("restore", *window),
    }
}

/// Waker for Core's own tasks. It records that a task was woken, so
/// [`Dome::process`] knows when its work has stopped, and wakes [`Dome::run`]
/// when it is waiting.
#[derive(Default)]
struct TaskWake {
    woken: AtomicBool,
    run: AtomicWaker,
}

impl ArcWake for TaskWake {
    fn wake_by_ref(wake: &Arc<Self>) {
        wake.woken.store(true, Ordering::Release);
        wake.run.wake();
    }
}

/// Resolves when an operation arrives or one of Core's own tasks was woken.
fn work_ready<'a, U: UnitKind>(
    receiver: &'a mut mpsc::UnboundedReceiver<Operation<U>>,
    received: &'a mut Option<Operation<U>>,
    task_wake: &'a TaskWake,
) -> impl std::future::Future<Output = ()> + 'a {
    std::future::poll_fn(move |context| {
        task_wake.run.register(context.waker());
        if received.is_some() || task_wake.woken.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        receiver.poll_recv(context).map(|operation| {
            *received = Some(operation.unwrap_or(Operation::Stop));
        })
    })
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

/// Loads and evaluates the new configuration, then installs it.
async fn reload<U: UnitKind>(
    owner: Weak<RefCell<Hub<U>>>,
    config_path: String,
    layout_path: String,
    reading: LocalBoxFuture<'static, anyhow::Result<String>>,
) -> anyhow::Result<()> {
    let source = reading.await?;
    let (mut runtime, config) =
        LuaRuntime::load(config_path.clone(), layout_path, Ok(source)).await?;
    let target: Rc<dyn ActionTarget> = Rc::new(owner.clone());
    runtime
        .bind_actions(target)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let names = running(&owner)?.borrow().monitor_names();
    let reserved_areas = runtime.evaluate_reserved_areas(names).await;
    let owner = running(&owner)?;
    let retired = owner
        .borrow_mut()
        .install_configuration(runtime, config, reserved_areas);
    if retired.is_none() {
        return Ok(());
    }
    drop(retired);
    owner.borrow().apply_platform_settings();
    tracing::info!(operation = "reload_config", path = %config_path, "Config reloaded");
    Ok(())
}

/// Parses the layout file, then applies it at the time the read finishes.
async fn apply_layout<U: UnitKind>(
    owner: Weak<RefCell<Hub<U>>>,
    path: String,
    reading: LocalBoxFuture<'static, anyhow::Result<String>>,
) -> anyhow::Result<()> {
    let source = reading.await?;
    let layouts = PreferredLayouts::from_lua(&path, &source)?;
    running(&owner)?
        .borrow_mut()
        .apply_preferred_layouts(layouts, Instant::now());
    Ok(())
}

fn running<U: UnitKind>(owner: &Weak<RefCell<Hub<U>>>) -> anyhow::Result<Rc<RefCell<Hub<U>>>> {
    owner
        .upgrade()
        .ok_or_else(|| anyhow::anyhow!("application stopped"))
}

/// Handles one operation at `now`. Work that waits on an external effect, such
/// as a binding, a reload or a file save, comes back as a task for [`Dome`] to
/// poll.
fn handle_operation<U: UnitKind>(
    core: &Rc<RefCell<Hub<U>>>,
    operation: Operation<U>,
    now: Instant,
) -> Option<LocalBoxFuture<'static, ()>> {
    let (source, window_handle) = operation.diagnostics();
    let mut dome = core.borrow_mut();
    let window_id = window_handle.and_then(|handle| dome.window_id(handle));
    let _span = tracing::info_span!("core_operation", source, ?window_handle, ?window_id).entered();
    match operation {
        Operation::Stop => unreachable!("process consumes Stop before dispatch"),
        Operation::TrackWindow { window, initial } => {
            dome.track_window(window, initial);
        }
        Operation::CompleteWindowAttributes { window, attributes } => {
            dome.complete_window_attributes(window, attributes, now);
        }
        Operation::InsertWindow {
            window,
            snapshot,
            rectangle,
        } => {
            tracing::trace!(window_handle = %window, ?rectangle, is_fullscreen = snapshot.is_fullscreen, "Core admission observation");
            if dome.contains_window(window) {
                tracing::debug!(window_handle = %window, ?window_id, operation = "insert_window", reason = "already_managed", "Core admission ignored");
            } else {
                dome.insert_window(window, snapshot, rectangle, now);
            }
        }
        Operation::WindowDestroyed(window) => {
            dome.retire_window(window, now);
        }
        Operation::WindowMinimized(window) => {
            dome.window_minimized(window, now);
        }
        Operation::WindowRestored(window) => {
            dome.window_restored(window, now);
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
            dome.window_focused(window, was_minimized, now);
        }
        Operation::SetFullscreen {
            window,
            was_minimized,
        } => {
            tracing::trace!(window_handle = %window, was_minimized, "Core fullscreen observation");
            if was_minimized {
                dome.window_restored(window, now);
            }
            dome.set_fullscreen(window, now);
        }
        Operation::UnsetFullscreen(window) => {
            dome.unset_fullscreen(window, now);
        }
        Operation::SetWindowTitle { window, title } => {
            dome.set_window_title(window, title, now);
        }
        Operation::SetWindowConstraint { window, constraint } => {
            tracing::trace!(window_handle = %window, ?constraint, "Core constraint observation");
            dome.set_window_constraint(window, constraint, now);
        }
        Operation::SetWindowRole {
            window,
            role,
            subrole,
        } => {
            tracing::trace!(window_handle = %window, ?role, ?subrole, "Core role observation");
            dome.set_window_role(window, role, subrole, now);
        }
        Operation::SetWindowFullscreenObservation { window, value } => {
            tracing::trace!(window_handle = %window, is_fullscreen = value, "Core fullscreen observation");
            dome.set_window_fullscreen_observation(window, value);
        }
        Operation::ApplyMonitors { monitors, primary } => {
            tracing::trace!(?monitors, %primary, "Core monitor observations");
            dome.apply_monitors(monitors, primary, now);
            let evaluation = dome.evaluate_reserved_areas();
            let weak = Rc::downgrade(core);
            drop(dome);
            return Some(Box::pin(async move {
                let margins = evaluation.await;
                if let Some(core) = weak.upgrade() {
                    core.borrow_mut().apply_reserved_areas(margins);
                }
            }));
        }
        Operation::WindowMoved {
            window,
            unminimized,
            borderless,
            constraints,
        } => {
            tracing::trace!(window_handle = %window, unminimized, ?borderless, ?constraints, "Core compound movement observation");
            if unminimized {
                dome.window_restored(window, now);
            }
            match borderless {
                Some(true) => dome.set_fullscreen(window, now),
                Some(false) => dome.unset_fullscreen(window, now),
                None => {}
            }
            if let Some(constraints) = constraints {
                dome.set_window_constraint(window, constraints, now);
            }
        }
        Operation::HandleAction(action) => {
            if let Err(error) = dome.handle_action(&action, now) {
                tracing::warn!(?action, operation = "handle_action", %error, "Core action failed");
            }
        }
        Operation::SetFocus(window) => {
            dome.intent_set_focus(window, now);
        }
        Operation::FocusTab { container, child } => {
            dome.focus_tab(container, child, now);
        }
        Operation::RunBinding { keymap, keystroke } => {
            let binding = dome.run_binding(&keymap, &keystroke);
            drop(dome);
            return Some(Box::pin(async move {
                if let Err(error) = binding.await {
                    tracing::warn!(%error, "Binding failed");
                }
            }));
        }
        Operation::Reload => {
            let config_path = dome.config_path();
            let layout_path = dome.layout_path();
            let reading = dome.read_file(config_path.clone());
            let owner = Rc::downgrade(core);
            drop(dome);
            return Some(Box::pin(async move {
                if let Err(error) = reload(owner, config_path, layout_path, reading).await {
                    tracing::warn!(%error, "Failed to reload configuration");
                }
            }));
        }
        Operation::HandleActionWithCompletion { action, completion } => match action {
            crate::action::Action::Execute { command } => {
                let launching = dome.launch_completion(&command);
                drop(dome);
                return Some(Box::pin(async move {
                    let result = launching.await;
                    let _ = completion.send(result);
                }));
            }
            action => {
                let result = dome.handle_action(&action, now);
                if let Err(ref error) = result {
                    tracing::warn!(%error, "IPC action failed");
                }
                let _ = completion.send(result);
            }
        },
        Operation::SaveLayout { completion } => {
            let saving = dome.save_layout();
            drop(dome);
            return Some(Box::pin(async move {
                let result = saving.await;
                if let Err(ref error) = result {
                    tracing::warn!(%error, "IPC save layout failed");
                }
                let _ = completion.send(result);
            }));
        }
        Operation::ApplyLayout { completion } => {
            let path = dome.layout_path();
            let reading = dome.read_file(path.clone());
            let owner = Rc::downgrade(core);
            drop(dome);
            return Some(Box::pin(async move {
                let result = apply_layout(owner, path, reading).await;
                if let Err(ref error) = result {
                    tracing::warn!(%error, "IPC apply layout failed");
                }
                let _ = completion.send(result);
            }));
        }
    }
    None
}
