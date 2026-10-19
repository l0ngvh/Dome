use super::{NativeEvent, PlacementObservation, WindowNotification, WindowObservation};
use crate::platform::windows::win32::MonitorHandle;
use dome_core::{LimitObservation, Physical, PixelRect, WindowHandle};
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT;

pub(super) struct NativeWindowRegistry {
    by_native: HashMap<WindowHandle, WindowRecord>,
}

impl NativeWindowRegistry {
    pub(super) fn contains(&self, handle: WindowHandle) -> bool {
        self.by_native.contains_key(&handle)
    }

    pub(super) fn new() -> Self {
        Self {
            by_native: HashMap::new(),
        }
    }

    pub(super) fn register(&mut self, native: WindowHandle) -> WindowHandle {
        if !self.by_native.contains_key(&native) {
            tracing::debug!(window_handle = %native, operation = "register", "Native handle registered for observation");
        }
        self.by_native.entry(native).or_insert(WindowRecord {
            visible: None,
            cloaked: None,
            minimized: None,
            dpi_awareness: None,
            invisible_border: None,
        });
        native
    }

    pub(super) fn consume(&mut self, event: &NativeEvent) -> Option<WindowHandle> {
        let native = event.native();
        if matches!(event, NativeEvent::WindowDestroyed(_)) {
            self.by_native.remove(&native)?;
            tracing::info!(window_handle = %native, operation = "retire", source = ?event, "Destroyed native handle retired");
            return Some(native);
        }
        if matches!(
            event,
            NativeEvent::WindowCreated(_)
                | NativeEvent::WindowShown(_)
                | NativeEvent::WindowUncloaked(_)
        ) {
            self.register(native);
        }
        let record = self.by_native.get_mut(&native)?;
        let (previous_visible, previous_cloaked, previous_minimized) =
            (record.visible, record.cloaked, record.minimized);
        match event {
            NativeEvent::WindowShown(_) => record.visible = Some(true),
            NativeEvent::WindowHidden(_) => record.visible = Some(false),
            NativeEvent::WindowCloaked(_) => record.cloaked = Some(true),
            NativeEvent::WindowUncloaked(_) => record.cloaked = Some(false),
            NativeEvent::WindowMinimized { .. } => record.minimized = Some(true),
            NativeEvent::WindowRestored { .. } => record.minimized = Some(false),
            _ => {}
        }
        if (previous_visible, previous_cloaked, previous_minimized)
            != (record.visible, record.cloaked, record.minimized)
        {
            tracing::debug!(window_handle = %native, source = ?event, ?previous_visible, ?previous_cloaked, ?previous_minimized, visible = ?record.visible, cloaked = ?record.cloaked, minimized = ?record.minimized, "Native inventory state changed");
        }
        Some(native)
    }

    pub(super) fn eligible(&self, id: WindowHandle) -> bool {
        self.by_native
            .get(&id)
            .is_some_and(|record| record.visible != Some(false) && record.cloaked != Some(true))
    }

    pub(super) fn retain_placement_context(
        &mut self,
        id: WindowHandle,
        dpi_awareness: DPI_AWARENESS_CONTEXT,
        invisible_border: (i32, i32, i32, i32),
    ) {
        if let Some(record) = self.by_native.get_mut(&id) {
            record.dpi_awareness = Some(dpi_awareness.0 as isize);
            record.invisible_border = Some(invisible_border);
        }
    }

    pub(super) fn placement_context(
        &self,
        id: WindowHandle,
    ) -> Option<(DPI_AWARENESS_CONTEXT, (i32, i32, i32, i32))> {
        let record = self.by_native.get(&id)?;
        let dpi_raw = record.dpi_awareness?;
        let border = record.invisible_border?;
        Some((DPI_AWARENESS_CONTEXT(dpi_raw as *mut _), border))
    }

    pub(super) fn complete(
        &self,
        mut window: WindowObservation,
        rect: PixelRect<Physical>,
        monitor: MonitorHandle,
        dragged_at: Option<Instant>,
        read_started_at: Instant,
    ) -> Option<WindowNotification> {
        self.accept(&mut window)
            .then_some(WindowNotification::WindowObserved {
                window,
                rect,
                monitor,
                dragged_at,
                read_started_at,
            })
    }

