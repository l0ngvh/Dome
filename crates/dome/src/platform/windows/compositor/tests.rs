use super::*;
use crate::action::{Action, FocusTarget, MoveTarget, TabDirection, ToggleTarget};
use crate::platform::animation::{
    RectangleAnimation, RectangleProgress, TransitionDirection, bounded_transition_endpoint,
    scrolling_direction,
};
use crate::platform::scene::{DesktopShellSceneUpdate, ProxyGeometry, TabBandGeometry};
use crate::platform::windows::overlays::scene::{
    NativeAppearanceUpdate, NativeRepresentation, OverlayScene,
};
use crate::platform::windows::overlays::{SinkOrder, scene::render_inputs};
use crate::platform::windows::win32::{DesktopShellCommand, MonitorInfo};
use crate::platform::windows::window_server::WindowObservation;
use crate::platform::windows::window_server::tests::event_hooks;
use crate::platform::windows::window_server::tests::model::{OFFSCREEN_POS, SimulatedWindowServer};
use dome_core::{PublishedState, WorkspaceEntry};
use std::cell::RefCell;
use std::process::Output;
use windows::Win32::UI::WindowsAndMessaging::{
    WS_CHILD, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};

mod fullscreen;

const AREA: PixelRect<Physical> = PixelRect::new(0, 0, 1600, 1000);

fn rectangle_is_inside<U>(rectangle: PixelRect<U>, bounds: PixelRect<U>) -> bool {
    rectangle.x() >= bounds.x()
        && rectangle.y() >= bounds.y()
        && rectangle.right() <= bounds.right()
        && rectangle.bottom() <= bounds.bottom()
}

fn tiled_windows(
    layout: &dome_core::MonitorLayout<Physical>,
) -> &[(WindowHandle, WorkspaceEntry<Physical>)] {
    match layout {
        dome_core::MonitorLayout::Tiled { windows, .. } => windows,
        dome_core::MonitorLayout::Fullscreen { .. } => &[],
    }
}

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

type CalculatedGeometrySets = (Vec<ProxyGeometry<Physical>>, Vec<TabBandGeometry<Physical>>);

