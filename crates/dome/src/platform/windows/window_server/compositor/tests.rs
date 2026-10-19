use super::*;
use crate::action::{Action, FocusTarget};
use crate::platform::keymap::{KeymapPublisher, KeymapView};
use crate::platform::overlay_scene::OverlayScene;
use crate::platform::windows::dispatcher::Dispatcher;
use crate::platform::windows::dome::platform_operations;
use crate::platform::windows::overlays::{SinkOrder, scene::render_inputs};
use crate::platform::windows::win32::{DesktopShellCommand, MonitorInfo};
use crate::platform::windows::window_server::native_registry::NativeWindowRegistry;
use crate::platform::windows::window_server::tests::model::SimulatedWindowServer;
use crate::platform::windows::window_server::{MovementObservation, ShowCmd, WindowServer};
use std::cell::RefCell;
use std::sync::Arc;

mod fullscreen;

const AREA: PixelRect<Physical> = PixelRect::new(0, 0, 1600, 1000);
const SECONDARY: PixelRect<Physical> = PixelRect::new(1600, 0, 1200, 900);
const INITIAL: PixelRect<Physical> = PixelRect::new(90, 70, 300, 240);

struct OwnerFixture {
    compositor: Compositor,
    windows: Rc<SimulatedWindowServer>,
    scene: OverlayScene<Physical>,
    scene_updates: futures::stream::BoxStream<'static, DomeUpdate<Physical>>,
    presentations: UnboundedReceiver<DesktopShellCommand>,
    sink_focus_requests: Vec<dome_core::core_handle::FocusTrace>,
    core: tokio::task::JoinHandle<()>,
    _stop: tokio::sync::watch::Sender<bool>,
    _directory: tempfile::TempDir,
}

impl OwnerFixture {
    async fn new(monitors: Vec<MonitorInfo>) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("config.lua");
        let layout_path = directory.path().join("layout.lua");
        std::fs::write(&config_path, "return { border_size = 0 }").unwrap();
        std::fs::write(&layout_path, "return {}").unwrap();
        let dispatcher = Arc::new(Dispatcher::new());
        let (notifications, observations) = tokio::sync::mpsc::unbounded_channel();
        let (presentation_sender, presentations) = tokio::sync::mpsc::unbounded_channel();
        let (stop_sender, stop_receiver) = tokio::sync::watch::channel(false);
        let windows = Rc::new(SimulatedWindowServer::new());
        *windows.configured_monitors.borrow_mut() = monitors.clone();
        let window_server = Rc::new_cyclic(|owner| NativeWindowServer {
            dispatcher: dispatcher.clone(),
            events: RefCell::new(super::super::timers::NativeEventState::new()),
            registry: Rc::new(RefCell::new(NativeWindowRegistry::new())),
            source: windows.clone(),
            notifications: notifications.clone(),
            owner: owner.clone(),
        });
        let (commands, _command_receiver) = EventSender::channel();
        let mut effects = platform_operations(dispatcher, commands, Rc::new(NoReloadLogger));
        effects.sync_login_item = Box::new(|_| {});
        let runtime_read = effects.read_file;
        let initial_paths = RefCell::new(std::collections::HashSet::from([
            config_path.to_str().unwrap().to_owned(),
            layout_path.to_str().unwrap().to_owned(),
        ]));
        effects.read_file = Box::new(move |path| {
            if initial_paths.borrow_mut().remove(&path) {
                let source = std::fs::read_to_string(path);
                Box::pin(async move { Ok(source?) })
            } else {
                runtime_read(path)
            }
        });
        let (keymaps, _keymap_receiver) = std::sync::mpsc::channel();
        let (mut core, core_handle) = dome_core::Dome::<Physical>::new(
            config_path.to_str().unwrap().to_owned(),
            layout_path.to_str().unwrap().to_owned(),
            monitors.iter().map(Into::into).collect(),
            MonitorHandle::new(1),
            effects,
            Box::new(KeymapPublisher::new(KeymapView::new(), keymaps)),
        )
        .await
        .unwrap();
        let updates = core.subscribe().boxed();
        let scene_updates = core.subscribe().boxed();
        let (_display_sender, display_events) = EventSender::channel();
        let (shutdown, _shutdown_receiver) = EventSender::channel();
        let compositor = Compositor::new(
            (window_server, observations),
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
            compositor,
            windows,
            scene: OverlayScene::new(),
            scene_updates,
            presentations,
            sink_focus_requests: Vec::new(),
            core: tokio::task::spawn_local(core.run()),
            _stop: stop_sender,
            _directory: directory,
        };
        fixture.receive_publication(|_| {}).await;
        fixture
    }

    async fn receive_publication(&mut self, mut check: impl FnMut(&OverlayScene<Physical>)) {
        let update = self
            .compositor
            .updates
            .next()
            .await
            .expect("Core publication");
        let scene_update = self.scene_updates.next().await.expect("scene publication");
        self.scene.replace_logical_state(scene_update.state);
        check(&self.scene);
        self.compositor.receive_update(update);
        self.compositor.submit_eligible_geometry(Instant::now());
        while let Ok(command) = self.presentations.try_recv() {
            self.present(command);
            check(&self.scene);
        }
        assert!(!self.core.is_finished(), "Core stopped");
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
        self.compositor
            .window_server
            .registry()
            .borrow_mut()
            .register(id);
        let (window, rect, monitor) = self.windows.read_window(id).await.unwrap();
        self.compositor.notification(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor,
                dragged_at: None,
                read_started_at: Instant::now(),
            },
            Instant::now(),
        );
        loop {
            self.receive_publication(|_| {}).await;
            let inputs = render_inputs(&self.scene).unwrap();
            if self.scene.logical().unwrap().windows.contains_key(&id)
                && inputs.reported_frames.contains_key(&id)
                && inputs.overlays.retained_borders.contains(&id)
                && inputs.overlays.borders.iter().any(|border| border.id == id)
                && self.windows.frame(id) != INITIAL
            {
                return id;
            }
        }
    }

    fn reconcile(&mut self, notification: WindowNotification) -> Vec<WindowChange> {
        self.reconcile_at(notification, Instant::now())
    }

    fn reconcile_at(
        &mut self,
        notification: WindowNotification,
        now: Instant,
    ) -> Vec<WindowChange> {
        let work_area = observed_work_area_for_notification(
            &notification,
            self.compositor
                .logical
                .as_ref()
                .map(|state| state.monitors.as_slice()),
        );
        self.compositor.reconcile(notification, work_area, now)
    }
}

impl Drop for OwnerFixture {
    fn drop(&mut self) {
        self.core.abort();
    }
}

struct NoReloadLogger;
impl crate::logging::Logger for NoReloadLogger {
    fn set_level(&self, _: crate::config::LogLevel) {}
}

fn display(index: isize, name: &str, area: PixelRect<Physical>) -> MonitorInfo {
    MonitorInfo {
        handle: MonitorHandle::new(index),
        name: name.to_owned(),
        gdi_device: format!(r"\\.\DISPLAY{index}"),
        bounds: area.to_dimension(),
        work_area: area,
        scale: Some(1.0),
        is_primary: index == 1,
    }
}

async fn bounded(future: impl std::future::Future<Output = ()>) {
    tokio::time::timeout(
        Duration::from_secs(10),
        tokio::task::LocalSet::new().run_until(future),
    )
    .await
    .expect("compositor owner test timed out");
}

