use crate::action::{Action, FocusTarget};
use crate::config::LogLevel;
use crate::platform::keymap::{KeymapPublisher, KeymapView};
use crate::platform::overlay_scene::OverlayScene;
use crate::platform::startup::OwnerStop;
use crate::platform::windows::dispatcher::Dispatcher;
use crate::platform::windows::dome::platform_operations;
use crate::platform::windows::overlays::scene::RenderInputs;
use crate::platform::windows::win32::MonitorInfo;
use crate::platform::windows::win32::{DesktopShellCommand, DesktopShellHandle};
use crate::platform::windows::window_server::WindowServer as WindowServerTrait;
use crate::platform::windows::window_server::compositor::Compositor;
use crate::platform::windows::window_server::events::NativeEvent;
use crate::platform::windows::window_server::native_registry::NativeWindowRegistry;
use crate::platform::windows::window_server::tests::model::SimulatedWindowServer;
use crate::platform::windows::window_server::{
    NativeWindowServer, NativeWindowState, PlacementObservation, ShowCmd, WindowMetadata,
    WindowNotification, WindowObservation,
};
use dome_core::{Dome, FractionalLength, LimitObservation, Physical, PixelRect, WindowHandle};
use futures::{FutureExt, StreamExt};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

mod actions;
mod admission;
mod fullscreen;
mod monitors;
mod movement;
mod presentation;
mod protocol;
mod shutdown;
mod topology;

const AREA: PixelRect<Physical> = PixelRect::new(0, 0, 1600, 1000);
const INITIAL: PixelRect<Physical> = PixelRect::new(90, 70, 300, 240);

struct ApplicationFixture {
    sources: tokio::task::JoinHandle<()>,
    _stop_sender: tokio::sync::watch::Sender<bool>,
    window_server: Rc<NativeWindowServer>,
    windows: Rc<SimulatedWindowServer>,
    core_handle: dome_core::CoreHandle<dome_core::Physical>,
    notifications: mpsc::UnboundedSender<WindowNotification>,
    display_events: crate::platform::windows::events::EventSender<
        crate::platform::windows::win32::DisplayEvent,
    >,
    directory: tempfile::TempDir,
    requested_log_levels: Rc<RefCell<Vec<LogLevel>>>,
    requested_start_at_login: Rc<RefCell<Vec<bool>>>,
    ipc_update_receiver:
        Option<futures::stream::BoxStream<'static, dome_core::DomeUpdate<Physical>>>,
    ipc_core_handle: dome_core::CoreHandle<dome_core::Physical>,
    desktop_shell_receiver: futures::stream::BoxStream<'static, dome_core::DomeUpdate<Physical>>,
    presentation_receiver: mpsc::UnboundedReceiver<DesktopShellCommand>,
    scene: OverlayScene<Physical>,
}

impl ApplicationFixture {
    async fn new(configuration: &str, layouts: &str) -> Self {
        Self::with_monitors(
            configuration,
            layouts,
            vec![display(1, "primary", AREA, 1.0)],
            dome_core::MonitorHandle::new(1),
        )
        .await
    }

    async fn with_monitors(
        configuration: &str,
        layouts: &str,
        monitors: Vec<MonitorInfo>,
        primary: dome_core::MonitorHandle,
    ) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("config.lua");
        let layout_path = directory.path().join("layout.lua");
        std::fs::write(&config_path, configuration).unwrap();
        std::fs::write(&layout_path, layouts).unwrap();
        let dispatcher = Arc::new(Dispatcher::new());
        let (notifications, observations) = mpsc::unbounded_channel();
        let windows = Rc::new(SimulatedWindowServer::new());
        let (presentation_sender, presentation_receiver) = mpsc::unbounded_channel();
        let reported: Vec<dome_core::ReportedMonitor<Physical>> =
            monitors.iter().map(Into::into).collect();
        let stop_sender = tokio::sync::watch::Sender::new(false);
        let window_server = Rc::new_cyclic(|owner| NativeWindowServer {
            dispatcher: dispatcher.clone(),
            events: RefCell::new(
                crate::platform::windows::window_server::timers::NativeEventState::new(),
            ),
            registry: Rc::new(RefCell::new(NativeWindowRegistry::new())),
            source: windows.clone(),
            notifications: notifications.clone(),
            owner: owner.clone(),
        });

