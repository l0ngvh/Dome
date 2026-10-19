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
    pub window: WindowHandle,
    pub frame: Dimension<Logical>,
    pub level: i32,
}

#[derive(PartialEq)]
pub(in crate::platform::macos) struct OrderedWindowSample {
    pub front_to_back: Vec<SampledWindow>,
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

    pub(super) fn acquire_window(
        &self,
        window: WindowObservation,
        application: Rc<dyn WindowOperations>,
    ) {
        if !self.records.borrow().contains_key(&window.id) {
            tracing::trace!(window_handle = %window.id, process_id = window.pid, valid = window.valid, minimized = ?window.minimized, native_fullscreen = ?window.native_fullscreen, observed_rectangle = ?window.rect, role = ?window.role, subrole = ?window.subrole, has_title = window.metadata.title.is_some(), is_root = window.is_root, position_settable = window.position_settable, size_settable = window.size_settable, main_settable = window.main_settable, application_visible = ?self.state.borrow().apps.get(&window.pid), "Native discovery candidate");
        }
        if !window.valid
            || window.pid as u32 == std::process::id()
            || self.state.borrow().apps.get(&window.pid) != Some(&true)
        {
            return;
        }
        let Some(_rect) = window.rect.filter(|rect| !rect.is_empty()) else {
            tracing::trace!(window_handle = %window.id, process_id = window.pid, reason = "empty_or_missing_rectangle", "Native discovery candidate rejected");
            return;
        };
        match self.process_id(window.id) {
            Some(process_id) if process_id != window.pid => return,
            Some(_) => {}
            None => {
                self.install_record(window.id, window.pid, application);
                tracing::debug!(window_handle = %window.id, process_id = window.pid, observed_rectangle = ?window.rect, "Native discovery candidate accepted");
            }
        }
        self.emit(WindowNotification::Acquired(window));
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
}

impl NativeWindowServer {
    pub(super) fn requested_native_ids(&self, ids: &[WindowHandle]) -> Vec<CGWindowID> {
        let records = self.records.borrow();
        ids.iter()
            .filter(|id| records.contains_key(id))
            .filter_map(|id| CGWindowID::try_from(id.get()).ok())
            .collect()
    }

    pub(super) fn reconcile_current_windows(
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

    pub(super) fn retire_window(&self, native_id: CGWindowID) {
        let handle = WindowHandle::new(native_id as isize);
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
            self.retire_window(id.get() as CGWindowID);
        }
        self.state.borrow_mut().observed_pids.remove(&pid);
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
        let eligible = self.eligible(window.cg_id, window.pid);
        tracing::trace!(window_handle = %WindowHandle::new(window.cg_id as isize), process_id = window.pid, minimized = window.minimized, eligible, "Native focus eligibility evaluated");
        if !eligible {
            tracing::debug!(window_handle = %WindowHandle::new(window.cg_id as isize), process_id = window.pid,
                reason = "application_hidden_or_identity_retired", "Completed focus observation rejected");
        }
        eligible.then_some(WindowHandle::new(window.cg_id as isize))
    }

