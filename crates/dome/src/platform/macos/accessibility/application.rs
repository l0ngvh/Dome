use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Instant;

use anyhow::{Context, Result};
use dome_core::{FractionalCoordinate, Logical, PixelRect};
use futures::channel::oneshot;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use objc2_core_graphics::CGWindowID;

use super::elements::{AXApp, AXWindow};
use super::observer::{CallbackContext, RegisteredObserver};
use super::waker::{LoopWaker, create_wake_source};
use crate::platform::macos::EventSender;
use crate::platform::macos::appkit::ApplicationObservation;
use crate::platform::macos::window_server::{
    NativeAppObservation, NativeEvent, NativeFocusedWindow, send_native_event,
};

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
    Focus(CGWindowID, dome_core::core_handle::FocusTrace),
    RefreshObserver,
    ForgetWindow(CGWindowID),
    ReadWindows(
        Vec<CGWindowID>,
        oneshot::Sender<Result<Option<NativeAppObservation>>>,
    ),
    ReadFocus(
        oneshot::Sender<Result<Option<NativeFocusedWindow>>>,
        dome_core::core_handle::FocusTrace,
        Instant,
    ),
    ReadTitle(CGWindowID, oneshot::Sender<Result<Option<String>>>),
}

impl ApplicationRequest {
    fn operation(&self) -> &'static str {
        match self {
            Self::SetFrame(..) => "set_frame",
            Self::HideAt(..) => "hide_at",
            Self::Minimize(_) => "minimize",
            Self::Unminimize(_) => "unminimize",
            Self::Close(_) => "close",
            Self::Focus(..) => "focus",
            Self::RefreshObserver => "refresh_observer",
            Self::ForgetWindow(_) => "forget_window",
            Self::ReadWindows(..) => "read_windows",
            Self::ReadFocus(..) => "read_focus",
            Self::ReadTitle(..) => "read_title",
        }
    }

    fn window_handle(&self) -> Option<dome_core::WindowHandle> {
        match self {
            Self::SetFrame(id, _)
            | Self::HideAt(id, ..)
            | Self::Minimize(id)
            | Self::Unminimize(id)
            | Self::Close(id)
            | Self::Focus(id, _)
            | Self::ForgetWindow(id)
            | Self::ReadTitle(id, _) => Some(dome_core::WindowHandle::new(*id as isize)),
            _ => None,
        }
    }

    fn is_read(&self) -> bool {
        matches!(
            self,
            Self::ReadWindows(..) | Self::ReadFocus(..) | Self::ReadTitle(..)
        )
    }
}

#[derive(Clone)]
pub(in crate::platform::macos) struct AccessibilityApplication {
    entry: Weak<Mutex<ApplicationEntry>>,
}

pub(super) struct NativeAccessibility {
    receiver: mpsc::Receiver<ApplicationRequest>,
    pub(super) application: Arc<AXApp>,
    pub(super) windows: HashMap<CGWindowID, AXWindow>,
    observer: Option<RegisteredObserver>,
}

