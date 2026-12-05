use super::observations::{NativeAppObservation, NativeWindowObservation};
use super::window_operations::WindowOperations;
use super::{AppObservation, NativeWindowServer, WindowNotification, WindowObservation};
use anyhow::{Context, Result};
use dome_core::{Dimension, FractionalCoordinate, FractionalLength, Logical, WindowHandle};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CFType};
use objc2_core_graphics::{
    CGWindowID, CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowBounds, kCGWindowLayer,
    kCGWindowNumber, kCGWindowOwnerPID,
};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(PartialEq)]
pub(in crate::platform::macos) struct SampledWindow {
    pub(in crate::platform::macos) window: WindowHandle,
    pub(in crate::platform::macos) frame: Dimension<Logical>,
    pub(in crate::platform::macos) level: i32,
}

#[derive(PartialEq)]
pub(in crate::platform::macos) struct OrderedWindowSample {
    pub(in crate::platform::macos) front_to_back: Vec<SampledWindow>,
}

impl NativeWindowServer {
    pub(super) async fn register_current_windows(self: &std::rc::Rc<Self>) -> Result<()> {
        let applications = self.native_services.applications().await?;
        let apps = applications
            .iter()
            .map(|app| (app.pid, app.visible))
            .collect();
        let windows = self.native_services.current_native_windows().await;
        self.reconcile_current_windows(apps, windows)?;
        let (sender, suspended) = {
            let state = self.state.borrow();
            (state.sender.clone(), state.suspended.clone())
        };
        for app in applications {
            self.applications
                .lock()
                .expect("Accessibility pool lock")
                .register(app, sender.clone(), suspended.clone())?;
        }
        let reads = {
            let state = self.state.borrow();
            let pool = self.applications.lock().expect("Accessibility pool lock");
            pool.applications()
                .filter(|(pid, _)| state.apps.get(pid) == Some(&true))
                .map(|(_, application)| {
                    let reply = application.read_windows(Vec::new());
                    let application: Rc<dyn WindowOperations> = Rc::new(application);
                    async move { (application, reply.await) }
                })
                .collect::<Vec<_>>()
        };
        let owner = std::rc::Rc::downgrade(self);
        tokio::task::spawn_local(async move {
            let results = futures::future::join_all(reads).await;
            let membership = {
                let Some(server) = owner.upgrade() else {
                    return;
                };
                server.native_services.current_native_windows()
            };
            let windows = match membership.await {
                Ok(windows) => windows,
                Err(error) => {
                    tracing::warn!(operation = "current_native_windows", %error, "Discovery inventory failed after Accessibility read");
                    return;
                }
            };
            let Some(server) = owner.upgrade() else {
                return;
            };
            for (application, result) in results {
                let Some(observation) = result.ok().flatten() else {
                    continue;
                };
                for window in observation.listed {
                    if windows.get(&window.cg_id) == Some(&window.pid) {
                        server.acquire_window(
                            translate_observation(WindowHandle::new(window.cg_id as isize), window),
                            application.clone(),
                        );
                    }
                }
            }
        });
        Ok(())
    }

    pub(super) fn refresh_all_observers(&self) {
        self.state.borrow_mut().observed_pids.clear();
        for (process_id, application) in self
            .applications
            .lock()
            .expect("Accessibility pool lock")
            .applications()
        {
            if let Err(error) = application.refresh_observer() {
                tracing::warn!(process_id, operation = "refresh_observer", %error, "Failed to refresh Accessibility observer");
            }
        }
    }

    pub(super) fn acquire_focused_window(
        &self,
        focused: &super::NativeFocusedWindow,
        application: Rc<dyn WindowOperations>,
    ) -> Option<WindowHandle> {
        let id = WindowHandle::new(focused.cg_id as isize);
        if self.records.borrow().contains_key(&id) {
            return Some(id);
        }
        if !focused.valid
            || focused.pid as u32 == std::process::id()
            || self.state.borrow().apps.get(&focused.pid) != Some(&true)
        {
            return None;
        }
        let first_sight_border_box =
            focused
                .position
                .zip(focused.size)
                .map(|((x, y), (width, height))| {
                    dome_core::PixelRect::from_dimension(dome_core::Dimension::new(
                        x, y, width, height,
                    ))
                });
        self.clear_retained_focus();
        self.install_record(id, focused.pid, application);
        self.emit(WindowNotification::Tracked(super::TrackObservation {
            id,
            pid: focused.pid,
            first_sight_border_box,
            title: focused.title.clone(),
        }));
        Some(id)
    }