fn assert_publication_matches(
    actual: &PublishedState<Physical>,
    expected: &PublishedState<Physical>,
) {
    assert_eq!(actual.appearance.theme, expected.appearance.theme);
    assert_eq!(actual.appearance.font, expected.appearance.font);
    assert_eq!(actual.animation_enabled, expected.animation_enabled);
    assert_eq!(actual.monitors, expected.monitors);
    assert_eq!(actual.workspaces, expected.workspaces);
    assert_eq!(actual.selected_window, expected.selected_window);
    assert_eq!(actual.focused_monitor, expected.focused_monitor);
    assert_eq!(actual.focused_workspace, expected.focused_workspace);
    assert_eq!(actual.windows.len(), expected.windows.len());
    for (window, expected_window) in &expected.windows {
        let actual_window = &actual.windows[window];
        assert_eq!(actual_window.workspace, expected_window.workspace);
        assert_eq!(actual_window.display_mode, expected_window.display_mode);
        assert_eq!(actual_window.minimized, expected_window.minimized);
        assert_eq!(actual_window.urgent, expected_window.urgent);
        assert_eq!(
            actual_window.metadata.app_name(),
            expected_window.metadata.app_name()
        );
        assert_eq!(
            actual_window.metadata.title(),
            expected_window.metadata.title()
        );
        assert_eq!(
            actual_window.metadata.bundle_id(),
            expected_window.metadata.bundle_id()
        );
        assert_eq!(
            actual_window.metadata.executable_path(),
            expected_window.metadata.executable_path()
        );
        assert_eq!(
            actual_window.metadata.to_string(),
            expected_window.metadata.to_string()
        );
        assert_eq!(
            format!("{:?}", actual_window.metadata),
            format!("{:?}", expected_window.metadata)
        );
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SceneUpdateKind {
    LogicalPublication,
    CalculatedGeometry,
}

struct SceneUpdateRecord {
    kind: SceneUpdateKind,
    logical: Option<PublishedState<Physical>>,
}

struct CoreCompositor {
    native_tasks: tokio::task::LocalSet,
    core: dome_core::test_harness::TestCore<Physical>,
    compositor: Compositor,
    windows: Rc<SimulatedWindowServer>,
    scene: OverlayScene,
    presentations: UnboundedReceiver<tracing::instrument::Instrumented<DesktopShellCommand>>,
    calculated_proxy_sets: Vec<Vec<ProxyGeometry<Physical>>>,
    calculated_tab_band_sets: Vec<Vec<TabBandGeometry<Physical>>>,
    scene_update_records: Vec<SceneUpdateRecord>,
    sink_focus_requests: Vec<tracing::Span>,
    now: Instant,
    animation_enabled: bool,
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
        Self::with_animation(monitors, configuration, layouts, false).await
    }

    async fn with_animation(
        monitors: Vec<MonitorInfo>,
        configuration: &str,
        layouts: &str,
        animation_enabled: bool,
    ) -> Self {
        let effects = Rc::new(RefCell::new(dome_core::test_harness::TestEffects::default()));
        let configuration = format!(
            "local config = (function() {configuration} end)(); config.animation_enabled = {animation_enabled}; return config"
        );
        {
            let mut effects = effects.borrow_mut();
            effects.files.insert("config.lua".to_owned(), configuration);
            effects
                .files
                .insert("layout.lua".to_owned(), layouts.to_owned());
        }
        let mut core = dome_core::test_harness::TestCore::<Physical>::new(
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
        let (window_server, observations) =
            crate::platform::windows::window_server::tests::simulated_server(windows.clone());
        let (_display_sender, display_events) = EventSender::channel();
        let (shutdown, _shutdown_receiver) = EventSender::channel();
        let compositor = Compositor::new(
            (window_server, observations),
            updates,
            display_events,
            core_handle,
            DesktopShellHandle::from_sender(presentation_sender),
            shutdown,
            stop_receiver,
        );
        let mut fixture = Self {
            native_tasks: tokio::task::LocalSet::new(),
            core,
            compositor,
            windows,
            scene: OverlayScene::new(),
            presentations,
            calculated_proxy_sets: Vec::new(),
            calculated_tab_band_sets: Vec::new(),
            scene_update_records: Vec::new(),
            sink_focus_requests: Vec::new(),
            now: Instant::now(),
            animation_enabled,
            _stop: stop_sender,
        };
        fixture.receive_publication(|_| {}).await;
        fixture
    }

    fn advance(&mut self, duration: Duration) {
        self.now += duration;
    }

    async fn receive_publication(&mut self, check: impl FnMut(&OverlayScene)) {
        self.core.step(self.now);
        self.clock_and_apply_presentations(check).await;
    }

    async fn clock_and_apply_presentations(&mut self, check: impl FnMut(&OverlayScene)) {
        let compositor = &mut self.compositor;
        let now = self.now;
        self.native_tasks
            .run_until(async { compositor.clock(now) })
            .await;
        self.apply_presentations(check);
    }

    fn apply_presentations(&mut self, mut check: impl FnMut(&OverlayScene)) {
        while let Ok(command) = self.presentations.try_recv() {
            self.present(command);
            check(&self.scene);
        }
    }

    async fn drain_native_tasks(&mut self) {
        let tasks = std::mem::replace(&mut self.native_tasks, tokio::task::LocalSet::new());
        tasks.await;
    }

    async fn native_input(&mut self, input: impl FnOnce(&NativeWindowServer, Instant)) {
        let server = self.compositor.window_server.clone();
        let now = self.now;
        self.native_tasks
            .run_until(async move { input(&server, now) })
            .await;
    }

    async fn hook_event(
        &mut self,
        event: fn(&NativeWindowServer, WindowHandle, Instant),
        window: WindowHandle,
    ) {
        self.native_input(|server, now| event(server, window, now))
            .await;
    }

    async fn consume_elapsed_native_events(&mut self) {
        self.native_input(event_hooks::timers_elapsed).await;
    }

    async fn deliver_native_notifications(&mut self) {
        self.drain_native_tasks().await;
        while let Ok(notification) = self.compositor.notifications.try_recv() {
            let compositor = &mut self.compositor;
            let now = self.now;
            let span = notification.span().clone();
            self.native_tasks
                .run_until(async {
                    span.in_scope(|| compositor.notification(notification.into_inner(), now))
                })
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
            calculated_proxy_sets: _,
            calculated_tab_band_sets: _,
            scene_update_records: _,
            sink_focus_requests,
            now,
            animation_enabled: _,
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

    fn present(&mut self, command: tracing::instrument::Instrumented<DesktopShellCommand>) {
        let span = command.span().clone();
        match command.into_inner() {
            DesktopShellCommand::NativePresentation(update) => {
                self.scene.update_native_appearance(update);
            }
            DesktopShellCommand::SceneUpdate(update) => {
                match &update {
                    DesktopShellSceneUpdate::LogicalPublication(publication) => {
                        self.scene_update_records.push(SceneUpdateRecord {
                            kind: SceneUpdateKind::LogicalPublication,
                            logical: Some(publication.clone()),
                        });
                    }
                    DesktopShellSceneUpdate::CalculatedGeometry { proxies, tab_bands } => {
                        self.calculated_proxy_sets.push(proxies.clone());
                        self.calculated_tab_band_sets.push(tab_bands.clone());
                        self.scene_update_records.push(SceneUpdateRecord {
                            kind: SceneUpdateKind::CalculatedGeometry,
                            logical: None,
                        });
                    }
                }
                self.scene.apply_scene_update(update);
            }
            DesktopShellCommand::FocusSink => self.sink_focus_requests.push(span),
            _ => panic!("unexpected desktop shell command"),
        }
        render_inputs(&self.scene).expect("renderable scene");
    }

    async fn admit(&mut self) -> WindowHandle {
        let id = self.windows.spawn(INITIAL);
        let (window, rect, monitor) = self.windows.read_window_facts(id).unwrap();
        self.admit_observation(window, rect, monitor).await;
        let inputs = render_inputs(&self.scene).unwrap();
        assert!(self.scene.publication().unwrap().windows.contains_key(&id));
        assert!(inputs.reported_frames.contains_key(&id));
        assert!(inputs.overlays.retained_borders().contains(&id));
        assert!(inputs.overlays.border_ids().contains(&id));
        if self.animation_enabled {
            assert_eq!(self.windows.frame(id), INITIAL);
        } else {
            assert_ne!(self.windows.frame(id), INITIAL);
        }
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
        self.hook_event(event_hooks::window_created, id).await;
        self.deliver_native_notifications().await;
        self.receive_publication(|_| {}).await;
    }

    async fn admit_window(&mut self, id: WindowHandle) {
        let (window, rect, monitor) = self.windows.read_window_facts(id).unwrap();
        self.admit_observation(window, rect, monitor).await;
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
        self.compositor.core_handle.handle_action(action);
        self.receive_publication(|_| {}).await;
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

    fn take_scene_update_records(&mut self) -> Vec<SceneUpdateRecord> {
        std::mem::take(&mut self.scene_update_records)
    }

    fn take_calculated_proxy_sets(&mut self) -> Vec<Vec<ProxyGeometry<Physical>>> {
        self.take_calculated_geometry_sets()
            .into_iter()
            .map(|(proxies, _)| proxies)
            .collect()
    }

    fn take_calculated_geometry_sets(&mut self) -> Vec<CalculatedGeometrySets> {
        let proxies = std::mem::take(&mut self.calculated_proxy_sets);
        let tab_bands = std::mem::take(&mut self.calculated_tab_band_sets);
        assert_eq!(proxies.len(), tab_bands.len());
        proxies.into_iter().zip(tab_bands).collect()
    }

    fn take_calculated_tab_band_sets(&mut self) -> Vec<Vec<TabBandGeometry<Physical>>> {
        self.take_calculated_geometry_sets()
            .into_iter()
            .map(|(_, tab_bands)| tab_bands)
            .collect()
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

fn assert_retired(scene: &OverlayScene, retired: WindowHandle) {
    let inputs = render_inputs(scene).unwrap();
    assert!(!scene.publication().unwrap().windows.contains_key(&retired));
    assert!(scene.native_appearance(&retired).is_none());
    assert!(!inputs.reported_frames.contains_key(&retired));
    assert!(!inputs.overlays.retained_borders().contains(&retired));
    assert!(!inputs.overlays.border_ids().contains(&retired));
    assert!(!inputs.taskbar.contains_key(&retired));
    assert!(!matches!(inputs.sink_order, SinkOrder::Below(id) if id == retired));
}

#[tokio::test(flavor = "current_thread")]
async fn first_visible_target_animates_and_finishes_at_the_exact_rectangle() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        assert_eq!(fixture.windows.frame(id), INITIAL);

        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        let midpoint = PixelRect::new(11, 9, 1438, 905);
        assert_eq!(fixture.windows.frame(id), midpoint);
        assert_eq!(fixture.compositor.records[&id].placement_attempts, 0);
        assert!(fixture.compositor.records[&id].geometry_suppressed(fixture.now));

        // Republishing an unchanged target must not restart the running calculation.
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), midpoint);
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), AREA);
        assert_eq!(fixture.compositor.records[&id].placement_attempts, 1);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn animated_clamping_retries_exact_final_target_without_spending_budget_on_intermediates() {
    controlled(async {
        const MAX_PLACEMENT_ATTEMPTS: u8 = 6;
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        let clamped_size = (1200, 800);
        fixture.windows.set_maximum_size(id, clamped_size);
        fixture.windows.take_placements();

        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.compositor.records[&id].placement_attempts, 0);

        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.compositor.records[&id].placement_attempts, 1);
        assert_eq!(fixture.windows.take_placements(), vec![(id, AREA)]);
        assert_eq!(
            fixture.windows.frame(id).size().width().value(),
            clamped_size.0
        );
        assert_eq!(
            fixture.windows.frame(id).size().height().value(),
            clamped_size.1
        );

        for expected_attempts in 2..=MAX_PLACEMENT_ATTEMPTS {
            fixture.advance(Duration::from_millis(210));
            fixture
                .notify(WindowNotification::ImmediateMovementObserved(
                    fixture.windows.movement_observation(id, fixture.now),
                ))
                .await;
            assert_eq!(
                fixture.compositor.records[&id].placement_attempts,
                expected_attempts
            );
            assert_eq!(fixture.windows.take_placements(), vec![(id, AREA)]);
        }

        fixture.advance(Duration::from_millis(210));
        fixture
            .notify(WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(id, fixture.now),
            ))
            .await;
        assert_eq!(
            fixture.compositor.records[&id].placement_attempts,
            MAX_PLACEMENT_ATTEMPTS
        );
        assert!(fixture.windows.take_placements().is_empty());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn parked_reveal_starts_at_the_bounded_endpoint_and_finishes_exactly() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id).x(), OFFSCREEN_POS);

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let endpoint = fixture.windows.frame(id);
        assert_eq!(
            endpoint,
            bounded_transition_endpoint(
                AREA,
                AREA,
                TransitionDirection::Workspace {
                    toward_bottom_right: false,
                },
            )
        );
        assert_ne!(endpoint.x(), OFFSCREEN_POS);
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hide_then_show_before_a_clock_keeps_the_visible_frame() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), AREA);

        fixture.core.handle().handle_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "other".to_owned(),
                monitor: None,
            },
        });
        fixture.core.step(fixture.now);
        fixture.core.handle().handle_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "0".to_owned(),
                monitor: None,
            },
        });
        fixture.core.step(fixture.now);

        let compositor = &mut fixture.compositor;
        let now = fixture.now;
        fixture
            .native_tasks
            .run_until(async { compositor.clock(now) })
            .await;
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn vertical_scrolling_exit_and_return_follow_the_prior_full_geometry() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, layout = 'scrolling', minimum_height = 600 }",
            "return {}",
            true,
        )
        .await;
        let ids = [
            fixture.admit().await,
            fixture.admit().await,
            fixture.admit().await,
            fixture.admit().await,
        ];
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture.windows.take_placements();
        fixture.windows.take_submissions();

        for _ in 0..3 {
            fixture
                .action(Action::Focus {
                    target: FocusTarget::Down,
                })
                .await;
            fixture.advance(Duration::from_millis(180));
            fixture.receive_publication(|_| {}).await;
        }
        let exit_placements = fixture.windows.take_placements();
        let hidden = ids
            .into_iter()
            .find_map(|id| {
                tiled_windows(&fixture.scene.publication().unwrap().monitors[0].layout)
                    .iter()
                    .find_map(|(window, entry)| match entry {
                        WorkspaceEntry::Tiling {
                            rectangle,
                            visible_rectangle,
                            ..
                        } if *window == id && visible_rectangle.is_empty() => {
                            Some((id, *rectangle))
                        }
                        _ => None,
                    })
            })
            .expect("fully clipped tile");
        let exit_endpoint = exit_placements
            .iter()
            .rev()
            .find_map(|(id, rectangle)| (*id == hidden.0).then_some(*rectangle))
            .expect("scrolling exit endpoint placement");
        assert_eq!(
            exit_endpoint,
            bounded_transition_endpoint(hidden.1, AREA, scrolling_direction(hidden.1, AREA),)
        );
        assert_eq!(exit_endpoint.x(), hidden.1.x());
        assert_eq!(exit_endpoint.width(), hidden.1.width());
        assert_eq!(fixture.windows.frame(hidden.0).y(), OFFSCREEN_POS);
        assert!(hidden.1.y().value() < 0);

        for _ in 0..3 {
            fixture
                .action(Action::Focus {
                    target: FocusTarget::Up,
                })
                .await;
        }
        let target = tiled_windows(&fixture.scene.publication().unwrap().monitors[0].layout)
            .iter()
            .find_map(|(window, entry)| match entry {
                WorkspaceEntry::Tiling {
                    rectangle,
                    visible_rectangle,
                    ..
                } if *window == hidden.0 && !visible_rectangle.is_empty() => Some(*rectangle),
                _ => None,
            })
            .expect("returned tile");
        assert_eq!(fixture.windows.frame(hidden.0), exit_endpoint);
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        let return_midpoint = fixture.windows.frame(hidden.0);
        assert_ne!(return_midpoint, exit_endpoint);
        assert_ne!(return_midpoint, target);

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let workspace_endpoint = bounded_transition_endpoint(
            target,
            AREA,
            TransitionDirection::Workspace {
                toward_bottom_right: false,
            },
        );
        let expected_workspace_midpoint =
            match RectangleAnimation::start(return_midpoint, workspace_endpoint, fixture.now)
                .frame(fixture.now + Duration::from_millis(90))
            {
                RectangleProgress::Running(frame) => frame,
                RectangleProgress::Complete(_) => panic!("midpoint completed early"),
            };
        assert_eq!(fixture.windows.frame(hidden.0), return_midpoint);
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(hidden.0), expected_workspace_midpoint);
        assert_ne!(fixture.windows.frame(hidden.0), exit_endpoint);
        assert_ne!(fixture.windows.frame(hidden.0), target);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn animated_exit_preserves_the_complete_hide_and_minimize_budget() {
    controlled(async {
        const MAX_HIDE_ATTEMPTS: u8 = 6;
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture.windows.take_placements();
        fixture.windows.take_submissions();
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await;
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.compositor.records[&id].hide_attempts, 0);
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.compositor.records[&id].hide_attempts, 1);

        for expected_attempts in 2..=MAX_HIDE_ATTEMPTS {
            fixture.advance(Duration::from_millis(210));
            fixture.windows.external_restore(id);
            fixture.windows.external_move(id, INITIAL);
            fixture.windows.take_submissions();
            fixture
                .notify(WindowNotification::ImmediateMovementObserved(
                    fixture.windows.movement_observation(id, fixture.now),
                ))
                .await;
            assert_eq!(
                fixture.compositor.records[&id].hide_attempts,
                expected_attempts
            );
            let submissions = fixture.windows.take_submissions();
            assert_eq!(
                submissions.contains(&(Some(id), "minimize")),
                expected_attempts >= 4
            );
        }
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_exit_reaches_the_bounded_endpoint_before_parking() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture.windows.take_placements();
        fixture.windows.take_submissions();

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(fixture.compositor.records[&id].hide_attempts, 0);
        fixture.windows.take_placements();
        fixture.windows.take_submissions();

        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(
            fixture.windows.take_placements(),
            vec![(id, PixelRect::new(1, 1, 960, 600))]
        );
        assert!(
            fixture
                .windows
                .take_submissions()
                .iter()
                .any(|submission| { *submission == (Some(id), "hide") })
        );
        assert_eq!(fixture.compositor.records[&id].hide_attempts, 1);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_exit_stays_inside_the_assigned_monitor() {
    controlled(async {
        let assigned_bounds = PixelRect::new(-1200, 100, 1200, 900);
        let mut fixture = CoreCompositor::with_animation(
            vec![
                display(1, "primary", AREA),
                display(2, "assigned", assigned_bounds),
            ],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: Some("assigned".to_owned()),
                },
            })
            .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        let target = fixture.windows.frame(id);
        assert!(rectangle_is_inside(target, assigned_bounds));
        fixture.windows.take_placements();

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: Some("assigned".to_owned()),
                },
            })
            .await;
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert!(rectangle_is_inside(
            fixture.windows.frame(id),
            assigned_bounds
        ));

        let endpoint = bounded_transition_endpoint(
            target,
            assigned_bounds,
            TransitionDirection::Workspace {
                toward_bottom_right: false,
            },
        );
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert!(fixture.windows.take_placements().contains(&(id, endpoint)));
        assert!(rectangle_is_inside(endpoint, assigned_bounds));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_reveal_interrupts_exit_from_the_current_frame() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await;
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        let exit_midpoint = fixture.windows.frame(id);
        assert_ne!(exit_midpoint, AREA);
        assert_ne!(exit_midpoint, PixelRect::new(1, 1, 960, 600));

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(fixture.windows.frame(id), exit_midpoint);
        let expected_return_midpoint =
            match RectangleAnimation::start(exit_midpoint, AREA, fixture.now)
                .frame(fixture.now + Duration::from_millis(90))
            {
                RectangleProgress::Running(frame) => frame,
                RectangleProgress::Complete(_) => panic!("midpoint completed early"),
            };
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        let return_midpoint = fixture.windows.frame(id);
        assert_eq!(return_midpoint, expected_return_midpoint);
        assert_ne!(return_midpoint, PixelRect::new(1, 1, 960, 600));
        assert_ne!(return_midpoint, AREA);
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn newly_managed_hidden_window_parks_without_a_visible_frame() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.windows.spawn(INITIAL);
        let (window, rect, monitor) = fixture.windows.read_window_facts(id).unwrap();
        fixture.windows.external_move(id, rect);
        fixture.windows.set_observation(window);
        fixture.hook_event(event_hooks::window_created, id).await;
        fixture.deliver_native_notifications().await;
        fixture.compositor.core_handle.handle_action(Action::Move {
            target: MoveTarget::Workspace {
                name: "hidden".to_owned(),
                monitor: None,
            },
        });
        fixture.receive_publication(|_| {}).await;

        assert!(fixture.windows.take_placements().is_empty());
        assert!(
            fixture
                .windows
                .take_submissions()
                .contains(&(Some(id), "hide"))
        );
        assert_eq!(fixture.windows.frame(id).x(), OFFSCREEN_POS);
        assert_eq!(monitor, MonitorHandle::new(1));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn fullscreen_hides_and_reveals_other_windows_in_place() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let ids = [fixture.admit().await, fixture.admit().await];
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture.windows.take_placements();
        fixture.windows.take_submissions();

        let tiled_frames = ids.map(|id| (id, fixture.windows.frame(id)));
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        let fullscreen = ids
            .into_iter()
            .find(|id| fullscreen_placement(fixture.scene.publication().unwrap(), *id).is_some())
            .expect("one window becomes fullscreen");
        let fullscreen_target =
            fullscreen_placement(fixture.scene.publication().unwrap(), fullscreen)
                .expect("published fullscreen target")
                .0;
        let fullscreen_start = tiled_frames
            .into_iter()
            .find_map(|(id, frame)| (id == fullscreen).then_some(frame))
            .expect("prior tiled frame");
        let hidden = ids
            .into_iter()
            .find(|id| fullscreen_placement(fixture.scene.publication().unwrap(), *id).is_none())
            .expect("fullscreen hides the other window");
        assert!(fixture.windows.take_placements().is_empty());
        assert!(
            fixture
                .windows
                .take_submissions()
                .contains(&(Some(hidden), "hide"))
        );

        let expected_midpoint =
            match RectangleAnimation::start(fullscreen_start, fullscreen_target, fixture.now)
                .frame(fixture.now + Duration::from_millis(90))
            {
                RectangleProgress::Running(frame) => frame,
                RectangleProgress::Complete(_) => panic!("midpoint completed early"),
            };
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(fullscreen), expected_midpoint);
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(fullscreen), fullscreen_target);

        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        assert_eq!(
            fixture.windows.frame(hidden),
            tiling_frame(&fixture, hidden)
        );
        assert_eq!(
            fixture.windows.take_placements(),
            vec![(hidden, tiling_frame(&fixture, hidden))]
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tab_switch_hides_and_reveals_in_place() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, layout = 'master' }",
            "return { primary = { ['0'] = { layout = 'master', master = { display = 'tabbed' }, master_count = 2 } } }",
            true,
        )
        .await;
        let ids = [fixture.admit().await, fixture.admit().await];
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture.windows.take_placements();
        fixture.windows.take_submissions();
        fixture
            .action(Action::Focus {
                target: FocusTarget::Tab {
                    direction: TabDirection::Prev,
                },
            })
            .await;
        assert!(fixture.windows.take_placements().len() <= 1);
        assert!(
            fixture
                .windows
                .take_submissions()
                .iter()
                .any(|submission| submission.1 == "hide")
        );
        assert!(ids.iter().any(|id| fixture.windows.frame(*id) == AREA));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn disabled_fullscreen_transition_submits_directly() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            false,
        )
        .await;
        let ids = [fixture.admit().await, fixture.admit().await];
        fixture.windows.take_placements();
        fixture.windows.take_submissions();
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        assert!(fixture.windows.take_placements().is_empty());
        assert!(
            fixture
                .windows
                .take_submissions()
                .iter()
                .any(|submission| submission.1 == "hide")
        );
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        let revealed = ids
            .into_iter()
            .find(|id| fixture.windows.frame(*id).x() != OFFSCREEN_POS)
            .expect("one window is revealed");
        assert_eq!(
            fixture.windows.frame(revealed),
            tiling_frame(&fixture, revealed)
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn disabled_scrolling_transition_submits_directly() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, layout = 'scrolling', minimum_height = 600 }",
            "return {}",
            false,
        )
        .await;
        let ids = [
            fixture.admit().await,
            fixture.admit().await,
            fixture.admit().await,
            fixture.admit().await,
        ];
        fixture.windows.take_placements();
        fixture.windows.take_submissions();

        for _ in 0..3 {
            fixture
                .action(Action::Focus {
                    target: FocusTarget::Down,
                })
                .await;
        }
        let hidden = ids
            .into_iter()
            .find(|id| {
                tiled_windows(&fixture.scene.publication().unwrap().monitors[0].layout)
                    .iter()
                    .any(|(window, entry)| {
                        *window == *id
                            && matches!(
                                entry,
                                WorkspaceEntry::Tiling {
                                    visible_rectangle,
                                    ..
                                } if visible_rectangle.is_empty()
                            )
                    })
            })
            .expect("fully clipped tile");
        assert!(fixture.windows.take_placements().is_empty());
        assert!(
            fixture
                .windows
                .take_submissions()
                .contains(&(Some(hidden), "hide"))
        );

        for _ in 0..3 {
            fixture
                .action(Action::Focus {
                    target: FocusTarget::Up,
                })
                .await;
        }
        let target = tiling_frame(&fixture, hidden);
        assert_eq!(fixture.windows.frame(hidden), target);
        assert_eq!(fixture.windows.take_placements(), vec![(hidden, target)]);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn disabled_workspace_transition_parks_and_reveals_directly() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture
            .reload_configuration("return { animation_enabled = false, border_size = 0 }")
            .await;
        fixture.windows.take_placements();
        fixture.windows.take_submissions();

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(fixture.windows.take_placements().is_empty());
        assert!(
            fixture
                .windows
                .take_submissions()
                .iter()
                .any(|submission| { *submission == (Some(id), "hide") })
        );
        assert_eq!(fixture.windows.frame(id).x(), OFFSCREEN_POS);

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tab_band_animation_tracks_shell_geometry_and_retires_on_omission() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { workspaces = { '0', 'other' }, border_size = 10, layout = 'master' }",
            "return { primary = { ['0'] = { layout = 'master', master = { display = 'tabbed' }, master_count = 2 } } }",
            true,
        )
        .await;
        fixture.admit().await;
        fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        fixture.take_calculated_tab_band_sets();

        let initial_container = match &fixture.scene.publication().unwrap().monitors[0].layout {
            MonitorLayout::Tiled { tabbed_containers, .. } => tabbed_containers[0].clone(),
            MonitorLayout::Fullscreen { .. } => panic!("expected tabbed layout"),
        };
        let initial_pair = (
            initial_container.tab_bar_band,
            initial_container.visible_tab_bar_band,
        );
        let initial_frame = render_inputs(&fixture.scene).unwrap().tabs[&initial_container.id]
            .native_frame();

        let proxy_window = fixture.scene.publication().unwrap().selected_window.unwrap();
        let original_appearance = fixture.scene.native_appearance(&proxy_window).unwrap().clone();
        let native_full = PixelRect::new(40, 50, 700, 500);
        let native_visible = PixelRect::new(70, 80, 500, 300);
        let mut proxy_appearance = original_appearance.clone();
        proxy_appearance.representation = NativeRepresentation::Thumbnail {
            rectangle: native_visible,
            source: PixelRect::new(30, 30, 500, 300),
            source_size: native_full.size(),
        };
        fixture
            .scene
            .update_native_appearance(NativeAppearanceUpdate::Changed {
                window: proxy_window,
                appearance: proxy_appearance,
            });
        let supplied_full = PixelRect::new(120, 140, 800, 600);
        let supplied_visible = PixelRect::new(180, 190, 620, 430);
        let supplied_band_full = PixelRect::new(
            initial_pair.0.x().value() + 20,
            initial_pair.0.y().value() + 30,
            initial_pair.0.width().value(),
            initial_pair.0.height().value(),
        );
        let supplied_band_visible = PixelRect::new(
            initial_pair.1.x().value() + 20,
            initial_pair.1.y().value() + 30,
            initial_pair.1.width().value(),
            initial_pair.1.height().value(),
        );
        fixture
            .scene
            .apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                proxies: vec![ProxyGeometry {
                    window: proxy_window,
                    full: supplied_full,
                    visible: supplied_visible,
                }],
                tab_bands: vec![TabBandGeometry {
                    container: initial_container.id,
                    full: supplied_band_full,
                    visible: supplied_band_visible,
                }],
            });
        let supplied_inputs = render_inputs(&fixture.scene).unwrap();
        let supplied_tab = &supplied_inputs.tabs[&initial_container.id];
        assert_eq!(supplied_tab.native_frame(), supplied_band_visible);
        assert_eq!(
            supplied_tab.content().canvas_size,
            supplied_band_full.to_logical(1.0).size()
        );
        let supplied_thumbnail = supplied_inputs
            .overlays
            .thumbnail_geometry(proxy_window)
            .unwrap();
        assert_eq!(supplied_thumbnail.frame, supplied_visible);
        assert_eq!(
            supplied_thumbnail.source_rect,
            PixelRect::new(60, 50, 620, 430)
        );
        assert_eq!(supplied_thumbnail.source_size, supplied_full.size());
        assert_eq!(supplied_thumbnail.window_frame, supplied_full);
        assert!(supplied_inputs.overlays.border_ids().contains(&proxy_window));
        let real_window = fixture
            .scene
            .publication()
            .unwrap()
            .windows
            .keys()
            .copied()
            .find(|window| *window != proxy_window)
            .unwrap();
        assert_eq!(
            supplied_inputs.reported_frames[&real_window].frame,
            INITIAL
        );
        assert!(supplied_inputs.overlays.border_ids().contains(&real_window));

        fixture
            .scene
            .apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                proxies: Vec::new(),
                tab_bands: Vec::new(),
            });
        let fallback_inputs = render_inputs(&fixture.scene).unwrap();
        assert_eq!(
            fallback_inputs.tabs[&initial_container.id]
                .content()
                .canvas_size,
            initial_pair.0.to_logical(1.0).size()
        );
        let fallback_thumbnail = fallback_inputs
            .overlays
            .thumbnail_geometry(proxy_window)
            .unwrap();
        assert_eq!(fallback_thumbnail.frame, native_visible);
        assert_eq!(
            fallback_thumbnail.source_rect,
            PixelRect::new(30, 30, 500, 300)
        );
        assert_eq!(fallback_thumbnail.source_size, native_full.size());
        fixture
            .scene
            .update_native_appearance(NativeAppearanceUpdate::Changed {
                window: proxy_window,
                appearance: original_appearance,
            });

        let started_at = fixture.now;
        fixture
            .reload_configuration(
                "return { workspaces = { '0', 'other' }, animation_enabled = true, border_size = 30, layout = 'master' }",
            )
            .await;
        let first_frames = fixture.take_calculated_tab_band_sets();
        let target_container = match &fixture.scene.publication().unwrap().monitors[0].layout {
            MonitorLayout::Tiled { tabbed_containers, .. } => tabbed_containers[0].clone(),
            MonitorLayout::Fullscreen { .. } => panic!("expected tabbed layout"),
        };
        let target_pair = (
            target_container.tab_bar_band,
            target_container.visible_tab_bar_band,
        );
        assert_ne!(target_pair, initial_pair);
        assert!(first_frames.iter().flatten().any(|geometry| {
            geometry.container == initial_container.id
                && (geometry.full, geometry.visible) == initial_pair
        }));
        assert!(!first_frames.iter().flatten().any(|geometry| {
            geometry.container == initial_container.id
                && (geometry.full, geometry.visible) == target_pair
        }));

        fixture.advance(Duration::from_millis(90));
        fixture.clock_and_apply_presentations(|_| {}).await;
        let midpoint = fixture
            .take_calculated_tab_band_sets()
            .into_iter()
            .flatten()
            .find(|geometry| geometry.container == initial_container.id)
            .unwrap();
        let expected = RectanglePairAnimation::start(
            initial_pair.0,
            initial_pair.1,
            target_pair.0,
            target_pair.1,
            started_at,
        )
        .frame(fixture.now);
        let expected_pair = (
            match expected.0 {
                RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
            },
            match expected.1 {
                RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
            },
        );
        assert_eq!((midpoint.full, midpoint.visible), expected_pair);
        let midpoint_inputs = render_inputs(&fixture.scene).unwrap();
        let midpoint_tab = &midpoint_inputs.tabs[&initial_container.id];
        assert_eq!(midpoint_tab.native_frame(), midpoint.visible);
        assert_eq!(
            midpoint_tab.content().surface_size,
            midpoint.visible.to_logical(1.0).size()
        );
        assert_eq!(
            midpoint_tab.content().canvas_size,
            midpoint.full.to_logical(1.0).size()
        );
        assert_eq!(
            midpoint_tab.content().is_highlighted,
            target_container.is_highlighted
        );
        assert_ne!(midpoint_tab.native_frame(), initial_frame);

        fixture
            .reload_configuration(
                "return { workspaces = { '0', 'other' }, animation_enabled = false, border_size = 30, layout = 'master' }",
            )
            .await;
        let disabled = fixture.take_calculated_tab_band_sets();
        assert!(disabled.iter().flatten().any(|geometry| {
            geometry.container == initial_container.id
                && (geometry.full, geometry.visible) == target_pair
        }));
        fixture.clock_and_apply_presentations(|_| {}).await;
        assert_eq!(fixture.take_calculated_tab_band_sets(), [Vec::new()]);

        fixture
            .reload_configuration(
                "return { workspaces = { '0', 'other' }, animation_enabled = true, border_size = 50, layout = 'master' }",
            )
            .await;
        fixture.take_calculated_tab_band_sets();
        fixture.advance(Duration::from_millis(90));
        fixture.clock_and_apply_presentations(|_| {}).await;
        fixture.take_calculated_tab_band_sets();

        fixture.compositor.core_handle.handle_action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        });
        fixture.core.step(fixture.now);
        fixture
            .core
            .effects()
            .borrow_mut()
            .files
            .insert(
                "config.lua".to_owned(),
                "return { workspaces = { '0', 'other' }, animation_enabled = true, border_size = 70, layout = 'master' }".to_owned(),
            );
        fixture.compositor.core_handle.reload();
        fixture.core.run_ready_batch(fixture.now).unwrap().unwrap();
        fixture.compositor.core_handle.handle_action(Action::Toggle {
            target: ToggleTarget::Fullscreen,
        });
        fixture.core.step(fixture.now);
        fixture.clock_and_apply_presentations(|_| {}).await;
        let reuse_sets = fixture.take_calculated_tab_band_sets();
        let returned_container = match &fixture.scene.publication().unwrap().monitors[0].layout {
            MonitorLayout::Tiled { tabbed_containers, .. } => &tabbed_containers[0],
            MonitorLayout::Fullscreen { .. } => panic!("expected returned tabs"),
        };
        assert!(reuse_sets.iter().flatten().all(|geometry| {
            geometry.container != initial_container.id
                || (geometry.full, geometry.visible)
                    == (
                        returned_container.tab_bar_band,
                        returned_container.visible_tab_bar_band,
                    )
        }));
        assert_eq!(returned_container.id, initial_container.id);
        assert_ne!(
            (returned_container.tab_bar_band, returned_container.visible_tab_bar_band),
            target_pair
        );
        let returned_inputs = render_inputs(&fixture.scene).unwrap();
        let returned_tab = &returned_inputs.tabs[&returned_container.id];
        assert_eq!(
            returned_tab.native_frame(),
            returned_container.visible_tab_bar_band
        );
        assert_eq!(
            returned_tab.content().canvas_size,
            returned_container.tab_bar_band.to_logical(1.0).size()
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn queued_decoration_targets_and_disable_relay_combined_exact_geometry() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { animation_enabled = true, border_size = 10, layout = 'master', minimum_height = 400 }",
            "return { primary = { ['0'] = { layout = 'master', master = { display = 'tabbed' }, master_count = 2 } } }",
            true,
        )
        .await;
        let ids = [
            fixture.admit().await,
            fixture.admit().await,
            fixture.admit().await,
            fixture.admit().await,
        ];
        fixture.compositor.core_handle.set_focus(ids[3]);
        fixture.receive_publication(|_| {}).await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        let initial_container = match &fixture.scene.publication().unwrap().monitors[0].layout {
            MonitorLayout::Tiled { tabbed_containers, .. } => tabbed_containers[0].clone(),
            MonitorLayout::Fullscreen { .. } => panic!("expected tabs"),
        };
        let initial_pair = (
            initial_container.tab_bar_band,
            initial_container.visible_tab_bar_band,
        );
        let proxy_window = fixture
            .compositor
            .records
            .iter()
            .find_map(|(window, record)| {
                matches!(record.presentation, NativeRepresentation::Thumbnail { .. })
                    .then_some(*window)
            })
            .expect("master secondary pane supplies a clipped proxy");
        let initial_proxy = tiled_windows(
            &fixture.scene.publication().unwrap().monitors[0].layout,
        )
        .iter()
        .find_map(|(window, entry)| match entry {
            WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle,
                ..
            } if *window == proxy_window => Some((*rectangle, *visible_rectangle)),
            _ => None,
        })
        .unwrap();
        fixture.take_calculated_geometry_sets();
        fixture.take_scene_update_records();

        let mut queued_publications = Vec::new();
        for top in [20, 40] {
            fixture.core.effects().borrow_mut().files.insert(
                "config.lua".to_owned(),
                format!("return {{ animation_enabled = true, border_size = 10, layout = 'master', minimum_height = 400, reserved_area = function() return {{ top = {top} }} end }}"),
            );
            fixture.compositor.core_handle.reload();
            queued_publications.push(fixture.core.step(fixture.now).state);
        }
        let latest_publication = queued_publications[1].clone();
        let started_at = fixture.now;
        fixture.clock_and_apply_presentations(|_| {}).await;
        let ordered_updates = fixture.take_scene_update_records();
        assert_eq!(
            ordered_updates
                .iter()
                .map(|record| &record.kind)
                .collect::<Vec<_>>(),
            [
                &SceneUpdateKind::LogicalPublication,
                &SceneUpdateKind::LogicalPublication,
                &SceneUpdateKind::CalculatedGeometry,
            ]
        );
        assert_publication_matches(
            ordered_updates[0].logical.as_ref().unwrap(),
            &queued_publications[0],
        );
        assert_publication_matches(
            ordered_updates[1].logical.as_ref().unwrap(),
            &latest_publication,
        );
        assert_publication_matches(fixture.scene.publication().unwrap(), &latest_publication);
        fixture.take_calculated_geometry_sets();
        let latest_container = match &latest_publication.monitors[0].layout {
            MonitorLayout::Tiled { tabbed_containers, .. } => tabbed_containers[0].clone(),
            MonitorLayout::Fullscreen { .. } => panic!("expected tabs"),
        };
        let latest_pair = (
            latest_container.tab_bar_band,
            latest_container.visible_tab_bar_band,
        );
        let latest_proxy = tiled_windows(&latest_publication.monitors[0].layout)
            .iter()
        .find_map(|(window, entry)| match entry {
            WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle,
                ..
            } if *window == proxy_window => Some((*rectangle, *visible_rectangle)),
            _ => None,
        })
        .unwrap();
        assert_ne!(latest_pair, initial_pair);
        assert_ne!(latest_proxy, initial_proxy);

        fixture.advance(Duration::from_millis(90));
        fixture.clock_and_apply_presentations(|_| {}).await;
        let midpoint_sets = fixture.take_calculated_geometry_sets();
        let (midpoint_proxies, midpoint_bands) = midpoint_sets.last().unwrap();
        let midpoint_band = midpoint_bands
            .iter()
            .find(|geometry| geometry.container == initial_container.id)
            .unwrap();
        let expected_band = RectanglePairAnimation::start(
            initial_pair.0,
            initial_pair.1,
            latest_pair.0,
            latest_pair.1,
            started_at,
        )
        .frame(fixture.now);
        assert_eq!(
            (midpoint_band.full, midpoint_band.visible),
            (
                match expected_band.0 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
                match expected_band.1 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
            )
        );
        assert!(midpoint_proxies.iter().any(|geometry| {
            geometry.window == proxy_window
                && (geometry.full, geometry.visible) != latest_proxy
        }));

        fixture
            .reload_configuration(
                "return { animation_enabled = false, border_size = 10, layout = 'master', minimum_height = 400, reserved_area = function() return { top = 40 } end }",
            )
            .await;
        let disabled_sets = fixture.take_calculated_geometry_sets();
        assert!(disabled_sets.iter().any(|(proxies, bands)| {
            proxies.iter().any(|geometry| {
                geometry.window == proxy_window
                    && (geometry.full, geometry.visible) == latest_proxy
            }) && bands.iter().any(|geometry| {
                geometry.container == initial_container.id
                    && (geometry.full, geometry.visible) == latest_pair
            })
        }));
        fixture.clock_and_apply_presentations(|_| {}).await;
        fixture.clock_and_apply_presentations(|_| {}).await;
        assert!(fixture
            .take_calculated_geometry_sets()
            .iter()
            .any(|(proxies, bands)| proxies.is_empty() && bands.is_empty()));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn visible_target_retargets_and_later_motion_starts_from_the_submitted_frame() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(11, 9, 1438, 905));

        fixture
            .reload_configuration("return { animation_enabled = true, border_size = 20 }")
            .await;
        let target = PixelRect::new(20, 20, 1560, 960);
        assert_eq!(fixture.windows.frame(id), PixelRect::new(11, 9, 1438, 905));
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(19, 19, 1545, 953));
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), target);

        fixture
            .reload_configuration("return { animation_enabled = true, border_size = 40 }")
            .await;
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(38, 38, 1525, 925));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn animation_setting_and_logical_minimization_stop_intermediates() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        let midpoint = fixture.windows.frame(id);
        assert_ne!(midpoint, INITIAL);
        assert_ne!(midpoint, AREA);

        fixture
            .reload_configuration("return { animation_enabled = false, border_size = 0 }")
            .await;
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture
            .reload_configuration("return { animation_enabled = true, border_size = 0 }")
            .await;
        assert_eq!(fixture.windows.frame(id), AREA);

        fixture
            .reload_configuration("return { animation_enabled = true, border_size = 20 }")
            .await;
        fixture.advance(Duration::from_millis(90));
        fixture.receive_publication(|_| {}).await;
        let later_midpoint = fixture.windows.frame(id);
        assert_ne!(later_midpoint, AREA);
        assert_ne!(later_midpoint, PixelRect::new(20, 20, 1560, 960));

        // Let suppression from the intermediate expire without another compositor clock,
        // which would otherwise complete the pending final placement first.
        fixture.advance(Duration::from_millis(210));
        minimize_through_native_observation(&mut fixture, id).await;
        assert!(fixture.scene.publication().unwrap().windows[&id].minimized);
        assert_eq!(fixture.windows.frame(id), later_midpoint);

        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), later_midpoint);
        fixture.shutdown().await;
    })
    .await;
}

