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
                    tracing::warn!(%error, "Failed to save layout");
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
            Box::pin(async move { completion.await? })
        }),
        launch_completion: Box::new(move |command, environment| {
            let request = prepare_command(command, environment);
            let command = command.to_owned();
            let completion = launch_dispatcher.dispatch(move |_| {
                let result = crate::platform::windows::process::spawn(request);
                if let Err(ref error) = result {
                    tracing::warn!(%command, %error, operation = "launch_command", result = "spawn_failed", "Command launch failed");
                }
                result
            });
            Box::pin(async move { completion.await? })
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