fn assert_retired(scene: &OverlayScene<Physical>, retired: WindowHandle) {
    let inputs = render_inputs(scene).unwrap();
    assert!(!scene.logical().unwrap().windows.contains_key(&retired));
    assert!(scene.native_appearance(&retired).is_none());
    assert!(!inputs.reported_frames.contains_key(&retired));
    assert!(!inputs.overlays.retained_borders.contains(&retired));
    assert!(
        !inputs
            .overlays
            .borders
            .iter()
            .any(|border| border.id == retired)
    );
    assert!(!inputs.taskbar.contains_key(&retired));
    assert!(!matches!(inputs.sink_order, SinkOrder::Below(id) if id == retired));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn retired_window_reconciliation_rejects_each_stale_notification() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let retired = owner.admit().await;
        let survivor = owner.admit().await;
        let split = owner.windows.frame(survivor);
        assert_ne!(split, AREA);
        assert!(
            render_inputs(&owner.scene)
                .unwrap()
                .reported_frames
                .contains_key(&retired)
        );
        let observed_at = Instant::now();
        owner.windows.close(retired).unwrap();
        owner
            .compositor
            .notification(WindowNotification::WindowRemoved(retired), Instant::now());
        loop {
            owner.receive_publication(|_| {}).await;
            if !owner
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&retired)
                && owner.windows.frame(survivor) == AREA
            {
                break;
            }
        }
        assert_retired(&owner.scene, retired);
        assert!(!owner.compositor.window_server.contains_window(retired));
        assert!(!owner.windows.exists(retired));
        owner.windows.take_placements();
        owner.windows.take_submissions();
        let survivor_appearance = owner.scene.native_appearance(&survivor).unwrap().clone();
        let check_scene = |scene: &OverlayScene<Physical>| {
            assert_retired(scene, retired);
            assert_eq!(scene.native_iter().count(), 1);
            assert_eq!(
                scene.native_appearance(&survivor),
                Some(&survivor_appearance)
            );
            let inputs = render_inputs(scene).unwrap();
            assert_eq!(
                inputs.reported_frames[&survivor].frame,
                survivor_appearance.actual_frame
            );
            assert!(
                inputs
                    .overlays
                    .borders
                    .iter()
                    .any(|border| border.id == survivor)
            );
            assert_eq!(inputs.taskbar.get(&survivor), Some(&true));
        };
        check_scene(&owner.scene);

        let stale_frame = PixelRect::new(10, 10, 50, 50);
        for notification in [
            WindowNotification::TitleChanged {
                window_id: retired,
                title: Some("late title".to_owned()),
            },
            WindowNotification::ImmediateMovementObserved(MovementObservation {
                id: retired,
                read_started_at: observed_at,
                rect: Some(stale_frame),
                monitor: Some(MonitorHandle::new(1)),
                minimized: Some(false),
            }),
            WindowNotification::PlacementChanged {
                window_id: retired,
                read_started_at: observed_at,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: stale_frame,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
        ] {
            let changes = owner.reconcile(notification);
            assert!(
                changes.is_empty(),
                "retired input produced a Core-facing decision"
            );
            owner.compositor.submit_eligible_geometry(Instant::now());
            while let Ok(command) = owner.presentations.try_recv() {
                if let DesktopShellCommand::NativePresentation(
                    NativeAppearanceUpdate::Registered { window, .. }
                    | NativeAppearanceUpdate::Changed { window, .. },
                ) = &command
                {
                    assert_ne!(*window, retired, "stale native appearance was emitted");
                }
                owner.present(command);
                check_scene(&owner.scene);
            }
            for (window, rectangle) in owner.windows.take_placements() {
                assert_eq!(window, survivor);
                assert_eq!(rectangle, AREA);
            }
            for (window, operation) in owner.windows.take_submissions() {
                assert_ne!(
                    window,
                    Some(retired),
                    "retired native submission {operation}"
                );
                assert_eq!(window, Some(survivor));
                assert_eq!(operation, "place");
            }
            check_scene(&owner.scene);
            assert_eq!(owner.windows.frame(survivor), AREA);
            assert!(!owner.windows.exists(retired));
        }
    })
    .await;
}

