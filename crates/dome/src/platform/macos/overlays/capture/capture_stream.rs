use crate::platform::macos::EventSender;
use crate::platform::startup::OwnerStop;
use async_trait::async_trait;
use dome_core::{Dimension, Logical, WindowHandle};
use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use futures::stream::LocalBoxStream;
use objc2::rc::Retained;
use objc2_io_surface::IOSurface;
use std::cell::Cell;
use std::rc::Rc;

pub(in crate::platform::macos) struct CaptureSession {
    pub capture: Box<dyn Capture>,
    pub frames: LocalBoxStream<'static, Retained<IOSurface>>,
}

#[async_trait(?Send)]
pub(in crate::platform::macos) trait CreateCapture {
    async fn create(&self, window_id: WindowHandle) -> anyhow::Result<Option<CaptureSession>>;
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::platform::macos::overlays) struct CaptureSettings {
    pub source: Dimension<Logical>,
    pub scale: f64,
}

#[derive(Clone)]
pub(in crate::platform::macos) struct CaptureHandle {
    requests: EventSender<CaptureRequest>,
    generation: Rc<Cell<u64>>,
}

impl CaptureHandle {
    pub(in crate::platform::macos) fn new(requests: EventSender<CaptureRequest>) -> Self {
        Self {
            requests,
            generation: Rc::new(Cell::new(0)),
        }
    }

    pub(in crate::platform::macos::overlays) fn start_stream(
        &self,
        window: WindowHandle,
        settings: CaptureSettings,
    ) -> CaptureStream {
        let generation = self
            .generation
            .get()
            .checked_add(1)
            .expect("capture generations exhausted");
        self.generation.set(generation);
        let (stream, request) = CaptureStream::prepare(window, generation, settings);
        if let Err(error) = self.requests.send(request) {
            tracing::debug!(window_handle = %window, generation, %error, "Capture owner stopped");
        }
        stream
    }
}

pub(in crate::platform::macos::overlays) struct CaptureStream {
    updates: mpsc::UnboundedSender<Option<CaptureSettings>>,
    stop_frames: Option<oneshot::Sender<FrameCommand>>,
    target: FrameTarget,
    settings: Cell<CaptureSettings>,
    recovery_requested: Cell<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::platform::macos) struct FrameTarget {
    pub(in crate::platform::macos) window: WindowHandle,
    generation: u64,
}

enum FrameCommand {
    Stop,
}

pub(in crate::platform::macos) struct CaptureRequest {
    window: WindowHandle,
    updates: mpsc::UnboundedReceiver<Option<CaptureSettings>>,
    frame_cancellation: oneshot::Receiver<FrameCommand>,
    target: FrameTarget,
}

impl CaptureStream {
    pub(in crate::platform::macos::overlays) fn deliver(
        &self,
        target: &FrameTarget,
        apply: impl FnOnce(WindowHandle),
    ) {
        if self.target == *target {
            apply(target.window);
        }
    }

    pub(in crate::platform::macos::overlays) fn request_recovery(&self) {
        self.recovery_requested.set(true);
    }

    pub(in crate::platform::macos::overlays) fn on_frame(&self, settings: CaptureSettings) {
        let recovery = self.recovery_requested.replace(false);
        if self.settings.get() != settings || recovery {
            self.update(settings);
        }
    }

    fn update(&self, settings: CaptureSettings) {
        self.settings.set(settings);
        if self.updates.unbounded_send(Some(settings)).is_err() {
            tracing::debug!(window_handle = %self.target.window, generation = self.target.generation, "Capture driver closed, settings dropped");
        }
    }

    fn prepare(
        window: WindowHandle,
        generation: u64,
        settings: CaptureSettings,
    ) -> (Self, CaptureRequest) {
        let (updates, receiver) = mpsc::unbounded();
        updates
            .unbounded_send(Some(settings))
            .expect("capture receiver just created");
        let (stop_frames, frame_cancellation) = oneshot::channel();
        let target = FrameTarget { window, generation };
        (
            Self {
                updates,
                stop_frames: Some(stop_frames),
                target,
                settings: std::cell::Cell::new(settings),
                recovery_requested: std::cell::Cell::new(false),
            },
            CaptureRequest {
                window,
                updates: receiver,
                frame_cancellation,
                target,
            },
        )
    }
}

