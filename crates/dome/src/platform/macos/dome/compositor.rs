use std::future::Future;
use std::time::Duration;
use tokio::time::Instant;

use tokio::sync::mpsc::UnboundedReceiver;
use tracing::instrument::Instrumented;

use crate::platform::macos::window_server::{Compositor, WindowNotification};
use crate::platform::startup::stop_requested;

pub(in crate::platform::macos) async fn run_compositor(
    compositor: &mut Compositor,
    notifications: &mut UnboundedReceiver<Instrumented<WindowNotification>>,
    install_sources: impl Future<Output = anyhow::Result<()>>,
    ready: std::sync::mpsc::Sender<()>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let result = tokio::select! {
        biased;
        () = stop_requested(&mut stop) => Ok(()),
        result = async {
            install_sources.await?;
            tracing::info!("Window management native sources ready");
            compositor.finish_initial_learning_pause();
            ready.send(())?;
            let mut clock = tokio::time::interval(Duration::from_nanos(1_000_000_000 / 120));
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = clock.tick() => compositor.clock(Instant::now()),
                    Some(notification) = notifications.recv() => {
                        let span = notification.span().clone();
                        span.in_scope(|| compositor.notification(notification.into_inner(), Instant::now()));
                    }
                }
            }
        } => result,
    };
    compositor.shutdown();
    result
}
