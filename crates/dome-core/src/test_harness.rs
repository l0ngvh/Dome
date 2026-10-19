//! Compiled only for tests and for the `test-harness` feature.
//!
//! Code that uses this harness never reaches Hub, the real clock, the real
//! runtime, or real processes.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};

use futures::Stream;
use tokio::task::LocalSet;
use tokio::time::Instant;

use crate::PlatformOperations;
use crate::config::{Keystroke, LogLevel};
use crate::{
    CoreHandle, CoreStopped, Dome, DomeUpdate, KeymapEffects, MonitorHandle, PublishedState,
    ReportedMonitor, UnitKind,
};

pub struct TestCore<U: UnitKind> {
    dome: Dome<U>,
    /// Runs the tasks Core starts.
    local_set: LocalSet,
    handle: CoreHandle<U>,
    effects: Rc<RefCell<TestEffects>>,
    keymaps: Rc<RefCell<RecordingKeymap<U>>>,
    observations: Rc<RefCell<Vec<CoreObservation<U>>>>,
}

impl<U: UnitKind> TestCore<U> {
    /// File content must be in [`TestEffects::files`] before construction.
    pub async fn new(
        config_path: String,
        layout_path: String,
        monitors: Vec<ReportedMonitor<U>>,
        primary: MonitorHandle,
        effects: Rc<RefCell<TestEffects>>,
    ) -> anyhow::Result<Self> {
        let observations = Rc::<RefCell<Vec<CoreObservation<U>>>>::default();
        let effect_observations = observations.clone();
        effects.borrow_mut().observe_effect = Some(Box::new(move |effect| {
            effect_observations
                .borrow_mut()
                .push(CoreObservation::EffectSubmitted(effect));
        }));
        let effect_observations = observations.clone();
        effects.borrow_mut().effect_view = Some(Box::new(move || {
            effect_observations
                .borrow()
                .iter()
                .filter_map(|observation| match observation {
                    CoreObservation::EffectSubmitted(effect) => Some(effect.clone()),
                    _ => None,
                })
                .collect()
        }));
        let keymaps = Rc::new(RefCell::new(RecordingKeymap::new(observations.clone())));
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
            local_set: LocalSet::new(),
            handle,
            effects,
            keymaps,
            observations,
        })
    }

    /// The subscription receives no publication made before this call.
    pub fn subscribe(&mut self) -> Pin<Box<dyn Stream<Item = DomeUpdate<U>> + Send>> {
        Box::pin(self.dome.subscribe())
    }

    /// Input sent through the returned handle takes effect on the next call to `step`.
    pub fn handle(&self) -> CoreHandle<U> {
        self.handle.clone()
    }

    pub fn step(&mut self, now: Instant) -> DomeUpdate<U> {
        self.try_step(now)
            .expect("Core stopped unexpectedly during step")
    }

    /// Returns `None` once Core has stopped, after a queued stop or when a
    /// subscription closes.
    pub fn try_step(&mut self, now: Instant) -> Option<DomeUpdate<U>> {
        self.process(now)?;
        loop {
            run_until_stalled(&mut self.local_set);
            if self.process(now)? == 0 {
                let update = self.dome.publish()?;
                self.record_publication(update.clone());
                return Some(update);
            }
        }
    }

    pub fn run_ready_batch(&mut self, now: Instant) -> Result<Option<DomeUpdate<U>>, CoreStopped> {
        run_until_stalled(&mut self.local_set);
        let update = {
            let _entered = self.local_set.enter();
            self.dome.run_ready_batch(now).map_err(|()| CoreStopped)?
        };
        if let Some(update) = &update {
            self.record_publication(update.clone());
        }
        Ok(update)
    }

    /// Operations requested after the stop are dropped, and their completions
    /// report that the application stopped.
    pub fn stop(&mut self, now: Instant) {
        self.handle.request_stop();
        assert!(
            self.try_step(now).is_none(),
            "Core should stop at the queued stop"
        );
    }

    pub fn effects(&self) -> &Rc<RefCell<TestEffects>> {
        &self.effects
    }

    pub fn keymaps(&self) -> &Rc<RefCell<RecordingKeymap<U>>> {
        &self.keymaps
    }

    pub fn observations(&self) -> std::cell::Ref<'_, [CoreObservation<U>]> {
        std::cell::Ref::map(self.observations.borrow(), Vec::as_slice)
    }

    pub fn effect_submissions(&self) -> Vec<EffectSubmission> {
        self.observations
            .borrow()
            .iter()
            .filter_map(|observation| match observation {
                CoreObservation::EffectSubmitted(effect) => Some(effect.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn keymap_changes(&self) -> Vec<KeymapChange> {
        self.observations
            .borrow()
            .iter()
            .filter_map(|observation| match observation {
                CoreObservation::KeymapChanged(change) => Some(change.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn record_query_reply(&self, state: PublishedState<U>) {
        self.observations
            .borrow_mut()
            .push(CoreObservation::QueryReplied(state));
    }

    pub fn query_reply_recorder(&self) -> impl Fn(PublishedState<U>) + Clone + use<U> {
        let observations = self.observations.clone();
        move |state| {
            observations
                .borrow_mut()
                .push(CoreObservation::QueryReplied(state));
        }
    }

    fn record_publication(&self, update: DomeUpdate<U>) {
        self.observations
            .borrow_mut()
            .push(CoreObservation::Published(update));
    }

    fn process(&mut self, now: Instant) -> Option<usize> {
        let _entered = self.local_set.enter();
        self.dome.process(now)
    }
}

#[derive(Clone)]
pub enum CoreObservation<U: UnitKind> {
    EffectSubmitted(EffectSubmission),
    KeymapChanged(KeymapChange),
    QueryReplied(PublishedState<U>),
    Published(DomeUpdate<U>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectSubmission {
    Execute(String),
    Launch(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeymapChange {
    ModeSwitched(String),
    KeymapsUpdated,
}

#[derive(Debug)]
pub enum ConfigurationEffect {
    SetLogLevel(LogLevel),
    SyncLoginItem(bool),
}

#[derive(Default)]
pub struct TestEffects {
    /// In-memory file content keyed by path. Reading a missing path fails with
    /// [`std::io::ErrorKind::NotFound`].
    pub files: HashMap<String, String>,
    pub file_reads: Vec<String>,
    /// An empty queue reads from `files` immediately.
    pub read_results: VecDeque<futures::channel::oneshot::Receiver<anyhow::Result<String>>>,
    submitted_effects: Vec<EffectSubmission>,
    pub execute_environments: Vec<HashMap<String, String>>,
    /// An empty queue stands for a ready default success.
    pub execute_results:
        VecDeque<futures::channel::oneshot::Receiver<anyhow::Result<std::process::Output>>>,
    /// Runs inside each `execute` call, before `execute` returns its result
    /// future. The hook runs while the effects are mutably borrowed, so it must
    /// not borrow this `TestEffects`.
    pub on_execute: Option<Box<dyn FnMut()>>,
    /// Runs synchronously inside each `launch` call. Tests that capture a
    /// `CoreHandle` must release it before checking whether Core stops after
    /// its public owners are dropped.
    pub on_launch: Option<Box<dyn FnMut()>>,
    pub launch_environments: Vec<HashMap<String, String>>,
    /// Saving through this fixture does not update `files`.
    pub saved_layout_paths: Vec<String>,
    pub saved_layouts: Vec<String>,
    /// An empty queue completes saves successfully immediately.
    pub save_results: VecDeque<futures::channel::oneshot::Receiver<anyhow::Result<()>>>,
    /// Configuration callbacks from construction and from every reload, in
    /// call order.
    pub configuration_effects: Vec<ConfigurationEffect>,
    pub exited: bool,
    observe_effect: Option<Box<dyn Fn(EffectSubmission)>>,
    effect_view: Option<Box<dyn Fn() -> Vec<EffectSubmission>>>,
}

impl TestEffects {
    pub fn executed(&self) -> Vec<String> {
        self.effect_submissions()
            .into_iter()
            .filter_map(|effect| match effect {
                EffectSubmission::Execute(command) => Some(command.clone()),
                EffectSubmission::Launch(_) => None,
            })
            .collect()
    }

    pub fn launched(&self) -> Vec<String> {
        self.effect_submissions()
            .into_iter()
            .filter_map(|effect| match effect {
                EffectSubmission::Launch(command) => Some(command.clone()),
                EffectSubmission::Execute(_) => None,
            })
            .collect()
    }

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
                let mut effects = read.borrow_mut();
                effects.file_reads.push(path.clone());
                if let Some(receiver) = effects.read_results.pop_front() {
                    return Box::pin(async move { receiver.await? });
                }
                let result = effects.files.get(&path).cloned().ok_or_else(|| {
                    anyhow::Error::new(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("test file not found: {path}"),
                    ))
                });
                Box::pin(async move { result })
            }),
            save_layout: Box::new(move |path, layouts| {
                let rendered = rendered_layout(&layouts);
                let mut effects = save.borrow_mut();
                effects.saved_layout_paths.push(path);
                effects.saved_layouts.push(rendered);
                if let Some(receiver) = effects.save_results.pop_front() {
                    return Box::pin(async move { receiver.await? });
                }
                Box::pin(async { Ok(()) })
            }),
            execute: Box::new(move |command, environment| {
                let mut e = exec.borrow_mut();
                e.record_effect(EffectSubmission::Execute(command.to_owned()));
                e.execute_environments.push(environment.clone());
                if let Some(on_execute) = &mut e.on_execute {
                    on_execute();
                }
                if let Some(receiver) = e.execute_results.pop_front() {
                    return Box::pin(async move { receiver.await? })
                        as futures::future::LocalBoxFuture<
                            'static,
                            anyhow::Result<std::process::Output>,
                        >;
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
            launch: Box::new(move |command, environment| {
                let mut e = launch.borrow_mut();
                e.record_effect(EffectSubmission::Launch(command.to_owned()));
                e.launch_environments.push(environment.clone());
                if let Some(on_launch) = &mut e.on_launch {
                    on_launch();
                }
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

    /// Held reads are used in queue order. Queue them after Core initialization
    /// and before the code under test starts a read.
    pub fn hold_read(&mut self) -> futures::channel::oneshot::Sender<anyhow::Result<String>> {
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.read_results.push_back(receiver);
        sender
    }

    /// Held saves are used in queue order. Queue them after Core initialization
    /// and before the code under test starts a save.
    pub fn hold_save(&mut self) -> futures::channel::oneshot::Sender<anyhow::Result<()>> {
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.save_results.push_back(receiver);
        sender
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

    fn effect_submissions(&self) -> Vec<EffectSubmission> {
        self.effect_view
            .as_ref()
            .map_or_else(|| self.submitted_effects.clone(), |view| view())
    }

    fn record_effect(&mut self, effect: EffectSubmission) {
        if let Some(observe) = &self.observe_effect {
            observe(effect);
        } else {
            self.submitted_effects.push(effect);
        }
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

pub struct RecordingKeymap<U: UnitKind = crate::Logical> {
    pub bound: HashMap<String, HashSet<Keystroke>>,
    observations: Option<Rc<RefCell<Vec<CoreObservation<U>>>>>,
}

impl<U: UnitKind> Default for RecordingKeymap<U> {
    fn default() -> Self {
        Self {
            bound: HashMap::new(),
            observations: None,
        }
    }
}

impl<U: UnitKind> RecordingKeymap<U> {
    pub fn switched(&self) -> Vec<String> {
        self.observations
            .as_ref()
            .into_iter()
            .flat_map(|observations| observations.borrow().clone())
            .filter_map(|observation| match observation {
                CoreObservation::KeymapChanged(KeymapChange::ModeSwitched(name)) => Some(name),
                _ => None,
            })
            .collect()
    }

    pub fn publications(&self) -> usize {
        self.observations.as_ref().map_or(0, |observations| {
            observations
                .borrow()
                .iter()
                .filter(|observation| {
                    matches!(
                        observation,
                        CoreObservation::KeymapChanged(KeymapChange::KeymapsUpdated)
                    )
                })
                .count()
        })
    }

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

    fn new(observations: Rc<RefCell<Vec<CoreObservation<U>>>>) -> Self {
        Self {
            observations: Some(observations),
            ..Self::default()
        }
    }
}

impl<U: UnitKind> KeymapEffects for Rc<RefCell<RecordingKeymap<U>>> {
    fn switch_mode(&mut self, name: &str) {
        let keymap = self.borrow();
        if let Some(observations) = &keymap.observations {
            observations
                .borrow_mut()
                .push(CoreObservation::KeymapChanged(KeymapChange::ModeSwitched(
                    name.to_owned(),
                )));
        }
    }
    fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>) {
        let mut keymap = self.borrow_mut();
        keymap.bound = keymaps;
        if let Some(observations) = &keymap.observations {
            observations
                .borrow_mut()
                .push(CoreObservation::KeymapChanged(KeymapChange::KeymapsUpdated));
        }
    }
}

fn run_until_stalled(local_set: &mut LocalSet) {
    let woken = Arc::new(Woken::default());
    let waker = Waker::from(woken.clone());
    let mut context = Context::from_waker(&waker);
    loop {
        woken.0.store(false, Ordering::Relaxed);
        if Pin::new(&mut *local_set).poll(&mut context).is_ready() {
            return;
        }
        // No wake means every task is waiting, because a `LocalSet` poll runs the
        // tasks woken during it and wakes this waker only when it stopped with tasks
        // still ready.
        if !woken.0.load(Ordering::Relaxed) {
            return;
        }
    }
}

/// Records that the `LocalSet` asked to be polled again.
#[derive(Default)]
struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn rendered_layout(layouts: &crate::PreferredLayouts) -> String {
    let directory = tempfile::tempdir().expect("the test layout directory should be created");
    let path = directory.path().join("layout.lua");
    layouts.save(&path).expect("the test layout should save");
    std::fs::read_to_string(&path).expect("the saved test layout should be readable")
}
