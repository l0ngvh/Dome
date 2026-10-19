use crate::platform::keymap::{KeymapPublisher, KeymapView};
use futures::{StreamExt, stream::BoxStream};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

use crate::config::watch::start_file_watcher;
use crate::config::{bootstrap::resolve_config_path, paths};
use crate::ipc;
use crate::logging::FileLogger;
use crate::platform::macos::appkit::load_icon;
use crate::platform::macos::appkit::{
    AppDelegate, DesktopShellHandle, DisplayObserver, NativeApplicationServices,
};
use crate::platform::macos::dispatcher::Dispatcher;
use crate::platform::macos::overlays::{CaptureHandle, NativeCaptures, NativeOverlays};
use crate::platform::macos::window_server::{Compositor, NativeWindowServer};
use crate::platform::macos::{
    EventSender, accessibility, appkit::MonitorInfo, keyboard, login_item,
};

use crate::platform::macos::dome;
use crate::platform::macos::dome::platform_operations;
use crate::platform::startup::{BackgroundThreads, stop_requested};

use crate::platform::startup::BackgroundCommand;

mod signals;

const STATUS_BAR_ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../resources/macos/status_bar_icon.png"
));

pub(crate) fn run_app(
    config_path: Option<String>,
    layout_path: Option<String>,
) -> anyhow::Result<()> {
    if let Some(application) = Application::new(config_path, layout_path)? {
        application.run()?;
    }
    Ok(())
}

type CoreClients = (
    dome_core::CoreHandle<dome_core::Logical>,
    BoxStream<'static, dome_core::DomeUpdate<dome_core::Logical>>,
    BoxStream<'static, dome_core::DomeUpdate<dome_core::Logical>>,
    BoxStream<'static, dome_core::DomeUpdate<dome_core::Logical>>,
);

struct Application {
    native: Option<objc2::rc::Retained<AppDelegate>>,
    threads: BackgroundThreads,
}

impl Application {
    fn new(
        config_path: Option<String>,
        layout_path: Option<String>,
    ) -> anyhow::Result<Option<Self>> {
        Ok(
            start_application(config_path, layout_path)?.map(|(native, threads)| Self {
                native: Some(native),
                threads,
            }),
        )
    }

    fn run(mut self) -> anyhow::Result<()> {
        self.native.as_ref().expect("native loop installed").run();
        self.finish(Ok(()))
    }

    fn finish(&mut self, result: anyhow::Result<()>) -> anyhow::Result<()> {
        stop_application(&mut self.native, &mut self.threads, result)
    }
}

impl Drop for Application {
    fn drop(&mut self) {
        if let Err(error) = self.finish(Ok(())) {
            tracing::error!(%error, "Application cleanup failed");
        }
    }
}