    pub(super) fn complete_placement(
        &self,
        window_id: WindowHandle,
        read_started_at: Instant,
        result: Option<(PlacementObservation, LimitObservation<Physical>)>,
    ) -> Option<WindowNotification> {
        if !self.eligible(window_id) {
            tracing::debug!(window_handle = %window_id, operation = "complete_placement", reason = "ineligible", ?read_started_at, "Placement read discarded");
            return None;
        }
        let (placement, constraints) = result.map_or((None, None), |(placement, constraints)| {
            (Some(placement), Some(constraints))
        });
        Some(WindowNotification::PlacementChanged {
            window_id,
            read_started_at,
            placement,
            constraints,
        })
    }

    pub(super) fn forget(&mut self, handle: WindowHandle) {
        if self.by_native.remove(&handle).is_some() {
            tracing::debug!(window_handle = %handle, operation = "forget", "Native inventory entry removed");
        }
    }

    pub(super) fn registered_handles(&self) -> Vec<WindowHandle> {
        self.by_native.keys().copied().collect()
    }

    fn accept(&self, window: &mut WindowObservation) -> bool {
        let Some(record) = self.by_native.get(&window.id) else {
            tracing::debug!(window_handle = %window.id, process_id = window.pid, operation = "accept_inventory", reason = "retired", "Window read rejected");
            return false;
        };
        let (observed_visible, observed_cloaked, observed_minimized) = (
            window.state.visible,
            window.state.cloaked,
            window.state.minimized,
        );
        if let Some(visible) = record.visible {
            window.state.visible = visible;
        }
        if let Some(cloaked) = record.cloaked {
            window.state.cloaked = cloaked;
        }
        let accepted = window.state.visible && !window.state.cloaked;
        if !accepted
            || (observed_visible, observed_cloaked, observed_minimized)
                != (
                    window.state.visible,
                    window.state.cloaked,
                    window.state.minimized,
                )
        {
            tracing::debug!(window_handle = %window.id, process_id = window.pid, operation = "accept_inventory", observed_visible, observed_cloaked, observed_minimized, accepted, visible = window.state.visible, cloaked = window.state.cloaked, minimized = window.state.minimized, "Native inventory admission decision");
        }
        accepted
    }
}

struct WindowRecord {
    visible: Option<bool>,
    cloaked: Option<bool>,
    minimized: Option<bool>,
    dpi_awareness: Option<isize>,
    invisible_border: Option<(i32, i32, i32, i32)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::window_server::{NativeWindowState, WindowMetadata};
    use dome_core::{FractionalLength, LimitUpdate};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::HMONITOR;

    fn observation(id: WindowHandle) -> WindowObservation {
        WindowObservation {
            id,
            pid: 42,
            metadata: WindowMetadata {
                title: Some("observed title".to_string()),
                process: "editor.exe".to_string(),
                process_path: None,
                class: None,
                aumid: None,
                app_name: None,
            },
            constraints: LimitObservation::default(),
            corner_radius: FractionalLength::new(8.0),
            state: NativeWindowState {
                visible: true,
                minimized: false,
                cloaked: false,
                is_root: true,
                style: 0,
                extended_style: 0,
            },
        }
    }

    fn monitor() -> MonitorHandle {
        crate::platform::windows::win32::monitor_handle(HMONITOR(7 as *mut _))
    }

    fn placement() -> (PlacementObservation, LimitObservation<Physical>) {
        (
            PlacementObservation::Visible {
                rect: PixelRect::new(30, 40, 500, 400),
                monitor: monitor(),
                corner_radius: FractionalLength::new(8.0),
            },
            LimitObservation {
                min_width: LimitUpdate::Set(FractionalLength::new(300.0)),
                ..Default::default()
            },
        )
    }

    #[test]
    fn complete_removed_handle_rejects_reads_until_registered_again() {
        let native = crate::platform::windows::win32::window_handle(HWND(71 as *mut _));
        let mut registry = NativeWindowRegistry::new();
        let retired = registry.register(native);
        let frame = PixelRect::new(30, 40, 500, 400);
        let observed_at = Instant::now();
        registry.consume(&NativeEvent::WindowDestroyed(native));
        assert!(
            registry
                .complete(observation(retired), frame, monitor(), None, observed_at)
                .is_none()
        );
        assert!(
            registry
                .complete_placement(retired, observed_at, Some(placement()))
                .is_none()
        );
        let replacement = registry.register(native);
        assert!(
            matches!(registry.complete(observation(replacement), frame, monitor(), Some(observed_at), observed_at), Some(WindowNotification::WindowObserved { window, rect, monitor: observed_monitor, dragged_at: Some(time), .. }) if observed_monitor == monitor() && window.id == replacement && window.metadata.title.as_deref() == Some("observed title") && rect == frame && time == observed_at)
        );
        assert!(
            matches!(registry.complete_placement(replacement, observed_at, Some(placement())), Some(WindowNotification::PlacementChanged { window_id, read_started_at: time, placement: Some(PlacementObservation::Visible { rect, monitor: observed_monitor, .. }), .. }) if observed_monitor == monitor() && window_id == replacement && time == observed_at && rect == frame)
        );
    }

