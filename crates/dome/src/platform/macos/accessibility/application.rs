use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak, mpsc};

use anyhow::{Context, Result};
use dome_core::{FractionalCoordinate, Logical, PixelRect};
use futures::channel::oneshot;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use objc2_core_graphics::CGWindowID;
use tracing::Instrument;
use tracing::instrument::Instrumented;

use super::elements::{AXApp, AXWindow};
use super::observer::{CallbackContext, RegisteredObserver};
use super::waker::{LoopWaker, create_wake_source};
use crate::platform::macos::EventSender;
use crate::platform::macos::appkit::ApplicationObservation;
use crate::platform::macos::window_server::{
    NativeAppObservation, NativeEvent, NativeFocusedWindow, send_native_event,
};

#[derive(Clone)]
pub(in crate::platform::macos) struct AccessibilityApplication {
    entry: Weak<Mutex<ApplicationEntry>>,
}

impl AccessibilityApplication {
    pub(in crate::platform::macos) fn close(&self, id: CGWindowID) -> Result<()> {
        self.submit(ApplicationRequest::Close(id))
    }

    pub(in crate::platform::macos) fn focus_window(&self, id: CGWindowID) -> Result<()> {
        self.submit(ApplicationRequest::Focus(id))
    }

    pub(in crate::platform::macos) fn refresh_observer(&self) -> Result<()> {
        self.submit(ApplicationRequest::RefreshObserver)
    }

    pub(in crate::platform::macos) fn minimize(&self, id: CGWindowID) -> Result<()> {
        self.submit(ApplicationRequest::Minimize(id))
    }

    pub(in crate::platform::macos) fn unminimize(&self, id: CGWindowID) -> Result<()> {
        self.submit(ApplicationRequest::Unminimize(id))
    }

    pub(in crate::platform::macos) fn forget_window(&self, id: CGWindowID) -> Result<()> {
        self.submit(ApplicationRequest::ForgetWindow(id))
    }

    pub(in crate::platform::macos) fn set_frame(
        &self,
        id: CGWindowID,
        rect: PixelRect<Logical>,
    ) -> Result<()> {
        self.submit(ApplicationRequest::SetFrame(id, rect))
    }

    pub(in crate::platform::macos) fn hide_at(
        &self,
        id: CGWindowID,
        x: FractionalCoordinate<Logical>,
        y: FractionalCoordinate<Logical>,
    ) -> Result<()> {
        self.submit(ApplicationRequest::HideAt(id, x, y))
    }

    pub(in crate::platform::macos) fn read_focus(
        &self,
    ) -> impl Future<Output = Result<Option<NativeFocusedWindow>>> + 'static + use<> {
        let (sender, receiver) = oneshot::channel();
        tracing::trace!("Focus read submitted");
        let submission = self.submit(ApplicationRequest::ReadFocus(sender));
        async move {
            submission?;
            read_reply(receiver).await
        }
    }

    pub(in crate::platform::macos) fn read_title(
        &self,
        id: CGWindowID,
    ) -> impl Future<Output = Result<Option<String>>> + 'static + use<> {
        let (sender, receiver) = oneshot::channel();
        let submission = self.submit(ApplicationRequest::ReadTitle(id, sender));
        async move {
            submission?;
            read_reply(receiver).await
        }
    }

    pub(in crate::platform::macos) fn read_windows(
        &self,
        ids: Vec<CGWindowID>,
    ) -> impl Future<Output = Result<Option<NativeAppObservation>>> + 'static + use<> {
        let (sender, receiver) = oneshot::channel();
        let submission = self.submit(ApplicationRequest::ReadWindows(WindowRead {
            requested_ids: ids,
            reply: sender,
        }));
        async move {
            submission?;
            read_reply(receiver).await
        }
    }

    pub(in crate::platform::macos) fn restore_frame(
        &self,
        id: CGWindowID,
        rect: PixelRect<Logical>,
    ) -> Result<()> {
        let entry = self
            .entry
            .upgrade()
            .context("Accessibility application removed")?;
        entry
            .lock()
            .expect("Accessibility application lock")
            .send(ApplicationRequest::SetFrame(id, rect))
    }

    fn submit(&self, request: ApplicationRequest) -> Result<()> {
        let entry = self
            .entry
            .upgrade()
            .context("Accessibility application removed")?;
        let mut application = entry.lock().expect("Accessibility application lock");
        let result = application.send(request);
        if matches!(application.state, ApplicationState::Failed)
            && let Err(error) = application.start(Arc::downgrade(&entry))
        {
            tracing::warn!(process_id = application.observation.pid, %error, "Accessibility worker thread spawn failed");
        }
        result
    }
}

