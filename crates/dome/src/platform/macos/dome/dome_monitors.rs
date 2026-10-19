use crate::platform::macos::appkit::{MonitorInfo, MonitorObservation};
use dome_core::{Logical, ReportedMonitor};

impl From<&MonitorInfo> for ReportedMonitor<Logical> {
    fn from(info: &MonitorInfo) -> Self {
        ReportedMonitor {
            handle: dome_core::MonitorHandle::new(info.display_id as isize),
            device_name: info.name.clone(),
            bounds: info.bounds,
            work_area: info.work_area,
            scale: Some(info.backing_scale),
            cg_display_id: Some(info.display_id),
            gdi_device: None,
        }
    }
}

pub(in crate::platform::macos) fn select_primary(
    monitors: &[MonitorInfo],
) -> dome_core::MonitorHandle {
    monitors
        .iter()
        .find(|m| m.is_primary)
        .map(|m| dome_core::MonitorHandle::new(m.display_id as isize))
        .unwrap_or_else(|| dome_core::MonitorHandle::new(monitors[0].display_id as isize))
}

pub(in crate::platform::macos) fn process_monitor_read(
    result: anyhow::Result<Vec<MonitorObservation>>,
) -> Option<Vec<MonitorInfo>> {
    let monitors = match result {
        Ok(monitors) if !monitors.is_empty() => monitors,
        Ok(_) => return None,
        Err(error) => {
            tracing::warn!(operation = "enumerate_monitors", result = "retaining_previous_topology", %error, "Failed to enumerate monitors");
            return None;
        }
    };
    let mut infos: Vec<MonitorInfo> = monitors.into_iter().map(Into::into).collect();
    infos.sort_by_key(|monitor| monitor.display_id);

    let mut seen_ids = std::collections::HashSet::new();
    for info in &infos {
        if !seen_ids.insert(info.display_id) {
            tracing::warn!(
                operation = "enumerate_monitors",
                result = "retaining_previous_topology",
                display_id = info.display_id,
                "Duplicate display handle in monitor read"
            );
            return None;
        }
        if !info.backing_scale.is_finite() || info.backing_scale <= 0.0 {
            tracing::warn!(
                operation = "enumerate_monitors",
                result = "retaining_previous_topology",
                display_id = info.display_id,
                scale = info.backing_scale,
                "Nonpositive or nonfinite backing scale in monitor read"
            );
            return None;
        }
    }

    Some(infos)
}
