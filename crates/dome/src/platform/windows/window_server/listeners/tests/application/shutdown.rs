use super::*;
use crate::platform::windows::window_server::native_window_record::NativeWindowRecord;

const RESTORED: PixelRect<Physical> = PixelRect::new(650, 380, 300, 240);

struct StartingCompositor {
    compositor: Compositor,
    core: tokio::task::JoinHandle<()>,
    windows: Rc<SimulatedWindowServer>,
    window: WindowHandle,
    stop_sender: tokio::sync::watch::Sender<bool>,
}

impl StartingCompositor {
    async fn new() -> Self {
        let (stop_sender, stop_receiver) = tokio::sync::watch::channel(false);
        let (notifications, observations) = mpsc::unbounded_channel();
        let windows = Rc::new(SimulatedWindowServer::new());
        let window = windows.spawn(INITIAL);
        let window_server = Rc::new_cyclic(|owner| NativeWindowServer {
            dispatcher: Arc::new(Dispatcher::new()),
            events: RefCell::new(
                crate::platform::windows::window_server::timers::NativeEventState::new(),
            ),
            registry: Rc::new(RefCell::new(NativeWindowRegistry::new())),
            source: windows.clone(),
            notifications,
            owner: owner.clone(),
        });
        window_server.registry().borrow_mut().register(window);
        let (_display_events, display_receiver) = mpsc::unbounded_channel();
        let (presentation, _presentation_receiver) = mpsc::unbounded_channel();
        let (background, _background_receiver) =
            crate::platform::windows::events::EventSender::channel();
        let (keymaps, _keymap_updates) = std::sync::mpsc::channel();
        let operations = dome_core::PlatformOperations {
            read_file: Box::new(|path| {
                let source = match path.as_str() {
                    "startup-config.lua" => "return { border_size = 0 }",
                    "startup-layout.lua" => "return {}",
                    _ => panic!("unexpected startup path"),
                };
                Box::pin(async move { Ok(source.to_owned()) })
            }),
            save_layout: Box::new(|_, _| panic!("no layout writes")),
            execute: Box::new(|_, _| panic!("no commands")),
            launch_completion: Box::new(|_, _| panic!("no launch")),
            set_log_level: Box::new(|_| {}),
            sync_login_item: Box::new(|_| {}),
            exit: Box::new(|| panic!("no exit")),
        };
        let (mut core, core_handle) = Dome::<Physical>::new(
            "startup-config.lua".to_owned(),
            "startup-layout.lua".to_owned(),
            vec![(&display(1, "primary", AREA, 1.0)).into()],
            dome_core::MonitorHandle::new(1),
            operations,
            Box::new(KeymapPublisher::new(KeymapView::new(), keymaps)),
        )
        .await
        .unwrap();
        let mut update_receiver = core.subscribe();
        let core = tokio::task::spawn_local(core.run());
        core_handle.insert_window(
            window,
            Box::new(observation(window, "starting", INITIAL).0.metadata),
            INITIAL,
            FractionalLength::ZERO,
            false,
        );
        core_handle
            .handle_action_with_completion(Action::Toggle {
                target: crate::action::ToggleTarget::Float,
            })
            .await
            .unwrap();
        let logical = loop {
            let state = update_receiver
                .next()
                .await
                .expect("Core publication")
                .state;
            if state
                .windows
                .get(&window)
                .is_some_and(|window| window.display_mode == dome_core::DisplayMode::Float)
            {
                break state;
            }
        };
        let mut compositor = Compositor::new(
            (window_server, observations),
            Box::pin(update_receiver),
            display_receiver,
            core_handle,
            DesktopShellHandle::from_sender(presentation),
            background,
            OwnerStop {
                requested: stop_receiver,
            },
        );
        compositor.logical = Some(logical);
        compositor.records.insert(
            window,
            NativeWindowRecord::new(INITIAL, FractionalLength::ZERO),
        );
        Self {
            compositor,
            core,
            windows,
            window,
            stop_sender,
        }
    }

    fn assert_restored(&self) {
        assert_eq!(
            self.windows.take_submissions(),
            vec![(Some(self.window), "place")],
        );
        assert_eq!(self.windows.frame(self.window), RESTORED);
    }
}

impl Drop for StartingCompositor {
    fn drop(&mut self) {
        self.core.abort();
    }
}

