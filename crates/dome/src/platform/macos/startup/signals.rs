use crate::platform::startup::BackgroundCommand;
use tokio::signal::unix::{Signal, SignalKind, signal};

use super::EventSender;

pub(super) struct StopSignals {
    interrupt: Signal,
    terminate: Signal,
    hangup: Signal,
}

impl StopSignals {
    pub(super) fn new() -> anyhow::Result<Self> {
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
            hangup: signal(SignalKind::hangup())?,
        })
    }

    pub(super) async fn wait(mut self, commands: EventSender<BackgroundCommand>) {
        tokio::select! {
            _ = self.interrupt.recv() => tracing::info!("Interrupt signal received"),
            _ = self.terminate.recv() => tracing::info!("Termination signal received"),
            _ = self.hangup.recv() => tracing::info!("Hangup signal received"),
        }
        if let Err(error) = commands.send(BackgroundCommand::Stop) {
            tracing::debug!(%error, "Stop signal dropped");
        }
    }
}
