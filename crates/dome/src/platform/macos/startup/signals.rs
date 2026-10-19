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
            _ = self.interrupt.recv() => {},
            _ = self.terminate.recv() => {},
            _ = self.hangup.recv() => {},
        }
        if let Err(error) = commands.send(BackgroundCommand::Stop) {
            tracing::debug!(%error, "Stop signal dropped");
        }
    }
}
