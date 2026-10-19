use std::cell::RefCell;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll};

use futures::future::LocalBoxFuture;
use futures::{Stream, TryFutureExt};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tracing::Instrument;
use tracing::instrument::Instrumented;

use crate::config::{Keystroke, LuaRuntime};
use crate::core::Hub;
use crate::geometry::ReservedArea;
use crate::{
    Child, ContainerId, CoreHandle, DomeUpdate, KeymapEffects, LimitObservation, MonitorHandle,
    PixelRect, PlatformOperations, PreferredLayouts, ReportedMonitor, UnitKind, WindowHandle,
    WindowMetadata,
};

#[cfg(test)]
mod tests;

/// Construct and run inside the Core owner's `LocalSet`, which runs the tasks
/// Core starts for work that waits on an external effect.
pub struct Dome<U: UnitKind> {
    state: Rc<RefCell<Hub<U>>>,
    receiver: mpsc::UnboundedReceiver<Instrumented<Operation<U>>>,
    subscribers: Vec<mpsc::UnboundedSender<DomeUpdate<U>>>,
    stopped: bool,
}

#[derive(Clone)]
pub(crate) struct PublicationRequester<U: UnitKind> {
    sender: mpsc::WeakUnboundedSender<Instrumented<Operation<U>>>,
}

impl<U: UnitKind> PublicationRequester<U> {
    pub(crate) fn request(&self) {
        let Some(sender) = self.sender.upgrade() else {
            return;
        };
        if sender.send(Operation::Publish.in_current_span()).is_err() {
            tracing::debug!("Core publication request delivery failed");
        }
    }

    fn new(sender: &mpsc::UnboundedSender<Instrumented<Operation<U>>>) -> Self {
        Self {
            sender: sender.downgrade(),
        }
    }
}

impl<U: UnitKind> Dome<U> {
    /// `primary` must identify a monitor in `monitors`.
    pub async fn new(
        config_path: String,
        layout_path: String,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
        operations: PlatformOperations,
        keymaps: Box<dyn KeymapEffects>,
    ) -> anyhow::Result<(Self, CoreHandle<U>)> {
        let source = (operations.read_file)(config_path.clone()).await;
        let (lua, config) = match LuaRuntime::load(config_path.clone(), source).await {
            Ok(loaded) => {
                tracing::info!(path = %config_path, "Config loaded");
                loaded
            }
            Err(error) => {
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                {
                    tracing::info!(path = %config_path, "Config file not found, using defaults");
                } else {
                    tracing::warn!(path = %config_path, error = %format!("{error:#}"), "Failed to load config, using defaults");
                }
                LuaRuntime::load(
                    config_path.clone(),
                    Ok(crate::config::defaults::BUNDLED_SOURCE.to_owned()),
                )
                .await?
            }
        };
        let layouts = PreferredLayouts::load_or_default(
            &layout_path,
            (operations.read_file)(layout_path.clone()).await,
        );
        let (sender, receiver) = mpsc::unbounded_channel();
        let publication_requester = PublicationRequester::new(&sender);
        publication_requester.request();
        let state = Hub::new(
            lua,
            config,
            monitors,
            primary,
            layouts,
            config_path,
            layout_path,
            operations,
            keymaps,
            publication_requester,
        )
        .await?;
        state.borrow().apply_platform_settings();
        Ok((
            Self {
                state,
                receiver,
                subscribers: Vec::new(),
                stopped: false,
            },
            CoreHandle::new(sender),
        ))
    }

