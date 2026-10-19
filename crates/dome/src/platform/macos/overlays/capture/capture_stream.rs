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
    pub(super) capture: Box<dyn Capture>,
    pub(super) frames: LocalBoxStream<'static, Retained<IOSurface>>,
}

#[async_trait(?Send)]
pub(in crate::platform::macos) trait CreateCapture {
    async fn create(&self, window_id: WindowHandle) -> anyhow::Result<Option<CaptureSession>>;
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::platform::macos::overlays) struct CaptureSettings {
    pub(in crate::platform::macos::overlays) source: Dimension<Logical>,
    pub(in crate::platform::macos::overlays) scale: f64,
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

#[async_trait(?Send)]
pub(super) trait Capture {
    fn is_running(&self) -> bool;
    async fn update_configuration(
        &mut self,
        source: Dimension<Logical>,
        scale: f64,
    ) -> anyhow::Result<()>;
    async fn start(&mut self) -> anyhow::Result<()>;
    async fn stop(&mut self) -> anyhow::Result<()>;
}

async fn run_capture(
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

enum FrameCommand {
    Stop,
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
    use futures::FutureExt;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::task::{Context, Poll};

    struct Driver {
        stream: Option<CaptureStream>,
        running: futures::future::LocalBoxFuture<'static, ()>,
        _stop: tokio::sync::watch::Sender<bool>,
    }

    struct OperationControl {
        healthy: Cell<bool>,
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

    impl Driver {
        fn poll_once(&mut self) -> Poll<()> {
            let waker = futures::task::noop_waker();
            self.running.as_mut().poll(&mut Context::from_waker(&waker))
        }

        fn stop(mut self) {
            drop(self.stream.take());
            assert_eq!(self.poll_once(), Poll::Ready(()));
        }
    }

    impl OperationControl {
        async fn complete(&self) -> anyhow::Result<()> {
            anyhow::ensure!(self.healthy.get(), "capture service unavailable");
            Ok(())
        }

        fn new() -> Self {
            Self {
                healthy: Cell::new(true),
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

    fn assert_failure_requires_stimulus(operation: StartupOperation, recovery: Recovery) {
        let service = SimulatedCaptures::new();
        service.control(operation).healthy.set(false);
        let window = WindowHandle::new(41);
        let original = settings(3.5, 200.0, 1.0);
        let mut driver = launch(&service, window, original);
        assert_eq!(driver.poll_once(), Poll::Pending);
        assert_startup_failed(&service, operation, window, original);

        service.control(operation).healthy.set(true);
        driver.stream.as_ref().unwrap().on_frame(original);
        assert_eq!(driver.poll_once(), Poll::Pending);
        assert_startup_failed(&service, operation, window, original);

        let expected = match recovery {
            Recovery::ChangedSettings => {
                let changed = settings(13.25, 340.5, 2.0);
                driver.stream.as_ref().unwrap().on_frame(changed);
                changed
            }
            Recovery::Explicit => {
                driver.stream.as_ref().unwrap().request_recovery();
                assert_eq!(driver.poll_once(), Poll::Pending);
                assert_startup_failed(&service, operation, window, original);
                driver.stream.as_ref().unwrap().on_frame(original);
                original
            }
        };
        assert_eq!(driver.poll_once(), Poll::Pending);
        let session = service.session(1);
        assert_configured(&session.borrow(), window, expected);
        assert!(session.borrow().running);
        driver.stop();
        assert!(!session.borrow().running);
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

    #[test]
    fn configure_failure_recovers_only_after_changed_settings() {
        assert_failure_requires_stimulus(StartupOperation::Configure, Recovery::ChangedSettings);
    }

    #[test]
    fn configure_failure_recovers_only_after_explicit_request_and_frame() {
        assert_failure_requires_stimulus(StartupOperation::Configure, Recovery::Explicit);
    }

    #[test]
    fn create_failure_recovers_only_after_changed_settings() {
        assert_failure_requires_stimulus(StartupOperation::Create, Recovery::ChangedSettings);
    }

    #[test]
    fn create_failure_recovers_only_after_explicit_request_and_frame() {
        assert_failure_requires_stimulus(StartupOperation::Create, Recovery::Explicit);
    }

    #[test]
    fn initial_source_starts_a_configured_session() {
        let service = SimulatedCaptures::new();
        let window = WindowHandle::new(11);
        let original = settings(5.25, 240.5, 2.0);
        let mut driver = launch(&service, window, original);
        assert_eq!(driver.poll_once(), Poll::Pending);
        let session = service.session(1);
        assert_configured(&session.borrow(), window, original);
        assert!(session.borrow().running);
        driver.stop();
        assert!(!session.borrow().running);
    }

    fn launch(
        service: &Rc<SimulatedCaptures>,
        window: WindowHandle,
        settings: CaptureSettings,
    ) -> Driver {
        let (sender, mut receiver) = EventSender::channel();
        let stream = CaptureHandle::new(sender).start_stream(window, settings);
        let request = receiver.try_recv().expect("capture creation request");
        let (stop_sender, requested) = tokio::sync::watch::channel(false);
        let running = run_capture(
            request,
            Rc::new(service.clone()),
            OwnerStop { requested },
            |_, _| {
                panic!("headless capture has no native surfaces");
            },
        )
        .boxed_local();
        Driver {
            stream: Some(stream),
            running,
            _stop: stop_sender,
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

    #[test]
    fn start_failure_recovers_only_after_changed_settings() {
        assert_failure_requires_stimulus(StartupOperation::Start, Recovery::ChangedSettings);
    }

    #[test]
    fn start_failure_recovers_only_after_explicit_request_and_frame() {
        assert_failure_requires_stimulus(StartupOperation::Start, Recovery::Explicit);
    }
}
