use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext};
use std::ffi::c_void;

/// Wakes the loop from any thread.
#[derive(Clone)]
pub(super) struct LoopWaker {
    source: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
}

// The signal and wake_up operations on CFRunLoopSource and CFRunLoop are thread-safe.
unsafe impl Send for LoopWaker {}

impl LoopWaker {
    pub(super) fn new(
        source: CFRetained<CFRunLoopSource>,
        run_loop: CFRetained<CFRunLoop>,
    ) -> Self {
        Self { source, run_loop }
    }

    pub(super) fn wake(&self) {
        self.source.signal();
        self.run_loop.wake_up();
    }
}

/// Builds a run-loop source that calls `perform` with `info` when signaled. `info` must
/// outlive the source. The `C-unwind` ABI lets a panic unwind through the CoreFoundation
/// frame instead of aborting.
pub(super) fn create_wake_source(
    info: *mut c_void,
    perform: unsafe extern "C-unwind" fn(*mut c_void),
) -> CFRetained<CFRunLoopSource> {
    let mut context = CFRunLoopSourceContext {
        version: 0,
        info,
        retain: None,
        release: None,
        copyDescription: None,
        equal: None,
        hash: None,
        schedule: None,
        cancel: None,
        perform: Some(perform),
    };
    unsafe { CFRunLoopSource::new(None, 0, &mut context).unwrap() }
}
