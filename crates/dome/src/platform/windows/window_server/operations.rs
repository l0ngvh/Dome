use super::handle::ExternalHwnd;
use super::{
    NativeWindowState, PlacementContext, PlacementObservation, ShowCmd, WindowMetadata,
    WindowOperations, WindowOrder, WindowRead,
};
use crate::platform::windows::dispatcher::{Dispatcher, DispatcherMarker};
use crate::platform::windows::win32::{DesktopShellHandle, NativeWindowOrder, native_is_topmost};
use dome_core::{LimitObservation, Physical, PixelRect, WindowHandle};
use std::sync::Arc;
use windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow};

pub(super) struct NativeWindowOperations {
    pub(super) dispatcher: Arc<Dispatcher>,
    pub(super) desktop_shell: DesktopShellHandle,
    pub(super) native_commands:
        tokio::sync::mpsc::UnboundedSender<crate::platform::windows::win32::DesktopShellCommand>,
}

impl NativeWindowOperations {
    fn classify(&self, id: WindowHandle, error: anyhow::Error) -> super::NativeWindowFailure {
        if self.is_window(id) {
            super::NativeWindowFailure::Inconclusive(error)
        } else {
            super::NativeWindowFailure::InvalidWindowHandle
        }
    }

    fn window(&self, id: WindowHandle) -> ExternalHwnd {
        ExternalHwnd::new(crate::platform::windows::win32::hwnd(id))
    }

    fn native_order(order: WindowOrder) -> NativeWindowOrder {
        match order {
            WindowOrder::Topmost => NativeWindowOrder::Topmost,
            WindowOrder::NotTopmost => NativeWindowOrder::NotTopmost,
            WindowOrder::Unchanged => NativeWindowOrder::Unchanged,
        }
    }
}

#[async_trait::async_trait(?Send)]
impl WindowOperations for NativeWindowOperations {
    fn enumerate_windows(&self) -> Vec<WindowHandle> {
        let mut windows = Vec::new();
        if let Err(error) = super::handle::enum_windows(|window| {
            windows.push(crate::platform::windows::win32::window_handle(window));
        }) {
            tracing::warn!(%error, operation = "EnumWindows", "Failed to enumerate windows");
        }
        tracing::debug!(
            operation = "enumerate_windows",
            window_count = windows.len(),
            "Native inventory enumeration completed"
        );
        windows
    }

    fn observe_gate(&self, window: WindowHandle) -> super::observations::GateObservation {
        let inspect = self.window(window);
        super::observations::GateObservation {
            id: window,
            pid: inspect.pid(),
            message_only: inspect.is_message_only(),
            state: inspect.read_native_state_inline(),
            rect: inspect.get_visible_rect(),
        }
    }

    fn observe_movement(
        &self,
        id: WindowHandle,
        now: tokio::time::Instant,
    ) -> super::MovementObservation {
        self.window(id).observe_movement(id, now)
    }

    fn is_window(&self, id: WindowHandle) -> bool {
        unsafe { IsWindow(Some(crate::platform::windows::win32::hwnd(id))) }.as_bool()
    }

    async fn read_window(&self, window_id: WindowHandle) -> super::NativeWindowResult<WindowRead> {
        let inspect = self.window(window_id);
        let result = self.dispatcher.dispatch(move |marker| {
            let state = inspect.read_native_state(marker);
            let is_owned = inspect.is_owned();
            let metadata = read_metadata(&inspect, marker, &state, is_owned);
            let dpi_awareness = inspect.get_dpi_awareness_context().0 as isize;
            WindowRead {
                elevated: inspect.is_elevated(),
                observation: super::WindowObservation {
                    id: window_id,
                    pid: inspect.pid(),
                    metadata,
                    constraints: inspect.get_size_constraints(marker),
                    corner_radius: inspect.corner_radius(marker),
                    state,
                },
                rectangle: inspect.get_visible_rect(),
                monitor: inspect.get_monitor(),
                placement_context: PlacementContext {
                    dpi_awareness,
                    invisible_border: inspect.get_invisible_border(),
                },
            }
        });
        let read = result
            .await
            .map_err(|error| self.classify(window_id, error.into()))?;
        if !self.is_window(window_id) {
            return Err(super::NativeWindowFailure::InvalidWindowHandle);
        }
        tracing::trace!(window_handle = %window_id, process_id = read.observation.pid, operation = "read_window", state = ?read.observation.state, rect = ?read.rectangle, monitor = ?read.monitor, dpi_awareness = read.placement_context.dpi_awareness, invisible_border = ?read.placement_context.invisible_border, constraints = ?read.observation.constraints, "Native window inventory read completed");
        Ok(read)
    }

    async fn read_title(
        &self,
        window_id: WindowHandle,
    ) -> super::NativeWindowResult<Option<String>> {
        let inspect = self.window(window_id);
        let result = self
            .dispatcher
            .dispatch(move |marker| inspect.get_window_title(marker));
        let title = result
            .await
            .map_err(|error| self.classify(window_id, error.into()))?;
        if !self.is_window(window_id) {
            return Err(super::NativeWindowFailure::InvalidWindowHandle);
        }
        Ok(title)
    }