fn assert_minimized(scene: &OverlayScene<Physical>, id: WindowHandle) {
    assert!(scene.logical().unwrap().windows[&id].minimized);
    assert!(scene.native_appearance(&id).is_some());
    let inputs = render_inputs(scene).unwrap();
    assert!(!inputs.reported_frames.contains_key(&id));
    assert!(inputs.overlays.borders.is_empty());
    assert!(inputs.overlays.retained_borders.contains(&id));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unknown_minimization_reconciliation_does_not_restore_a_minimized_window() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();
        let changes = owner.reconcile(WindowNotification::ImmediateMovementObserved(
            owner.windows.observe_movement(id),
        ));
        assert!(matches!(changes.as_slice(), [WindowChange::Minimized(window)] if *window == id));
        let changes = owner.compositor.prepare_changes_for_core(changes);
        owner.compositor.send_changes_to_core(changes);
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().windows[&id].minimized {
                break;
            }
        }
        assert_minimized(&owner.scene, id);
        assert!(
            owner
                .compositor
                .window_server
                .registry()
                .borrow()
                .eligible(id)
        );
        assert!(owner.compositor.records.contains_key(&id));
        let minimized_appearance = owner.scene.native_appearance(&id).unwrap().clone();
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner.windows.set_readable(id, false);
        let unknown = owner.windows.observe_movement(id);
        assert!(unknown.rect.is_none() && unknown.monitor.is_none() && unknown.minimized.is_none());
        let changes = owner.reconcile(WindowNotification::ImmediateMovementObserved(unknown));
        assert!(
            changes.is_empty(),
            "unknown minimization produced a Core-facing decision"
        );
        owner.compositor.submit_eligible_geometry(Instant::now());
        while let Ok(command) = owner.presentations.try_recv() {
            if let DesktopShellCommand::NativePresentation(
                NativeAppearanceUpdate::Registered { window, appearance }
                | NativeAppearanceUpdate::Changed { window, appearance },
            ) = &command
            {
                assert_eq!(*window, id);
                assert_eq!(*appearance, minimized_appearance);
            }
            owner.present(command);
            assert_minimized(&owner.scene, id);
            assert_eq!(
                owner.scene.native_appearance(&id),
                Some(&minimized_appearance)
            );
        }
        assert!(owner.windows.take_placements().is_empty());
        assert!(owner.windows.take_submissions().is_empty());
        assert!(owner.windows.minimized(id));
        assert_minimized(&owner.scene, id);

        owner.windows.set_readable(id, true);
        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);
        let restored = owner.windows.observe_movement(id);
        assert_eq!(restored.minimized, Some(false));
        assert_eq!(restored.rect, Some(INITIAL));
        let changes = owner.reconcile(WindowNotification::ImmediateMovementObserved(restored));
        assert!(matches!(changes.as_slice(), [WindowChange::Movement {
            window_id, unminimized: true, borderless: None, constraints: None,
        }] if *window_id == id));
        let changes = owner.compositor.prepare_changes_for_core(changes);
        owner.compositor.send_changes_to_core(changes);
        loop {
            owner.receive_publication(|_| {}).await;
            let inputs = render_inputs(&owner.scene).unwrap();
            if !owner.scene.logical().unwrap().windows[&id].minimized
                && inputs.reported_frames.contains_key(&id)
                && inputs.overlays.borders.iter().any(|border| border.id == id)
            {
                assert_eq!(inputs.reported_frames[&id].frame, INITIAL);
                break;
            }
        }
        assert!(!owner.windows.minimized(id));
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unavailable_monitor_result_preserves_workspace_creation_and_skips_constraint_refresh() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", SECONDARY),
        ])
        .await;
        let id = owner.admit().await;
        assert_eq!(owner.windows.frame(id), AREA);
        let baseline = owner.scene.logical().unwrap().clone();
        assert_eq!(baseline.monitors.len(), 2);
        assert_eq!(baseline.workspaces.len(), 2);
        assert!(
            !baseline
                .workspaces
                .iter()
                .any(|workspace| workspace.name == "after-unavailable")
        );
        let appearance = owner.scene.native_appearance(&id).unwrap().clone();
        owner.windows.take_placements();
        owner.windows.take_submissions();
        let constraint_requests = owner.windows.constraint_requests.borrow().clone();

        owner.windows.configured_monitors.borrow_mut().clear();
        owner.compositor.start_monitor_read();
        let unavailable = owner
            .compositor
            .monitor_results
            .recv()
            .await
            .expect("monitor read completion");
        assert!(
            unavailable.is_none(),
            "source must report unavailable topology"
        );
        owner.compositor.finish_monitor_read(unavailable);
        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "after-unavailable".to_owned(),
                    monitor: Some("secondary".to_owned()),
                },
            })
            .await
            .expect("workspace creation on the retained secondary monitor");
        loop {
            owner
                .receive_publication(|scene| {
                    let state = scene.logical().unwrap();
                    let created = state
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.name == "after-unavailable");
                    let mut expected_monitors = baseline.monitors.clone();
                    if let Some(workspace) = created {
                        assert_eq!(workspace.monitor, MonitorHandle::new(2));
                        assert_eq!(workspace.attachment, dome_core::Attachment::Attached);
                        assert!(workspace.members.is_empty());
                        expected_monitors
                            .iter_mut()
                            .find(|monitor| monitor.handle == MonitorHandle::new(2))
                            .unwrap()
                            .active_workspace = workspace.id;
                        assert_eq!(state.focused_monitor, MonitorHandle::new(2));
                        assert_eq!(state.focused_workspace, workspace.id);
                    }
                    assert_eq!(state.monitors, expected_monitors);
                    if created.is_none() {
                        assert!(state.workspaces == baseline.workspaces);
                    }
                    let original = baseline
                        .workspaces
                        .iter()
                        .find(|workspace| Some(workspace.id) == baseline.windows[&id].workspace)
                        .unwrap();
                    let retained = state
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.id == original.id)
                        .unwrap();
                    assert_eq!(retained.name, original.name);
                    assert_eq!(retained.monitor, original.monitor);
                    assert_eq!(retained.attachment, original.attachment);
                    assert_eq!(retained.members, original.members);
                    assert_eq!(retained.selected_window, original.selected_window);
                    assert_eq!(state.windows.len(), baseline.windows.len());
                    assert_eq!(scene.native_iter().count(), 1);
                    assert_eq!(
                        state.windows[&id].workspace,
                        baseline.windows[&id].workspace
                    );
                    assert!(!state.windows[&id].minimized);
                    assert_eq!(scene.native_appearance(&id), Some(&appearance));
                    let inputs = render_inputs(scene).unwrap();
                    assert_eq!(inputs.reported_frames[&id].frame, appearance.actual_frame);
                    assert!(inputs.overlays.retained_borders.contains(&id));
                    assert!(inputs.overlays.borders.iter().any(|border| border.id == id));
                    assert_eq!(inputs.taskbar.get(&id), Some(&true));
                })
                .await;
            assert_eq!(
                *owner.windows.constraint_requests.borrow(),
                constraint_requests
            );
            for (window, rectangle) in owner.windows.take_placements() {
                assert_eq!(window, id);
                assert_eq!(rectangle, AREA);
            }
            for (window, operation) in owner.windows.take_submissions() {
                assert!(
                    window == Some(id) && operation == "place",
                    "unexpected native submission {window:?} {operation}"
                );
            }
            assert_eq!(owner.windows.frame(id), AREA);
            if owner
                .scene
                .logical()
                .unwrap()
                .workspaces
                .iter()
                .any(|workspace| workspace.name == "after-unavailable")
            {
                break;
            }
        }

        let changed_area = PixelRect::new(0, 0, 1400, 800);
        *owner.windows.configured_monitors.borrow_mut() = vec![
            display(1, "primary", changed_area),
            display(2, "secondary", SECONDARY),
        ];
        owner.compositor.start_monitor_read();
        let available = owner
            .compositor
            .monitor_results
            .recv()
            .await
            .expect("valid monitor completion");
        assert!(available.is_some());
        owner.compositor.finish_monitor_read(available);
        {
            let requests = owner.windows.constraint_requests.borrow();
            assert_eq!(requests.len(), constraint_requests.len() + 1);
            assert_eq!(requests.last().unwrap(), &vec![id]);
        }
        loop {
            owner.receive_publication(|_| {}).await;
            if owner
                .scene
                .logical()
                .unwrap()
                .monitors
                .iter()
                .any(|monitor| {
                    monitor.handle == MonitorHandle::new(1)
                        && monitor.system_work_area == changed_area
                })
                && owner.windows.frame(id) == changed_area
            {
                break;
            }
        }
        assert_ne!(owner.windows.frame(id), AREA);
        assert!(
            owner
                .windows
                .take_placements()
                .contains(&(id, changed_area))
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn focus_during_suppression_updates_native_focus_but_not_core() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let first = owner.admit().await;
        let _second = owner.admit().await;

        assert!(owner.compositor.focus_reports_suppressed_until.is_some());

        let trace = dome_core::core_handle::FocusTrace::new("synthetic_observation", None);
        let changes = owner.reconcile(WindowNotification::FocusChanged(first, trace));

        assert_eq!(
            owner.compositor.native_focus,
            Some(first),
            "native focus must update locally during suppression"
        );
        assert!(
            changes.is_empty(),
            "suppressed focus must not produce Core-facing changes"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn empty_selection_sink_installs_suppression() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let _id = owner.admit().await;

        owner.compositor.focus_reports_suppressed_until = None;
        owner.sink_focus_requests.clear();
        let before = Instant::now();

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "empty".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }

        assert_eq!(owner.sink_focus_requests.len(), 1);
        let trace = owner.sink_focus_requests[0];
        assert_eq!(trace.origin, "empty_selection_sink");
        assert_eq!(trace.process_id, Some(std::process::id()));
        let deadline = owner
            .compositor
            .focus_reports_suppressed_until
            .expect("accepted sink focus must install suppression");
        assert!(deadline >= before + Duration::from_millis(500));
        assert!(deadline <= Instant::now() + Duration::from_millis(500));
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn rejected_sink_focus_does_not_start_or_extend_suppression() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        owner.presentations.close();
        let existing_deadline = Instant::now() + Duration::from_secs(1);

        for deadline in [None, Some(existing_deadline)] {
            owner.compositor.focus_reports_suppressed_until = deadline;
            owner.compositor.activate_changed_selection(None);
            assert_eq!(owner.compositor.focus_reports_suppressed_until, deadline);
            assert!(owner.presentations.try_recv().is_err());
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn minimized_placement_read_reaches_acceptance_and_produces_minimization_change() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;

        let read_started_at = Instant::now();
        let changes = owner.reconcile(WindowNotification::PlacementChanged {
            window_id: id,
            read_started_at,
            placement: Some(super::super::PlacementObservation::Minimized),
            constraints: None,
        });
        assert!(
            matches!(changes.as_slice(), [WindowChange::Minimized(window)] if *window == id),
            "minimized placement must reach accept_observation and produce Minimized change"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn failed_placement_read_produces_no_evidence_or_change() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let read_started_at = Instant::now();
        let changes = owner.reconcile(WindowNotification::PlacementChanged {
            window_id: id,
            read_started_at,
            placement: None,
            constraints: None,
        });
        assert!(
            changes.is_empty(),
            "failed read must produce no evidence-derived changes"
        );
        owner.compositor.submit_eligible_geometry(Instant::now());
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn non_drag_repeat_discovery_suppressed_by_active_suppression() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let submission_time = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(submission_time);

        let pre_deadline_read = submission_time;
        let (window, rect, monitor) = owner.windows.read_window(id).await.unwrap();
        let changes = owner.reconcile(WindowNotification::WindowObserved {
            window,
            rect,
            monitor,
            dragged_at: None,
            read_started_at: pre_deadline_read,
        });
        let has_added = changes
            .iter()
            .any(|c| matches!(c, WindowChange::Added { .. }));
        assert!(
            !has_added,
            "suppressed repeat-discovery must not produce Added"
        );
        let has_movement = changes
            .iter()
            .any(|c| matches!(c, WindowChange::Movement { .. }));
        assert!(
            !has_movement,
            "suppressed repeat-discovery must not produce Movement"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn non_drag_repeat_discovery_with_minimized_evidence_produces_minimization() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist after admission");
        let post_deadline = deadline + Duration::from_millis(1);

        owner.windows.set_minimized(id, true);
        let (window, rect, monitor) = owner.windows.read_window(id).await.unwrap();
        assert!(window.state.minimized, "simulated window must be minimized");
        let changes = owner.reconcile_at(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor,
                dragged_at: None,
                read_started_at: post_deadline,
            },
            post_deadline,
        );
        let has_minimized = changes
            .iter()
            .any(|c| matches!(c, WindowChange::Minimized(_)));
        assert!(
            has_minimized,
            "non-drag repeat-discovery with Minimized evidence must produce Minimized change"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn parked_window_classified_hidden_stops_hiding_correction() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        assert_eq!(tiled_frame, AREA);

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        assert!(
            matches!(
                owner.compositor.records[&id].placement_target,
                Some(PlacementTarget::Hidden { .. })
            ),
            "window must have Hidden target after workspace switch"
        );

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist after workspace switch");
        let post_deadline = deadline + Duration::from_millis(1);

        // Windows parking position (-32000, -32000) has zero display intersections.
        let parked = PixelRect::new(-32000, -32000, 300, 240);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: post_deadline,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: parked,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            post_deadline,
        );
        assert!(
            changes.is_empty(),
            "parked window classified Hidden with Hidden target must not produce changes"
        );
        owner.compositor.submit_eligible_geometry(post_deadline);
        assert!(
            owner.compositor.records[&id].pending_placement != Some(PendingPlacement::Correction),
            "parked window must not queue correction"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn one_pixel_edge_intersection_classified_hidden_stops_correction() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist after workspace switch");
        let post_deadline = deadline + Duration::from_millis(1);

        // Intersection of (1599,10,300,240) with (0,0,1600,1000) is 1px wide, 240px tall.
        let edge = PixelRect::new(1599, 10, 300, 240);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: post_deadline,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: edge,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            post_deadline,
        );
        assert!(
            changes.is_empty(),
            "one-pixel-edge window classified Hidden with Hidden target must not produce changes"
        );
        owner.compositor.submit_eligible_geometry(post_deadline);
        assert!(
            owner.compositor.records[&id].pending_placement != Some(PendingPlacement::Correction),
            "one-pixel-edge must not queue correction"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn two_pixel_edge_intersection_classified_visible_requires_correction() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist after workspace switch");
        let post_deadline = deadline + Duration::from_millis(1);

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .accepted_placement =
            Some(crate::platform::native_control::PlacementObservation::Hidden { rectangle: AREA });

        // Intersection of (1598,10,300,240) with (0,0,1600,1000) is 2px wide, 240px tall.
        let visible_edge = PixelRect::new(1598, 10, 300, 240);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: post_deadline,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: visible_edge,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            post_deadline,
        );
        assert!(changes.is_empty(), "reappearance is withheld from Core");
        assert_eq!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "visible edge window must queue correction against Hidden target"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn multi_monitor_reclassifies_edge_window_as_visible() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![
            display(1, "primary", AREA),
            display(2, "secondary", SECONDARY),
        ])
        .await;
        let id = owner.admit().await;

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist after workspace switch");
        let post_deadline = deadline + Duration::from_millis(1);

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .accepted_placement =
            Some(crate::platform::native_control::PlacementObservation::Hidden { rectangle: AREA });

        // Against primary (0,0,1600,1000) the intersection is 1px wide.
        // Against secondary (1600,0,1200,900) the intersection is 299px wide.
        let edge = PixelRect::new(1599, 10, 300, 240);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: post_deadline,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: edge,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            post_deadline,
        );
        assert!(changes.is_empty(), "reappearance is withheld from Core");
        assert_eq!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "edge window must require correction when multi-monitor topology makes it visible"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unknown_placement_with_unknown_minimization_produces_no_changes() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();
        let previous_pending = owner.compositor.records[&id].pending_placement;
        let previous_accepted = owner.compositor.records[&id].accepted_placement;

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist after admission");
        let post_deadline = deadline + Duration::from_millis(1);

        let unknown = MovementObservation {
            id,
            read_started_at: post_deadline,
            rect: None,
            monitor: None,
            minimized: None,
        };
        let changes = owner.reconcile_at(
            WindowNotification::ImmediateMovementObserved(unknown),
            post_deadline,
        );
        assert!(
            changes.is_empty(),
            "unknown evidence must not produce Core-facing changes"
        );
        assert_eq!(
            owner.compositor.records[&id].pending_placement, previous_pending,
            "unknown evidence must not change pending placement"
        );
        assert_eq!(
            owner.compositor.records[&id].accepted_placement, previous_accepted,
            "unknown evidence must not change accepted placement"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppression_rejects_pre_deadline_placement_read() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        assert_eq!(tiled_frame, AREA);
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let submission_time = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(submission_time);

        let pre_deadline_read = submission_time;
        let mismatch_rect = PixelRect::new(50, 50, 300, 240);
        let changes = owner.reconcile(WindowNotification::PlacementChanged {
            window_id: id,
            read_started_at: pre_deadline_read,
            placement: Some(super::super::PlacementObservation::Visible {
                rect: mismatch_rect,
                monitor: MonitorHandle::new(1),
                corner_radius: FractionalLength::ZERO,
            }),
            constraints: None,
        });
        assert!(
            changes.is_empty(),
            "pre-deadline read must be rejected during suppression"
        );
        assert_ne!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "suppressed read must not queue correction"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppression_rejects_pre_deadline_read_even_after_expiry() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let submission_time = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(submission_time);
        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .unwrap();

        let after_expiry = deadline + Duration::from_millis(1);

        let pre_deadline_read = submission_time;
        let mismatch_rect = PixelRect::new(50, 50, 300, 240);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: pre_deadline_read,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: mismatch_rect,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            after_expiry,
        );
        assert!(
            changes.is_empty(),
            "pre-deadline read must be rejected even after expiry"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn expiry_consumes_pending_flag_and_retains_deadline() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let submission_time = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(submission_time);
        assert!(owner.compositor.records[&id].suppression_expiry_read_pending);
        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .unwrap();

        let after_expiry = deadline + Duration::from_millis(1);

        let expired = owner.compositor.consume_expired_suppressions(after_expiry);
        assert!(expired.contains(&id), "window must appear in expired list");
        assert!(
            !owner.compositor.records[&id].suppression_expiry_read_pending,
            "pending flag must be consumed after expiry"
        );
        assert!(
            owner.compositor.records[&id]
                .geometry_reports_suppressed_until
                .is_some(),
            "deadline must be retained after expiry"
        );

        let second_expired = owner.compositor.consume_expired_suppressions(after_expiry);
        assert!(
            second_expired.is_empty(),
            "second consumption must not trigger another expiry read"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn restarted_suppression_discards_outstanding_read() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let first_submission = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(first_submission);
        let first_deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .unwrap();
        let first_read = first_submission;

        // Second submission happens between first submission and first deadline.
        let second_submission = first_submission + Duration::from_millis(100);
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(second_submission);
        let second_deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .unwrap();
        assert!(second_deadline > first_deadline);

        // After the second deadline, the first read is still pre-deadline for both.
        let after_second_deadline = second_deadline + Duration::from_millis(1);

        let stale_rect = PixelRect::new(50, 50, 300, 240);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: first_read,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: stale_rect,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            after_second_deadline,
        );
        assert!(
            changes.is_empty(),
            "stale read from before restarted suppression must be rejected"
        );
        assert_ne!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "stale read must not queue correction"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppression_rejects_movement_observation_with_pre_deadline_provenance() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let submission_time = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(submission_time);

        let pre_deadline_read = submission_time;
        let mismatch_rect = PixelRect::new(50, 50, 300, 240);
        let changes = owner.reconcile(WindowNotification::ImmediateMovementObserved(
            MovementObservation {
                id,
                read_started_at: pre_deadline_read,
                rect: Some(mismatch_rect),
                monitor: Some(MonitorHandle::new(1)),
                minimized: Some(false),
            },
        ));
        assert!(
            changes.is_empty(),
            "suppressed movement observation must not produce changes"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn movement_start_clears_queued_correction_but_not_destination() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .pending_placement = Some(PendingPlacement::Correction);

        owner.reconcile(WindowNotification::MovementStarted {
            window_id: id,
            dragging: false,
        });
        assert_eq!(
            owner.compositor.records[&id].pending_placement, None,
            "movement start must clear queued Correction"
        );
        assert!(
            owner.compositor.records[&id]
                .movement
                .quiet_blocks_placement,
            "movement gate must be set"
        );

        owner.compositor.records.get_mut(&id).unwrap().movement = WindowMovement::default();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .pending_placement = Some(PendingPlacement::Destination);
        owner.reconcile(WindowNotification::MovementStarted {
            window_id: id,
            dragging: false,
        });
        assert_eq!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Destination),
            "movement start must not clear Destination"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn movement_blocks_correction_in_accept_observation() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("workspace switch must start suppression");

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .movement
            .quiet_blocks_placement = true;

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .accepted_placement =
            Some(crate::platform::native_control::PlacementObservation::Hidden { rectangle: AREA });
        let mismatch = PixelRect::new(1598, 10, 300, 240);
        let post_deadline_read = deadline + Duration::from_millis(1);
        let now_after_deadline = deadline + Duration::from_millis(2);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: post_deadline_read,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: mismatch,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            now_after_deadline,
        );
        assert!(changes.is_empty(), "reappearance withheld from Core");
        assert_ne!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "movement blocking must prevent correction from accept_observation"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn movement_release_then_fresh_mismatch_corrects() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("workspace switch must start suppression");

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .movement
            .quiet_blocks_placement = true;
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .pending_placement = Some(PendingPlacement::Correction);
        owner.reconcile(WindowNotification::MovementStarted {
            window_id: id,
            dragging: false,
        });
        assert_eq!(
            owner.compositor.records[&id].pending_placement, None,
            "Correction cleared at movement start"
        );

        owner.reconcile(WindowNotification::MovementStopped { window_id: id });
        assert!(
            !owner.compositor.records[&id]
                .movement
                .quiet_blocks_placement,
            "quiet gate must be released"
        );

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .accepted_placement =
            Some(crate::platform::native_control::PlacementObservation::Hidden { rectangle: AREA });
        let mismatch = PixelRect::new(1598, 10, 300, 240);
        let post_deadline_read = deadline + Duration::from_millis(1);
        let now_after_deadline = deadline + Duration::from_millis(2);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: post_deadline_read,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: mismatch,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            now_after_deadline,
        );
        assert!(changes.is_empty(), "reappearance withheld from Core");
        assert_eq!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "fresh mismatch after movement release must queue correction"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn failed_read_after_movement_release_does_not_correct() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .movement
            .quiet_blocks_placement = true;
        owner.reconcile(WindowNotification::MovementStopped { window_id: id });
        assert!(
            !owner.compositor.records[&id]
                .movement
                .quiet_blocks_placement
        );

        let changes = owner.reconcile(WindowNotification::PlacementChanged {
            window_id: id,
            read_started_at: Instant::now(),
            placement: None,
            constraints: None,
        });
        assert!(changes.is_empty(), "failed read must produce no changes");
        assert_ne!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "failed read must not create correction"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn settling_during_suppression_rejects_settle_read_accepts_expiry() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        assert_eq!(tiled_frame, AREA);
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let submission_time = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(submission_time);
        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .unwrap();

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .movement
            .quiet_blocks_placement = true;
        owner.reconcile(WindowNotification::MovementStopped { window_id: id });

        let pre_deadline_read = submission_time;
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .accepted_placement =
            Some(crate::platform::native_control::PlacementObservation::Hidden { rectangle: AREA });
        let mismatch = PixelRect::new(1598, 10, 300, 240);
        let changes = owner.reconcile(WindowNotification::PlacementChanged {
            window_id: id,
            read_started_at: pre_deadline_read,
            placement: Some(super::super::PlacementObservation::Visible {
                rect: mismatch,
                monitor: MonitorHandle::new(1),
                corner_radius: FractionalLength::ZERO,
            }),
            constraints: None,
        });
        assert!(
            changes.is_empty(),
            "settle read during suppression must be rejected"
        );
        assert_ne!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "suppressed settle read must not queue correction"
        );

        let after_expiry = deadline + Duration::from_millis(1);

        let expired = owner.compositor.consume_expired_suppressions(after_expiry);
        assert!(
            expired.contains(&id),
            "suppression expiry must trigger a read"
        );

        let post_deadline_read = deadline + Duration::from_millis(2);
        let now_after_deadline = deadline + Duration::from_millis(3);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: post_deadline_read,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: mismatch,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            now_after_deadline,
        );
        assert!(changes.is_empty(), "reappearance withheld from Core");
        assert_eq!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "expiry read with mismatch must queue correction"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppression_blocks_correction_submission_but_not_destination() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        owner
            .compositor
            .core_handle
            .handle_action_with_completion(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "other".to_owned(),
                    monitor: None,
                },
            })
            .await
            .expect("workspace switch");
        loop {
            owner.receive_publication(|_| {}).await;
            if owner.scene.logical().unwrap().selected_window.is_none() {
                break;
            }
        }
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let submission_time = Instant::now();
        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .suppress_geometry_reports(submission_time);

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .pending_placement = Some(PendingPlacement::Correction);

        owner.compositor.submit_eligible_geometry(Instant::now());
        let submissions = owner.windows.take_submissions();
        assert!(
            submissions.is_empty(),
            "Correction must not be submitted during suppression: {submissions:?}"
        );
        assert_eq!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "Correction must remain pending"
        );

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .pending_placement = Some(PendingPlacement::Destination);
        owner.compositor.submit_eligible_geometry(Instant::now());
        let submissions = owner.windows.take_submissions();
        assert!(
            !submissions.is_empty(),
            "Destination must be submitted even during suppression"
        );
    })
    .await;
}

