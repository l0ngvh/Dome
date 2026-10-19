//! Shared test harness for running real Dome with controlled inputs.
//!
//! Gated behind `#[cfg(any(test, feature = "test-harness"))]`. Platform
//! harnesses use [`TestOwner`] on their existing paused local executor.
//! [`TestEffects`] provides in-memory sources and controlled completions
//! without filesystem or process access.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use futures::future::LocalBoxFuture;
use futures::{Stream, StreamExt};

use crate::config::lua::PlatformOperations;
use crate::config::{Keystroke, LogLevel};
use crate::{
    CoreHandle, Dome, DomeUpdate, KeymapEffects, MonitorHandle, ReportedMonitor, UnitKind,
};

/// Runs real [`Dome`] on a caller-provided paused current-thread executor and
/// LocalSet. Subscribe before [`start`](TestOwner::start). Neither this type
/// nor [`TestEffects`] exposes Hub.
pub struct TestOwner<U: UnitKind> {
    initialized: Option<Dome<U>>,
    handle: CoreHandle<U>,
    observer: Pin<Box<dyn Stream<Item = DomeUpdate<U>> + Send>>,
    running: Option<tokio::task::JoinHandle<()>>,
    effects: Rc<RefCell<TestEffects>>,
    keymaps: Rc<RefCell<RecordingKeymap>>,
    advanced: bool,
}

impl<U: UnitKind> TestOwner<U> {
    /// Construct a real Dome with in-memory effects and a recording keymap.
    ///
    /// The caller supplies file content through [`TestEffects::files`] before
    /// construction. Missing config or layout files trigger the production
    /// fallback to defaults.
    pub async fn new(
        config_path: String,
        layout_path: String,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
        effects: Rc<RefCell<TestEffects>>,
    ) -> anyhow::Result<Self> {
        let keymaps = Rc::new(RefCell::new(RecordingKeymap::default()));
        let operations = TestEffects::platform_operations(effects.clone());
        let (mut dome, handle) = Dome::new(
            config_path,
            layout_path,
            monitors,
            primary,
            operations,
            Box::new(keymaps.clone()) as Box<dyn KeymapEffects>,
        )
        .await?;
        let observer = Box::pin(dome.subscribe());
        Ok(Self {
            initialized: Some(dome),
            handle,
            observer,
            running: None,
            effects,
            keymaps,
            advanced: false,
        })
    }

    /// Create an additional subscription. Must be called before [`start`](Self::start).
    pub fn subscribe(&mut self) -> Pin<Box<dyn Stream<Item = DomeUpdate<U>> + Send>> {
        let dome = self
            .initialized
            .as_mut()
            .expect("subscribe must be called before start");
        Box::pin(dome.subscribe())
    }

    /// Disconnect the harness observer to exercise the owner's required-subscriber path.
    pub fn disconnect_observer(&mut self) {
        self.observer = Box::pin(futures::stream::empty());
    }

    /// Spawn [`Dome::run`] and consume the immediate initial publication.
    ///
    /// Only actual consumers should subscribe before this call. The returned
    /// update is the initial publication produced before any input.
    pub async fn start(&mut self) -> DomeUpdate<U> {
        let dome = self
            .initialized
            .take()
            .expect("start may only be called once");
        self.running = Some(tokio::task::spawn_local(dome.run()));
        self.observer
            .next()
            .await
            .expect("Core stopped before initial publication")
    }

    /// Clone the [`CoreHandle`] for submitting input.
    pub fn handle(&self) -> CoreHandle<U> {
        self.handle.clone()
    }

    /// Collect publications from one processing cycle.
    ///
    /// Returns one update ordinarily. After [`advance`](Self::advance), returns
    /// two ordered updates: the first from the advanced clock tick and the
    /// second from subsequent runnable work. Each update corresponds to one
    /// subscription batch boundary.
    pub async fn step(&mut self) -> Vec<DomeUpdate<U>> {
        let expected = if self.advanced { 2 } else { 1 };
        self.advanced = false;
        let mut updates = Vec::with_capacity(expected);
        for _ in 0..expected {
            let update = self
                .observer
                .next()
                .await
                .expect("Core stopped unexpectedly during step");
            updates.push(update);
        }
        updates
    }

    /// Advance virtual time. The next [`step`](Self::step) returns two updates.
    ///
    /// Advances require an intervening step.
    pub async fn advance(&mut self, duration: Duration) {
        assert!(!self.advanced, "advances require an intervening step");
        tokio::time::advance(duration).await;
        self.advanced = true;
    }

    /// Wait for the run task to complete after stop or subscriber closure.
    pub async fn finish(&mut self) {
        if let Some(running) = self.running.take() {
            running.await.unwrap();
        }
    }

    /// Request stop and wait for completion.
    pub async fn stop(&mut self) {
        self.handle.request_stop();
        self.finish().await;
    }

    pub fn effects(&self) -> &Rc<RefCell<TestEffects>> {
        &self.effects
    }

    pub fn keymaps(&self) -> &Rc<RefCell<RecordingKeymap>> {
        &self.keymaps
    }
}

impl<U: UnitKind> Drop for TestOwner<U> {
    fn drop(&mut self) {
        // Abort the run task. The enclosing LocalSet drops remaining futures
        // before its runtime.
        if let Some(running) = self.running.take() {
            running.abort();
        }
    }
}

/// Ordered record of a configuration callback during reload.
#[derive(Debug)]
pub enum ConfigurationEffect {
    SetLogLevel(LogLevel),
    SyncLoginItem(bool),
}

