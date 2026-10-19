use std::rc::Rc;

use dome_core::{FractionalLength, LimitObservation, LimitUpdate, Logical, PixelRect};

use super::window_operations::WindowOperations;

pub(in crate::platform::macos) struct NativeWindowRecord {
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

pub(super) fn infer_limits(
    actual: PixelRect<Logical>,
    target: PixelRect<Logical>,
) -> LimitObservation<Logical> {
    let mut observation = LimitObservation::default();
    if actual.width() > target.width() {
        observation.min_width =
            LimitUpdate::Set(FractionalLength::new(actual.width().value() as f64));
    } else if actual.width() < target.width() {
        observation.max_width =
            LimitUpdate::Set(FractionalLength::new(actual.width().value() as f64));
    }
    if actual.height() > target.height() {
        observation.min_height =
            LimitUpdate::Set(FractionalLength::new(actual.height().value() as f64));
    } else if actual.height() < target.height() {
        observation.max_height =
            LimitUpdate::Set(FractionalLength::new(actual.height().value() as f64));
    }
    observation
}