    /// The stream yields in batches. A batch holds the updates queued when it
    /// starts, or the next update when none is queued. After each batch the
    /// stream returns Pending once and wakes the reader for another poll.
    pub fn subscribe(&mut self) -> impl Stream<Item = DomeUpdate<U>> + Unpin + 'static + use<U> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.subscribers.push(sender);
        Subscription {
            receiver,
            remaining: None,
        }
    }

    pub async fn run(mut self) {
        while let Some(first) = self.receiver.recv().await {
            if self.run_batch(first, Instant::now()).is_none() {
                return;
            }
        }
    }

    pub(crate) fn publish(&mut self) -> Option<DomeUpdate<U>> {
        let update = self.state.borrow_mut().take_update();
        let mut closed = None;
        for (subscriber, sender) in self.subscribers.iter().enumerate() {
            if sender.send(update.clone()).is_err() {
                closed = Some(subscriber);
                break;
            }
        }
        if let Some(subscriber) = closed {
            tracing::error!(
                subscriber,
                commands = update.commands.len(),
                "Required Core subscription closed, stopping Core"
            );
            self.shut_down();
            return None;
        }
        Some(update)
    }

    pub(crate) fn process(&mut self, now: Instant) -> Option<usize> {
        if self.stopped {
            return None;
        }
        let mut handled = 0;
        while let Some(operation) = self.next_operation() {
            if !self.dispatch(operation, now) {
                return None;
            }
            handled += 1;
        }
        Some(handled)
    }

    pub(crate) fn run_ready_batch(&mut self, now: Instant) -> Result<Option<DomeUpdate<U>>, ()> {
        if self.stopped {
            return Err(());
        }
        let first = match self.receiver.try_recv() {
            Ok(operation) => operation,
            Err(mpsc::error::TryRecvError::Empty) => return Ok(None),
            Err(mpsc::error::TryRecvError::Disconnected) => {
                self.shut_down();
                return Err(());
            }
        };
        self.run_batch(first, now).map(Some).ok_or(())
    }

    fn run_batch(
        &mut self,
        first: Instrumented<Operation<U>>,
        now: Instant,
    ) -> Option<DomeUpdate<U>> {
        let remaining = self.receiver.len();
        if !self.dispatch(first, now) {
            return None;
        }

        for _ in 0..remaining {
            let Some(operation) = self.next_operation() else {
                break;
            };
            if !self.dispatch(operation, now) {
                return None;
            }
        }

        self.publish()
    }

    fn dispatch(&mut self, operation: Instrumented<Operation<U>>, now: Instant) -> bool {
        if let Operation::Stop = operation.inner() {
            self.shut_down();
            return false;
        }
        let span = operation.span().clone();
        span.in_scope(|| handle_operation(&self.state, operation.into_inner(), now));
        true
    }

    fn next_operation(&mut self) -> Option<Instrumented<Operation<U>>> {
        match self.receiver.try_recv() {
            Ok(operation) => Some(operation),
            Err(mpsc::error::TryRecvError::Empty) => None,
            Err(mpsc::error::TryRecvError::Disconnected) => Some(Operation::Stop.in_current_span()),
        }
    }

    fn shut_down(&mut self) {
        tracing::info!("Core stopped");
        self.stopped = true;
        self.receiver.close();
        while self.receiver.try_recv().is_ok() {}
        self.subscribers.clear();
    }
}

