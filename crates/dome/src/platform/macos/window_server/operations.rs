use std::collections::HashSet;
use std::time::Instant;

use dome_core::WindowHandle;
use futures::future::join_all;

use super::{AppObservation, NativeFullscreenObservation, NativeWindowServer, SystemObservation};

impl NativeWindowServer {
    pub(in crate::platform::macos) async fn read_app_windows(
        &self,
        pid: i32,
        window_ids: &[WindowHandle],
    ) -> Option<AppObservation> {
        let read_started_at = Instant::now();
        let result = {
            let state = self.state.borrow();
            let requested = self.requested_native_ids(window_ids);
            state
                .pool
                .lock()
                .expect("Accessibility pool lock")
                .application(pid)?
                .read_windows(requested)
        };
        let observation = match result.await {
            Ok(Some(observation)) => observation,
            Ok(None) => {
                tracing::trace!(
                    process_id = pid,
                    operation = "read_app_windows",
                    result = "unavailable",
                    "Application inventory unavailable"
                );
                return None;
            }
            Err(_) => return None,
        };
        self.accept_app_at(observation, read_started_at)
    }

    pub(super) async fn read_all_windows(&self, window_ids: &[WindowHandle]) -> SystemObservation {
        let read_started_at = Instant::now();
        let (results, observed) = {
            let state = self.state.borrow();
            let requested = self.requested_native_ids(window_ids);
            let results = state
                .pool
                .lock()
                .expect("Accessibility pool lock")
                .applications()
                .filter(|(pid, _)| state.apps.get(pid) == Some(&true))
                .map(|(_, app)| app.read_windows(requested.clone()))
                .collect::<Vec<_>>();
            let observed = state
                .observed_pids
                .iter()
                .copied()
                .chain(
                    self.records
                        .borrow()
                        .values()
                        .map(|record| record.process_id),
                )
                .collect::<HashSet<_>>();
            (results, observed)
        };
        let results = join_all(results).await;
        let apps = results
            .into_iter()
            .filter_map(|result| result.ok().flatten())
            .filter_map(|app| self.accept_app_at(app, read_started_at))
            .collect();
        let observation = {
            let state = self.state.borrow();
            SystemObservation {
                terminated_pids: observed
                    .into_iter()
                    .filter(|pid| !state.apps.contains_key(pid))
                    .collect(),
                hidden_pids: state
                    .apps
                    .iter()
                    .filter_map(|(&pid, &visible)| (!visible).then_some(pid))
                    .collect(),
                apps,
            }
        };
        tracing::trace!(terminated_process_ids = ?observation.terminated_pids, hidden_process_ids = ?observation.hidden_pids, application_count = observation.apps.len(), "System inventory completed");
        self.refresh_system_observers(&observation);
        observation
    }

    pub(super) async fn read_focus(
        &self,
        pid: i32,
        trace: dome_core::core_handle::FocusTrace,
    ) -> Option<(WindowHandle, bool)> {
        let (_, focused) = read_current_focus(
            || async { self.native_services.active(pid).await.inspect_err(|error| {
                tracing::warn!(process_id = pid, operation = "read_application_active", %error, "Native application activity read failed");
            }).ok()?.then_some(pid) },
            |pid| self.read_accessibility_focus(pid, trace),
        )
        .await?;
        let id = self.accept_focus(&focused)?;
        self.records
            .borrow()
            .contains_key(&id)
            .then_some((id, focused.minimized))
    }

    /// Reads the frontmost application's focused window without a known pid.
    /// Returns (handle, minimized) or None when no tracked focus is available.
    pub(in crate::platform::macos) async fn read_focus_on_expiry(
        &self,
        trace: dome_core::core_handle::FocusTrace,
    ) -> Option<(WindowHandle, bool)> {
        let (_, focused) = read_current_focus(
            || async { self.native_services.frontmost().await.inspect_err(|error| {
                tracing::warn!(operation = "read_frontmost_application", %error, "Native frontmost application read failed");
            }).ok().flatten() },
            |pid| self.read_accessibility_focus(pid, trace),
        )
        .await?;
        let id = self.accept_focus(&focused)?;
        self.records.borrow().contains_key(&id).then_some(())?;
        Some((id, focused.minimized))
    }

