use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dome_core::test_harness::{TestCore, TestEffects};
use dome_core::{
    DomeUpdate, Logical, MonitorHandle, PixelRect, PublishedState, ReportedMonitor, WindowHandle,
};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;
use tracing::instrument::Instrumented;

use super::{Compositor, receive_display_prefix};
use crate::platform::macos::EventSender;
use crate::platform::macos::appkit::SimulatedNativeServices;
use crate::platform::macos::appkit::tests::{ShellCommand, ShellCommands, desktop_shell_channel};
use crate::platform::macos::window_server::{
    NativeWindowServer, SimulatedWindowServer, WindowMetadata, WindowNotification,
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
mod restoration;
mod settling;
mod topology;
mod workspace_coordination;

#[test]
fn display_prefix_excludes_appends() {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    sender.send(1).unwrap();
    sender.send(2).unwrap();

    let mut prefix = receive_display_prefix(&mut receiver);
    assert_eq!(prefix.next(), Some(1));
    sender.send(3).unwrap();
    assert_eq!(prefix.collect::<Vec<_>>(), [2]);
    assert_eq!(receiver.try_recv().unwrap(), 3);
}

const AREA: PixelRect<Logical> = PixelRect::new(0, 20, 1200, 780);

fn tiled_windows(
    layout: &dome_core::MonitorLayout<Logical>,
) -> &[(WindowHandle, dome_core::WorkspaceEntry<Logical>)] {
    match layout {
        dome_core::MonitorLayout::Tiled { windows, .. } => windows,
        dome_core::MonitorLayout::Fullscreen { .. } => &[],
    }
}

fn fullscreen_placement(
    state: &PublishedState<Logical>,
    window: WindowHandle,
) -> Option<(PixelRect<Logical>, dome_core::SizeLimits<Logical>)> {
    state
        .monitors
        .iter()
        .find_map(|monitor| match &monitor.layout {
            dome_core::MonitorLayout::Fullscreen {
                window: covering,
                rectangle,
                limits,
            } if *covering == window => Some((*rectangle, *limits)),
            _ => None,
        })
}
const INITIAL: PixelRect<Logical> = PixelRect::new(70, 90, 300, 200);
const PROCESS_ID: i32 = -41;

pub(in crate::platform::macos) fn primary_monitor() -> ReportedMonitor<Logical> {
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

fn native_window_server(
    windows: &SimulatedWindowServer,
    services: SimulatedNativeServices,
) -> (
    Rc<NativeWindowServer>,
    UnboundedReceiver<Instrumented<WindowNotification>>,
) {
    let (sender, events) = EventSender::channel();
    NativeWindowServer::new(
        windows.suspended.clone(),
        Box::new(services),
        sender,
        events,
    )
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

pub(in crate::platform::macos) struct CompositorHarness {
    pub(in crate::platform::macos) core: TestCore<Logical>,
    compositor: Compositor,
    pub(in crate::platform::macos) server: Rc<NativeWindowServer>,
    pub(in crate::platform::macos) windows: SimulatedWindowServer,
    services: SimulatedNativeServices,
    display_reads:
        EventSender<anyhow::Result<Vec<crate::platform::macos::appkit::MonitorObservation>>>,
    presentations: ShellCommands,
    notifications: UnboundedReceiver<Instrumented<WindowNotification>>,
    effects: Rc<RefCell<TestEffects>>,
    pub(in crate::platform::macos) latest: PublishedState<Logical>,
    now: Instant,
}

impl CompositorHarness {
    pub(in crate::platform::macos) async fn start(
        source: &str,
        monitors: Vec<ReportedMonitor<Logical>>,
        windows: SimulatedWindowServer,
    ) -> Self {
        Self::start_with_animation(source, monitors, windows, false).await
    }

    async fn start_with_animation(
        source: &str,
        monitors: Vec<ReportedMonitor<Logical>>,
        windows: SimulatedWindowServer,
        animation_enabled: bool,
    ) -> Self {
        let services = SimulatedNativeServices::new();
        let (server, notifications) = native_window_server(&windows, services.clone());
        Self::start_with_server(
            source,
            monitors,
            windows,
            (services, server, notifications),
            true,
            animation_enabled,
        )
        .await
    }

    async fn start_initially_paused(
        source: &str,
        monitors: Vec<ReportedMonitor<Logical>>,
        windows: SimulatedWindowServer,
    ) -> Self {
        let services = SimulatedNativeServices::new();
        let (server, notifications) = native_window_server(&windows, services.clone());
        Self::start_with_server(
            source,
            monitors,
            windows,
            (services, server, notifications),
            false,
            false,
        )
        .await
    }

    async fn start_with_server(
        source: &str,
        monitors: Vec<ReportedMonitor<Logical>>,
        windows: SimulatedWindowServer,
        native_window_server: (
            SimulatedNativeServices,
            Rc<NativeWindowServer>,
            UnboundedReceiver<Instrumented<WindowNotification>>,
        ),
        finish_initial_learning_pause: bool,
        animation_enabled: bool,
    ) -> Self {
        let (services, server, notifications) = native_window_server;
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        let source = format!(
            "local config = (function() {source} end)(); config.animation_enabled = {animation_enabled}; return config"
        );
        effects
            .borrow_mut()
            .files
            .insert("compositor-config.lua".into(), source);
        let primary = monitors[0].handle;
        let mut core = TestCore::new(
            "compositor-config.lua".into(),
            "compositor-layout.lua".into(),
            monitors.clone(),
            primary,
            effects.clone(),
        )
        .await
        .unwrap();
        let updates = core.subscribe();
        let (presentation, presentations) = desktop_shell_channel();
        let (display_reads, display_events) = EventSender::channel();
        let mut compositor = Compositor::new(
            server.clone(),
            updates,
            core.handle(),
            display_events,
            presentation,
            monitors.len(),
        );
        let now = Instant::now();
        let latest = core.step(now).state;
        compositor.clock(now);
        if finish_initial_learning_pause {
            compositor.finish_initial_learning_pause();
        }
        Self {
            core,
            compositor,
            server,
            windows,
            services,
            display_reads,
            presentations,
            notifications,
            effects,
            latest,
            now,
        }
    }

    pub(in crate::platform::macos) fn handle(&self) -> dome_core::CoreHandle<Logical> {
        self.core.handle()
    }

    /// The time the harness passes to Core and the compositor.
    pub(in crate::platform::macos) fn now(&self) -> Instant {
        self.now
    }

    /// Deadlines that pass are handled only at the next step, clock or notification.
    pub(in crate::platform::macos) fn advance(&mut self, duration: Duration) {
        self.now += duration;
    }

    fn apply_layout_source(&mut self, source: &str) {
        self.effects
            .borrow_mut()
            .files
            .insert("compositor-layout.lua".into(), source.into());
        self.handle()
            .handle_action(dome_ipc::action::Action::ApplyLayout);
        self.step();
    }

    pub(in crate::platform::macos) fn step(&mut self) -> DomeUpdate<Logical> {
        let update = self.core.step(self.now);
        self.latest = update.state.clone();
        self.compositor.clock(self.now);
        update
    }

    async fn deliver_notification(&mut self) {
        let notification = self
            .notifications
            .recv()
            .await
            .expect("native notification stream closed");
        self.notification(notification.into_inner());
    }

    pub(in crate::platform::macos) fn deliver_notifications(&mut self) {
        while let Ok(notification) = self.notifications.try_recv() {
            self.compositor
                .notification(notification.into_inner(), self.now);
        }
    }

    fn notification(&mut self, notification: WindowNotification) {
        self.compositor.notification(notification, self.now);
    }

    fn clock(&mut self) {
        self.compositor.clock(self.now);
    }

    fn display_read(
        &mut self,
        result: anyhow::Result<Vec<crate::platform::macos::appkit::MonitorObservation>>,
    ) {
        self.display_reads.send(result).unwrap();
        self.clock();
    }

    fn finish_initial_learning_pause(&mut self) {
        self.compositor.finish_initial_learning_pause();
    }

    fn update_native_focus(&mut self, window: Option<WindowHandle>) {
        self.compositor.update_native_focus(window);
    }

    fn take_presentations(&mut self) -> Vec<ShellCommand> {
        self.presentations.drain()
    }

    pub(in crate::platform::macos) fn shutdown(mut self) {
        self.compositor.shutdown();
        self.core.stop(self.now);
    }
}
