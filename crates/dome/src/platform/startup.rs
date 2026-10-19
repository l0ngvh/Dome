use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Clone)]
pub(crate) struct OwnerStop {
    pub(crate) requested: tokio::sync::watch::Receiver<bool>,
}

impl OwnerStop {
    pub(super) fn is_stop_requested(&self) -> bool {
        *self.requested.borrow()
    }

    pub(super) async fn wait(&mut self) {
        while !self.is_stop_requested() {
            if self.requested.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

pub(super) enum BackgroundCommand {
    Stop,
    Panicked,
}

pub(super) struct OwnerThreads {
    pub(super) stop: tokio::sync::watch::Sender<bool>,
    threads: Vec<(String, std::thread::JoinHandle<anyhow::Result<()>>)>,
    core: Option<std::thread::JoinHandle<anyhow::Result<()>>>,
    readiness: Vec<(String, std::sync::mpsc::Receiver<()>)>,
    processing: tokio::sync::watch::Sender<bool>,
}

pub(in crate::platform) struct OwnerReady {
    ready: std::sync::mpsc::Sender<()>,
    processing: tokio::sync::watch::Receiver<bool>,
    stop: OwnerStop,
}

impl OwnerReady {
    pub(super) fn complete(&self) -> anyhow::Result<()> {
        self.ready
            .send(())
            .map_err(|_| anyhow::anyhow!("startup receiver closed"))
    }

    pub(super) fn processing_started(
        &self,
    ) -> impl std::future::Future<Output = bool> + 'static + use<> {
        let mut processing = self.processing.clone();
        let mut stop = self.stop.clone();
        async move {
            loop {
                if stop.is_stop_requested() {
                    return false;
                }
                if *processing.borrow() {
                    return true;
                }
                tokio::select! {
                    () = stop.wait() => return false,
                    result = processing.changed() => {
                        if result.is_err() { return false; }
                    }
                }
            }
        }
    }

    pub(super) async fn wait_for_run(self) -> anyhow::Result<()> {
        self.complete()?;
        self.processing_started().await;
        Ok(())
    }
}

impl OwnerThreads {
    pub(super) fn new() -> Self {
        let (stop, _) = tokio::sync::watch::channel(false);
        Self {
            stop,
            threads: Vec::new(),
            core: None,
            readiness: Vec::new(),
            processing: tokio::sync::watch::channel(false).0,
        }
    }

    pub(super) fn readiness(&mut self, name: &str) -> OwnerReady {
        let (ready, receiver) = std::sync::mpsc::channel();
        self.readiness.push((name.to_owned(), receiver));
        OwnerReady {
            ready,
            processing: self.processing.subscribe(),
            stop: OwnerStop {
                requested: self.stop.subscribe(),
            },
        }
    }

    pub(super) fn wait_ready(&mut self) -> anyhow::Result<()> {
        for (name, receiver) in self.readiness.drain(..) {
            loop {
                anyhow::ensure!(
                    !*self.stop.borrow(),
                    "owner stopped during {name} initialization"
                );
                match receiver.recv_timeout(std::time::Duration::from_millis(10)) {
                    Ok(()) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(error) => anyhow::bail!("{name} initialization failed: {error}"),
                }
            }
        }
        anyhow::ensure!(!*self.stop.borrow(), "owner stopped during initialization");
        Ok(())
    }

    pub(super) fn start_processing(&self) {
        self.processing.send_replace(true);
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
                        Err(anyhow::anyhow!("owner panicked: {message}"))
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
                Err(_) => failures.push("Core owner boundary panicked".to_owned()),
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
                Err(_) => failures.push(format!("{name}: owner boundary panicked")),
            }
        }
        anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    }
}

impl Drop for OwnerThreads {
    fn drop(&mut self) {
        if let Err(error) = self.join() {
            tracing::error!(%error, "Owner cleanup failed");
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
    mut commands: UnboundedReceiver<BackgroundCommand>,
    stop_sender: &tokio::sync::watch::Sender<bool>,
) -> anyhow::Result<()> {
    let mut stop = OwnerStop {
        requested: stop_sender.subscribe(),
    };
    let command = tokio::select! {
        biased;
        command = commands.recv() => command,
        () = stop.wait() => None,
    };
    stop_sender.send_replace(true);
    anyhow::ensure!(
        !matches!(command, Some(BackgroundCommand::Panicked)),
        "Dome task panicked"
    );
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn receive_prefix<T>(
    receiver: &mut UnboundedReceiver<T>,
) -> impl Iterator<Item = T> + '_ {
    (0..receiver.len()).map_while(move |_| receiver.try_recv().ok())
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn native_prefix_excludes_appends() {
        let (sender, mut receiver) = unbounded_channel();
        sender.send(1).unwrap();
        sender.send(2).unwrap();
        let mut prefix = receive_prefix(&mut receiver);
        assert_eq!(prefix.next(), Some(1));
        sender.send(3).unwrap();
        assert_eq!(prefix.collect::<Vec<_>>(), [2]);
        assert_eq!(receiver.try_recv().unwrap(), 3);
    }

    #[test]
    fn stop_true_remains_latched_across_subsequent_polls() {
        let (stop_sender, requested) = tokio::sync::watch::channel(false);
        let stop = OwnerStop {
            requested: requested.clone(),
        };
        assert!(!stop.is_stop_requested());
        stop_sender.send_replace(true);
        assert!(stop.is_stop_requested());
        assert!(stop.is_stop_requested());
        let second = OwnerStop {
            requested: stop_sender.subscribe(),
        };
        assert!(second.is_stop_requested());
        drop(stop_sender);
        assert!(stop.is_stop_requested());
        assert!(second.is_stop_requested());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn sender_loss_while_false_is_not_stop() {
        use std::future::Future;

        let (stop_sender, requested) = tokio::sync::watch::channel(false);
        let mut stop = OwnerStop { requested };
        assert!(!stop.is_stop_requested());
        drop(stop_sender);
        assert!(!stop.is_stop_requested());
        let mut wait = std::pin::pin!(stop.wait());
        let pending =
            std::future::poll_fn(|cx| std::task::Poll::Ready(wait.as_mut().poll(cx))).await;
        assert!(
            pending.is_pending(),
            "wait() resolved on sender loss while false"
        );
    }
}