        let (bg_commands, _bg_receiver) = crate::platform::windows::events::EventSender::channel();
        let (keymaps, _updates) = std::sync::mpsc::channel();
        let requested_log_levels = Rc::new(RefCell::new(Vec::new()));
        let requested_start_at_login = Rc::new(RefCell::new(Vec::new()));
        let mut effects = application_platform_operations(
            dispatcher.clone(),
            bg_commands,
            requested_log_levels.clone(),
            requested_start_at_login.clone(),
        );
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
        let (mut core, core_handle) = Dome::<Physical>::new(
            config_path.to_str().unwrap().to_owned(),
            layout_path.to_str().unwrap().to_owned(),
            reported,
            primary,
            effects,
            Box::new(KeymapPublisher::new(KeymapView::new(), keymaps)),
        )
        .await
        .unwrap();
        let compositor_receiver = core.subscribe();
        let desktop_shell_receiver = core.subscribe().boxed();
        let ipc_receiver = core.subscribe().boxed();
        let ipc_core_handle = core_handle.clone();
        let compositor_server = window_server.clone();
        let compositor_stop = OwnerStop {
            requested: stop_sender.subscribe(),
        };
        let fixture_core_handle = core_handle.clone();
        let (display_event_sender, display_event_receiver) =
            crate::platform::windows::events::EventSender::channel();
        let (bg_shutdown, _bg_shutdown_recv) =
            crate::platform::windows::events::EventSender::channel();
        let mut compositor = Compositor::new(
            (compositor_server, observations),
            Box::pin(compositor_receiver),
            display_event_receiver,
            core_handle,
            DesktopShellHandle::from_sender(presentation_sender),
            bg_shutdown,
            compositor_stop,
        );
        let stop_core = fixture_core_handle.clone();
        let sources = tokio::task::spawn_local(async move {
            futures::join!(core.run(), async {
                compositor
                    .run_with_sources(async { Ok(()) }, async { Ok(()) })
                    .await
                    .unwrap();
                stop_core.request_stop();
            },);
        });
        let mut fixture = Self {
            window_server,
            windows,
            core_handle: fixture_core_handle,
            notifications,
            display_events: display_event_sender,
            sources,
            _stop_sender: stop_sender,
            directory,
            requested_log_levels,
            requested_start_at_login,
            ipc_update_receiver: Some(ipc_receiver),
            ipc_core_handle,
            desktop_shell_receiver,
            presentation_receiver,
            scene: OverlayScene::new(),
        };
        fixture.tick().await;
        fixture
    }

    async fn basic() -> Self {
        Self::new("return { border_size = 0 }", "return {}").await
    }

    /// Samples owner outputs without acknowledging queued work.
    async fn tick(&mut self) -> RenderInputs {
        loop {
            self.window_server.consume_elapsed_events();
            tokio::select! {
                update = self.desktop_shell_receiver.next() => {
                    self.scene.replace_logical_state(update.expect("DesktopShell publication").state);
                }
                command = self.presentation_receiver.recv() => {
                    self.presentation(command.expect("native presentation"));
                }
            }
            assert!(!self.sources.is_finished(), "application owners stopped");
            while let Some(Some(update)) = self.desktop_shell_receiver.next().now_or_never() {
                self.scene.replace_logical_state(update.state);
            }
            while let Ok(command) = self.presentation_receiver.try_recv() {
                self.presentation(command);
            }
            if let Some(inputs) =
                crate::platform::windows::overlays::scene::render_inputs(&self.scene)
            {
                return inputs;
            }
        }
    }

    fn presentation(&mut self, command: DesktopShellCommand) {
        match command {
            DesktopShellCommand::NativePresentation(update) => {
                self.scene.update_native_appearance(update)
            }
            _ => panic!("unexpected desktop shell command"),
        }
    }

    async fn wait_for(
        &mut self,
        effect: &str,
        mut observed: impl FnMut(&Self, &RenderInputs) -> bool,
    ) -> RenderInputs {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(inputs) =
                    crate::platform::windows::overlays::scene::render_inputs(&self.scene)
                    && observed(self, &inputs)
                {
                    return inputs;
                }
                self.tick().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("did not observe {effect}"))
    }

    async fn wait_for_frame(
        &mut self,
        id: WindowHandle,
        frame: PixelRect<Physical>,
    ) -> RenderInputs {
        self.wait_for("native window frame", |application, _| {
            application.windows.frame(id) == frame
        })
        .await
    }

    async fn notify(&mut self, notification: WindowNotification) -> RenderInputs {
        if let WindowNotification::WindowObserved { window, .. } = &notification {
            self.window_server
                .registry()
                .borrow_mut()
                .register(window.id);
        }
        self.notifications.send(notification).unwrap();
        self.tick().await
    }

    async fn action(&mut self, action: Action) -> RenderInputs {
        self.core_handle
            .handle_action_with_completion(action)
            .await
            .expect("Core action completion");
        self.tick().await
    }

    async fn admit(
        &mut self,
        (window, rect): (WindowObservation, PixelRect<Physical>),
    ) -> RenderInputs {
        self.window_server
            .registry()
            .borrow_mut()
            .register(window.id);
        self.notify(WindowNotification::WindowObserved {
            window,
            rect,
            monitor: dome_core::MonitorHandle::new(1),
            dragged_at: None,
            read_started_at: Instant::now(),
        })
        .await
    }

    async fn window(&mut self, title: &str) -> WindowHandle {
        let id = self.windows.spawn(INITIAL);
        self.admit(observation(id, title, INITIAL)).await;
        self.wait_for_admission(id).await;
        id
    }

    async fn wait_for_admission(&mut self, id: WindowHandle) -> RenderInputs {
        self.wait_for(
            "admitted window placement and presentation",
            |application, inputs| {
                application
                    .scene
                    .logical()
                    .unwrap()
                    .windows
                    .contains_key(&id)
                    && inputs.overlays.retained_borders.contains(&id)
                    && inputs.reported_frames.contains_key(&id)
                    && application.windows.frame(id) == tiling_frame(application, id)
            },
        )
        .await
    }

    async fn wait_for_removal(&mut self, id: WindowHandle) -> RenderInputs {
        self.wait_for(
            "window retirement and presentation removal",
            |application, inputs| {
                !application
                    .scene
                    .logical()
                    .unwrap()
                    .windows
                    .contains_key(&id)
                    && !application.window_server.contains_window(id)
                    && !inputs.overlays.retained_borders.contains(&id)
                    && !inputs.reported_frames.contains_key(&id)
                    && !inputs.taskbar.contains_key(&id)
            },
        )
        .await
    }

    async fn placement(
        &mut self,
        id: WindowHandle,
        frame: PixelRect<Physical>,
        monitor: dome_core::MonitorHandle,
    ) -> RenderInputs {
        self.settle().await;
        self.windows.external_move(id, frame);
        self.windows.set_monitor(id, monitor);
        self.native_event(NativeEvent::LocationChanged {
            hwnd_id: id,
            observed_at: Instant::now(),
        })
        .await;
        elapse_native_time(Duration::from_millis(110)).await;
        self.tick().await
    }

    async fn native_event(&mut self, event: NativeEvent) -> RenderInputs {
        self.window_server.consume_event(event);
        self.tick().await
    }

    async fn settle(&mut self) -> RenderInputs {
        elapse_native_time(Duration::from_millis(220)).await;
        self.tick().await
    }

    async fn focus(&mut self, id: WindowHandle) -> RenderInputs {
        self.notify(WindowNotification::FocusChanged(
            id,
            dome_core::core_handle::FocusTrace::new("synthetic_observation", None),
        ))
        .await
    }

    async fn workspace(&mut self, name: &str) -> RenderInputs {
        self.action(workspace_action(name)).await;
        self.wait_for("focused workspace publication", |_, inputs| {
            inputs
                .workspaces
                .iter()
                .any(|workspace| workspace.name == name && workspace.is_focused)
        })
        .await
    }

    async fn minimize(&mut self, id: WindowHandle) {
        self.windows
            .show_cmd(
                id,
                crate::platform::windows::window_server::ShowCmd::Minimize,
            )
            .unwrap();
        self.notify(WindowNotification::WindowMinimized {
            window_id: id,
            observed_at: Instant::now(),
        })
        .await;
        self.wait_for(
            "logically minimized window publication",
            |application, _| {
                application.scene.logical().is_some_and(|logical| {
                    logical
                        .windows
                        .get(&id)
                        .is_some_and(|window| window.minimized)
                })
            },
        )
        .await;
    }

    async fn monitors(&mut self, monitors: Vec<MonitorInfo>) -> RenderInputs {
        let reported: Vec<dome_core::ReportedMonitor<Physical>> =
            monitors.iter().map(Into::into).collect();
        let previous_requests = self.windows.constraint_requests.borrow().len();
        *self.windows.configured_monitors.borrow_mut() = monitors;
        self.display_events
            .send(crate::platform::windows::win32::DisplayEvent::DisplayChanged)
            .unwrap();
        if reported.is_empty() {
            return self.tick().await;
        }
        self.wait_for(
            "reported topology and constraint refresh",
            |application, _| {
                application.windows.constraint_requests.borrow().len() > previous_requests
                    && application.scene.logical().is_some_and(|logical| {
                        logical.monitors.len() == reported.len()
                            && reported.iter().all(|report| {
                                logical.monitors.iter().any(|monitor| {
                                    monitor.handle == report.handle
                                        && monitor.device_name == report.device_name
                                        && monitor.system_work_area == report.work_area
                                        && monitor.scale == report.scale
                                })
                            })
                    })
            },
        )
        .await
    }
}