#[test]
fn startup_waits_for_sources_and_reports_required_source_failure() {
    for fail in [false, true] {
        let mut owners = crate::platform::startup::OwnerThreads::new();
        let ready = owners.readiness("compositor");
        let (release, initialization) = tokio::sync::oneshot::channel();
        let (entered, entry) = std::sync::mpsc::channel();
        owners
            .spawn("compositor", move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(tokio::task::LocalSet::new().run_until(async move {
                    let mut starting = StartingCompositor::new().await;
                    let owner_stop = ready.processing_started();
                    let stop_sender = starting.stop_sender.clone();
                    let stopping = tokio::task::spawn_local(async move {
                        if !owner_stop.await {
                            stop_sender.send_replace(true);
                        }
                    });
                    let result = starting
                        .compositor
                        .run_with_sources(
                            async move {
                                entered.send(()).unwrap();
                                initialization.await?;
                                anyhow::ensure!(!fail, "required source failed");
                                Ok(())
                            },
                            ready.wait_for_run(),
                        )
                        .await;
                    stopping.abort();
                    starting.assert_restored();
                    result
                }))
            })
            .unwrap();
        let (reported, report) = std::sync::mpsc::channel();
        let (finish, finishing) = std::sync::mpsc::channel();
        let coordinator = std::thread::spawn(move || {
            let result = owners.wait_ready();
            reported.send(result.is_ok()).unwrap();
            finishing.recv().unwrap();
            owners.request_stop();
            owners.join()
        });
        let timeout = std::time::Duration::from_secs(2);
        entry.recv_timeout(timeout).unwrap();
        assert!(
            report
                .recv_timeout(std::time::Duration::from_millis(30))
                .is_err()
        );
        release.send(()).unwrap();
        assert_eq!(report.recv_timeout(timeout).unwrap(), !fail);
        finish.send(()).unwrap();
        let result = coordinator.join().unwrap();
        if fail {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("required source failed")
            );
        } else {
            result.unwrap();
        }
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_restores_windows_after_source_startup() {
    bounded(async {
        let mut starting = StartingCompositor::new().await;
        let (entered, entry) = tokio::sync::oneshot::channel();
        let (result, ()) = futures::join!(
            starting.compositor.run_with_sources(
                async {
                    entered.send(()).unwrap();
                    Ok(())
                },
                async { Ok(()) }
            ),
            async {
                entry.await.unwrap();
                starting.stop_sender.send_replace(true);
            },
        );
        result.unwrap();
        starting.assert_restored();
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_restores_windows_when_source_startup_is_pending() {
    bounded(async {
        let mut starting = StartingCompositor::new().await;
        let (entered, entry) = tokio::sync::oneshot::channel();
        let install_sources = async {
            entered.send(()).unwrap();
            std::future::pending::<anyhow::Result<()>>().await
        };
        let (result, ()) = futures::join!(
            starting
                .compositor
                .run_with_sources(install_sources, async { Ok(()) }),
            async {
                entry.await.unwrap();
                starting.stop_sender.send_replace(true);
            },
        );
        result.unwrap();
        starting.assert_restored();
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_restores_windows_when_stop_precedes_source_startup() {
    bounded(async {
        let mut starting = StartingCompositor::new().await;
        starting.stop_sender.send_replace(true);
        starting
            .compositor
            .run_with_sources(
                std::future::poll_fn(|_| -> std::task::Poll<anyhow::Result<()>> {
                    panic!("source startup must not be polled after stop")
                }),
                async { Ok(()) },
            )
            .await
            .unwrap();
        starting.assert_restored();
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_restores_windows_when_source_startup_fails() {
    bounded(async {
        let mut starting = StartingCompositor::new().await;
        let error = starting
            .compositor
            .run_with_sources(
                async { Err::<(), _>(anyhow::anyhow!("source startup failed")) },
                async { Ok(()) },
            )
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "source startup failed");
        starting.assert_restored();
    })
    .await;
}

async fn stopped(application: &mut ApplicationFixture) {
    (&mut application.sources)
        .await
        .expect("application owners stopped");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_restores_admitted_windows_centered_in_monitor_work_area() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        application.windows.take_submissions();

        application._stop_sender.send_replace(true);
        stopped(&mut application).await;

        let submissions = application.windows.take_submissions();
        assert_eq!(submissions.len(), 2);
        assert!(submissions.contains(&(Some(first), "place")));
        assert!(submissions.contains(&(Some(second), "place")));
        let first_frame = application.windows.frame(first);
        let second_frame = application.windows.frame(second);
        assert_eq!(
            first_frame.width(),
            AREA.width(),
            "tiled windows use their accepted placement dimensions"
        );
        assert!(
            first_frame.x().value() >= AREA.x().value(),
            "restored origin stays within monitor work area"
        );
        assert!(
            first_frame.y().value() >= AREA.y().value(),
            "restored origin stays within monitor work area"
        );
        assert_eq!(
            first_frame, second_frame,
            "both windows center at the same position with the same accepted dimensions"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_skips_logically_minimized_window() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let second = application.window("second").await;
        let _first_placed = application.windows.frame(first);
        application.minimize(first).await;
        application.wait_for_frame(second, AREA).await;
        application.windows.take_submissions();

        application._stop_sender.send_replace(true);
        stopped(&mut application).await;

        let submissions = application.windows.take_submissions();
        let first_submissions: Vec<_> = submissions
            .iter()
            .filter(|(id, _)| *id == Some(first))
            .collect();
        let second_submissions: Vec<_> = submissions
            .iter()
            .filter(|(id, _)| *id == Some(second))
            .collect();
        assert!(
            first_submissions.is_empty(),
            "logically minimized window receives no restoration: {first_submissions:?}"
        );
        assert!(
            !second_submissions.is_empty(),
            "non-minimized window receives restoration"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_excludes_core_rejected_native_only_records() {
    bounded(async {
        let mut application = ApplicationFixture::new(
            "return { border_size = 0, ignore = {{ app = 'Rejected' }} }",
            "return {}",
        )
        .await;
        let managed = application.window("managed").await;
        let rejected_id = application.windows.spawn(INITIAL);
        let (mut rejected, rect) = observation(rejected_id, "rejected", INITIAL);
        rejected.metadata.app_name = Some("Rejected".into());
        application.admit((rejected, rect)).await;
        assert!(
            !application
                .scene
                .logical()
                .unwrap()
                .windows
                .contains_key(&rejected_id),
            "rejected window should not be in Core"
        );
        application.windows.take_submissions();

        application._stop_sender.send_replace(true);
        stopped(&mut application).await;

        let submissions = application.windows.take_submissions();
        let rejected_submissions: Vec<_> = submissions
            .iter()
            .filter(|(id, _)| *id == Some(rejected_id))
            .collect();
        assert!(
            rejected_submissions.is_empty(),
            "Core-rejected window should receive no restoration: {rejected_submissions:?}"
        );
        let managed_submissions: Vec<_> = submissions
            .iter()
            .filter(|(id, _)| *id == Some(managed))
            .collect();
        assert!(
            !managed_submissions.is_empty(),
            "managed window should be restored"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_is_idempotent() {
    bounded(async {
        let mut starting = StartingCompositor::new().await;
        starting.stop_sender.send_replace(true);
        starting
            .compositor
            .run_with_sources(async { Ok(()) }, async { Ok(()) })
            .await
            .unwrap();
        starting.assert_restored();

        starting.compositor.shutdown();
        assert!(starting.windows.take_submissions().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_unminimizes_sticky_hide_by_minimizing_when_not_logically_minimized() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let id = application.window("window").await;
        application.tick().await;
        application.workspace("away").await;
        application
            .wait_for(
                "workspace hide reaches native window before shutdown",
                |application, _| {
                    application.windows.frame(id).x()
                        == crate::platform::windows::window_server::handle::OFFSCREEN_POS
                },
            )
            .await;

        application.windows.take_submissions();

        application._stop_sender.send_replace(true);
        stopped(&mut application).await;

        let submissions = application.windows.take_submissions();
        let place_count = submissions
            .iter()
            .filter(|(wid, op)| *wid == Some(id) && *op == "place")
            .count();
        assert!(
            place_count > 0,
            "positioned window should receive placement: {submissions:?}"
        );
        let frame = application.windows.frame(id);
        assert!(
            frame.x().value() >= AREA.x().value(),
            "restored origin stays within monitor work area"
        );
        assert!(
            frame.y().value() >= AREA.y().value(),
            "restored origin stays within monitor work area"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_skips_destroyed_window() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let first = application.window("first").await;
        let second = application.window("second").await;

        application
            .notify(WindowNotification::WindowRemoved(first))
            .await;
        application.wait_for_removal(first).await;
        application.wait_for_frame(second, AREA).await;
        application.windows.take_submissions();

        application._stop_sender.send_replace(true);
        stopped(&mut application).await;

        let submissions = application.windows.take_submissions();
        let first_submissions: Vec<_> = submissions
            .iter()
            .filter(|(id, _)| *id == Some(first))
            .collect();
        assert!(
            first_submissions.is_empty(),
            "destroyed window should receive no restoration: {first_submissions:?}"
        );
        let second_submissions: Vec<_> = submissions
            .iter()
            .filter(|(id, _)| *id == Some(second))
            .collect();
        assert!(
            !second_submissions.is_empty(),
            "surviving window should be restored"
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn shutdown_restores_oversized_window_at_monitor_origin() {
    bounded(async {
        let mut application = ApplicationFixture::basic().await;
        let oversized_frame: PixelRect<Physical> = PixelRect::new(50, 50, 3000, 2000);
        let id = application.windows.spawn(oversized_frame);
        application
            .admit(observation(id, "oversized", oversized_frame))
            .await;
        application
            .wait_for(
                "oversized admission publication and presentation",
                |application, inputs| {
                    application
                        .scene
                        .logical()
                        .unwrap()
                        .windows
                        .contains_key(&id)
                        && inputs.overlays.retained_borders.contains(&id)
                        && inputs
                            .reported_frames
                            .get(&id)
                            .is_some_and(|reported| reported.frame == oversized_frame)
                },
            )
            .await;
        application.windows.take_submissions();

        application._stop_sender.send_replace(true);
        stopped(&mut application).await;

        let frame = application.windows.frame(id);
        assert_eq!(
            frame.width(),
            oversized_frame.width(),
            "restoration preserves accepted dimensions even when oversized"
        );
        assert_eq!(
            frame.x(),
            AREA.x(),
            "oversized window gets monitor origin x for a reachable position"
        );
        assert_eq!(
            frame.y(),
            AREA.y(),
            "oversized window gets monitor origin y for a reachable position"
        );
    })
    .await;
}