    pub(super) fn observe_inventory_attributes(&self, app: &AppObservation) {
        let mut observations = HashMap::new();
        for window in app.listed.iter().chain(app.requested.values()) {
            if window.pid == app.pid {
                observations
                    .entry(window.id)
                    .or_insert_with(|| window.clone());
            }
        }
        for window in observations.into_values() {
            self.emit_attributes_ready(window);
        }
    }

    fn acquire_window(&self, window: WindowObservation, application: Rc<dyn WindowOperations>) {
        if !self.records.borrow().contains_key(&window.id) {
            tracing::trace!(window_handle = %window.id, process_id = window.pid, valid = window.valid, minimized = ?window.minimized, native_fullscreen = ?window.native_fullscreen, observed_rectangle = ?window.rect, role = ?window.role, subrole = ?window.subrole, has_title = window.metadata.title.is_some(), is_root = ?window.is_root, position_settable = ?window.position_settable, size_settable = ?window.size_settable, main_settable = ?window.main_settable, application_visible = ?self.state.borrow().apps.get(&window.pid), "Native discovery candidate");
        }
        if !window.valid
            || window.pid as u32 == std::process::id()
            || self.state.borrow().apps.get(&window.pid) != Some(&true)
        {
            return;
        }
        match window.minimized {
            super::AttributeOutcome::Value(true) => return,
            super::AttributeOutcome::MessagingFailure => return,
            super::AttributeOutcome::Value(false) | super::AttributeOutcome::ReportedAbsent => {}
        }
        match self.process_id(window.id) {
            Some(process_id) if process_id != window.pid => return,
            Some(_) => {}
            None => {
                self.install_record(window.id, window.pid, application);
                let track = super::TrackObservation {
                    id: window.id,
                    pid: window.pid,
                    first_sight_border_box: window.rect.filter(|rect| !rect.is_empty()),
                    title: window.metadata.title.clone(),
                };
                self.emit(WindowNotification::Tracked(track));
                tracing::debug!(window_handle = %window.id, process_id = window.pid, observed_rectangle = ?window.rect, "Native discovery candidate accepted");
            }
        }
        self.apply_retained_focus(window.id);
        self.emit_attributes_ready(window);
    }

    fn emit_attributes_ready(&self, window: WindowObservation) {
        if !window.attributes_ready() {
            return;
        }
        let should_emit = self
            .records
            .borrow()
            .get(&window.id)
            .is_some_and(|record| record.process_id == window.pid && !record.attributes_ready);
        if !should_emit {
            return;
        }
        if let Some(record) = self.records.borrow_mut().get_mut(&window.id) {
            record.attributes_ready = true;
        }
        self.emit(WindowNotification::AttributesReady(window));
    }

    fn retire_absent_records(&self, cg_windows: &HashMap<CGWindowID, i32>) {
        let absent: Vec<WindowHandle> = self
            .records
            .borrow()
            .iter()
            .filter_map(|(&id, record)| {
                (cg_windows.get(&(id.get() as CGWindowID)) != Some(&record.process_id))
                    .then_some(id)
            })
            .collect();
        if absent.is_empty() {
            return;
        }
        for id in absent {
            tracing::debug!(window_handle = %id, process_id = ?self.process_id(id), reason = "absent_or_owner_changed_in_core_graphics_inventory", "Retiring native window identity");
            self.retire_window(id.get() as CGWindowID);
        }
    }
}

