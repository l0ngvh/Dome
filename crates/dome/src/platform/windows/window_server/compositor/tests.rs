use super::*;
use crate::action::{Action, FocusTarget, MoveTarget, ToggleTarget};
use crate::platform::overlay_scene::OverlayScene;
use crate::platform::windows::overlays::{SinkOrder, scene::render_inputs};
use crate::platform::windows::win32::{DesktopShellCommand, MonitorInfo};
use crate::platform::windows::window_server::tests::model::{OFFSCREEN_POS, SimulatedWindowServer};
use crate::platform::windows::window_server::{
    NativeEvent, ShowCmd, WindowMetadata, WindowObservation, WindowOperations,
};
use dome_core::WorkspaceEntry;
use std::cell::RefCell;
use std::process::Output;
use windows::Win32::UI::WindowsAndMessaging::{
    WS_CHILD, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};

mod fullscreen;

const AREA: PixelRect<Physical> = PixelRect::new(0, 0, 1600, 1000);

/// The windows of a tiled layout. A fullscreen layout has none.
fn tiled_windows(
    layout: &dome_core::MonitorLayout<Physical>,
) -> &[(WindowHandle, WorkspaceEntry<Physical>)] {
    match layout {
        dome_core::MonitorLayout::Tiled { windows, .. } => windows,
        dome_core::MonitorLayout::Fullscreen { .. } => &[],
    }
}

