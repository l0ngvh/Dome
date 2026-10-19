use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result};
use objc2_core_foundation::{CFDictionary, CFNumber, CFType};
use objc2_core_graphics::{
    CGWindowID, CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowNumber, kCGWindowOwnerPID,
};

use futures::future::LocalBoxFuture;

use super::running_application::{ApplicationObservation, RunningApp};
use crate::platform::macos::dispatcher::Dispatcher;
use crate::platform::macos::window_server::{OrderedWindowSample, read_border_windows};

pub(in crate::platform::macos) trait NativeServices {
    fn applications(&self) -> LocalBoxFuture<'_, anyhow::Result<Vec<ApplicationObservation>>>;
    fn current_native_windows(&self) -> LocalBoxFuture<'static, Result<HashMap<CGWindowID, i32>>>;
    fn active(&self, pid: i32) -> LocalBoxFuture<'_, anyhow::Result<bool>>;
    fn frontmost(&self) -> LocalBoxFuture<'_, anyhow::Result<Option<i32>>>;
    fn sample_border_windows(&self) -> LocalBoxFuture<'_, anyhow::Result<OrderedWindowSample>>;
}

pub(in crate::platform::macos) struct NativeApplicationServices {
    dispatcher: Arc<Dispatcher>,
}

impl NativeApplicationServices {
    pub(in crate::platform::macos) fn new(dispatcher: Arc<Dispatcher>) -> Self {
        Self { dispatcher }
    }
}

#[cfg(test)]
mod simulation;
#[cfg(test)]
pub(in crate::platform::macos) use simulation::SimulatedNativeServices;

fn current_native_windows() -> Result<HashMap<CGWindowID, i32>> {
    let windows = CGWindowListCopyWindowInfo(CGWindowListOption::OptionAll, 0)
        .context("Core Graphics window list unavailable")?;
    let mut identities = HashMap::new();
    // Reject incomplete decoding rather than interpret a missing identity as destroyed.
    for window in unsafe { windows.cast_unchecked::<CFType>() } {
        let dictionary = window
            .downcast_ref::<CFDictionary>()
            .context("Core Graphics window entry is not a dictionary")?;
        let dictionary = unsafe { dictionary.cast_unchecked::<CFType, CFType>() };
        let number = |key: &CFType| {
            dictionary
                .get(key)
                .and_then(|value| value.downcast::<CFNumber>().ok())
                .and_then(|number| number.as_i64())
        };
        let id = number(unsafe { kCGWindowNumber }.as_ref())
            .context("Core Graphics window number unavailable")?;
        let pid = number(unsafe { kCGWindowOwnerPID }.as_ref())
            .context("Core Graphics window owner unavailable")?;
        identities.insert(CGWindowID::try_from(id)?, i32::try_from(pid)?);
    }
    Ok(identities)
}

impl NativeServices for NativeApplicationServices {
    fn current_native_windows(&self) -> LocalBoxFuture<'static, Result<HashMap<CGWindowID, i32>>> {
        let dispatcher = self.dispatcher.clone();
        Box::pin(async move { dispatcher.dispatch(current_native_windows).await? })
    }

    fn sample_border_windows(&self) -> LocalBoxFuture<'_, anyhow::Result<OrderedWindowSample>> {
        Box::pin(async { self.dispatcher.dispatch(read_border_windows).await? })
    }

    fn applications(&self) -> LocalBoxFuture<'_, anyhow::Result<Vec<ApplicationObservation>>> {
        Box::pin(async { Ok(RunningApp::all().map(|app| app.observation()).collect()) })
    }

    fn active(&self, pid: i32) -> LocalBoxFuture<'_, anyhow::Result<bool>> {
        Box::pin(async move { Ok(RunningApp::new(pid).is_some_and(|app| app.is_active())) })
    }

    fn frontmost(&self) -> LocalBoxFuture<'_, anyhow::Result<Option<i32>>> {
        Box::pin(async {
            Ok(objc2::rc::autoreleasepool(|_| {
                objc2_app_kit::NSWorkspace::sharedWorkspace()
                    .frontmostApplication()
                    .map(|app| app.processIdentifier())
            }))
        })
    }
}
