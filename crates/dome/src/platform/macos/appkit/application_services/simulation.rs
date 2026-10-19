use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use objc2_core_graphics::CGWindowID;

use super::{ApplicationObservation, NativeServices};
use crate::platform::macos::window_server::{OrderedWindowSample, SampledWindow};

#[derive(Clone)]
pub(in crate::platform::macos) struct SimulatedNativeServices {
    applications: Rc<RefCell<Vec<ApplicationObservation>>>,
    membership: Rc<RefCell<Option<HashMap<CGWindowID, i32>>>>,
    border_inventory: Rc<RefCell<Option<OrderedWindowSample>>>,
    active: Rc<Cell<Option<i32>>>,
}

impl SimulatedNativeServices {
    pub(in crate::platform::macos) fn new() -> Self {
        Self {
            applications: Rc::new(RefCell::new(Vec::new())),
            membership: Rc::new(RefCell::new(Some(HashMap::new()))),
            active: Rc::new(Cell::new(None)),
            border_inventory: Rc::new(RefCell::new(Some(OrderedWindowSample {
                front_to_back: Vec::new(),
            }))),
        }
    }

    #[allow(dead_code)]
    pub(in crate::platform::macos) fn set_applications(
        &self,
        applications: Vec<ApplicationObservation>,
    ) {
        *self.applications.borrow_mut() = applications;
    }

    #[allow(dead_code)]
    pub(in crate::platform::macos) fn set_current_native_windows(
        &self,
        membership: Option<HashMap<CGWindowID, i32>>,
    ) {
        *self.membership.borrow_mut() = membership;
    }

    #[allow(dead_code)]
    pub(in crate::platform::macos) fn set_active(&self, pid: i32) {
        self.active.set(Some(pid));
    }

    pub(in crate::platform::macos) fn set_border_inventory(
        &self,
        inventory: Option<OrderedWindowSample>,
    ) {
        *self.border_inventory.borrow_mut() = inventory;
    }
}

impl NativeServices for SimulatedNativeServices {
    fn applications(&self) -> LocalBoxFuture<'_, anyhow::Result<Vec<ApplicationObservation>>> {
        Box::pin(async {
            Ok(self
                .applications
                .borrow()
                .iter()
                .map(|application| ApplicationObservation {
                    pid: application.pid,
                    visible: application.visible,
                    name: application.name.clone(),
                    bundle_id: application.bundle_id.clone(),
                })
                .collect())
        })
    }

    fn current_native_windows(
        &self,
    ) -> LocalBoxFuture<'static, anyhow::Result<HashMap<CGWindowID, i32>>> {
        let membership = self.membership.borrow().clone();
        Box::pin(async move {
            membership.ok_or_else(|| anyhow::anyhow!("simulated window membership unavailable"))
        })
    }

    fn active(&self, pid: i32) -> LocalBoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move { Ok(self.active.get() == Some(pid)) })
    }

    fn frontmost(&self) -> LocalBoxFuture<'_, anyhow::Result<Option<i32>>> {
        Box::pin(async { Ok(None) })
    }

    fn sample_border_windows(&self) -> LocalBoxFuture<'_, anyhow::Result<OrderedWindowSample>> {
        Box::pin(async {
            let inventory = self.border_inventory.borrow();
            let inventory = inventory
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("simulated border inventory unavailable"))?;
            Ok(OrderedWindowSample {
                front_to_back: inventory
                    .front_to_back
                    .iter()
                    .map(|row| SampledWindow {
                        window: row.window,
                        frame: row.frame,
                        level: row.level,
                    })
                    .collect(),
            })
        })
    }
}