impl Drop for ApplicationFixture {
    fn drop(&mut self) {
        self.sources.abort();
    }
}

/// Elapses both real time and paused Tokio time.
async fn elapse_native_time(duration: Duration) {
    std::thread::sleep(duration);
    tokio::time::advance(duration).await;
}

async fn bounded(future: impl std::future::Future<Output = ()>) {
    tokio::time::timeout(
        Duration::from_secs(10),
        tokio::task::LocalSet::new().run_until(future),
    )
    .await
    .expect("application test timed out");
}

fn tiling_frame(application: &ApplicationFixture, id: WindowHandle) -> PixelRect<Physical> {
    let state = application.scene.logical().expect("Core publication");
    for workspace in &state.workspaces {
        if !state
            .monitors
            .iter()
            .any(|monitor| monitor.active_workspace == workspace.id)
        {
            continue;
        }
        for (window, entry) in &workspace.layout {
            if *window != id {
                continue;
            }
            return match entry {
                dome_core::WorkspaceEntry::Tiling { rectangle, .. }
                | dome_core::WorkspaceEntry::Fullscreen { rectangle, .. } => *rectangle,
                dome_core::WorkspaceEntry::Float { .. } => {
                    application
                        .scene
                        .native_appearance(&id)
                        .expect("native float appearance")
                        .actual_frame
                }
            };
        }
    }
    panic!("window {id} has no visible placement");
}

