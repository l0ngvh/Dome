use crate::config::watch::start_file_watcher;
use crate::config::{bootstrap::resolve_config_path, paths};
use crate::ipc;
use crate::logging::FileLogger;
use crate::platform::keymap::{KeymapPublisher, KeymapView};
use crate::platform::windows::dispatcher::Dispatcher;
use crate::platform::windows::dome::{self, platform_operations};
use crate::platform::windows::events::{BackgroundCommand, EventSender};
use crate::platform::windows::win32::{
    self, DesktopShellHandle, MessageOnlyWindow, NativeTray, RunLoop, load_icon,
};
use crate::platform::windows::window_server::NativeWindowServer;
use crate::platform::windows::{keyboard, overlays};
use futures::{StreamExt, stream::BoxStream};

use std::rc::Rc;
use std::sync::{Arc, mpsc};

use crate::platform::startup::{OwnerStop, OwnerThreads};
use anyhow::Result;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    GetDpiAwarenessContextForProcess, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};

mod signals;

pub(crate) fn run_app(config_path: Option<String>, layout_path: Option<String>) -> Result<()> {
    Application::new(config_path, layout_path)?.run()
}

type CoreClients = (
    dome_core::CoreHandle<dome_core::Physical>,
    BoxStream<'static, dome_core::DomeUpdate<dome_core::Physical>>,
    BoxStream<'static, dome_core::DomeUpdate<dome_core::Physical>>,
    BoxStream<'static, dome_core::DomeUpdate<dome_core::Physical>>,
);

struct Application {
    owners: OwnerThreads,
    native: Option<Rc<RunLoop>>,
    _console_signals: Option<signals::ConsoleSignals>,
    _apartment: Apartment,
}

impl Application {
    fn new(config_path: Option<String>, layout_path: Option<String>) -> Result<Self> {
        let (native, owners, console_signals, apartment) =
            start_application(config_path, layout_path)?;
        Ok(Self {
            native: Some(native),
            owners,
            _console_signals: console_signals,
            _apartment: apartment,
        })
    }

    fn run(mut self) -> Result<()> {
        self.owners.start_processing();
        let result = self.native.as_ref().expect("native owner installed").run();
        self.finish(result)
    }

