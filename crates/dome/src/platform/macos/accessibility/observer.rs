use std::cell::RefCell;
use std::collections::VecDeque;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use objc2_application_services::{AXObserver, AXUIElement};
use objc2_core_foundation::{CFEqual, CFRetained, CFRunLoop, CFString, kCFRunLoopCommonModes};

use super::elements::AXApp;
use super::native::{
    add_observer_notification, create_observer, get_cg_window_id, get_pid,
    kAXApplicationHiddenNotification, kAXApplicationShownNotification,
    kAXFocusedWindowChangedNotification, kAXMovedNotification, kAXResizedNotification,
    kAXTitleChangedNotification, kAXUIElementDestroyedNotification, kAXWindowCreatedNotification,
    kAXWindowDeminiaturizedNotification, kAXWindowMiniaturizedNotification,
    remove_observer_notification,
};
use super::waker::LoopWaker;
use crate::platform::macos::EventSender;
use crate::platform::macos::window_server::{NativeEvent, send_native_event};

pub(super) struct RegisteredObserver {
    observer: CFRetained<AXObserver>,
    application: Arc<AXApp>,
    notifications: Vec<CFRetained<CFString>>,
    run_loop: CFRetained<CFRunLoop>,
}

pub(super) struct CallbackContext {
    pid: i32,
    events: RefCell<VecDeque<ObserverEvent>>,
    waker: Option<LoopWaker>,
    sender: EventSender<NativeEvent>,
    suspended: Arc<AtomicBool>,
}

pub(super) struct ObserverEvent {
    element: CFRetained<AXUIElement>,
    notification: CFRetained<CFString>,
    arrived_at: Instant,
}

impl RegisteredObserver {
    pub(super) fn new(application: Arc<AXApp>, context: &CallbackContext) -> Option<Self> {
        let pid = application.pid();
        let observer = match create_observer(pid, Some(observer_callback)) {
            Ok(observer) => observer,
            Err(error) => {
                tracing::warn!(process_id = pid, operation = "create_observer", %error, "Failed to create Accessibility observer");
                return None;
            }
        };
        let run_loop = CFRunLoop::current().expect("worker run loop");
        let source = unsafe { observer.run_loop_source() };
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        let mut registered = Self {
            observer,
            application,
            notifications: Vec::new(),
            run_loop,
        };
        let context_pointer = (context as *const CallbackContext).cast_mut().cast();
        for notification in [
            kAXWindowCreatedNotification(),
            kAXWindowMiniaturizedNotification(),
            kAXWindowDeminiaturizedNotification(),
            kAXMovedNotification(),
            kAXResizedNotification(),
            kAXUIElementDestroyedNotification(),
            kAXFocusedWindowChangedNotification(),
            kAXApplicationHiddenNotification(),
            kAXApplicationShownNotification(),
            kAXTitleChangedNotification(),
        ] {
            match add_observer_notification(
                &registered.observer,
                registered.application.element(),
                &notification,
                context_pointer,
            ) {
                Ok(()) => registered.notifications.push(notification),
                Err(error) => {
                    if matches!(
                        error,
                        super::native::AXError::Other(
                            objc2_application_services::AXError::NotificationUnsupported
                                | objc2_application_services::AXError::NotImplemented
                        )
                    ) {
                        tracing::debug!(process_id = pid, operation = "register_notification", notification = %notification, %error, result = "unsupported", "Accessibility notification unavailable");
                    } else {
                        tracing::warn!(process_id = pid, operation = "register_notification", notification = %notification, %error, "Failed to register Accessibility notification");
                    }
                }
            }
        }
        send_native_event(&context.sender, NativeEvent::PidObserved { pid });
        Some(registered)
    }
}

impl Drop for RegisteredObserver {
    fn drop(&mut self) {
        for notification in &self.notifications {
            if let Err(error) = remove_observer_notification(
                &self.observer,
                self.application.element(),
                notification,
            ) {
                tracing::trace!(process_id = self.application.pid(), operation = "remove_notification", notification = %notification, %error, "Failed to remove Accessibility notification");
            }
        }
        let source = unsafe { self.observer.run_loop_source() };
        self.run_loop
            .remove_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    }
}

