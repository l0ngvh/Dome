use super::{MonitorHandle, handle};
use dome_core::{Dimension, Physical, PixelRect};

use std::collections::HashMap;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

pub(in crate::platform::windows) enum DisplayEvent {
    DisplayChanged,
    WorkAreaChanged,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::platform::windows) struct MonitorInfo {
    pub(in crate::platform::windows) handle: MonitorHandle,
    /// Friendly display name, or the GDI device identifier when unavailable.
    pub(in crate::platform::windows) name: String,
    pub(in crate::platform::windows) gdi_device: String,
    pub(in crate::platform::windows) bounds: Dimension<Physical>,
    pub(in crate::platform::windows) work_area: PixelRect<Physical>,
    pub(in crate::platform::windows) is_primary: bool,
    pub(in crate::platform::windows) scale: Option<f64>,
}

const BASE_DPI: f64 = 96.0;

pub(in crate::platform::windows) fn get_all_monitors() -> anyhow::Result<Vec<MonitorInfo>> {
    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let observed = unsafe { &mut *(lparam.0 as *mut MonitorEnumeration) };
        let mut info = MONITORINFOEXW {
            monitorInfo: windows::Win32::Graphics::Gdi::MONITORINFO {
                cbSize: size_of::<MONITORINFOEXW>() as u32,
                ..Default::default()
            },
            ..Default::default()
        };

        if unsafe { GetMonitorInfoW(hmonitor, &mut info.monitorInfo) }.as_bool() {
            observed.record(hmonitor, &info, scale_for_monitor(hmonitor));
        } else {
            tracing::warn!(monitor_handle = %super::monitor_handle(hmonitor), operation = "GetMonitorInfoW", result = "omitted", "Monitor geometry unavailable during enumeration");
        }
        BOOL(1)
    }

    let mut observed = MonitorEnumeration {
        monitors: Vec::new(),
    };

    let success = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut observed as *mut _ as isize),
        )
    };
    anyhow::ensure!(success.as_bool(), "EnumDisplayMonitors failed");
    Ok(observed.finish(display_devices_by_gdi_device()))
}

struct MonitorEnumeration {
    monitors: Vec<MonitorInfo>,
}

impl MonitorEnumeration {
    fn record(&mut self, hmonitor: HMONITOR, info: &MONITORINFOEXW, scale: anyhow::Result<f64>) {
        let scale = scale.and_then(|scale| {
            anyhow::ensure!(scale.is_finite() && scale > 0.0, "Invalid monitor scale");
            Ok(scale)
        });
        let scale = match scale {
            Ok(scale) => Some(scale),
            Err(error) => {
                tracing::warn!(monitor_handle = %super::monitor_handle(hmonitor), %error, operation = "read_monitor_scale", fallback_scale = 1, "Monitor scale unavailable, omitting drawing");
                None
            }
        };
        self.monitors.push(MonitorInfo {
            handle: super::monitor_handle(hmonitor),
            name: String::new(),
            gdi_device: utf16_to_string(&info.szDevice),
            bounds: handle::rect_to_pixel_rect(info.monitorInfo.rcMonitor).to_dimension(),
            work_area: handle::rect_to_pixel_rect(info.monitorInfo.rcWork),
            is_primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            scale,
        });
    }

    fn finish(mut self, devices: HashMap<String, String>) -> Vec<MonitorInfo> {
        for monitor in &mut self.monitors {
            monitor.name = devices
                .get(&monitor.gdi_device)
                .filter(|name| !name.is_empty())
                .cloned()
                .unwrap_or_else(|| monitor.gdi_device.clone());
        }
        self.monitors
    }
}

fn scale_for_monitor(hmonitor: HMONITOR) -> anyhow::Result<f64> {
    let mut dpi_x: u32 = 0;
    let mut dpi_y: u32 = 0;
    unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }?;
    anyhow::ensure!(dpi_x > 0, "GetDpiForMonitor returned zero DPI");
    Ok(dpi_x as f64 / BASE_DPI)
}

