use std::future::Future;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedReceiver;

use crate::platform::macos::window_server::{Compositor, WindowNotification};
use crate::platform::startup::OwnerStop;

pub(in crate::platform::macos) async fn run_compositor(
    compositor: &mut Compositor,
    notifications: &mut UnboundedReceiver<WindowNotification>,
    install_sources: impl Future<Output = anyhow::Result<()>>,
    start_processing: impl Future<Output = anyhow::Result<()>>,
    mut stop: OwnerStop,
) -> anyhow::Result<()> {
    let result = tokio::select! {
        biased;
        () = stop.wait() => Ok(()),
        result = async {
            install_sources.await?;
            tracing::info!(operation = "install_native_sources", "Window management native sources ready");
            compositor.finish_initial_learning_pause();
            start_processing.await?;
            let mut clock = tokio::time::interval(Duration::from_nanos(1_000_000_000 / 120));
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = clock.tick() => compositor.clock(),
                    Some(notification) = notifications.recv() => compositor.notification(notification, Instant::now()),
                }
            }
        } => result,
    };
    compositor.shutdown();
    result
}

#[cfg(test)]
pub(in crate::platform::macos) mod tests;
