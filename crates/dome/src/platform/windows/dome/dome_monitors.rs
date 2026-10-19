use crate::platform::windows::win32::MonitorInfo;
use dome_core::{MonitorHandle, Physical, ReportedMonitor};

/// Among monitors marked primary, picks the one with the lowest handle.
/// When no monitor is primary, picks the lowest handle overall.
pub(in crate::platform::windows) fn select_primary(monitors: &[MonitorInfo]) -> MonitorHandle {
    monitors
        .iter()
        .min_by_key(|monitor| (!monitor.is_primary, monitor.handle))
        .expect("nonempty monitor list")
        .handle
}

/// Rejects duplicate handles and nonpositive or nonfinite scale values.
pub(in crate::platform::windows) fn validate_monitors(monitors: &[MonitorInfo]) -> bool {
    let mut seen = std::collections::HashSet::new();
    for info in monitors {
        if !seen.insert(info.handle) {
            tracing::warn!(
                operation = "read_monitors",
                result = "retaining_previous_topology",
                monitor_handle = %info.handle,
                "Duplicate monitor handle in enumeration",
            );
            return false;
        }
        if let Some(scale) = info.scale
            && (!scale.is_finite() || scale <= 0.0)
        {
            tracing::warn!(
                operation = "read_monitors",
                result = "retaining_previous_topology",
                monitor_handle = %info.handle,
                scale,
                "Nonpositive or nonfinite monitor scale in enumeration",
            );
            return false;
        }
    }
    true
}

impl From<&MonitorInfo> for ReportedMonitor<Physical> {
    fn from(info: &MonitorInfo) -> Self {
        Self {
            handle: info.handle,
            device_name: info.name.clone(),
            bounds: info.bounds,
            work_area: info.work_area,
            scale: info.scale,
            cg_display_id: None,
            gdi_device: Some(info.gdi_device.clone()),
        }
    }
}
