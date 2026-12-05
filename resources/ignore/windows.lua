return {
  { process = "LockApp.exe" },
  { process = "SearchHost.exe" },
  { process = "StartMenuExperienceHost.exe" },
  { title = "NVIDIA GeForce Overlay" },
  { title = "NVIDIA GeForce Overlay DT" },
  { title = "Program Manager" },
  { title = "SysFader" },
  { title = "AMD:CCC-AEMCapturingWindow" },
  { title = "MSCTFIME UI" },   -- IME hidden window
  { title = "OLEChannelWnd" }, -- OLE hidden window
  { class = "Shell_TrayWnd" },
  { class = "Shell_SecondaryTrayWnd" }, -- secondary-monitor taskbar
  { class = "Progman" },                -- desktop window
  { class = "WorkerW" },                -- desktop wallpaper host
  { class = "TaskListThumbnailWnd" },
  { class = "MultitaskingViewFrame" },   -- Task View
  { class = "Xaml_WindowedPopupClass" }, -- XAML popup surface
  { class = "TaskManagerWindow" },
  { class = "Windows.UI.Core.CoreWindow" }, -- UWP core window
  { class = [[/^MessageWindowClass\+/]] },
  { process = "zebar.exe", title = [[/^Zebar -/]] }, -- Zebar widget windows
}