/// The fitted rectangle and limits of `window` when it covers a monitor in fullscreen.
fn fullscreen_placement(
    state: &PublishedState<Physical>,
    window: WindowHandle,
) -> Option<(PixelRect<Physical>, SizeLimits<Physical>)> {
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
const INITIAL: PixelRect<Physical> = PixelRect::new(90, 70, 300, 240);

struct CoreCompositor {
    native_tasks: tokio::task::LocalSet,
    core: dome_core::test_harness::TestOwner<Physical>,
    compositor: Compositor,
    windows: Rc<SimulatedWindowServer>,
    scene: OverlayScene<Physical>,
    presentations: UnboundedReceiver<DesktopShellCommand>,
    sink_focus_requests: Vec<dome_core::core_handle::FocusTrace>,
    now: Instant,
    _stop: tokio::sync::watch::Sender<bool>,
}

impl CoreCompositor {
    async fn new(monitors: Vec<MonitorInfo>) -> Self {
        Self::with_configuration(monitors, "return { border_size = 0 }", "return {}").await
    }

    async fn with_configuration(
        monitors: Vec<MonitorInfo>,
        configuration: &str,
        layouts: &str,
    ) -> Self {
        let effects = Rc::new(RefCell::new(dome_core::test_harness::TestEffects::default()));
        {
            let mut effects = effects.borrow_mut();
            effects
                .files
                .insert("config.lua".to_owned(), configuration.to_owned());
            effects
                .files
                .insert("layout.lua".to_owned(), layouts.to_owned());
        }
        let mut core = dome_core::test_harness::TestOwner::<Physical>::new(
            "config.lua".to_owned(),
            "layout.lua".to_owned(),
            monitors.iter().map(Into::into).collect(),
            MonitorHandle::new(1),
            effects,
        )
        .await
        .unwrap();
        let updates = core.subscribe().boxed();
        let core_handle = core.handle();
        let (presentation_sender, presentations) = tokio::sync::mpsc::unbounded_channel();
        let (stop_sender, stop_receiver) = tokio::sync::watch::channel(false);
        let windows = Rc::new(SimulatedWindowServer::new());
        *windows.configured_monitors.borrow_mut() = monitors;
        let (window_server, operations, observations) =
            crate::platform::windows::window_server::tests::simulated_server(windows.clone());
        let (_display_sender, display_events) = EventSender::channel();
        let (shutdown, _shutdown_receiver) = EventSender::channel();
        let compositor = Compositor::new(
            (window_server, operations, observations),
            updates,
            display_events,
            core_handle,
            DesktopShellHandle::from_sender(presentation_sender),
            shutdown,
            OwnerStop {
                requested: stop_receiver,
            },
        );
        let mut fixture = Self {
            native_tasks: tokio::task::LocalSet::new(),
            core,
            compositor,
            windows,
            scene: OverlayScene::new(),
            presentations,
            sink_focus_requests: Vec::new(),
            now: Instant::now(),
            _stop: stop_sender,
        };
        fixture.receive_publication(|_| {}).await;
        fixture
    }

    fn advance(&mut self, duration: Duration) {
        self.now += duration;
    }

    async fn receive_publication(&mut self, mut check: impl FnMut(&OverlayScene<Physical>)) {
        let update = self.core.step(self.now);
        self.scene.replace_logical_state(update.state);
        check(&self.scene);
        let compositor = &mut self.compositor;
        let now = self.now;
        self.native_tasks
            .run_until(async { compositor.clock(now) })
            .await;
        self.apply_presentations(&mut check);
    }

    fn apply_presentations(&mut self, mut check: impl FnMut(&OverlayScene<Physical>)) {
        while let Ok(command) = self.presentations.try_recv() {
            self.present(command);
            check(&self.scene);
        }
    }

    async fn drain_native_tasks(&mut self) {
        let tasks = std::mem::replace(&mut self.native_tasks, tokio::task::LocalSet::new());
        tasks.await;
    }

    async fn consume_native_event(&mut self, event: NativeEvent) {
        let server = self.compositor.window_server.clone();
        let now = self.now;
        self.native_tasks
            .run_until(async move { server.consume_event(event, now) })
            .await;
    }

    async fn consume_elapsed_native_events(&mut self) {
        let server = self.compositor.window_server.clone();
        let now = self.now;
        self.native_tasks
            .run_until(async move { server.consume_elapsed_events(now) })
            .await;
    }

    async fn deliver_native_notifications(&mut self) {
        self.drain_native_tasks().await;
        while let Ok(notification) = self.compositor.notifications.try_recv() {
            let compositor = &mut self.compositor;
            let now = self.now;
            self.native_tasks
                .run_until(async { compositor.notification(notification, now) })
                .await;
        }
    }

    async fn shutdown(self) {
        let Self {
            native_tasks,
            mut core,
            compositor,
            windows,
            scene,
            presentations,
            sink_focus_requests,
            now,
            _stop,
        } = self;
        drop(native_tasks);
        core.stop(now);
        drop(compositor);
        drop(windows);
        drop(scene);
        drop(presentations);
        drop(sink_focus_requests);
        drop(_stop);
    }

    fn present(&mut self, command: DesktopShellCommand) {
        match command {
            DesktopShellCommand::NativePresentation(update) => {
                self.scene.update_native_appearance(update);
            }
            DesktopShellCommand::FocusSink(trace) => self.sink_focus_requests.push(trace),
            _ => panic!("unexpected desktop shell command"),
        }
        render_inputs(&self.scene).expect("renderable scene");
    }

    async fn admit(&mut self) -> WindowHandle {
        let id = self.windows.spawn(INITIAL);
        let (window, rect, monitor) = self.windows.read_window_facts(id).unwrap();
        self.admit_observation(window, rect, monitor).await;
        let inputs = render_inputs(&self.scene).unwrap();
        assert!(self.scene.logical().unwrap().windows.contains_key(&id));
        assert!(inputs.reported_frames.contains_key(&id));
        assert!(matches!(
            displayed_entry(&self.scene, id),
            Some(WorkspaceEntry::Tiling { visible_rectangle, .. }) if !visible_rectangle.is_empty()
        ));
        assert_ne!(self.windows.frame(id), INITIAL);
        id
    }

    async fn admit_observation_from_rect(&mut self, rect: PixelRect<Physical>) -> WindowHandle {
        let id = self.windows.spawn(rect);
        let (window, rect, monitor) = self.windows.read_window_facts(id).unwrap();
        self.admit_observation(window, rect, monitor).await;
        id
    }

    async fn admit_observation(
        &mut self,
        window: WindowObservation,
        rect: PixelRect<Physical>,
        _monitor: MonitorHandle,
    ) {
        let id = window.id;
        self.windows.external_move(id, rect);
        self.windows.set_observation(window);
        self.consume_native_event(NativeEvent::WindowCreated(id))
            .await;
        self.deliver_native_notifications().await;
        self.receive_publication(|_| {}).await;
    }

    async fn notify(&mut self, notification: WindowNotification) {
        let compositor = &mut self.compositor;
        let now = self.now;
        self.native_tasks
            .run_until(async { compositor.notification(notification, now) })
            .await;
        self.receive_publication(|_| {}).await;
    }

    async fn action(&mut self, action: Action) {
        let completion = self
            .compositor
            .core_handle
            .handle_action_with_completion(action);
        self.receive_publication(|_| {}).await;
        completion
            .now_or_never()
            .expect("action handled during the step")
            .expect("action completion");
    }

    async fn refresh_monitors(&mut self) {
        let compositor = &mut self.compositor;
        self.native_tasks
            .run_until(async { compositor.start_monitor_read() })
            .await;
        self.drain_native_tasks().await;
        let monitors = self
            .compositor
            .monitor_results
            .recv()
            .await
            .expect("monitor read completion");
        let compositor = &mut self.compositor;
        self.native_tasks
            .run_until(async { compositor.finish_monitor_read(monitors) })
            .await;
        self.deliver_native_notifications().await;
        self.receive_publication(|_| {}).await;
    }

    async fn replace_monitors(&mut self, monitors: Vec<MonitorInfo>) {
        *self.windows.configured_monitors.borrow_mut() = monitors;
        self.refresh_monitors().await;
    }

    async fn reload_configuration(&mut self, configuration: &str) {
        self.core
            .effects()
            .borrow_mut()
            .files
            .insert("config.lua".to_owned(), configuration.to_owned());
        self.compositor.core_handle.reload();
        self.receive_publication(|_| {}).await;
    }
}

fn display(index: isize, name: &str, area: PixelRect<Physical>) -> MonitorInfo {
    display_with_scale(index, name, area, Some(1.0))
}

fn display_with_scale(
    index: isize,
    name: &str,
    area: PixelRect<Physical>,
    scale: Option<f64>,
) -> MonitorInfo {
    MonitorInfo {
        handle: MonitorHandle::new(index),
        name: name.to_owned(),
        gdi_device: format!(r"\\.\DISPLAY{index}"),
        bounds: area.to_dimension(),
        work_area: area,
        scale,
        is_primary: index == 1,
    }
}

async fn controlled(future: impl std::future::Future<Output = ()>) {
    tokio::task::LocalSet::new().run_until(future).await;
}

fn assert_retired(scene: &OverlayScene<Physical>, retired: WindowHandle) {
    let inputs = render_inputs(scene).unwrap();
    assert!(!scene.logical().unwrap().windows.contains_key(&retired));
    assert!(scene.native_appearance(&retired).is_none());
    assert!(!inputs.reported_frames.contains_key(&retired));
    assert!(displayed_entry(scene, retired).is_none());
    assert!(fullscreen_placement(scene.logical().unwrap(), retired).is_none());
    assert!(!inputs.taskbar.contains_key(&retired));
    assert!(!matches!(inputs.sink_order, SinkOrder::Below(id) if id == retired));
}

/// The window's entry in the tiled layout that a monitor currently shows. A window that covers
/// a monitor in fullscreen has no entry, so `fullscreen_placement` reports it instead.
fn displayed_entry(
    scene: &OverlayScene<Physical>,
    id: WindowHandle,
) -> Option<&WorkspaceEntry<Physical>> {
    scene
        .logical()
        .unwrap()
        .monitors
        .iter()
        .flat_map(|monitor| tiled_windows(&monitor.layout))
        .find_map(|(handle, entry)| (*handle == id).then_some(entry))
}

async fn minimize_through_native_observation(owner: &mut CoreCompositor, id: WindowHandle) {
    owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();
    owner
        .notify(WindowNotification::ImmediateMovementObserved(
            owner.windows.observe_movement(id, owner.now),
        ))
        .await;
    assert!(owner.scene.logical().unwrap().windows[&id].minimized);
}

async fn advance_core(owner: &mut CoreCompositor, duration: Duration) {
    owner.advance(duration);
    owner.consume_elapsed_native_events().await;
    owner.deliver_native_notifications().await;
    owner.receive_publication(|_| {}).await;
}

fn observed_window(
    owner: &CoreCompositor,
    id: WindowHandle,
    dragged_at: Option<Instant>,
) -> WindowNotification {
    let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
    WindowNotification::WindowObserved {
        window,
        elevated: false,
        rect,
        monitor,
        dragged_at,
        read_started_at: owner.now,
    }
}

async fn deliver_settled_read(owner: &mut CoreCompositor, id: WindowHandle) {
    owner.windows.set_readable(id, false);
    owner
        .consume_native_event(NativeEvent::LocationChanged {
            hwnd_id: id,
            observed_at: owner.now,
        })
        .await;
    owner.deliver_native_notifications().await;
    owner.receive_publication(|_| {}).await;
    owner.windows.set_readable(id, true);
    owner.advance(Duration::from_millis(210));
    owner.consume_elapsed_native_events().await;
    owner.deliver_native_notifications().await;
    owner.receive_publication(|_| {}).await;
}

async fn deliver_expiry_read(owner: &mut CoreCompositor) {
    advance_core(owner, Duration::from_millis(210)).await;
    owner.deliver_native_notifications().await;
    owner.receive_publication(|_| {}).await;
}

async fn minimize_through_core(owner: &mut CoreCompositor, id: WindowHandle) {
    advance_core(owner, Duration::from_millis(210)).await;
    minimize_through_native_observation(owner, id).await;
}

fn tiling_frame(owner: &CoreCompositor, id: WindowHandle) -> PixelRect<Physical> {
    let state = owner.scene.logical().unwrap();
    if let Some((rectangle, _)) = fullscreen_placement(state, id) {
        return rectangle;
    }
    state
        .monitors
        .iter()
        .flat_map(|monitor| tiled_windows(&monitor.layout))
        .find_map(|(window, entry)| {
            (*window == id).then(|| match entry {
                WorkspaceEntry::Tiling { rectangle, .. } => *rectangle,
                WorkspaceEntry::Float { .. } => owner.windows.frame(id),
            })
        })
        .expect("window placement")
}

fn assert_minimized(scene: &OverlayScene<Physical>, id: WindowHandle) {
    assert!(scene.logical().unwrap().windows[&id].minimized);
    assert!(scene.native_appearance(&id).is_some());
    let inputs = render_inputs(scene).unwrap();
    assert!(!inputs.reported_frames.contains_key(&id));
    assert!(displayed_entry(scene, id).is_none());
    assert!(fullscreen_placement(scene.logical().unwrap(), id).is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn ordinary_minimization_routes_publish_the_same_core_outcome() {
    controlled(async {
        for route in [
            "movement",
            "drag_end",
            "window_observed",
            "settled_read",
            "expiry_read",
        ] {
            let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = owner.admit().await;
            advance_core(&mut owner, Duration::from_millis(210)).await;
            owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();
            match route {
                "movement" => {
                    let notification = WindowNotification::ImmediateMovementObserved(
                        owner.windows.observe_movement(id, owner.now),
                    );
                    owner.notify(notification).await;
                }
                "drag_end" => {
                    let notification = observed_window(&owner, id, Some(owner.now));
                    owner.notify(notification).await;
                }
                "window_observed" => {
                    let notification = observed_window(&owner, id, None);
                    owner.notify(notification).await;
                }
                "settled_read" => deliver_settled_read(&mut owner, id).await,
                "expiry_read" => deliver_expiry_read(&mut owner).await,
                _ => unreachable!(),
            }
            assert!(
                owner.scene.logical().unwrap().windows[&id].minimized,
                "{route}"
            );
            assert_minimized(&owner.scene, id);
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn logically_minimized_restoration_routes_publish_the_same_core_outcome() {
    controlled(async {
        for route in [
            "movement",
            "drag_end",
            "window_observed",
            "settled_read",
            "expiry_read",
        ] {
            let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = owner.admit().await;
            advance_core(&mut owner, Duration::from_millis(210)).await;
            minimize_through_native_observation(&mut owner, id).await;
            owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
            owner.windows.external_move(id, AREA);
            if route != "expiry_read" {
                advance_core(&mut owner, Duration::from_millis(210)).await;
            }
            match route {
                "movement" => {
                    let notification = WindowNotification::ImmediateMovementObserved(
                        owner.windows.observe_movement(id, owner.now),
                    );
                    owner.notify(notification).await;
                }
                "drag_end" => {
                    let notification = observed_window(&owner, id, Some(owner.now));
                    owner.notify(notification).await;
                }
                "window_observed" => {
                    let notification = observed_window(&owner, id, None);
                    owner.notify(notification).await;
                }
                "settled_read" => deliver_settled_read(&mut owner, id).await,
                "expiry_read" => deliver_expiry_read(&mut owner).await,
                _ => unreachable!(),
            }
            assert!(
                !owner.scene.logical().unwrap().windows[&id].minimized,
                "{route}"
            );
            assert!(
                render_inputs(&owner.scene)
                    .unwrap()
                    .reported_frames
                    .contains_key(&id)
            );
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn minimized_evidence_during_submission_suppression_has_no_logical_effect() {
    controlled(async {
        for route in ["movement", "drag_end", "window_observed", "placement"] {
            let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = owner.admit().await;
            owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();
            let notification = match route {
                "movement" => WindowNotification::ImmediateMovementObserved(
                    owner.windows.observe_movement(id, owner.now),
                ),
                "drag_end" => observed_window(&owner, id, Some(owner.now)),
                "window_observed" => observed_window(&owner, id, None),
                "placement" => WindowNotification::PlacementChanged {
                    window_id: id,
                    read_started_at: owner.now,
                    placement: Some(super::super::PlacementObservation::Minimized),
                    constraints: None,
                },
                _ => unreachable!(),
            };
            owner.notify(notification).await;
            assert!(
                !owner.scene.logical().unwrap().windows[&id].minimized,
                "{route}"
            );
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn ordinary_minimize_then_restore_joins_the_active_workspace() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let id = owner.admit().await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        minimize_through_native_observation(&mut owner, id).await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, AREA);
        advance_core(&mut owner, Duration::from_millis(210)).await;
        let notification = WindowNotification::ImmediateMovementObserved(
            owner.windows.observe_movement(id, owner.now),
        );
        owner.notify(notification).await;

        let state = owner.scene.logical().unwrap();
        assert!(!state.windows[&id].minimized);
        assert!(state.workspaces.iter().any(|workspace| {
            workspace.name == "away"
                && state.windows[&id].workspace == Some(workspace.id)
                && state.monitors.iter().any(|monitor| {
                    monitor.active_workspace == workspace.id
                        && tiled_windows(&monitor.layout)
                            .iter()
                            .any(|(window, _)| *window == id)
                })
        }));
        owner.shutdown().await;
    })
    .await;
}

// The former minimized Core set_focus fixture case is deliberately absent. It panics in
// Hub::intent_set_focus; the accepted design records that production issue rather than
// fabricating fixture membership to mask it.

#[tokio::test(flavor = "current_thread")]
async fn admission_rejects_ineligible_windows_and_accepts_application_styles() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        for condition in 0..6 {
            let id = owner.windows.spawn(INITIAL);
            let (mut window, mut rect, monitor) = owner.windows.read_window_facts(id).unwrap();
            match condition {
                0 => window.state.visible = false,
                1 => window.state.minimized = true,
                2 => window.state.cloaked = true,
                3 => window.state.style = WS_CHILD.0,
                4 => rect = PixelRect::new(90, 70, 0, 240),
                5 => rect = PixelRect::new(90, 70, 300, 0),
                _ => unreachable!(),
            }
            owner.admit_observation(window, rect, monitor).await;
            assert!(!owner.scene.logical().unwrap().windows.contains_key(&id));
            assert!(
                !owner.compositor.records.contains_key(&id),
                "gate condition {condition} must not create a compositor record"
            );
            assert_eq!(owner.windows.frame(id), INITIAL);
        }

        let adopted = owner.windows.spawn(INITIAL);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(adopted).unwrap();
        window.state.is_root = false;
        owner.admit_observation(window, rect, monitor).await;
        assert!(
            !owner
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&adopted)
        );
        assert!(
            owner.compositor.records.contains_key(&adopted),
            "an adopted non-child window must be tracked before the default unmanages it"
        );
        assert_eq!(owner.windows.frame(adopted), INITIAL);

        for condition in 0..5 {
            let id = owner.windows.spawn(INITIAL);
            let (mut window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
            match condition {
                0 => window.state.extended_style = WS_EX_TOOLWINDOW.0,
                1 => window.state.extended_style = WS_EX_NOACTIVATE.0,
                2 => window.state.extended_style = WS_EX_TRANSPARENT.0,
                3 => window.state.extended_style = WS_EX_DLGMODALFRAME.0,
                4 => window.state.style = WS_POPUP.0,
                _ => unreachable!(),
            }
            // The hook reads styles from metadata, which a native read copies from the state.
            window.metadata.style = window.state.style;
            window.metadata.ex_style = window.state.extended_style;
            owner.admit_observation(window, rect, monitor).await;
            assert!(
                !owner.scene.logical().unwrap().windows.contains_key(&id),
                "preference condition {condition}: expected unmanaged"
            );
            assert!(
                owner.compositor.records.contains_key(&id),
                "preference condition {condition}: default-unmanaged window must remain tracked"
            );
        }

        for style in [0, WS_POPUP.0 | WS_THICKFRAME.0] {
            let id = owner.windows.spawn(INITIAL);
            let (mut window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
            window.state.style = style;
            window.state.extended_style = WS_EX_APPWINDOW.0;
            owner.admit_observation(window, rect, monitor).await;
            assert!(owner.scene.logical().unwrap().windows.contains_key(&id));
            assert_ne!(owner.windows.frame(id), INITIAL);
        }

        let popup = owner.windows.spawn(AREA);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(popup).unwrap();
        window.state.style = WS_POPUP.0;
        owner.admit_observation(window, rect, monitor).await;
        let inputs = render_inputs(&owner.scene).unwrap();
        assert!(!matches!(
            displayed_entry(&owner.scene, popup),
            Some(WorkspaceEntry::Tiling { .. } | WorkspaceEntry::Float { .. })
        ));
        assert_eq!(inputs.taskbar.get(&popup), Some(&true));
        assert_eq!(owner.windows.frame(popup), AREA);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn reversible_gate_failures_start_one_detection_without_native_activation() {
    controlled(async {
        for route in ["show", "restore", "uncloak", "resize"] {
            let mut owner = CoreCompositor::with_configuration(
                vec![display(1, "primary", AREA)],
                "local runs = 0; return { border_size = 0, on_window_detected = function(window) runs = runs + 1; if runs == 1 then window:tile() else window:float() end end }",
                "return {}",
            )
            .await;
            let id = owner.windows.spawn(INITIAL);
            match route {
                "show" => owner.windows.set_visible(id, false),
                "restore" => owner.windows.set_minimized(id, true),
                "uncloak" => owner.windows.set_cloaked(id, true),
                "resize" => owner
                    .windows
                    .external_move(id, PixelRect::new(90, 70, 0, 0)),
                _ => unreachable!(),
            }
            owner
                .consume_native_event(NativeEvent::WindowCreated(id))
                .await;
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;
            assert!(!owner.compositor.records.contains_key(&id));

            match route {
                "show" => {
                    owner.windows.set_visible(id, true);
                    owner
                        .consume_native_event(NativeEvent::WindowShown(id))
                        .await;
                }
                "restore" => {
                    owner.windows.set_minimized(id, false);
                    owner
                        .consume_native_event(NativeEvent::WindowRestored { hwnd_id: id })
                        .await;
                }
                "uncloak" => {
                    owner.windows.set_cloaked(id, false);
                    owner
                        .consume_native_event(NativeEvent::WindowUncloaked(id))
                        .await;
                }
                "resize" => {
                    owner.windows.external_move(id, INITIAL);
                    owner
                        .consume_native_event(NativeEvent::LocationChanged {
                            hwnd_id: id,
                            observed_at: owner.now,
                        })
                        .await;
                    owner.advance(Duration::from_millis(101));
                    owner.consume_elapsed_native_events().await;
                }
                _ => unreachable!(),
            }
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;

            assert!(matches!(
                displayed_entry(&owner.scene, id),
                Some(WorkspaceEntry::Tiling { .. })
            ));
            assert!(
                !owner
                    .windows
                    .take_submissions()
                    .iter()
                    .any(|(_, operation)| *operation == "activate"),
                "{route} promotion must not request native activation"
            );
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn pending_full_read_retains_focus_until_drag_end_starts_detection() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.windows.spawn(INITIAL);
        let held = owner.windows.hold_window_read(id);

        owner.windows.activate(id).unwrap();
        owner.windows.take_submissions();
        owner
            .consume_native_event(NativeEvent::WindowFocused(
                id,
                dome_core::core_handle::FocusTrace::new("pending", Some(1234)),
            ))
            .await;
        owner
            .native_tasks
            .run_until(async { held.arrived.await.unwrap() })
            .await;
        while let Ok(notification) = owner.compositor.notifications.try_recv() {
            let compositor = &mut owner.compositor;
            let now = owner.now;
            owner
                .native_tasks
                .run_until(async { compositor.notification(notification, now) })
                .await;
        }
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, Some(id));
        assert!(displayed_entry(&owner.scene, id).is_none());
        assert!(fullscreen_placement(owner.scene.logical().unwrap(), id).is_none());

        assert!(
            held.reply
                .send(Err(anyhow::anyhow!("access denied")))
                .is_ok()
        );
        owner.drain_native_tasks().await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, Some(id));
        assert!(displayed_entry(&owner.scene, id).is_none());

        owner
            .consume_native_event(NativeEvent::MoveSizeStart(id))
            .await;
        owner
            .consume_native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));
        assert_eq!(owner.scene.logical().unwrap().selected_window, Some(id));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn adopted_elevated_and_owned_windows_are_default_unmanaged_and_hook_overridable() {
    controlled(async {
        for kind in ["adopted", "elevated", "owned"] {
            let mut owner = CoreCompositor::with_configuration(
                vec![display(1, "primary", AREA)],
                "return { border_size = 0, on_window_detected = function(window) if window.process == 'adopted.exe' or window.class == 'ElevatedWindow' or window.is_owned then window:tile() end end }",
                "return {}",
            )
            .await;
            let id = owner.windows.spawn(INITIAL);
            let (mut observation, _, _) = owner.windows.read_window_facts(id).unwrap();
            match kind {
                "adopted" => {
                    observation.state.is_root = false;
                    observation.metadata.process = "adopted.exe".to_owned();
                }
                "elevated" => {
                    owner.windows.set_elevated(id, true);
                    observation.metadata.class = Some("ElevatedWindow".to_owned());
                }
                "owned" => observation.metadata.is_owned = true,
                _ => unreachable!(),
            }
            owner.windows.set_observation(observation);
            owner
                .consume_native_event(NativeEvent::WindowCreated(id))
                .await;
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;
            assert!(matches!(
                displayed_entry(&owner.scene, id),
                Some(WorkspaceEntry::Tiling { .. })
            ));
            owner.shutdown().await;

            let mut default_owner =
                CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = default_owner.windows.spawn(INITIAL);
            let (mut observation, _, _) = default_owner.windows.read_window_facts(id).unwrap();
            match kind {
                "adopted" => observation.state.is_root = false,
                "elevated" => default_owner.windows.set_elevated(id, true),
                "owned" => observation.metadata.is_owned = true,
                _ => unreachable!(),
            }
            default_owner.windows.set_observation(observation);
            default_owner
                .consume_native_event(NativeEvent::WindowCreated(id))
                .await;
            default_owner.deliver_native_notifications().await;
            default_owner.receive_publication(|_| {}).await;
            assert!(default_owner.compositor.records.contains_key(&id));
            assert!(!default_owner.scene.logical().unwrap().windows.contains_key(&id));
            default_owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn foreground_event_discovers_and_selects_the_adopted_handle_itself() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.windows.spawn(INITIAL);
        let (mut observation, _, _) = owner.windows.read_window_facts(id).unwrap();
        observation.state.is_root = false;
        owner.windows.set_observation(observation);

        owner
            .consume_native_event(NativeEvent::WindowFocused(
                id,
                dome_core::core_handle::FocusTrace::new("adopted", Some(1234)),
            ))
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;

        let logical = owner.scene.logical().unwrap();
        assert_eq!(logical.selected_window, Some(id));
        assert!(!logical.windows.contains_key(&id));
        assert!(owner.compositor.records.contains_key(&id));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn config_ignore_list_no_longer_rejects_matching_windows_metadata() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, ignore = {{ process = 'editor.exe', class = 'EditorWindow', aumid = 'Example.Editor!Main', app = 'Editor', title = 'document' }} }",
            "return {}",
        )
        .await;
        let id = owner.windows.spawn(INITIAL);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        window.metadata = WindowMetadata {
            title: Some("document".to_owned()),
            process: "editor.exe".to_owned(),
            process_path: None,
            class: Some("EditorWindow".to_owned()),
            aumid: Some("Example.Editor!Main".to_owned()),
            app_name: Some("Editor".to_owned()),
            style: 0,
            ex_style: 0,
            is_owned: false,
        };
        owner.admit_observation(window, rect, monitor).await;
        assert!(
            owner.scene.logical().unwrap().windows.contains_key(&id),
            "config ignore list should no longer reject windows"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn preferred_metadata_routes_exact_match_and_leaves_near_match_current() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return { primary = { work = { layout = 'partition_tree', tree = { process = 'editor.exe', class = 'EditorWindow', aumid = 'Example.Editor!Main' } } } }",
        )
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;

        let near = owner.windows.spawn(INITIAL);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(near).unwrap();
        window.metadata.process = "editor.exe".to_owned();
        window.metadata.class = Some("EditorWindow".to_owned());
        window.metadata.aumid = None;
        owner.admit_observation(window, rect, monitor).await;
        let state = owner.scene.logical().unwrap();
        assert!(state.workspaces.iter().any(|workspace| {
            workspace.name == "home" && state.windows[&near].workspace == Some(workspace.id)
        }));

        let matched = owner.windows.spawn(INITIAL);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(matched).unwrap();
        window.metadata.process = "editor.exe".to_owned();
        window.metadata.class = Some("EditorWindow".to_owned());
        window.metadata.aumid = Some("Example.Editor!Main".to_owned());
        owner.admit_observation(window, rect, monitor).await;
        let state = owner.scene.logical().unwrap();
        assert!(state.workspaces.iter().any(|workspace| {
            workspace.name == "work" && state.windows[&matched].workspace == Some(workspace.id)
        }));
        assert_eq!(state.windows[&near].workspace.and_then(|id| state.workspaces.iter().find(|workspace| workspace.id == id)).map(|workspace| workspace.name.as_str()), Some("home"));
        assert_eq!(owner.windows.frame(matched), AREA);
        assert_ne!(owner.windows.frame(near), AREA);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn title_updates_preserve_absence_and_publish_empty_and_changed_values() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.windows.spawn(INITIAL);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        window.metadata.title = Some("original".to_owned());
        window.metadata.app_name = Some("Editor".to_owned());
        window.metadata.process_path = Some(r"C:\Apps\editor.exe".to_owned());
        owner.admit_observation(window, rect, monitor).await;
        advance_core(&mut owner, Duration::from_millis(210)).await;

        for (title, expected) in [
            (None, "original"),
            (Some(""), ""),
            (Some("renamed"), "renamed"),
        ] {
            owner
                .notify(WindowNotification::TitleChanged {
                    window_id: id,
                    title: title.map(str::to_owned),
                })
                .await;
            let metadata = &owner.scene.logical().unwrap().windows[&id].metadata;
            assert_eq!(metadata.title(), Some(expected));
            assert_eq!(metadata.app_name().as_deref(), Some("Editor"));
            assert_eq!(
                metadata.executable_path().as_deref(),
                Some(r"C:\Apps\editor.exe")
            );
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn title_change_during_geometry_suppression_reaches_changed_hook() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_state_changed = function(window) if window.title == 'renamed' then window:float() end end }",
            "return {}",
        )
        .await;
        let id = owner.admit().await;
        assert!(owner.compositor.records[&id].geometry_suppressed(owner.now));

        owner
            .notify(WindowNotification::TitleChanged {
                window_id: id,
                title: Some("renamed".to_owned()),
            })
            .await;

        let window = &owner.scene.logical().unwrap().windows[&id];
        assert_eq!(window.metadata.title(), Some("renamed"));
        assert_eq!(window.display_mode, Some(dome_core::DisplayMode::Float));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn title_change_for_logically_minimized_window_reaches_changed_hook() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_state_changed = function(window) if window.title == 'renamed' then window:float() end end }",
            "return {}",
        )
        .await;
        let id = owner.admit().await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        minimize_through_native_observation(&mut owner, id).await;

        owner
            .notify(WindowNotification::TitleChanged {
                window_id: id,
                title: Some("renamed".to_owned()),
            })
            .await;

        let window = &owner.scene.logical().unwrap().windows[&id];
        assert!(window.minimized);
        assert_eq!(window.metadata.title(), Some("renamed"));
        assert_eq!(window.display_mode, Some(dome_core::DisplayMode::Float));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn focus_observations_and_sink_requests_respect_submission_suppression() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let first = owner.admit().await;
        let second = owner.admit().await;

        owner
            .notify(WindowNotification::FocusChanged(
                first,
                dome_core::core_handle::FocusTrace::new("test", Some(1234)),
            ))
            .await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, Some(second));
        assert!(
            owner
                .scene
                .native_appearance(&first)
                .unwrap()
                .native_focused
        );

        advance_core(&mut owner, Duration::from_millis(510)).await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "empty".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, None);
        assert_eq!(owner.sink_focus_requests.len(), 1);
        assert_eq!(owner.sink_focus_requests[0].origin, "empty_selection_sink");
        owner
            .notify(WindowNotification::FocusChanged(
                first,
                dome_core::core_handle::FocusTrace::new("test", Some(1234)),
            ))
            .await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, None);
        assert!(
            !owner.scene.logical().unwrap().windows[&first].urgent,
            "accepted sink focus must suppress the observation before Core can mark it urgent"
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn focus_expiry_forwards_a_tracked_unmanaged_window() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let managed = owner.admit().await;
        let adopted = owner.windows.spawn(INITIAL);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(adopted).unwrap();
        window.state.is_root = false;
        owner.admit_observation(window, rect, monitor).await;
        assert!(owner.compositor.records.contains_key(&adopted));
        assert!(
            !owner
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&adopted)
        );
        assert_eq!(
            owner.scene.logical().unwrap().selected_window,
            Some(managed)
        );

        owner.windows.activate(adopted).unwrap();
        owner.compositor.focus_reports_suppressed_until =
            Some(owner.now + Duration::from_millis(500));
        owner.advance(Duration::from_millis(510));
        let compositor = &mut owner.compositor;
        let now = owner.now;
        owner
            .native_tasks
            .run_until(async { compositor.clock(now) })
            .await;
        owner.receive_publication(|_| {}).await;

        let logical = owner.scene.logical().unwrap();
        assert_eq!(logical.selected_window, Some(adopted));
        assert!(!logical.windows.contains_key(&adopted));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn rejected_sink_focus_does_not_suppress_the_next_observation() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let first = owner.admit().await;
        let _second = owner.admit().await;
        advance_core(&mut owner, Duration::from_millis(510)).await;
        owner.presentations.close();

        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "empty".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, None);
        assert!(owner.sink_focus_requests.is_empty());

        owner
            .notify(WindowNotification::FocusChanged(
                first,
                dome_core::core_handle::FocusTrace::new("test", Some(1234)),
            ))
            .await;
        let logical = owner.scene.logical().unwrap();
        assert_eq!(logical.selected_window, None);
        assert!(
            logical.windows[&first].urgent,
            "a rejected sink request must leave compositor suppression inactive so Core receives the observation"
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hook_unmanage_of_a_topmost_float_does_not_submit_not_topmost_cleanup() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:float() end, on_window_state_changed = function(window) if window.title == 'release' then window:unmanage() end end }",
            "return {}",
        )
        .await;
        let id = owner.windows.spawn(INITIAL);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Float { .. })
        ));
        owner.windows.set_z_order(id, WindowOrder::Topmost).unwrap();
        assert!(owner.windows.bands().0.contains(&id));
        owner.windows.take_submissions();

        owner
            .notify(WindowNotification::TitleChanged {
                window_id: id,
                title: Some("release".to_owned()),
            })
            .await;

        assert!(!owner.scene.logical().unwrap().windows.contains_key(&id));
        assert!(owner.compositor.records.contains_key(&id));
        assert!(owner.windows.bands().0.contains(&id));
        assert!(
            !owner
                .windows
                .take_submissions()
                .iter()
                .any(|(window, operation)| *window == Some(id) && *operation == "set_z_order"),
            "hook unmanage must leave native topmost state unchanged"
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn managed_to_unmanaged_release_restores_a_parked_native_window() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let parked = owner.windows.frame(id);
        assert_eq!(parked.x(), OFFSCREEN_POS);

        let mut unmanaged = owner.scene.logical().unwrap().clone();
        unmanaged.windows.remove(&id);
        owner.scene.replace_logical_state(unmanaged.clone());
        owner.compositor.receive_update(
            DomeUpdate {
                state: unmanaged,
                commands: Vec::new(),
            },
            owner.now,
        );
        owner.apply_presentations(|_| {});

        assert!(!owner.scene.logical().unwrap().windows.contains_key(&id));
        assert_eq!(owner.windows.frame(id), PixelRect::new(650, 380, 300, 240));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_removal_retires_focused_presentation_for_destroy_hide_and_cloak() {
    controlled(async {
        for removal in [
            NativeEvent::WindowDestroyed,
            NativeEvent::WindowHidden,
            NativeEvent::WindowCloaked,
        ] {
            let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = owner.admit().await;
            owner
                .notify(WindowNotification::FocusChanged(
                    id,
                    dome_core::core_handle::FocusTrace::new("synthetic_observation", None),
                ))
                .await;
            assert!(matches!(
                render_inputs(&owner.scene).unwrap().sink_order,
                SinkOrder::Below(window) if window == id
            ));

            owner.consume_native_event(removal(id)).await;
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;
            assert_retired(&owner.scene, id);
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn monitor_topology_scale_margins_and_reload_flow_through_controlled_owners() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut owner = CoreCompositor::with_configuration(
            vec![
                display_with_scale(2, "same", secondary, Some(2.0)),
                display_with_scale(1, "same", AREA, Some(1.0)),
            ],
            "return { border_size = 0, reserved_area = function(monitor) return { top = if monitor.name == 'same #1' then 30 else 10 } end }",
            "return {}",
        )
        .await;
        let id = owner.admit().await;
        assert_eq!(owner.windows.frame(id), PixelRect::new(0, 30, 1600, 970));
        assert_eq!(render_inputs(&owner.scene).unwrap().reported_frames[&id].scale, 1.0);
        assert_eq!(
            owner
                .scene
                .logical()
                .unwrap()
                .monitors
                .iter()
                .find(|monitor| monitor.handle == MonitorHandle::new(2))
                .unwrap()
                .scale,
            Some(2.0)
        );

        owner
            .action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: Some("same #2".to_owned()),
                },
            })
            .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: Some("same #2".to_owned()),
                },
            })
            .await;
        assert_eq!(owner.windows.frame(id), PixelRect::new(1600, 20, 1200, 880));

        owner.windows.constraint_reads.borrow_mut().clear();
        owner
            .replace_monitors(vec![
                display_with_scale(
                    2,
                    "same",
                    PixelRect::new(1600, 0, 1200, 850),
                    Some(1.5),
                ),
                display_with_scale(1, "same", AREA, Some(1.0)),
            ])
            .await;
        assert!(owner.windows.constraint_reads.borrow().contains(&id));
        assert_eq!(owner.windows.frame(id), PixelRect::new(1600, 20, 1200, 830));
        assert_eq!(render_inputs(&owner.scene).unwrap().reported_frames[&id].scale, 1.5);

        owner
            .reload_configuration(
                "return { border_size = 12, log_level = 'error', start_at_login = true, reserved_area = function() return { top = 30 } end }",
            )
            .await;
        assert_eq!(owner.windows.frame(id), PixelRect::new(1612, 42, 1176, 796));
        {
            let effects = owner.core.effects().borrow();
            assert!(matches!(
                effects.configuration_effects.as_slice(),
                [.., dome_core::test_harness::ConfigurationEffect::SetLogLevel(crate::config::LogLevel::Error), dome_core::test_harness::ConfigurationEffect::SyncLoginItem(true)]
            ));
        }
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unavailable_monitor_scale_preserves_native_geometry_and_recovers_presentation() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display_with_scale(1, "primary", AREA, Some(2.0))],
            "return { border_size = 10 }",
            "return {}",
        )
        .await;
        let id = owner.admit().await;
        assert_eq!(owner.windows.frame(id), PixelRect::new(20, 20, 1560, 960));
        assert_eq!(
            render_inputs(&owner.scene).unwrap().reported_frames[&id].scale,
            2.0
        );

        owner
            .replace_monitors(vec![display_with_scale(1, "primary", AREA, None)])
            .await;
        let unavailable = render_inputs(&owner.scene).unwrap();
        assert_eq!(owner.windows.frame(id), PixelRect::new(10, 10, 1580, 980));
        assert!(!unavailable.reported_frames.contains_key(&id));
        assert_eq!(unavailable.taskbar.get(&id), Some(&false));
        assert!(owner.scene.logical().unwrap().windows.contains_key(&id));

        owner
            .replace_monitors(vec![display_with_scale(1, "primary", AREA, Some(1.5))])
            .await;
        let recovered = render_inputs(&owner.scene).unwrap();
        assert_eq!(owner.windows.frame(id), PixelRect::new(15, 15, 1570, 970));
        assert_eq!(recovered.reported_frames[&id].scale, 1.5);
        assert_eq!(recovered.taskbar.get(&id), Some(&true));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unavailable_monitor_read_keeps_topology_and_skips_constraint_refresh() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut owner = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        let id = owner.admit().await;
        owner.windows.constraint_reads.borrow_mut().clear();
        owner.windows.configured_monitors.borrow_mut().clear();
        owner.refresh_monitors().await;

        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "retained-secondary".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let state = owner.scene.logical().unwrap();
        assert_eq!(state.monitors.len(), 2);
        assert!(state.workspaces.iter().any(|workspace| {
            workspace.name == "retained-secondary" && workspace.monitor == MonitorHandle::new(2)
        }));
        assert!(owner.windows.constraint_reads.borrow().is_empty());
        assert!(state.windows.contains_key(&id));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn renamed_detached_and_returned_monitor_updates_workspace_identity_and_geometry() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut owner = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "remote".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let id = owner.admit().await;
        assert_eq!(owner.windows.frame(id), secondary);

        owner
            .replace_monitors(vec![display_with_scale(
                1,
                "renamed",
                PixelRect::new(100, 50, 1400, 900),
                Some(2.0),
            )])
            .await;
        let logical = owner.scene.logical().unwrap();
        assert_eq!(logical.monitors[0].device_name, "renamed");
        assert_eq!(logical.monitors[0].unique_name, "renamed");
        assert_eq!(logical.monitors[0].gdi_device.as_deref(), Some("DISPLAY1"));
        assert_eq!(
            logical.monitors[0].system_work_area,
            PixelRect::new(100, 50, 1400, 900)
        );
        let parked = crate::platform::windows::dome::layout::workspaces_from_published(logical)
            .into_iter()
            .find(|workspace| workspace.name == "remote")
            .unwrap();
        assert_eq!(parked.state, crate::action::WorkspaceState::Parked);
        assert_eq!(parked.gdi_device, None);
        assert!(!parked.is_visible);
        assert_eq!(owner.windows.frame(id).x(), OFFSCREEN_POS);
        assert!(
            !render_inputs(&owner.scene)
                .unwrap()
                .reported_frames
                .contains_key(&id)
        );

        let returned = PixelRect::new(1600, 20, 1300, 880);
        owner
            .replace_monitors(vec![
                display_with_scale(1, "renamed", PixelRect::new(100, 50, 1400, 900), Some(2.0)),
                display_with_scale(3, "secondary", returned, Some(1.5)),
            ])
            .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "remote".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let attached = crate::platform::windows::dome::layout::workspaces_from_published(
            owner.scene.logical().unwrap(),
        )
        .into_iter()
        .find(|workspace| workspace.name == "remote")
        .unwrap();
        assert_eq!(attached.state, crate::action::WorkspaceState::Attached);
        assert_eq!(attached.gdi_device.as_deref(), Some("DISPLAY3"));
        assert_eq!(owner.windows.frame(id), returned);
        assert_eq!(
            render_inputs(&owner.scene).unwrap().reported_frames[&id].scale,
            1.5
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unknown_monitor_float_observations_preserve_geometry_and_apply_constraints() {
    controlled(async {
        for placement_changed in [false, true] {
            let mut owner = CoreCompositor::with_configuration(
                vec![display(1, "primary", AREA)],
                "return { border_size = 0, layout = 'master' }",
                "return {}",
            )
            .await;
            let id = owner.admit().await;
            owner
                .action(Action::Toggle {
                    target: ToggleTarget::Float,
                })
                .await;
            advance_core(&mut owner, Duration::from_millis(210)).await;
            let moved = PixelRect::new(250, 300, 550, 450);
            owner.windows.external_move(id, moved);
            owner.windows.set_monitor(id, MonitorHandle::new(99));
            owner.windows.set_constraints(
                id,
                LimitObservation {
                    max_width: dome_core::LimitUpdate::Set(FractionalLength::new(400.0)),
                    ..LimitObservation::default()
                },
            );
            let mut window = owner.windows.read_window_facts(id).unwrap().0;
            window.corner_radius = FractionalLength::new(8.0);
            owner.windows.set_observation(window);
            if placement_changed {
                owner
                    .consume_native_event(NativeEvent::LocationChanged {
                        hwnd_id: id,
                        observed_at: owner.now,
                    })
                    .await;
                owner.deliver_native_notifications().await;
                advance_core(&mut owner, Duration::from_millis(110)).await;
            } else {
                owner
                    .consume_native_event(NativeEvent::MoveSizeEnd {
                        hwnd_id: id,
                        observed_at: owner.now,
                    })
                    .await;
                owner.deliver_native_notifications().await;
                owner.receive_publication(|_| {}).await;
            }
            let drawing = render_inputs(&owner.scene).unwrap();
            assert_eq!(drawing.reported_frames[&id].frame, moved);
            assert_eq!(owner.windows.frame(id), moved);
            assert_eq!(
                drawing.overlays.border_corner_radius(id),
                Some(FractionalLength::new(8.0))
            );
            assert_eq!(
                owner.scene.logical().unwrap().windows[&id].display_mode,
                Some(dome_core::DisplayMode::Float)
            );
            owner
                .action(Action::Toggle {
                    target: ToggleTarget::Float,
                })
                .await;
            assert_eq!(owner.windows.frame(id).width(), dome_core::Length::new(400));
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn lua_command_result_preserves_bytes_and_exit_status() {
    use std::os::windows::process::ExitStatusExt;

    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            r#"return { border_size = 0, keymaps = { main = { x = function(a)
                local result = a.execute('controlled'):await()
                assert(result.stdout == string.char(65, 0, 255))
                assert(result.stderr == string.char(66, 128, 0))
                assert(result.status.code == 7 and result.status.signal == nil)
                a.focus_workspace('converted')
            end } } }"#,
            "return {}",
        )
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let completion = owner.core.effects().borrow_mut().hold_execute();
        completion
            .send(Ok(Output {
                status: std::process::ExitStatus::from_raw(7),
                stdout: vec![65, 0, 255],
                stderr: vec![66, 128, 0],
            }))
            .unwrap();

        owner
            .compositor
            .core_handle
            .run_binding("main".to_owned(), "x".parse().unwrap());
        owner.receive_publication(|_| {}).await;

        let logical = owner.scene.logical().unwrap();
        assert!(logical.workspaces.iter().any(|workspace| {
            workspace.id == logical.focused_workspace && workspace.name == "converted"
        }));
        assert_eq!(owner.core.effects().borrow().executed, ["controlled"]);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn lua_invalid_command_is_catchable_and_valid_command_continues() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            r#"return { border_size = 0, keymaps = { main = { x = function(a)
                local ok = pcall(function() a.execute('invalid\0command'):await() end)
                assert(not ok)
                assert(a.execute('valid'):await().status.code == 0)
                a.focus_workspace('continued')
            end } } }"#,
            "return {}",
        )
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let invalid = owner.core.effects().borrow_mut().hold_execute();
        invalid
            .send(Err(anyhow::anyhow!("command contains a NUL byte")))
            .unwrap();
        let valid = owner.core.effects().borrow_mut().hold_execute();
        valid
            .send(Ok(Output {
                status: std::process::ExitStatus::default(),
                stdout: Vec::new(),
                stderr: Vec::new(),
            }))
            .unwrap();

        owner
            .compositor
            .core_handle
            .run_binding("main".to_owned(), "x".parse().unwrap());
        owner.receive_publication(|_| {}).await;

        let logical = owner.scene.logical().unwrap();
        assert!(logical.workspaces.iter().any(|workspace| {
            workspace.id == logical.focused_workspace && workspace.name == "continued"
        }));
        assert_eq!(
            owner.core.effects().borrow().executed,
            ["invalid\0command", "valid"]
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn topology_refresh_reuses_runtime_margin_state_and_clears_constraints() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA), display(2, "secondary", secondary)],
            r#"
                local top = 0
                return {
                    border_size = 0,
                    layout = 'master',
                    reserved_area = function() return { top = top } end,
                    keymaps = { main = { r = function(a) top = 40; a.focus_workspace('ready') end } },
                }
            "#,
            "return {}",
        )
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let id = owner.admit().await;
        owner
            .compositor
            .core_handle
            .run_binding("main".to_owned(), "r".parse().unwrap());
        owner.receive_publication(|_| {}).await;
        owner.windows.constraint_reads.borrow_mut().clear();
        owner
            .replace_monitors(vec![
                display(1, "primary", AREA),
                display(2, "secondary", PixelRect::new(1600, 0, 1200, 850)),
            ])
            .await;
        assert!(owner.windows.constraint_reads.borrow().contains(&id));
        assert_eq!(owner.windows.frame(id), PixelRect::new(1600, 40, 1200, 810));

        owner.windows.set_constraints(
            id,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Set(FractionalLength::new(400.0)),
                ..LimitObservation::default()
            },
        );
        owner.refresh_monitors().await;
        assert_eq!(owner.windows.frame(id).width(), dome_core::Length::new(400));

        owner.windows.set_constraints(
            id,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Cleared,
                ..LimitObservation::default()
            },
        );
        owner.refresh_monitors().await;
        assert!(owner.windows.frame(id).width() > dome_core::Length::new(400));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn monitor_rename_recomputes_reserved_area_and_native_geometry() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, reserved_area = function(monitor) if monitor.name == 'primary' then return { top = 40 } else return { left = 70 } end end }",
            "return {}",
        )
        .await;
        let id = owner.admit().await;
        assert_eq!(owner.windows.frame(id), PixelRect::new(0, 40, 1600, 960));
        owner
            .replace_monitors(vec![display(1, "renamed", AREA)])
            .await;
        assert_eq!(owner.windows.frame(id), PixelRect::new(70, 0, 1530, 1000));
        assert_eq!(owner.scene.logical().unwrap().monitors[0].unique_name, "renamed");
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn expanded_system_area_reclassifies_and_restores_hidden_borderless_window() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, reserved_area = function() return { top = 100 } end }",
            "return {}",
        )
        .await;
        let id = owner.windows.spawn(AREA);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(owner.windows.minimized(id));

        let expanded = PixelRect::new(0, 0, 1800, 1100);
        owner
            .replace_monitors(vec![display(1, "primary", expanded)])
            .await;
        owner.windows.external_move(id, AREA);
        owner.windows.set_monitor(id, MonitorHandle::new(1));
        owner
            .consume_native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(dome_core::DisplayMode::Tiling)
        );
        assert!(!owner.windows.minimized(id));
        assert_eq!(owner.windows.frame(id), PixelRect::new(0, 100, 1800, 1000));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn constraint_fullscreen_and_workspace_actions_submit_published_geometry() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, layout = 'master' }",
            "return {}",
        )
        .await;
        let first = owner.admit().await;
        let second = owner.admit().await;
        owner.windows.set_constraints(
            first,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Set(FractionalLength::new(400.0)),
                ..LimitObservation::default()
            },
        );
        owner.refresh_monitors().await;
        assert!(owner.windows.frame(first).width() <= dome_core::Length::new(400));
        assert_eq!(owner.windows.frame(first), tiling_frame(&owner, first));

        owner.action(Action::Grow).await;
        assert!(owner.windows.frame(first).width() <= dome_core::Length::new(400));
        owner.windows.set_constraints(
            first,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Cleared,
                ..LimitObservation::default()
            },
        );
        owner.refresh_monitors().await;
        assert!(owner.windows.frame(first).width() > dome_core::Length::new(400));

        let tiled = owner.windows.frame(second);
        owner
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        assert_eq!(owner.windows.frame(second), AREA);
        owner
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        assert_eq!(owner.windows.frame(second), tiled);

        let home_frames = [owner.windows.frame(first), owner.windows.frame(second)];
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        for (id, home_frame) in [first, second].into_iter().zip(home_frames) {
            let parked = owner.windows.frame(id);
            assert_eq!(parked.x(), OFFSCREEN_POS);
            assert_eq!(parked.size(), home_frame.size());
            assert!(!owner.windows.minimized(id));
        }
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(owner.windows.frame(first), home_frames[0]);
        assert_eq!(owner.windows.frame(second), home_frames[1]);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_selection_restores_the_workspace_on_its_named_monitor() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut owner = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let id = owner.admit().await;
        assert_eq!(owner.windows.frame(id), secondary);
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".to_owned(),
                    monitor: Some("primary".to_owned()),
                },
            })
            .await;
        assert_ne!(owner.windows.frame(id), secondary);

        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let workspaces = crate::platform::windows::dome::layout::workspaces_from_published(
            owner.scene.logical().unwrap(),
        );
        assert!(workspaces.iter().any(|workspace| {
            workspace.name == "work"
                && workspace.monitor == "secondary"
                && workspace.is_focused
                && workspace.is_visible
        }));
        assert!(workspaces.iter().any(|workspace| {
            workspace.name == "work" && workspace.monitor == "primary" && !workspace.is_focused
        }));
        assert_eq!(owner.windows.frame(id), secondary);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn borderless_workspace_switch_uses_minimize_without_resizing_and_restores_tiling() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let id = owner.windows.spawn(AREA);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        owner.action(Action::Grow).await;
        assert_eq!(owner.windows.frame(id), AREA);
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(owner.windows.minimized(id));
        assert_eq!(owner.windows.frame(id), AREA);
        assert_eq!(
            render_inputs(&owner.scene).unwrap().taskbar.get(&id),
            Some(&false)
        );
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(!owner.windows.minimized(id));
        assert_eq!(owner.windows.frame(id), AREA);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn focus_float_and_scrolling_actions_flow_through_publication_and_native_submission() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, layout = 'scrolling', scrolling = { column_width = '75%' } }",
            "return {}",
        )
        .await;
        let first = owner.admit().await;
        let second = owner.admit().await;
        let third = owner.admit().await;
        owner
            .notify(WindowNotification::FocusChanged(
                second,
                dome_core::core_handle::FocusTrace::new("test", Some(1234)),
            ))
            .await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, Some(second));

        owner.compositor.core_handle.set_focus(first);
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.scene.logical().unwrap().selected_window, Some(first));
        let state = owner.scene.logical().unwrap();
        for (id, entry) in tiled_windows(&state.monitors[0].layout) {
            let WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle,
                ..
            } = entry
            else {
                continue;
            };
            let actual = owner.windows.frame(*id);
            if *id == first || rectangle == visible_rectangle {
                assert_eq!(actual, *rectangle);
            } else {
                assert_eq!(actual.x(), OFFSCREEN_POS);
                assert_eq!(actual.size(), rectangle.size());
            }
        }

        owner.compositor.core_handle.set_focus(third);
        owner.receive_publication(|_| {}).await;
        owner
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        assert!(owner.windows.bands().0.contains(&third));
        let external = PixelRect::new(210, 140, 480, 330);
        owner.windows.external_move(third, external);
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(third, owner.now),
            ))
            .await;
        assert_eq!(owner.windows.frame(third), external);
        assert_eq!(
            render_inputs(&owner.scene).unwrap().reported_frames[&third].frame,
            external
        );
        assert_eq!(owner.scene.logical().unwrap().windows[&third].display_mode, Some(dome_core::DisplayMode::Float));
        owner
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&third].display_mode,
            Some(dome_core::DisplayMode::Tiling)
        );
        assert_eq!(owner.windows.frame(third), tiling_frame(&owner, third));
        assert!(!owner.windows.bands().0.contains(&third));
        assert!(owner.windows.bands().1.contains(&third));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn movement_start_clears_correction_and_keeps_the_next_destination() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        owner.admit().await;
        let id = owner.admit().await;
        let mismatch = PixelRect::new(120, 90, 700, 500);
        owner.windows.external_move(id, mismatch);
        owner.windows.take_placements();

        owner.advance(Duration::from_millis(210));
        owner.consume_elapsed_native_events().await;
        owner.deliver_native_notifications().await;
        owner
            .consume_native_event(NativeEvent::MoveSizeStart(id))
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), mismatch);
        assert!(owner.windows.take_placements().is_empty());

        owner
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        assert_eq!(owner.windows.frame(id), mismatch);
        assert!(owner.windows.take_placements().is_empty());

        owner
            .consume_native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        let destination = tiling_frame(&owner, id);
        assert_eq!(owner.windows.frame(id), destination);
        assert_eq!(owner.windows.take_placements(), vec![(id, destination)]);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn restarted_suppression_rejects_an_outstanding_expiry_read() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        owner.admit().await;
        let id = owner.admit().await;
        let mismatch = PixelRect::new(120, 90, 700, 500);
        let held = owner.windows.hold_placement_read(id);
        owner.windows.take_placements();

        owner.advance(Duration::from_millis(210));
        owner.consume_elapsed_native_events().await;
        owner.receive_publication(|_| {}).await;
        owner
            .native_tasks
            .run_until(async { held.arrived.await.expect("expiry read arrival") })
            .await;

        owner
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        let destination = owner.windows.frame(id);
        assert_eq!(owner.windows.take_placements(), vec![(id, destination)]);

        held.reply
            .send(Ok((
                crate::platform::windows::window_server::PlacementObservation::Visible {
                    rect: mismatch,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                },
                LimitObservation::default(),
            )))
            .expect("expiry read reply");
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), destination);
        assert!(owner.windows.take_placements().is_empty());
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn movement_holds_correction_until_a_fresh_settled_read() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        deliver_expiry_read(&mut owner).await;
        let target = tiling_frame(&owner, id);
        let mismatch = PixelRect::new(120, 90, 700, 500);
        owner.windows.take_placements();
        owner.windows.external_move(id, mismatch);

        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), mismatch);
        assert!(owner.windows.take_placements().is_empty());

        advance_core(&mut owner, Duration::from_millis(110)).await;
        assert_eq!(owner.windows.frame(id), target);
        assert_eq!(owner.windows.take_placements(), vec![(id, target)]);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn failed_settled_read_does_not_correct_after_movement() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        deliver_expiry_read(&mut owner).await;
        let mismatch = PixelRect::new(120, 90, 700, 500);
        owner.windows.take_placements();
        owner.windows.external_move(id, mismatch);
        owner.windows.set_readable(id, false);

        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        advance_core(&mut owner, Duration::from_millis(110)).await;

        assert_eq!(owner.windows.frame(id), mismatch);
        assert!(owner.windows.take_placements().is_empty());
        owner.windows.set_readable(id, true);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppression_rejects_settled_read_then_expiry_read_corrects() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let target = tiling_frame(&owner, id);
        let mismatch = PixelRect::new(120, 90, 700, 500);
        owner.windows.take_placements();
        owner.windows.external_move(id, mismatch);

        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        advance_core(&mut owner, Duration::from_millis(110)).await;
        assert_eq!(owner.windows.frame(id), mismatch);
        assert!(owner.windows.take_placements().is_empty());

        advance_core(&mut owner, Duration::from_millis(100)).await;
        assert_eq!(owner.windows.frame(id), mismatch);
        assert!(owner.windows.take_placements().is_empty());
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), target);
        assert_eq!(owner.windows.take_placements(), vec![(id, target)]);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn parked_window_that_reappears_is_parked_again_after_settling() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        deliver_expiry_read(&mut owner).await;
        assert_eq!(owner.windows.frame(id).x(), OFFSCREEN_POS);
        owner.windows.take_placements();

        owner.windows.external_move(id, INITIAL);
        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), INITIAL);
        assert!(owner.windows.take_placements().is_empty());

        advance_core(&mut owner, Duration::from_millis(110)).await;
        assert_eq!(owner.windows.frame(id).x(), OFFSCREEN_POS);
        assert_eq!(owner.windows.take_placements().len(), 1);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn drag_started_during_submission_suppression_does_not_block_the_next_layout() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        owner.admit().await;
        let id = owner.admit().await;
        let external = PixelRect::new(200, 180, 410, 310);

        owner
            .consume_native_event(NativeEvent::MoveSizeStart(id))
            .await;
        owner.deliver_native_notifications().await;
        owner.windows.external_move(id, external);
        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.apply_presentations(|_| {});
        assert_eq!(
            render_inputs(&owner.scene).unwrap().reported_frames[&id].frame,
            external
        );

        owner
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        assert_eq!(owner.windows.frame(id), tiling_frame(&owner, id));
        assert_ne!(owner.windows.frame(id), external);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppressed_movement_updates_native_presentation_without_changing_core_geometry() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let logical_frame = tiling_frame(&owner, id);
        let external = PixelRect::new(50, 50, 300, 240);
        owner.windows.external_move(id, external);

        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;

        assert_eq!(tiling_frame(&owner, id), logical_frame);
        assert_eq!(
            owner.scene.native_appearance(&id).unwrap().actual_frame,
            external
        );
        assert_eq!(
            render_inputs(&owner.scene).unwrap().reported_frames[&id].frame,
            external
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_float_movement_updates_retained_renderer_geometry() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner
            .consume_native_event(NativeEvent::MoveSizeStart(id))
            .await;
        owner.deliver_native_notifications().await;

        for frame in [
            PixelRect::new(200, 170, 400, 300),
            PixelRect::new(250, 200, 420, 310),
        ] {
            owner.windows.external_move(id, frame);
            owner
                .consume_native_event(NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: owner.now - Duration::from_secs(60),
                })
                .await;
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;
            assert_eq!(
                render_inputs(&owner.scene).unwrap().reported_frames[&id].frame,
                frame
            );
            assert_eq!(owner.windows.frame(id), frame);
        }

        let final_frame = owner.windows.frame(id);
        owner
            .consume_native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(
            render_inputs(&owner.scene).unwrap().reported_frames[&id].frame,
            final_frame
        );
        assert_eq!(owner.windows.frame(id), final_frame);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hidden_borderless_fullscreen_restores_on_another_monitor() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut owner = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let id = owner.windows.spawn(AREA);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(owner.windows.minimized(id));

        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, secondary);
        owner.windows.set_monitor(id, MonitorHandle::new(2));
        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;

        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(dome_core::DisplayMode::Fullscreen)
        );
        assert!(!owner.windows.minimized(id));
        assert_eq!(owner.windows.frame(id), secondary);
        assert_eq!(
            render_inputs(&owner.scene).unwrap().reported_frames[&id].frame,
            secondary
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_fullscreen_observations_preserve_external_frames() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        for (restored, frame, monitor) in [
            (
                true,
                PixelRect::new(-10, -10, 1620, 1020),
                MonitorHandle::new(1),
            ),
            (false, secondary, MonitorHandle::new(2)),
        ] {
            let mut owner = CoreCompositor::new(vec![
                display(1, "primary", AREA),
                display(2, "secondary", secondary),
            ])
            .await;
            let id = owner.admit().await;
            owner.windows.external_move(id, frame);
            owner.windows.set_monitor(id, monitor);
            let event = if restored {
                NativeEvent::WindowRestored { hwnd_id: id }
            } else {
                NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: owner.now,
                }
            };
            owner.consume_native_event(event).await;
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;

            assert_eq!(
                owner.scene.logical().unwrap().windows[&id].display_mode,
                Some(dome_core::DisplayMode::Fullscreen)
            );
            assert_eq!(owner.windows.frame(id), frame);
            assert_eq!(
                render_inputs(&owner.scene).unwrap().reported_frames[&id].frame,
                frame
            );
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn quiet_and_drag_safety_deadlines_release_pending_tiling_placement() {
    controlled(async {
        for (dragging, duration) in [
            (false, Duration::from_millis(110)),
            (true, Duration::from_secs(60)),
        ] {
            let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            owner.admit().await;
            let id = owner.admit().await;
            advance_core(&mut owner, Duration::from_millis(210)).await;
            if dragging {
                owner
                    .consume_native_event(NativeEvent::MoveSizeStart(id))
                    .await;
                owner.deliver_native_notifications().await;
            }
            let external = PixelRect::new(230, 210, 380, 320);
            owner.windows.external_move(id, external);
            owner
                .consume_native_event(NativeEvent::LocationChanged {
                    hwnd_id: id,
                    observed_at: owner.now,
                })
                .await;
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;
            owner
                .action(Action::Toggle {
                    target: ToggleTarget::Direction,
                })
                .await;
            assert_eq!(owner.windows.frame(id), external, "dragging={dragging}");

            owner.windows.set_readable(id, false);
            owner.advance(duration);
            owner.consume_elapsed_native_events().await;
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;

            assert_eq!(
                owner.windows.frame(id),
                tiling_frame(&owner, id),
                "dragging={dragging}"
            );
            assert_ne!(owner.windows.frame(id), external, "dragging={dragging}");
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tiling_drag_defers_selected_window_placement_until_drag_ends_even_when_read_fails() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        owner.admit().await;
        let id = owner.admit().await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner
            .consume_native_event(NativeEvent::MoveSizeStart(id))
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        let external = PixelRect::new(230, 210, 380, 320);
        owner.windows.external_move(id, external);
        owner
            .consume_native_event(NativeEvent::LocationChanged {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        owner
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        assert_eq!(owner.windows.frame(id), external);
        owner.windows.set_readable(id, false);
        owner
            .consume_native_event(NativeEvent::MoveSizeEnd {
                hwnd_id: id,
                observed_at: owner.now,
            })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert_eq!(owner.windows.frame(id), tiling_frame(&owner, id));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_restores_managed_windows_and_skips_logically_minimized_windows() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let restored = owner.admit().await;
        owner
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(restored, INITIAL);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(restored, owner.now),
            ))
            .await;
        assert_eq!(owner.windows.frame(restored), INITIAL);

        let minimized = owner.admit().await;
        minimize_through_core(&mut owner, minimized).await;
        let minimized_frame = owner.windows.frame(minimized);
        owner.windows.take_submissions();

        owner.compositor.shutdown();

        let restored_frame = owner.windows.frame(restored);
        assert_eq!(restored_frame, PixelRect::new(650, 380, 300, 240));
        assert_eq!(owner.windows.frame(minimized), minimized_frame);
        let submissions = owner.windows.take_submissions();
        assert!(submissions.contains(&(Some(restored), "place")));
        assert!(!submissions.iter().any(|(id, _)| *id == Some(minimized)));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tracked_empty_completion_reaches_core_without_stranding_lifetime() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.windows.spawn(INITIAL);
        owner
            .compositor
            .window_server
            .registry()
            .borrow_mut()
            .register(id);
        let tracked = owner.compositor.reconcile(
            WindowNotification::Tracked {
                window_id: id,
                rect: INITIAL,
            },
            None,
            owner.now,
        );
        assert!(matches!(
            tracked.as_slice(),
            [WindowChange::Tracked { window_id, .. }] if *window_id == id
        ));

        let (window, _, monitor) = owner.windows.read_window_facts(id).unwrap();
        let completion = owner.compositor.reconcile(
            WindowNotification::WindowObserved {
                window,
                elevated: false,
                rect: PixelRect::new(10, 20, 0, 0),
                monitor,
                dragged_at: None,
                read_started_at: owner.now,
            },
            Some(AREA),
            owner.now,
        );
        assert!(completion.iter().any(|change| matches!(
            change,
            WindowChange::AttributesReady { window, .. } if window.id == id
        )));
        assert!(owner.compositor.records.contains_key(&id));
        assert!(owner.compositor.records[&id].attributes_ready);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn replacement_completion_runs_detection_before_fresh_publication() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "local runs = 0; return { border_size = 0, on_window_detected = function(window) runs = runs + 1; if runs == 1 then window:tile() elseif runs == 2 then window:float() else window:fullscreen() end end }",
            "return {}",
        )
        .await;
        let id = owner.admit_observation_from_rect(INITIAL).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));

        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        let now = owner.now;
        let compositor = &mut owner.compositor;
        owner
            .native_tasks
            .run_until(async {
                compositor.notification(WindowNotification::WindowRemoved(id), now);
                compositor.notification(
                    WindowNotification::Tracked {
                        window_id: id,
                        rect,
                    },
                    now,
                );
                compositor.notification(
                    WindowNotification::WindowObserved {
                        window,
                        elevated: false,
                        rect,
                        monitor,
                        dragged_at: None,
                        read_started_at: now,
                    },
                    now,
                );
            })
            .await;
        owner.receive_publication(|_| {}).await;

        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Float { .. })
        ));
        assert!(owner.compositor.records[&id].attributes_ready);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn initial_covering_detection_reads_frozen_fullscreen_fact() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) if window.is_fullscreen then window:fullscreen() else window:tile() end end }",
            "return {}",
        )
        .await;
        let id = owner.windows.spawn(AREA);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;

        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(DisplayMode::Fullscreen)
        );
        assert!(fullscreen_placement(owner.scene.logical().unwrap(), id).is_some());
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unmanaged_changed_hook_reads_covering_observation_without_fullscreen_entry() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:unmanage() end, on_window_state_changed = function(window) if window.title == 'covered' and window.is_fullscreen then window:float() end end }",
            "return {}",
        )
        .await;
        let id = owner.windows.spawn(INITIAL);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        assert!(!owner.scene.logical().unwrap().windows.contains_key(&id));

        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert!(
            !owner.scene.logical().unwrap().windows.contains_key(&id),
            "covering an unmanaged window must update its hook snapshot without entering fullscreen"
        );
        owner
            .notify(WindowNotification::TitleChanged {
                window_id: id,
                title: Some("covered".to_owned()),
            })
            .await;

        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Float { .. })
        ));
        assert!(owner.compositor.records.contains_key(&id));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppressed_covering_sample_updates_baseline_and_later_transition_enters_fullscreen() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:tile() end }",
            "return {}",
        )
        .await;
        let id = owner.windows.spawn(INITIAL);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));

        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));

        owner.windows.external_move(id, INITIAL);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(DisplayMode::Fullscreen)
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn noncovering_observation_exits_observed_fullscreen() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:tile() end }",
            "return {}",
        )
        .await;
        let id = owner.admit().await;
        advance_core(&mut owner, Duration::from_millis(210)).await;

        owner.windows.external_move(id, INITIAL);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert!(fullscreen_placement(owner.scene.logical().unwrap(), id).is_some());

        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, INITIAL);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn covering_transition_enters_fullscreen_from_float() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:float() end }",
            "return {}",
        )
        .await;
        let id = owner.admit_observation_from_rect(INITIAL).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Float { .. })
        ));
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(DisplayMode::Fullscreen)
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn minimized_covering_sample_does_not_enter_fullscreen() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:tile() end }",
            "return {}",
        )
        .await;
        let id = owner.admit_observation_from_rect(INITIAL).await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert!(owner.scene.logical().unwrap().windows[&id].minimized);

        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);
        owner.notify(observed_window(&owner, id, None)).await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(DisplayMode::Fullscreen),
            "the minimized covering sample must not establish the baseline before a later visible transition"
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn restored_covering_sample_does_not_enter_fullscreen() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:tile() end }",
            "return {}",
        )
        .await;
        let id = owner.admit_observation_from_rect(AREA).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));
        advance_core(&mut owner, Duration::from_millis(210)).await;
        minimize_through_native_observation(&mut owner, id).await;
        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);
        owner.notify(observed_window(&owner, id, None)).await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(DisplayMode::Tiling),
            "the non-covering restoration sample must not reset the covering baseline"
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn continued_coverage_does_not_promote_a_resistant_tile() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:tile() end }",
            "return {}",
        )
        .await;
        let id = owner.windows.spawn(INITIAL);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));

        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hidden_covering_window_preserves_fullscreen_baseline_and_does_not_reenter() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) window:tile() end }",
            "return {}",
        )
        .await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let id = owner.windows.spawn(INITIAL);
        let (window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        owner.admit_observation(window, rect, monitor).await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));

        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(matches!(
            owner.compositor.records[&id].placement_target,
            Some(PlacementTarget::Hidden { .. })
        ));

        // Model an application that resists parking by restoring and moving itself back over the
        // work area while its workspace remains hidden. The Hidden target, rather than offscreen
        // geometry or native minimization, must keep this sample out of fullscreen evidence.
        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert!(matches!(
            displayed_entry(&owner.scene, id),
            Some(WorkspaceEntry::Tiling { .. })
        ));

        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(matches!(
            owner.compositor.records[&id].placement_target,
            Some(PlacementTarget::Visible {
                mode: DisplayMode::Tiling,
                ..
            })
        ));
        advance_core(&mut owner, Duration::from_millis(210)).await;
        owner.windows.external_move(id, AREA);
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(id, owner.now),
            ))
            .await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].display_mode,
            Some(DisplayMode::Fullscreen),
            "the hidden covering sample must not establish the baseline before the later visible transition"
        );
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_excludes_rejected_and_removed_windows_and_is_idempotent() {
    controlled(async {
        let mut owner = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, on_window_detected = function(window) if window.app_name == 'Rejected' then window.unmanage() end end }",
            "return {}",
        )
        .await;
        let managed = owner.admit().await;
        let rejected = owner.windows.spawn(INITIAL);
        let (mut observation, rect, monitor) = owner.windows.read_window_facts(rejected).unwrap();
        observation.metadata.app_name = Some("Rejected".into());
        owner.admit_observation(observation, rect, monitor).await;
        assert!(
            !owner
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&rejected)
        );
        let removed = owner.admit().await;
        owner
            .notify(WindowNotification::WindowRemoved(removed))
            .await;
        owner.windows.take_submissions();

        owner.compositor.shutdown();
        let submissions = owner.windows.take_submissions();
        assert!(submissions.contains(&(Some(managed), "place")));
        assert!(!submissions.iter().any(|(id, _)| *id == Some(rejected)));
        assert!(!submissions.iter().any(|(id, _)| *id == Some(removed)));

        owner.compositor.shutdown();
        assert!(owner.windows.take_submissions().is_empty());
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_restores_parked_and_oversized_windows_to_reachable_positions() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let parked = owner.admit().await;
        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(owner.windows.frame(parked).x(), OFFSCREEN_POS);

        let oversized_frame = PixelRect::new(50, 50, 3000, 2000);
        let oversized = owner.windows.spawn(oversized_frame);
        let (observation, rect, monitor) = owner.windows.read_window_facts(oversized).unwrap();
        owner.admit_observation(observation, rect, monitor).await;
        owner.windows.take_submissions();

        owner.compositor.shutdown();

        let parked_frame = owner.windows.frame(parked);
        assert!(parked_frame.x().value() >= AREA.x().value());
        assert!(parked_frame.y().value() >= AREA.y().value());
        let restored_oversized = owner.windows.frame(oversized);
        assert_eq!(restored_oversized.size(), oversized_frame.size());
        assert_eq!(restored_oversized.x(), AREA.x());
        assert_eq!(restored_oversized.y(), AREA.y());
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn retirement_rejects_stale_title_movement_and_placement_for_the_retired_window() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let retired = owner.admit().await;
        let survivor = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();
        owner
            .notify(WindowNotification::WindowRemoved(retired))
            .await;
        assert_eq!(owner.windows.frame(survivor), AREA);
        assert!(owner.windows.take_placements().contains(&(survivor, AREA)));
        let survivor_frame = owner.windows.frame(survivor);
        let survivor_appearance = owner.scene.native_appearance(&survivor).cloned();
        owner.windows.take_submissions();
        owner
            .notify(WindowNotification::TitleChanged {
                window_id: retired,
                title: Some("late".to_owned()),
            })
            .await;
        owner
            .notify(WindowNotification::ImmediateMovementObserved(
                owner.windows.observe_movement(retired, owner.now),
            ))
            .await;
        owner
            .notify(WindowNotification::PlacementChanged {
                window_id: retired,
                read_started_at: owner.now,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: INITIAL,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            })
            .await;
        assert_retired(&owner.scene, retired);
        assert!(
            owner
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&survivor)
        );
        assert_eq!(owner.windows.frame(survivor), survivor_frame);
        assert_eq!(
            owner.scene.native_appearance(&survivor),
            survivor_appearance.as_ref()
        );
        assert!(owner.windows.take_placements().is_empty());
        assert!(owner.windows.take_submissions().is_empty());
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn invalid_topmost_read_retires_through_the_compositor_once() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_submissions();
        owner.windows.close(id).unwrap();

        let compositor = &mut owner.compositor;
        let now = owner.now;
        owner
            .native_tasks
            .run_until(async { compositor.clock(now) })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;

        assert_retired(&owner.scene, id);
        assert!(!owner.compositor.window_server.contains_window(id));
        let removals = owner
            .windows
            .take_submissions()
            .into_iter()
            .filter(|(window, operation)| *window == Some(id) && *operation == "remove_tab")
            .count();
        assert_eq!(removals, 1);

        let compositor = &mut owner.compositor;
        let now = owner.now;
        owner
            .native_tasks
            .run_until(async { compositor.clock(now) })
            .await;
        owner.deliver_native_notifications().await;
        owner.receive_publication(|_| {}).await;
        assert!(owner.windows.take_submissions().is_empty());
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn invalid_placement_and_offscreen_writes_retire_through_the_compositor() {
    controlled(async {
        for operation in ["place", "offscreen"] {
            let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = owner.admit().await;
            owner.windows.close(id).unwrap();

            match operation {
                "place" => {
                    owner
                        .action(Action::Toggle {
                            target: ToggleTarget::Float,
                        })
                        .await;
                }
                "offscreen" => {
                    owner
                        .action(Action::Focus {
                            target: FocusTarget::Workspace {
                                name: "away".to_owned(),
                                monitor: None,
                            },
                        })
                        .await;
                }
                _ => unreachable!(),
            }
            owner.deliver_native_notifications().await;
            owner.receive_publication(|_| {}).await;

            assert_retired(&owner.scene, id);
            assert!(!owner.compositor.window_server.contains_window(id));
            owner.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn inconclusive_compositor_controls_keep_the_native_and_core_lifetime() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.set_readable(id, false);

        let compositor = &mut owner.compositor;
        let now = owner.now;
        owner
            .native_tasks
            .run_until(async { compositor.clock(now) })
            .await;
        assert!(owner.compositor.window_server.contains_window(id));
        assert!(owner.scene.logical().unwrap().windows.contains_key(&id));

        owner
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        assert!(owner.compositor.window_server.contains_window(id));
        assert!(owner.scene.logical().unwrap().windows.contains_key(&id));

        owner
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(owner.compositor.window_server.contains_window(id));
        assert!(owner.scene.logical().unwrap().windows.contains_key(&id));
        assert!(owner.compositor.records.contains_key(&id));

        owner.windows.set_readable(id, true);
        owner.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn retirement_cleans_registry_core_presentation_and_taskbar() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_submissions();
        owner.notify(WindowNotification::WindowRemoved(id)).await;
        assert_retired(&owner.scene, id);
        assert!(!owner.compositor.window_server.contains_window(id));
        assert!(
            owner
                .windows
                .take_submissions()
                .iter()
                .any(|(window, operation)| *window == Some(id) && *operation == "remove_tab")
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn retired_native_handle_can_be_readmitted_with_replacement_metadata() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.close(id).unwrap();
        owner.notify(WindowNotification::WindowRemoved(id)).await;
        assert_retired(&owner.scene, id);

        owner.windows.spawn_native(id, INITIAL);
        let (mut window, rect, monitor) = owner.windows.read_window_facts(id).unwrap();
        window.metadata.title = Some("replacement".to_owned());
        owner.admit_observation(window, rect, monitor).await;
        assert_eq!(
            owner.scene.logical().unwrap().windows[&id].metadata.title(),
            Some("replacement")
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn close_and_unminimize_wait_for_native_observations_before_core_transition() {
    controlled(async {
        let mut owner = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.action(Action::Close).await;
        assert!(!owner.windows.exists(id));
        assert!(owner.scene.logical().unwrap().windows.contains_key(&id));
        owner.notify(WindowNotification::WindowRemoved(id)).await;
        assert_retired(&owner.scene, id);

        let restored = owner.admit().await;
        minimize_through_core(&mut owner, restored).await;
        owner
            .action(Action::UnminimizeWindow { id: restored })
            .await;
        assert!(!owner.windows.minimized(restored));
        assert!(owner.scene.logical().unwrap().windows[&restored].minimized);
        owner.windows.external_move(restored, AREA);
        advance_core(&mut owner, Duration::from_millis(210)).await;
        let read_started_at = owner.now;
        owner
            .notify(WindowNotification::PlacementChanged {
                window_id: restored,
                read_started_at,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: AREA,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            })
            .await;
        assert!(!owner.scene.logical().unwrap().windows[&restored].minimized);
    })
    .await;
}