impl NativeWindowServer {
    pub(super) fn requested_native_ids(&self, ids: &[WindowHandle]) -> Vec<CGWindowID> {
        let records = self.records.borrow();
        ids.iter()
            .filter(|id| records.contains_key(id))
            .filter_map(|id| CGWindowID::try_from(id.get()).ok())
            .collect()
    }

    pub(super) fn retire_app(&self, pid: i32) {
        tracing::debug!(process_id = pid, "Retiring native application identities");
        self.applications
            .lock()
            .expect("Accessibility pool lock")
            .remove(pid);
        let ids = self
            .records
            .borrow()
            .iter()
            .filter_map(|(&id, record)| (record.process_id == pid).then_some(id))
            .collect::<Vec<_>>();
        for id in ids {
            self.clear_retained_focus_for_window(id);
            self.retire_window(id.get() as CGWindowID);
        }
        self.clear_retained_focus_for_process(pid);
    }

    pub(super) fn eligible(&self, native_id: CGWindowID, pid: i32) -> bool {
        self.state.borrow().apps.get(&pid) == Some(&true)
            && self
                .records
                .borrow()
                .get(&WindowHandle::new(native_id as isize))
                .is_some_and(|record| record.process_id == pid)
    }

    pub(super) fn accept_focus(&self, window: &super::NativeFocusedWindow) -> Option<WindowHandle> {
        let eligible = window.valid && self.eligible(window.cg_id, window.pid);
        tracing::trace!(window_handle = %WindowHandle::new(window.cg_id as isize), process_id = window.pid, minimized = ?window.minimized, valid = window.valid, eligible, "Native focus eligibility evaluated");
        if !eligible {
            tracing::debug!(window_handle = %WindowHandle::new(window.cg_id as isize), process_id = window.pid,
                reason = "invalid_element_application_hidden_or_identity_retired", "Completed focus observation rejected");
        }
        eligible.then_some(WindowHandle::new(window.cg_id as isize))
    }

    pub(super) fn accept_app_at(
        &self,
        native: NativeAppObservation,
        read_started_at: tokio::time::Instant,
    ) -> Option<AppObservation> {
        let (observation, retired) =
            filter_completed_app(native, &self.state.borrow().apps, read_started_at, |id| {
                self.records
                    .borrow()
                    .get(&id)
                    .map(|record| record.process_id)
            })?;
        for id in retired {
            self.retire_window(id);
        }
        Some(observation)
    }

    fn reconcile_current_windows(
        &self,
        apps: HashMap<i32, bool>,
        windows: Result<HashMap<CGWindowID, i32>>,
    ) -> Result<()> {
        let windows = windows?;
        let terminated = self
            .state
            .borrow()
            .apps
            .keys()
            .filter(|pid| !apps.contains_key(pid))
            .copied()
            .collect::<Vec<_>>();
        for pid in terminated {
            self.retire_app(pid);
            if self.state.borrow_mut().apps.remove(&pid) == Some(true) {
                self.emit(WindowNotification::AppRemoved { pid });
            }
        }
        self.retire_absent_records(&windows);
        let mut state = self.state.borrow_mut();
        for (pid, visible) in apps {
            let previous = state.apps.insert(pid, visible);
            if previous != Some(visible) {
                tracing::info!(process_id = pid, previous_visible = ?previous, visible, source_event = "application_inventory", "Application visibility changed");
            }
            if !visible && previous != Some(false) {
                state.movement.remove(&pid);
                state.emit(WindowNotification::AppRemoved { pid });
            }
        }
        Ok(())
    }

    fn retire_window(&self, native_id: CGWindowID) {
        let handle = WindowHandle::new(native_id as isize);
        self.clear_retained_focus_for_window(handle);
        let record = self.records.borrow_mut().remove(&handle);
        if let Some(record) = &record {
            tracing::debug!(window_handle = %handle, process_id = record.process_id, "Native window identity retired");
            if let Err(error) = record.application.forget_window(native_id) {
                tracing::debug!(window_handle = %handle, process_id = record.process_id, operation = "forget_window", reason = "identity_retired", %error, "Accessibility cleanup request not delivered");
            }
        }
        if record.is_some() {
            self.emit(WindowNotification::WindowRemoved(handle));
        }
    }
}