pub(in crate::platform::macos) async fn run_captures(
    mut requests: tokio::sync::mpsc::UnboundedReceiver<CaptureRequest>,
    captures: Rc<dyn CreateCapture>,
    stop_sender: tokio::sync::watch::Sender<bool>,
    deliver: impl Fn(FrameTarget, Retained<IOSurface>) + Clone + 'static,
) -> anyhow::Result<()> {
    let mut stop = OwnerStop {
        requested: stop_sender.subscribe(),
    };
    let mut sessions = tokio::task::JoinSet::new();
    let mut failure = None;
    loop {
        tokio::select! {
            biased;
            () = stop.wait() => break,
            result = sessions.join_next(), if !sessions.is_empty() => {
                if let Some(Err(error)) = result {
                    failure = Some(anyhow::Error::from(error));
                    break;
                }
            }
            request = requests.recv() => {
                let Some(request) = request else { break };
                sessions.spawn_local(run_capture(request, captures.clone(), stop.clone(), deliver.clone()));
            }
        }
    }
    requests.close();
    stop_sender.send_replace(true);
    drop(requests);
    while let Some(result) = sessions.join_next().await {
        if let Err(error) = result {
            failure.get_or_insert_with(|| error.into());
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

pub(in crate::platform::macos) async fn run_capture(
    request: CaptureRequest,
    captures: Rc<dyn CreateCapture>,
    mut stop: OwnerStop,
    deliver: impl Fn(FrameTarget, Retained<IOSurface>) + 'static,
) {
    let CaptureRequest {
        window,
        mut updates,
        frame_cancellation,
        target,
    } = request;
    let Some((session, settings)) =
        create_capture(window, &mut updates, &*captures, &mut stop).await
    else {
        return;
    };
    let mut frame_stop = stop.clone();
    let frames = async move {
        let mut source = session.frames;
        tokio::select! {
            biased;
            () = frame_stop.wait() => {},
            command = frame_cancellation => match command {
                Ok(FrameCommand::Stop) | Err(_) => {},
            },
            () = async move {
                while let Some(surface) = source.next().await {
                    deliver(target, surface);
                }
            } => {},
        }
    };
    futures::join!(
        frames,
        modify_capture(window, session.capture, settings, updates, stop)
    );
}

impl Drop for CaptureStream {
    fn drop(&mut self) {
        if let Some(stop) = self.stop_frames.take()
            && stop.send(FrameCommand::Stop).is_err()
        {
            tracing::trace!(window_handle = %self.target.window, generation = self.target.generation, "Capture frame receiver already closed");
        }
        if self.updates.unbounded_send(None).is_err() {
            tracing::trace!(window_handle = %self.target.window, generation = self.target.generation, "Capture driver already closed");
        }
    }
}

#[async_trait(?Send)]
pub(in crate::platform::macos) trait Capture {
    fn is_running(&self) -> bool;
    async fn update_configuration(
        &mut self,
        source: Dimension<Logical>,
        scale: f64,
    ) -> anyhow::Result<()>;
    async fn start(&mut self) -> anyhow::Result<()>;
    async fn stop(&mut self) -> anyhow::Result<()>;
}

async fn create_capture(
    window_id: WindowHandle,
    updates: &mut mpsc::UnboundedReceiver<Option<CaptureSettings>>,
    captures: &dyn CreateCapture,
    stop: &mut OwnerStop,
) -> Option<(CaptureSession, CaptureSettings)> {
    let mut desired = next_settings(updates, stop).await;
    loop {
        while let Ok(latest) = updates.try_recv() {
            desired = latest;
        }
        desired?;
        if stop.is_stop_requested() {
            return None;
        }
        tracing::debug!(window_handle = %window_id, operation = "create_capture", result = "requested", "Creating capture session");
        match captures.create(window_id).await {
            Ok(Some(mut capture)) => {
                if stop.is_stop_requested() {
                    if let Err(error) = capture.capture.stop().await {
                        tracing::warn!(window_handle = %window_id, operation = "stop_capture", reason = "owner_stopped_during_creation", %error, "Capture stop failed");
                    }
                    return None;
                }
                while let Ok(latest) = updates.try_recv() {
                    desired = latest;
                }
                return Some((capture, desired?));
            }
            Ok(None) => {
                tracing::debug!(window_handle = %window_id, operation = "create_capture", result = "unavailable", "Capture session unavailable")
            }
            Err(error) => {
                tracing::warn!(window_handle = %window_id, operation = "create_capture", %error, "Capture creation failed")
            }
        }
        desired = next_settings(updates, stop).await;
    }
}

async fn next_settings(
    updates: &mut mpsc::UnboundedReceiver<Option<CaptureSettings>>,
    stop: &mut OwnerStop,
) -> Option<CaptureSettings> {
    tokio::select! {
        biased;
        () = stop.wait() => None,
        settings = updates.next() => settings.flatten(),
    }
}

async fn modify_capture(
    window_id: WindowHandle,
    mut capture: Box<dyn Capture>,
    settings: CaptureSettings,
    mut updates: mpsc::UnboundedReceiver<Option<CaptureSettings>>,
    mut stop: OwnerStop,
) {
    let mut desired = Some(settings);
    let mut configured = None;
    loop {
        if stop.is_stop_requested() {
            break;
        }
        while let Ok(latest) = updates.try_recv() {
            desired = latest;
        }
        let Some(settings) = desired else {
            break;
        };
        let configuration = (settings.source, settings.scale);
        if configured != Some(configuration) {
            match capture
                .update_configuration(settings.source, settings.scale)
                .await
            {
                Ok(()) => {
                    tracing::trace!(window_handle = %window_id, operation = "configure_capture", source = ?settings.source, scale = settings.scale, result = "native_call_returned", "Capture configuration returned");
                    configured = Some(configuration);
                    continue;
                }
                Err(error) => {
                    tracing::warn!(window_handle = %window_id, operation = "configure_capture", source = ?settings.source, scale = settings.scale, %error, "Capture configuration failed")
                }
            }
        } else if !capture.is_running() {
            match capture.start().await {
                Ok(()) => {
                    tracing::debug!(window_handle = %window_id, operation = "start_capture", result = "native_call_returned", "Capture start returned");
                    continue;
                }
                Err(error) => {
                    tracing::warn!(window_handle = %window_id, operation = "start_capture", %error, "Capture start failed")
                }
            }
        }
        desired = next_settings(&mut updates, &mut stop).await;
    }
    match capture.stop().await {
        Ok(()) => {
            tracing::debug!(window_handle = %window_id, operation = "stop_capture", result = "native_call_returned", "Capture stop returned")
        }
        Err(error) => {
            tracing::warn!(window_handle = %window_id, operation = "stop_capture", %error, "Capture stop failed")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dome_core::{FractionalCoordinate, FractionalLength};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::time::Duration;
    use tokio::sync::oneshot;
    use tokio::task::{JoinHandle, LocalSet};

    struct CompletionGate {
        entered: oneshot::Receiver<()>,
        release: oneshot::Sender<()>,
    }

    struct Driver {
        stream: CaptureStream,
        target: FrameTarget,
        task: JoinHandle<()>,
        _stop: tokio::sync::watch::Sender<bool>,
    }

    struct OperationControl {
        healthy: Cell<bool>,
        pending: RefCell<Option<PendingOperation>>,
    }

    struct PendingOperation {
        entered: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
    }

    #[derive(Clone, Copy)]
    enum Recovery {
        ChangedSettings,
        Explicit,
    }

    struct SessionState {
        window: WindowHandle,
        configuration: Option<CaptureSettings>,
        running: bool,
    }

    struct SimulatedCapture {
        service: Rc<SimulatedCaptures>,
        state: Rc<RefCell<SessionState>>,
    }

    struct SimulatedCaptures {
        configure: OperationControl,
        create: OperationControl,
        start: OperationControl,
        sessions: RefCell<BTreeMap<usize, Rc<RefCell<SessionState>>>>,
    }

    #[derive(Clone, Copy)]
    enum StartupOperation {
        Configure,
        Create,
        Start,
    }

    impl CompletionGate {
        async fn entered(&mut self) {
            finite(&mut self.entered).await.expect("operation entered");
        }

        fn release(self) {
            self.release.send(()).expect("operation still pending");
        }
    }

    impl OperationControl {
        async fn complete(&self) -> anyhow::Result<()> {
            let pending = self.pending.borrow_mut().take();
            if let Some(pending) = pending {
                pending.entered.send(()).expect("completion gate observed");
                pending.release.await.expect("completion gate released");
            }
            anyhow::ensure!(self.healthy.get(), "capture service unavailable");
            Ok(())
        }

        fn hold(&self) -> CompletionGate {
            let (entered, arrival) = oneshot::channel();
            let (release, completion) = oneshot::channel();
            assert!(self.pending.borrow().is_none());
            *self.pending.borrow_mut() = Some(PendingOperation {
                entered,
                release: completion,
            });
            CompletionGate {
                entered: arrival,
                release,
            }
        }

        fn new() -> Self {
            Self {
                healthy: Cell::new(true),
                pending: RefCell::new(None),
            }
        }
    }

    impl SimulatedCaptures {
        fn control(&self, operation: StartupOperation) -> &OperationControl {
            match operation {
                StartupOperation::Configure => &self.configure,
                StartupOperation::Create => &self.create,
                StartupOperation::Start => &self.start,
            }
        }

        fn new() -> Rc<Self> {
            Rc::new(Self {
                configure: OperationControl::new(),
                create: OperationControl::new(),
                start: OperationControl::new(),
                sessions: RefCell::new(BTreeMap::new()),
            })
        }

        fn session(&self, identity: usize) -> Rc<RefCell<SessionState>> {
            self.sessions
                .borrow()
                .get(&identity)
                .expect("created session")
                .clone()
        }
    }

    #[async_trait(?Send)]
    impl Capture for SimulatedCapture {
        fn is_running(&self) -> bool {
            self.state.borrow().running
        }

        async fn start(&mut self) -> anyhow::Result<()> {
            self.service.start.complete().await?;
            anyhow::ensure!(
                self.state.borrow().configuration.is_some(),
                "cannot start an unconfigured session"
            );
            self.state.borrow_mut().running = true;
            Ok(())
        }

        async fn stop(&mut self) -> anyhow::Result<()> {
            self.state.borrow_mut().running = false;
            Ok(())
        }

        async fn update_configuration(
            &mut self,
            source: Dimension<Logical>,
            scale: f64,
        ) -> anyhow::Result<()> {
            self.service.configure.complete().await?;
            self.state.borrow_mut().configuration = Some(CaptureSettings { source, scale });
            Ok(())
        }
    }

    #[async_trait(?Send)]
    impl CreateCapture for Rc<SimulatedCaptures> {
        async fn create(&self, window: WindowHandle) -> anyhow::Result<Option<CaptureSession>> {
            self.create.complete().await?;
            let state = Rc::new(RefCell::new(SessionState {
                window,
                configuration: None,
                running: false,
            }));
            let mut sessions = self.sessions.borrow_mut();
            let identity = sessions.last_key_value().map_or(1, |(key, _)| key + 1);
            sessions.insert(identity, state.clone());
            Ok(Some(CaptureSession {
                capture: Box::new(SimulatedCapture {
                    service: self.clone(),
                    state,
                }),
                frames: futures::stream::pending().boxed_local(),
            }))
        }
    }

    fn assert_configured(state: &SessionState, window: WindowHandle, settings: CaptureSettings) {
        assert_eq!(state.window, window);
        let configured = state.configuration.expect("applied capture configuration");
        assert_eq!(configured.source, settings.source);
        assert_eq!(configured.scale, settings.scale);
    }

    async fn assert_failure_requires_stimulus(operation: StartupOperation, recovery: Recovery) {
        let service = SimulatedCaptures::new();
        let control = service.control(operation);
        control.healthy.set(false);
        let mut gate = control.hold();
        let window = WindowHandle::new(41);
        let original = settings(3.5, 200.0, 1.0);
        let driver = launch(&service, window, original);
        gate.entered().await;
        gate.release();
        schedule().await;
        assert_startup_failed(&service, operation, window, original);
        control.healthy.set(true);
        driver.stream.on_frame(original);
        schedule().await;
        assert_startup_failed(&service, operation, window, original);
        let expected = match recovery {
            Recovery::ChangedSettings => {
                let changed = settings(13.25, 340.5, 2.0);
                driver.stream.on_frame(changed);
                changed
            }
            Recovery::Explicit => {
                driver.stream.request_recovery();
                schedule().await;
                assert_startup_failed(&service, operation, window, original);
                driver.stream.on_frame(original);
                original
            }
        };
        schedule().await;
        let session = service.session(1);
        assert_configured(&session.borrow(), window, expected);
        assert!(session.borrow().running);
        drop(driver.stream);
        finite(driver.task).await.expect("capture driver finished");
        assert!(!session.borrow().running);
    }

    async fn assert_retirement(operation: StartupOperation, healthy: bool) {
        let service = SimulatedCaptures::new();
        let control = service.control(operation);
        control.healthy.set(healthy);
        let mut gate = control.hold();
        let window = WindowHandle::new(42);
        let original = settings(7.0, 180.0, 1.5);
        let driver = launch(&service, window, original);
        gate.entered().await;
        drop(driver.stream);
        gate.release();
        finite(driver.task).await.expect("retired driver finished");
        if matches!(operation, StartupOperation::Create) && !healthy {
            assert!(service.sessions.borrow().is_empty());
        } else {
            let session = service.session(1);
            let state = session.borrow();
            assert_eq!(state.window, window);
            assert!(!state.running);
            if matches!(operation, StartupOperation::Create)
                || (matches!(operation, StartupOperation::Configure) && !healthy)
            {
                assert!(state.configuration.is_none());
            } else {
                assert_configured(&state, window, original);
            }
        }
    }

    fn assert_startup_failed(
        service: &SimulatedCaptures,
        operation: StartupOperation,
        window: WindowHandle,
        original: CaptureSettings,
    ) {
        match operation {
            StartupOperation::Create => assert!(service.sessions.borrow().is_empty()),
            StartupOperation::Configure | StartupOperation::Start => {
                let session = service.session(1);
                let state = session.borrow();
                assert_eq!(state.window, window);
                assert!(!state.running);
                if matches!(operation, StartupOperation::Configure) {
                    assert!(state.configuration.is_none());
                } else {
                    assert_configured(&state, window, original);
                }
            }
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn configure_failure_recovers_only_after_changed_settings() {
        LocalSet::new()
            .run_until(assert_failure_requires_stimulus(
                StartupOperation::Configure,
                Recovery::ChangedSettings,
            ))
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn configure_failure_recovers_only_after_explicit_request_and_frame() {
        LocalSet::new()
            .run_until(assert_failure_requires_stimulus(
                StartupOperation::Configure,
                Recovery::Explicit,
            ))
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn create_failure_recovers_only_after_changed_settings() {
        LocalSet::new()
            .run_until(assert_failure_requires_stimulus(
                StartupOperation::Create,
                Recovery::ChangedSettings,
            ))
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn create_failure_recovers_only_after_explicit_request_and_frame() {
        LocalSet::new()
            .run_until(assert_failure_requires_stimulus(
                StartupOperation::Create,
                Recovery::Explicit,
            ))
            .await;
    }

    async fn finite<T>(future: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(1), future)
            .await
            .expect("capture operation completed within virtual deadline")
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn initial_source_starts_a_configured_session() {
        LocalSet::new()
            .run_until(async {
                let service = SimulatedCaptures::new();
                let window = WindowHandle::new(11);
                let original = settings(5.25, 240.5, 2.0);
                let driver = launch(&service, window, original);
                schedule().await;
                let session = service.session(1);
                assert_configured(&session.borrow(), window, original);
                assert!(session.borrow().running);
                drop(driver.stream);
                finite(driver.task).await.expect("capture driver finished");
                assert!(!session.borrow().running);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn latest_source_and_scale_replace_held_configuration() {
        LocalSet::new()
            .run_until(async {
                let service = SimulatedCaptures::new();
                let mut gate = service.configure.hold();
                let window = WindowHandle::new(12);
                let driver = launch(&service, window, settings(0.0, 100.0, 1.0));
                gate.entered().await;
                let session = service.session(1);
                assert!(session.borrow().configuration.is_none());
                assert!(!session.borrow().running);
                driver.stream.on_frame(settings(8.0, 300.0, 1.5));
                let latest = settings(15.5, 420.25, 2.0);
                driver.stream.on_frame(latest);
                gate.release();
                schedule().await;
                assert_configured(&session.borrow(), window, latest);
                assert!(session.borrow().running);
                drop(driver.stream);
                finite(driver.task).await.expect("capture driver finished");
                assert!(!session.borrow().running);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn latest_source_and_scale_survive_held_creation() {
        LocalSet::new()
            .run_until(async {
                let service = SimulatedCaptures::new();
                let mut gate = service.create.hold();
                let window = WindowHandle::new(13);
                let driver = launch(&service, window, settings(0.0, 100.0, 1.0));
                gate.entered().await;
                assert!(service.sessions.borrow().is_empty());
                driver.stream.on_frame(settings(8.0, 300.0, 1.5));
                let latest = settings(15.5, 420.25, 2.0);
                driver.stream.on_frame(latest);
                gate.release();
                schedule().await;
                let session = service.session(1);
                assert_configured(&session.borrow(), window, latest);
                assert!(session.borrow().running);
                drop(driver.stream);
                finite(driver.task).await.expect("capture driver finished");
                assert!(!session.borrow().running);
            })
            .await;
    }

    fn launch(
        service: &Rc<SimulatedCaptures>,
        window: WindowHandle,
        settings: CaptureSettings,
    ) -> Driver {
        let (sender, mut receiver) = EventSender::channel();
        let handle = CaptureHandle::new(sender);
        launch_with_handle(&handle, &mut receiver, service, window, settings)
    }

    fn launch_with_handle(
        handle: &CaptureHandle,
        receiver: &mut tokio::sync::mpsc::UnboundedReceiver<CaptureRequest>,
        service: &Rc<SimulatedCaptures>,
        window: WindowHandle,
        settings: CaptureSettings,
    ) -> Driver {
        let stream = handle.start_stream(window, settings);
        let request = receiver.try_recv().expect("capture creation request");
        let target = request.target;
        let (stop_sender, requested) = tokio::sync::watch::channel(false);
        let task = tokio::task::spawn_local(run_capture(
            request,
            Rc::new(service.clone()),
            OwnerStop { requested },
            |_, _| {
                panic!("headless capture has no native surfaces");
            },
        ));
        Driver {
            stream,
            target,
            task,
            _stop: stop_sender,
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn old_delayed_creation_cannot_change_running_replacement() {
        LocalSet::new()
            .run_until(async {
                let service = SimulatedCaptures::new();
                let (sender, mut receiver) = EventSender::channel();
                let handle = CaptureHandle::new(sender);
                let mut gate = service.create.hold();
                let window = WindowHandle::new(21);
                let old = launch_with_handle(
                    &handle,
                    &mut receiver,
                    &service,
                    window,
                    settings(0.0, 100.0, 1.0),
                );
                gate.entered().await;
                drop(old.stream);
                let latest = settings(25.0, 360.0, 2.0);
                let replacement =
                    launch_with_handle(&handle, &mut receiver, &service, window, latest);
                schedule().await;
                let current = service.session(1);
                assert_configured(&current.borrow(), window, latest);
                assert!(current.borrow().running);
                gate.release();
                finite(old.task).await.expect("retired creation finished");
                let retired = service.session(2);
                assert_eq!(retired.borrow().window, window);
                assert!(retired.borrow().configuration.is_none());
                assert!(!retired.borrow().running);
                assert_configured(&current.borrow(), window, latest);
                assert!(current.borrow().running);
                drop(replacement.stream);
                finite(replacement.task)
                    .await
                    .expect("replacement driver finished");
                assert!(!current.borrow().running);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn retired_target_cannot_overwrite_replacement_content() {
        LocalSet::new()
            .run_until(async {
                let service = SimulatedCaptures::new();
                let (sender, mut receiver) = EventSender::channel();
                let handle = CaptureHandle::new(sender);
                let window = WindowHandle::new(22);
                let original = settings(0.0, 100.0, 1.0);
                let old = launch_with_handle(&handle, &mut receiver, &service, window, original);
                schedule().await;
                assert!(service.session(1).borrow().running);
                let mut content = BTreeMap::new();
                old.stream.deliver(&old.target, |window| {
                    content.insert(window, "old image");
                });
                assert_eq!(content.get(&window), Some(&"old image"));
                drop(old.stream);
                let replacement =
                    launch_with_handle(&handle, &mut receiver, &service, window, original);
                schedule().await;
                assert!(service.session(2).borrow().running);
                replacement.stream.deliver(&replacement.target, |window| {
                    content.insert(window, "replacement image");
                });
                assert_eq!(content.get(&window), Some(&"replacement image"));
                replacement.stream.deliver(&old.target, |window| {
                    content.insert(window, "late old image");
                });
                assert_eq!(content.get(&window), Some(&"replacement image"));
                finite(old.task).await.expect("retired driver finished");
                drop(replacement.stream);
                finite(replacement.task)
                    .await
                    .expect("replacement driver finished");
                assert!(!service.session(1).borrow().running);
                assert!(!service.session(2).borrow().running);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn retirement_during_configuration_ends_inactive_on_success_or_error() {
        LocalSet::new()
            .run_until(async {
                for healthy in [true, false] {
                    assert_retirement(StartupOperation::Configure, healthy).await;
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn retirement_during_creation_ends_inactive_on_success_or_error() {
        LocalSet::new()
            .run_until(async {
                for healthy in [true, false] {
                    assert_retirement(StartupOperation::Create, healthy).await;
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn retirement_during_start_ends_inactive_on_success_or_error() {
        LocalSet::new()
            .run_until(async {
                for healthy in [true, false] {
                    assert_retirement(StartupOperation::Start, healthy).await;
                }
            })
            .await;
    }

    async fn schedule() {
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
    }

    fn settings(x: f64, width: f64, scale: f64) -> CaptureSettings {
        CaptureSettings {
            source: Dimension::new(
                FractionalCoordinate::new(x),
                FractionalCoordinate::new(9.75),
                FractionalLength::new(width),
                FractionalLength::new(80.5),
            ),
            scale,
        }
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn start_failure_recovers_only_after_changed_settings() {
        LocalSet::new()
            .run_until(assert_failure_requires_stimulus(
                StartupOperation::Start,
                Recovery::ChangedSettings,
            ))
            .await;
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn start_failure_recovers_only_after_explicit_request_and_frame() {
        LocalSet::new()
            .run_until(assert_failure_requires_stimulus(
                StartupOperation::Start,
                Recovery::Explicit,
            ))
            .await;
    }
}