    #[test]
    fn complete_hidden_or_cloaked_window_discards_reads_until_eligible_again() {
        let native = crate::platform::windows::win32::window_handle(HWND(71 as *mut _));
        let frame = PixelRect::new(30, 40, 500, 400);
        for (hidden, restored) in [
            (
                NativeEvent::WindowHidden(native),
                NativeEvent::WindowShown(native),
            ),
            (
                NativeEvent::WindowCloaked(native),
                NativeEvent::WindowUncloaked(native),
            ),
        ] {
            let mut registry = NativeWindowRegistry::new();
            let window = registry.register(native);
            registry.consume(&hidden);
            assert!(
                registry
                    .complete(observation(window), frame, monitor(), None, Instant::now())
                    .is_none()
            );
            assert!(
                registry
                    .complete_placement(window, Instant::now(), Some(placement()))
                    .is_none()
            );
            registry.consume(&restored);
            let mut stale = observation(window);
            if matches!(restored, NativeEvent::WindowShown(_)) {
                stale.state.visible = false;
            } else {
                stale.state.cloaked = true;
            }
            assert!(
                matches!(registry.complete(stale, frame, monitor(), None, Instant::now()), Some(WindowNotification::WindowObserved { window: observed, .. }) if observed.id == window && observed.state.visible && !observed.state.cloaked)
            );
        }
    }

    #[test]
    fn per_read_minimization_preserved_through_placement_completion() {
        let native = crate::platform::windows::win32::window_handle(HWND(71 as *mut _));
        let mut registry = NativeWindowRegistry::new();
        let window = registry.register(native);
        let observed_at = Instant::now();

        registry.consume(&NativeEvent::WindowMinimized {
            hwnd_id: native,
            observed_at: Instant::now(),
        });
        assert!(
            matches!(registry.complete_placement(window, observed_at, Some(placement())), Some(WindowNotification::PlacementChanged { placement: Some(PlacementObservation::Visible { rect, .. }), constraints: Some(constraints), .. }) if rect == PixelRect::new(30, 40, 500, 400) && constraints.min_width == LimitUpdate::Set(FractionalLength::new(300.0))),
            "cached minimized=true must not override per-read Visible placement"
        );

        registry.consume(&NativeEvent::WindowRestored { hwnd_id: native });
        let minimized_placement = (
            PlacementObservation::Minimized,
            dome_core::LimitObservation::default(),
        );
        assert!(
            matches!(
                registry.complete_placement(window, observed_at, Some(minimized_placement)),
                Some(WindowNotification::PlacementChanged {
                    placement: Some(PlacementObservation::Minimized),
                    ..
                })
            ),
            "cached minimized=false must not override per-read Minimized placement"
        );

        assert!(matches!(
            registry.complete_placement(window, observed_at, None),
            Some(WindowNotification::PlacementChanged {
                placement: None,
                constraints: None,
                ..
            })
        ));
    }

    #[test]
    fn per_read_minimization_preserved_through_inventory_completion() {
        let native = crate::platform::windows::win32::window_handle(HWND(71 as *mut _));
        let mut registry = NativeWindowRegistry::new();
        let window = registry.register(native);
        let frame = PixelRect::new(30, 40, 500, 400);

        registry.consume(&NativeEvent::WindowMinimized {
            hwnd_id: native,
            observed_at: Instant::now(),
        });
        let obs = observation(window);
        assert!(
            !obs.state.minimized,
            "per-read observation starts non-minimized"
        );
        let result = registry.complete(obs, frame, monitor(), None, Instant::now());
        assert!(
            matches!(&result, Some(WindowNotification::WindowObserved { window: observed, .. }) if !observed.state.minimized),
            "cached minimized=true must not override per-read minimized=false: {result:?}"
        );

        registry.consume(&NativeEvent::WindowRestored { hwnd_id: native });
        let mut obs = observation(window);
        obs.state.minimized = true;
        let result = registry.complete(obs, frame, monitor(), None, Instant::now());
        assert!(
            matches!(&result, Some(WindowNotification::WindowObserved { window: observed, .. }) if observed.state.minimized),
            "cached minimized=false must not override per-read minimized=true: {result:?}"
        );
    }
}
