use std::rc::Rc;

use super::NativeWindowServer;
use super::native_window_record::NativeWindowRecord;
use super::window_operations::WindowOperations;
use dome_core::WindowHandle;

impl NativeWindowServer {
    pub(super) fn install_record(
        &self,
        id: WindowHandle,
        pid: i32,
        application: Rc<dyn WindowOperations>,
    ) {
        self.records
            .borrow_mut()
            .insert(id, NativeWindowRecord::new(pid, application));
    }
}