    pub(super) fn accept_app_at(
        &self,
        native: NativeAppObservation,
        read_started_at: std::time::Instant,
    ) -> Option<AppObservation> {
        let (mut observation, retired) =
            filter_completed_app(native, &self.state.borrow().apps, |id| {
                self.records
                    .borrow()
                    .get(&id)
                    .map(|record| record.process_id)
            })?;
        observation.read_started_at = read_started_at;
        for id in retired {
            self.retire_window(id);
        }
        Some(observation)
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
            std::time::Instant::now(),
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
mod receive_tests;
#[cfg(test)]
pub(in crate::platform::macos) mod test_windows;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::macos::window_server::WindowMetadata;
    use dome_core::{FractionalLength, PixelRect};

    pub(super) fn observed_window(
        native_id: u32,
        pid: i32,
        title: &str,
    ) -> NativeWindowObservation {
        NativeWindowObservation {
            cg_id: native_id,
            pid,
            metadata: WindowMetadata {
                title: Some(title.into()),
                app_name: Some("Editor".into()),
                bundle_id: None,
            },
            valid: true,
            minimized: Some(false),
            native_fullscreen: Some(false),
            role: Some("AXWindow".into()),
            subrole: Some("AXStandardWindow".into()),
            is_root: true,
            position_settable: true,
            size_settable: true,
            main_settable: true,
            rect: Some(PixelRect::new(10, 20, 300, 200)),
            corner_radius: Some(FractionalLength::new(12.0)),
        }
    }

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
            matches!(notifications.try_recv(), Ok(WindowNotification::Acquired(window)) if window.id == id)
        );
        assert!(
            matches!(notifications.try_recv(), Ok(WindowNotification::Acquired(window)) if window.id == id)
        );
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
    async fn completed_read_cannot_admit_missing_or_retired_identity() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let (server, mut notifications) = server();
        let windows = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
        windows.set_title(id, Some("Retained".into()));
        acquire(&server, 41, &windows);
        notifications.try_recv().unwrap();
        let completed = server
            .accept_app_at(
                NativeAppObservation {
                    pid: -41,
                    listed: vec![
                        observed_window(41, -41, "Retained"),
                        observed_window(42, -41, "Unacquired"),
                    ],
                    requested: HashMap::from([
                        (41, observed_window(41, -41, "Retained")),
                        (42, observed_window(42, -41, "Unacquired")),
                    ]),
                    requested_ids: vec![41, 42],
                    invalid: vec![],
                },
                std::time::Instant::now(),
            )
            .unwrap();
        assert_eq!(
            completed
                .listed
                .iter()
                .map(|window| window.id)
                .collect::<Vec<_>>(),
            [id]
        );
        assert!(server.read_title(WindowHandle::new(42)).await.is_none());
        server
            .reconcile_current_windows(HashMap::from([(-41, true)]), Ok(HashMap::new()))
            .unwrap();
        assert!(
            matches!(notifications.try_recv(), Ok(WindowNotification::WindowRemoved(removed)) if removed == id)
        );
        assert!(server.read_title(id).await.is_none());
        let completed = server
            .accept_app_at(
                NativeAppObservation {
                    pid: -41,
                    listed: vec![observed_window(41, -41, "Too late")],
                    requested: HashMap::new(),
                    requested_ids: vec![41],
                    invalid: vec![],
                },
                std::time::Instant::now(),
            )
            .unwrap();
        assert!(completed.listed.is_empty());
        assert!(completed.requested_ids.is_empty());
        assert!(notifications.try_recv().is_err());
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
    async fn hidden_application_rejects_reads_and_show_reuses_supplied_record() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        let id = WindowHandle::new(41);
        let (server, _notifications) = server();
        let windows = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
        windows.set_title(id, Some("Retained application".into()));
        acquire(&server, 41, &windows);
        server.process_event(super::super::NativeEvent::AppHidden { pid: -41 });
        assert!(
            server
                .accept_app_at(
                    NativeAppObservation {
                        pid: -41,
                        listed: vec![observed_window(41, -41, "Hidden")],
                        requested: HashMap::new(),
                        requested_ids: vec![41],
                        invalid: vec![],
                    },
                    std::time::Instant::now(),
                )
                .is_none()
        );
        assert!(server.read_title(id).await.is_none());
        server.process_event(super::super::NativeEvent::AppShown { pid: -41 });
        assert_eq!(
            server.read_title(id).await,
            Some(Some("Retained application".into()))
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn acquisition_rejects_missing_native_prerequisites_then_accepts_valid_observation() {
        use crate::platform::macos::window_server::SimulatedWindowServer;
        for missing in [
            "valid",
            "own_pid",
            "visible",
            "application",
            "geometry",
            "nonempty",
        ] {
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
                matches!(notifications.try_recv(), Ok(WindowNotification::Acquired(window)) if window.id == id),
                "{missing}"
            );
        }
    }

