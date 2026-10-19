use super::ShowCmd;
use super::handle::ExternalHwnd;
use super::native_registry::NativeWindowRegistry;
use super::{
    NativeWindowServer, PlacementObservation, WindowMetadata, WindowNotification,
    WindowObservation, WindowOrder, WindowServer,
};
use crate::platform::windows::dispatcher::DispatcherMarker;
use crate::platform::windows::win32::{
    DesktopShellHandle, MonitorHandle, NativeWindowOrder, native_is_topmost,
};
use dome_core::{LimitObservation, Physical, PixelRect, WindowHandle};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

pub(super) struct NativeWindowOperations {
    pub(super) registry: Rc<RefCell<NativeWindowRegistry>>,
    pub(super) desktop_shell: DesktopShellHandle,
    pub(super) native_commands:
        tokio::sync::mpsc::UnboundedSender<crate::platform::windows::win32::DesktopShellCommand>,
    pub(super) owner: Weak<NativeWindowServer>,
}

impl NativeWindowOperations {
    fn window(&self, id: WindowHandle) -> ExternalHwnd {
        ExternalHwnd::new(crate::platform::windows::win32::hwnd(id))
    }
}

#[async_trait::async_trait(?Send)]
impl WindowServer for NativeWindowOperations {
    fn observe_movement(&self, id: WindowHandle) -> super::MovementObservation {
        self.window(id).observe_movement(id)
    }