async fn minimize_through_native_observation(fixture: &mut CoreCompositor, id: WindowHandle) {
    fixture.windows.external_minimize(id);
    fixture
        .notify(WindowNotification::ImmediateMovementObserved(
            fixture.windows.movement_observation(id, fixture.now),
        ))
        .await;
    assert!(fixture.scene.publication().unwrap().windows[&id].minimized);
}

async fn advance_core(fixture: &mut CoreCompositor, duration: Duration) {
    fixture.advance(duration);
    fixture.consume_elapsed_native_events().await;
    fixture.deliver_native_notifications().await;
    fixture.receive_publication(|_| {}).await;
}

fn observed_window(
    fixture: &CoreCompositor,
    id: WindowHandle,
    dragged_at: Option<Instant>,
) -> WindowNotification {
    fixture
        .windows
        .window_observed(id, dragged_at, fixture.now)
        .unwrap()
}

async fn deliver_settled_read(fixture: &mut CoreCompositor, id: WindowHandle) {
    fixture.windows.set_readable(id, false);
    fixture.hook_event(event_hooks::location_changed, id).await;
    fixture.deliver_native_notifications().await;
    fixture.receive_publication(|_| {}).await;
    fixture.windows.set_readable(id, true);
    fixture.advance(Duration::from_millis(210));
    fixture.consume_elapsed_native_events().await;
    fixture.deliver_native_notifications().await;
    fixture.receive_publication(|_| {}).await;
}