    async fn settle_movement(server: &Rc<NativeWindowServer>) {
        let generation = server.state.borrow().movement[&-41].0;
        server
            .receive(super::super::NativeEvent::MovementSettled {
                pid: -41,
                generation,
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn movement_settlement_acquires_without_compositor_and_distinguishes_real_callback() {
        use super::super::{NativeEvent, SystemObservation};
        use crate::platform::macos::window_server::SimulatedWindowServer;
        use std::time::Duration;

        tokio::task::LocalSet::new()
            .run_until(async {
                for real_callback in [false, true] {
                    let id = WindowHandle::new(41);
                    let (server, mut notifications) = server();
                    let windows =
                        SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
                    acquire(&server, 41, &windows);
                    notifications.try_recv().unwrap();
                    let mut reads = server
                        .applications
                        .lock()
                        .unwrap()
                        .register_controlled_reads(-41);
                    if real_callback {
                        server
                            .receive(NativeEvent::WindowMovedOrResized { pid: -41 })
                            .await;
                        assert!(matches!(
                            notifications.try_recv(),
                            Ok(WindowNotification::MovementStarted { pid: -41 })
                        ));
                        let prompt = reads.recv().await.unwrap();
                        assert_eq!(prompt.ids, [41]);
                        assert!(prompt.reply.send(Ok(None)).is_ok());
                    } else {
                        server.state.borrow_mut().observed_pids.insert(-41);
                        let events =
                            server
                                .state
                                .borrow_mut()
                                .refresh_observers(&SystemObservation {
                                    apps: vec![],
                                    terminated_pids: vec![],
                                    hidden_pids: vec![],
                                });
                        for event in events {
                            server.schedule(event);
                        }
                        assert!(matches!(
                            notifications.try_recv(),
                            Ok(WindowNotification::MovementStarted { pid: -41 })
                        ));
                    }
                    let scheduled_at = std::time::Instant::now();
                    settle_movement(&server).await;
                    assert!(matches!(
                        notifications.try_recv(),
                        Ok(WindowNotification::MovementStopped { pid: -41 })
                    ));
                    assert!(notifications.try_recv().is_err());

                    acquire(&server, 42, &windows);
                    notifications.try_recv().unwrap();
                    let read = tokio::time::timeout(Duration::from_secs(1), reads.recv())
                        .await
                        .unwrap()
                        .unwrap();
                    let submitted_by = std::time::Instant::now();
                    assert_eq!(
                        read.ids,
                        [41],
                        "settlement captures handles before the spawned read runs"
                    );
                    assert!(
                        notifications.try_recv().is_err(),
                        "settlement does not await the native read"
                    );
                    server
                        .receive(NativeEvent::WindowMovedOrResized { pid: -41 })
                        .await;
                    assert!(matches!(
                        notifications.try_recv(),
                        Ok(WindowNotification::MovementStarted { pid: -41 })
                    ));
                    assert!(
                        read.reply
                            .send(Ok(Some(NativeAppObservation {
                                pid: -41,
                                listed: vec![observed_window(41, -41, "After settling")],
                                requested: HashMap::new(),
                                requested_ids: read.ids,
                                invalid: vec![],
                            })))
                            .is_ok()
                    );
                    let notification =
                        tokio::time::timeout(Duration::from_secs(1), notifications.recv())
                            .await
                            .unwrap()
                            .unwrap();
                    let WindowNotification::PostMovementGeometryObserved { app } = notification
                    else {
                        panic!("expected movement geometry");
                    };
                    assert_eq!(app.listed[0].id, id);
                    assert!(
                        app.read_started_at >= scheduled_at && app.read_started_at <= submitted_by
                    );
                    let prompt = reads.recv().await.unwrap();
                    assert_eq!(prompt.ids.len(), 2);
                    assert!(prompt.reply.send(Ok(None)).is_ok());
                    assert!(reads.try_recv().is_err());
                    server.close_applications().unwrap();
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn movement_settlement_survives_unavailable_failed_and_cancelled_reads() {
        use super::super::NativeEvent;
        use crate::platform::macos::window_server::SimulatedWindowServer;
        use std::time::Duration;

        tokio::task::LocalSet::new()
            .run_until(async {
                for outcome in ["missing_application", "unavailable", "failed", "cancelled"] {
                    let id = WindowHandle::new(41);
                    let (server, mut notifications) = server();
                    let windows =
                        SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
                    acquire(&server, 41, &windows);
                    notifications.try_recv().unwrap();
                    let mut reads = (outcome != "missing_application").then(|| {
                        server
                            .applications
                            .lock()
                            .unwrap()
                            .register_controlled_reads(-41)
                    });
                    server
                        .receive(NativeEvent::WindowMovedOrResized { pid: -41 })
                        .await;
                    notifications.try_recv().unwrap();
                    if let Some(reads) = &mut reads {
                        let prompt = reads.recv().await.unwrap();
                        assert!(prompt.reply.send(Ok(None)).is_ok());
                    }
                    let acquisition = tokio::task::LocalSet::new();
                    acquisition
                        .run_until(async {
                            settle_movement(&server).await;
                            assert!(matches!(
                                notifications.try_recv(),
                                Ok(WindowNotification::MovementStopped { pid: -41 })
                            ));
                            if let Some(reads) = &mut reads {
                                let read =
                                    tokio::time::timeout(Duration::from_secs(1), reads.recv())
                                        .await
                                        .unwrap()
                                        .unwrap();
                                match outcome {
                                    "unavailable" => assert!(read.reply.send(Ok(None)).is_ok()),
                                    "failed" => assert!(
                                        read.reply
                                            .send(Err(anyhow::anyhow!("read failed")))
                                            .is_ok()
                                    ),
                                    "cancelled" => drop(read.reply),
                                    _ => unreachable!(),
                                }
                            }
                        })
                        .await;
                    tokio::time::timeout(Duration::from_secs(1), acquisition)
                        .await
                        .expect("settled acquisition must finish after its reply completes");
                    assert!(notifications.try_recv().is_err(), "{outcome}");
                    assert!(server.contains_window(id));
                    server.close_applications().unwrap();
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn movement_reads_all_application_windows_promptly_and_rejects_stale_results() {
        use super::super::NativeEvent;
        use crate::platform::macos::window_server::SimulatedWindowServer;
        use std::time::{Duration, Instant};

        tokio::task::LocalSet::new().run_until(async {
            for outcome in ["current", "retired", "wrong_owner", "hidden", "missing", "suspended"] {
                let first = WindowHandle::new(41);
                let second = WindowHandle::new(42);
                let (server, mut notifications) = server();
                let initial = PixelRect::new(10, 20, 300, 200);
                let changed = PixelRect::new(100, 120, 400, 300);
                let windows = SimulatedWindowServer::new(&[(first, initial), (second, initial)]);
                acquire(&server, 41, &windows);
                acquire(&server, 42, &windows);
                notifications.try_recv().unwrap();
                notifications.try_recv().unwrap();
                let mut reads = server.applications.lock().unwrap().register_controlled_reads(-41);
                let scheduled_at = Instant::now();
                let acquisition = tokio::task::LocalSet::new();
                acquisition.run_until(async {
                    if outcome == "suspended" {
                        server.state.borrow().suspended.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    server.receive(NativeEvent::WindowMovedOrResized { pid: -41 }).await;
                    if outcome == "suspended" {
                        assert!(notifications.try_recv().is_err());
                        return;
                    }
                    assert!(matches!(notifications.try_recv(), Ok(WindowNotification::MovementStarted { pid: -41 })));
                    let read = tokio::time::timeout(Duration::from_secs(1), reads.recv()).await.unwrap().unwrap();
                    assert_eq!(read.ids.into_iter().collect::<std::collections::HashSet<_>>(), [41, 42].into());
                    assert!(server.state.borrow().movement.contains_key(&-41), "read starts before settlement");
                    assert!(notifications.try_recv().is_err(), "no callback geometry is published");
                    if outcome == "retired" {
                        server.reconcile_current_windows(HashMap::from([(-41, true)]), Ok(HashMap::from([(42, -41)]))).unwrap();
                        assert!(matches!(notifications.try_recv(), Ok(WindowNotification::WindowRemoved(id)) if id == first));
                    } else if outcome == "hidden" {
                        server.state.borrow_mut().apps.insert(-41, false);
                    }
                    let mut observed = observed_window(41, if outcome == "wrong_owner" { -42 } else { -41 }, "Fresh");
                    observed.rect = Some(changed);
                    observed.minimized = None;
                    observed.native_fullscreen = Some(true);
                    assert!(read.reply.send(Ok(Some(NativeAppObservation {
                        pid: -41,
                        listed: vec![],
                        requested: if outcome == "missing" { HashMap::new() } else { HashMap::from([(41, observed), (42, observed_window(42, -41, "Sibling"))]) },
                        requested_ids: vec![41, 42], invalid: vec![],
                    }))).is_ok());
                }).await;
                tokio::time::timeout(Duration::from_secs(1), acquisition).await.unwrap();
                let mut observed = Vec::new();
                while let Ok(notification) = notifications.try_recv() {
                    let WindowNotification::ImmediateMovementObserved(window) = notification else { panic!("unexpected movement result") };
                    assert!(window.read_started_at >= scheduled_at);
                    if window.id == first {
                        assert_eq!(window.rect, Some(changed));
                        assert_eq!(window.minimized, None);
                        assert_eq!(window.native_fullscreen, Some(true));
                    } else {
                        assert_eq!(window.minimized, Some(false));
                    }
                    observed.push(window.id);
                }
                observed.sort_by_key(|id| id.get());
                let expected = match outcome {
                    "current" => vec![first, second],
                    "retired" | "wrong_owner" => vec![second],
                    _ => vec![],
                };
                assert_eq!(observed, expected, "{outcome}");
                assert!(server.contains_window(second), "missing attributes do not retire membership");
                assert!(reads.try_recv().is_err());
                server.close_applications().unwrap();
            }
        }).await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn focus_hint_reads_current_focus_and_rejects_retired_results() {
        use super::super::{NativeEvent, NativeFocusedWindow};
        use crate::platform::macos::appkit::SimulatedNativeServices;
        use crate::platform::macos::window_server::SimulatedWindowServer;
        use std::time::{Duration, Instant};

        tokio::task::LocalSet::new().run_until(async {
            for retired in [false, true] {
                let services = SimulatedNativeServices::new();
                services.set_active(-41);
                let (server, mut notifications) = server_with_services(services);
                let id = WindowHandle::new(41);
                let windows = SimulatedWindowServer::new(&[(id, PixelRect::new(10, 20, 300, 200))]);
                acquire(&server, 41, &windows);
                notifications.try_recv().unwrap();
                let mut reads = server.applications.lock().unwrap().register_controlled_focus(-41);
                let trace = dome_core::core_handle::FocusTrace {
                    origin: "accessibility_callback", process_id: Some((-41_i32) as u32), started_at: Instant::now(),
                };
                let acquisition = tokio::task::LocalSet::new();
                acquisition.run_until(async {
                    let request = server.process_event(NativeEvent::FocusChanged { pid: -41, trace }).unwrap();
                    server.schedule(request);
                    let (read_trace, reply) = tokio::time::timeout(Duration::from_secs(1), reads.recv()).await.unwrap().unwrap();
                    assert_eq!(read_trace.started_at, trace.started_at);
                    assert_eq!(read_trace.process_id, trace.process_id);
                    assert!(notifications.try_recv().is_err(), "focus requires a fresh native reply");
                    if retired {
                        server.reconcile_current_windows(HashMap::from([(-41, true)]), Ok(HashMap::new())).unwrap();
                        assert!(matches!(notifications.try_recv(), Ok(WindowNotification::WindowRemoved(removed)) if removed == id));
                    }
                    assert!(reply.send(Ok(Some(NativeFocusedWindow {
                        cg_id: 41, pid: -41, minimized: false, is_native_fullscreen: Some(false), position: None, size: None,
                    }))).is_ok());
                }).await;
                tokio::time::timeout(Duration::from_secs(1), acquisition).await.unwrap();
                if retired {
                    assert!(notifications.try_recv().is_err());
                } else {
                    assert!(matches!(notifications.try_recv(), Ok(WindowNotification::Focus { id: focused, trace: delivered, .. }) if focused == id && delivered.started_at == trace.started_at));
                }
                server.close_applications().unwrap();
            }
        }).await;
    }

    #[test]
    fn filter_completed_read_after_removal_or_owner_change_excludes_stale_windows() {
        let current = WindowHandle::new(12);
        let windows = [
            observed_window(10, 4, "Removed"),
            observed_window(11, 4, "Old owner"),
            observed_window(12, 4, "Current"),
        ];
        let native = NativeAppObservation {
            pid: 4,
            listed: windows.to_vec(),
            requested: windows
                .into_iter()
                .map(|window| (window.cg_id, window))
                .collect(),
            requested_ids: vec![10, 11, 12],
            invalid: vec![10, 11],
        };
        let (result, retired) =
            filter_completed_app(native, &HashMap::from([(4, true), (5, true)]), |id| {
                HashMap::from([(WindowHandle::new(11), 5), (current, 4)])
                    .get(&id)
                    .copied()
            })
            .unwrap();
        assert_eq!(
            result
                .listed
                .iter()
                .map(|window| window.id)
                .collect::<Vec<_>>(),
            [current]
        );
        assert_eq!(
            result.requested.keys().copied().collect::<Vec<_>>(),
            [current]
        );
        assert_eq!(
            result.requested[&current].metadata.title.as_deref(),
            Some("Current")
        );
        assert_eq!(
            result.listed[0].rect,
            Some(PixelRect::new(10, 20, 300, 200))
        );
        assert!(retired.is_empty());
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
        let (result, retired) = filter_completed_app(native, &HashMap::from([(4, true)]), |id| {
            HashMap::from([(listed, 4), (absent, 4)]).get(&id).copied()
        })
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

    #[test]
    fn filter_completed_read_after_application_hides_or_terminates_returns_no_observation() {
        for apps in [HashMap::from([(4, false)]), HashMap::new()] {
            let native = NativeAppObservation {
                pid: 4,
                listed: vec![observed_window(10, 4, "Old document")],
                requested: HashMap::new(),
                requested_ids: vec![10],
                invalid: vec![],
            };
            assert!(
                filter_completed_app(native, &apps, |id| (id == WindowHandle::new(10))
                    .then_some(4))
                .is_none()
            );
        }
    }
}

#[cfg(test)]
mod border_sample_tests {
    use super::*;
    use objc2_core_foundation::CFRetained;

    fn row(
        number: i64,
        pid: i64,
        level: i64,
        width: f64,
    ) -> CFRetained<CFDictionary<CFType, CFType>> {
        let bounds = CFDictionary::<CFType, CFType>::from_slices(
            &[
                CFString::from_str("X").as_ref(),
                CFString::from_str("Y").as_ref(),
                CFString::from_str("Width").as_ref(),
                CFString::from_str("Height").as_ref(),
            ],
            &[
                CFNumber::new_f64(-23.5).as_ref(),
                CFNumber::new_f64(10.25).as_ref(),
                CFNumber::new_f64(width).as_ref(),
                CFNumber::new_f64(70.5).as_ref(),
            ],
        );
        CFDictionary::<CFType, CFType>::from_slices(
            &[
                unsafe { kCGWindowNumber }.as_ref(),
                unsafe { kCGWindowOwnerPID }.as_ref(),
                unsafe { kCGWindowBounds }.as_ref(),
                unsafe { kCGWindowLayer }.as_ref(),
            ],
            &[
                CFNumber::new_i64(number).as_ref(),
                CFNumber::new_i64(pid).as_ref(),
                bounds.as_ref(),
                CFNumber::new_i64(level).as_ref(),
            ],
        )
    }

    #[test]
    fn decode_border_sample_preserves_order_levels_fractional_bounds_and_empty_success() {
        let first = row(7, 9, 20, 100.25);
        let zero = row(8, 9, -1, 0.0);
        let array = CFArray::<CFType>::from_objects(&[first.as_ref(), zero.as_ref()]);
        let sample = decode_border_windows(&array).unwrap();
        assert_eq!(sample.front_to_back.len(), 2);
        assert_eq!(sample.front_to_back[0].window, WindowHandle::new(7));
        assert_eq!(sample.front_to_back[0].frame.x.value(), -23.5);
        assert_eq!(sample.front_to_back[0].frame.width.value(), 100.25);
        assert_eq!(sample.front_to_back[0].level, 20);
        assert_eq!(sample.front_to_back[1].window, WindowHandle::new(8));
        assert_eq!(sample.front_to_back[1].frame.width.value(), 0.0);
        assert_eq!(sample.front_to_back[1].level, -1);
        assert!(
            decode_border_windows(&CFArray::from_objects(&[]))
                .unwrap()
                .front_to_back
                .is_empty()
        );
    }

    #[test]
    fn decode_border_sample_rejects_entire_list_when_any_occluder_is_unknown() {
        let valid = row(1, 2, 0, 80.0);
        let missing = CFDictionary::<CFType, CFType>::from_slices(
            &[unsafe { kCGWindowNumber }.as_ref()],
            &[CFNumber::new_i64(9).as_ref()],
        );
        let not_dictionary = CFString::from_str("invalid occluder");
        let invalid = [
            row(-1, 2, 0, 80.0),
            row(i64::from(u32::MAX) + 1, 2, 0, 80.0),
            row(2, i64::from(i32::MAX) + 1, 0, 80.0),
            row(2, i64::from(i32::MIN) - 1, 0, 80.0),
            row(2, 2, i64::from(i32::MAX) + 1, 80.0),
            row(2, 2, i64::from(i32::MIN) - 1, 80.0),
            row(2, 2, 0, -1.0),
            row(2, 2, 0, f64::NAN),
            row(2, 2, 0, f64::INFINITY),
            row(1, 2, 0, 90.0),
            missing,
        ];
        for bad in invalid
            .iter()
            .map(|row| row.as_ref())
            .chain(std::iter::once(not_dictionary.as_ref()))
        {
            let array = CFArray::<CFType>::from_objects(&[valid.as_ref(), bad]);
            assert!(decode_border_windows(&array).is_err());
        }
    }
}