impl CallbackContext {
    pub(super) fn new(
        pid: i32,
        sender: EventSender<NativeEvent>,
        suspended: Arc<AtomicBool>,
    ) -> Self {
        Self {
            pid,
            events: RefCell::new(VecDeque::new()),
            waker: None,
            sender,
            suspended,
        }
    }
    pub(super) fn set_waker(&mut self, waker: LoopWaker) {
        self.waker = Some(waker);
    }
    pub(super) fn wake(&self) {
        self.waker.as_ref().expect("installed worker waker").wake();
    }
    pub(super) fn pop(&self) -> Option<ObserverEvent> {
        self.events.borrow_mut().pop_front()
    }
    pub(super) fn has_events(&self) -> bool {
        !self.events.borrow().is_empty()
    }
    pub(super) fn decode(&self, event: ObserverEvent) {
        let matches =
            |name: CFRetained<CFString>| CFEqual(Some(&*event.notification), Some(&*name));
        let element = &event.element;
        let native = if matches(kAXWindowCreatedNotification())
            || matches(kAXUIElementDestroyedNotification())
        {
            Some(NativeEvent::AppWindowsChanged { pid: self.pid })
        } else if matches(kAXApplicationHiddenNotification()) {
            get_pid(element)
                .ok()
                .map(|pid| NativeEvent::AppHidden { pid })
        } else if matches(kAXApplicationShownNotification()) {
            get_pid(element)
                .ok()
                .map(|pid| NativeEvent::AppShown { pid })
        } else if self.suspended.load(Ordering::Relaxed) {
            if matches(kAXFocusedWindowChangedNotification()) {
                tracing::debug!(
                    origin = "accessibility_callback",
                    reason = "suspended",
                    "Focus callback suppressed"
                );
            }
            None
        } else if matches(kAXWindowMiniaturizedNotification())
            || matches(kAXWindowDeminiaturizedNotification())
        {
            Some(NativeEvent::AppWindowsChanged { pid: self.pid })
        } else if matches(kAXFocusedWindowChangedNotification()) {
            let trace = dome_core::core_handle::FocusTrace {
                origin: "accessibility_callback",
                process_id: Some(self.pid as u32),
                started_at: event.arrived_at,
            };
            trace.stage("callback_decode", None);
            Some(NativeEvent::FocusObserved {
                pid: self.pid,
                trace,
            })
        } else if matches(kAXMovedNotification()) || matches(kAXResizedNotification()) {
            Some(NativeEvent::WindowMovedOrResized { pid: self.pid })
        } else if matches(kAXTitleChangedNotification()) {
            get_cg_window_id(element)
                .ok()
                .map(NativeEvent::TitleObserved)
        } else {
            None
        };
        if let Some(native) = native {
            send_native_event(&self.sender, native);
        } else {
            tracing::trace!(notification = %event.notification, suspended = self.suspended.load(Ordering::Relaxed), result = "not_forwarded", reason = "suspended_unsupported_or_identity_unavailable", "Accessibility callback not forwarded");
        }
    }
}

unsafe extern "C-unwind" fn observer_callback(
    _observer: NonNull<AXObserver>,
    element: NonNull<AXUIElement>,
    notification: NonNull<CFString>,
    context: *mut std::ffi::c_void,
) {
    let context = unsafe { &*context.cast::<CallbackContext>() };
    let event = ObserverEvent {
        element: unsafe { CFRetained::retain(element) },
        notification: unsafe { CFRetained::retain(notification) },
        arrived_at: Instant::now(),
    };
    tracing::trace!(notification = %event.notification, started_at = ?event.arrived_at, "Accessibility callback arrived");
    context.events.borrow_mut().push_back(event);
    context.wake();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_window_hints_use_observer_identity_without_querying_callback_elements() {
        unsafe extern "C-unwind" fn wake(_: *mut std::ffi::c_void) {}

        let (sender, mut received) = EventSender::channel();
        let suspended = Arc::new(AtomicBool::new(false));
        let mut context = CallbackContext::new(41, sender, suspended.clone());
        let source = super::super::waker::create_wake_source(std::ptr::null_mut(), wake);
        context.set_waker(LoopWaker::new(source, CFRunLoop::current().unwrap()));
        for suspended_now in [false, true] {
            suspended.store(suspended_now, Ordering::Relaxed);
            for name in [
                "AXWindowCreated",
                "AXUIElementDestroyed",
                "AXWindowMiniaturized",
                "AXWindowDeminiaturized",
                "AXMoved",
                "AXResized",
                "AXFocusedWindowChanged",
            ] {
                // This element belongs to no live application.
                let element = unsafe { AXUIElement::new_application(-42) };
                let notification = CFString::from_str(name);
                let before = Instant::now();
                unsafe {
                    observer_callback(
                        NonNull::dangling(),
                        NonNull::from(&*element),
                        NonNull::from(&*notification),
                        (&context as *const CallbackContext).cast_mut().cast(),
                    );
                }
                drop(element);
                drop(notification);
                assert!(received.try_recv().is_err(), "callback must only enqueue");
                let event = context.pop().expect("retained callback");
                let arrived_at = event.arrived_at;
                assert!(arrived_at >= before);
                context.decode(event);
                let unconditionally_forwarded =
                    matches!(name, "AXWindowCreated" | "AXUIElementDestroyed");
                if suspended_now && !unconditionally_forwarded {
                    assert!(received.try_recv().is_err(), "{name}");
                    continue;
                }
                match received.try_recv().expect("application-scoped hint") {
                    NativeEvent::AppWindowsChanged { pid } => {
                        assert_eq!(pid, 41);
                        assert!(matches!(
                            name,
                            "AXWindowCreated"
                                | "AXUIElementDestroyed"
                                | "AXWindowMiniaturized"
                                | "AXWindowDeminiaturized"
                        ));
                    }
                    NativeEvent::WindowMovedOrResized { pid } => {
                        assert_eq!(pid, 41);
                        assert!(matches!(name, "AXMoved" | "AXResized"));
                    }
                    NativeEvent::FocusObserved { pid, trace } => {
                        assert_eq!(pid, 41);
                        assert_eq!(trace.process_id, Some(41));
                        assert_eq!(trace.started_at, arrived_at);
                        assert_eq!(name, "AXFocusedWindowChanged");
                    }
                    _ => panic!("unexpected notification for {name}"),
                }
                assert!(!context.has_events());
                assert!(received.try_recv().is_err());
            }
        }
    }
}
