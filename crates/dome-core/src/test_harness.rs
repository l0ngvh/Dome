//! Compiled only for tests and for the `test-harness` feature.
//!
//! Code that uses this harness never reaches Hub, the real clock, the real
//! runtime, or real processes.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::rc::Rc;

use futures::Stream;
use futures::future::LocalBoxFuture;
use tokio::time::Instant;

use crate::config::lua::PlatformOperations;
use crate::config::{Keystroke, LogLevel};
use crate::{
    CoreHandle, Dome, DomeUpdate, KeymapEffects, MonitorHandle, ReportedMonitor, UnitKind,
};

pub struct TestOwner<U: UnitKind> {
    dome: Dome<U>,
    handle: CoreHandle<U>,
    effects: Rc<RefCell<TestEffects>>,
    keymaps: Rc<RefCell<RecordingKeymap>>,
}

impl<U: UnitKind> TestOwner<U> {
    /// File content must be in [`TestEffects::files`] before construction.
    pub async fn new(
        config_path: String,
        layout_path: String,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
        effects: Rc<RefCell<TestEffects>>,
    ) -> anyhow::Result<Self> {
        let keymaps = Rc::new(RefCell::new(RecordingKeymap::default()));
        let operations = TestEffects::platform_operations(effects.clone());
        let (dome, handle) = Dome::new(
            config_path,
            layout_path,
            monitors,
            primary,
            operations,
            Box::new(keymaps.clone()) as Box<dyn KeymapEffects>,
        )
        .await?;
        Ok(Self {
            dome,
            handle,
            effects,
            keymaps,
        })
    }

    /// Create a subscription that receives every later publication.
    pub fn subscribe(&mut self) -> Pin<Box<dyn Stream<Item = DomeUpdate<U>> + Send>> {
        Box::pin(self.dome.subscribe())
    }

    /// Input sent through the returned handle takes effect on the next call to `step`.
    pub fn handle(&self) -> CoreHandle<U> {
        self.handle.clone()
    }

    /// Handle queued input and Core's own tasks with `now` as Core's
    /// processing time, then publish once to every subscription and return
    /// the publication.
    ///
    /// # Panics
    ///
    /// Panics if Core has stopped.
    pub fn step(&mut self, now: Instant) -> DomeUpdate<U> {
        self.try_step(now)
            .expect("Core stopped unexpectedly during step")
    }

    /// Returns `None` once Core has stopped, which happens after a queued stop
    /// or when a subscription closes.
    pub fn try_step(&mut self, now: Instant) -> Option<DomeUpdate<U>> {
        self.dome.step(now)
    }

    /// Operations requested after the stop are dropped, and their completions
    /// report that the application stopped.
    pub fn stop(&mut self, now: Instant) {
        self.handle.request_stop();
        assert!(
            self.dome.step(now).is_none(),
            "Core should stop at the queued stop"
        );
    }

    pub fn effects(&self) -> &Rc<RefCell<TestEffects>> {
        &self.effects
    }

    pub fn keymaps(&self) -> &Rc<RefCell<RecordingKeymap>> {
        &self.keymaps
    }
}

#[derive(Debug)]
pub enum ConfigurationEffect {
    SetLogLevel(LogLevel),
    SyncLoginItem(bool),
}

#[derive(Default)]
pub struct TestEffects {
    /// In-memory file content keyed by path. Reading a path missing from this
    /// map fails with [`std::io::ErrorKind::NotFound`].
    pub files: HashMap<String, String>,
    /// Every path read through the file operation, oldest first, including
    /// paths missing from `files`.
    pub file_reads: Vec<String>,
    /// Commands submitted to `execute`, in call order.
    pub executed: Vec<String>,
    /// Environments submitted to `execute`, in call order.
    pub execute_environments: Vec<HashMap<String, String>>,
    pub execute_results:
        VecDeque<futures::channel::oneshot::Receiver<anyhow::Result<std::process::Output>>>,
    /// Optional hook that runs synchronously inside each `execute` call,
    /// before the result is returned. The hook runs while the effects are
    /// mutably borrowed, so it must not borrow this `TestEffects`.
    pub on_execute: Option<Box<dyn FnMut()>>,
    /// Commands submitted to `launch_completion`, in call order.
    pub launched: Vec<String>,
    /// Environments submitted to `launch_completion`, in call order.
    pub launch_environments: Vec<HashMap<String, String>>,
    /// Results for upcoming launches, consumed one per launch in order. A
    /// launch with no queued result succeeds at once.
    pub launch_completions: VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    /// Rendered layout text, oldest first. Saving a layout writes no file.
    pub saved_layouts: Vec<String>,
    /// A save with no queued completion succeeds at once.
    pub save_completions: VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    /// Log-level and login-item changes that the config applied, oldest first,
    /// from both the initial load and each reload.
    pub configuration_effects: Vec<ConfigurationEffect>,
    /// Whether `exit` was called.
    pub exited: bool,
}

impl TestEffects {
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
                    let rendered = rendered_layout(&layouts);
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

    /// Held results are used in queue order, so call this before the code under
    /// test runs `execute`.
    pub fn hold_execute(
        &mut self,
    ) -> futures::channel::oneshot::Sender<anyhow::Result<std::process::Output>> {
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.execute_results.push_back(receiver);
        sender
    }
}

pub fn no_size_limits<U>() -> crate::SizeLimits<U> {
    crate::SizeLimits {
        min_width: None,
        min_height: None,
        max_width: None,
        max_height: None,
    }
}

#[derive(Default)]
pub struct RecordingKeymap {
    /// Mode switches in call order.
    pub switched: Vec<String>,
    pub bound: HashMap<String, HashSet<Keystroke>>,
    /// Number of `update_keymaps` calls.
    pub publications: usize,
}

impl RecordingKeymap {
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

fn rendered_layout(layouts: &crate::PreferredLayouts) -> String {
    let directory = tempfile::tempdir().expect("the test layout directory should be created");
    let path = directory.path().join("layout.lua");
    layouts.save(&path).expect("the test layout should save");
    std::fs::read_to_string(&path).expect("the saved test layout should be readable")
}
