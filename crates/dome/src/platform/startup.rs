use tokio::sync::mpsc::UnboundedReceiver;

pub(super) enum BackgroundCommand {
    Stop,
    Panicked,
}

#[derive(Clone)]
pub(crate) struct OwnerStop {
    pub requested: tokio::sync::watch::Receiver<bool>,
}

impl OwnerStop {
    pub fn is_stop_requested(&self) -> bool {
        *self.requested.borrow()
    }

    pub async fn wait(&mut self) {
        while !self.is_stop_requested() {
            if self.requested.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

pub(super) struct OwnerThreads {
    pub stop: tokio::sync::watch::Sender<bool>,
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
    pub fn complete(&self) -> anyhow::Result<()> {
        self.ready
            .send(())
            .map_err(|_| anyhow::anyhow!("startup receiver closed"))
    }

    pub fn processing_started(&self) -> impl std::future::Future<Output = bool> + 'static + use<> {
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

    pub async fn wait_for_run(self) -> anyhow::Result<()> {
        self.complete()?;
        self.processing_started().await;
        Ok(())
    }
}

impl OwnerThreads {
    pub fn new() -> Self {
        let (stop, _) = tokio::sync::watch::channel(false);
        Self {
            stop,
            threads: Vec::new(),
            core: None,
            readiness: Vec::new(),
            processing: tokio::sync::watch::channel(false).0,
        }
    }

    pub fn readiness(&mut self, name: &str) -> OwnerReady {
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

    pub fn wait_ready(&mut self) -> anyhow::Result<()> {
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

    pub fn start_processing(&self) {
        self.processing.send_replace(true);
    }

    pub fn spawn(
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

    pub fn spawn_core(
        &mut self,
        run: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    ) -> anyhow::Result<()> {
        assert!(self.core.is_none(), "Core already started");
        self.spawn("dome", run)?;
        self.core = Some(self.threads.pop().expect("Core just started").1);
        Ok(())
    }

    pub fn request_stop(&self) {
        self.stop.send_replace(true);
    }

    pub fn join(&mut self) -> anyhow::Result<()> {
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

    pub fn join_independent(&mut self, mut pump: impl FnMut()) -> anyhow::Result<()> {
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

    #[tokio::test(flavor = "current_thread")]
    async fn stop_command_subscriber_loss_or_owner_failure_wakes_waiter_while_core_is_stalled() {
        for stop_source in 0..5 {
            let mut owners = OwnerThreads::new();
            let (commands, receiver) = unbounded_channel();
            let (wake, woken) = std::sync::mpsc::channel();
            let stop = owners.stop.clone();
            owners
                .spawn("synthetic-stop-wake", move || {
                    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
                    let result = runtime.block_on(wait_for_stop(receiver, &stop));
                    wake.send(()).unwrap();
                    result
                })
                .unwrap();
            let (release, stalled) = std::sync::mpsc::channel();
            let (entered, running) = std::sync::mpsc::channel();
            owners
                .spawn_core(move || {
                    entered.send(()).unwrap();
                    stalled.recv().unwrap();
                    Ok(())
                })
                .unwrap();
            let timeout = std::time::Duration::from_secs(2);
            running.recv_timeout(timeout).unwrap();
            if stop_source == 0 {
                commands.send(BackgroundCommand::Stop).unwrap();
            } else if stop_source == 4 {
                owners
                    .spawn("failed-owner", || Err(anyhow::anyhow!("owner failed")))
                    .unwrap();
            } else {
                owners
                    .spawn("required-subscriber", move || {
                        use crate::platform::keymap::{KeymapPublisher, KeymapView};
                        use dome_core::{
                            Dome, Logical, MonitorHandle, PixelRect, PlatformOperations,
                            ReportedMonitor,
                        };
                        use futures::StreamExt;
                        let runtime = tokio::runtime::Builder::new_current_thread()
                            .enable_time()
                            .build()?;
                        runtime.block_on(tokio::task::LocalSet::new().run_until(async {
                            let (keymaps, _keymap_receiver) = std::sync::mpsc::channel();
                            let (mut core, handle) = Dome::<Logical>::new(
                                "stop-test.lua".to_owned(),
                                "unused.json".to_owned(),
                                vec![ReportedMonitor {
                                    handle: MonitorHandle::new(1),
                                    device_name: "screen".to_owned(),
                                    bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
                                    work_area: PixelRect::new(0, 20, 1200, 780),
                                    scale: Some(1.0),
                                    cg_display_id: None,
                                    gdi_device: None,
                                }],
                                MonitorHandle::new(1),
                                PlatformOperations {
                                    read_file: Box::new(|path| {
                                        Box::pin(async move {
                                            if path.ends_with(".lua") {
                                                Ok("return {}".to_owned())
                                            } else {
                                                Err(std::io::Error::from(
                                                    std::io::ErrorKind::NotFound,
                                                )
                                                .into())
                                            }
                                        })
                                    }),
                                    save_layout: Box::new(|_, _| panic!("unexpected save")),
                                    execute: Box::new(|_, _| panic!("unexpected execute")),
                                    launch_completion: Box::new(|_, _| panic!("unexpected launch")),
                                    set_log_level: Box::new(|_| {}),
                                    sync_login_item: Box::new(|_| {}),
                                    exit: Box::new(|| panic!("unexpected exit")),
                                },
                                Box::new(KeymapPublisher::new(KeymapView::new(), keymaps)),
                            )
                            .await?;
                            let mut subscriptions = (0..3)
                                .map(|_| Some(core.subscribe().boxed()))
                                .collect::<Vec<_>>();
                            subscriptions[stop_source - 1].take();
                            tokio::time::timeout(std::time::Duration::from_secs(1), core.run())
                                .await?;
                            drop(handle);
                            drop(subscriptions);
                            Ok(())
                        }))
                    })
                    .unwrap();
            }
            woken.recv_timeout(timeout).unwrap();
            assert!(owners.stop.borrow().to_owned());
            release.send(()).unwrap();
            let joined = owners.join();
            if stop_source == 4 {
                assert!(
                    joined
                        .unwrap_err()
                        .to_string()
                        .contains("failed-owner: owner failed")
                );
            } else {
                joined.unwrap();
            }
        }
    }

    #[test]
    fn independent_join_returns_while_core_is_blocked() {
        let mut owners = OwnerThreads::new();
        let (release, released) = std::sync::mpsc::channel();
        let (entered, running) = std::sync::mpsc::channel();
        owners
            .spawn_core(move || {
                entered.send(()).unwrap();
                released.recv().unwrap();
                Ok(())
            })
            .unwrap();
        let mut stopped = OwnerStop {
            requested: owners.stop.subscribe(),
        };
        owners
            .spawn("stop-waiter", move || {
                let runtime = tokio::runtime::Builder::new_current_thread().build()?;
                runtime.block_on(stopped.wait());
                Ok(())
            })
            .unwrap();
        running
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        owners.join_independent(std::thread::yield_now).unwrap();
        release.send(()).unwrap();
        owners.join().unwrap();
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
        let (stop_sender, requested) = tokio::sync::watch::channel(false);
        let mut stop = OwnerStop { requested };
        assert!(!stop.is_stop_requested());
        drop(stop_sender);
        assert!(!stop.is_stop_requested());
        let result = tokio::time::timeout(std::time::Duration::from_millis(50), stop.wait()).await;
        assert!(
            result.is_err(),
            "wait() resolved on sender loss while false"
        );
    }

    #[test]
    fn owner_termination_latches_stop_for_other_subscribers() {
        let mut owners = OwnerThreads::new();
        let stopped = OwnerStop {
            requested: owners.stop.subscribe(),
        };
        assert!(!stopped.is_stop_requested());
        owners.spawn("exits-normally", || Ok(())).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(stopped.is_stop_requested());
        owners.join().unwrap();
    }

    #[test]
    fn owner_panic_latches_stop_for_other_subscribers() {
        let mut owners = OwnerThreads::new();
        let stopped = OwnerStop {
            requested: owners.stop.subscribe(),
        };
        owners
            .spawn("panics", || panic!("deliberate panic"))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(stopped.is_stop_requested());
        let error = owners.join().unwrap_err();
        assert!(
            error.to_string().contains("panics: owner panicked"),
            "unexpected: {error}"
        );
    }
}