    async fn read_window(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<(WindowObservation, PixelRect<Physical>, MonitorHandle)> {
        let server = self
            .owner
            .upgrade()
            .ok_or_else(|| anyhow::anyhow!("application stopped"))?;
        let inspect = server.window(window_id)?;
        let result = server.dispatcher.dispatch(move |marker| {
            let metadata = read_metadata(&inspect, marker);
            let dpi_raw = inspect.get_dpi_awareness_context().0 as isize;
            (
                WindowObservation {
                    id: window_id,
                    pid: inspect.pid(),
                    metadata,
                    constraints: inspect.get_size_constraints(marker),
                    corner_radius: inspect.corner_radius(marker),
                    state: inspect.read_native_state(marker),
                },
                inspect.get_visible_rect(),
                inspect.get_monitor(),
                dpi_raw,
                inspect.get_invisible_border(),
            )
        });
        let (observation, rect, monitor, dpi_raw, border) = result.await?;
        tracing::trace!(window_handle = %window_id, process_id = observation.pid, operation = "read_window", state = ?observation.state, ?rect, ?monitor, dpi_awareness = dpi_raw, invisible_border = ?border, constraints = ?observation.constraints, "Native window inventory read completed");
        self.registry.borrow_mut().retain_placement_context(
            window_id,
            DPI_AWARENESS_CONTEXT(dpi_raw as *mut _),
            border,
        );
        Ok((observation, rect, monitor))
    }

    fn native_order(&self, order: WindowOrder) -> NativeWindowOrder {
        match order {
            WindowOrder::Topmost => NativeWindowOrder::Topmost,
            WindowOrder::NotTopmost => NativeWindowOrder::NotTopmost,
            WindowOrder::Unchanged => NativeWindowOrder::Unchanged,
        }
    }

    fn is_topmost(&self, id: WindowHandle) -> Option<bool> {
        self.registry
            .borrow()
            .contains(id)
            .then(|| native_is_topmost(id))
            .flatten()
    }

    fn request_constraints(&self, windows: Vec<WindowHandle>) {
        for window_id in windows {
            let owner = self.owner.clone();
            tokio::task::spawn_local(async move {
                let Some(server) = owner.upgrade() else {
                    return;
                };
                if let Ok(constraints) = server.read_constraints(window_id).await
                    && server.registry.borrow().eligible(window_id)
                {
                    server.emit(WindowNotification::ConstraintsChanged {
                        window_id,
                        constraints,
                    });
                }
            });
        }
    }

    async fn read_monitors(
        &self,
    ) -> anyhow::Result<
        Option<(
            Vec<dome_core::ReportedMonitor<Physical>>,
            dome_core::MonitorHandle,
        )>,
    > {
        let server = self
            .owner
            .upgrade()
            .ok_or_else(|| anyhow::anyhow!("application stopped"))?;
        let monitors = server
            .dispatcher
            .dispatch(|_| crate::platform::windows::win32::get_all_monitors())
            .await
            .map_err(|_| anyhow::anyhow!("Monitor enumeration dispatch cancelled"))??;
        if monitors.is_empty() {
            tracing::warn!("Empty monitor list, preserving current topology");
            return Ok(None);
        }
        if !crate::platform::windows::dome::validate_monitors(&monitors) {
            return Ok(None);
        }
        let primary = crate::platform::windows::dome::select_primary(&monitors);
        let reported = monitors.iter().map(Into::into).collect();
        Ok(Some((reported, primary)))
    }

    fn remove_tab(&self, id: WindowHandle) {
        if let Err(error) = self.desktop_shell.remove_tab(id) {
            tracing::warn!(window_handle = %id, %error, operation = "remove_tab", "Native operation rejected");
        }
    }

    fn set_position(&self, id: WindowHandle, z: WindowOrder, rect: PixelRect<Physical>) {
        self.window(id).set_position(self.native_order(z), rect);
    }
    fn place_window(
        &self,
        id: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
        landing_dpi: u32,
    ) -> anyhow::Result<()> {
        let (dpi_awareness, invisible_border) = self
            .registry
            .borrow()
            .placement_context(id)
            .ok_or_else(|| anyhow::anyhow!("unavailable access for {id}"))?;
        let dpi_unaware = is_dpi_unaware(dpi_awareness);
        self.window(id).place_retained(
            self.native_order(order),
            rectangle,
            invisible_border,
            dpi_unaware,
            landing_dpi,
        );
        Ok(())
    }
    fn activate(&self, id: WindowHandle) -> anyhow::Result<()> {
        let trace = dome_core::core_handle::FocusTrace::new(
            "selection_activation",
            crate::platform::windows::win32::focus_process_id(id),
        );
        trace.stage("activation_submission", Some(id));
        let _span = trace.span().entered();
        self
            .native_commands
            .send(crate::platform::windows::win32::DesktopShellCommand::Activate(id, trace))
            .map_err(|error| {
                tracing::warn!(window_handle = %id, %error, operation = "activate", result = "rejected", "Native activation queue rejected request");
                anyhow::anyhow!("activation queue rejected: {error}")
            })?;
        tracing::debug!(window_handle = %id, operation = "activate", result = "queued", "Native activation queued");
        Ok(())
    }
    fn read_current_focus(&self) -> Option<WindowHandle> {
        let window = unsafe { GetForegroundWindow() };
        (!window.is_invalid()).then(|| crate::platform::windows::win32::window_handle(window))
    }
    async fn read_placement(
        &self,
        id: WindowHandle,
    ) -> anyhow::Result<(PlacementObservation, LimitObservation<Physical>)> {
        let server = self
            .owner
            .upgrade()
            .ok_or_else(|| anyhow::anyhow!("application stopped"))?;
        let inspect = server.window(id)?;
        let result = server.dispatcher.dispatch(move |marker| {
            let placement = if inspect.is_minimized() {
                PlacementObservation::Minimized
            } else {
                PlacementObservation::Visible {
                    rect: inspect.get_visible_rect(),
                    monitor: inspect.get_monitor(),
                    corner_radius: inspect.corner_radius(marker),
                }
            };
            (placement, inspect.get_size_constraints(marker))
        });
        let result = result.await?;
        Ok(result)
    }
    fn set_z_order(&self, id: WindowHandle, z: WindowOrder) {
        self.window(id).set_z_order(self.native_order(z));
    }
    fn move_offscreen(&self, id: WindowHandle) {
        self.window(id).move_offscreen();
    }
    fn show_cmd(&self, id: WindowHandle, command: ShowCmd) -> anyhow::Result<()> {
        self.window(id).show_cmd(command)
    }
    fn close(&self, id: WindowHandle) -> anyhow::Result<()> {
        self.window(id).close()
    }
}

fn read_metadata(inspect: &ExternalHwnd, marker: &DispatcherMarker) -> WindowMetadata {
    let executable_path = inspect.get_executable_path(marker);
    let process_path = executable_path
        .as_ref()
        .map(|path| String::from_utf16_lossy(&path[..path.len().saturating_sub(1)]));
    let process = process_path
        .as_deref()
        .and_then(|path| path.rsplit('\\').next())
        .unwrap_or_default()
        .to_owned();
    WindowMetadata {
        title: inspect.get_window_title(marker),
        process,
        process_path,
        class: inspect.get_class_name(),
        aumid: inspect.get_aumid(marker),
        app_name: executable_path
            .as_deref()
            .and_then(ExternalHwnd::get_app_display_name),
    }
}

fn is_dpi_unaware(ctx: DPI_AWARENESS_CONTEXT) -> bool {
    use windows::Win32::UI::HiDpi::{AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_UNAWARE};
    unsafe { AreDpiAwarenessContextsEqual(ctx, DPI_AWARENESS_CONTEXT_UNAWARE) }.as_bool()
}
