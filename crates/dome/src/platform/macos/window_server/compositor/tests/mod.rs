use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dome_core::test_harness::{TestEffects, TestOwner};
use dome_core::{
    DomeUpdate, Logical, MonitorHandle, PixelRect, PublishedState, ReportedMonitor, WindowHandle,
    WorkspaceEntry,
};
use futures::FutureExt;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

use super::Compositor;
use crate::platform::macos::EventSender;
use crate::platform::macos::appkit::SimulatedNativeServices;
use crate::platform::macos::appkit::tests::{ShellCommand, ShellCommands, desktop_shell_channel};
use crate::platform::macos::window_server::{
    AttributeOutcome, NativeState, NativeWindowServer, SimulatedWindowServer, WindowMetadata,
    WindowNotification, WindowObservation,
};
use crate::platform::overlay_scene::{NativeRepresentation, OverlayScene};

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

const AREA: PixelRect<Logical> = PixelRect::new(0, 20, 1200, 780);

/// The windows of a tiled layout. A fullscreen layout has none.
fn tiled_windows(
    layout: &dome_core::MonitorLayout<Logical>,
) -> &[(WindowHandle, dome_core::WorkspaceEntry<Logical>)] {
    match layout {
        dome_core::MonitorLayout::Tiled { windows, .. } => windows,
        dome_core::MonitorLayout::Fullscreen { .. } => &[],
    }
}

/// The fitted rectangle and limits of `window` when it covers a monitor in fullscreen.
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

/// Returns the window's entry in a workspace that a monitor currently displays.
fn displayed_entry(
    scene: &OverlayScene<Logical>,
    id: WindowHandle,
) -> Option<&WorkspaceEntry<Logical>> {
    let state = scene.logical().unwrap();
    state
        .monitors
        .iter()
        .flat_map(|monitor| tiled_windows(&monitor.layout))
        .find_map(|(handle, entry)| (*handle == id).then_some(entry))
}

fn representation(
    scene: &OverlayScene<Logical>,
    id: WindowHandle,
) -> Option<&NativeRepresentation<Logical>> {
    scene
        .native_appearance(&id)
        .map(|appearance| &appearance.representation)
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
            role: Some(dome_core::AttributeValue::Value("AXWindow".into())),
            subrole: Some(dome_core::AttributeValue::Value("AXStandardWindow".into())),
            position_settable: Some(true),
            size_settable: Some(true),
            main_settable: Some(true),
        },
        valid: true,
        minimized: AttributeOutcome::Value(false),
        native_fullscreen: Some(false),
        role: AttributeOutcome::Value("AXWindow".into()),
        subrole: AttributeOutcome::Value("AXStandardWindow".into()),
        is_root: Some(true),
        position_settable: Some(true),
        size_settable: Some(true),
        main_settable: Some(true),
        rect: Some(rectangle),
        corner_radius: None,
    }
}

pub(in crate::platform::macos) struct CompositorHarness {
    pub(in crate::platform::macos) core: TestOwner<Logical>,
    compositor: Compositor,
    pub(in crate::platform::macos) server: Rc<NativeWindowServer>,
    pub(in crate::platform::macos) windows: SimulatedWindowServer,
    services: SimulatedNativeServices,
    display_reads:
        EventSender<anyhow::Result<Vec<crate::platform::macos::appkit::MonitorObservation>>>,
    presentations: ShellCommands,
    notifications: UnboundedReceiver<WindowNotification>,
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
        let services = SimulatedNativeServices::new();
        let (server, notifications) = native_window_server(&windows, services.clone());
        Self::start_with_server(
            source,
            monitors,
            windows,
            services,
            server,
            notifications,
            true,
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
            services,
            server,
            notifications,
            false,
        )
        .await
    }

    async fn start_with_server(
        source: &str,
        monitors: Vec<ReportedMonitor<Logical>>,
        windows: SimulatedWindowServer,
        services: SimulatedNativeServices,
        server: Rc<NativeWindowServer>,
        notifications: UnboundedReceiver<WindowNotification>,
        finish_initial_learning_pause: bool,
    ) -> Self {
        let effects = Rc::new(RefCell::new(TestEffects::default()));
        effects
            .borrow_mut()
            .files
            .insert("compositor-config.lua".into(), source.into());
        let primary = monitors[0].handle;
        let mut core = TestOwner::new(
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

    /// Moves the harness time forward. Nothing runs until the next step, clock or notification.
    pub(in crate::platform::macos) fn advance(&mut self, duration: Duration) {
        self.now += duration;
    }

    fn apply_layout_source(&mut self, source: &str) {
        self.effects
            .borrow_mut()
            .files
            .insert("compositor-layout.lua".into(), source.into());
        let completion = self.handle().apply_layout();
        self.step();
        completion
            .now_or_never()
            .expect("layout applied during step")
            .unwrap();
    }

    /// Steps Core once at the harness time, then clocks the compositor at the same time.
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
        self.notification(notification);
    }

    pub(in crate::platform::macos) fn deliver_notifications(&mut self) {
        while let Ok(notification) = self.notifications.try_recv() {
            self.compositor.notification(notification, self.now);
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
