//! Live reload. A callback passed to this module runs on the `notify`
//! watcher's own thread.

use anyhow::Context;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};

pub(crate) fn start_file_watcher(
    path: &str,
    on_event: impl Fn() + Send + 'static,
) -> anyhow::Result<RecommendedWatcher> {
    let (watch_dir, target) = watch_target(path)?;
    let mut watcher = notify::recommended_watcher(
        move |res: Result<notify::Event, _>| match res {
            Ok(event)
                if matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_))
                    && event.paths.iter().any(|p| p == &target) =>
            {
                tracing::debug!(operation = "reload_config", path = %target.display(), "Config file change detected");
                on_event();
            }
            Err(error) => {
                tracing::warn!(operation = "watch_config", path = %target.display(), %error, "Config file watcher failed");
            }
            _ => {}
        },
    )?;
    watcher.watch(&watch_dir, RecursiveMode::NonRecursive)?;
    tracing::info!(operation = "watch_config", %path, "Config file watcher started");
    Ok(watcher)
}

/// Returns the directory to watch and the absolute file to match events
/// against. Only the directory is canonicalized, so a watcher starts for a file
/// that does not exist yet and fires on its creation.
fn watch_target(path: &str) -> anyhow::Result<(PathBuf, PathBuf)> {
    let raw = Path::new(path);
    let file_name = raw
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("{path} names no file"))?;
    let dir = match raw.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let dir = dir
        .canonicalize()
        .with_context(|| format!("resolve the directory holding {path}"))?;
    let target = dir.join(file_name);
    Ok((dir, target))
}