async fn switch_workspace_and_hide(owner: &mut OwnerFixture, workspace: &str) {
    owner
        .compositor
        .core_handle
        .handle_action_with_completion(Action::Focus {
            target: FocusTarget::Workspace {
                name: workspace.to_owned(),
                monitor: None,
            },
        })
        .await
        .expect("workspace switch");
    loop {
        owner.receive_publication(|_| {}).await;
        if owner.scene.logical().unwrap().selected_window.is_none() {
            break;
        }
    }
    owner.windows.take_placements();
    owner.windows.take_submissions();
}

async fn switch_to_original_workspace(owner: &mut OwnerFixture) {
    owner
        .compositor
        .core_handle
        .handle_action_with_completion(Action::Focus {
            target: FocusTarget::Workspace {
                name: "main".to_owned(),
                monitor: None,
            },
        })
        .await
        .expect("workspace switch back");
    loop {
        owner.receive_publication(|_| {}).await;
        if owner.scene.logical().unwrap().selected_window.is_some() {
            break;
        }
    }
    owner.windows.take_placements();
    owner.windows.take_submissions();
}

fn deliver_visible_mismatch_at(
    owner: &mut OwnerFixture,
    id: WindowHandle,
    rect: PixelRect<Physical>,
    read_started_at: Instant,
    now: Instant,
) -> Vec<WindowChange> {
    owner.reconcile_at(
        WindowNotification::PlacementChanged {
            window_id: id,
            read_started_at,
            placement: Some(super::super::PlacementObservation::Visible {
                rect,
                monitor: MonitorHandle::new(1),
                corner_radius: FractionalLength::ZERO,
            }),
            constraints: None,
        },
        now,
    )
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hide_sequence_three_parks_then_three_minimizes() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.resist_geometry(id, true);
        owner.windows.take_placements();
        owner.windows.take_submissions();

        switch_workspace_and_hide(&mut owner, "other").await;

        assert!(
            matches!(
                owner.compositor.records[&id].placement_target,
                Some(PlacementTarget::Hidden { .. })
            ),
            "window must have Hidden target after workspace switch"
        );

        let visible_frame = INITIAL;

        for attempt in 1..=6 {
            owner.compositor.submit_eligible_geometry(Instant::now());
            let submissions = owner.windows.take_submissions();
            if attempt <= 3 {
                assert!(
                    submissions.iter().any(|(_, op)| *op == "hide"),
                    "attempt {attempt}: expected parking submission, got {submissions:?}"
                );
            } else {
                assert!(
                    submissions.iter().any(|(_, op)| *op == "minimize"),
                    "attempt {attempt}: expected minimize submission, got {submissions:?}"
                );
            }
            assert_eq!(
                owner.compositor.records[&id].hide_attempts, attempt,
                "attempt {attempt}: hide_attempts mismatch"
            );
            assert_eq!(
                owner.compositor.records[&id].pending_placement, None,
                "attempt {attempt}: pending must be consumed after submission"
            );

            let deadline = owner.compositor.records[&id]
                .geometry_reports_suppressed_until
                .expect("suppression deadline must exist after submission");
            let post_deadline = deadline + Duration::from_millis(1);
            deliver_visible_mismatch_at(
                &mut owner,
                id,
                visible_frame,
                post_deadline,
                post_deadline,
            );
        }

        assert_eq!(owner.compositor.records[&id].hide_attempts, 6);
        assert!(owner.compositor.records[&id].hide_by_minimizing);

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let post_deadline = deadline + Duration::from_millis(1);
        deliver_visible_mismatch_at(&mut owner, id, visible_frame, post_deadline, post_deadline);
        assert_ne!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "no correction after budget exhaustion"
        );

        owner.compositor.submit_eligible_geometry(Instant::now());
        let submissions = owner.windows.take_submissions();
        assert!(
            submissions.is_empty(),
            "no seventh submission: {submissions:?}"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn visible_placement_six_attempt_bound() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        owner.windows.resist_geometry(id, true);
        owner.windows.take_placements();
        owner.windows.take_submissions();

        let mismatched = PixelRect::new(
            tiled_frame.x().value() + 10,
            tiled_frame.y().value(),
            tiled_frame.width().value(),
            tiled_frame.height().value(),
        );

        for attempt in 1..=6 {
            owner
                .compositor
                .records
                .get_mut(&id)
                .unwrap()
                .pending_placement = Some(PendingPlacement::Correction);
            owner.compositor.submit_eligible_geometry(Instant::now());
            let submissions = owner.windows.take_submissions();
            assert!(
                submissions.iter().any(|(_, op)| *op == "place"),
                "attempt {attempt}: expected placement submission, got {submissions:?}"
            );
            assert_eq!(
                owner.compositor.records[&id].placement_attempts, attempt,
                "attempt {attempt}: placement_attempts mismatch"
            );
            assert_eq!(
                owner.compositor.records[&id].pending_placement, None,
                "attempt {attempt}: pending must be consumed"
            );

            let deadline = owner.compositor.records[&id]
                .geometry_reports_suppressed_until
                .expect("suppression deadline must exist after submission");
            let post_deadline = deadline + Duration::from_millis(1);
            deliver_visible_mismatch_at(&mut owner, id, mismatched, post_deadline, post_deadline);
        }

        assert_eq!(owner.compositor.records[&id].placement_attempts, 6);

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let post_deadline = deadline + Duration::from_millis(1);
        deliver_visible_mismatch_at(&mut owner, id, mismatched, post_deadline, post_deadline);
        assert_ne!(
            owner.compositor.records[&id].pending_placement,
            Some(PendingPlacement::Correction),
            "no correction after budget exhaustion"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn changed_destination_resets_budget() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.resist_geometry(id, true);
        owner.windows.take_placements();
        owner.windows.take_submissions();

        switch_workspace_and_hide(&mut owner, "other").await;

        for _ in 1..=3 {
            owner.compositor.submit_eligible_geometry(Instant::now());
            owner.windows.take_submissions();
            let deadline = owner.compositor.records[&id]
                .geometry_reports_suppressed_until
                .expect("suppression deadline must exist after submission");
            let post_deadline = deadline + Duration::from_millis(1);
            deliver_visible_mismatch_at(&mut owner, id, INITIAL, post_deadline, post_deadline);
        }
        assert_eq!(owner.compositor.records[&id].hide_attempts, 3);

        switch_to_original_workspace(&mut owner).await;
        switch_workspace_and_hide(&mut owner, "other").await;

        assert_eq!(
            owner.compositor.records[&id].hide_attempts, 0,
            "hide budget must reset after destination change"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn called_but_failed_setter_counts_as_submitted() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.take_placements();
        owner.windows.take_submissions();

        switch_workspace_and_hide(&mut owner, "other").await;

        owner.compositor.records.get_mut(&id).unwrap().hide_attempts = 3;
        owner.windows.resist_show_cmd(id, true);

        owner.compositor.submit_eligible_geometry(Instant::now());
        let submissions = owner.windows.take_submissions();
        assert!(
            submissions.iter().any(|(_, op)| *op == "minimize"),
            "minimize must be called even when it will fail: {submissions:?}"
        );
        assert_eq!(
            owner.compositor.records[&id].hide_attempts, 4,
            "called-but-failed setter must consume attempt"
        );
        assert!(owner.compositor.records[&id].hide_by_minimizing);
        assert!(
            owner.compositor.records[&id].suppression_expiry_read_pending,
            "suppression must start from submission"
        );
    })
    .await;
}

