pub(super) use crate::platform::startup::BackgroundCommand;

use tracing::Instrument;

pub(super) struct EventSender<Event>(
    tokio::sync::mpsc::UnboundedSender<tracing::instrument::Instrumented<Event>>,
);

impl<Event> Clone for EventSender<Event> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<Event> EventSender<Event> {
    pub(super) fn channel() -> (
        Self,
        tokio::sync::mpsc::UnboundedReceiver<tracing::instrument::Instrumented<Event>>,
    ) {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        (Self(sender), receiver)
    }

    pub(super) fn send(&self, event: impl Into<Event>) -> anyhow::Result<()> {
        self.0
            .send(event.into().in_current_span())
            .map_err(|_| anyhow::anyhow!("application stopped"))
    }
}