pub(super) struct NativeAccessibility {
    requests: RequestQueue,
    pub(super) application: Arc<AXApp>,
    pub(super) windows: HashMap<CGWindowID, AXWindow>,
    observer: Option<RegisteredObserver>,
}

#[derive(Default)]
pub(in crate::platform::macos) struct AccessibilityApplicationPool {
    applications: HashMap<i32, Arc<Mutex<ApplicationEntry>>>,
}

impl AccessibilityApplicationPool {
    pub(in crate::platform::macos) fn register(
        &mut self,
        observation: ApplicationObservation,
        events: EventSender<NativeEvent>,
        suspended: Arc<AtomicBool>,
    ) -> Result<()> {
        let pid = observation.pid;
        if self.applications.contains_key(&pid) {
            return Ok(());
        }
        let entry = Arc::new(Mutex::new(ApplicationEntry {
            observation,
            events,
            suspended,
            state: ApplicationState::Failed,
        }));
        entry
            .lock()
            .expect("Accessibility application lock")
            .start(Arc::downgrade(&entry))?;
        self.applications.insert(pid, entry);
        Ok(())
    }

    pub(in crate::platform::macos) fn application(
        &self,
        pid: i32,
    ) -> Option<AccessibilityApplication> {
        self.applications
            .get(&pid)
            .map(|entry| AccessibilityApplication {
                entry: Arc::downgrade(entry),
            })
    }

    pub(in crate::platform::macos) fn applications(
        &self,
    ) -> impl Iterator<Item = (i32, AccessibilityApplication)> + '_ {
        self.applications.iter().map(|(&pid, entry)| {
            (
                pid,
                AccessibilityApplication {
                    entry: Arc::downgrade(entry),
                },
            )
        })
    }

    pub(in crate::platform::macos) fn remove(&mut self, pid: i32) {
        if let Some(entry) = self.applications.remove(&pid) {
            drop(
                entry
                    .lock()
                    .expect("Accessibility application lock")
                    .close(),
            );
        }
    }

    pub(in crate::platform::macos) fn close(&mut self) -> Vec<std::thread::JoinHandle<()>> {
        self.applications
            .drain()
            .filter_map(|(_, entry)| {
                entry
                    .lock()
                    .expect("Accessibility application lock")
                    .close()
            })
            .collect()
    }
}

impl Drop for AccessibilityApplicationPool {
    fn drop(&mut self) {
        drop(self.close());
    }
}

impl NativeAccessibility {
    fn ensure_window(&mut self, id: CGWindowID) -> Result<()> {
        if !self.windows.contains_key(&id) {
            for window in self.application.clone().windows()? {
                self.windows.entry(window.cg_id()).or_insert(window);
            }
        }
        anyhow::ensure!(
            self.windows.contains_key(&id),
            "Unknown Accessibility window {id}"
        );
        Ok(())
    }

    fn refresh_observer(&mut self, callbacks: &CallbackContext) {
        self.observer.take();
        self.observer = RegisteredObserver::new(self.application.clone(), callbacks);
    }

