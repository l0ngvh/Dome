use crate::platform::windows::overlays::ui_window::Window;
use crate::platform::windows::win32::WindowHandle;
use crate::platform::windows::win32::get_invisible_border;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};

pub(super) struct NativeThumbnail {
    registration: isize,
    source: HWND,
}

impl NativeThumbnail {
    pub(super) fn new(source: WindowHandle, destination: &Window) -> anyhow::Result<Self> {
        let source = crate::platform::windows::win32::hwnd(source);
        let registration = unsafe { DwmRegisterThumbnail(destination.hwnd(), source)? };
        Ok(Self {
            registration,
            source,
        })
    }

    pub(super) fn invisible_border(&self) -> (i32, i32) {
        let (left, top, _, _) = get_invisible_border(self.source);
        (left, top)
    }
    pub(super) fn update(&mut self, properties: &DWM_THUMBNAIL_PROPERTIES) -> anyhow::Result<()> {
        unsafe {
            DwmUpdateThumbnailProperties(self.registration, properties).inspect_err(|error| {
                tracing::warn!(window_handle = %crate::platform::windows::win32::window_handle(self.source), %error, operation = "DwmUpdateThumbnailProperties", "Native thumbnail update failed");
            })?;
        }
        Ok(())
    }
}
impl Drop for NativeThumbnail {
    fn drop(&mut self) {
        if let Err(error) = unsafe { DwmUnregisterThumbnail(self.registration) } {
            tracing::debug!(window_handle = %crate::platform::windows::win32::window_handle(self.source), %error, operation = "DwmUnregisterThumbnail", "Native thumbnail retirement unavailable");
        }
    }
}