pub(in crate::platform::macos) fn read_border_windows() -> Result<OrderedWindowSample> {
    let windows = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0)
        .context("Core Graphics border sample unavailable")?;
    decode_border_windows(unsafe { windows.cast_unchecked::<CFType>() })
}

fn decode_border_windows(windows: &CFArray<CFType>) -> Result<OrderedWindowSample> {
    let mut front_to_back = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for window in windows {
        let dictionary = window
            .downcast_ref::<CFDictionary>()
            .context("Core Graphics window entry is not a dictionary")?;
        let dictionary = unsafe { dictionary.cast_unchecked::<CFType, CFType>() };
        let number = |key: &CFType| {
            dictionary
                .get(key)
                .and_then(|value| value.downcast::<CFNumber>().ok())
                .and_then(|value| value.as_i64())
                .context("Core Graphics window numeric field unavailable")
        };
        let cg_number = number(unsafe { kCGWindowNumber }.as_ref())?;
        let cg_number = u32::try_from(cg_number)?;
        let pid = number(unsafe { kCGWindowOwnerPID }.as_ref())?;
        let _pid = i32::try_from(pid)?;
        let level = i32::try_from(number(unsafe { kCGWindowLayer }.as_ref())?)?;
        anyhow::ensure!(seen.insert(cg_number), "Duplicate Core Graphics identity");
        let bounds = dictionary
            .get(unsafe { kCGWindowBounds }.as_ref())
            .and_then(|value| value.downcast::<CFDictionary>().ok())
            .context("Window bounds unavailable")?;
        let bounds = unsafe { bounds.cast_unchecked::<CFType, CFType>() };
        let coordinate = |key: &str| -> Result<f64> {
            let key = CFString::from_str(key);
            let value = bounds
                .get(key.as_ref())
                .and_then(|value| value.downcast::<CFNumber>().ok())
                .and_then(|value| value.as_f64())
                .context("Window bound unavailable")?;
            anyhow::ensure!(value.is_finite(), "Nonfinite window bounds");
            Ok(value)
        };
        let (x, y, width, height) = (
            coordinate("X")?,
            coordinate("Y")?,
            coordinate("Width")?,
            coordinate("Height")?,
        );
        anyhow::ensure!(
            width >= 0.0 && height >= 0.0 && (x + width).is_finite() && (y + height).is_finite(),
            "Invalid window bounds"
        );
        front_to_back.push(SampledWindow {
            window: WindowHandle::new(cg_number as isize),
            frame: Dimension::new(
                FractionalCoordinate::new(x),
                FractionalCoordinate::new(y),
                FractionalLength::new(width),
                FractionalLength::new(height),
            ),
            level,
        });
    }
    Ok(OrderedWindowSample { front_to_back })
}

fn filter_completed_app(
    native: NativeAppObservation,
    apps: &HashMap<i32, bool>,
    read_started_at: tokio::time::Instant,
    process_id: impl Fn(WindowHandle) -> Option<i32>,
) -> Option<(AppObservation, Vec<CGWindowID>)> {
    tracing::trace!(
        process_id = native.pid,
        listed_count = native.listed.len(),
        requested_count = native.requested_ids.len(),
        invalid_count = native.invalid.len(),
        "Accessibility inventory read completed"
    );
    if apps.get(&native.pid) != Some(&true) {
        tracing::debug!(process_id = native.pid, visible = ?apps.get(&native.pid), reason = "application_hidden_or_removed", "Completed Accessibility inventory rejected");
        return None;
    }
    let eligible = |id, pid| {
        apps.get(&pid) == Some(&true) && process_id(WindowHandle::new(id as isize)) == Some(pid)
    };
    let retired = native
        .invalid
        .into_iter()
        .filter(|&id| {
            eligible(id, native.pid) && !native.listed.iter().any(|window| window.cg_id == id)
        })
        .collect::<Vec<_>>();
    let translate_id = |id| {
        if retired.contains(&id) {
            None
        } else {
            let handle = WindowHandle::new(id as isize);
            (process_id(handle) == Some(native.pid)).then_some(handle)
        }
    };
    let translate = |window: NativeWindowObservation| {
        if !eligible(window.cg_id, window.pid) {
            tracing::debug!(window_handle = %WindowHandle::new(window.cg_id as isize), process_id = window.pid, reason = "owner_changed_retired_or_application_hidden", "Completed Accessibility window observation rejected");
            return None;
        }
        let id = translate_id(window.cg_id)?;
        Some(translate_observation(id, window))
    };
    let requested = native
        .requested
        .into_values()
        .filter_map(|window| {
            let window = translate(window)?;
            Some((window.id, window))
        })
        .collect();
    let listed = native.listed.into_iter().filter_map(translate).collect();
    let requested_ids = native
        .requested_ids
        .into_iter()
        .filter_map(translate_id)
        .collect();
    Some((
        AppObservation::new(
            native.pid,
            listed,
            requested,
            requested_ids,
            read_started_at,
        ),
        retired,
    ))
}