    fn execute(&mut self, request: ApplicationRequest, callbacks: &CallbackContext) {
        let process_id = self.application.pid();
        let handle = |id: CGWindowID| dome_core::WindowHandle::new(id as isize);
        match request {
            ApplicationRequest::RefreshObserver => self.refresh_observer(callbacks),
            ApplicationRequest::ForgetWindow(id) => {
                self.windows.remove(&id);
            }
            ApplicationRequest::ReadWindows(read) => {
                let _span = tracing::debug_span!("window_read", process_id).entered();
                let mut reads = vec![read];
                reads.extend(self.requests.take_following_window_reads());
                tracing::trace!(
                    request_count = reads.len(),
                    "Accessibility window read started"
                );
                let result = self.read_windows(requested_by_any(&reads));
                match &result {
                    Ok(Some(observation)) => tracing::trace!(
                        listed_count = observation.listed.len(),
                        unreadable_count = observation
                            .listed
                            .iter()
                            .filter(|window| window.rect.is_none())
                            .count(),
                        invalid_count = observation.invalid.len(),
                        "Accessibility window read finished"
                    ),
                    Ok(None) => {}
                    Err(error) if is_expected_absence(error) => {
                        tracing::debug!(%error, "Accessibility window read unavailable")
                    }
                    Err(error) => tracing::warn!(
                        error = %format_args!("{error:#}"),
                        "Accessibility window read failed"
                    ),
                }
                answer_window_reads(reads, result);
            }
            ApplicationRequest::ReadFocus(reply) => {
                tracing::trace!("Accessibility focus read started");
                let result = self.read_focus();
                match &result {
                    Ok(Some(focused)) => tracing::trace!(
                        window_handle = %handle(focused.cg_id),
                        "Accessibility focus read finished"
                    ),
                    Ok(None) => tracing::trace!("Accessibility focus read finished"),
                    Err(error) if is_expected_absence(error) => {
                        tracing::debug!(%error, "Accessibility focus read unavailable")
                    }
                    Err(error) => tracing::warn!(
                        error = %format_args!("{error:#}"),
                        "Accessibility focus read failed"
                    ),
                }
                let _ = reply.send(result);
            }
            ApplicationRequest::ReadTitle(id, reply) => {
                let _span =
                    tracing::debug_span!("title_read", window_handle = %handle(id), process_id)
                        .entered();
                let result = self.window(id).map(AXWindow::read_title);
                match &result {
                    Ok(_) => {}
                    Err(error) if is_expected_absence(error) => {
                        tracing::debug!(%error, "Accessibility title read unavailable")
                    }
                    Err(error) => tracing::warn!(
                        error = %format_args!("{error:#}"),
                        "Accessibility title read failed"
                    ),
                }
                let _ = reply.send(result);
            }
            ApplicationRequest::SetFrame(id, rect) => {
                let _span =
                    tracing::debug_span!("set_frame", window_handle = %handle(id), process_id)
                        .entered();
                tracing::trace!(target_rectangle = %rect, "Accessibility frame write started");
                let result = self
                    .windows
                    .get_mut(&id)
                    .ok_or_else(|| anyhow::anyhow!("Unknown Accessibility window {id}"))
                    .and_then(|window| {
                        window.placement_rectangle = Some(rect);
                        window.set_frame(rect)
                    });
                report_placement_write(&result);
            }
            ApplicationRequest::HideAt(id, x, y) => {
                let _span =
                    tracing::debug_span!("hide_at", window_handle = %handle(id), process_id)
                        .entered();
                tracing::trace!("Accessibility offscreen hide started");
                let result = self.window(id).and_then(|window| window.hide_at(x, y));
                report_placement_write(&result);
            }
            ApplicationRequest::Minimize(id) => {
                let _span =
                    tracing::debug_span!("minimize", window_handle = %handle(id), process_id)
                        .entered();
                tracing::trace!("Accessibility minimize started");
                let result = self.window(id).and_then(AXWindow::minimize);
                report_placement_write(&result);
            }
            ApplicationRequest::Unminimize(id) => {
                let _span =
                    tracing::debug_span!("unminimize", window_handle = %handle(id), process_id)
                        .entered();
                tracing::trace!("Accessibility unminimize started");
                let result = self.window(id).and_then(AXWindow::unminimize);
                report_placement_write(&result);
            }
            ApplicationRequest::Close(id) => {
                let _span = tracing::debug_span!("close", window_handle = %handle(id), process_id)
                    .entered();
                tracing::trace!("Accessibility close started");
                match self.window(id).and_then(AXWindow::close) {
                    Ok(()) => tracing::debug!("Close finished"),
                    Err(error) => tracing::warn!(
                        error = %format_args!("{error:#}"),
                        "Close failed"
                    ),
                }
            }
            ApplicationRequest::Focus(id) => {
                tracing::trace!(window_handle = %handle(id), "Activation started");
                let result = self
                    .windows
                    .get(&id)
                    .ok_or_else(|| anyhow::anyhow!("Unknown Accessibility window {id}"))
                    .and_then(AXWindow::focus);
                tracing::trace!(window_handle = %handle(id), "Activation setter returned");
                match result {
                    Ok(()) => tracing::debug!(window_handle = %handle(id), "Activation finished"),
                    Err(error) => tracing::warn!(
                        window_handle = %handle(id),
                        error = %format_args!("{error:#}"),
                        "Activation failed"
                    ),
                }
            }
        }
    }