fn start_application(
    config_path: Option<String>,
    layout_path: Option<String>,
) -> anyhow::Result<Option<(objc2::rc::Retained<AppDelegate>, BackgroundThreads)>> {
    let logger = FileLogger::init();

    let config_path = resolve_config_path(config_path);

    let layout_path = layout_path.unwrap_or_else(|| {
        paths::layout_default_path(std::path::Path::new(&config_path))
            .to_string_lossy()
            .into_owned()
    });

    let bundle_path = login_item::detect_bundle_path();

    let (background, background_commands) = EventSender::channel();
    let failure_sender = background.clone();
    std::panic::set_hook(Box::new(move |panic_info| {
        let backtrace = backtrace::Backtrace::new();
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");
        tracing::error!(
            thread = %thread_name,
            panic = %panic_info,
            backtrace = ?backtrace,
            "Application panicked"
        );
        if let Err(error) = failure_sender.send(BackgroundCommand::Panicked) {
            tracing::debug!(%error, "Background panic receiver closed");
        }
    }));

    if !accessibility::ensure_permissions() {
        return Ok(None);
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let graphics = runtime.block_on(crate::platform::macos::overlays::prepare_wgpu_context())?;
    let (display_sender, display_events) = EventSender::channel();
    let (capture_sender, capture_requests) = EventSender::channel();
    let capture_handle = CaptureHandle::new(capture_sender);
    let (native_sender, native_events) = EventSender::channel();
    let (desktop_shell, transport) = AppDelegate::command_channel();
    let display_observer = DisplayObserver::new(display_sender);
    let monitors = DisplayObserver::get_all_monitors()?;
    let initial_monitor_count = monitors.len();
    let is_suspended = Arc::new(AtomicBool::new(false));
    let mut threads = BackgroundThreads::new();
    start_stop_wake(
        &mut threads,
        background_commands,
        desktop_shell.clone(),
        background.clone(),
    )?;
    let (core_handle, desktop_shell_receiver, compositor_updates, ipc_receiver) = {
        let background = background.clone();
        let event_tap_suspended = is_suspended.clone();
        let keyboard_native_sender = native_sender.clone();
        let (clients, initialized) = mpsc::channel::<CoreClients>();
        let mut stop = threads.stop.subscribe();
        let core_ready = threads.readiness("dome");
        threads.spawn_core(move || {
            let local = tokio::task::LocalSet::new();
            let result = runtime.block_on(local.run_until(async move {
                let initializing = async {
                    let mut monitors: Vec<MonitorInfo> =
                        monitors.into_iter().map(Into::into).collect();
                    anyhow::ensure!(!monitors.is_empty(), "No monitors detected");
                    monitors.sort_by_key(|monitor| monitor.display_id);
                    let primary_monitor = monitors
                        .iter()
                        .find(|monitor| monitor.is_primary)
                        .unwrap_or(&monitors[0]);
                    let primary =
                        dome_core::MonitorHandle::new(primary_monitor.display_id as isize);
                    let reported = monitors.iter().map(Into::into).collect();
                    let dispatcher = Arc::new(Dispatcher::new());
                    let operations = platform_operations(
                        dispatcher,
                        background.clone(),
                        Rc::new(logger),
                        bundle_path,
                    );
                    let (keymap_sender, keymap_receiver) = mpsc::channel::<tracing::instrument::Instrumented<KeymapView>>();
                    let keymap = KeymapPublisher::new(KeymapView::new(), keymap_sender);
                    let (mut core, core_handle) = dome_core::Dome::<dome_core::Logical>::new(
                        config_path.clone(),
                        layout_path,
                        reported,
                        primary,
                        operations,
                        Box::new(keymap),
                    )
                    .await?;
                    let desktop_shell = core.subscribe().boxed();
                    let compositor = core.subscribe().boxed();
                    let ipc = core.subscribe().boxed();
                    clients
                        .send((core_handle.clone(), desktop_shell, compositor, ipc))
                        .map_err(|_| anyhow::anyhow!("Native startup receiver closed"))?;
                    let keyboard = keyboard::start_event_tap(
                        keymap_receiver,
                        event_tap_suspended,
                        core_handle.clone(),
                        keyboard_native_sender,
                        background,
                    )
                    .await?;
                    let watcher_handle = core_handle.clone();
                    let watcher = start_file_watcher(&config_path, move || watcher_handle.reload())
                        .inspect_err(
                            |error| tracing::warn!(%error, "Failed to setup config watcher"),
                        )
                        .ok();
                    Ok::<_, anyhow::Error>((core, core_handle, keyboard, watcher))
                };
                let (core, core_handle, _keyboard, _watcher) = tokio::select! {
                    biased;
                    () = stop_requested(&mut stop) => return Ok(()),
                    result = initializing => result?,
                };
                core_ready.send(())?;
                let running = core.run();
                tokio::pin!(running);
                tokio::select! {
                    biased;
                    () = stop_requested(&mut stop) => {
                        core_handle.request_stop();
                        running.await;
                    }
                    () = &mut running => {}
                }
                Ok(())
            }));
            drop(local);
            result
        })?;
        initialized
            .recv()
            .map_err(|_| anyhow::anyhow!("Core initialization failed"))?
    };
    let ipc_stop = threads.stop.subscribe();
    let ipc_ready = threads.readiness("dome-ipc");
    let ipc_core_handle = core_handle.clone();
    threads.spawn("dome-ipc", move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async move {
            if *ipc_stop.borrow() {
                return Ok(());
            }
            let listener = ipc::bind_server()?;
            ipc_ready.send(())?;
            ipc::run_ipc(listener, ipc_receiver, ipc_core_handle, ipc_stop).await;
            Ok(())
        })
    })?;
    // A launch that finds Dome already running fails to bind, so waiting here
    // stops it before the compositor can move any window.
    if let Err(error) = threads.wait_ready() {
        stop_application(&mut None, &mut threads, Err(error))?;
    }
    let overlays = NativeOverlays::new(Rc::new(graphics), capture_handle, core_handle.clone());
    let native = AppDelegate::new(
        transport,
        load_icon(STATUS_BAR_ICON_PNG)?,
        core_handle.clone(),
        overlays,
        desktop_shell_receiver,
        display_observer,
        native_sender.clone(),
        threads.stop.clone(),
    )?;
    let mut native = Some(native);
    let result = {
        let threads = &mut threads;
        (move || {
            let compositor_stop = threads.stop.subscribe();
            let compositor_shell = desktop_shell.clone();
            let compositor_ready = threads.readiness("dome-compositor");
            threads.spawn("dome-compositor", move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let local = tokio::task::LocalSet::new();
                runtime.block_on(local.run_until(async move {
                    let dispatcher = Arc::new(Dispatcher::new());
                    let native_services = NativeApplicationServices::new(dispatcher.clone());
                    let (window_server, mut notifications) = NativeWindowServer::new(
                        is_suspended,
                        Box::new(native_services),
                        native_sender,
                        native_events,
                    );
                    let mut compositor = Compositor::new(
                        window_server.clone(),
                        compositor_updates,
                        core_handle,
                        display_events,
                        compositor_shell,
                        initial_monitor_count,
                    );
                    dome::compositor::run_compositor(
                        &mut compositor,
                        &mut notifications,
                        window_server.install_sources(),
                        compositor_ready,
                        compositor_stop,
                    )
                    .await
                }))
            })?;

            let capture_stop = threads.stop.clone();
            let capture_ready = threads.readiness("dome-capture");
            threads.spawn("dome-capture", move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let local = tokio::task::LocalSet::new();
                runtime.block_on(local.run_until(async move {
                    let captures = Rc::new(NativeCaptures::new());
                    capture_ready.send(())?;
                    crate::platform::macos::overlays::run_captures(
                        capture_requests,
                        captures,
                        capture_stop,
                        move |target, surface| desktop_shell.deliver_frame(target, surface),
                    )
                    .await
                }))
            })?;

            threads.wait_ready()
        })()
    };
    if let Err(error) = result {
        stop_application(&mut native, &mut threads, Err(error))?;
    }
    Ok(Some((native.expect("native loop installed"), threads)))
}

