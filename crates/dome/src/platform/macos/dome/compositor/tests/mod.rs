use std::rc::Rc;

use dome_core::{CoreHandle, Dome, DomeUpdate, Logical};
use futures::{StreamExt, stream::BoxStream};
use tokio::sync::{mpsc::UnboundedReceiver, watch};
use tokio::task::JoinHandle;

use crate::platform::macos::EventSender;
use crate::platform::macos::appkit::{
    DesktopShellCommand, MonitorObservation, tests::desktop_shell_channel,
};
use crate::platform::macos::window_server::{Compositor, NativeWindowServer, WindowNotification};
use crate::platform::startup::OwnerStop;

pub(in crate::platform::macos) struct CoreCompositor {
    pub(in crate::platform::macos) core_handle: CoreHandle<Logical>,
    pub(in crate::platform::macos) publications: BoxStream<'static, DomeUpdate<Logical>>,
    pub(in crate::platform::macos) presentations: UnboundedReceiver<DesktopShellCommand>,
    pub(in crate::platform::macos) display_reads:
        EventSender<anyhow::Result<Vec<MonitorObservation>>>,
    stop: watch::Sender<bool>,
    core_task: JoinHandle<()>,
    compositor_task: JoinHandle<anyhow::Result<()>>,
}

impl CoreCompositor {
    pub(in crate::platform::macos) fn start(
        mut core: Dome<Logical>,
        core_handle: CoreHandle<Logical>,
        window_server: Rc<NativeWindowServer>,
        mut notifications: UnboundedReceiver<WindowNotification>,
        initial_monitor_count: usize,
    ) -> Self {
        let publications = core.subscribe().boxed();
        let compositor_updates = core.subscribe().boxed();
        let (presentation_handle, presentations) = desktop_shell_channel();
        let (display_reads, display_events) = EventSender::channel();
        let (stop, requested) = watch::channel(false);
        let mut compositor = Compositor::new(
            window_server,
            compositor_updates,
            core_handle.clone(),
            display_events,
            presentation_handle,
            initial_monitor_count,
        );
        let core_task = tokio::task::spawn_local(core.run());
        let compositor_task = tokio::task::spawn_local(async move {
            super::run_compositor(
                &mut compositor,
                &mut notifications,
                async { Ok(()) },
                async { Ok(()) },
                OwnerStop { requested },
            )
            .await
        });
        Self {
            core_handle,
            publications,
            presentations,
            display_reads,
            stop,
            core_task,
            compositor_task,
        }
    }

    pub(in crate::platform::macos) async fn shutdown(self) {
        self.stop.send_replace(true);
        self.compositor_task.await.unwrap().unwrap();
        self.core_handle.request_stop();
        self.core_task.await.unwrap();
    }
}