pub(super) enum Operation<U: UnitKind> {
    InsertWindow {
        window: WindowHandle,
        metadata: Box<dyn WindowMetadata>,
        rectangle: PixelRect<U>,
        borderless: bool,
    },
    WindowDestroyed(WindowHandle),
    WindowMinimized(WindowHandle),
    WindowRestored(WindowHandle),
    WindowFocused {
        window: WindowHandle,
        was_minimized: bool,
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

    Reload,
    Publish,
    QueryPublishedState(oneshot::Sender<crate::PublishedState<U>>),
    Stop,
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

async fn reload<U: UnitKind>(
    hub: Weak<RefCell<Hub<U>>>,
    publication_requester: PublicationRequester<U>,
    config_path: String,
    reading: LocalBoxFuture<'static, anyhow::Result<String>>,
) -> anyhow::Result<()> {
    let source = reading.await?;
    let (mut runtime, config) = LuaRuntime::load(config_path.clone(), Ok(source)).await?;
    runtime
        .bind_actions(hub.clone(), publication_requester.clone())
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let names = running(&hub)?.borrow().monitor_names();
    let reserved_areas = runtime.evaluate_reserved_areas(names).await;
    let hub = running(&hub)?;
    let retired = hub
        .borrow_mut()
        .install_configuration(runtime, config, reserved_areas);
    if retired.is_none() {
        return Ok(());
    }
    drop(retired);
    hub.borrow().apply_platform_settings();
    publication_requester.request();
    tracing::info!(path = %config_path, "Config reloaded");
    Ok(())
}

fn running<U: UnitKind>(hub: &Weak<RefCell<Hub<U>>>) -> anyhow::Result<Rc<RefCell<Hub<U>>>> {
    hub.upgrade()
        .ok_or_else(|| anyhow::anyhow!("application stopped"))
}

async fn apply_reserved_areas<U: UnitKind>(
    hub: Weak<RefCell<Hub<U>>>,
    publication_requester: PublicationRequester<U>,
    evaluation: LocalBoxFuture<'static, Vec<(String, ReservedArea)>>,
) {
    let margins = evaluation.await;
    if let Some(hub) = hub.upgrade()
        && hub.borrow_mut().apply_reserved_areas(margins)
    {
        publication_requester.request();
    }
}

fn spawn(work: impl Future<Output = ()> + 'static) {
    tokio::task::spawn_local(work.in_current_span());
}

fn handle_operation<U: UnitKind>(hub: &Rc<RefCell<Hub<U>>>, operation: Operation<U>, now: Instant) {
    let mut state = hub.borrow_mut();
    match operation {
        Operation::Stop => unreachable!("Dome::dispatch consumes Stop"),
        Operation::Publish => {}
        Operation::QueryPublishedState(reply) => {
            let _ = reply.send(state.published_state());
        }
        Operation::InsertWindow {
            window,
            metadata,
            rectangle,
            borderless,
        } => {
            let _span = tracing::info_span!("insert_window", window_handle = %window).entered();
            if !state.contains_window(window)
                && state.insert_window(window, metadata, rectangle, now)
                && borderless
            {
                state.set_fullscreen(window, now);
            }
        }
        Operation::WindowDestroyed(window) => {
            let _span = window_span(tracing::info_span!("window_destroyed", window_handle = %window, window_id = tracing::field::Empty), &state, window).entered();
            state.window_destroyed(window, now);
        }
        Operation::WindowMinimized(window) => {
            let _span = window_span(tracing::info_span!("window_minimized", window_handle = %window, window_id = tracing::field::Empty), &state, window).entered();
            state.window_minimized(window, now);
        }
        Operation::WindowRestored(window) => {
            let _span = window_span(tracing::info_span!("window_restored", window_handle = %window, window_id = tracing::field::Empty), &state, window).entered();
            state.window_restored(window, now);
        }
        Operation::WindowFocused {
            window,
            was_minimized,
        } => {
            let _span = window_span(tracing::info_span!("window_focused", window_handle = %window, window_id = tracing::field::Empty, was_minimized), &state, window).entered();
            state.window_focused(window, was_minimized, now);
        }
        Operation::SetFullscreen {
            window,
            was_minimized,
        } => {
            let _span = window_span(tracing::info_span!("set_fullscreen", window_handle = %window, window_id = tracing::field::Empty, was_minimized), &state, window).entered();
            if was_minimized {
                state.window_restored(window, now);
            }
            state.set_fullscreen(window, now);
        }
        Operation::UnsetFullscreen(window) => {
            let _span = window_span(tracing::info_span!("unset_fullscreen", window_handle = %window, window_id = tracing::field::Empty), &state, window).entered();
            state.unset_fullscreen(window, now);
        }
        Operation::SetWindowTitle { window, title } => {
            state.set_window_title(window, title);
        }
        Operation::SetWindowConstraint { window, constraint } => {
            let _span = window_span(tracing::info_span!("set_window_constraint", window_handle = %window, window_id = tracing::field::Empty), &state, window).entered();
            state.set_window_constraint(window, constraint);
        }
        Operation::ApplyMonitors { monitors, primary } => {
            let _span =
                tracing::info_span!("apply_monitors", primary_monitor_handle = %primary).entered();
            state.apply_monitors(monitors, primary, now);
            spawn(apply_reserved_areas(
                Rc::downgrade(hub),
                state.publication_requester(),
                state.evaluate_reserved_areas(),
            ));
        }
        Operation::WindowMoved {
            window,
            unminimized,
            borderless,
            constraints,
        } => {
            let _span = window_span(tracing::info_span!("window_moved", window_handle = %window, window_id = tracing::field::Empty), &state, window).entered();
            if unminimized {
                state.window_restored(window, now);
            }
            match borderless {
                Some(true) => state.set_fullscreen(window, now),
                Some(false) => state.unset_fullscreen(window, now),
                None => {}
            }
            if let Some(constraints) = constraints {
                state.set_window_constraint(window, constraints);
            }
        }
        Operation::HandleAction(crate::action::Action::SaveLayout) => {
            let path = state.layout_path();
            spawn(
                state
                    .save_layout()
                    .map_ok(move |()| tracing::info!(%path, "Layout saved"))
                    .unwrap_or_else(|error| tracing::warn!(%error, "IPC save layout failed")),
            );
        }
        Operation::HandleAction(crate::action::Action::ApplyLayout) => {
            spawn(
                state
                    .begin_apply_layout(Rc::downgrade(hub))
                    .unwrap_or_else(|error| tracing::warn!(%error, "IPC apply layout failed")),
            );
        }
        Operation::HandleAction(action) => {
            let _span = tracing::info_span!("handle_action").entered();
            if let Err(error) = state.handle_action(&action, now) {
                tracing::warn!(?action, %error, "Core action failed");
            }
        }
        Operation::SetFocus(window) => {
            let _span = window_span(tracing::info_span!("set_focus", window_handle = %window, window_id = tracing::field::Empty), &state, window).entered();
            state.intent_set_focus(window, now);
        }
        Operation::FocusTab { container, child } => {
            let _span = tracing::info_span!("focus_tab", %container, %child).entered();
            state.focus_tab(container, child, now);
        }
        Operation::RunBinding { keymap, keystroke } => {
            let span = tracing::info_span!("run_binding", %keymap, %keystroke);
            let binding = span.in_scope(|| state.run_binding(&keymap, &keystroke));
            spawn(
                binding
                    .unwrap_or_else(|error| tracing::warn!(%error, "Binding failed"))
                    .instrument(span),
            );
        }
        Operation::Reload => {
            let config_path = state.config_path();
            let reading = state.read_file(config_path.clone());
            let publication_requester = state.publication_requester();
            spawn(
                reload(
                    Rc::downgrade(hub),
                    publication_requester,
                    config_path,
                    reading,
                )
                .unwrap_or_else(|error| tracing::warn!(%error, "Failed to reload configuration")),
            );
        }
    }
}

fn window_span<U: UnitKind>(
    span: tracing::Span,
    hub: &Hub<U>,
    window: WindowHandle,
) -> tracing::Span {
    if let Some(window_id) = hub.window_id(window) {
        span.record("window_id", tracing::field::display(window_id));
    }
    span
}
