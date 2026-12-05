use crate::UnitKind;
use crate::core::{
    Hub, WindowId,
    hub::HubAccess,
    matcher::{WindowMatcher, WindowMode},
    node::{LayoutMembership, WorkspaceId},
    slot::SlotId,
};

/// The fullscreen windows of one workspace. Only the topmost one shows.
#[derive(Debug, Default)]
pub(super) struct FullscreenWindows {
    /// Bottom to top.
    windows: Vec<WindowId>,
}

impl FullscreenWindows {
    pub(super) fn allocate_slots<U: UnitKind>(
        hub: &mut HubAccess<U>,
        ws_id: WorkspaceId,
        matchers: &[WindowMatcher],
    ) -> Vec<SlotId> {
        matchers
            .iter()
            .map(|matcher| {
                hub.slots
                    .allocate(matcher.clone(), ws_id, WindowMode::Fullscreen)
            })
            .collect()
    }

    /// Pushes the window on top. The caller handles a window that is already fullscreen.
    pub(super) fn attach(&mut self, window_id: WindowId) {
        self.windows.push(window_id);
    }

    pub(super) fn detach(&mut self, window_id: WindowId) -> bool {
        let Some(pos) = self.position(window_id) else {
            return false;
        };
        self.windows.remove(pos);
        true
    }

    pub(super) fn contains(&self, window_id: WindowId) -> bool {
        self.windows.contains(&window_id)
    }

    pub(super) fn topmost(&self) -> Option<WindowId> {
        self.windows.last().copied()
    }

    /// One matcher per fullscreen window from its live metadata, bottom to top.
    pub(super) fn export<U: UnitKind>(&self, hub: &HubAccess<U>) -> Vec<WindowMatcher> {
        self.windows
            .iter()
            .map(|&id| hub.windows.get(id).require_metadata().to_window_matcher())
            .collect()
    }

    /// Returns the fullscreen windows bottom to top, which is the order to attach them again.
    pub(super) fn clear(&mut self) -> Vec<WindowId> {
        std::mem::take(&mut self.windows)
    }

    fn position(&self, window_id: WindowId) -> Option<usize> {
        self.windows.iter().position(|&id| id == window_id)
    }
}

impl<U: crate::UnitKind> Hub<U> {
    #[tracing::instrument(skip(self, now))]
    pub(crate) fn set_fullscreen(
        &mut self,
        handle: crate::WindowHandle,
        now: tokio::time::Instant,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            tracing::debug!(window_handle = %handle, operation = "set_fullscreen", reason = "unknown_window", "Core observation ignored");
            return;
        };
        let LayoutMembership::Attached { workspace } =
            self.access.windows.get(window_id).membership
        else {
            tracing::debug!(window_handle = %handle, %window_id, operation = "set_fullscreen", reason = "not_attached", "Core observation ignored");
            return;
        };
        let prior_mode = self.window_display_mode(window_id, workspace);
        if !matches!(
            prior_mode,
            crate::publication::DisplayMode::Tiling | crate::publication::DisplayMode::Float
        ) {
            tracing::debug!(window_handle = %handle, %window_id, workspace = %workspace, ?prior_mode, operation = "set_fullscreen", reason = "ineligible_mode", "Core fullscreen entry ignored");
            return;
        }
        self.strategies.for_workspace_mut(workspace).set_fullscreen(
            &mut self.access,
            window_id,
            now,
        );
        self.reveal_selection(workspace);
        let mode = self.window_display_mode(window_id, workspace);
        if mode != prior_mode {
            tracing::info!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace, ?prior_mode, ?mode, operation = "set_fullscreen", "Core fullscreen entered");
        } else {
            tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace, ?mode, operation = "set_fullscreen", reason = "mode_unchanged", "Core fullscreen request left mode unchanged");
        }
    }

    #[tracing::instrument(skip(self, now))]
    pub(crate) fn unset_fullscreen(
        &mut self,
        handle: crate::WindowHandle,
        now: tokio::time::Instant,
    ) {
        let Some(window_id) = self.window_id(handle) else {
            tracing::debug!(window_handle = %handle, operation = "unset_fullscreen", reason = "unknown_window", "Core observation ignored");
            return;
        };
        let LayoutMembership::Attached { workspace } =
            self.access.windows.get(window_id).membership
        else {
            tracing::debug!(window_handle = %handle, %window_id, operation = "unset_fullscreen", reason = "not_attached", "Core observation ignored");
            return;
        };
        let prior_mode = self.window_display_mode(window_id, workspace);
        if prior_mode != crate::publication::DisplayMode::Fullscreen {
            tracing::debug!(window_handle = %handle, %window_id, workspace = %workspace, ?prior_mode, operation = "unset_fullscreen", reason = "ineligible_mode", "Core fullscreen exit ignored");
            return;
        }
        let target = self
            .strategies
            .for_workspace_mut(workspace)
            .unset_fullscreen(&mut self.access, window_id, now);
        if let Some(target) = target {
            self.promote_mode_transition_target(workspace, target, now);
        }
        self.reveal_selection(workspace);
        let mode = self.window_display_mode(window_id, workspace);
        if mode != prior_mode {
            tracing::info!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace, ?prior_mode, ?mode, operation = "unset_fullscreen", "Core fullscreen exited");
        } else {
            tracing::debug!(window_handle = %self.window_handle(window_id), %window_id, workspace = %workspace, ?mode, operation = "unset_fullscreen", reason = "mode_unchanged", "Core fullscreen request left mode unchanged");
        }
    }
}
