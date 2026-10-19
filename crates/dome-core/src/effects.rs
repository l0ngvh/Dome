use std::collections::{HashMap, HashSet};

use futures::future::LocalBoxFuture;

use crate::PreferredLayouts;
use crate::config::{Keystroke, LogLevel};

/// Host operations Core uses independently of the installed Lua runtime.
pub struct PlatformOperations {
    pub read_file: Box<ReadFile>,
    pub save_layout: Box<SaveLayout>,
    /// Runs a command with the given environment variables and returns a future of
    /// its output. The function submits the command before it returns, and dropping
    /// the future does not cancel the submission.
    pub execute: Box<Execute>,
    /// Starts the command without capturing its output. The platform logs a failed launch.
    pub launch: Box<Launch>,
    pub set_log_level: Box<dyn Fn(LogLevel)>,
    pub sync_login_item: Box<dyn Fn(bool)>,
    pub exit: Box<dyn Fn()>,
}

pub trait KeymapEffects {
    fn switch_mode(&mut self, name: &str);
    fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>);
}

type ReadFile = dyn Fn(String) -> LocalBoxFuture<'static, anyhow::Result<String>>;
type SaveLayout = dyn Fn(String, PreferredLayouts) -> LocalBoxFuture<'static, anyhow::Result<()>>;
type Execute = dyn Fn(
    &str,
    &HashMap<String, String>,
) -> LocalBoxFuture<'static, anyhow::Result<std::process::Output>>;
type Launch = dyn Fn(&str, &HashMap<String, String>);