fn display(index: isize, name: &str, work_area: PixelRect<Physical>, scale: f64) -> MonitorInfo {
    MonitorInfo {
        handle: dome_core::MonitorHandle::new(index),
        name: name.to_string(),
        gdi_device: format!(r"\\.\DISPLAY{index}"),
        bounds: work_area.to_dimension(),
        work_area,
        scale: Some(scale),
        is_primary: index == 1,
    }
}

fn observation(
    id: WindowHandle,
    title: &str,
    rect: PixelRect<Physical>,
) -> (WindowObservation, PixelRect<Physical>) {
    (
        WindowObservation {
            id,
            pid: 1234,
            state: NativeWindowState {
                visible: true,
                minimized: false,
                cloaked: false,
                is_root: true,
                style: 0,
                extended_style: 0,
            },
            metadata: WindowMetadata {
                title: Some(title.to_string()),
                process: "test.exe".to_string(),
                process_path: None,
                class: None,
                aumid: None,
                app_name: None,
            },
            corner_radius: FractionalLength::ZERO,
            constraints: LimitObservation::default(),
        },
        rect,
    )
}

fn workspace_action(name: &str) -> Action {
    Action::Focus {
        target: FocusTarget::Workspace {
            name: name.to_owned(),
            monitor: None,
        },
    }
}