fn translate_observation(id: WindowHandle, native: NativeWindowObservation) -> WindowObservation {
    WindowObservation {
        id,
        pid: native.pid,
        metadata: native.metadata,
        valid: native.valid,
        minimized: native.minimized,
        native_fullscreen: native.native_fullscreen,
        role: native.role,
        subrole: native.subrole,
        is_root: native.is_root,
        position_settable: native.position_settable,
        size_settable: native.size_settable,
        main_settable: native.main_settable,
        rect: native.rect,
        corner_radius: native.corner_radius,
    }
}

#[cfg(test)]
pub(in crate::platform::macos) mod test_windows;

#[cfg(test)]
mod tests {
    use super::test_windows::observed_window;
    use super::*;
    use dome_core::PixelRect;

    fn server() -> (
        Rc<NativeWindowServer>,
        tokio::sync::mpsc::UnboundedReceiver<WindowNotification>,
    ) {
        server_with_services(crate::platform::macos::appkit::SimulatedNativeServices::new())
    }

    pub(super) fn server_with_services(
        services: crate::platform::macos::appkit::SimulatedNativeServices,
    ) -> (
        Rc<NativeWindowServer>,
        tokio::sync::mpsc::UnboundedReceiver<WindowNotification>,
    ) {
        use crate::platform::macos::EventSender;
        let (sender, events) = EventSender::channel();
        NativeWindowServer::new(
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            Box::new(services),
            sender,
            events,
        )
    }

