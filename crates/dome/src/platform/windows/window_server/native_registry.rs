use super::{NativeEvent, PlacementObservation, WindowNotification, WindowObservation};
use crate::platform::windows::win32::MonitorHandle;
use dome_core::{LimitObservation, Physical, PixelRect, WindowHandle};
use std::collections::HashMap;
use tokio::time::Instant;

pub(super) struct NativeWindowRegistry {
    by_native: HashMap<WindowHandle, WindowRecord>,
    next_focus_order: FocusObservationOrder,
    last_applied_focus: FocusObservationOrder,
}

impl NativeWindowRegistry {
    pub(super) fn new() -> Self {
        Self {
            by_native: HashMap::new(),
            next_focus_order: 0,
            last_applied_focus: 0,
        }
    }

    pub(super) fn contains(&self, handle: WindowHandle) -> bool {
        self.by_native.contains_key(&handle)
    }

    pub(super) fn register(&mut self, native: WindowHandle) -> WindowHandle {
        if !self.by_native.contains_key(&native) {
            tracing::trace!(window_handle = %native, operation = "register", "Native handle registered for observation");
        }
        self.by_native.entry(native).or_insert(WindowRecord {
            status: AcquisitionStatus::InventoryOnly,
            retained_focus: None,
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
            tracing::trace!(window_handle = %native, operation = "retire", source = ?event, "Destroyed native handle retired");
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
            NativeEvent::WindowHidden(_) => {
                record.visible = Some(false);
                record.status = AcquisitionStatus::InventoryOnly;
                record.retained_focus = None;
            }
            NativeEvent::WindowCloaked(_) => {
                record.cloaked = Some(true);
                record.status = AcquisitionStatus::InventoryOnly;
                record.retained_focus = None;
            }
            NativeEvent::WindowUncloaked(_) => record.cloaked = Some(false),
            NativeEvent::WindowMinimized { .. } => record.minimized = Some(true),
            NativeEvent::WindowRestored { .. } => record.minimized = Some(false),
            _ => {}
        }
        if (previous_visible, previous_cloaked, previous_minimized)
            != (record.visible, record.cloaked, record.minimized)
        {
            tracing::trace!(window_handle = %native, source = ?event, ?previous_visible, ?previous_cloaked, ?previous_minimized, visible = ?record.visible, cloaked = ?record.cloaked, minimized = ?record.minimized, "Native inventory state changed");
        }
        Some(native)
    }

    pub(super) fn observe_focus(
        &mut self,
        id: WindowHandle,
        trace: dome_core::core_handle::FocusTrace,
    ) -> Option<WindowNotification> {
        self.next_focus_order = self
            .next_focus_order
            .checked_add(1)
            .expect("focus observation order exhausted");
        let order = self.next_focus_order;
        let reported = self
            .by_native
            .get(&id)
            .is_some_and(|record| matches!(record.status, AcquisitionStatus::Reported));
        if !self.by_native.contains_key(&id) {
            return None;
        }
        for record in self.by_native.values_mut() {
            record.retained_focus = None;
        }
        if reported {
            self.last_applied_focus = order;
            Some(WindowNotification::FocusChanged(id, trace))
        } else {
            self.by_native
                .get_mut(&id)
                .expect("registered focus target")
                .retained_focus = Some((order, trace));
            None
        }
    }

    pub(super) fn take_applicable_focus(&mut self, id: WindowHandle) -> Option<WindowNotification> {
        let record = self.by_native.get_mut(&id)?;
        let (order, trace) = record.retained_focus.take()?;
        if order <= self.last_applied_focus {
            return None;
        }
        self.last_applied_focus = order;
        Some(WindowNotification::FocusChanged(id, trace))
    }

    pub(super) fn is_reported(&self, id: WindowHandle) -> bool {
        self.by_native
            .get(&id)
            .is_some_and(|record| matches!(record.status, AcquisitionStatus::Reported))
    }

    pub(super) fn promote(
        &mut self,
        observation: super::observations::GateObservation,
        own_process: u32,
    ) -> Option<WindowNotification> {
        use windows::Win32::UI::WindowsAndMessaging::WS_CHILD;
        let record = self.by_native.get_mut(&observation.id)?;
        if matches!(record.status, AcquisitionStatus::Reported) {
            return None;
        }
        if observation.pid == 0
            || observation.pid == own_process
            || observation.message_only
            || observation.state.style & WS_CHILD.0 != 0
        {
            self.by_native.remove(&observation.id);
            return None;
        }
        let passes = observation.state.visible
            && !observation.state.minimized
            && !observation.state.cloaked
            && !observation.rect.is_empty();
        if !passes {
            return None;
        }
        record.status = AcquisitionStatus::Reported;
        Some(WindowNotification::Tracked {
            window_id: observation.id,
            rect: observation.rect,
        })
    }

    pub(super) fn eligible(&self, id: WindowHandle) -> bool {
        self.by_native
            .get(&id)
            .is_some_and(|record| record.visible != Some(false) && record.cloaked != Some(true))
    }

    pub(super) fn retain_placement_context(
        &mut self,
        id: WindowHandle,
        context: super::PlacementContext,
    ) {
        if let Some(record) = self.by_native.get_mut(&id) {
            record.dpi_awareness = Some(context.dpi_awareness);
            record.invisible_border = Some(context.invisible_border);
        }
    }

    pub(super) fn placement_context(&self, id: WindowHandle) -> Option<super::PlacementContext> {
        let record = self.by_native.get(&id)?;
        Some(super::PlacementContext {
            dpi_awareness: record.dpi_awareness?,
            invisible_border: record.invisible_border?,
        })
    }

    pub(super) fn complete_with_elevation(
        &self,
        mut window: WindowObservation,
        rect: PixelRect<Physical>,
        monitor: MonitorHandle,
        dragged_at: Option<Instant>,
        read_started_at: Instant,
        elevated: bool,
    ) -> Option<WindowNotification> {
        self.accept(&mut window)
            .then_some(WindowNotification::WindowObserved {
                window,
                elevated,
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
            tracing::trace!(window_handle = %window_id, operation = "complete_placement", reason = "ineligible", ?read_started_at, "Placement read discarded");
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

    pub(super) fn retire(&mut self, handle: WindowHandle) -> bool {
        if self.by_native.remove(&handle).is_some() {
            tracing::trace!(window_handle = %handle, operation = "retire", "Native inventory entry removed");
            true
        } else {
            false
        }
    }

    pub(super) fn registered_handles(&self) -> Vec<WindowHandle> {
        self.by_native.keys().copied().collect()
    }

    fn accept(&self, window: &mut WindowObservation) -> bool {
        let Some(record) = self.by_native.get(&window.id) else {
            tracing::trace!(window_handle = %window.id, process_id = window.pid, operation = "accept_inventory", reason = "retired", "Window read rejected");
            return false;
        };
        if !matches!(record.status, AcquisitionStatus::Reported) {
            return false;
        }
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
            tracing::trace!(window_handle = %window.id, process_id = window.pid, operation = "accept_inventory", observed_visible, observed_cloaked, observed_minimized, accepted, visible = window.state.visible, cloaked = window.state.cloaked, minimized = window.state.minimized, "Native inventory admission decision");
        }
        accepted
    }
}

type FocusObservationOrder = u64;

type RetainedFocus = (FocusObservationOrder, dome_core::core_handle::FocusTrace);

enum AcquisitionStatus {
    InventoryOnly,
    Reported,
}

struct WindowRecord {
    status: AcquisitionStatus,
    retained_focus: Option<RetainedFocus>,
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
                style: 0,
                ex_style: 0,
                is_owned: false,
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

    fn gate_observation(native: WindowHandle) -> super::super::observations::GateObservation {
        let observed = observation(native);
        super::super::observations::GateObservation {
            id: native,
            pid: observed.pid,
            message_only: false,
            state: observed.state,
            rect: PixelRect::new(30, 40, 500, 400),
        }
    }

    fn report(registry: &mut NativeWindowRegistry, native: WindowHandle) {
        assert!(
            registry
                .promote(gate_observation(native), std::process::id())
                .is_some()
        );
    }

    #[test]
    fn promotion_discards_structural_exclusions_and_retains_reversible_failures() {
        use windows::Win32::UI::WindowsAndMessaging::WS_CHILD;

        let structural = [
            (71, 0, 0, false),
            (72, std::process::id(), 0, false),
            (73, 42, WS_CHILD.0, false),
            (76, 42, 0, true),
        ];
        for (raw, pid, style, message_only) in structural {
            let native = crate::platform::windows::win32::window_handle(HWND(raw as *mut _));
            let mut registry = NativeWindowRegistry::new();
            registry.register(native);
            let mut observed = gate_observation(native);
            observed.pid = pid;
            observed.message_only = message_only;
            observed.state.style = style;

            assert!(registry.promote(observed, std::process::id()).is_none());
            assert!(
                !registry.contains(native),
                "structurally excluded handle {raw} must be discarded"
            );
        }

        let invisible = crate::platform::windows::win32::window_handle(HWND(74 as *mut _));
        let mut registry = NativeWindowRegistry::new();
        registry.register(invisible);
        let mut observed = gate_observation(invisible);
        observed.state.visible = false;
        assert!(registry.promote(observed, std::process::id()).is_none());
        assert!(registry.contains(invisible));
        assert!(!registry.is_reported(invisible));
        assert!(
            registry
                .promote(gate_observation(invisible), std::process::id())
                .is_some(),
            "a later eligible observation must promote retained inventory"
        );
    }

    #[test]
    fn promotion_tracks_adopted_non_child_window() {
        let native = crate::platform::windows::win32::window_handle(HWND(75 as *mut _));
        let mut registry = NativeWindowRegistry::new();
        registry.register(native);
        let mut observed = gate_observation(native);
        observed.state.is_root = false;

        assert!(matches!(
            registry.promote(observed, std::process::id()),
            Some(WindowNotification::Tracked { window_id, .. }) if window_id == native
        ));
        assert!(registry.is_reported(native));
    }

    #[test]
    fn only_the_newest_retained_focus_can_apply() {
        let first = crate::platform::windows::win32::window_handle(HWND(71 as *mut _));
        let second = crate::platform::windows::win32::window_handle(HWND(72 as *mut _));
        let mut registry = NativeWindowRegistry::new();
        registry.register(first);
        registry.register(second);
        let older = dome_core::core_handle::FocusTrace::new("older", Some(42));
        let newer = dome_core::core_handle::FocusTrace::new("newer", Some(42));

        assert!(registry.observe_focus(first, older).is_none());
        assert!(registry.observe_focus(second, newer).is_none());
        report(&mut registry, first);
        assert!(registry.take_applicable_focus(first).is_none());
        report(&mut registry, second);
        assert!(matches!(
            registry.take_applicable_focus(second),
            Some(WindowNotification::FocusChanged(id, trace))
                if id == second && trace == newer
        ));

        let applied = dome_core::core_handle::FocusTrace::new("applied", Some(42));
        assert!(matches!(
            registry.observe_focus(second, applied),
            Some(WindowNotification::FocusChanged(id, trace))
                if id == second && trace == applied
        ));
        let third = crate::platform::windows::win32::window_handle(HWND(73 as *mut _));
        registry.register(third);
        let latest = dome_core::core_handle::FocusTrace::new("latest", Some(42));
        assert!(registry.observe_focus(third, latest).is_none());
        report(&mut registry, third);
        assert!(matches!(
            registry.take_applicable_focus(third),
            Some(WindowNotification::FocusChanged(id, trace))
                if id == third && trace == latest
        ));
    }

    #[test]
    fn complete_removed_handle_rejects_reads_until_registered_again() {
        let native = crate::platform::windows::win32::window_handle(HWND(71 as *mut _));
        let mut registry = NativeWindowRegistry::new();
        let retired = registry.register(native);
        report(&mut registry, native);
        let frame = PixelRect::new(30, 40, 500, 400);
        let observed_at = Instant::now();
        registry.consume(&NativeEvent::WindowDestroyed(native));
        assert!(
            registry
                .complete_with_elevation(
                    observation(retired),
                    frame,
                    monitor(),
                    None,
                    observed_at,
                    false
                )
                .is_none()
        );
        assert!(
            registry
                .complete_placement(retired, observed_at, Some(placement()))
                .is_none()
        );
        let replacement = registry.register(native);
        report(&mut registry, native);
        assert!(
            matches!(registry.complete_with_elevation(observation(replacement), frame, monitor(), Some(observed_at), observed_at, false), Some(WindowNotification::WindowObserved { window, rect, monitor: observed_monitor, dragged_at: Some(time), .. }) if observed_monitor == monitor() && window.id == replacement && window.metadata.title.as_deref() == Some("observed title") && rect == frame && time == observed_at)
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
            report(&mut registry, native);
            registry.consume(&hidden);
            assert!(
                registry
                    .complete_with_elevation(
                        observation(window),
                        frame,
                        monitor(),
                        None,
                        Instant::now(),
                        false
                    )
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
                matches!(registry.complete_with_elevation(stale, frame, monitor(), None, Instant::now(), false), Some(WindowNotification::WindowObserved { window: observed, .. }) if observed.id == window && observed.state.visible && !observed.state.cloaked)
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
        report(&mut registry, native);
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
        let result =
            registry.complete_with_elevation(obs, frame, monitor(), None, Instant::now(), false);
        assert!(
            matches!(&result, Some(WindowNotification::WindowObserved { window: observed, .. }) if !observed.state.minimized),
            "cached minimized=true must not override per-read minimized=false: {result:?}"
        );

        registry.consume(&NativeEvent::WindowRestored { hwnd_id: native });
        let mut obs = observation(window);
        obs.state.minimized = true;
        let result =
            registry.complete_with_elevation(obs, frame, monitor(), None, Instant::now(), false);
        assert!(
            matches!(&result, Some(WindowNotification::WindowObserved { window: observed, .. }) if observed.state.minimized),
            "cached minimized=false must not override per-read minimized=true: {result:?}"
        );
    }
}
