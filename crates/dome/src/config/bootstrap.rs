use std::path::Path;

use super::paths;

pub(super) const STARTER_LUA: &str = include_str!("../../../../resources/config.starter.lua");

pub(crate) const META_LUA: &str = include_str!("../../../../resources/dome.meta.lua");
pub(super) const LUARC_JSON: &str = include_str!("../../../../resources/config.luarc.json");

pub(crate) fn resolve_config_path(explicit: Option<String>) -> String {
    match explicit {
        Some(path) => path,
        None => {
            let path = paths::default_path();
            bootstrap_default_path(&path);
            path
        }
    }
}

pub(super) fn bootstrap_default_path(path: &str) {
    let path = Path::new(path);
    let Some(dir) = path.parent() else {
        return;
    };
    if let Err(e) = std::fs::create_dir_all(dir) {
        tracing::warn!(dir = %dir.display(), error = %e, "Could not create config directory, using bundled defaults");
        return;
    }
    write_starter_config(path);
    write_editor_support(dir);
}

// dome.meta.lua is rewritten every launch to stay current with the binary. A
// user-edited .luarc.json is left in place.
pub(super) fn write_editor_support(dir: &Path) {
    let meta = dir.join("dome.meta.lua");
    if let Err(e) = std::fs::write(&meta, META_LUA) {
        tracing::warn!(path = %meta.display(), error = %e, "Could not write dome.meta.lua");
    }
    let luarc = dir.join(".luarc.json");
    if !luarc.exists()
        && let Err(e) = std::fs::write(&luarc, LUARC_JSON)
    {
        tracing::warn!(path = %luarc.display(), error = %e, "Could not write .luarc.json");
    }
}

