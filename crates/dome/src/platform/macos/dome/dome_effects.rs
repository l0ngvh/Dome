use crate::config::{LogLevel, PreferredLayouts};
use crate::logging::Logger;
use crate::platform::macos::EventSender;
use crate::platform::macos::dispatcher::Dispatcher;
use crate::platform::startup::BackgroundCommand;
use dome_core::config::PlatformOperations;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

#[cfg(test)]
mod tests;

pub(in crate::platform::macos) fn platform_operations(
    dispatcher: Arc<Dispatcher>,
    commands: EventSender<BackgroundCommand>,
    logger: Rc<dyn Logger>,
    bundle_path: Option<String>,
) -> PlatformOperations {
    let read_dispatcher = dispatcher.clone();
    let save_dispatcher = dispatcher.clone();
    let exec_dispatcher = dispatcher.clone();
    let launch_dispatcher = dispatcher.clone();
    PlatformOperations {
        read_file: Box::new(move |path| {
            let completion = read_dispatcher.dispatch(move || std::fs::read_to_string(path));
            Box::pin(async move { Ok(completion.await??) })
        }),
        save_layout: Box::new(move |path, layouts: PreferredLayouts| {
            let completion =
                save_dispatcher.dispatch(move || layouts.save(std::path::Path::new(&path)));
            Box::pin(async move { completion.await? })
        }),
        execute: Box::new(move |command, environment| {
            let request = prepare_command(command, environment);
            match request {
                Ok(request) => {
                    let completion =
                        crate::platform::macos::shell_commands::execute(&exec_dispatcher, request);
                    let command = command.to_owned();
                    Box::pin(async move {
                        let result = completion.await?;
                        if let Err(error) = &result {
                            tracing::warn!(%error, %command, "Captured command failed");
                        }
                        result
                    })
                }
                Err(error) => {
                    tracing::warn!(%error, %command, "Failed to prepare command");
                    Box::pin(async move { Err(error) })
                }
            }
        }),
        launch: Box::new(
            move |command, environment| match prepare_command(command, environment) {
                Ok(request) => {
                    let command = command.to_owned();
                    drop(launch_dispatcher.dispatch(move || {
                        if let Err(error) = crate::platform::macos::shell_commands::launch(request)
                        {
                            tracing::warn!(%error, %command, "Failed to launch command");
                        }
                    }));
                }
                Err(error) => tracing::warn!(%error, %command, "Failed to prepare command"),
            },
        ),
        set_log_level: Box::new(move |level: LogLevel| {
            logger.set_level(level);
        }),
        sync_login_item: Box::new(move |start_at_login| {
            let bundle_path = bundle_path.clone();
            drop(dispatcher.dispatch(move || {
                crate::platform::macos::login_item::sync_login_item(
                    start_at_login,
                    bundle_path.as_deref(),
                );
            }));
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
) -> anyhow::Result<crate::platform::macos::shell_commands::CommandRequest> {
    crate::platform::macos::shell_commands::prepare_command(command.to_owned(), environment)
}
