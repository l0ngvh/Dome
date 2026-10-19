use crate::UnitKind;
use crate::core::{
    WindowId,
    hub::{FloatWindowPlacement, HubAccess},
    matcher::{WindowMatcher, WindowMode},
    node::{PixelRect, WorkspaceId},
    slot::SlotId,
};

#[derive(Debug)]
pub(super) struct FloatWindows<U: UnitKind> {
    windows: Vec<(WindowId, PixelRect<U>)>,
}

impl<U: UnitKind> Default for FloatWindows<U> {
    fn default() -> Self {
        Self {
            windows: Vec::new(),
        }
    }
}

impl<U: UnitKind> FloatWindows<U> {
    pub(super) fn allocate_slots<V: UnitKind>(
        hub: &mut HubAccess<V>,
        ws_id: WorkspaceId,
        matchers: &[WindowMatcher],
    ) -> Vec<SlotId> {
        matchers
            .iter()
            .map(|matcher| {
                hub.slots
                    .allocate(matcher.clone(), ws_id, WindowMode::Float)
            })
            .collect()
    }

    /// Pushes the window on top without selecting float focus.
    pub(super) fn attach(&mut self, window_id: WindowId, border_box: PixelRect<U>) {
        self.windows.push((window_id, border_box));
    }

    /// Returns the border box of the removed window, or `None` when it is not a member.
    pub(super) fn detach(&mut self, window_id: WindowId) -> Option<PixelRect<U>> {
        let pos = self.position(window_id)?;
        let (_, border_box) = self.windows.remove(pos);
        Some(border_box)
    }

    /// Raises a member without changing logical selection.
    pub(super) fn focus(&mut self, window_id: WindowId) -> bool {
        let Some(pos) = self.position(window_id) else {
            return false;
        };
        let entry = self.windows.remove(pos);
        self.windows.push(entry);
        true
    }

    pub(super) fn contains(&self, window_id: WindowId) -> bool {
        self.position(window_id).is_some()
    }

    pub(super) fn topmost(&self) -> Option<WindowId> {
        self.windows.last().map(|&(id, _)| id)
    }

    /// Excludes floats wholly outside the work area or with empty content after border inset.
    pub(super) fn collect_placements(
        &self,
        hub: &HubAccess<U>,
        ws_id: WorkspaceId,
        selected: Option<WindowId>,
    ) -> Vec<FloatWindowPlacement<U>> {
        let monitor = hub.workspaces.get(ws_id).monitor;
        let screen = hub.monitors.get(monitor).work_area;
        let border = hub.border(monitor);
        self.windows
            .iter()
            .filter_map(|&(id, border_box)| {
                let visible_border_box = border_box.clip(screen)?;
                let content_box = border_box.inset_by(border);
                if content_box.is_empty() {
                    return None;
                }
                Some(FloatWindowPlacement {
                    id: hub.windows.get(id).handle,
                    corner_radius: hub.windows.get(id).corner_radius,
                    border_box,
                    visible_border_box,
                    is_highlighted: selected == Some(id),
                })
            })
            .collect()
    }

    pub(super) fn export<V: UnitKind>(&self, hub: &HubAccess<V>) -> Vec<WindowMatcher> {
        self.windows
            .iter()
            .map(|&(id, _)| hub.windows.get(id).metadata.to_window_matcher())
            .collect()
    }

    pub(super) fn clear(&mut self) -> Vec<(WindowId, PixelRect<U>)> {
        std::mem::take(&mut self.windows)
    }

    fn position(&self, window_id: WindowId) -> Option<usize> {
        self.windows.iter().position(|&(id, _)| id == window_id)
    }
}