fn write_starter_config(path: &Path) {
    if path.exists() {
        return;
    }
    match std::fs::write(path, STARTER_LUA) {
        Ok(()) => tracing::info!(path = %path.display(), "Wrote starter config on first launch"),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "Could not write starter config, using bundled defaults");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{KeymapEffects, Keystroke, LogLevel};
    use dome_core::{
        CoreHandle, Dome, DomeUpdate, Logical, MonitorHandle, PixelRect, PlatformOperations,
        PublishedState, ReportedMonitor,
    };
    use futures::{StreamExt, stream::BoxStream};
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, HashSet};
    use std::rc::Rc;

    struct StartupFixture {
        handle: CoreHandle<Logical>,
        updates: BoxStream<'static, DomeUpdate<Logical>>,
        initial: PublishedState<Logical>,
        task: tokio::task::JoinHandle<()>,
        effects: Rc<StartupState>,
        keymaps: Rc<RefCell<HashMap<String, HashSet<Keystroke>>>>,
        directory: tempfile::TempDir,
    }

    impl StartupFixture {
        async fn load(source: anyhow::Result<String>) -> Self {
            let directory = tempfile::tempdir().unwrap();
            let config_path = directory.path().join("chosen-config.lua");
            let layout_path = directory.path().join("chosen-layout.lua");
            let effects = Rc::new(StartupState::default());
            let keymaps = Rc::new(RefCell::new(HashMap::new()));
            let mut operations = StartupEffects(effects.clone()).operations();
            let read_file = operations.read_file;
            let initial_source = RefCell::new(Some(source));
            let initial_config_path = config_path.to_str().unwrap().to_owned();
            operations.read_file = Box::new(move |path| {
                if let Some(source) = initial_source.borrow_mut().take() {
                    assert_eq!(path, initial_config_path);
                    Box::pin(async move { source })
                } else {
                    read_file(path)
                }
            });
            let (mut owner, handle) = Dome::new(
                config_path.to_str().unwrap().to_owned(),
                layout_path.to_str().unwrap().to_owned(),
                vec![ReportedMonitor {
                    handle: MonitorHandle::new(1),
                    device_name: "primary".to_owned(),
                    bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
                    work_area: PixelRect::new(0, 0, 1200, 800),
                    scale: Some(1.0),
                    cg_display_id: None,
                    gdi_device: None,
                }],
                MonitorHandle::new(1),
                operations,
                Box::new(StartupKeymaps(keymaps.clone())),
            )
            .await
            .unwrap();
            let mut updates = owner.subscribe().boxed();
            let task = tokio::task::spawn_local(owner.run());
            let initial = updates.next().await.unwrap().state;
            Self {
                handle,
                updates,
                initial,
                task,
                effects,
                keymaps,
                directory,
            }
        }

        async fn stop(self) {
            self.handle.request_stop();
            self.task.await.unwrap();
        }
    }

    #[derive(Default)]
    struct StartupState {
        exited: Cell<bool>,
        log_level: Cell<Option<LogLevel>>,
        start_at_login: Cell<Option<bool>>,
    }

    struct StartupEffects(Rc<StartupState>);

    impl StartupEffects {
        fn operations(&self) -> PlatformOperations {
            let exit_state = self.0.clone();
            let log_state = self.0.clone();
            let login_state = self.0.clone();
            PlatformOperations {
                read_file: Box::new(move |path| {
                    Box::pin(async move { Ok(std::fs::read_to_string(path)?) })
                }),
                save_layout: Box::new(move |path, layouts| {
                    Box::pin(async move { layouts.save(Path::new(&path)) })
                }),
                execute: Box::new(|_, _| panic!("startup loading does not execute commands")),
                launch_completion: Box::new(|_, _| {
                    panic!("startup loading does not launch commands")
                }),
                set_log_level: Box::new(move |level| {
                    log_state.log_level.set(Some(level));
                }),
                sync_login_item: Box::new(move |start_at_login| {
                    login_state.start_at_login.set(Some(start_at_login));
                }),
                exit: Box::new(move || exit_state.exited.set(true)),
            }
        }
    }

    struct StartupKeymaps(Rc<RefCell<HashMap<String, HashSet<Keystroke>>>>);

    impl KeymapEffects for StartupKeymaps {
        fn switch_mode(&mut self, _: &str) {
            panic!("startup loading does not switch modes")
        }

        fn update_keymaps(&mut self, keymaps: HashMap<String, HashSet<Keystroke>>) {
            *self.0.borrow_mut() = keymaps;
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn missing_broken_non_table_and_log_conversion_failures_install_bundled_defaults() {
        tokio::time::timeout(std::time::Duration::from_secs(5), tokio::task::LocalSet::new().run_until(async {
            let bundled = StartupFixture::load(Ok("return dome.defaults()".to_owned())).await;
            let missing_directory = tempfile::tempdir().unwrap();
            let missing = std::fs::read_to_string(missing_directory.path().join("absent.lua"))
                .map_err(anyhow::Error::from);
            let mut sources = vec![missing];
            sources.extend([
                "return { border_size = 7, start_at_login = true",
                "local config = { border_size = 7, start_at_login = true } return 42",
                "local config = { border_size = 7, start_at_login = true }",
                "dome.log_info('valid prefix', setmetatable({}, { __tostring = function() error('cannot stringify') end })) return { border_size = 7 }",
                "dome.log_warn(setmetatable({}, { __tostring = function() error({}) end })) return { border_size = 7 }",
            ].into_iter().map(|source| Ok(source.to_owned())));
            for source in sources {
                let loaded = StartupFixture::load(source).await;
                assert_eq!(loaded.initial.monitors.len(), bundled.initial.monitors.len());
                for (actual, expected) in loaded.initial.monitors.iter().zip(&bundled.initial.monitors) {
                    assert_eq!(actual.border_thickness, expected.border_thickness);
                    assert_eq!(actual.work_area, expected.work_area);
                    assert_eq!(actual.device_name, expected.device_name);
                }
                assert_eq!(loaded.initial.workspaces.len(), bundled.initial.workspaces.len());
                assert_eq!(loaded.initial.appearance.theme, bundled.initial.appearance.theme);
                assert_eq!(loaded.initial.appearance.font, bundled.initial.appearance.font);
                assert_eq!(*loaded.keymaps.borrow(), *bundled.keymaps.borrow());
                assert_eq!(
                    loaded.effects.log_level.get().unwrap().as_str(),
                    bundled.effects.log_level.get().unwrap().as_str(),
                );
                assert_eq!(loaded.effects.start_at_login.get().unwrap(), bundled.effects.start_at_login.get().unwrap());
                loaded.stop().await;
            }
            bundled.stop().await;
        })).await.expect("initial configuration loading stalled");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn valid_source_keeps_its_settings_and_executable_binding() {
        tokio::time::timeout(std::time::Duration::from_secs(5), tokio::task::LocalSet::new().run_until(async {
            let loaded = StartupFixture::load(Ok(
                "return { border_size = 7, start_at_login = true, log_level = 'error', keymaps = { main = { z = function(a) a.exit() end } } }".to_owned(),
            )).await;
            assert_eq!(loaded.initial.monitors[0].border_thickness, dome_core::Length::new(7));
            assert_eq!(loaded.effects.log_level.get().unwrap().as_str(), "error");
            assert_eq!(loaded.effects.start_at_login.get(), Some(true));
            assert!(loaded.keymaps.borrow()["main"].contains(&"z".parse().unwrap()));
            loaded.handle.run_binding("main".to_owned(), "z".parse().unwrap());
            while !loaded.effects.exited.get() {
                tokio::task::yield_now().await;
            }
            loaded.stop().await;
        })).await.expect("initialized binding did not execute");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn fallback_retains_paths_for_layout_io_and_later_configuration_reload() {
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tokio::task::LocalSet::new().run_until(async {
                let mut loaded = StartupFixture::load(Ok("return {".to_owned())).await;
                let config_path = loaded.directory.path().join("chosen-config.lua");
                let layout_path = loaded.directory.path().join("chosen-layout.lua");
                loaded.handle.save_layout().await.unwrap();
                let saved_layout = std::fs::read_to_string(&layout_path).unwrap();
                std::fs::remove_file(&layout_path).unwrap();
                assert!(loaded.handle.apply_layout().await.is_err());
                std::fs::write(&layout_path, &saved_layout).unwrap();
                loaded.handle.apply_layout().await.unwrap();
                std::fs::write(
                    &config_path,
                    "return { border_size = 19, log_level = 'warn', start_at_login = true }",
                )
                .unwrap();
                loaded.handle.reload();
                loop {
                    let update = loaded.updates.next().await.unwrap();
                    if update.state.monitors[0].border_thickness == dome_core::Length::new(19) {
                        break;
                    }
                }
                assert_eq!(loaded.effects.log_level.get().unwrap().as_str(), "warn");
                assert_eq!(loaded.effects.start_at_login.get(), Some(true));
                std::fs::remove_file(&layout_path).unwrap();
                loaded.handle.save_layout().await.unwrap();
                assert!(layout_path.is_file());
                loaded.stop().await;
            }),
        )
        .await
        .expect("fallback owner did not retain configuration and layout paths");
    }
}
