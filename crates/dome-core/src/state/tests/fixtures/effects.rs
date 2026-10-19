use std::cell::RefCell;
use std::collections::HashMap;

use futures::future::LocalBoxFuture;

use crate::PreferredLayouts;
use crate::config::LogLevel;
use crate::config::lua::PlatformOperations;

#[derive(Debug)]
pub enum ConfigurationEffect {
    SetLogLevel(LogLevel),
    SyncLoginItem(bool),
}

#[derive(Default)]
pub(crate) struct TestEffects {
    pub executed: Vec<String>,
    pub execute_environments: Vec<HashMap<String, String>>,
    pub completions: std::collections::VecDeque<
        futures::channel::oneshot::Receiver<anyhow::Result<std::process::Output>>,
    >,
    pub launched: Vec<String>,
    pub launch_environments: Vec<HashMap<String, String>>,
    pub launch_completions: std::collections::VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    pub file_reads: Vec<String>,
    pub file_sources: std::collections::VecDeque<LocalBoxFuture<'static, anyhow::Result<String>>>,
    pub layout_saves: Vec<(String, PreferredLayouts)>,
    pub layout_save_completions:
        std::collections::VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    pub configuration_effects: Vec<ConfigurationEffect>,
    pub exited: bool,
}

impl TestEffects {
    pub(crate) fn platform_operations(effects: std::rc::Rc<RefCell<Self>>) -> PlatformOperations {
        let read = effects.clone();
        let save = effects.clone();
        let exec = effects.clone();
        let launch = effects.clone();
        let log = effects.clone();
        let login = effects.clone();
        let exit = effects.clone();
        PlatformOperations {
            read_file: Box::new(move |path| {
                let mut e = read.borrow_mut();
                e.file_reads.push(path);
                e.file_sources.pop_front().expect("file read supplied")
            }),
            save_layout: Box::new(move |path, layouts| {
                let mut e = save.borrow_mut();
                e.layout_saves.push((path, layouts));
                e.layout_save_completions
                    .pop_front()
                    .unwrap_or_else(|| Box::pin(async { Ok(()) }))
            }),
            execute: Box::new(move |command, environment| {
                let mut e = exec.borrow_mut();
                e.executed.push(command.to_string());
                e.execute_environments.push(environment.clone());
                if let Some(completion) = e.completions.pop_front() {
                    return Box::pin(async move { completion.await? });
                }
                let (sender, completion) = futures::channel::oneshot::channel();
                sender
                    .send(Ok(std::process::Output {
                        status: std::process::ExitStatus::default(),
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    }))
                    .unwrap();
                Box::pin(async move { completion.await? })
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
}

#[derive(Default)]
pub struct RecordingEffects {
    pub launch_completions: std::collections::VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    pub launched: Vec<String>,
    pub launch_environments: Vec<HashMap<String, String>>,
    pub file_reads: Vec<String>,
    pub file_sources: std::collections::VecDeque<LocalBoxFuture<'static, anyhow::Result<String>>>,
    pub configuration_effects: Vec<ConfigurationEffect>,
    pub owner: std::rc::Weak<std::cell::RefCell<crate::state::DomeState<crate::Logical>>>,
    pub configured_placements: Vec<crate::core::VisiblePlacements<crate::Logical>>,
    pub layout_saves: Vec<(String, PreferredLayouts)>,
    pub layout_save_completions:
        std::collections::VecDeque<LocalBoxFuture<'static, anyhow::Result<()>>>,
    pub executed: Vec<String>,
    pub execute_environments: Vec<HashMap<String, String>>,
    pub completions: std::collections::VecDeque<
        futures::channel::oneshot::Receiver<anyhow::Result<std::process::Output>>,
    >,
    pub exited: bool,
}

impl RecordingEffects {
    pub(crate) fn platform_operations(effects: std::rc::Rc<RefCell<Self>>) -> PlatformOperations {
        let read = effects.clone();
        let save = effects.clone();
        let exec = effects.clone();
        let launch = effects.clone();
        let log = effects.clone();
        let login = effects.clone();
        let exit = effects.clone();
        PlatformOperations {
            read_file: Box::new(move |path| {
                let mut e = read.borrow_mut();
                e.file_reads.push(path);
                e.file_sources.pop_front().expect("file read supplied")
            }),
            save_layout: Box::new(move |path, layouts| {
                let mut e = save.borrow_mut();
                e.layout_saves.push((path, layouts));
                e.layout_save_completions
                    .pop_front()
                    .unwrap_or_else(|| Box::pin(async { Ok(()) }))
            }),
            execute: Box::new(move |command, environment| {
                let mut e = exec.borrow_mut();
                e.executed.push(command.to_string());
                e.execute_environments.push(environment.clone());
                if let Some(completion) = e.completions.pop_front() {
                    return Box::pin(async move { completion.await? });
                }
                let (sender, completion) = futures::channel::oneshot::channel();
                sender
                    .send(Ok(std::process::Output {
                        status: std::process::ExitStatus::default(),
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    }))
                    .unwrap();
                Box::pin(async move { completion.await? })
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
                let mut e = log.borrow_mut();
                if let Some(owner) = e.owner.upgrade() {
                    let dome = owner.borrow();
                    assert_eq!(dome.config.log_level.as_str(), level.as_str());
                    e.configured_placements
                        .push(dome.hub.get_visible_placements());
                }
                e.configuration_effects
                    .push(ConfigurationEffect::SetLogLevel(level));
            }),
            sync_login_item: Box::new(move |start_at_login| {
                let mut e = login.borrow_mut();
                if let Some(owner) = e.owner.upgrade() {
                    let dome = owner.borrow();
                    assert_eq!(dome.config.start_at_login, start_at_login);
                    e.configured_placements
                        .push(dome.hub.get_visible_placements());
                }
                e.configuration_effects
                    .push(ConfigurationEffect::SyncLoginItem(start_at_login));
            }),
            exit: Box::new(move || {
                exit.borrow_mut().exited = true;
            }),
        }
    }
}
