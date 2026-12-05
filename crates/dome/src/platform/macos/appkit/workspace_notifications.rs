use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidHideApplicationNotification,
    NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
    NSWorkspaceDidUnhideApplicationNotification, NSWorkspaceScreensDidSleepNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSObjectProtocol, NSOperationQueue, NSString,
};

use super::RunningApp;
use crate::platform::macos::EventSender;
use crate::platform::macos::window_server::{NativeEvent, send_native_event};

pub(super) struct NativeListener {
    workspace_observers: WorkspaceObservers,
    distributed_observers: DistributedObservers,
}
impl NativeListener {
    pub(super) fn new(sender: EventSender<NativeEvent>) -> Self {
        let mut listener = Self {
            workspace_observers: Vec::new(),
            distributed_observers: Vec::new(),
        };
        setup_app_observers(&mut listener, sender);
        listener
    }
}
impl Drop for NativeListener {
    fn drop(&mut self) {
        let notification_center = NSWorkspace::sharedWorkspace().notificationCenter();
        for observer in &self.workspace_observers {
            unsafe { notification_center.removeObserver(ProtocolObject::as_ref(observer)) };
        }
        let distributed_center = NSDistributedNotificationCenter::defaultCenter();
        for observer in &self.distributed_observers {
            unsafe { distributed_center.removeObserver(ProtocolObject::as_ref(observer)) };
        }
    }
}

type WorkspaceObservers = Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>;
type DistributedObservers = Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>;

fn setup_app_observers(listener: &mut NativeListener, sender: EventSender<NativeEvent>) {
    let notification_center = NSWorkspace::sharedWorkspace().notificationCenter();

    listener.workspace_observers.push(unsafe {
        let sender = sender.clone();
        notification_center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidLaunchApplicationNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    handle_app_launched(&sender, notification.as_ref());
                });
            }),
        )
    });

    listener.workspace_observers.push(unsafe {
        let sender = sender.clone();
        notification_center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidTerminateApplicationNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    handle_app_terminated(&sender, notification.as_ref());
                });
            }),
        )
    });

    listener.workspace_observers.push(unsafe {
        let sender = sender.clone();
        notification_center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidActivateApplicationNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    handle_app_activated(&sender, notification.as_ref());
                });
            }),
        )
    });

    for (name, hidden) in unsafe {
        [
            (NSWorkspaceDidHideApplicationNotification, true),
            (NSWorkspaceDidUnhideApplicationNotification, false),
        ]
    } {
        listener.workspace_observers.push(unsafe {
            let sender = sender.clone();
            notification_center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &RcBlock::new(move |notification: NonNull<NSNotification>| {
                    super::event_loop::AppDelegate::with(|_| {
                        let Some(app) = RunningApp::from_notification(notification.as_ref()) else {
                            return;
                        };
                        tracing::trace!(notification = %name, process_id = app.pid(), hidden, "Workspace visibility notification arrived");
                        let event = if hidden {
                            NativeEvent::AppHidden { pid: app.pid() }
                        } else {
                            NativeEvent::AppShown { pid: app.pid() }
                        };
                        send_native_event(&sender, event);
                    });
                }),
            )
        });
    }

    listener.workspace_observers.push(unsafe {
        let sender = sender.clone();
        notification_center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceWillSleepNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    tracing::trace!(notification = %notification.as_ref().name(), "Workspace lifecycle notification arrived");
                    send_native_event(&sender, NativeEvent::Suspended);
                });
            }),
        )
    });

    listener.workspace_observers.push(unsafe {
        let sender = sender.clone();
        notification_center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceScreensDidSleepNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    tracing::trace!(notification = %notification.as_ref().name(), "Workspace lifecycle notification arrived");
                    send_native_event(&sender, NativeEvent::Suspended);
                });
            }),
        )
    });

    listener.workspace_observers.push(unsafe {
        let sender = sender.clone();
        notification_center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceActiveSpaceDidChangeNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    tracing::trace!(notification = %notification.as_ref().name(), "Workspace lifecycle notification arrived");
                    send_native_event(&sender, NativeEvent::SpaceChanged);
                });
            }),
        )
    });

    let distributed_center = NSDistributedNotificationCenter::defaultCenter();
    let lock_name = NSString::from_str("com.apple.screenIsLocked");
    let unlock_name = NSString::from_str("com.apple.screenIsUnlocked");

    listener.distributed_observers.push(unsafe {
        let sender = sender.clone();
        distributed_center.addObserverForName_object_queue_usingBlock(
            Some(lock_name.as_ref()),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    tracing::trace!(notification = %notification.as_ref().name(), "Workspace lifecycle notification arrived");
                    send_native_event(&sender, NativeEvent::Suspended);
                });
            }),
        )
    });

    // The screen can wake while still locked. Only the unlock notification shows that the
    // session is usable again.
    listener.distributed_observers.push(unsafe {
        let sender = sender.clone();
        distributed_center.addObserverForName_object_queue_usingBlock(
            Some(unlock_name.as_ref()),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &RcBlock::new(move |notification: NonNull<NSNotification>| {
                super::event_loop::AppDelegate::with(|_| {
                    tracing::trace!(notification = %notification.as_ref().name(), "Workspace lifecycle notification arrived");
                    send_native_event(&sender, NativeEvent::ScreenUnlocked);
                });
            }),
        )
    });
}

fn handle_app_launched(sender: &EventSender<NativeEvent>, notification: &NSNotification) {
    let Some(app) = RunningApp::from_notification(notification) else {
        return;
    };
    tracing::debug!(process_id = app.pid(), notification = %notification.name(), "Application launched");
    send_native_event(sender, NativeEvent::AppWindowsChanged { pid: app.pid() });
}

fn handle_app_terminated(sender: &EventSender<NativeEvent>, notification: &NSNotification) {
    let Some(app) = RunningApp::from_notification(notification) else {
        return;
    };
    let pid = app.pid();
    tracing::debug!(process_id = pid, notification = %notification.name(), "Application terminated");
    send_native_event(sender, NativeEvent::AppTerminated { pid });
}

fn handle_app_activated(sender: &EventSender<NativeEvent>, notification: &NSNotification) {
    let mut trace = dome_core::core_handle::FocusTrace::new("workspace_activation_callback", None);
    trace.stage("callback_arrival", None);
    let Some(app) = RunningApp::from_notification(notification) else {
        return;
    };
    trace.process_id = Some(app.pid() as u32);
    let _span = trace.span().entered();
    if !app.is_active() {
        tracing::debug!(
            process_id = app.pid(),
            reason = "no_longer_active",
            "Application activation notification rejected"
        );
        return;
    }

    tracing::debug!(process_id = app.pid(), notification = %notification.name(), "Application activated");
    trace.stage("callback_decode", None);
    send_native_event(
        sender,
        NativeEvent::FocusObserved {
            pid: app.pid(),
            trace,
        },
    );
}
