use std::cell::Cell;

use futures::future::AbortHandle;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSScreen;
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::CADisplayLink;

use super::event_loop::AppDelegate;

pub(super) struct DisplayLinkRegistration {
    display: u32,
    refresh: isize,
    link: Retained<CADisplayLink>,
    target: Retained<FrameCallbackTarget>,
}

impl Drop for DisplayLinkRegistration {
    fn drop(&mut self) {
        self.target.ivars().cancellation.abort();
        self.link.invalidate();
    }
}

impl DisplayLinkRegistration {
    pub(super) fn display(&self) -> u32 {
        self.display
    }
    pub(super) fn refresh(&self) -> isize {
        self.refresh
    }
    pub(super) fn new(screen: &NSScreen, display: u32, refresh: isize) -> Self {
        let marker = MainThreadMarker::new().expect("display clock on native thread");
        let (cancellation, _) = AbortHandle::new_pair();
        let target = FrameCallbackTarget::alloc(marker).set_ivars(FrameCallbackIvars {
            cancellation,
            last_timestamp: Cell::new(None),
        });
        let target: Retained<FrameCallbackTarget> = unsafe { msg_send![super(target), init] };
        let link = unsafe { screen.displayLinkWithTarget_selector(&target, sel!(frame:)) };
        unsafe {
            link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
        }
        Self {
            display,
            refresh,
            link,
            target,
        }
    }
}

pub(super) fn select_display(candidates: &[(u32, isize)], previous: Option<u32>) -> Option<u32> {
    let refresh = candidates.iter().map(|(_, refresh)| *refresh).max()?;
    if let Some(previous) = previous
        && candidates
            .iter()
            .any(|&(id, rate)| id == previous && rate == refresh)
    {
        return Some(previous);
    }
    candidates
        .iter()
        .filter(|(_, rate)| *rate == refresh)
        .map(|(id, _)| *id)
        .min()
}

struct FrameCallbackIvars {
    cancellation: AbortHandle,
    last_timestamp: Cell<Option<f64>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DomeFrameCallbackTarget"]
    #[ivars = FrameCallbackIvars]
    struct FrameCallbackTarget;
    unsafe impl NSObjectProtocol for FrameCallbackTarget {}
    impl FrameCallbackTarget {
        #[unsafe(method(frame:))]
        fn frame(&self, link: &CADisplayLink) {
            // Display reelection can release the registration during this callback.
            let _callback_target = unsafe { Retained::retain(self as *const Self as *mut Self) }
                .expect("live display callback target");
            let state = self.ivars();
            let timestamp = link.targetTimestamp();
            if state.cancellation.is_aborted() || state.last_timestamp.get().is_some_and(|last| timestamp <= last) { return; }
            state.last_timestamp.set(Some(timestamp));
            AppDelegate::with(AppDelegate::on_frame);
        }
    }
);

#[cfg(test)]
mod tests {
    use super::select_display;

    #[test]
    fn select_display_with_tied_fastest_rates_retains_current_or_chooses_lowest_identity() {
        let displays = [(30, 60), (20, 120), (10, 120)];
        assert_eq!(select_display(&displays, Some(30)), Some(10));
        assert_eq!(select_display(&displays, Some(20)), Some(20));
        assert_eq!(select_display(&[(30, 60), (10, 120)], Some(20)), Some(10));
        assert_eq!(select_display(&[(30, 144), (10, 120)], Some(10)), Some(30));
        assert_eq!(select_display(&[], Some(30)), None);
    }
}
