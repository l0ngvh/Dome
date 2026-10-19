use dome_core::{Physical, PublishedState};

use crate::action::WorkspaceInfo;

pub(in crate::platform::windows) fn workspaces_from_published(
    state: &PublishedState<Physical>,
) -> Vec<WorkspaceInfo> {
    state
        .workspaces
        .iter()
        .map(|ws| {
            let is_visible = state.monitors.iter().any(|m| m.active_workspace == ws.id);
            let (monitor_name, cg_display_id, gdi_device, workspace_state) = match &ws.attachment {
                dome_core::Attachment::Attached => {
                    let monitor = state.monitors.iter().find(|m| m.handle == ws.monitor);
                    match monitor {
                        Some(m) => (
                            m.unique_name.clone(),
                            m.cg_display_id,
                            m.gdi_device.clone(),
                            crate::action::WorkspaceState::Attached,
                        ),
                        None => (
                            String::new(),
                            None,
                            None,
                            crate::action::WorkspaceState::Attached,
                        ),
                    }
                }
                dome_core::Attachment::Parked { origin } => (
                    origin.clone(),
                    None,
                    None,
                    crate::action::WorkspaceState::Parked,
                ),
            };
            WorkspaceInfo {
                name: ws.name.clone(),
                monitor: monitor_name,
                cg_display_id,
                gdi_device,
                state: workspace_state,
                is_focused: ws.id == state.focused_workspace,
                is_visible,
            }
        })
        .collect()
}