    fn window(&mut self, id: CGWindowID) -> Result<&AXWindow> {
        self.ensure_window(id)?;
        Ok(&self.windows[&id])
    }
}

enum ApplicationRequest {
    SetFrame(CGWindowID, PixelRect<Logical>),
    HideAt(
        CGWindowID,
        FractionalCoordinate<Logical>,
        FractionalCoordinate<Logical>,
    ),
    Minimize(CGWindowID),
    Unminimize(CGWindowID),
    Close(CGWindowID),
    Focus(CGWindowID),
    RefreshObserver,
    ForgetWindow(CGWindowID),
    ReadWindows(WindowRead),
    ReadFocus(oneshot::Sender<Result<Option<NativeFocusedWindow>>>),
    ReadTitle(CGWindowID, oneshot::Sender<Result<Option<String>>>),
}

/// One caller's request to read the application's windows.
struct WindowRead {
    requested_ids: Vec<CGWindowID>,
    reply: oneshot::Sender<Result<Option<NativeAppObservation>>>,
}

/// The worker's pending requests, in arrival order.
///
/// Window reads queued back to back are answered by one native read. Each of
/// them was queued before that read starts, so every caller still gets a read
/// that began after its request. No other request sits between them, so no
/// write or focus request changes its order relative to any read.
///
/// Each request carries the span that was current when it was submitted, and
/// the worker runs it inside that span. A merged run of window reads runs in
/// the span of the read that starts it.
struct RequestQueue {
    receiver: mpsc::Receiver<Instrumented<ApplicationRequest>>,
    /// The request that ended the last run of window reads. It runs next.
    held: Option<Instrumented<ApplicationRequest>>,
}

impl RequestQueue {
    fn take(&mut self) -> Result<Instrumented<ApplicationRequest>, mpsc::TryRecvError> {
        match self.held.take() {
            Some(request) => Ok(request),
            None => self.receiver.try_recv(),
        }
    }

    /// Takes the window reads queued directly behind the read about to run.
    fn take_following_window_reads(&mut self) -> Vec<WindowRead> {
        let mut reads = Vec::new();
        while self.held.is_none() {
            match self.receiver.try_recv() {
                Ok(request) if matches!(request.inner(), ApplicationRequest::ReadWindows(_)) => {
                    let ApplicationRequest::ReadWindows(read) = request.into_inner() else {
                        unreachable!("the guard matched a window read");
                    };
                    reads.push(read);
                }
                Ok(request) => self.held = Some(request),
                Err(_) => break,
            }
        }
        reads
    }
}