pub(in crate::platform::windows) async fn menu_selection_changes_workspace(
    select: impl FnOnce(&[crate::action::WorkspaceInfo], Rc<dyn Fn(Action)>),
) {
    bounded(async {
        let secondary = PixelRect::new(1600, 0, 1200, 900);
        let mut application = ApplicationFixture::with_monitors(
            "return { border_size = 0 }",
            "return {}",
            vec![
                display(1, "primary", AREA, 1.0),
                display(2, "secondary", secondary, 1.0),
            ],
            dome_core::MonitorHandle::new(1),
        )
        .await;
        application
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".into(),
                    monitor: Some("secondary".into()),
                },
            })
            .await;
        let id = application.window("secondary window").await;
        assert_eq!(application.windows.frame(id), secondary);
        application.workspace("away").await;
        application
            .action(Action::Focus {
                target: FocusTarget::Workspace {
                    name: "work".into(),
                    monitor: Some("primary".into()),
                },
            })
            .await;
        let before = crate::platform::windows::dome::layout::workspaces_from_published(
            application.scene.logical().unwrap(),
        );
        assert!(
            before
                .iter()
                .any(|row| row.name == "work" && row.monitor == "primary" && row.is_focused)
        );
        assert!(
            before
                .iter()
                .any(|row| row.name == "work" && row.monitor == "secondary" && !row.is_visible)
        );
        application
            .wait_for(
                "workspace relocation hides secondary window",
                |application, _| application.windows.frame(id) != secondary,
            )
            .await;
        assert_ne!(application.windows.frame(id), secondary);
        let core_handle = application.core_handle.clone();
        select(
            &before,
            Rc::new(move |action| core_handle.handle_action(action)),
        );
        application
            .wait_for(
                "menu selection restores secondary workspace and native window",
                |application, inputs| {
                    inputs.workspaces.iter().any(|workspace| {
                        workspace.name == "work"
                            && workspace.monitor == "secondary"
                            && workspace.is_focused
                            && workspace.is_visible
                    }) && application.windows.frame(id) == secondary
                },
            )
            .await;
        let after = crate::platform::windows::dome::layout::workspaces_from_published(
            application.scene.logical().unwrap(),
        );
        assert!(after.iter().any(|row| row.name == "work"
            && row.monitor == "secondary"
            && row.is_focused
            && row.is_visible));
        assert!(
            after
                .iter()
                .any(|row| row.name == "work" && row.monitor == "primary" && !row.is_focused)
        );
        assert_eq!(application.windows.frame(id), secondary);
    })
    .await;
}

fn application_platform_operations(
    dispatcher: Arc<Dispatcher>,
    commands: crate::platform::windows::events::EventSender<
        crate::platform::startup::BackgroundCommand,
    >,
    requested_log_levels: Rc<RefCell<Vec<LogLevel>>>,
    requested_start_at_login: Rc<RefCell<Vec<bool>>>,
) -> dome_core::PlatformOperations {
    let mut bindings = platform_operations(dispatcher, commands, Rc::new(NoReloadLogger));
    bindings.set_log_level = Box::new(move |level| {
        requested_log_levels.borrow_mut().push(level);
    });
    bindings.sync_login_item = Box::new(move |enabled| {
        requested_start_at_login.borrow_mut().push(enabled);
    });
    bindings
}

struct NoReloadLogger;
impl crate::logging::Logger for NoReloadLogger {
    fn set_level(&self, _: LogLevel) {}
}
