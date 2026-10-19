use std::rc::Rc;

use super::window_operations::WindowOperations;

pub(super) struct NativeWindowRecord {
    pub(super) process_id: i32,
    pub(super) application: Rc<dyn WindowOperations>,
}

impl NativeWindowRecord {
    pub(super) fn new(process_id: i32, application: Rc<dyn WindowOperations>) -> Self {
        Self {
            process_id,
            application,
        }
    }
}
