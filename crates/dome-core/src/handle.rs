pub use dome_ipc::WindowHandle;

/// A non-owning native handle, valid only in the live monitor topology.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonitorHandle(isize);

impl MonitorHandle {
    pub fn new(raw: isize) -> Self {
        Self(raw)
    }
}

#[cfg(test)]
impl MonitorHandle {
    pub(crate) fn get(self) -> isize {
        self.0
    }
}

impl std::fmt::Debug for MonitorHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "0x{:x}", self.0)
    }
}

impl std::fmt::Display for MonitorHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "0x{:x}", self.0)
    }
}