    async fn read_constraints(
        &self,
        window_id: WindowHandle,
    ) -> super::NativeWindowResult<LimitObservation<Physical>> {
        let inspect = self.window(window_id);
        let result = self
            .dispatcher
            .dispatch(move |marker| inspect.get_size_constraints(marker));
        let constraints = result
            .await
            .map_err(|error| self.classify(window_id, error.into()))?;
        if !self.is_window(window_id) {
            return Err(super::NativeWindowFailure::InvalidWindowHandle);
        }
        Ok(constraints)
    }

    fn is_topmost(&self, id: WindowHandle) -> super::NativeWindowResult<bool> {
        native_is_topmost(id)
            .ok_or_else(|| self.classify(id, anyhow::anyhow!("native topmost state unavailable")))
    }

    async fn read_monitors(
        &self,
    ) -> anyhow::Result<
        Option<(
            Vec<dome_core::ReportedMonitor<Physical>>,
            dome_core::MonitorHandle,
        )>,
    > {
        let monitors = self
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

    fn set_position(&self, id: WindowHandle, order: WindowOrder, rect: PixelRect<Physical>) {
        tracing::info!(window_handle = %id, operation = "shutdown_recovery", ?rect, "Recovering native window position on shutdown");
        self.window(id)
            .set_position(Self::native_order(order), rect);
    }

    fn place_window(
        &self,
        id: WindowHandle,
        order: WindowOrder,
        rectangle: PixelRect<Physical>,
        landing_dpi: u32,
        context: PlacementContext,
    ) -> super::NativeWindowResult<()> {
        if !self.is_window(id) {
            return Err(super::NativeWindowFailure::InvalidWindowHandle);
        }
        let dpi_awareness = DPI_AWARENESS_CONTEXT(context.dpi_awareness as *mut _);
        let dpi_unaware = is_dpi_unaware(dpi_awareness);
        self.window(id)
            .place_retained(
                Self::native_order(order),
                rectangle,
                context.invisible_border,
                dpi_unaware,
                landing_dpi,
            )
            .map_err(|error| self.classify(id, error))?;
        tracing::debug!(window_handle = %id, operation = "place_window", ?order, ?rectangle, landing_dpi, "Native placement request issued");
        Ok(())
    }

    fn activate(&self, id: WindowHandle) -> super::NativeWindowResult<()> {
        if !self.is_window(id) {
            return Err(super::NativeWindowFailure::InvalidWindowHandle);
        }
        let trace = dome_core::core_handle::FocusTrace::new(
            "selection_activation",
            crate::platform::windows::win32::focus_process_id(id),
        );
        trace.stage("activation_submission", Some(id));
        let _span = trace.span().entered();
        self.native_commands
            .send(crate::platform::windows::win32::DesktopShellCommand::Activate(id, trace))
            .map_err(|error| {
                super::NativeWindowFailure::Inconclusive(anyhow::anyhow!(
                    "activation queue rejected: {error}"
                ))
            })?;
        tracing::debug!(window_handle = %id, operation = "activate", result = "queued", "Native activation queued");
        Ok(())
    }

    fn read_current_focus(&self) -> Option<(WindowHandle, Option<u32>)> {
        let window = unsafe { GetForegroundWindow() };
        (!window.is_invalid()).then(|| {
            let handle = crate::platform::windows::win32::window_handle(window);
            (
                handle,
                crate::platform::windows::win32::focus_process_id(handle),
            )
        })
    }

    async fn read_placement(
        &self,
        id: WindowHandle,
    ) -> super::NativeWindowResult<(PlacementObservation, LimitObservation<Physical>)> {
        let inspect = self.window(id);
        let result = self.dispatcher.dispatch(move |marker| {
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
        let placement = result
            .await
            .map_err(|error| self.classify(id, error.into()))?;
        if !self.is_window(id) {
            return Err(super::NativeWindowFailure::InvalidWindowHandle);
        }
        Ok(placement)
    }

    fn set_z_order(&self, id: WindowHandle, z: WindowOrder) -> super::NativeWindowResult<()> {
        self.window(id)
            .set_z_order(Self::native_order(z))
            .map_err(|error| self.classify(id, error))
    }

    fn move_offscreen(&self, id: WindowHandle) -> super::NativeWindowResult<()> {
        tracing::debug!(window_handle = %id, operation = "move_offscreen", "Submitting native parking request");
        self.window(id)
            .move_offscreen()
            .map_err(|error| self.classify(id, error))
    }

    fn show_cmd(&self, id: WindowHandle, command: ShowCmd) -> super::NativeWindowResult<()> {
        self.window(id)
            .show_cmd(command)
            .map_err(|error| self.classify(id, error))
    }

    fn close(&self, id: WindowHandle) -> super::NativeWindowResult<()> {
        self.window(id)
            .close()
            .map_err(|error| self.classify(id, error))
    }
}

fn read_metadata(
    inspect: &ExternalHwnd,
    marker: &DispatcherMarker,
    state: &NativeWindowState,
    is_owned: bool,
) -> WindowMetadata {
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
        style: state.style,
        ex_style: state.extended_style,
        is_owned,
    }
}

fn is_dpi_unaware(context: DPI_AWARENESS_CONTEXT) -> bool {
    use windows::Win32::UI::HiDpi::{AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_UNAWARE};
    unsafe { AreDpiAwarenessContextsEqual(context, DPI_AWARENESS_CONTEXT_UNAWARE) }.as_bool()
}