    fn finish(&mut self, result: Result<()>) -> Result<()> {
        finish_owners(
            &mut self.native,
            &mut self.owners,
            &mut self._console_signals,
            result,
        )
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
) -> Result<(
    Rc<RunLoop>,
    OwnerThreads,
    Option<signals::ConsoleSignals>,
    Apartment,
)> {
    ensure_per_monitor_v2_awareness()?;

    let apartment = Apartment::new()?;

    let logger = FileLogger::init();

    let config_path = resolve_config_path(config_path);

    let layout_path = layout_path.unwrap_or_else(|| {
        paths::layout_default_path(std::path::Path::new(&config_path))
            .to_string_lossy()
            .into_owned()
    });

    let (background, background_commands) = EventSender::channel();
    let panic_events = background.clone();
    std::panic::set_hook(Box::new(move |panic_info| {
        let backtrace = backtrace::Backtrace::new();
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");
        tracing::error!(
            thread = %thread_name,
            "Application panicked: {panic_info}. Backtrace: {backtrace:?}"
        );
        if let Err(error) = panic_events.send(BackgroundCommand::Panicked) {
            tracing::debug!(%error, "Background already stopped");
        }
    }));

    unsafe {
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let graphics = runtime.block_on(overlays::prepare_wgpu_components());
    let graphics = overlays::WgpuContext::new(graphics)?;
    let (display_sender, display_events) = EventSender::channel();
    let message_only_window = Rc::new(MessageOnlyWindow::new()?);
    let desktop_shell = message_only_window.handle();
    let monitors = win32::get_all_monitors()?;
    let dispatcher = Arc::new(Dispatcher::new());
    let mut owners = OwnerThreads::new();
    start_stop_wake(&mut owners, background_commands, desktop_shell.clone())?;
    let (core_handle, desktop_shell_receiver, compositor_updates, ipc_receiver) = {
        let background = background.clone();
        let dispatcher = dispatcher.clone();
        let (clients, initialized) = mpsc::channel::<CoreClients>();
        let mut stopped = OwnerStop {
            requested: owners.stop.subscribe(),
        };
        let core_ready = owners.readiness("dome");
        owners.spawn_core(move || {
            let local = tokio::task::LocalSet::new();
            let result = runtime.block_on(local.run_until(async move {
                let initializing = async {
                    let primary = monitors
                        .iter()
                        .min_by_key(|monitor| (!monitor.is_primary, monitor.handle))
                        .map(|monitor| monitor.handle)
                        .ok_or_else(|| anyhow::anyhow!("No monitors detected"))?;
                    let reported = monitors.iter().map(Into::into).collect();
                    let operations =
                        platform_operations(dispatcher, background.clone(), Rc::new(logger));
                    let (keymap_sender, keymap_receiver) = mpsc::channel::<KeymapView>();
                    let keymap = KeymapPublisher::new(KeymapView::new(), keymap_sender);
                    let (mut core, core_handle) = dome_core::Dome::<dome_core::Physical>::new(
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
                    let keyboard = keyboard::start_keyboard_hook(
                        keymap_receiver,
                        core_handle.clone(),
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
                let mut initialization_stop = stopped.clone();
                let (core, core_handle, _keyboard, _watcher) = tokio::select! {
                    biased;
                    () = initialization_stop.wait() => return Ok(()),
                    result = initializing => result?,
                };
                core_ready.wait_for_run().await?;
                let running = core.run();
                tokio::pin!(running);
                tokio::select! {
                    biased;
                    () = stopped.wait() => {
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
    let tray_core_handle = core_handle.clone();
    let tray_shutdown = desktop_shell.clone();
    let tray = Rc::new(NativeTray::new(
        load_icon(TRAY_ICON_RESOURCE_ID)?,
        Rc::new(move |action| {
            if matches!(action, crate::action::Action::Exit) {
                if let Err(error) = tray_shutdown.stop() {
                    tracing::warn!(%error, "Native stop rejected");
                }
            } else {
                tray_core_handle.handle_action(action);
            }
        }),
        display_sender.clone(),
        desktop_shell.clone(),
    )?);
    // Refresh display changes missed between the initial snapshot and notification registration.
    display_sender.send(win32::DisplayEvent::DisplayChanged)?;
    let mut console_signals = signals::ConsoleSignals::new(desktop_shell.clone())
        .inspect_err(|error| tracing::warn!(%error, "Failed to install console control handler"))
        .ok();
    let repaint_handle = desktop_shell.clone();
    let mut overlays = overlays::NativeOverlays::new(
        display_sender,
        core_handle.clone(),
        graphics,
        move |request| {
            if let Some(deadline) = tokio::time::Instant::now().checked_add(request.delay)
                && let Err(error) = repaint_handle.request_redraw(request.viewport_id, deadline)
            {
                tracing::debug!(%error, "Repaint receiver stopped");
            }
        },
    );
    overlays.ensure_sink()?;
    let (native_command_sender, native_commands) = tokio::sync::mpsc::unbounded_channel();
    let native = RunLoop::new(
        tray,
        desktop_shell.clone(),
        overlays,
        desktop_shell_receiver,
        native_commands,
        message_only_window,
        owners.stop.clone(),
    )?;
    let mut native = Some(native);
    let result = {
        let owners = &mut owners;
        (move || {
            let compositor_dispatcher = dispatcher.clone();
            let compositor_stop = OwnerStop {
                requested: owners.stop.subscribe(),
            };
            let compositor_background = background.clone();
            let compositor_stop_sender = owners.stop.clone();
            let ipc_core_handle = core_handle.clone();
            let compositor_ready = owners.readiness("dome-compositor");
            owners.spawn("dome-compositor", move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let local = tokio::task::LocalSet::new();
                runtime.block_on(local.run_until(async move {
                    let compositor_presentation =
                        DesktopShellHandle::from_sender(native_command_sender.clone());
                    let window_server = NativeWindowServer::new(
                        native_command_sender,
                        desktop_shell,
                        compositor_dispatcher,
                    );
                    let compositor = dome::compositor::Compositor::new(
                        window_server,
                        compositor_updates,
                        display_events,
                        core_handle,
                        compositor_presentation,
                        compositor_background,
                        compositor_stop,
                    );
                    let result = compositor.run(compositor_ready).await;
                    compositor_stop_sender.send_replace(true);
                    result
                }))
            })?;

            let ipc_stop = OwnerStop {
                requested: owners.stop.subscribe(),
            };
            let ipc_ready = owners.readiness("dome-ipc");
            owners.spawn("dome-ipc", move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async move {
                    if ipc_stop.is_stop_requested() {
                        return Ok(());
                    }
                    let listener = ipc::bind_server()?;
                    ipc_ready.wait_for_run().await?;
                    ipc::run_ipc(listener, ipc_receiver, ipc_core_handle, ipc_stop).await;
                    Ok(())
                })
            })?;

            owners.wait_ready()
        })()
    };
    if let Err(error) = result {
        finish_owners(&mut native, &mut owners, &mut console_signals, Err(error))?;
    }
    Ok((
        native.expect("native owner installed"),
        owners,
        console_signals,
        apartment,
    ))
}

fn finish_owners(
    native: &mut Option<Rc<RunLoop>>,
    owners: &mut OwnerThreads,
    console_signals: &mut Option<signals::ConsoleSignals>,
    result: Result<()>,
) -> Result<()> {
    owners.request_stop();
    let mut failures = Vec::new();
    if let Err(error) = result {
        failures.push(format!("{error:#}"));
    }
    if let Some(native) = native.as_ref() {
        native.stop();
        while !native.cleanup_complete() {
            if let Err(error) = native.run() {
                failures.push(format!("{error:#}"));
            }
        }
        if let Err(error) = owners.join_independent(|| {
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        }) {
            failures.push(format!("{error:#}"));
        }
    }
    console_signals.take();
    native.take();
    if let Err(error) = owners.join() {
        failures.push(format!("{error:#}"));
    }
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

fn start_stop_wake(
    owners: &mut OwnerThreads,
    background_commands: tokio::sync::mpsc::UnboundedReceiver<BackgroundCommand>,
    desktop_shell: DesktopShellHandle,
) -> anyhow::Result<()> {
    let stop_sender = owners.stop.clone();
    let wake_shell = desktop_shell.clone();
    let wake_ready = owners.readiness("dome-stop-wake");
    owners.spawn("dome-stop-wake", move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            wake_ready.complete()?;
            runtime.block_on(crate::platform::startup::wait_for_stop(
                background_commands,
                &stop_sender,
            ))
        }));
        stop_sender.send_replace(true);
        wake_shell.stop()?;
        match result {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    })?;

    Ok(())
}

struct Apartment(std::marker::PhantomData<Rc<()>>);

impl Apartment {
    fn new() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self(std::marker::PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// Must match the id in the resource script the build embeds.
const TRAY_ICON_RESOURCE_ID: u16 = 1;

/// Returns an error unless the process has Per-Monitor V2 DPI awareness.
/// Geometry and rendering require this awareness mode.
fn ensure_per_monitor_v2_awareness() -> anyhow::Result<()> {
    let result =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if result.is_ok() {
        return Ok(());
    }
    let err = result.unwrap_err();

    // These awareness-query APIs require Windows 10 1803 or later.
    let current_ctx = unsafe { GetDpiAwarenessContextForProcess(GetCurrentProcess()) };
    let is_pmv2 = unsafe {
        AreDpiAwarenessContextsEqual(current_ctx, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
    };
    if is_pmv2.as_bool() {
        tracing::info!(
            err = %err,
            "DPI awareness already PMv2 (likely manifest or compat shim); continuing"
        );
        return Ok(());
    }

    tracing::error!(
        err = %err,
        "Failed to set PMv2 DPI awareness; refusing to start because geometry would be wrong"
    );
    anyhow::bail!(
        "Process DPI awareness is not Per-Monitor V2. \
         Dome requires PMv2 for correct geometry. \
         Check compatibility settings or application manifest. Original error: {err}"
    );
}