impl NativeAccessibility {
    pub(super) fn ensure_window(&mut self, id: CGWindowID) -> Result<()> {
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

    fn execute(&mut self, request: ApplicationRequest, callbacks: &CallbackContext) -> Result<()> {
        let operation = request.operation();
        let window_handle = request.window_handle();
        let process_id = self.application.pid();
        let focus_trace = match &request {
            ApplicationRequest::Focus(_, trace) => Some(*trace),
            _ => None,
        };
        let log_execution = !request.is_read() && focus_trace.is_none();
        let _focus_span = focus_trace.map(|trace| trace.span().entered());
        if let Some(trace) = focus_trace {
            tracing::trace!(stage = "activation_execution", window_handle = ?window_handle, process_id, started_at = ?trace.started_at,
                queue_wait_ms = trace.started_at.elapsed().as_secs_f64() * 1000.0, "Native activation queue wait");
        }
        let _span = tracing::trace_span!("accessibility_operation", operation, window_handle = ?window_handle, process_id).entered();
        if log_execution {
            tracing::trace!(result = "started", "Accessibility worker executing request");
        }
        let result = (|| -> Result<()> {
            match request {
                ApplicationRequest::RefreshObserver => self.refresh_observer(callbacks),
                ApplicationRequest::ForgetWindow(id) => {
                    self.windows.remove(&id);
                }
                ApplicationRequest::ReadWindows(ids, reply) => send_reply(
                    reply,
                    self.read_windows(ids),
                    operation,
                    window_handle,
                    process_id,
                ),
                ApplicationRequest::ReadFocus(reply, trace, enqueued_at) => {
                    let _span = trace.span().entered();
                    tracing::trace!(stage = "accessibility_focus_read_start", started_at = ?trace.started_at,
                    observation_age_ms = trace.started_at.elapsed().as_secs_f64() * 1000.0,
                    queue_wait_ms = enqueued_at.elapsed().as_secs_f64() * 1000.0, "Accessibility focus read queue wait");
                    let result = self.read_focus();
                    let window = result
                        .as_ref()
                        .ok()
                        .and_then(|focused| focused.as_ref())
                        .map(|focused| dome_core::WindowHandle::new(focused.cg_id as isize));
                    trace.stage("accessibility_focus_read_completion", window);
                    send_reply(reply, result, operation, window_handle, process_id);
                }
                ApplicationRequest::ReadTitle(id, reply) => {
                    let result = self.window(id).map(AXWindow::read_title);
                    send_reply(reply, result, operation, window_handle, process_id);
                }
                ApplicationRequest::SetFrame(id, rect) => {
                    let window = self
                        .windows
                        .get_mut(&id)
                        .ok_or_else(|| anyhow::anyhow!("Unknown Accessibility window {id}"))?;
                    window.placement_rectangle = Some(rect);
                    tracing::trace!(target_rectangle = ?rect, "Accessibility frame write started");
                    window.set_frame(rect)?;
                }
                ApplicationRequest::HideAt(id, x, y) => self.window(id)?.hide_at(x, y)?,
                ApplicationRequest::Minimize(id) => self.window(id)?.minimize()?,
                ApplicationRequest::Unminimize(id) => self.window(id)?.unminimize()?,
                ApplicationRequest::Close(id) => self.window(id)?.close()?,
                ApplicationRequest::Focus(id, _) => {
                    let window = self
                        .windows
                        .get(&id)
                        .ok_or_else(|| anyhow::anyhow!("Unknown Accessibility window {id}"))?;
                    window.focus()?;
                }
            }
            Ok(())
        })();
        if let Some(trace) = focus_trace {
            trace.stage("activation_setter_return", window_handle);
            tracing::debug!(window_handle = ?window_handle, process_id, setter_succeeded = result.is_ok(),
                focus_confirmed = false, "Native activation setter returned without confirming focus");
        }
        match &result {
            Ok(()) if log_execution => tracing::trace!(
                result = "returned_ok",
                "Accessibility request handler returned, native observation remains authoritative"
            ),
            Ok(()) => {}
            Err(error) => {
                tracing::warn!(operation, window_handle = ?window_handle, process_id, error = %format_args!("{error:#}"), result = "failed", "Accessibility request failed")
            }
        }
        result
    }

    fn window(&mut self, id: CGWindowID) -> Result<&AXWindow> {
        self.ensure_window(id)?;
        Ok(&self.windows[&id])
    }
}

impl AccessibilityApplication {
    pub(in crate::platform::macos) fn close(&self, id: CGWindowID) -> Result<()> {
        self.submit(ApplicationRequest::Close(id))
    }

    pub(in crate::platform::macos) fn focus_window(
        &self,
        id: CGWindowID,
        trace: dome_core::core_handle::FocusTrace,
    ) -> Result<()> {
        self.submit(ApplicationRequest::Focus(id, trace))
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
        trace: dome_core::core_handle::FocusTrace,
    ) -> impl Future<Output = Result<Option<NativeFocusedWindow>>> + 'static + use<> {
        let (sender, receiver) = oneshot::channel();
        trace.stage("accessibility_focus_read_submission", None);
        let submission = self.submit(ApplicationRequest::ReadFocus(sender, trace, Instant::now()));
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
        let submission = self.submit(ApplicationRequest::ReadWindows(ids, sender));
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
            .context("Accessibility application removed")
            .inspect_err(|error| {
                tracing::debug!(operation = request.operation(), window_handle = ?request.window_handle(), %error, result = "rejected", reason = "application_removed", "Accessibility request not submitted");
            })?;
        let mut application = entry.lock().expect("Accessibility application lock");
        let result = application.send(request);
        if matches!(application.state, ApplicationState::Failed)
            && let Err(error) = application.start(Arc::downgrade(&entry))
        {
            tracing::warn!(process_id = application.observation.pid, operation = "start_accessibility_worker", %error, "Failed to start Accessibility worker");
        }
        result
    }
}