fn display_devices_by_gdi_device() -> HashMap<String, String> {
    // Display config can change between sizing and reading the buffers,
    // causing ERROR_INSUFFICIENT_BUFFER and requiring a retry.
    // See https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig
    const MAX_RETRIES: u32 = 5;
    let mut map = HashMap::new();

    for attempt in 1..=MAX_RETRIES {
        let mut path_count: u32 = 0;
        let mut mode_count: u32 = 0;
        let sizes = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        if sizes != ERROR_SUCCESS {
            if sizes == windows::Win32::Foundation::ERROR_NOT_SUPPORTED {
                tracing::debug!(operation = "GetDisplayConfigBufferSizes", error = ?sizes, "Display names unsupported, using GDI device names");
            } else {
                tracing::warn!(operation = "GetDisplayConfigBufferSizes", error = ?sizes, attempt, "Display name buffer sizing failed, using GDI device names");
            }
            return map;
        }

        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let query = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        if query == ERROR_INSUFFICIENT_BUFFER {
            tracing::debug!(
                operation = "QueryDisplayConfig",
                attempt,
                max_attempts = MAX_RETRIES,
                result = "buffer_changed",
                "Display name read requires another attempt"
            );
            continue;
        }
        if query != ERROR_SUCCESS {
            if query == windows::Win32::Foundation::ERROR_NOT_SUPPORTED {
                tracing::debug!(operation = "QueryDisplayConfig", error = ?query, "Display names unsupported, using GDI device names");
            } else {
                tracing::warn!(operation = "QueryDisplayConfig", error = ?query, attempt, "Display name read failed, using GDI device names");
            }
            return map;
        }

        paths.truncate(path_count as usize);
        for path in &paths {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != ERROR_SUCCESS.0 as i32 {
                continue;
            }
            let gdi_device = utf16_to_string(&source.viewGdiDeviceName);
            if gdi_device.is_empty() {
                continue;
            }

            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            if unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } != ERROR_SUCCESS.0 as i32 {
                continue;
            }
            map.insert(
                gdi_device,
                utf16_to_string(&target.monitorFriendlyDeviceName),
            );
        }
        return map;
    }

    tracing::warn!(
        operation = "QueryDisplayConfig",
        attempts = MAX_RETRIES,
        result = "exhausted",
        "Display name read retries exhausted, using GDI device names"
    );
    map
}

fn utf16_to_string(units: &[u16]) -> String {
    let end = units.iter().take_while(|&&c| c != 0).count();
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(device: &str, primary: bool) -> MONITORINFOEXW {
        let mut info = MONITORINFOEXW::default();
        for (slot, unit) in info.szDevice.iter_mut().zip(device.encode_utf16()) {
            *slot = unit;
        }
        info.monitorInfo.rcMonitor = RECT {
            left: -1600,
            top: 0,
            right: 0,
            bottom: 1000,
        };
        info.monitorInfo.rcWork = RECT {
            left: -1600,
            top: 30,
            right: 0,
            bottom: 930,
        };
        info.monitorInfo.dwFlags = if primary { MONITORINFOF_PRIMARY } else { 0 };
        info
    }

    #[test]
    fn finish_enumeration_preserves_geometry_and_display_names() {
        let mut enumeration = MonitorEnumeration {
            monitors: Vec::new(),
        };
        enumeration.record(HMONITOR(11 as *mut _), &monitor("DISPLAY1", true), Ok(1.25));
        enumeration.record(HMONITOR(12 as *mut _), &monitor("DISPLAY2", false), Ok(2.0));
        let devices = HashMap::from([("DISPLAY1".to_string(), "作業画面".to_string())]);
        let monitors = enumeration.finish(devices);
        assert_eq!(
            monitors,
            vec![
                MonitorInfo {
                    handle: crate::platform::windows::win32::monitor_handle(HMONITOR(11 as *mut _)),
                    name: "作業画面".to_string(),
                    gdi_device: "DISPLAY1".to_string(),
                    bounds: PixelRect::new(-1600, 0, 1600, 1000).to_dimension(),
                    work_area: PixelRect::new(-1600, 30, 1600, 900),
                    is_primary: true,
                    scale: Some(1.25),
                },
                MonitorInfo {
                    handle: crate::platform::windows::win32::monitor_handle(HMONITOR(12 as *mut _)),
                    name: "DISPLAY2".to_string(),
                    gdi_device: "DISPLAY2".to_string(),
                    bounds: PixelRect::new(-1600, 0, 1600, 1000).to_dimension(),
                    work_area: PixelRect::new(-1600, 30, 1600, 900),
                    is_primary: false,
                    scale: Some(2.0),
                },
            ]
        );
    }

    #[test]
    fn record_unavailable_scale_omits_drawing_display_but_retains_backend_monitor() {
        for scale in [
            Some(0.0),
            Some(-1.0),
            Some(f64::NAN),
            Some(f64::INFINITY),
            None,
        ] {
            let mut enumeration = MonitorEnumeration {
                monitors: Vec::new(),
            };
            enumeration.record(
                HMONITOR(11 as *mut _),
                &monitor("DISPLAY1", true),
                scale.ok_or_else(|| anyhow::anyhow!("DPI unavailable")),
            );
            enumeration.record(HMONITOR(12 as *mut _), &monitor("DISPLAY2", false), Ok(1.5));
            let retained = enumeration.finish(HashMap::new());
            assert_eq!(retained[0].scale, None);
            assert_eq!(retained[1].scale, Some(1.5));
            assert_eq!(
                retained
                    .iter()
                    .map(|monitor| (
                        monitor.handle,
                        dome_core::ReportedMonitor::from(monitor).scale
                    ))
                    .collect::<Vec<_>>(),
                vec![
                    (
                        crate::platform::windows::win32::monitor_handle(HMONITOR(11 as *mut _)),
                        None
                    ),
                    (
                        crate::platform::windows::win32::monitor_handle(HMONITOR(12 as *mut _)),
                        Some(1.5)
                    ),
                ]
            );
        }
    }
}