    async fn read_accessibility_focus(
        &self,
        pid: i32,
        trace: dome_core::core_handle::FocusTrace,
    ) -> Option<super::NativeFocusedWindow> {
        let trace = dome_core::core_handle::FocusTrace {
            process_id: Some(pid as u32),
            ..trace
        };
        let result = self
            .state
            .borrow()
            .pool
            .lock()
            .expect("Accessibility pool lock")
            .application(pid)?
            .read_focus(trace);
        result.await.ok().flatten()
    }

    pub(super) async fn read_native_fullscreen(&self) -> Option<NativeFullscreenObservation> {
        let read_started_at = Instant::now();
        let (pid, focused) = read_current_focus(
            || async { self.native_services.frontmost().await.inspect_err(|error| {
                tracing::warn!(operation = "read_frontmost_application", %error, "Native frontmost application read failed");
            }).ok().flatten() },
            |pid| self.read_accessibility_focus(pid, dome_core::core_handle::FocusTrace::new("native_fullscreen_read", Some(pid as u32))),
        )
        .await?;
        let id = self.accept_focus(&focused)?;
        self.records.borrow().contains_key(&id).then_some(())?;
        let mut observation = NativeFullscreenObservation::new(
            id,
            pid,
            focused.is_native_fullscreen,
            focused.position,
            focused.size,
        );
        observation.read_started_at = read_started_at;
        Some(observation)
    }

    pub(super) async fn read_title(&self, id: WindowHandle) -> Option<Option<String>> {
        let (native, pid, result) = {
            let records = self.records.borrow();
            let record = records.get(&id)?;
            let native = u32::try_from(id.get()).ok()?;
            (
                native,
                record.process_id,
                record.application.read_title(native),
            )
        };
        let title = result.await.ok()?;
        let eligible = self.eligible(native, pid);
        eligible.then_some(title)
    }
}

async fn read_current_focus<Current, Read>(
    current: impl Fn() -> Current,
    read: impl FnOnce(i32) -> Read,
) -> Option<(i32, super::NativeFocusedWindow)>
where
    Current: std::future::Future<Output = Option<i32>>,
    Read: std::future::Future<Output = Option<super::NativeFocusedWindow>>,
{
    let Some(pid) = current().await else {
        tracing::debug!(
            reason = "no_current_application",
            "Focus observation unavailable"
        );
        return None;
    };
    let Some(focused) = read(pid).await else {
        tracing::debug!(
            process_id = pid,
            reason = "no_focused_window",
            "Focus observation unavailable"
        );
        return None;
    };
    let current_process_id = current().await;
    if current_process_id != Some(pid) {
        tracing::debug!(process_id = pid, ?current_process_id, window_handle = %WindowHandle::new(focused.cg_id as isize), reason = "frontmost_application_changed", "Completed focus observation rejected");
    }
    (current_process_id == Some(pid)).then_some((pid, focused))
}

#[cfg(test)]
mod tests {
    use super::read_current_focus;
    use crate::platform::macos::window_server::NativeFocusedWindow;
    use futures::{FutureExt, channel::oneshot};
    use std::cell::Cell;

    #[tokio::test(flavor = "current_thread")]
    async fn read_focus_with_frontmost_change_during_held_read_discards_old_result() {
        for current_after_read in [Some(41), Some(42), None] {
            let current = Cell::new(Some(41));
            let (release, held) = oneshot::channel();
            let mut reading = Box::pin(read_current_focus(
                || std::future::ready(current.get()),
                |pid| async move {
                    assert_eq!(pid, 41);
                    held.await.expect("release held focus observation");
                    Some(NativeFocusedWindow {
                        cg_id: 900,
                        pid,
                        minimized: true,
                        is_native_fullscreen: Some(false),
                        position: None,
                        size: None,
                    })
                },
            ));
            assert!(reading.as_mut().now_or_never().is_none());
            current.set(current_after_read);
            release.send(()).unwrap();
            let result = reading.await;
            if current_after_read == Some(41) {
                let (pid, focused) = result.expect("unchanged frontmost retains observation");
                assert_eq!((pid, focused.cg_id, focused.minimized), (41, 900, true));
            } else {
                assert!(result.is_none());
            }
        }
    }
}
