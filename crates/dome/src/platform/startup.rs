use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;

/// Returns once stop is requested or every stop sender is gone.
///
/// `watch::Receiver::wait_for` returns a read guard on the value. This drops it
/// before returning, so a `select!` arm can request stop while it runs.
pub(crate) async fn stop_requested(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stopped| *stopped).await;
}

pub(super) enum BackgroundCommand {
    Stop,
    Panicked,
}

pub(super) struct BackgroundThreads {
    pub(super) stop: watch::Sender<bool>,
    threads: Vec<(String, std::thread::JoinHandle<anyhow::Result<()>>)>,
    core: Option<std::thread::JoinHandle<anyhow::Result<()>>>,
    readiness: Vec<(String, std::sync::mpsc::Receiver<()>)>,
}

impl BackgroundThreads {
    pub(super) fn new() -> Self {
        let (stop, _) = watch::channel(false);
        Self {
            stop,
            threads: Vec::new(),
            core: None,
            readiness: Vec::new(),
        }
    }

    pub(super) fn readiness(&mut self, name: &str) -> std::sync::mpsc::Sender<()> {
        let (ready, receiver) = std::sync::mpsc::channel();
        self.readiness.push((name.to_owned(), receiver));
        ready
    }

    /// Waits for every readiness sender handed out since the previous call.
    pub(super) fn wait_ready(&mut self) -> anyhow::Result<()> {
        for (name, receiver) in self.readiness.drain(..) {
            loop {
                anyhow::ensure!(!*self.stop.borrow(), "stopped during {name} initialization");
                match receiver.recv_timeout(std::time::Duration::from_millis(10)) {
                    Ok(()) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(error) => anyhow::bail!("{name} initialization failed: {error}"),
                }
            }
        }
        anyhow::ensure!(!*self.stop.borrow(), "stopped during initialization");
        Ok(())
    }

    pub(super) fn spawn(
        &mut self,
        name: &str,
        run: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    ) -> anyhow::Result<()> {
        let stop = self.stop.clone();
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
                stop.send_replace(true);
                match result {
                    Ok(result) => result,
                    Err(payload) => {
                        let message = payload
                            .downcast_ref::<String>()
                            .map(String::as_str)
                            .or_else(|| payload.downcast_ref::<&str>().copied())
                            .unwrap_or("unknown panic");
                        Err(anyhow::anyhow!("thread panicked: {message}"))
                    }
                }
            })?;
        self.threads.push((name.to_owned(), thread));
        Ok(())
    }

    pub(super) fn spawn_core(
        &mut self,
        run: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    ) -> anyhow::Result<()> {
        assert!(self.core.is_none(), "Core already started");
        self.spawn("dome", run)?;
        self.core = Some(self.threads.pop().expect("Core just started").1);
        Ok(())
    }

    pub(super) fn request_stop(&self) {
        self.stop.send_replace(true);
    }

    pub(super) fn join(&mut self) -> anyhow::Result<()> {
        let mut failures = Vec::new();
        if let Err(error) = self
            .join_independent(|| std::thread::park_timeout(std::time::Duration::from_millis(10)))
        {
            failures.push(format!("{error:#}"));
        }
        if let Some(core) = self.core.take() {
            match core.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => failures.push(format!("dome: {error:#}")),
                Err(_) => failures.push("dome: thread panicked".to_owned()),
            }
        }
        anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    }

    pub(super) fn join_independent(&mut self, mut pump: impl FnMut()) -> anyhow::Result<()> {
        self.request_stop();
        let mut failures = Vec::new();
        for (name, thread) in self.threads.drain(..) {
            while !thread.is_finished() {
                pump();
            }
            match thread.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => failures.push(format!("{name}: {error:#}")),
                Err(_) => failures.push(format!("{name}: thread panicked")),
            }
        }
        anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    }
}

impl Drop for BackgroundThreads {
    fn drop(&mut self) {
        if let Err(error) = self.join() {
            tracing::error!(%error, "Background thread cleanup failed");
        }
    }
}

pub(super) async fn finish_thread_start<T, E: Into<anyhow::Error>>(
    readiness: tokio::sync::oneshot::Receiver<Result<T, E>>,
    thread: std::thread::JoinHandle<()>,
) -> anyhow::Result<(T, std::thread::JoinHandle<()>)> {
    let mut starting = StartingThread {
        readiness: Some(readiness),
        thread: Some(thread),
    };
    let ready = starting
        .readiness
        .as_mut()
        .expect("startup receiver")
        .await?
        .map_err(Into::into)?;
    Ok((ready, starting.thread.take().expect("startup thread")))
}

pub(super) async fn wait_for_stop(
    mut commands: UnboundedReceiver<tracing::instrument::Instrumented<BackgroundCommand>>,
    stop_sender: &watch::Sender<bool>,
) -> anyhow::Result<()> {
    let mut stop = stop_sender.subscribe();
    let command = tokio::select! {
        biased;
        command = commands.recv() => command,
        () = stop_requested(&mut stop) => None,
    };
    stop_sender.send_replace(true);
    anyhow::ensure!(
        !matches!(
            command
                .as_ref()
                .map(tracing::instrument::Instrumented::inner),
            Some(BackgroundCommand::Panicked)
        ),
        "Dome task panicked"
    );
    Ok(())
}

struct StartingThread<T> {
    readiness: Option<tokio::sync::oneshot::Receiver<T>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl<T> Drop for StartingThread<T> {
    fn drop(&mut self) {
        self.readiness.take();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("Native source thread panicked during startup");
        }
    }
}
