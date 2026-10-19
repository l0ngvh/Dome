use super::handle::ExternalHwnd;
use super::{
    PlacementContext, PlacementObservation, ShowCmd, WindowMetadata, WindowOperations, WindowOrder,
    WindowRead,
};
use crate::platform::windows::dispatcher::{Dispatcher, DispatcherMarker};
use crate::platform::windows::win32::{DesktopShellHandle, NativeWindowOrder, native_is_topmost};
use dome_core::{LimitObservation, Physical, PixelRect, WindowHandle};
use std::sync::Arc;
use windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT;
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetForegroundWindow};

pub(super) struct NativeWindowOperations {
    pub(super) dispatcher: Arc<Dispatcher>,
    pub(super) desktop_shell: DesktopShellHandle,
}

impl NativeWindowOperations {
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
            tracing::warn!(%error, "Failed to enumerate windows");
        }
        tracing::debug!(
            window_count = windows.len(),
            "Native inventory enumeration completed"
        );
        windows
    }

    fn is_root(&self, window: WindowHandle) -> bool {
        let handle = crate::platform::windows::win32::hwnd(window);
        unsafe { GetAncestor(handle, GA_ROOT) == handle && !handle.is_invalid() }
    }

    fn observe_movement(
        &self,
        id: WindowHandle,
        now: tokio::time::Instant,
    ) -> super::MovementObservation {
        self.window(id).observe_movement(id, now)
    }

    async fn read_window(&self, window_id: WindowHandle) -> anyhow::Result<WindowRead> {
        let inspect = self.window(window_id);
        let result = self.dispatcher.dispatch(move |marker| {
            let metadata = read_metadata(&inspect, marker);
            let dpi_awareness = inspect.get_dpi_awareness_context().0 as isize;
            WindowRead {
                observation: super::WindowObservation {
                    id: window_id,
                    pid: inspect.pid(),
                    metadata,
                    constraints: inspect.get_size_constraints(marker),
                    corner_radius: inspect.corner_radius(marker),
                    state: inspect.read_native_state(marker),
                },
                rectangle: inspect.get_visible_rect(),
                monitor: inspect.get_monitor(),
                placement_context: PlacementContext {
                    dpi_awareness,
                    invisible_border: inspect.get_invisible_border(),
                },
            }
        });
        let read = result.await?;
        let state = &read.observation.state;
        tracing::trace!(window_handle = %window_id, process_id = read.observation.pid, visible = state.visible, minimized = state.minimized, cloaked = state.cloaked, is_root = state.is_root, style = format_args!("{:#x}", state.style), extended_style = format_args!("{:#x}", state.extended_style), rect = %read.rectangle, monitor_handle = %read.monitor, dpi_awareness = read.placement_context.dpi_awareness, invisible_border = ?read.placement_context.invisible_border, constraints = %read.observation.constraints, "Native window read");
        Ok(read)
    }

    async fn read_title(&self, window_id: WindowHandle) -> anyhow::Result<Option<String>> {
        let inspect = self.window(window_id);
        let result = self
            .dispatcher
            .dispatch(move |marker| inspect.get_window_title(marker));
        Ok(result.await.inspect_err(|error| {
            tracing::warn!(window_handle = %window_id, %error, "Native title read dispatch failed");
        })?)
    }

    async fn read_constraints(
        &self,
        window_id: WindowHandle,
    ) -> anyhow::Result<LimitObservation<Physical>> {
        let inspect = self.window(window_id);
        let result = self
            .dispatcher
            .dispatch(move |marker| inspect.get_size_constraints(marker));
        Ok(result.await.inspect_err(|error| {
            tracing::warn!(window_handle = %window_id, %error, "Native constraint read dispatch failed");
        })?)
    }

    fn is_topmost(&self, id: WindowHandle) -> Option<bool> {
        native_is_topmost(id)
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
            tracing::debug!("Empty monitor list rejected");
            return Ok(None);
        }
        let reported: Vec<dome_core::ReportedMonitor<Physical>> =
            monitors.iter().map(Into::into).collect();
        tracing::trace!(
            monitor_count = reported.len(),
            "Native monitor inventory read"
        );
        for (info, monitor) in monitors.iter().zip(&reported) {
            tracing::trace!(%monitor, is_primary = info.is_primary, "Native monitor read");
        }
        if !crate::platform::windows::dome::validate_monitors(&monitors) {
            return Ok(None);
        }
        let primary = crate::platform::windows::dome::select_primary(&monitors);
        Ok(Some((reported, primary)))
    }

    fn remove_tab(&self, id: WindowHandle) {
        if let Err(error) = self.desktop_shell.remove_tab(id) {
            tracing::warn!(window_handle = %id, %error, "Taskbar tab removal rejected");
        }
    }

    fn set_position(&self, id: WindowHandle, order: WindowOrder, rect: PixelRect<Physical>) {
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
    ) -> anyhow::Result<()> {
        let dpi_awareness = DPI_AWARENESS_CONTEXT(context.dpi_awareness as *mut _);
        let dpi_unaware = is_dpi_unaware(dpi_awareness);
        self.window(id).place_retained(
            Self::native_order(order),
            rectangle,
            context.invisible_border,
            dpi_unaware,
            landing_dpi,
        );
        Ok(())
    }

    fn activate(&self, id: WindowHandle) -> anyhow::Result<()> {
        let trace = dome_core::core_handle::FocusTrace::new(tracing::debug_span!(
            "selection_activation",
            process_id = crate::platform::windows::win32::focus_process_id(id)
        ));
        let _span = trace.span().clone().entered();
        tracing::trace!(window_handle = %id, "Activation submitted");
        self.desktop_shell.activate(id, trace)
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
    ) -> anyhow::Result<(PlacementObservation, LimitObservation<Physical>)> {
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
        let (placement, constraints) = result.await?;
        match &placement {
            PlacementObservation::Minimized => {
                tracing::trace!(window_handle = %id, minimized = true, %constraints, "Native placement read");
            }
            PlacementObservation::Visible { rect, monitor, .. } => {
                tracing::trace!(window_handle = %id, minimized = false, %rect, monitor_handle = %monitor, %constraints, "Native placement read");
            }
        }
        Ok((placement, constraints))
    }

    fn set_z_order(&self, id: WindowHandle, z: WindowOrder) {
        self.window(id).set_z_order(Self::native_order(z));
    }

    fn move_offscreen(&self, id: WindowHandle) {
        self.window(id).move_offscreen();
    }

    fn show_cmd(&self, id: WindowHandle, command: ShowCmd) -> anyhow::Result<()> {
        self.window(id).show_cmd(command).inspect_err(|error| {
            tracing::warn!(window_handle = %id, %error, ?command, "Show command failed");
        })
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

fn is_dpi_unaware(context: DPI_AWARENESS_CONTEXT) -> bool {
    use windows::Win32::UI::HiDpi::{AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_UNAWARE};
    unsafe { AreDpiAwarenessContextsEqual(context, DPI_AWARENESS_CONTEXT_UNAWARE) }.as_bool()
}