fn stop_application(
    native: &mut Option<objc2::rc::Retained<AppDelegate>>,
    threads: &mut BackgroundThreads,
    result: anyhow::Result<()>,
) -> anyhow::Result<()> {
    threads.request_stop();
    let mut failures = Vec::new();
    if let Err(error) = result {
        failures.push(format!("{error:#}"));
    }
    if let Some(native) = native.as_ref() {
        native.stop();
        if let Err(error) = threads.join_independent(|| native.pump_cleanup()) {
            failures.push(format!("{error:#}"));
        }
    }
    native.take();
    if let Err(error) = threads.join() {
        failures.push(format!("{error:#}"));
    }
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

fn start_stop_wake(
    threads: &mut BackgroundThreads,
    background_commands: tokio::sync::mpsc::UnboundedReceiver<
        tracing::instrument::Instrumented<BackgroundCommand>,
    >,
    desktop_shell: DesktopShellHandle,
    background: EventSender<BackgroundCommand>,
) -> anyhow::Result<()> {
    let stop_sender = threads.stop.clone();
    let wake_shell = desktop_shell.clone();
    let signal_commands = background.clone();
    let wake_ready = threads.readiness("dome-stop-wake");
    threads.spawn("dome-stop-wake", move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            runtime.block_on(async {
                let signals = signals::StopSignals::new()?;
                wake_ready.send(())?;
                tokio::select! {
                    result = crate::platform::startup::wait_for_stop(background_commands, &stop_sender) => result,
                    () = signals.wait(signal_commands) => Ok(()),
                }
            })
        }));
        stop_sender.send_replace(true);
        wake_shell.stop();
        match result {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    })?;

    Ok(())
}