async fn deliver_expiry_read(fixture: &mut CoreCompositor) {
    advance_core(fixture, Duration::from_millis(210)).await;
    fixture.deliver_native_notifications().await;
    fixture.receive_publication(|_| {}).await;
}

async fn minimize_through_core(fixture: &mut CoreCompositor, id: WindowHandle) {
    advance_core(fixture, Duration::from_millis(210)).await;
    minimize_through_native_observation(fixture, id).await;
}

fn tiling_frame(fixture: &CoreCompositor, id: WindowHandle) -> PixelRect<Physical> {
    let state = fixture.scene.publication().unwrap();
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
                WorkspaceEntry::Float { .. } => fixture.windows.frame(id),
            })
        })
        .expect("window placement")
}

fn assert_minimized(scene: &OverlayScene, id: WindowHandle) {
    assert!(scene.publication().unwrap().windows[&id].minimized);
    assert!(scene.native_appearance(&id).is_some());
    let inputs = render_inputs(scene).unwrap();
    assert!(!inputs.reported_frames.contains_key(&id));
    assert!(inputs.overlays.border_ids().is_empty());
    assert!(inputs.overlays.retained_borders().contains(&id));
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
            let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = fixture.admit().await;
            advance_core(&mut fixture, Duration::from_millis(210)).await;
            fixture.windows.external_minimize(id);
            match route {
                "movement" => {
                    let notification = WindowNotification::ImmediateMovementObserved(
                        fixture.windows.movement_observation(id, fixture.now),
                    );
                    fixture.notify(notification).await;
                }
                "drag_end" => {
                    let notification = observed_window(&fixture, id, Some(fixture.now));
                    fixture.notify(notification).await;
                }
                "window_observed" => {
                    let notification = observed_window(&fixture, id, None);
                    fixture.notify(notification).await;
                }
                "settled_read" => deliver_settled_read(&mut fixture, id).await,
                "expiry_read" => deliver_expiry_read(&mut fixture).await,
                _ => unreachable!(),
            }
            assert!(
                fixture.scene.publication().unwrap().windows[&id].minimized,
                "{route}"
            );
            assert_minimized(&fixture.scene, id);
            fixture.shutdown().await;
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
            let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = fixture.admit().await;
            advance_core(&mut fixture, Duration::from_millis(210)).await;
            minimize_through_native_observation(&mut fixture, id).await;
            fixture.windows.external_restore(id);
            fixture.windows.external_move(id, AREA);
            if route != "expiry_read" {
                advance_core(&mut fixture, Duration::from_millis(210)).await;
            }
            match route {
                "movement" => {
                    let notification = WindowNotification::ImmediateMovementObserved(
                        fixture.windows.movement_observation(id, fixture.now),
                    );
                    fixture.notify(notification).await;
                }
                "drag_end" => {
                    let notification = observed_window(&fixture, id, Some(fixture.now));
                    fixture.notify(notification).await;
                }
                "window_observed" => {
                    let notification = observed_window(&fixture, id, None);
                    fixture.notify(notification).await;
                }
                "settled_read" => deliver_settled_read(&mut fixture, id).await,
                "expiry_read" => deliver_expiry_read(&mut fixture).await,
                _ => unreachable!(),
            }
            assert!(
                !fixture.scene.publication().unwrap().windows[&id].minimized,
                "{route}"
            );
            assert!(
                render_inputs(&fixture.scene)
                    .unwrap()
                    .reported_frames
                    .contains_key(&id)
            );
            fixture.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn minimized_evidence_during_submission_suppression_has_no_logical_effect() {
    controlled(async {
        for route in ["movement", "drag_end", "window_observed", "placement"] {
            let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = fixture.admit().await;
            fixture.windows.external_minimize(id);
            let notification = match route {
                "movement" => WindowNotification::ImmediateMovementObserved(
                    fixture.windows.movement_observation(id, fixture.now),
                ),
                "drag_end" => observed_window(&fixture, id, Some(fixture.now)),
                "window_observed" => observed_window(&fixture, id, None),
                "placement" => WindowNotification::PlacementChanged {
                    window_id: id,
                    read_started_at: fixture.now,
                    placement: Some(
                        crate::platform::windows::window_server::PlacementObservation::Minimized,
                    ),
                    constraints: None,
                },
                _ => unreachable!(),
            };
            fixture.notify(notification).await;
            assert!(
                !fixture.scene.publication().unwrap().windows[&id].minimized,
                "{route}"
            );
            fixture.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn ordinary_minimize_then_restore_joins_the_active_workspace() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let id = fixture.admit().await;
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        minimize_through_native_observation(&mut fixture, id).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        fixture.windows.external_restore(id);
        fixture.windows.external_move(id, AREA);
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        let notification = WindowNotification::ImmediateMovementObserved(
            fixture.windows.movement_observation(id, fixture.now),
        );
        fixture.notify(notification).await;

        let state = fixture.scene.publication().unwrap();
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
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn admission_rejects_ineligible_windows_and_accepts_application_styles() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        for condition in 0..14 {
            let id = fixture.windows.spawn(INITIAL);
            match condition {
                12 => fixture.windows.set_title(id, Some("OleMainThreadWndName")),
                13 => fixture.windows.set_title(id, Some("Program Manager")),
                _ => {}
            }
            let (mut window, mut rect, monitor) = fixture.windows.read_window_facts(id).unwrap();
            match condition {
                0 => window.state.visible = false,
                1 => window.state.minimized = true,
                2 => window.state.cloaked = true,
                3 => window.state.is_root = false,
                4 => window.state.style = WS_CHILD.0,
                5 => window.state.extended_style = WS_EX_TOOLWINDOW.0,
                6 => window.state.extended_style = WS_EX_NOACTIVATE.0,
                7 => window.state.extended_style = WS_EX_TRANSPARENT.0,
                8 => window.state.extended_style = WS_EX_DLGMODALFRAME.0,
                9 => rect = PixelRect::new(90, 70, 0, 240),
                10 => rect = PixelRect::new(90, 70, 300, 0),
                11 => window.state.style = WS_POPUP.0,
                12 | 13 => {}
                _ => unreachable!(),
            }
            fixture.admit_observation(window, rect, monitor).await;
            assert!(
                !fixture
                    .scene
                    .publication()
                    .unwrap()
                    .windows
                    .contains_key(&id)
            );
            assert_eq!(fixture.windows.frame(id), INITIAL);
        }

        for style in [0, WS_POPUP.0 | WS_THICKFRAME.0] {
            let id = fixture.windows.spawn(INITIAL);
            let (mut window, rect, monitor) = fixture.windows.read_window_facts(id).unwrap();
            window.state.style = style;
            window.state.extended_style = WS_EX_APPWINDOW.0;
            fixture.admit_observation(window, rect, monitor).await;
            assert!(
                fixture
                    .scene
                    .publication()
                    .unwrap()
                    .windows
                    .contains_key(&id)
            );
            assert_ne!(fixture.windows.frame(id), INITIAL);
        }

        let popup = fixture.windows.spawn(AREA);
        let (mut window, rect, monitor) = fixture.windows.read_window_facts(popup).unwrap();
        window.state.style = WS_POPUP.0;
        fixture.admit_observation(window, rect, monitor).await;
        let inputs = render_inputs(&fixture.scene).unwrap();
        assert!(!inputs.overlays.border_ids().contains(&popup));
        assert_eq!(inputs.taskbar.get(&popup), Some(&true));
        assert_eq!(fixture.windows.frame(popup), AREA);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn metadata_ignore_requires_an_exact_match() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, ignore = {{ process = 'editor.exe', class = 'EditorWindow', aumid = 'Example.Editor!Main', app = 'Editor', title = 'document' }} }",
            "return {}",
        )
        .await;
        let mut ignored = None;
        for difference in 0..6 {
            let id = fixture.windows.spawn(INITIAL);
            fixture.windows.set_title(id, Some("document"));
            fixture.windows.set_process(id, "editor.exe");
            fixture.windows.set_class(id, Some("EditorWindow"));
            fixture.windows.set_aumid(id, Some("Example.Editor!Main"));
            fixture.windows.set_app_name(id, Some("Editor"));
            match difference {
                0 => {},
                1 => fixture.windows.set_process(id, "other.exe"),
                2 => fixture.windows.set_class(id, None),
                3 => fixture.windows.set_aumid(id, Some("Example.Editor!Other")),
                4 => fixture.windows.set_app_name(id, None),
                5 => fixture.windows.set_title(id, Some("another document")),
                _ => unreachable!(),
            }
            fixture.admit_window(id).await;
            if difference == 0 {
                ignored = Some(id);
                assert!(!fixture.scene.publication().unwrap().windows.contains_key(&id));
            } else {
                assert!(fixture.scene.publication().unwrap().windows.contains_key(&id));
                assert!(render_inputs(&fixture.scene).unwrap().overlays.retained_borders().contains(&id));
            }
        }
        assert_eq!(fixture.windows.frame(ignored.unwrap()), INITIAL);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn preferred_metadata_routes_exact_match_and_leaves_near_match_current() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return { primary = { work = { layout = 'partition_tree', tree = { process = 'editor.exe', class = 'EditorWindow', aumid = 'Example.Editor!Main' } } } }",
        )
        .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;

        let near = fixture.windows.spawn(INITIAL);
        fixture.windows.set_process(near, "editor.exe");
        fixture.windows.set_class(near, Some("EditorWindow"));
        fixture.windows.set_aumid(near, None);
        fixture.admit_window(near).await;
        let state = fixture.scene.publication().unwrap();
        assert!(state.workspaces.iter().any(|workspace| {
            workspace.name == "home" && state.windows[&near].workspace == Some(workspace.id)
        }));

        let matched = fixture.windows.spawn(INITIAL);
        fixture.windows.set_process(matched, "editor.exe");
        fixture.windows.set_class(matched, Some("EditorWindow"));
        fixture.windows.set_aumid(matched, Some("Example.Editor!Main"));
        fixture.admit_window(matched).await;
        let state = fixture.scene.publication().unwrap();
        assert!(state.workspaces.iter().any(|workspace| {
            workspace.name == "work" && state.windows[&matched].workspace == Some(workspace.id)
        }));
        assert_eq!(state.windows[&near].workspace.and_then(|id| state.workspaces.iter().find(|workspace| workspace.id == id)).map(|workspace| workspace.name.as_str()), Some("home"));
        assert_eq!(fixture.windows.frame(matched), AREA);
        assert_ne!(fixture.windows.frame(near), AREA);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn title_updates_preserve_absence_and_publish_empty_and_changed_values() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.windows.spawn(INITIAL);
        fixture.windows.set_title(id, Some("original"));
        fixture.windows.set_app_name(id, Some("Editor"));
        fixture
            .windows
            .set_process_path(id, Some(r"C:\Apps\editor.exe"));
        fixture.admit_window(id).await;
        advance_core(&mut fixture, Duration::from_millis(210)).await;

        for (title, expected) in [
            (None, "original"),
            (Some(""), ""),
            (Some("renamed"), "renamed"),
        ] {
            fixture
                .notify(WindowNotification::TitleChanged {
                    window_id: id,
                    title: title.map(str::to_owned),
                })
                .await;
            let metadata = &fixture.scene.publication().unwrap().windows[&id].metadata;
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
async fn focus_observations_and_sink_requests_respect_submission_suppression() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let first = fixture.admit().await;
        let second = fixture.admit().await;

        fixture
            .notify(WindowNotification::FocusChanged(first))
            .await;
        assert_eq!(
            fixture.scene.publication().unwrap().selected_window,
            Some(second)
        );
        assert!(
            fixture
                .scene
                .native_appearance(&first)
                .unwrap()
                .native_focused
        );

        advance_core(&mut fixture, Duration::from_millis(510)).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "empty".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(fixture.scene.publication().unwrap().selected_window, None);
        assert_eq!(fixture.sink_focus_requests.len(), 1);
        fixture
            .notify(WindowNotification::FocusChanged(first))
            .await;
        assert_eq!(fixture.scene.publication().unwrap().selected_window, None);
        assert!(
            !fixture.scene.publication().unwrap().windows[&first].urgent,
            "accepted sink focus must suppress the observation before Core can mark it urgent"
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn rejected_sink_focus_does_not_suppress_the_next_observation() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let first = fixture.admit().await;
        let _second = fixture.admit().await;
        advance_core(&mut fixture, Duration::from_millis(510)).await;
        fixture.presentations.close();

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "empty".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(fixture.scene.publication().unwrap().selected_window, None);
        assert!(fixture.sink_focus_requests.is_empty());

        fixture
            .notify(WindowNotification::FocusChanged(first))
            .await;
        let logical = fixture.scene.publication().unwrap();
        assert_eq!(logical.selected_window, None);
        assert!(
            logical.windows[&first].urgent,
            "a rejected sink request must leave compositor suppression inactive so Core receives the observation"
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn adopted_native_focus_still_activates_the_new_selection() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let first = fixture.admit().await;
        let second = fixture.admit().await;
        assert_eq!(
            fixture.scene.publication().unwrap().selected_window,
            Some(second)
        );
        advance_core(&mut fixture, Duration::from_millis(510)).await;
        fixture.windows.take_submissions();

        fixture
            .notify(WindowNotification::FocusChanged(first))
            .await;

        assert_eq!(
            fixture.scene.publication().unwrap().selected_window,
            Some(first)
        );
        assert!(
            fixture
                .windows
                .take_submissions()
                .contains(&(Some(first), "activate"))
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_removal_retires_focused_presentation_for_destroy_hide_and_cloak() {
    controlled(async {
        for removal in [
            event_hooks::window_destroyed,
            event_hooks::window_hidden,
            event_hooks::window_cloaked,
        ] {
            let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            let id = fixture.admit().await;
            fixture.notify(WindowNotification::FocusChanged(id)).await;
            assert!(matches!(
                render_inputs(&fixture.scene).unwrap().sink_order,
                SinkOrder::Below(window) if window == id
            ));

            fixture.hook_event(removal, id).await;
            fixture.deliver_native_notifications().await;
            fixture.receive_publication(|_| {}).await;
            assert_retired(&fixture.scene, id);
            fixture.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn monitor_topology_scale_margins_and_reload_flow_through_core_and_compositor() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut fixture = CoreCompositor::with_configuration(
            vec![
                display_with_scale(2, "same", secondary, Some(2.0)),
                display_with_scale(1, "same", AREA, Some(1.0)),
            ],
            "return { border_size = 0, reserved_area = function(monitor) return { top = if monitor.name == 'same #1' then 30 else 10 } end }",
            "return {}",
        )
        .await;
        let id = fixture.admit().await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(0, 30, 1600, 970));
        assert_eq!(render_inputs(&fixture.scene).unwrap().reported_frames[&id].scale, 1.0);
        assert_eq!(
            fixture
                .scene
                .publication()
                .unwrap()
                .monitors
                .iter()
                .find(|monitor| monitor.handle == MonitorHandle::new(2))
                .unwrap()
                .scale,
            Some(2.0)
        );

        fixture
            .action(Action::Move {
                target: MoveTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: Some("same #2".to_owned()),
                },
            })
            .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: Some("same #2".to_owned()),
                },
            })
            .await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(1600, 20, 1200, 880));

        fixture.windows.constraint_reads.borrow_mut().clear();
        fixture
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
        assert!(fixture.windows.constraint_reads.borrow().contains(&id));
        assert_eq!(fixture.windows.frame(id), PixelRect::new(1600, 20, 1200, 830));
        assert_eq!(render_inputs(&fixture.scene).unwrap().reported_frames[&id].scale, 1.5);

        fixture
            .reload_configuration(
                "return { animation_enabled = false, border_size = 12, log_level = 'error', start_at_login = true, reserved_area = function() return { top = 30 } end }",
            )
            .await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(1612, 42, 1176, 796));
        {
            let effects = fixture.core.effects().borrow();
            assert!(matches!(
                effects.configuration_effects.as_slice(),
                [.., dome_core::test_harness::ConfigurationEffect::SetLogLevel(crate::config::LogLevel::Error), dome_core::test_harness::ConfigurationEffect::SyncLoginItem(true)]
            ));
        }
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unavailable_monitor_scale_preserves_native_geometry_and_recovers_presentation() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display_with_scale(1, "primary", AREA, Some(2.0))],
            "return { border_size = 10 }",
            "return {}",
        )
        .await;
        let id = fixture.admit().await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(20, 20, 1560, 960));
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&id].scale,
            2.0
        );

        fixture
            .replace_monitors(vec![display_with_scale(1, "primary", AREA, None)])
            .await;
        let unavailable = render_inputs(&fixture.scene).unwrap();
        assert_eq!(fixture.windows.frame(id), PixelRect::new(10, 10, 1580, 980));
        assert!(!unavailable.reported_frames.contains_key(&id));
        assert_eq!(unavailable.taskbar.get(&id), Some(&false));
        assert!(unavailable.overlays.retained_borders().contains(&id));

        fixture
            .replace_monitors(vec![display_with_scale(1, "primary", AREA, Some(1.5))])
            .await;
        let recovered = render_inputs(&fixture.scene).unwrap();
        assert_eq!(fixture.windows.frame(id), PixelRect::new(15, 15, 1570, 970));
        assert_eq!(recovered.reported_frames[&id].scale, 1.5);
        assert_eq!(recovered.taskbar.get(&id), Some(&true));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unavailable_monitor_read_keeps_topology_and_skips_constraint_refresh() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut fixture = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        let id = fixture.admit().await;
        fixture.windows.constraint_reads.borrow_mut().clear();
        fixture.windows.configured_monitors.borrow_mut().clear();
        fixture.refresh_monitors().await;

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "retained-secondary".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let state = fixture.scene.publication().unwrap();
        assert_eq!(state.monitors.len(), 2);
        assert!(state.workspaces.iter().any(|workspace| {
            workspace.name == "retained-secondary" && workspace.monitor == MonitorHandle::new(2)
        }));
        assert!(fixture.windows.constraint_reads.borrow().is_empty());
        assert!(state.windows.contains_key(&id));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn renamed_detached_and_returned_monitor_updates_workspace_identity_and_geometry() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut fixture = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "remote".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let id = fixture.admit().await;
        assert_eq!(fixture.windows.frame(id), secondary);

        fixture
            .replace_monitors(vec![display_with_scale(
                1,
                "renamed",
                PixelRect::new(100, 50, 1400, 900),
                Some(2.0),
            )])
            .await;
        let logical = fixture.scene.publication().unwrap();
        assert_eq!(logical.monitors[0].device_name, "renamed");
        assert_eq!(logical.monitors[0].unique_name, "renamed");
        assert_eq!(logical.monitors[0].gdi_device.as_deref(), Some("DISPLAY1"));
        assert_eq!(
            logical.monitors[0].system_work_area,
            PixelRect::new(100, 50, 1400, 900)
        );
        let parked = crate::platform::windows::overlays::scene::workspaces_from_published(logical)
            .into_iter()
            .find(|workspace| workspace.name == "remote")
            .unwrap();
        assert_eq!(parked.state, crate::action::WorkspaceState::Parked);
        assert_eq!(parked.gdi_device, None);
        assert!(!parked.is_visible);
        assert_eq!(fixture.windows.frame(id).x(), OFFSCREEN_POS);
        assert!(
            !render_inputs(&fixture.scene)
                .unwrap()
                .reported_frames
                .contains_key(&id)
        );

        let returned = PixelRect::new(1600, 20, 1300, 880);
        fixture
            .replace_monitors(vec![
                display_with_scale(1, "renamed", PixelRect::new(100, 50, 1400, 900), Some(2.0)),
                display_with_scale(3, "secondary", returned, Some(1.5)),
            ])
            .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "remote".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let attached = crate::platform::windows::overlays::scene::workspaces_from_published(
            fixture.scene.publication().unwrap(),
        )
        .into_iter()
        .find(|workspace| workspace.name == "remote")
        .unwrap();
        assert_eq!(attached.state, crate::action::WorkspaceState::Attached);
        assert_eq!(attached.gdi_device.as_deref(), Some("DISPLAY3"));
        assert_eq!(fixture.windows.frame(id), returned);
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&id].scale,
            1.5
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn unknown_monitor_float_observations_preserve_geometry_and_apply_constraints() {
    controlled(async {
        for placement_changed in [false, true] {
            let mut fixture = CoreCompositor::with_configuration(
                vec![display(1, "primary", AREA)],
                "return { border_size = 0, layout = 'master' }",
                "return {}",
            )
            .await;
            let id = fixture.admit().await;
            fixture
                .action(Action::Toggle {
                    target: ToggleTarget::Float,
                })
                .await;
            advance_core(&mut fixture, Duration::from_millis(210)).await;
            let moved = PixelRect::new(250, 300, 550, 450);
            fixture.windows.external_move(id, moved);
            fixture.windows.set_monitor(id, MonitorHandle::new(99));
            fixture.windows.set_constraints(
                id,
                LimitObservation {
                    max_width: dome_core::LimitUpdate::Set(FractionalLength::new(400.0)),
                    ..LimitObservation::default()
                },
            );
            let mut window = fixture.windows.read_window_facts(id).unwrap().0;
            window.corner_radius = FractionalLength::new(8.0);
            fixture.windows.set_observation(window);
            if placement_changed {
                fixture.hook_event(event_hooks::location_changed, id).await;
                fixture.deliver_native_notifications().await;
                advance_core(&mut fixture, Duration::from_millis(110)).await;
            } else {
                fixture.hook_event(event_hooks::move_size_ended, id).await;
                fixture.deliver_native_notifications().await;
                fixture.receive_publication(|_| {}).await;
            }
            let drawing = render_inputs(&fixture.scene).unwrap();
            assert_eq!(drawing.reported_frames[&id].frame, moved);
            assert_eq!(fixture.windows.frame(id), moved);
            assert_eq!(
                drawing.overlays.border_corner_radius(id),
                Some(FractionalLength::new(8.0))
            );
            assert_eq!(
                fixture.scene.publication().unwrap().windows[&id].display_mode,
                dome_core::DisplayMode::Float
            );
            fixture
                .action(Action::Toggle {
                    target: ToggleTarget::Float,
                })
                .await;
            assert_eq!(
                fixture.windows.frame(id).width(),
                dome_core::Length::new(400)
            );
            fixture.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn lua_command_result_preserves_bytes_and_exit_status() {
    use std::os::windows::process::ExitStatusExt;

    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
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
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let completion = fixture.core.effects().borrow_mut().hold_execute();
        completion
            .send(Ok(Output {
                status: std::process::ExitStatus::from_raw(7),
                stdout: vec![65, 0, 255],
                stderr: vec![66, 128, 0],
            }))
            .unwrap();

        fixture
            .compositor
            .core_handle
            .run_binding("main".to_owned(), "x".parse().unwrap());
        fixture.receive_publication(|_| {}).await;

        let logical = fixture.scene.publication().unwrap();
        assert!(logical.workspaces.iter().any(|workspace| {
            workspace.id == logical.focused_workspace && workspace.name == "converted"
        }));
        assert_eq!(fixture.core.effects().borrow().executed(), ["controlled"]);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn lua_invalid_command_is_catchable_and_valid_command_continues() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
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
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let invalid = fixture.core.effects().borrow_mut().hold_execute();
        invalid
            .send(Err(anyhow::anyhow!("command contains a NUL byte")))
            .unwrap();
        let valid = fixture.core.effects().borrow_mut().hold_execute();
        valid
            .send(Ok(Output {
                status: std::process::ExitStatus::default(),
                stdout: Vec::new(),
                stderr: Vec::new(),
            }))
            .unwrap();

        fixture
            .compositor
            .core_handle
            .run_binding("main".to_owned(), "x".parse().unwrap());
        fixture.receive_publication(|_| {}).await;

        let logical = fixture.scene.publication().unwrap();
        assert!(logical.workspaces.iter().any(|workspace| {
            workspace.id == logical.focused_workspace && workspace.name == "continued"
        }));
        assert_eq!(
            fixture.core.effects().borrow().executed(),
            ["invalid\0command", "valid"]
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn topology_refresh_reuses_runtime_margin_state_and_clears_constraints() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut fixture = CoreCompositor::with_configuration(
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
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let id = fixture.admit().await;
        fixture
            .compositor
            .core_handle
            .run_binding("main".to_owned(), "r".parse().unwrap());
        fixture.receive_publication(|_| {}).await;
        fixture.windows.constraint_reads.borrow_mut().clear();
        fixture
            .replace_monitors(vec![
                display(1, "primary", AREA),
                display(2, "secondary", PixelRect::new(1600, 0, 1200, 850)),
            ])
            .await;
        assert!(fixture.windows.constraint_reads.borrow().contains(&id));
        assert_eq!(fixture.windows.frame(id), PixelRect::new(1600, 40, 1200, 810));

        fixture.windows.set_constraints(
            id,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Set(FractionalLength::new(400.0)),
                ..LimitObservation::default()
            },
        );
        fixture.refresh_monitors().await;
        assert_eq!(fixture.windows.frame(id).width(), dome_core::Length::new(400));

        fixture.windows.set_constraints(
            id,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Cleared,
                ..LimitObservation::default()
            },
        );
        fixture.refresh_monitors().await;
        assert!(fixture.windows.frame(id).width() > dome_core::Length::new(400));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn monitor_rename_recomputes_reserved_area_and_native_geometry() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, reserved_area = function(monitor) if monitor.name == 'primary' then return { top = 40 } else return { left = 70 } end end }",
            "return {}",
        )
        .await;
        let id = fixture.admit().await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(0, 40, 1600, 960));
        fixture
            .replace_monitors(vec![display(1, "renamed", AREA)])
            .await;
        assert_eq!(fixture.windows.frame(id), PixelRect::new(70, 0, 1530, 1000));
        assert_eq!(fixture.scene.publication().unwrap().monitors[0].unique_name, "renamed");
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn expanded_system_area_reclassifies_and_restores_hidden_borderless_window() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, reserved_area = function() return { top = 100 } end }",
            "return {}",
        )
        .await;
        let id = fixture.windows.spawn(AREA);
        let (window, rect, monitor) = fixture.windows.read_window_facts(id).unwrap();
        fixture.admit_observation(window, rect, monitor).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(fixture.windows.minimized(id));

        let expanded = PixelRect::new(0, 0, 1800, 1100);
        fixture
            .replace_monitors(vec![display(1, "primary", expanded)])
            .await;
        fixture.windows.external_move(id, AREA);
        fixture.windows.set_monitor(id, MonitorHandle::new(1));
        fixture.hook_event(event_hooks::move_size_ended, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "0".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(
            fixture.scene.publication().unwrap().windows[&id].display_mode,
            dome_core::DisplayMode::Tiling
        );
        assert!(!fixture.windows.minimized(id));
        assert_eq!(
            fixture.windows.frame(id),
            PixelRect::new(0, 100, 1800, 1000)
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn constraint_fullscreen_and_workspace_actions_submit_published_geometry() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, layout = 'master' }",
            "return {}",
        )
        .await;
        let first = fixture.admit().await;
        let second = fixture.admit().await;
        fixture.windows.set_constraints(
            first,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Set(FractionalLength::new(400.0)),
                ..LimitObservation::default()
            },
        );
        fixture.refresh_monitors().await;
        assert!(fixture.windows.frame(first).width() <= dome_core::Length::new(400));
        assert_eq!(fixture.windows.frame(first), tiling_frame(&fixture, first));

        fixture.action(Action::Grow).await;
        assert!(fixture.windows.frame(first).width() <= dome_core::Length::new(400));
        fixture.windows.set_constraints(
            first,
            LimitObservation {
                max_width: dome_core::LimitUpdate::Cleared,
                ..LimitObservation::default()
            },
        );
        fixture.refresh_monitors().await;
        assert!(fixture.windows.frame(first).width() > dome_core::Length::new(400));

        let tiled = fixture.windows.frame(second);
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        assert_eq!(fixture.windows.frame(second), AREA);
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Fullscreen,
            })
            .await;
        assert_eq!(fixture.windows.frame(second), tiled);

        let home_frames = [fixture.windows.frame(first), fixture.windows.frame(second)];
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        for (id, home_frame) in [first, second].into_iter().zip(home_frames) {
            let parked = fixture.windows.frame(id);
            assert_eq!(parked.x(), OFFSCREEN_POS);
            assert_eq!(parked.size(), home_frame.size());
            assert!(!fixture.windows.minimized(id));
        }
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(fixture.windows.frame(first), home_frames[0]);
        assert_eq!(fixture.windows.frame(second), home_frames[1]);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_selection_restores_the_workspace_on_its_named_monitor() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut fixture = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let id = fixture.admit().await;
        assert_eq!(fixture.windows.frame(id), secondary);
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".to_owned(),
                    monitor: Some("primary".to_owned()),
                },
            })
            .await;
        assert_ne!(fixture.windows.frame(id), secondary);

        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await;
        let workspaces = crate::platform::windows::overlays::scene::workspaces_from_published(
            fixture.scene.publication().unwrap(),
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
        assert_eq!(fixture.windows.frame(id), secondary);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn borderless_workspace_switch_uses_minimize_without_resizing_and_restores_tiling() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let id = fixture.windows.spawn(AREA);
        let (window, rect, monitor) = fixture.windows.read_window_facts(id).unwrap();
        fixture.admit_observation(window, rect, monitor).await;
        fixture.action(Action::Grow).await;
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(fixture.windows.minimized(id));
        assert_eq!(fixture.windows.frame(id), AREA);
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().taskbar.get(&id),
            Some(&false)
        );
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(!fixture.windows.minimized(id));
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn thumbnail_proxy_overrides_animate_crop_without_moving_the_parked_source() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { animation_enabled = true, border_size = 10, layout = 'scrolling', minimum_height = 400 }",
            "return {}",
            true,
        )
        .await;
        let ids = [
            fixture.admit().await,
            fixture.admit().await,
            fixture.admit().await,
        ];
        fixture.compositor.core_handle.set_focus(ids[2]);
        fixture.receive_publication(|_| {}).await;
        let thumbnail = ids
            .into_iter()
            .find(|id| {
                matches!(
                    fixture.compositor.records[id].presentation,
                    NativeRepresentation::Thumbnail { .. }
                )
            })
            .expect("scrolling layout selects a thumbnail presentation");
        let parked = fixture.windows.frame(thumbnail);
        assert_eq!(parked.x(), OFFSCREEN_POS);
        assert_eq!(parked.y(), OFFSCREEN_POS);
        let initial_thumbnail_submissions = fixture
            .windows
            .take_submissions()
            .into_iter()
            .filter(|(window, operation)| {
                *window == Some(thumbnail) && *operation == "place_window"
            })
            .count();
        assert_eq!(initial_thumbnail_submissions, 1);
        assert_eq!(
            fixture
                .windows
                .take_placements()
                .into_iter()
                .filter(|(window, _)| *window == thumbnail)
                .collect::<Vec<_>>(),
            [(thumbnail, parked)]
        );
        fixture.take_calculated_proxy_sets();
        let shown_before_change = fixture.compositor.records[&thumbnail]
            .animation
            .shown_proxy
            .unwrap();
        let published_before_change = tiled_windows(
            &fixture.scene.publication().unwrap().monitors[0].layout,
        )
        .iter()
        .find_map(|(window, entry)| match entry {
            WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle,
                ..
            } if *window == thumbnail => Some((*rectangle, *visible_rectangle)),
            _ => None,
        })
        .expect("thumbnail has published full and visible geometry");
        assert_eq!(shown_before_change, published_before_change);
        assert_ne!(shown_before_change.0, parked);
        assert_ne!(shown_before_change.1, parked);

        let supplied_full = PixelRect::new(120, 100, 800, 600);
        let supplied_visible = PixelRect::new(180, 140, 620, 430);
        fixture
            .scene
            .apply_scene_update(DesktopShellSceneUpdate::CalculatedGeometry {
                tab_bands: Vec::new(),
                proxies: vec![ProxyGeometry {
                    window: thumbnail,
                    full: supplied_full,
                    visible: supplied_visible,
                }],
            });
        let supplied = render_inputs(&fixture.scene).unwrap();
        let supplied_thumbnail = supplied
            .overlays
            .thumbnail_geometry(thumbnail)
            .unwrap();
        assert_eq!(supplied_thumbnail.frame, supplied_visible);
        assert_eq!(
            supplied_thumbnail.source_rect,
            PixelRect::new(60, 40, 620, 430)
        );
        assert_eq!(supplied_thumbnail.source_size, supplied_full.size());
        assert_eq!(supplied_thumbnail.window_frame, supplied_full);
        assert!(supplied.overlays.border_ids().contains(&thumbnail));

        fixture
            .reload_configuration(
                "return { animation_enabled = true, border_size = 10, layout = 'scrolling', minimum_height = 450 }",
            )
            .await;
        fixture.take_calculated_proxy_sets();
        let first_target = fixture.compositor.records[&thumbnail]
            .animation
            .animation
            .and_then(|animation| match animation {
                PresentationAnimation::Proxy(animation) => Some(animation.target()),
                PresentationAnimation::Real(_) => None,
            })
            .expect("changed thumbnail target starts paired animation");
        let first_park = PixelRect::new(
            -32_000,
            -32_000,
            first_target.0.width().value(),
            first_target.0.height().value(),
        );
        assert_eq!(
            fixture
                .windows
                .take_submissions()
                .into_iter()
                .filter(|(window, operation)| {
                    *window == Some(thumbnail) && *operation == "place_window"
                })
                .count(),
            1
        );
        assert_eq!(
            fixture
                .windows
                .take_placements()
                .into_iter()
                .filter(|(window, _)| *window == thumbnail)
                .collect::<Vec<_>>(),
            [(thumbnail, first_park)]
        );
        let first_started_at = fixture.now;
        fixture.advance(Duration::from_millis(90));
        fixture.clock_and_apply_presentations(|_| {}).await;
        let midpoint = fixture
            .take_calculated_proxy_sets()
            .into_iter()
            .flatten()
            .find(|geometry| geometry.window == thumbnail)
            .expect("thumbnail midpoint geometry");
        let expected_midpoint = RectanglePairAnimation::start(
            shown_before_change.0,
            shown_before_change.1,
            first_target.0,
            first_target.1,
            first_started_at,
        )
        .frame(fixture.now);
        assert_eq!(
            (midpoint.full, midpoint.visible),
            (
                match expected_midpoint.0 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
                match expected_midpoint.1 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
            )
        );
        let shown_before_retarget = fixture.compositor.records[&thumbnail]
            .animation
            .shown_proxy
            .unwrap();
        assert_eq!((midpoint.full, midpoint.visible), shown_before_retarget);
        assert_eq!(fixture.windows.frame(thumbnail), first_park);
        assert!(
            fixture
                .windows
                .take_submissions()
                .iter()
                .all(|(window, _)| *window != Some(thumbnail))
        );
        assert!(
            fixture
                .windows
                .take_placements()
                .iter()
                .all(|(window, _)| *window != thumbnail)
        );
        let midpoint_inputs = render_inputs(&fixture.scene).unwrap();
        let midpoint_thumbnail = midpoint_inputs
            .overlays
            .thumbnail_geometry(thumbnail)
            .unwrap();
        assert_eq!(midpoint_thumbnail.frame, midpoint.visible);
        assert_eq!(midpoint_thumbnail.window_frame, midpoint.full);
        assert!(midpoint_inputs.overlays.border_ids().contains(&thumbnail));

        fixture
            .reload_configuration(
                "return { animation_enabled = true, border_size = 10, layout = 'scrolling', minimum_height = 480 }",
            )
            .await;
        fixture.take_calculated_proxy_sets();
        let target = fixture.compositor.records[&thumbnail]
            .animation
            .animation
            .and_then(|animation| match animation {
                PresentationAnimation::Proxy(animation) => Some(animation.target()),
                PresentationAnimation::Real(_) => None,
            })
            .expect("changed thumbnail target starts paired animation");
        let retarget_park = PixelRect::new(
            -32_000,
            -32_000,
            target.0.width().value(),
            target.0.height().value(),
        );
        assert_eq!(
            fixture
                .windows
                .take_submissions()
                .into_iter()
                .filter(|(window, operation)| {
                    *window == Some(thumbnail) && *operation == "place_window"
                })
                .count(),
            1
        );
        assert_eq!(
            fixture
                .windows
                .take_placements()
                .into_iter()
                .filter(|(window, _)| *window == thumbnail)
                .collect::<Vec<_>>(),
            [(thumbnail, retarget_park)]
        );
        fixture.advance(Duration::from_millis(90));
        fixture.clock_and_apply_presentations(|_| {}).await;
        let retargeted = fixture
            .take_calculated_proxy_sets()
            .into_iter()
            .flatten()
            .find(|geometry| geometry.window == thumbnail)
            .expect("retargeted thumbnail geometry");
        let expected_retargeted = RectanglePairAnimation::start(
            shown_before_retarget.0,
            shown_before_retarget.1,
            target.0,
            target.1,
            fixture.now - Duration::from_millis(90),
        )
        .frame(fixture.now);
        assert_eq!(
            (retargeted.full, retargeted.visible),
            (
                match expected_retargeted.0 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
                match expected_retargeted.1 {
                    RectangleProgress::Running(frame) | RectangleProgress::Complete(frame) => frame,
                },
            )
        );
        assert_eq!(fixture.windows.frame(thumbnail), retarget_park);
        assert!(
            fixture
                .windows
                .take_submissions()
                .iter()
                .all(|(window, _)| *window != Some(thumbnail))
        );
        assert!(
            fixture
                .windows
                .take_placements()
                .iter()
                .all(|(window, _)| *window != thumbnail)
        );

        fixture
            .reload_configuration(
                "return { animation_enabled = false, border_size = 10, layout = 'scrolling', minimum_height = 480 }",
            )
            .await;
        let exact = fixture
            .take_calculated_proxy_sets()
            .into_iter()
            .flatten()
            .find(|geometry| geometry.window == thumbnail)
            .expect("disable relays exact thumbnail target");
        assert_eq!((exact.full, exact.visible), target);
        assert_eq!(fixture.windows.frame(thumbnail), retarget_park);
        assert!(
            fixture
                .windows
                .take_submissions()
                .iter()
                .all(|(window, _)| *window != Some(thumbnail))
        );
        assert!(
            fixture
                .windows
                .take_placements()
                .iter()
                .all(|(window, _)| *window != thumbnail)
        );

        fixture.clock_and_apply_presentations(|_| {}).await;
        assert_eq!(fixture.take_calculated_proxy_sets(), [Vec::new()]);
        fixture.clock_and_apply_presentations(|_| {}).await;
        assert!(fixture.take_calculated_proxy_sets().is_empty());
        assert!(fixture.windows.take_submissions().is_empty());
        assert!(fixture.windows.take_placements().is_empty());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn focus_float_and_scrolling_actions_flow_through_publication_and_native_submission() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, layout = 'scrolling', scrolling = { column_width = '75%' } }",
            "return {}",
        )
        .await;
        let first = fixture.admit().await;
        let second = fixture.admit().await;
        let third = fixture.admit().await;
        fixture
            .notify(WindowNotification::FocusChanged(second))
            .await;
        assert_eq!(fixture.scene.publication().unwrap().selected_window, Some(second));

        fixture.compositor.core_handle.set_focus(first);
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.scene.publication().unwrap().selected_window, Some(first));
        let state = fixture.scene.publication().unwrap();
        for (id, entry) in tiled_windows(&state.monitors[0].layout) {
            let WorkspaceEntry::Tiling {
                rectangle,
                visible_rectangle,
                ..
            } = entry
            else {
                continue;
            };
            let actual = fixture.windows.frame(*id);
            if *id == first || rectangle == visible_rectangle {
                assert_eq!(actual, *rectangle);
            } else {
                assert_eq!(actual.x(), OFFSCREEN_POS);
                assert_eq!(actual.size(), rectangle.size());
            }
        }

        fixture.compositor.core_handle.set_focus(third);
        fixture.receive_publication(|_| {}).await;
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        assert!(fixture.windows.bands().0.contains(&third));
        let external = PixelRect::new(210, 140, 480, 330);
        fixture.windows.external_move(third, external);
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture
            .notify(WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(third, fixture.now),
            ))
            .await;
        assert_eq!(fixture.windows.frame(third), external);
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&third].frame,
            external
        );
        assert_eq!(fixture.scene.publication().unwrap().windows[&third].display_mode, dome_core::DisplayMode::Float);
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        assert_eq!(
            fixture.scene.publication().unwrap().windows[&third].display_mode,
            dome_core::DisplayMode::Tiling
        );
        assert_eq!(fixture.windows.frame(third), tiling_frame(&fixture, third));
        assert!(!fixture.windows.bands().0.contains(&third));
        assert!(fixture.windows.bands().1.contains(&third));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn movement_start_clears_correction_and_keeps_the_next_destination() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        fixture.admit().await;
        let id = fixture.admit().await;
        let mismatch = PixelRect::new(120, 90, 700, 500);
        fixture.windows.external_move(id, mismatch);
        fixture.windows.take_placements();

        fixture.advance(Duration::from_millis(210));
        fixture.consume_elapsed_native_events().await;
        fixture.deliver_native_notifications().await;
        fixture.hook_event(event_hooks::move_size_started, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), mismatch);
        assert!(fixture.windows.take_placements().is_empty());

        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        assert_eq!(fixture.windows.frame(id), mismatch);
        assert!(fixture.windows.take_placements().is_empty());

        fixture.hook_event(event_hooks::move_size_ended, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        let destination = tiling_frame(&fixture, id);
        assert_eq!(fixture.windows.frame(id), destination);
        assert_eq!(fixture.windows.take_placements(), vec![(id, destination)]);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn restarted_suppression_rejects_an_outstanding_expiry_read() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        fixture.admit().await;
        let id = fixture.admit().await;
        let mismatch = PixelRect::new(120, 90, 700, 500);
        let held = fixture.windows.hold_placement_read(id);
        fixture.windows.take_placements();

        fixture.advance(Duration::from_millis(210));
        fixture.consume_elapsed_native_events().await;
        fixture.receive_publication(|_| {}).await;
        fixture
            .native_tasks
            .run_until(async { held.arrived.await.expect("expiry read arrival") })
            .await;

        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        let destination = fixture.windows.frame(id);
        assert_eq!(fixture.windows.take_placements(), vec![(id, destination)]);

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
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), destination);
        assert!(fixture.windows.take_placements().is_empty());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn movement_holds_correction_until_a_fresh_settled_read() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        deliver_expiry_read(&mut fixture).await;
        let target = tiling_frame(&fixture, id);
        let mismatch = PixelRect::new(120, 90, 700, 500);
        fixture.windows.take_placements();
        fixture.windows.external_move(id, mismatch);

        fixture.hook_event(event_hooks::location_changed, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), mismatch);
        assert!(fixture.windows.take_placements().is_empty());

        advance_core(&mut fixture, Duration::from_millis(110)).await;
        assert_eq!(fixture.windows.frame(id), target);
        assert_eq!(fixture.windows.take_placements(), vec![(id, target)]);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn failed_settled_read_does_not_correct_after_movement() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        deliver_expiry_read(&mut fixture).await;
        let mismatch = PixelRect::new(120, 90, 700, 500);
        fixture.windows.take_placements();
        fixture.windows.external_move(id, mismatch);
        fixture.windows.set_readable(id, false);

        fixture.hook_event(event_hooks::location_changed, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        advance_core(&mut fixture, Duration::from_millis(110)).await;

        assert_eq!(fixture.windows.frame(id), mismatch);
        assert!(fixture.windows.take_placements().is_empty());
        fixture.windows.set_readable(id, true);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppression_rejects_settled_read_then_expiry_read_corrects() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        let target = tiling_frame(&fixture, id);
        let mismatch = PixelRect::new(120, 90, 700, 500);
        fixture.windows.take_placements();
        fixture.windows.external_move(id, mismatch);

        fixture.hook_event(event_hooks::location_changed, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        advance_core(&mut fixture, Duration::from_millis(110)).await;
        assert_eq!(fixture.windows.frame(id), mismatch);
        assert!(fixture.windows.take_placements().is_empty());

        advance_core(&mut fixture, Duration::from_millis(100)).await;
        assert_eq!(fixture.windows.frame(id), mismatch);
        assert!(fixture.windows.take_placements().is_empty());
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), target);
        assert_eq!(fixture.windows.take_placements(), vec![(id, target)]);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn parked_window_that_reappears_is_parked_again_after_settling() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        deliver_expiry_read(&mut fixture).await;
        assert_eq!(fixture.windows.frame(id).x(), OFFSCREEN_POS);
        fixture.windows.take_placements();

        fixture.windows.external_move(id, INITIAL);
        fixture.hook_event(event_hooks::location_changed, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), INITIAL);
        assert!(fixture.windows.take_placements().is_empty());

        advance_core(&mut fixture, Duration::from_millis(110)).await;
        assert_eq!(fixture.windows.frame(id).x(), OFFSCREEN_POS);
        assert_eq!(fixture.windows.take_placements().len(), 1);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn drag_started_during_submission_suppression_does_not_block_the_next_layout() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        fixture.admit().await;
        let id = fixture.admit().await;
        let external = PixelRect::new(200, 180, 410, 310);

        fixture.hook_event(event_hooks::move_size_started, id).await;
        fixture.deliver_native_notifications().await;
        fixture.windows.external_move(id, external);
        fixture.hook_event(event_hooks::location_changed, id).await;
        fixture.deliver_native_notifications().await;
        fixture.apply_presentations(|_| {});
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&id].frame,
            external
        );

        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        assert_eq!(fixture.windows.frame(id), tiling_frame(&fixture, id));
        assert_ne!(fixture.windows.frame(id), external);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppressed_movement_updates_native_presentation_without_changing_core_geometry() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        let logical_frame = tiling_frame(&fixture, id);
        let external = PixelRect::new(50, 50, 300, 240);
        fixture.windows.external_move(id, external);

        fixture
            .notify(WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(id, fixture.now),
            ))
            .await;

        assert_eq!(tiling_frame(&fixture, id), logical_frame);
        assert_eq!(
            fixture.scene.native_appearance(&id).unwrap().actual_frame,
            external
        );
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&id].frame,
            external
        );
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn suppressed_thumbnail_observation_updates_reported_frame_before_rejection() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        let target = tiling_frame(&fixture, id);
        let source = PixelRect::new(0, 0, 200, 160);
        let observed = PixelRect::new(-32_000, -32_000, 200, 160);
        {
            let record = fixture.compositor.records.get_mut(&id).unwrap();
            record.presentation = NativeRepresentation::Thumbnail {
                rectangle: target,
                source,
                source_size: source.size(),
            };
            record.reported_frame = INITIAL;
            record.pending_placement = None;
            record.suppress_geometry_reports(fixture.now);
        }
        fixture.windows.take_submissions();
        fixture.windows.external_move(id, observed);

        fixture
            .notify(WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(id, fixture.now),
            ))
            .await;

        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&id].frame,
            target,
            "thumbnail geometry must replace the parked source geometry before suppression"
        );
        assert_eq!(fixture.compositor.records[&id].pending_placement, None);
        assert!(fixture.windows.take_submissions().is_empty());
        assert!(!fixture.scene.publication().unwrap().windows[&id].minimized);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn compositor_correction_budgets_allow_six_attempts() {
    controlled(async {
        const MAX_PLACEMENT_ATTEMPTS: u8 = 6;
        const MAX_HIDE_ATTEMPTS: u8 = 6;
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        let mismatch = PixelRect::new(50, 50, 300, 240);
        fixture.advance(Duration::from_millis(210));
        {
            let record = fixture.compositor.records.get_mut(&id).unwrap();
            record.placement_attempts = 0;
            record.pending_placement = None;
        }
        fixture.windows.take_placements();
        fixture.windows.take_submissions();

        for expected_attempts in 1..=MAX_PLACEMENT_ATTEMPTS {
            fixture.windows.external_move(id, mismatch);
            fixture
                .notify(WindowNotification::ImmediateMovementObserved(
                    fixture.windows.movement_observation(id, fixture.now),
                ))
                .await;
            assert_eq!(
                fixture.compositor.records[&id].placement_attempts,
                expected_attempts
            );
            assert!(fixture.windows.take_placements().contains(&(id, AREA)));
            fixture.advance(Duration::from_millis(210));
        }

        fixture.windows.external_move(id, mismatch);
        fixture
            .notify(WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(id, fixture.now),
            ))
            .await;
        assert_eq!(
            fixture.compositor.records[&id].placement_attempts,
            MAX_PLACEMENT_ATTEMPTS
        );
        assert!(fixture.windows.take_placements().is_empty());
        fixture.shutdown().await;

        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(210));
        {
            let record = fixture.compositor.records.get_mut(&id).unwrap();
            record.placement_target = Some(PlacementTarget::Hidden { rectangle: AREA });
            record.accepted_placement = Some(PlacementObservation::Hidden { rectangle: AREA });
            record.pending_placement = None;
            record.hide_attempts = 0;
            record.hide_by_minimizing = true;
        }
        fixture.windows.take_submissions();

        for expected_attempts in 1..=MAX_HIDE_ATTEMPTS {
            fixture.windows.external_restore(id);
            fixture.windows.external_move(id, INITIAL);
            fixture.windows.take_submissions();
            let notification = WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(id, fixture.now),
            );
            let compositor = &mut fixture.compositor;
            let now = fixture.now;
            fixture
                .native_tasks
                .run_until(async {
                    compositor.notification(notification, now);
                    compositor.clock(now);
                })
                .await;
            assert_eq!(
                fixture.compositor.records[&id].hide_attempts,
                expected_attempts
            );
            assert_eq!(
                fixture.windows.take_submissions(),
                vec![(Some(id), "minimize")]
            );
            fixture.advance(Duration::from_millis(210));
        }

        fixture.windows.external_restore(id);
        fixture.windows.external_move(id, INITIAL);
        fixture.windows.take_submissions();
        let notification = WindowNotification::ImmediateMovementObserved(
            fixture.windows.movement_observation(id, fixture.now),
        );
        let compositor = &mut fixture.compositor;
        let now = fixture.now;
        fixture
            .native_tasks
            .run_until(async {
                compositor.notification(notification, now);
                compositor.clock(now);
            })
            .await;
        assert_eq!(
            fixture.compositor.records[&id].hide_attempts,
            MAX_HIDE_ATTEMPTS
        );
        assert!(fixture.windows.take_submissions().is_empty());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn native_float_movement_updates_retained_renderer_geometry() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.hook_event(event_hooks::move_size_started, id).await;
        fixture.deliver_native_notifications().await;

        for frame in [
            PixelRect::new(200, 170, 400, 300),
            PixelRect::new(250, 200, 420, 310),
        ] {
            fixture.windows.external_move(id, frame);
            let observed_at = fixture.now - Duration::from_secs(60);
            fixture
                .native_input(|server, now| {
                    event_hooks::location_changed_at(server, id, observed_at, now);
                })
                .await;
            fixture.deliver_native_notifications().await;
            fixture.receive_publication(|_| {}).await;
            assert_eq!(
                render_inputs(&fixture.scene).unwrap().reported_frames[&id].frame,
                frame
            );
            assert_eq!(fixture.windows.frame(id), frame);
        }

        let final_frame = fixture.windows.frame(id);
        fixture.hook_event(event_hooks::move_size_ended, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&id].frame,
            final_frame
        );
        assert_eq!(fixture.windows.frame(id), final_frame);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn hidden_borderless_fullscreen_restores_on_another_monitor() {
    controlled(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut fixture = CoreCompositor::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", secondary),
        ])
        .await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;
        let id = fixture.windows.spawn(AREA);
        let (window, rect, monitor) = fixture.windows.read_window_facts(id).unwrap();
        fixture.admit_observation(window, rect, monitor).await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert!(fixture.windows.minimized(id));

        fixture.windows.external_restore(id);
        fixture.windows.external_move(id, secondary);
        fixture.windows.set_monitor(id, MonitorHandle::new(2));
        fixture.hook_event(event_hooks::location_changed, id).await;
        fixture.deliver_native_notifications().await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "home".to_owned(),
                    monitor: None,
                },
            })
            .await;

        assert_eq!(
            fixture.scene.publication().unwrap().windows[&id].display_mode,
            dome_core::DisplayMode::Fullscreen
        );
        assert!(!fixture.windows.minimized(id));
        assert_eq!(fixture.windows.frame(id), secondary);
        assert_eq!(
            render_inputs(&fixture.scene).unwrap().reported_frames[&id].frame,
            secondary
        );
        fixture.shutdown().await;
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
            let mut fixture = CoreCompositor::new(vec![
                display(1, "primary", AREA),
                display(2, "secondary", secondary),
            ])
            .await;
            let id = fixture.admit().await;
            fixture.windows.external_move(id, frame);
            fixture.windows.set_monitor(id, monitor);
            let event = if restored {
                event_hooks::window_restored
            } else {
                event_hooks::location_changed
            };
            fixture.hook_event(event, id).await;
            fixture.deliver_native_notifications().await;
            fixture.receive_publication(|_| {}).await;

            assert_eq!(
                fixture.scene.publication().unwrap().windows[&id].display_mode,
                dome_core::DisplayMode::Fullscreen
            );
            assert_eq!(fixture.windows.frame(id), frame);
            assert_eq!(
                render_inputs(&fixture.scene).unwrap().reported_frames[&id].frame,
                frame
            );
            fixture.shutdown().await;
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
            let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
            fixture.admit().await;
            let id = fixture.admit().await;
            advance_core(&mut fixture, Duration::from_millis(210)).await;
            if dragging {
                fixture.hook_event(event_hooks::move_size_started, id).await;
                fixture.deliver_native_notifications().await;
            }
            let external = PixelRect::new(230, 210, 380, 320);
            fixture.windows.external_move(id, external);
            fixture.hook_event(event_hooks::location_changed, id).await;
            fixture.deliver_native_notifications().await;
            fixture.receive_publication(|_| {}).await;
            fixture
                .action(Action::Toggle {
                    target: ToggleTarget::Direction,
                })
                .await;
            assert_eq!(fixture.windows.frame(id), external, "dragging={dragging}");

            fixture.windows.set_readable(id, false);
            fixture.advance(duration);
            fixture.consume_elapsed_native_events().await;
            fixture.deliver_native_notifications().await;
            fixture.receive_publication(|_| {}).await;

            assert_eq!(
                fixture.windows.frame(id),
                tiling_frame(&fixture, id),
                "dragging={dragging}"
            );
            assert_ne!(fixture.windows.frame(id), external, "dragging={dragging}");
            fixture.shutdown().await;
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn tiling_drag_defers_selected_window_placement_until_drag_ends_even_when_read_fails() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        fixture.admit().await;
        let id = fixture.admit().await;
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.hook_event(event_hooks::move_size_started, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        let external = PixelRect::new(230, 210, 380, 320);
        fixture.windows.external_move(id, external);
        fixture.hook_event(event_hooks::location_changed, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Direction,
            })
            .await;
        assert_eq!(fixture.windows.frame(id), external);
        fixture.windows.set_readable(id, false);
        fixture.hook_event(event_hooks::move_size_ended, id).await;
        fixture.deliver_native_notifications().await;
        fixture.receive_publication(|_| {}).await;
        assert_eq!(fixture.windows.frame(id), tiling_frame(&fixture, id));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_restores_managed_windows_and_skips_logically_minimized_windows() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let restored = fixture.admit().await;
        fixture
            .action(Action::Toggle {
                target: ToggleTarget::Float,
            })
            .await;
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        fixture.windows.external_move(restored, INITIAL);
        fixture
            .notify(WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(restored, fixture.now),
            ))
            .await;
        assert_eq!(fixture.windows.frame(restored), INITIAL);

        let minimized = fixture.admit().await;
        minimize_through_core(&mut fixture, minimized).await;
        let minimized_frame = fixture.windows.frame(minimized);
        fixture.windows.take_submissions();

        fixture.compositor.shutdown();

        let restored_frame = fixture.windows.frame(restored);
        assert_eq!(restored_frame, PixelRect::new(650, 380, 300, 240));
        assert_eq!(fixture.windows.frame(minimized), minimized_frame);
        let submissions = fixture.windows.take_submissions();
        assert!(submissions.contains(&(Some(restored), "place")));
        assert!(!submissions.iter().any(|(id, _)| *id == Some(minimized)));
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_excludes_rejected_and_removed_windows_and_is_idempotent() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0, ignore = {{ app = 'Rejected' }} }",
            "return {}",
        )
        .await;
        let managed = fixture.admit().await;
        let rejected = fixture.windows.spawn(INITIAL);
        fixture.windows.set_app_name(rejected, Some("Rejected"));
        fixture.admit_window(rejected).await;
        assert!(
            !fixture
                .scene
                .publication()
                .unwrap()
                .windows
                .contains_key(&rejected)
        );
        let removed = fixture.admit().await;
        fixture
            .notify(WindowNotification::WindowRemoved(removed))
            .await;
        fixture.windows.take_submissions();

        fixture.compositor.shutdown();
        let submissions = fixture.windows.take_submissions();
        assert!(submissions.contains(&(Some(managed), "place")));
        assert!(!submissions.iter().any(|(id, _)| *id == Some(rejected)));
        assert!(!submissions.iter().any(|(id, _)| *id == Some(removed)));

        fixture.compositor.shutdown();
        assert!(fixture.windows.take_submissions().is_empty());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn shutdown_restores_parked_and_oversized_windows_to_reachable_positions() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let parked = fixture.admit().await;
        fixture
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "away".to_owned(),
                    monitor: None,
                },
            })
            .await;
        assert_eq!(fixture.windows.frame(parked).x(), OFFSCREEN_POS);

        let oversized_frame = PixelRect::new(50, 50, 3000, 2000);
        let oversized = fixture.windows.spawn(oversized_frame);
        let (observation, rect, monitor) = fixture.windows.read_window_facts(oversized).unwrap();
        fixture.admit_observation(observation, rect, monitor).await;
        fixture.windows.take_submissions();

        fixture.compositor.shutdown();

        let parked_frame = fixture.windows.frame(parked);
        assert!(parked_frame.x().value() >= AREA.x().value());
        assert!(parked_frame.y().value() >= AREA.y().value());
        let restored_oversized = fixture.windows.frame(oversized);
        assert_eq!(restored_oversized.size(), oversized_frame.size());
        assert_eq!(restored_oversized.x(), AREA.x());
        assert_eq!(restored_oversized.y(), AREA.y());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn retirement_rejects_stale_title_movement_and_placement_for_the_retired_window() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let retired = fixture.admit().await;
        let survivor = fixture.admit().await;
        fixture.windows.take_placements();
        fixture.windows.take_submissions();
        fixture
            .notify(WindowNotification::WindowRemoved(retired))
            .await;
        assert_eq!(fixture.windows.frame(survivor), AREA);
        assert!(
            fixture
                .windows
                .take_placements()
                .contains(&(survivor, AREA))
        );
        let survivor_frame = fixture.windows.frame(survivor);
        let survivor_appearance = fixture.scene.native_appearance(&survivor).cloned();
        fixture.windows.take_submissions();
        fixture
            .notify(WindowNotification::TitleChanged {
                window_id: retired,
                title: Some("late".to_owned()),
            })
            .await;
        fixture
            .notify(WindowNotification::ImmediateMovementObserved(
                fixture.windows.movement_observation(retired, fixture.now),
            ))
            .await;
        fixture
            .notify(WindowNotification::PlacementChanged {
                window_id: retired,
                read_started_at: fixture.now,
                placement: Some(
                    crate::platform::windows::window_server::PlacementObservation::Visible {
                        rect: INITIAL,
                        monitor: MonitorHandle::new(1),
                        corner_radius: FractionalLength::ZERO,
                    },
                ),
                constraints: None,
            })
            .await;
        assert_retired(&fixture.scene, retired);
        assert!(
            fixture
                .scene
                .publication()
                .unwrap()
                .windows
                .contains_key(&survivor)
        );
        assert_eq!(fixture.windows.frame(survivor), survivor_frame);
        assert_eq!(
            fixture.scene.native_appearance(&survivor),
            survivor_appearance.as_ref()
        );
        assert!(fixture.windows.take_placements().is_empty());
        assert!(fixture.windows.take_submissions().is_empty());
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn retirement_cleans_registry_core_presentation_and_taskbar() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        fixture.windows.take_submissions();
        fixture.notify(WindowNotification::WindowRemoved(id)).await;
        assert_retired(&fixture.scene, id);
        assert!(!fixture.compositor.window_server.contains_window(id));
        assert!(
            fixture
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
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        fixture.windows.external_destroy(id);
        fixture.notify(WindowNotification::WindowRemoved(id)).await;
        assert_retired(&fixture.scene, id);

        fixture.windows.spawn_native(id, INITIAL);
        fixture.windows.set_title(id, Some("replacement"));
        fixture.admit_window(id).await;
        assert_eq!(
            fixture.scene.publication().unwrap().windows[&id]
                .metadata
                .title(),
            Some("replacement")
        );
        assert!(
            render_inputs(&fixture.scene)
                .unwrap()
                .overlays
                .retained_borders()
                .contains(&id)
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn logical_restore_uses_direct_final_placement_when_animation_is_enabled() {
    controlled(async {
        let mut fixture = CoreCompositor::with_animation(
            vec![display(1, "primary", AREA)],
            "return { border_size = 0 }",
            "return {}",
            true,
        )
        .await;
        let id = fixture.admit().await;
        fixture.advance(Duration::from_millis(180));
        fixture.receive_publication(|_| {}).await;
        minimize_through_core(&mut fixture, id).await;

        fixture.action(Action::UnminimizeWindow { id }).await;
        fixture.windows.external_move(id, INITIAL);
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        let read_started_at = fixture.now;
        fixture
            .notify(WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at,
                placement: Some(
                    crate::platform::windows::window_server::PlacementObservation::Visible {
                        rect: INITIAL,
                        monitor: MonitorHandle::new(1),
                        corner_radius: FractionalLength::ZERO,
                    },
                ),
                constraints: None,
            })
            .await;

        assert!(!fixture.scene.publication().unwrap().windows[&id].minimized);
        assert_eq!(fixture.windows.frame(id), AREA);
        fixture.shutdown().await;
    })
    .await;
}

fn assert_same_publication(actual: &PublishedState<Physical>, expected: &PublishedState<Physical>) {
    assert_eq!(
        format!("{:?}", actual.appearance),
        format!("{:?}", expected.appearance)
    );
    assert_eq!(actual.animation_enabled, expected.animation_enabled);
    assert_eq!(actual.monitors, expected.monitors);
    assert_eq!(actual.workspaces, expected.workspaces);
    assert_eq!(actual.selected_window, expected.selected_window);
    assert_eq!(actual.focused_monitor, expected.focused_monitor);
    assert_eq!(actual.focused_workspace, expected.focused_workspace);
    assert_eq!(actual.windows.len(), expected.windows.len());
    for (id, expected_window) in &expected.windows {
        let actual_window = &actual.windows[id];
        assert_eq!(
            actual_window.metadata.to_string(),
            expected_window.metadata.to_string()
        );
        assert_eq!(actual_window.workspace, expected_window.workspace);
        assert_eq!(actual_window.display_mode, expected_window.display_mode);
        assert_eq!(actual_window.minimized, expected_window.minimized);
        assert_eq!(actual_window.urgent, expected_window.urgent);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn queued_publications_relay_in_order_and_idle_clock_is_silent() {
    controlled(async {
        let mut fixture = CoreCompositor::with_configuration(
            vec![display(1, "primary", AREA)],
            "return { workspaces = { '0', 'other' }, border_size = 0 }",
            "return {}",
        )
        .await;
        let id = fixture.admit().await;
        fixture.windows.take_submissions();

        fixture.compositor.core_handle.handle_action(Action::Close);
        let command_publication = fixture.core.step(fixture.now);
        fixture.compositor.core_handle.handle_action(Action::Focus {
            target: FocusTarget::Workspace {
                name: "other".into(),
                monitor: None,
            },
        });
        let final_publication = fixture.core.step(fixture.now);

        let mut relayed_publications = Vec::new();
        fixture
            .clock_and_apply_presentations(|scene| {
                relayed_publications.push(scene.publication().unwrap().clone());
            })
            .await;

        assert_eq!(relayed_publications.len(), 2);
        assert_same_publication(&relayed_publications[0], &command_publication.state);
        assert_same_publication(&relayed_publications[1], &final_publication.state);
        assert_same_publication(
            fixture.scene.publication().unwrap(),
            &final_publication.state,
        );
        assert_eq!(
            fixture
                .windows
                .take_submissions()
                .into_iter()
                .filter(|submission| *submission == (Some(id), "close"))
                .count(),
            1
        );

        let mut scene_updates = 0;
        fixture.compositor.clock(fixture.now);
        fixture.apply_presentations(|_| scene_updates += 1);
        assert_eq!(scene_updates, 0);
        fixture.shutdown().await;
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn close_and_unminimize_wait_for_native_observations_before_core_transition() {
    controlled(async {
        let mut fixture = CoreCompositor::new(vec![display(1, "primary", AREA)]).await;
        let id = fixture.admit().await;
        fixture.action(Action::Close).await;
        assert!(!fixture.windows.exists(id));
        assert!(
            fixture
                .scene
                .publication()
                .unwrap()
                .windows
                .contains_key(&id)
        );
        fixture.notify(WindowNotification::WindowRemoved(id)).await;
        assert_retired(&fixture.scene, id);

        let restored = fixture.admit().await;
        minimize_through_core(&mut fixture, restored).await;
        fixture
            .action(Action::UnminimizeWindow { id: restored })
            .await;
        assert!(!fixture.windows.minimized(restored));
        assert!(fixture.scene.publication().unwrap().windows[&restored].minimized);
        fixture.windows.external_move(restored, AREA);
        advance_core(&mut fixture, Duration::from_millis(210)).await;
        let read_started_at = fixture.now;
        fixture
            .notify(WindowNotification::PlacementChanged {
                window_id: restored,
                read_started_at,
                placement: Some(
                    crate::platform::windows::window_server::PlacementObservation::Visible {
                        rect: AREA,
                        monitor: MonitorHandle::new(1),
                        corner_radius: FractionalLength::ZERO,
                    },
                ),
                constraints: None,
            })
            .await;
        assert!(!fixture.scene.publication().unwrap().windows[&restored].minimized);
    })
    .await;
}
