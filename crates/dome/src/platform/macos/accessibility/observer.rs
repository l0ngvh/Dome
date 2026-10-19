use std::cell::RefCell;
use std::collections::VecDeque;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
}

impl RegisteredObserver {
    pub(super) fn new(application: Arc<AXApp>, context: &CallbackContext) -> Option<Self> {
        let pid = application.pid();
        let observer = match create_observer(pid, Some(observer_callback)) {
            Ok(observer) => observer,
            Err(error) => {
                tracing::warn!(process_id = pid, %error, "Failed to create Accessibility observer");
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
                    if !matches!(
                        error,
                        super::native::AXError::Other(
                            objc2_application_services::AXError::NotificationUnsupported
                                | objc2_application_services::AXError::NotImplemented
                        )
                    ) {
                        tracing::warn!(process_id = pid, notification = %notification, %error, "Failed to register Accessibility notification");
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
            let _ = remove_observer_notification(
                &self.observer,
                self.application.element(),
                notification,
            );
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
        let application_identity = |event_for: fn(i32) -> NativeEvent| match get_pid(element) {
            Ok(pid) => Some(event_for(pid)),
            Err(error) => {
                tracing::debug!(notification = %event.notification, %error, "Accessibility callback application identity unavailable");
                None
            }
        };
        let native = if matches(kAXWindowCreatedNotification())
            || matches(kAXUIElementDestroyedNotification())
        {
            Some(NativeEvent::AppWindowsChanged { pid: self.pid })
        } else if matches(kAXApplicationHiddenNotification()) {
            application_identity(|pid| NativeEvent::AppHidden { pid })
        } else if matches(kAXApplicationShownNotification()) {
            application_identity(|pid| NativeEvent::AppShown { pid })
        } else if self.suspended.load(Ordering::Relaxed) {
            None
        } else if matches(kAXWindowMiniaturizedNotification())
            || matches(kAXWindowDeminiaturizedNotification())
        {
            Some(NativeEvent::AppWindowsChanged { pid: self.pid })
        } else if matches(kAXFocusedWindowChangedNotification()) {
            let span = tracing::debug_span!("accessibility_callback", process_id = self.pid);
            let _entered = span.enter();
            tracing::trace!("Focus callback decoded");
            send_native_event(&self.sender, NativeEvent::FocusObserved { pid: self.pid });
            None
        } else if matches(kAXMovedNotification()) || matches(kAXResizedNotification()) {
            Some(NativeEvent::WindowMovedOrResized { pid: self.pid })
        } else if matches(kAXTitleChangedNotification()) {
            get_cg_window_id(element)
                .ok()
                .map(NativeEvent::TitleObserved)
        } else {
            tracing::debug!(notification = %event.notification, "Accessibility callback notification unrecognized");
            None
        };
        if let Some(native) = native {
            send_native_event(&self.sender, native);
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
    };
    tracing::trace!(notification = %event.notification, process_id = context.pid, "Accessibility callback arrived");
    context.events.borrow_mut().push_back(event);
    context.wake();
}
