use crate::config::{LogLevel, PreferredLayouts};
use crate::logging::Logger;
use crate::platform::startup::BackgroundCommand;
use crate::platform::windows::dispatcher::Dispatcher;
use dome_core::config::PlatformOperations;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub(in crate::platform::windows) fn platform_operations(
    dispatcher: Arc<Dispatcher>,
    commands: crate::platform::windows::events::EventSender<BackgroundCommand>,
    logger: Rc<dyn Logger>,
) -> PlatformOperations {
    let read_dispatcher = dispatcher.clone();
    let save_dispatcher = dispatcher.clone();
    let exec_dispatcher = dispatcher.clone();
    let launch_dispatcher = dispatcher.clone();
    PlatformOperations {
        read_file: Box::new(move |path| {
            let completion = read_dispatcher.dispatch(move |_| std::fs::read_to_string(path));
            Box::pin(async move { Ok(completion.await??) })
        }),
        save_layout: Box::new(move |path, layouts: PreferredLayouts| {
            let completion = save_dispatcher.dispatch(move |_| {
                if let Err(error) = layouts.save(std::path::Path::new(&path)) {
                    tracing::warn!(%error, path = %std::path::Path::new(&path).display(), "Layout save failed");
                }
            });
            Box::pin(async move {
                completion.await?;
                Ok(())
            })
        }),
        execute: Box::new(move |command, environment| {
            let request = prepare_command(command, environment);
            let completion = crate::platform::windows::process::execute(&exec_dispatcher, request);
            let command = command.to_owned();
            Box::pin(async move {
                completion.await?.inspect_err(|error| {
                    tracing::warn!(%command, %error, "Captured command failed");
                })
            })
        }),
        launch: Box::new(move |command, environment| {
            let request = prepare_command(command, environment);
            let command = command.to_owned();
            drop(launch_dispatcher.dispatch(move |_| {
                if let Err(error) = crate::platform::windows::process::spawn(request) {
                    tracing::warn!(%command, %error, "Command launch failed");
                }
            }));
        }),
        set_log_level: Box::new(move |level: LogLevel| {
            logger.set_level(level);
        }),
        sync_login_item: Box::new(move |start_at_login| {
            crate::platform::windows::login_item::sync_login_item(start_at_login);
        }),
        exit: Box::new(move || {
            if let Err(error) = commands.send(BackgroundCommand::Stop) {
                tracing::debug!(%error, "Exit stop dropped");
            }
        }),
    }
}

fn prepare_command(
    command: &str,
    environment: &HashMap<String, String>,
) -> crate::platform::windows::process::CommandRequest {
    crate::platform::windows::process::prepare_command(command.to_owned(), environment)
}