    pub(super) fn acquire(
        server: &NativeWindowServer,
        number: u32,
        windows: &crate::platform::macos::window_server::SimulatedWindowServer,
    ) {
        server.state.borrow_mut().apps.insert(-41, true);
        server.acquire_window(
            translate_observation(
                WindowHandle::new(number as isize),
                observed_window(number, -41, "Document"),
            ),
            Rc::new(windows.clone()),
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn focused_acquisition_tracks_without_inventory_completion() {
        use crate::platform::macos::window_server::{
            AttributeOutcome, NativeFocusedWindow, SimulatedWindowServer,
        };
        use dome_core::{FractionalCoordinate, FractionalLength};
        let id = WindowHandle::new(41);
        let (server, mut notifications) = server();
        let rectangle = PixelRect::new(10, 20, 300, 200);
        let windows = SimulatedWindowServer::new(&[(id, rectangle)]);
        server.state.borrow_mut().apps.insert(-41, true);
        let focused = NativeFocusedWindow {
            cg_id: 41,
            minimized: AttributeOutcome::Value(false),
            pid: -41,
            valid: true,
            title: Some("Focused document".into()),
            is_native_fullscreen: None,
            position: Some((
                FractionalCoordinate::new(10.0),
                FractionalCoordinate::new(20.0),
            )),
            size: Some((FractionalLength::new(300.0), FractionalLength::new(200.0))),
        };

        assert_eq!(
            server.acquire_focused_window(&focused, Rc::new(windows)),
            Some(id)
        );
        assert!(server.contains_window(id));
        assert!(
            matches!(notifications.try_recv(), Ok(WindowNotification::Tracked(window)) if window.id == id && window.first_sight_border_box == Some(rectangle))
        );
        assert!(notifications.try_recv().is_err());
        assert_eq!(server.accept_focus(&focused), Some(id));

        let mut invalid_focused = focused;
        invalid_focused.valid = false;
        assert_eq!(server.accept_focus(&invalid_focused), None);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn retained_focus_is_forwarded_when_natural_acquisition_resolves_the_gate() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let rectangle = PixelRect::new(10, 20, 300, 200);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[(id, rectangle)]);
        server.state.borrow_mut().apps.insert(-41, true);
        server.retain_focus(
            id,
            -41,
            dome_core::core_handle::FocusTrace::new("inconclusive_minimized_read", Some(41)),
        );
        let mut incomplete = observed_window(41, -41, "Document");
        incomplete.minimized =
            crate::platform::macos::window_server::AttributeOutcome::MessagingFailure;

        server.acquire_window(
            translate_observation(id, incomplete),
            Rc::new(windows.clone()),
        );
        assert!(!server.contains_window(id));
        assert!(notifications.try_recv().is_err());

        server.acquire_window(
            translate_observation(id, observed_window(41, -41, "Document")),
            Rc::new(windows.clone()),
        );

        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == id
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Focus {
                id: focused,
                minimized: false,
                ..
            }) if focused == id
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == id
        ));
        assert!(server.retained_focus.borrow().is_none());
        assert!(
            windows
                .take_submissions()
                .iter()
                .all(|(_, operation)| *operation != "focus")
        );

        server.retain_focus(
            id,
            -41,
            dome_core::core_handle::FocusTrace::new("retired_before_acquisition", Some(41)),
        );
        server.retire_window(41);
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::WindowRemoved(removed)) if removed == id
        ));
        assert!(server.retained_focus.borrow().is_none());

        server.acquire_window(
            translate_observation(id, observed_window(41, -41, "Document")),
            Rc::new(SimulatedWindowServer::new(&[(id, rectangle)])),
        );
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == id
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == id
        ));
        assert!(notifications.try_recv().is_err());
    }

    #[test]
    fn admission_does_not_submit_native_focus() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let rectangle = PixelRect::new(10, 20, 300, 200);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[(id, rectangle)]);
        server.state.borrow_mut().apps.insert(-41, true);
        server.retain_focus(
            id,
            -41,
            dome_core::core_handle::FocusTrace::new("retained_focus", Some((-41_i32) as u32)),
        );

        server.acquire_window(
            translate_observation(id, observed_window(41, -41, "Document")),
            Rc::new(windows.clone()),
        );
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == id
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Focus { id: focused, .. }) if focused == id
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == id
        ));
        assert!(
            windows
                .take_submissions()
                .iter()
                .all(|(_, operation)| *operation != "focus")
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn newer_retained_focus_supersedes_an_older_window() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let older = WindowHandle::new(41);
        let newer = WindowHandle::new(42);
        let rectangle = PixelRect::new(10, 20, 300, 200);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[(older, rectangle), (newer, rectangle)]);
        server.state.borrow_mut().apps.insert(-41, true);
        server.retain_focus(
            older,
            -41,
            dome_core::core_handle::FocusTrace::new("older_inconclusive_focus", Some(41)),
        );
        server.retain_focus(
            newer,
            -41,
            dome_core::core_handle::FocusTrace::new("newer_inconclusive_focus", Some(42)),
        );

        server.acquire_window(
            translate_observation(older, observed_window(41, -41, "Older")),
            Rc::new(windows.clone()),
        );
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == older
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == older
        ));
        assert!(notifications.try_recv().is_err());

        server.acquire_window(
            translate_observation(newer, observed_window(42, -41, "Newer")),
            Rc::new(windows),
        );
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == newer
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Focus { id, .. }) if id == newer
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == newer
        ));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn confirmed_minimized_window_is_admitted_after_a_later_restore_observation() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let rectangle = PixelRect::new(10, 20, 300, 200);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[(id, rectangle)]);
        server.state.borrow_mut().apps.insert(-41, true);
        let mut minimized = observed_window(41, -41, "Document");
        minimized.minimized = crate::platform::macos::window_server::AttributeOutcome::Value(true);

        server.acquire_window(
            translate_observation(id, minimized),
            Rc::new(windows.clone()),
        );
        assert!(!server.contains_window(id));
        assert!(notifications.try_recv().is_err());

        server.acquire_window(
            translate_observation(id, observed_window(41, -41, "Document")),
            Rc::new(windows),
        );
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == id
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == id
        ));
        assert!(server.contains_window(id));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn minimized_inventory_preserves_an_unrelated_retained_focus() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let focused = WindowHandle::new(41);
        let minimized = WindowHandle::new(42);
        let rectangle = PixelRect::new(10, 20, 300, 200);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[
            (focused, rectangle),
            (minimized, PixelRect::new(20, 30, 300, 200)),
        ]);
        server.state.borrow_mut().apps.insert(-41, true);
        let trace = dome_core::core_handle::FocusTrace::new(
            "inconclusive_minimized_read",
            Some((-41_i32) as u32),
        );
        server.retain_focus(focused, -41, trace);

        let mut minimized_observation = observed_window(42, -41, "Minimized");
        minimized_observation.minimized =
            crate::platform::macos::window_server::AttributeOutcome::Value(true);
        server.acquire_window(
            translate_observation(minimized, minimized_observation),
            Rc::new(windows.clone()),
        );
        assert!(notifications.try_recv().is_err());

        server.acquire_window(
            translate_observation(focused, observed_window(41, -41, "Focused")),
            Rc::new(windows),
        );
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == focused
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Focus { id, .. }) if id == focused
        ));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == focused
        ));
        assert!(server.retained_focus.borrow().is_none());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn inventory_completion_is_emitted_once_after_initial_role_read_failure() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let rectangle = PixelRect::new(10, 20, 300, 200);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[(id, rectangle)]);
        server.state.borrow_mut().apps.insert(-41, true);
        let mut incomplete = translate_observation(id, observed_window(41, -41, "Document"));
        incomplete.role = crate::platform::macos::window_server::AttributeOutcome::MessagingFailure;
        incomplete.subrole =
            crate::platform::macos::window_server::AttributeOutcome::ReportedAbsent;
        incomplete.metadata.role = None;
        incomplete.metadata.subrole = Some(dome_core::AttributeValue::Absent);
        server.acquire_window(incomplete, Rc::new(windows.clone()));
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::Tracked(window)) if window.id == id
        ));
        assert!(notifications.try_recv().is_err());

        let mut complete = translate_observation(id, observed_window(41, -41, "Document"));
        complete.subrole = crate::platform::macos::window_server::AttributeOutcome::ReportedAbsent;
        complete.metadata.subrole = Some(dome_core::AttributeValue::Absent);
        let inventory = AppObservation::new(
            -41,
            vec![complete.clone()],
            HashMap::from([(id, complete.clone())]),
            [id].into(),
            tokio::time::Instant::now(),
        );
        server.observe_inventory_attributes(&inventory);
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window))
                if window.id == id
                    && window.metadata.role
                        == Some(dome_core::AttributeValue::Value("AXWindow".into()))
                    && window.metadata.subrole == Some(dome_core::AttributeValue::Absent)
        ));
        server.observe_inventory_attributes(&inventory);
        server.acquire_window(complete, Rc::new(windows));
        assert!(notifications.try_recv().is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn acquisition_uses_supplied_application_for_reads_and_close() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let (server, mut notifications) = server();
        let supplied = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
        let other = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
        supplied.set_title(id, Some("Submitted application".into()));
        acquire(&server, 41, &supplied);
        acquire(&server, 41, &other);
        assert!(
            matches!(notifications.try_recv(), Ok(WindowNotification::Tracked(window)) if window.id == id)
        );
        assert!(matches!(
            notifications.try_recv(),
            Ok(WindowNotification::AttributesReady(window)) if window.id == id
        ));
        assert!(notifications.try_recv().is_err());
        server.state.borrow_mut().apps.insert(-42, true);
        server.acquire_window(
            translate_observation(id, observed_window(41, -42, "Different owner")),
            Rc::new(other.clone()),
        );
        assert!(notifications.try_recv().is_err());
        assert_eq!(
            server.read_title(id).await,
            Some(Some("Submitted application".into()))
        );
        server.close(id).unwrap();
        assert!(!supplied.exists(id));
        assert!(other.exists(id));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn complete_inventory_retains_offscreen_window_and_failure_but_empty_success_retires() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[(id, PixelRect::new(9000, 9000, 300, 200))]);
        windows.set_title(id, Some("Offscreen".into()));
        acquire(&server, 41, &windows);
        notifications.try_recv().unwrap();
        notifications.try_recv().unwrap();
        server
            .reconcile_current_windows(HashMap::from([(-41, true)]), Ok(HashMap::from([(41, -41)])))
            .unwrap();
        assert_eq!(server.read_title(id).await, Some(Some("Offscreen".into())));
        assert!(
            server
                .reconcile_current_windows(
                    HashMap::new(),
                    Err(anyhow::anyhow!("undecodable inventory"))
                )
                .is_err()
        );
        assert_eq!(server.read_title(id).await, Some(Some("Offscreen".into())));
        assert!(notifications.try_recv().is_err());
        server
            .reconcile_current_windows(HashMap::from([(-41, true)]), Ok(HashMap::new()))
            .unwrap();
        assert!(
            matches!(notifications.try_recv(), Ok(WindowNotification::WindowRemoved(removed)) if removed == id)
        );
        assert!(server.read_title(id).await.is_none());
        assert!(windows.exists(id));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn acquisition_rejects_missing_native_prerequisites_then_accepts_valid_observation() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        for missing in ["valid", "own_pid", "visible", "application"] {
            let id = WindowHandle::new(41);
            let (server, mut notifications) = server();
            let windows = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
            let mut window = observed_window(41, -41, "Document");
            match missing {
                "valid" => window.valid = false,
                "own_pid" => window.pid = std::process::id() as i32,
                "geometry" => window.rect = None,
                "nonempty" => window.rect = Some(PixelRect::new(10, 20, 0, 200)),
                "visible" | "application" => {}
                _ => unreachable!(),
            }
            if missing != "application" {
                server
                    .state
                    .borrow_mut()
                    .apps
                    .insert(window.pid, missing != "visible");
            }
            server.acquire_window(translate_observation(id, window), Rc::new(windows.clone()));
            assert!(notifications.try_recv().is_err(), "{missing}");
            assert!(server.read_title(id).await.is_none(), "{missing}");
            acquire(&server, 41, &windows);
            assert!(
                matches!(notifications.try_recv(), Ok(WindowNotification::Tracked(window)) if window.id == id),
                "{missing}"
            );
            assert!(matches!(
                notifications.try_recv(),
                Ok(WindowNotification::AttributesReady(window)) if window.id == id
            ));
        }
    }

    #[test]
    fn filter_failed_retained_read_with_listed_window_preserves_listed_observation() {
        let listed = WindowHandle::new(10);
        let absent = WindowHandle::new(11);
        let native = NativeAppObservation {
            pid: 4,
            listed: vec![observed_window(10, 4, "Still listed")],
            requested: HashMap::new(),
            requested_ids: vec![10, 11],
            invalid: vec![10, 11],
        };
        let (result, retired) = filter_completed_app(
            native,
            &HashMap::from([(4, true)]),
            tokio::time::Instant::now(),
            |id| HashMap::from([(listed, 4), (absent, 4)]).get(&id).copied(),
        )
        .unwrap();
        assert_eq!(retired, [11]);
        assert_eq!(
            result
                .listed
                .iter()
                .map(|window| (window.id, window.metadata.title.as_deref()))
                .collect::<Vec<_>>(),
            [(listed, Some("Still listed"))]
        );
        assert_eq!(
            result.requested_ids,
            std::collections::HashSet::from([listed])
        );
    }
}