/// Every window that any of the merged reads asked for.
fn requested_by_any(reads: &[WindowRead]) -> Vec<CGWindowID> {
    let mut ids: Vec<_> = reads
        .iter()
        .flat_map(|read| read.requested_ids.iter().copied())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Sends each merged read the part of the native read it asked for.
fn answer_window_reads(reads: Vec<WindowRead>, result: Result<Option<NativeAppObservation>>) {
    for WindowRead {
        requested_ids,
        reply,
    } in reads
    {
        let answer = match &result {
            Ok(observation) => Ok(observation
                .as_ref()
                .map(|observation| observation_for_read(observation, requested_ids))),
            Err(error) => Err(anyhow::anyhow!("{error:#}")),
        };
        let _ = reply.send(answer);
    }
}

fn observation_for_read(
    observation: &NativeAppObservation,
    requested_ids: Vec<CGWindowID>,
) -> NativeAppObservation {
    NativeAppObservation {
        pid: observation.pid,
        listed: observation.listed.clone(),
        requested: observation
            .requested
            .iter()
            .filter(|(id, _)| requested_ids.contains(id))
            .map(|(&id, window)| (id, window.clone()))
            .collect(),
        requested_ids,
        invalid: observation.invalid.clone(),
    }
}

struct ApplicationEntry {
    observation: ApplicationObservation,
    events: EventSender<NativeEvent>,
    suspended: Arc<AtomicBool>,
    state: ApplicationState,
}

enum ApplicationState {
    Initializing,
    Running(AccessibilityApplicationThread),
    Failed,
    Closed,
}

impl ApplicationEntry {
    fn send(&mut self, request: ApplicationRequest) -> Result<()> {
        let ApplicationState::Running(worker) = &self.state else {
            anyhow::bail!(
                "Accessibility application {} is unavailable",
                self.observation.pid
            );
        };
        if worker.send(request).is_ok() {
            return Ok(());
        }
        if let ApplicationState::Running(worker) =
            std::mem::replace(&mut self.state, ApplicationState::Failed)
        {
            drop(worker.close());
        }
        anyhow::bail!("Accessibility worker {} closed", self.observation.pid)
    }

    fn start(&mut self, entry: Weak<Mutex<Self>>) -> Result<()> {
        let readiness = AccessibilityApplicationThread::start(
            &self.observation,
            self.events.clone(),
            self.suspended.clone(),
        )?;
        self.state = ApplicationState::Initializing;
        tokio::task::spawn_local(async move {
            let result = readiness.await;
            let Some(entry) = entry.upgrade() else {
                if let Ok(worker) = result {
                    drop(worker.close());
                }
                return;
            };
            let mut application = entry.lock().expect("Accessibility application lock");
            if matches!(application.state, ApplicationState::Closed) {
                if let Ok(worker) = result {
                    drop(worker.close());
                }
                return;
            }
            match result {
                Ok(worker) => {
                    tracing::debug!(
                        process_id = application.observation.pid,
                        "Accessibility worker ready"
                    );
                    application.state = ApplicationState::Running(worker);
                    send_native_event(
                        &application.events,
                        NativeEvent::ApplicationReady {
                            pid: application.observation.pid,
                        },
                    );
                }
                Err(error) => {
                    application.state = ApplicationState::Failed;
                    tracing::warn!(process_id = application.observation.pid, %error, "Accessibility worker startup failed");
                }
            }
        }.in_current_span());
        Ok(())
    }

    fn close(&mut self) -> Option<std::thread::JoinHandle<()>> {
        match std::mem::replace(&mut self.state, ApplicationState::Closed) {
            ApplicationState::Running(worker) => Some(worker.close()),
            _ => None,
        }
    }
}

struct AccessibilityApplicationThread {
    sender: mpsc::Sender<Instrumented<ApplicationRequest>>,
    wake: LoopWaker,
    thread: std::thread::JoinHandle<()>,
}

impl AccessibilityApplicationThread {
    fn start(
        app: &ApplicationObservation,
        events: EventSender<NativeEvent>,
        suspended: Arc<AtomicBool>,
    ) -> Result<impl Future<Output = Result<AccessibilityApplicationThread>> + Send + use<>> {
        let pid = app.pid;
        let app_name = app.name.clone();
        let bundle_id = app.bundle_id.clone();
        let (sender, receiver) = mpsc::channel();
        let (ready, readiness) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name(format!("accessibility-{pid}"))
            .spawn(move || {
                autoreleasepool(|_| {
                    let run_loop = CFRunLoop::current().expect("worker run loop");
                    let application = Arc::new(AXApp::new(pid, app_name, bundle_id));
                    let mut context = Box::new(WorkerContext {
                        native: RefCell::new(NativeAccessibility {
                            requests: RequestQueue {
                                receiver,
                                held: None,
                            },
                            application,
                            windows: HashMap::new(),
                            observer: None,
                        }),
                        callbacks: CallbackContext::new(pid, events, suspended),
                    });
                    let source =
                        create_wake_source((&mut *context as *mut WorkerContext).cast(), perform);
                    let waker = LoopWaker::new(source.clone(), run_loop.clone());
                    context.callbacks.set_waker(waker.clone());
                    run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
                    let _command_source = CommandSource { source, run_loop };
                    context
                        .native
                        .borrow_mut()
                        .refresh_observer(&context.callbacks);
                    if ready.send((sender, waker)).is_err() {
                        return;
                    }
                    CFRunLoop::run();
                    context.native.borrow_mut().observer.take();
                });
            })
            .context("spawn Accessibility worker")?;
        Ok(async move {
            let (sender, wake) = readiness
                .await
                .context("Accessibility worker startup cancelled")?;
            Ok(AccessibilityApplicationThread {
                sender,
                wake,
                thread,
            })
        })
    }

    fn close(self) -> std::thread::JoinHandle<()> {
        let Self {
            sender,
            wake,
            thread,
        } = self;
        drop(sender);
        wake.wake();
        thread
    }

    fn send(&self, request: ApplicationRequest) -> Result<(), ApplicationRequest> {
        self.sender
            .send(request.in_current_span())
            .map_err(|error| error.0.into_inner())?;
        self.wake.wake();
        Ok(())
    }
}

struct WorkerContext {
    native: RefCell<NativeAccessibility>,
    callbacks: CallbackContext,
}

struct CommandSource {
    source: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
}

impl Drop for CommandSource {
    fn drop(&mut self) {
        self.source.invalidate();
        self.run_loop
            .remove_source(Some(&self.source), unsafe { kCFRunLoopCommonModes });
    }
}

async fn read_reply<T>(receiver: oneshot::Receiver<Result<Option<T>>>) -> Result<Option<T>> {
    receiver
        .await
        .context("Accessibility read reply channel closed")?
}

/// Whether a read failed because the element is gone or the attribute has no
/// value, which Dome expects for retired windows.
fn is_expected_absence(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<super::native::AXError>(),
        Some(
            super::native::AXError::InvalidUIElement
                | super::native::AXError::Other(objc2_application_services::AXError::NoValue)
        )
    )
}

