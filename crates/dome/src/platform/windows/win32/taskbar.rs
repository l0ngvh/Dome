use dome_core::WindowHandle;
use std::collections::HashMap;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ITaskbarList, TaskbarList};

pub(super) struct Taskbar {
    list: ITaskbarList,
    visibility_cache: HashMap<WindowHandle, bool>,
    pending_removals: Vec<WindowHandle>,
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        self.restore();
    }
}

impl Taskbar {
    pub(super) fn new() -> windows::core::Result<Self> {
        unsafe {
            let list: ITaskbarList = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            list.HrInit()?;
            Ok(Self {
                list,
                visibility_cache: HashMap::new(),
                pending_removals: Vec::new(),
            })
        }
    }

    pub(super) fn remove(&mut self, id: WindowHandle) {
        tracing::debug!(window_handle = %id, operation = "remove_tab", result = "pending", "Taskbar removal received");
        self.pending_removals.push(id);
    }

    pub(super) fn attempt_pending_removals(&mut self) {
        for id in std::mem::take(&mut self.pending_removals) {
            self.delete_tab(id);
            self.visibility_cache.remove(&id);
        }
    }

    pub(super) fn reconcile(&mut self, desired: &HashMap<WindowHandle, bool>) {
        self.attempt_pending_removals();
        for (&hwnd, &visible) in &self.visibility_cache {
            if visible && !desired.contains_key(&hwnd) {
                self.delete_tab(hwnd);
            }
        }
        self.visibility_cache
            .retain(|id, _| desired.contains_key(id));
        for (&id, &visible) in desired {
            if self.visibility_cache.get(&id) == Some(&visible) {
                continue;
            }
            tracing::debug!(window_handle = %id, operation = "taskbar_visibility", visible, previous = ?self.visibility_cache.get(&id), "Taskbar visibility target changed");
            if visible {
                self.add_tab(id);
            } else {
                self.delete_tab(id);
            }
            self.visibility_cache.insert(id, visible);
        }
    }

    pub(super) fn restore(&mut self) {
        self.attempt_pending_removals();
        for (hwnd, _) in std::mem::take(&mut self.visibility_cache) {
            tracing::debug!(window_handle = %hwnd, operation = "restore_taskbar", "Restoring taskbar entry during cleanup");
            self.add_tab(hwnd);
        }
    }

    fn add_tab(&self, hwnd: WindowHandle) {
        if let Err(error) = unsafe {
            self.list
                .AddTab(crate::platform::windows::win32::hwnd(hwnd))
        } {
            tracing::warn!(window_handle = %hwnd, %error, operation = "ITaskbarList::AddTab", "Taskbar show failed");
        } else {
            tracing::debug!(window_handle = %hwnd, operation = "ITaskbarList::AddTab", result = "setter_succeeded", "Taskbar show call succeeded");
        }
    }

    fn delete_tab(&self, hwnd: WindowHandle) {
        if let Err(error) = unsafe {
            self.list
                .DeleteTab(crate::platform::windows::win32::hwnd(hwnd))
        } {
            tracing::warn!(window_handle = %hwnd, %error, operation = "ITaskbarList::DeleteTab", "Taskbar hide failed");
        } else {
            tracing::debug!(window_handle = %hwnd, operation = "ITaskbarList::DeleteTab", result = "setter_succeeded", "Taskbar hide call succeeded");
        }
    }
}