/// In-memory sources, controlled completions and observable submissions for
/// [`PlatformOperations`]. Save uses production
/// [`crate::core::export::render_layout`] and retains the rendered text.
#[derive(Default)]
pub struct TestEffects {
    /// In-memory file content keyed by path. [`PlatformOperations::read_file`]
    /// returns a clone; a missing key produces [`std::io::ErrorKind::NotFound`].
    pub files: HashMap<String, String>,
    /// Paths submitted to `read_file`, in call order.
    pub file_reads: Vec<String>,
    /// Commands submitted to `execute`, in call order.
    pub executed: Vec<String>,
    /// Environments submitted to `execute`, in call order.
    pub execute_environments: Vec<HashMap<String, String>>,
    /// Pre-loaded execute results. When empty, a ready default success is used.
    pub execute_results:
        VecDeque<futures::channel::oneshot::Receiver<anyhow::Result<std::process::Output>>>,
    /// Called synchronously when `execute` fires, before the result future.
    /// Useful for injecting CoreHandle input from within a Lua binding.
    pub on_execute: Option<Box<dyn FnMut()>>,
    /// Commands submitted to `launch_completion`, in call order.
    pub launched: Vec<String>,
    /// Environments submitted to `launch_completion`, in call order.
    pub launch_environments: Vec<HashMap<String, String>>,
    /// Pre-loaded launch completions. When empty, a ready `Ok(())` is used.
    pub launch_completions: VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    /// Rendered layout text from each `save_layout` call, produced by
    /// [`crate::core::export::render_layout`].
    pub saved_layouts: Vec<String>,
    /// Pre-loaded save completions. When empty, a ready `Ok(())` is used.
    pub save_completions: VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    /// Ordered configuration effects from reload.
    pub configuration_effects: Vec<ConfigurationEffect>,
    /// Whether `exit` was called.
    pub exited: bool,
}

impl TestEffects {
    /// Build [`PlatformOperations`] backed by shared in-memory state.
    pub fn platform_operations(effects: Rc<RefCell<Self>>) -> PlatformOperations {
        let read = effects.clone();
        let save = effects.clone();
        let exec = effects.clone();
        let launch = effects.clone();
        let log = effects.clone();
        let login = effects.clone();
        let exit = effects.clone();
        PlatformOperations {
            read_file: Box::new(move |path| {
                let effects = read.clone();
                Box::pin(async move {
                    let mut e = effects.borrow_mut();
                    e.file_reads.push(path.clone());
                    e.files.get(&path).cloned().ok_or_else(|| {
                        anyhow::Error::new(std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            format!("test file not found: {path}"),
                        ))
                    })
                })
            }),
            save_layout: Box::new(move |_path, layouts| {
                let effects = save.clone();
                Box::pin(async move {
                    let rendered = super::export::render_layout(&layouts);
                    let completion = {
                        let mut e = effects.borrow_mut();
                        e.saved_layouts.push(rendered);
                        e.save_completions.pop_front()
                    };
                    match completion {
                        Some(completion) => completion.await,
                        None => Ok(()),
                    }
                })
            }),
            execute: Box::new(move |command, environment| {
                let mut e = exec.borrow_mut();
                e.executed.push(command.to_string());
                e.execute_environments.push(environment.clone());
                if let Some(on_execute) = &mut e.on_execute {
                    on_execute();
                }
                if let Some(receiver) = e.execute_results.pop_front() {
                    return Box::pin(async move { receiver.await? });
                }
                let (sender, receiver) = futures::channel::oneshot::channel();
                sender
                    .send(Ok(std::process::Output {
                        status: std::process::ExitStatus::default(),
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    }))
                    .unwrap();
                Box::pin(async move { receiver.await? })
            }),
            launch_completion: Box::new(move |command, environment| {
                let mut e = launch.borrow_mut();
                e.launched.push(command.to_owned());
                e.launch_environments.push(environment.clone());
                e.launch_completions
                    .pop_front()
                    .unwrap_or_else(|| Box::pin(async { Ok(()) }))
            }),
            set_log_level: Box::new(move |level| {
                log.borrow_mut()
                    .configuration_effects
                    .push(ConfigurationEffect::SetLogLevel(level));
            }),
            sync_login_item: Box::new(move |start_at_login| {
                login
                    .borrow_mut()
                    .configuration_effects
                    .push(ConfigurationEffect::SyncLoginItem(start_at_login));
            }),
            exit: Box::new(move || {
                exit.borrow_mut().exited = true;
            }),
        }
    }

    /// Create a held execute result. The returned sender controls when the
    /// execute future completes. Push it before triggering the execute call.
    pub fn hold_execute(
        &mut self,
    ) -> futures::channel::oneshot::Sender<anyhow::Result<std::process::Output>> {
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.execute_results.push_back(receiver);
        sender
    }
}

/// Records keymap publications and mode switches for test assertions.
#[derive(Default)]
pub struct RecordingKeymap {
    /// Mode switches in call order.
    pub switched: Vec<String>,
    /// Current bound keystrokes by mode.
    pub bound: HashMap<String, HashSet<Keystroke>>,
    /// Number of `update_keymaps` calls.
    pub publications: usize,
}

impl RecordingKeymap {
    /// Sorted `"mode keystroke"` pairs from the current bound keymaps.
    pub fn published(&self) -> Vec<String> {
        let mut published: Vec<String> = self
            .bound
            .iter()
            .flat_map(|(mode, bindings)| {
                bindings
                    .iter()
                    .map(move |keystroke| format!("{mode} {keystroke}"))
            })
            .collect();
        published.sort();
        published
    }
}

impl KeymapEffects for Rc<RefCell<RecordingKeymap>> {
    fn switch_mode(&mut self, name: &str) {
        self.borrow_mut().switched.push(name.to_string());
    }
    fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>) {
        let mut keymap = self.borrow_mut();
        keymap.bound = keymaps;
        keymap.publications += 1;
    }
}
