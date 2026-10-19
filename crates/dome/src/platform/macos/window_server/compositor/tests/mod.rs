use std::rc::Rc;

use dome_core::{
    CoreHandle, Dome, DomeUpdate, Logical, MonitorHandle, PixelRect, PlatformOperations,
    PublishedState, ReportedMonitor, WindowHandle,
};
use futures::{StreamExt, stream::BoxStream};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinHandle;

use super::Compositor;
use crate::platform::macos::EventSender;
use crate::platform::macos::appkit::{
    DesktopShellCommand, SimulatedNativeServices, tests::desktop_shell_channel,
};
use crate::platform::macos::window_server::{
    NativeState, NativeWindowServer, SimulatedWindowServer, WindowMetadata, WindowNotification,
    WindowObservation,
};

mod admission_rules;
mod border_sampling;
mod commands;
mod correction;
mod focus;
mod fullscreen;
mod geometry;
mod hiding;
mod monitors;
mod movement;
mod observations;
mod presentation;
mod protocol;
mod restoration;
mod settling;
mod topology;
mod workspace_coordination;

const AREA: PixelRect<Logical> = PixelRect::new(0, 20, 1200, 780);
const INITIAL: PixelRect<Logical> = PixelRect::new(70, 90, 300, 200);
const PROCESS_ID: i32 = -41;

fn primary_monitor() -> ReportedMonitor<Logical> {
    ReportedMonitor {
        handle: MonitorHandle::new(10),
        device_name: "Primary".into(),
        bounds: PixelRect::new(0, 0, 1200, 800).to_dimension(),
        work_area: AREA,
        scale: Some(2.0),
        cg_display_id: Some(10),
        gdi_device: None,
    }
}

async fn configured_core(
    source: &str,
    monitors: Vec<ReportedMonitor<Logical>>,
) -> (Dome<Logical>, CoreHandle<Logical>) {
    let source = source.to_owned();
    let operations = PlatformOperations {
        read_file: Box::new(move |path| {
            let result = if path == "compositor-config.lua" {
                Ok(source.clone())
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound).into())
            };
            Box::pin(async move { result })
        }),
        save_layout: Box::new(|_, _| panic!("unexpected persistence in compositor test")),
        execute: Box::new(|_, _| panic!("unexpected command in compositor test")),
        launch_completion: Box::new(|_, _| panic!("unexpected launch in compositor test")),
        set_log_level: Box::new(|_| {}),
        sync_login_item: Box::new(|_| {}),
        exit: Box::new(|| panic!("unexpected exit in compositor test")),
    };
    let primary = monitors[0].handle;
    Dome::new(
        "compositor-config.lua".into(),
        "unused-layout.json".into(),
        monitors,
        primary,
        operations,
        Box::new(NoKeymaps),
    )
    .await
    .unwrap()
}

struct NoKeymaps;

impl dome_core::KeymapEffects for NoKeymaps {
    fn switch_mode(&mut self, _: &str) {}

    fn update_keymaps(
        &mut self,
        _: std::collections::HashMap<
            String,
            std::collections::HashSet<dome_core::config::Keystroke>,
        >,
    ) {
    }
}

fn native_window_server(
    windows: &SimulatedWindowServer,
    services: SimulatedNativeServices,
) -> (
    Rc<NativeWindowServer>,
    UnboundedReceiver<WindowNotification>,
) {
    let (sender, events) = EventSender::channel();
    let (state, notifications) = NativeState::new(windows.suspended.clone(), sender);
    let server = NativeWindowServer::assemble(state, events, Box::new(services));
    (server, notifications)
}

fn observed_window(id: WindowHandle, rectangle: PixelRect<Logical>) -> WindowObservation {
    WindowObservation {
        id,
        pid: PROCESS_ID,
        metadata: WindowMetadata {
            title: Some(format!("Document {}", id.get())),
            app_name: Some("Editor".into()),
            bundle_id: Some("test.editor".into()),
        },
        valid: true,
        minimized: Some(false),
        native_fullscreen: Some(false),
        role: Some("AXWindow".into()),
        subrole: Some("AXStandardWindow".into()),
        is_root: true,
        position_settable: true,
        size_settable: true,
        main_settable: true,
        rect: Some(rectangle),
        corner_radius: None,
    }
}

struct CompositorConsumer {
    compositor: Compositor,
    updates: futures::channel::mpsc::UnboundedSender<DomeUpdate<Logical>>,
    presentations: UnboundedReceiver<DesktopShellCommand>,
    initial_state: PublishedState<Logical>,
    core_handle: CoreHandle<Logical>,
    core_task: JoinHandle<()>,
    _core_publications: BoxStream<'static, DomeUpdate<Logical>>,
}

impl CompositorConsumer {
    async fn new(server: Rc<NativeWindowServer>, monitors: Vec<ReportedMonitor<Logical>>) -> Self {
        let monitor_count = monitors.len();
        let (mut core, core_handle) = configured_core("return {}", monitors).await;
        let mut core_publications = core.subscribe().boxed();
        let core_task = tokio::task::spawn_local(core.run());
        let initial_state = core_publications.next().await.unwrap().state;
        let (updates, receiver) = futures::channel::mpsc::unbounded();
        let (presentation_handle, presentations) = desktop_shell_channel();
        let (_, display_events) = EventSender::channel();
        let compositor = Compositor::new(
            server,
            receiver.boxed(),
            core_handle.clone(),
            display_events,
            presentation_handle,
            monitor_count,
        );
        Self {
            compositor,
            updates,
            presentations,
            initial_state,
            core_handle,
            core_task,
            _core_publications: core_publications,
        }
    }

    async fn stop_core(self) {
        self.core_handle.request_stop();
        self.core_task.await.unwrap();
    }
}