fn report_placement_write(result: &Result<()>) {
    match result {
        Ok(()) => tracing::debug!("Placement write finished"),
        Err(error) => tracing::warn!(
            error = %format_args!("{error:#}"),
            "Placement write failed"
        ),
    }
}

unsafe extern "C-unwind" fn perform(info: *mut std::ffi::c_void) {
    let context = unsafe { &*info.cast::<WorkerContext>() };
    let mut native = context.native.borrow_mut();
    autoreleasepool(|_| {
        let executed_request = match native.requests.take() {
            Ok(request) => {
                let span = request.span().clone();
                span.in_scope(|| native.execute(request.into_inner(), &context.callbacks));
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                tracing::debug!(
                    process_id = native.application.pid(),
                    "Accessibility worker input closed and requests drained"
                );
                CFRunLoop::current().expect("worker run loop").stop();
                return;
            }
        };
        if let Some(event) = context.callbacks.pop() {
            context.callbacks.decode(event);
        }
        if executed_request || context.callbacks.has_events() {
            context.callbacks.wake();
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use futures::channel::oneshot;
    use objc2_core_graphics::CGWindowID;

    use tracing::Instrument;
    use tracing::instrument::Instrumented;

    use super::{
        ApplicationRequest, RequestQueue, WindowRead, answer_window_reads, requested_by_any,
    };
    use crate::platform::macos::window_server::{NativeAppObservation, observed_window};

    type Reply = oneshot::Receiver<anyhow::Result<Option<NativeAppObservation>>>;

    fn queue() -> (mpsc::Sender<Instrumented<ApplicationRequest>>, RequestQueue) {
        let (sender, receiver) = mpsc::channel();
        (
            sender,
            RequestQueue {
                receiver,
                held: None,
            },
        )
    }

    fn window_read(requested_ids: &[CGWindowID]) -> (WindowRead, Reply) {
        let (reply, receiver) = oneshot::channel();
        (
            WindowRead {
                requested_ids: requested_ids.to_vec(),
                reply,
            },
            receiver,
        )
    }

    fn send_window_read(
        sender: &mpsc::Sender<Instrumented<ApplicationRequest>>,
        requested_ids: &[CGWindowID],
    ) {
        let (read, _) = window_read(requested_ids);
        sender
            .send(ApplicationRequest::ReadWindows(read).in_current_span())
            .unwrap();
    }

    /// Takes the next request as the worker does, including the reads merged into it.
    fn take_reads(queue: &mut RequestQueue) -> Vec<WindowRead> {
        let Ok(ApplicationRequest::ReadWindows(first)) = queue.take().map(Instrumented::into_inner)
        else {
            panic!("expected a window read at the front of the queue");
        };
        let mut reads = vec![first];
        reads.extend(queue.take_following_window_reads());
        reads
    }

    fn requested(reads: &[WindowRead]) -> Vec<Vec<CGWindowID>> {
        reads
            .iter()
            .map(|read| read.requested_ids.clone())
            .collect()
    }

    #[test]
    fn consecutive_window_reads_merge_into_one_read_of_every_requested_window() {
        let (sender, mut queue) = queue();
        send_window_read(&sender, &[10]);
        send_window_read(&sender, &[11]);
        send_window_read(&sender, &[10, 12]);

        let reads = take_reads(&mut queue);

        assert_eq!(requested(&reads), [vec![10], vec![11], vec![10, 12]]);
        assert_eq!(requested_by_any(&reads), [10, 11, 12]);
        assert!(matches!(queue.take(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn a_request_between_window_reads_ends_the_merge_and_keeps_its_place() {
        let (sender, mut queue) = queue();
        send_window_read(&sender, &[10]);
        send_window_read(&sender, &[11]);
        sender
            .send(ApplicationRequest::ForgetWindow(10).in_current_span())
            .unwrap();
        send_window_read(&sender, &[12]);

        assert_eq!(requested(&take_reads(&mut queue)), [vec![10], vec![11]]);
        assert!(matches!(
            queue.take().map(Instrumented::into_inner),
            Ok(ApplicationRequest::ForgetWindow(10))
        ));
        assert_eq!(requested(&take_reads(&mut queue)), [vec![12]]);
        assert!(matches!(queue.take(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn a_closed_queue_runs_the_held_request_before_reporting_disconnection() {
        let (sender, mut queue) = queue();
        send_window_read(&sender, &[10]);
        sender
            .send(ApplicationRequest::Close(10).in_current_span())
            .unwrap();
        drop(sender);

        assert_eq!(requested(&take_reads(&mut queue)), [vec![10]]);
        assert!(matches!(
            queue.take().map(Instrumented::into_inner),
            Ok(ApplicationRequest::Close(10))
        ));
        assert!(matches!(
            queue.take(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn each_merged_window_read_receives_only_the_windows_it_requested() {
        let (first, mut first_reply) = window_read(&[10]);
        let (second, mut second_reply) = window_read(&[12, 11]);
        let (third, mut third_reply) = window_read(&[]);
        let observation = NativeAppObservation {
            pid: 4,
            listed: [10, 11, 12]
                .map(|id| observed_window(id, 4, "Listed"))
                .into(),
            requested: [10, 11, 12]
                .map(|id| (id, observed_window(id, 4, "Requested")))
                .into(),
            requested_ids: vec![10, 11, 12],
            invalid: vec![13],
        };

        answer_window_reads(vec![first, second, third], Ok(Some(observation)));

        for (reply, expected) in [
            (&mut first_reply, vec![10]),
            (&mut second_reply, vec![12, 11]),
            (&mut third_reply, vec![]),
        ] {
            let observation = reply.try_recv().unwrap().unwrap().unwrap().unwrap();
            let mut requested: Vec<_> = observation.requested.keys().copied().collect();
            requested.sort_unstable();
            let mut expected_requested = expected.clone();
            expected_requested.sort_unstable();
            assert_eq!(requested, expected_requested);
            assert_eq!(observation.requested_ids, expected);
            assert_eq!(
                observation
                    .listed
                    .iter()
                    .map(|window| window.cg_id)
                    .collect::<Vec<_>>(),
                [10, 11, 12]
            );
            assert_eq!(observation.invalid, [13]);
        }
    }

    #[test]
    fn a_failed_merged_window_read_fails_every_request() {
        let (first, mut first_reply) = window_read(&[10]);
        let (second, mut second_reply) = window_read(&[11]);

        answer_window_reads(
            vec![first, second],
            Err(anyhow::anyhow!(
                "Accessibility application 4 is unavailable"
            )),
        );

        assert!(first_reply.try_recv().unwrap().unwrap().is_err());
        assert!(second_reply.try_recv().unwrap().unwrap().is_err());
    }
}