fn setup_hidden_fallback_minimized(
    record: &mut NativeWindowRecord,
    tiled_frame: PixelRect<Physical>,
) {
    record.set_placement_target(Some(PlacementTarget::Hidden {
        rectangle: tiled_frame,
    }));
    record.hide_by_minimizing = true;
}

fn post_deadline(owner: &OwnerFixture, id: WindowHandle) -> Instant {
    let deadline = owner.compositor.records[&id]
        .geometry_reports_suppressed_until
        .expect("suppression deadline must exist after admission");
    deadline + Duration::from_millis(1)
}

async fn minimize_through_core(owner: &mut OwnerFixture, id: WindowHandle) -> Instant {
    let after_admit = post_deadline(owner, id);
    owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();
    let observation = MovementObservation {
        id,
        read_started_at: after_admit,
        rect: None,
        monitor: None,
        minimized: Some(true),
    };
    let changes = owner.reconcile_at(
        WindowNotification::ImmediateMovementObserved(observation),
        after_admit,
    );
    assert!(
        matches!(changes.as_slice(), [WindowChange::Minimized(w)] if *w == id),
        "window must be logically minimized",
    );
    let changes = owner.compositor.prepare_changes_for_core(changes);
    owner.compositor.send_changes_to_core(changes);
    loop {
        owner.receive_publication(|_| {}).await;
        if owner.scene.logical().unwrap().windows[&id].minimized {
            break;
        }
    }
    post_deadline(owner, id)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hidden_fallback_minimized_via_placement_read_produces_no_logical_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        let after = post_deadline(&owner, id);
        setup_hidden_fallback_minimized(
            owner.compositor.records.get_mut(&id).unwrap(),
            tiled_frame,
        );

        let changes = owner.reconcile_at(WindowNotification::PlacementChanged {
            window_id: id,
            read_started_at: after,
            placement: Some(super::super::PlacementObservation::Minimized),
            constraints: None,
        }, after);
        assert!(
            changes.is_empty(),
            "hidden-fallback minimized evidence must not produce a logical transition via placement read"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hidden_fallback_minimized_via_movement_observed_produces_no_logical_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        let after = post_deadline(&owner, id);
        setup_hidden_fallback_minimized(
            owner.compositor.records.get_mut(&id).unwrap(),
            tiled_frame,
        );
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();

        let observation = MovementObservation {
            id,
            read_started_at: after,
            rect: None,
            monitor: None,
            minimized: Some(true),
        };
        let changes = owner.reconcile_at(
            WindowNotification::ImmediateMovementObserved(observation),
            after,
        );
        assert!(
            changes.is_empty(),
            "hidden-fallback minimized evidence must not produce a logical transition via movement"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hidden_fallback_minimized_via_drag_end_produces_no_logical_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        let after = post_deadline(&owner, id);
        setup_hidden_fallback_minimized(
            owner.compositor.records.get_mut(&id).unwrap(),
            tiled_frame,
        );
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();

        let (window, rect, _monitor) = owner.windows.read_window(id).await.unwrap();
        let changes = owner.reconcile_at(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor: MonitorHandle::new(1),
                dragged_at: Some(after),
                read_started_at: after,
            },
            after,
        );
        let has_minimization_or_movement = changes.iter().any(|change| {
            matches!(
                change,
                WindowChange::Minimized(_) | WindowChange::Movement { .. }
            )
        });
        assert!(
            !has_minimization_or_movement,
            "hidden-fallback minimized drag-end must not produce minimization or restoration"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hidden_fallback_minimized_via_non_drag_window_observed_produces_no_logical_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        let after = post_deadline(&owner, id);
        setup_hidden_fallback_minimized(
            owner.compositor.records.get_mut(&id).unwrap(),
            tiled_frame,
        );
        owner.windows.set_minimized(id, true);

        let (window, rect, _monitor) = owner.windows.read_window(id).await.unwrap();
        let changes = owner.reconcile_at(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor: MonitorHandle::new(1),
                dragged_at: None,
                read_started_at: after,
            },
            after,
        );
        let has_minimization_or_movement = changes.iter().any(|change| {
            matches!(
                change,
                WindowChange::Minimized(_) | WindowChange::Movement { .. }
            )
        });
        assert!(
            !has_minimization_or_movement,
            "hidden-fallback non-drag window observed must not produce minimization or restoration"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hidden_fallback_minimized_via_settled_read_produces_no_logical_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        let after = post_deadline(&owner, id);
        setup_hidden_fallback_minimized(
            owner.compositor.records.get_mut(&id).unwrap(),
            tiled_frame,
        );

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .movement
            .quiet_blocks_placement = true;
        owner.reconcile(WindowNotification::MovementStopped { window_id: id });

        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: after,
                placement: Some(super::super::PlacementObservation::Minimized),
                constraints: None,
            },
            after,
        );
        assert!(
            changes.is_empty(),
            "hidden-fallback minimized settled read must not produce a logical transition"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn hidden_fallback_minimized_via_expiry_read_produces_no_logical_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let tiled_frame = owner.windows.frame(id);
        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let after = deadline + Duration::from_millis(1);
        setup_hidden_fallback_minimized(
            owner.compositor.records.get_mut(&id).unwrap(),
            tiled_frame,
        );

        let expired = owner.compositor.consume_expired_suppressions(after);
        assert!(expired.contains(&id), "suppression must expire");

        let read_time = deadline + Duration::from_millis(2);
        let now = deadline + Duration::from_millis(3);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: read_time,
                placement: Some(super::super::PlacementObservation::Minimized),
                constraints: None,
            },
            now,
        );
        assert!(
            changes.is_empty(),
            "hidden-fallback minimized expiry read must not produce a logical transition"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ordinary_minimized_via_movement_observed_produces_minimization() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = post_deadline(&owner, id);
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();

        let observation = MovementObservation {
            id,
            read_started_at: after,
            rect: None,
            monitor: None,
            minimized: Some(true),
        };
        let changes = owner.reconcile_at(
            WindowNotification::ImmediateMovementObserved(observation),
            after,
        );
        assert!(
            matches!(changes.as_slice(), [WindowChange::Minimized(window)] if *window == id),
            "ordinary minimized evidence must produce Minimized via movement"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ordinary_minimized_via_drag_end_produces_minimization() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = post_deadline(&owner, id);
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();

        let (window, rect, _monitor) = owner.windows.read_window(id).await.unwrap();
        let changes = owner.reconcile_at(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor: MonitorHandle::new(1),
                dragged_at: Some(after),
                read_started_at: after,
            },
            after,
        );
        assert!(
            changes
                .iter()
                .any(|change| matches!(change, WindowChange::Minimized(window) if *window == id)),
            "ordinary minimized drag-end must produce Minimized"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ordinary_minimized_via_settled_read_produces_minimization() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = post_deadline(&owner, id);

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .movement
            .quiet_blocks_placement = true;
        owner.reconcile(WindowNotification::MovementStopped { window_id: id });

        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: after,
                placement: Some(super::super::PlacementObservation::Minimized),
                constraints: None,
            },
            after,
        );
        assert!(
            matches!(changes.as_slice(), [WindowChange::Minimized(window)] if *window == id),
            "ordinary minimized settled read must produce Minimized"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ordinary_minimized_via_expiry_read_produces_minimization() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let after = deadline + Duration::from_millis(1);

        let expired = owner.compositor.consume_expired_suppressions(after);
        assert!(expired.contains(&id), "suppression must expire");

        let read_time = deadline + Duration::from_millis(2);
        let now = deadline + Duration::from_millis(3);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: read_time,
                placement: Some(super::super::PlacementObservation::Minimized),
                constraints: None,
            },
            now,
        );
        assert!(
            matches!(changes.as_slice(), [WindowChange::Minimized(window)] if *window == id),
            "ordinary minimized expiry read must produce Minimized"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn logically_minimized_restoration_via_placement_read() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = minimize_through_core(&mut owner, id).await;

        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: after,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: INITIAL,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            after,
        );
        assert!(
            changes.iter().any(|change| matches!(
                change,
                WindowChange::Movement { window_id, unminimized: true, .. } if *window_id == id
            )),
            "logically minimized window must report restoration via placement read"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn logically_minimized_restoration_via_movement_observed() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = minimize_through_core(&mut owner, id).await;

        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);
        let observation = MovementObservation {
            id,
            read_started_at: after,
            rect: Some(INITIAL),
            monitor: Some(MonitorHandle::new(1)),
            minimized: Some(false),
        };
        let changes = owner.reconcile_at(
            WindowNotification::ImmediateMovementObserved(observation),
            after,
        );
        assert!(
            changes.iter().any(|change| matches!(
                change,
                WindowChange::Movement { window_id, unminimized: true, .. } if *window_id == id
            )),
            "logically minimized window must report restoration via movement observed"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn logically_minimized_restoration_via_non_drag_window_observed() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = minimize_through_core(&mut owner, id).await;

        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);
        let (window, rect, _monitor) = owner.windows.read_window(id).await.unwrap();
        let changes = owner.reconcile_at(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor: MonitorHandle::new(1),
                dragged_at: None,
                read_started_at: after,
            },
            after,
        );
        assert!(
            changes.iter().any(|change| matches!(
                change,
                WindowChange::Movement { window_id, unminimized: true, .. } if *window_id == id
            )),
            "logically minimized window must report restoration via non-drag window observed"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn logically_minimized_restoration_via_settled_read() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = minimize_through_core(&mut owner, id).await;

        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);

        owner
            .compositor
            .records
            .get_mut(&id)
            .unwrap()
            .movement
            .quiet_blocks_placement = true;
        owner.reconcile(WindowNotification::MovementStopped { window_id: id });

        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: after,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: INITIAL,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            after,
        );
        assert!(
            changes.iter().any(|change| matches!(
                change,
                WindowChange::Movement { window_id, unminimized: true, .. } if *window_id == id
            )),
            "logically minimized window must report restoration via settled read"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn logically_minimized_restoration_via_expiry_read() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let _after = minimize_through_core(&mut owner, id).await;

        owner.windows.show_cmd(id, ShowCmd::Restore).unwrap();
        owner.windows.external_move(id, INITIAL);

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let expiry_time = deadline + Duration::from_millis(1);
        let expired = owner.compositor.consume_expired_suppressions(expiry_time);
        assert!(expired.contains(&id), "suppression must expire");

        let read_time = deadline + Duration::from_millis(2);
        let now = deadline + Duration::from_millis(3);
        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: read_time,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: INITIAL,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            now,
        );
        assert!(
            changes.iter().any(|change| matches!(
                change,
                WindowChange::Movement { window_id, unminimized: true, .. } if *window_id == id
            )),
            "logically minimized window must report restoration via expiry read"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn accepted_visible_does_not_report_restoration() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        let after = post_deadline(&owner, id);

        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: after,
                placement: Some(super::super::PlacementObservation::Visible {
                    rect: INITIAL,
                    monitor: MonitorHandle::new(1),
                    corner_radius: FractionalLength::ZERO,
                }),
                constraints: None,
            },
            after,
        );
        for change in &changes {
            if let WindowChange::Movement {
                window_id,
                unminimized,
                ..
            } = change
            {
                assert_eq!(*window_id, id);
                assert!(
                    !unminimized,
                    "AcceptedVisible must not report unminimized=true"
                );
            }
        }
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppressed_placement_read_with_minimized_evidence_produces_no_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let pre_deadline = deadline - Duration::from_millis(100);

        let changes = owner.reconcile_at(
            WindowNotification::PlacementChanged {
                window_id: id,
                read_started_at: pre_deadline,
                placement: Some(super::super::PlacementObservation::Minimized),
                constraints: None,
            },
            pre_deadline,
        );
        assert!(
            changes.is_empty(),
            "suppressed minimized placement read must produce no logical transition"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppressed_drag_end_with_minimized_evidence_produces_no_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let pre_deadline = deadline - Duration::from_millis(100);

        let (window, rect, _monitor) = owner.windows.read_window(id).await.unwrap();
        let changes = owner.reconcile_at(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor: MonitorHandle::new(1),
                dragged_at: Some(pre_deadline),
                read_started_at: pre_deadline,
            },
            pre_deadline,
        );
        let has_minimization_or_movement = changes.iter().any(|change| {
            matches!(
                change,
                WindowChange::Minimized(_) | WindowChange::Movement { .. }
            )
        });
        assert!(
            !has_minimization_or_movement,
            "suppressed drag-end must not produce minimization or restoration"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppressed_non_drag_window_observed_with_minimized_evidence_produces_no_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.set_minimized(id, true);

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let pre_deadline = deadline - Duration::from_millis(100);

        let (window, rect, _monitor) = owner.windows.read_window(id).await.unwrap();
        let changes = owner.reconcile_at(
            WindowNotification::WindowObserved {
                window,
                rect,
                monitor: MonitorHandle::new(1),
                dragged_at: None,
                read_started_at: pre_deadline,
            },
            pre_deadline,
        );
        let has_minimization_or_movement = changes.iter().any(|change| {
            matches!(
                change,
                WindowChange::Minimized(_) | WindowChange::Movement { .. }
            )
        });
        assert!(
            !has_minimization_or_movement,
            "suppressed non-drag window observed must not produce minimization or restoration"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn suppressed_movement_observed_with_minimized_evidence_produces_no_transition() {
    bounded(async {
        let mut owner = OwnerFixture::new(vec![display(1, "primary", AREA)]).await;
        let id = owner.admit().await;
        owner.windows.show_cmd(id, ShowCmd::Minimize).unwrap();

        let deadline = owner.compositor.records[&id]
            .geometry_reports_suppressed_until
            .expect("suppression deadline must exist");
        let pre_deadline = deadline - Duration::from_millis(100);

        let observation = MovementObservation {
            id,
            read_started_at: pre_deadline,
            rect: None,
            monitor: None,
            minimized: Some(true),
        };
        let changes = owner.reconcile_at(
            WindowNotification::ImmediateMovementObserved(observation),
            pre_deadline,
        );
        assert!(
            changes.is_empty(),
            "suppressed movement observed must not produce minimization"
        );
    })
    .await;
}