#[derive(Default)]
pub(in crate::platform::macos) struct AccessibilityApplicationPool {
    applications: HashMap<i32, Arc<Mutex<ApplicationEntry>>>,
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
        let operation = request.operation();
        let window_handle = request.window_handle();
        let process_id = self.observation.pid;
        let ApplicationState::Running(worker) = &self.state else {
            tracing::debug!(operation, window_handle = ?window_handle, process_id, result = "rejected", reason = "worker_unavailable", "Accessibility request not submitted");
            anyhow::bail!(
                "Accessibility application {} is unavailable",
                self.observation.pid
            );
        };
        if worker.send(request).is_ok() {
            return Ok(());
        }
        tracing::debug!(operation, window_handle = ?window_handle, process_id, result = "rejected", reason = "worker_closed", "Accessibility request not submitted");
        if let ApplicationState::Running(worker) =
            std::mem::replace(&mut self.state, ApplicationState::Failed)
        {
            drop(worker.close());
        }
        anyhow::bail!("Accessibility worker {} closed", self.observation.pid)
    }

    fn start(&mut self, owner: Weak<Mutex<Self>>) -> Result<()> {
        let readiness = AccessibilityApplicationThread::start(
            &self.observation,
            self.events.clone(),
            self.suspended.clone(),
        )?;
        self.state = ApplicationState::Initializing;
        tokio::task::spawn_local(async move {
            let result = readiness.await;
            let Some(owner) = owner.upgrade() else {
                if let Ok(worker) = result {
                    drop(worker.close());
                }
                return;
            };
            let mut application = owner.lock().expect("Accessibility application lock");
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
                    tracing::warn!(process_id = application.observation.pid, operation = "start_accessibility_worker", %error, "Failed to start Accessibility worker");
                }
            }
        });
        Ok(())
    }

    fn close(&mut self) -> Option<std::thread::JoinHandle<()>> {
        match std::mem::replace(&mut self.state, ApplicationState::Closed) {
            ApplicationState::Running(worker) => Some(worker.close()),
            _ => None,
        }
    }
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

