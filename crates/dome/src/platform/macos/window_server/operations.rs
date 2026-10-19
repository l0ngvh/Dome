use std::collections::HashSet;
use tokio::time::Instant;

use dome_core::WindowHandle;
use futures::future::join_all;
use tracing::Instrument;

use super::{AppObservation, NativeFullscreenObservation, NativeWindowServer, SystemObservation};

impl NativeWindowServer {
    pub(super) async fn read_app_windows(
        &self,
        pid: i32,
        window_ids: &[WindowHandle],
        read_started_at: Instant,
    ) -> Option<AppObservation> {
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
            Ok(None) | Err(_) => return None,
        };
        self.accept_app_at(observation, read_started_at)
    }

    pub(super) async fn read_all_windows(
        &self,
        window_ids: &[WindowHandle],
        read_started_at: Instant,
    ) -> SystemObservation {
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
        self.refresh_system_observers(&observation);
        observation
    }

    pub(super) async fn read_focus(&self, pid: i32) -> Option<(WindowHandle, bool)> {
        let (_, focused) = read_current_focus(
            || async {
                self.native_services
                    .active(pid)
                    .await
                    .inspect_err(|error| {
                        tracing::warn!(%error, "Native application activity read failed");
                    })
                    .ok()?
                    .then_some(pid)
            },
            |pid| self.read_accessibility_focus(pid),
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
    pub(super) async fn read_focus_on_expiry(&self) -> Option<(WindowHandle, bool)> {
        let (_, focused) = read_current_focus(
            || async {
                self.native_services
                    .frontmost()
                    .await
                    .inspect_err(|error| {
                        tracing::warn!(%error, "Native frontmost application read failed");
                    })
                    .ok()
                    .flatten()
            },
            |pid| self.read_accessibility_focus(pid),
        )
        .await?;
        let id = self.accept_focus(&focused)?;
        self.records.borrow().contains_key(&id).then_some(())?;
        Some((id, focused.minimized))
    }

    pub(super) async fn read_native_fullscreen(
        &self,
        read_started_at: Instant,
    ) -> Option<NativeFullscreenObservation> {
        let (pid, focused) = read_current_focus(
            || async { self.native_services.frontmost().await.inspect_err(|error| {
                tracing::warn!(%error, "Native frontmost application read failed for fullscreen check");
            }).ok().flatten() },
            |pid| {
                self.read_accessibility_focus(pid)
                    .instrument(tracing::debug_span!("native_fullscreen_read", process_id = pid))
            },
        )
        .await?;
        let id = self.accept_focus(&focused)?;
        self.records.borrow().contains_key(&id).then_some(())?;
        Some(NativeFullscreenObservation::new(
            id,
            pid,
            focused.is_native_fullscreen,
            read_started_at,
            focused.position,
            focused.size,
        ))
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

    async fn read_accessibility_focus(&self, pid: i32) -> Option<super::NativeFocusedWindow> {
        tracing::Span::current().record("process_id", pid);
        let result = self
            .state
            .borrow()
            .pool
            .lock()
            .expect("Accessibility pool lock")
            .application(pid)?
            .read_focus();
        result.await.ok().flatten()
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
        tracing::debug!("Focus read found no current application");
        return None;
    };
    let Some(focused) = read(pid).await else {
        tracing::debug!(process_id = pid, "Focus read found no focused window");
        return None;
    };
    let current_process_id = current().await;
    (current_process_id == Some(pid)).then_some((pid, focused))
}