struct AccessibilityApplicationThread {
    sender: mpsc::Sender<ApplicationRequest>,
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
                            receiver,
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
        self.sender.send(request).map_err(|error| error.0)?;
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

fn send_reply<T>(
    sender: oneshot::Sender<Result<Option<T>>>,
    result: Result<Option<T>>,
    operation: &str,
    window_handle: Option<dome_core::WindowHandle>,
    process_id: i32,
) {
    if let Err(error) = &result {
        if matches!(
            error.downcast_ref::<super::native::AXError>(),
            Some(
                super::native::AXError::InvalidUIElement
                    | super::native::AXError::Other(objc2_application_services::AXError::NoValue)
            )
        ) {
            tracing::debug!(operation, window_handle = ?window_handle, process_id, %error, result = "unavailable", "Accessibility observation unavailable");
        } else {
            tracing::warn!(operation, window_handle = ?window_handle, process_id, error = %format_args!("{error:#}"), "Accessibility read failed");
        }
    }
    if sender.send(result).is_err() {
        tracing::trace!("Accessibility read receiver dropped");
    }
}

unsafe extern "C-unwind" fn perform(info: *mut std::ffi::c_void) {
    let context = unsafe { &*info.cast::<WorkerContext>() };
    let mut native = context.native.borrow_mut();
    autoreleasepool(|_| {
        let executed_request = match native.receiver.try_recv() {
            Ok(request) => {
                let _ = native.execute(request, &context.callbacks);
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                tracing::info!(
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
    use super::*;

    pub(in crate::platform::macos) struct ControlledWindowRead {
        pub(in crate::platform::macos) ids: Vec<CGWindowID>,
        pub(in crate::platform::macos) reply: oneshot::Sender<Result<Option<NativeAppObservation>>>,
    }

    impl AccessibilityApplicationPool {
        pub(in crate::platform::macos) fn register_controlled_focus(
            &mut self,
            pid: i32,
        ) -> tokio::sync::mpsc::UnboundedReceiver<(
            dome_core::core_handle::FocusTrace,
            oneshot::Sender<Result<Option<NativeFocusedWindow>>>,
        )> {
            let (submitted, requests) = tokio::sync::mpsc::unbounded_channel();
            let worker = application_thread(move |requests| {
                for request in requests {
                    if let ApplicationRequest::ReadFocus(reply, trace, _) = request {
                        let _ = submitted.send((trace, reply));
                    }
                }
            });
            let entry = application_entry(worker);
            entry.lock().unwrap().observation.pid = pid;
            assert!(self.applications.insert(pid, entry).is_none());
            requests
        }

        pub(in crate::platform::macos) fn register_controlled_reads(
            &mut self,
            pid: i32,
        ) -> tokio::sync::mpsc::UnboundedReceiver<ControlledWindowRead> {
            let (submitted, requests) = tokio::sync::mpsc::unbounded_channel();
            let worker = application_thread(move |requests| {
                for request in requests {
                    if let ApplicationRequest::ReadWindows(ids, reply) = request {
                        let _ = submitted.send(ControlledWindowRead { ids, reply });
                    }
                }
            });
            let entry = application_entry(worker);
            entry.lock().unwrap().observation.pid = pid;
            assert!(self.applications.insert(pid, entry).is_none());
            requests
        }
    }

    fn application_thread(
        run: impl FnOnce(mpsc::Receiver<ApplicationRequest>) + Send + 'static,
    ) -> AccessibilityApplicationThread {
        unsafe extern "C-unwind" fn wake(_: *mut std::ffi::c_void) {}
        let (sender, receiver) = mpsc::channel();
        let source = create_wake_source(std::ptr::null_mut(), wake);
        AccessibilityApplicationThread {
            sender,
            wake: LoopWaker::new(source, CFRunLoop::current().unwrap()),
            thread: std::thread::spawn(move || run(receiver)),
        }
    }

    fn application_entry(worker: AccessibilityApplicationThread) -> Arc<Mutex<ApplicationEntry>> {
        let (events, _) = EventSender::channel();
        Arc::new(Mutex::new(ApplicationEntry {
            observation: ApplicationObservation {
                pid: 7,
                visible: true,
                name: None,
                bundle_id: None,
            },
            events,
            suspended: Arc::new(AtomicBool::new(false)),
            state: ApplicationState::Running(worker),
        }))
    }

    #[test]
    fn restore_frame_delivers_requested_rectangle_to_live_application() {
        let (delivered, received) = mpsc::channel();
        let worker = application_thread(move |requests| {
            delivered.send(requests.recv().unwrap()).unwrap();
        });
        let mut pool = AccessibilityApplicationPool::default();
        pool.applications.insert(7, application_entry(worker));
        let application = pool.application(7).unwrap();
        let restored = PixelRect::new(40, 50, 300, 200);

        application.restore_frame(10, restored).unwrap();

        assert!(matches!(
            received
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap(),
            ApplicationRequest::SetFrame(10, rectangle) if rectangle == restored
        ));
    }

    #[test]
    fn removed_application_rejects_commands_while_replacement_receives_them() {
        let (drained, drain) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let (finished, finish) = mpsc::channel();
        let worker = application_thread(move |requests| {
            let commands = requests.into_iter().collect::<Vec<_>>();
            assert!(matches!(
                commands.as_slice(),
                [ApplicationRequest::Close(10)]
            ));
            drained.send(()).unwrap();
            released.recv().unwrap();
            finished.send(()).unwrap();
        });
        let (replacement_delivered, replacement_delivery) = mpsc::channel();
        let replacement = application_thread(move |requests| {
            replacement_delivered
                .send(requests.recv().unwrap())
                .unwrap();
        });
        let mut pool = AccessibilityApplicationPool::default();
        pool.applications.insert(7, application_entry(worker));
        let old = pool.application(7).unwrap();
        old.close(10).unwrap();
        pool.remove(7);
        drain.recv().unwrap();
        pool.applications.insert(7, application_entry(replacement));
        assert!(old.close(12).is_err());
        let current = pool.application(7).unwrap();
        current.close(11).unwrap();
        assert!(matches!(
            replacement_delivery.recv().unwrap(),
            ApplicationRequest::Close(11)
        ));
        release.send(()).unwrap();
        finish.recv().unwrap();
    }

    #[test]
    fn fail_delivery_drops_read_reply_and_restoration_does_not_start_worker() {
        let (closed, closed_receiver) = mpsc::channel();
        let worker = application_thread(move |requests| {
            drop(requests);
            closed.send(()).unwrap();
        });
        closed_receiver.recv().unwrap();
        let mut pool = AccessibilityApplicationPool::default();
        pool.applications.insert(7, application_entry(worker));
        let application = pool.application(7).unwrap();
        let (reply, mut receive) = oneshot::channel();
        assert!(
            pool.applications[&7]
                .lock()
                .unwrap()
                .send(ApplicationRequest::ReadTitle(10, reply))
                .is_err()
        );
        assert!(matches!(receive.try_recv(), Err(oneshot::Canceled)));
        assert!(
            application
                .restore_frame(10, PixelRect::new(1, 2, 300, 200))
                .is_err()
        );
        let (delivered, received) = mpsc::channel();
        let replacement = application_thread(move |requests| {
            delivered
                .send(requests.into_iter().collect::<Vec<_>>())
                .unwrap();
        });
        pool.applications[&7].lock().unwrap().state = ApplicationState::Running(replacement);
        application.close(11).unwrap();
        for thread in pool.close() {
            thread.join().unwrap();
        }
        assert!(matches!(
            received.recv().unwrap().as_slice(),
            [ApplicationRequest::Close(11)]
        ));
    }
}
