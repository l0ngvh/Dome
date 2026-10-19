use futures::Stream;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSEvent, NSEventModifierFlags, NSEventType, NSScreen,
};
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, kCFRunLoopCommonModes,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use tokio::sync::mpsc;
use tracing::instrument::Instrumented;

use super::desktop_shell::{DesktopShell, DesktopShellCommand, DesktopShellSender};
use super::display::{DisplayObserver, get_display_id};
use super::frame_clock::{DisplayLinkRegistration, select_display};
use crate::platform::macos::EventSender;
use crate::platform::macos::overlays::NativeOverlays;
use crate::platform::macos::window_server::NativeEvent;

pub(in crate::platform::macos) struct DesktopShellTransport {
    sender: DesktopShellSender,
    commands: mpsc::UnboundedReceiver<Instrumented<DesktopShellCommand>>,
    source: CFRetained<CFRunLoopSource>,
}

pub(in crate::platform::macos) struct AppDelegateIvars {
    shell: DesktopShell,
    _display_observer: DisplayObserver,
    shutdown: tokio::sync::watch::Sender<bool>,
    commands: RefCell<mpsc::UnboundedReceiver<Instrumented<DesktopShellCommand>>>,
    renderer_updates:
        RefCell<futures::stream::BoxStream<'static, dome_core::DomeUpdate<dome_core::Logical>>>,
    renderer_waker: std::task::Waker,
    source: CFRetained<CFRunLoopSource>,
    stopped: Cell<bool>,
    frames_started: Cell<bool>,
    clock: RefCell<Option<DisplayLinkRegistration>>,
    listener: RefCell<Option<super::NativeListener>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DomeAppDelegate"]
    #[ivars = AppDelegateIvars]
    pub(in crate::platform::macos) struct AppDelegate;
    unsafe impl NSObjectProtocol for AppDelegate {}
    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            if !self.ivars().stopped.get() {
                self.stop();
            }
            NSApplicationTerminateReply::TerminateCancel
        }
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            if !self.ivars().stopped.get() {
                self.stop();
            }
        }
    }
);

impl Drop for AppDelegate {
    fn drop(&mut self) {
        let state = self.ivars();
        state.source.invalidate();
        CFRunLoop::main()
            .expect("main run loop")
            .remove_source(Some(&state.source), unsafe { kCFRunLoopCommonModes });
        self.stop();
        self.stop_frames();
        state.listener.take();
        state.shell.teardown();
        NSApplication::sharedApplication(self.mtm()).setDelegate(None);
    }
}

impl AppDelegate {
    pub(in crate::platform::macos) fn command_channel()
    -> (super::DesktopShellHandle, DesktopShellTransport) {
        let marker = MainThreadMarker::new().expect("native UI requires main thread");
        NSApplication::sharedApplication(marker)
            .setActivationPolicy(NSApplicationActivationPolicy::Regular);
        let source = create_command_source();
        let run_loop = CFRunLoop::main().expect("main run loop");
        let wake = std::task::Waker::from(std::sync::Arc::new(DesktopShellWake {
            source: source.clone(),
            run_loop,
        }));
        let (sender, commands) = DesktopShellSender::channel(wake);
        let handle = super::DesktopShellHandle::new(sender.clone());
        (
            handle,
            DesktopShellTransport {
                sender,
                commands,
                source,
            },
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "constructing the shell here keeps its sender private to the AppKit transport while wiring the native resources the delegate owns"
    )]
    pub(in crate::platform::macos) fn new(
        transport: DesktopShellTransport,
        icon: Retained<objc2_app_kit::NSImage>,
        core_handle: dome_core::CoreHandle<dome_core::Logical>,
        overlays: NativeOverlays,
        renderer_updates: futures::stream::BoxStream<
            'static,
            dome_core::DomeUpdate<dome_core::Logical>,
        >,
        display_observer: DisplayObserver,
        native_events: EventSender<NativeEvent>,
        shutdown: tokio::sync::watch::Sender<bool>,
    ) -> anyhow::Result<Retained<Self>> {
        let marker = MainThreadMarker::new()
            .ok_or_else(|| anyhow::anyhow!("native UI requires main thread"))?;
        let app = NSApplication::sharedApplication(marker);
        let run_loop = CFRunLoop::main().expect("main run loop");
        let renderer_waker = transport.sender.source_waker();
        let shell = DesktopShell::new(icon, core_handle, overlays, transport.sender);
        let source = transport.source;
        let delegate = Self::alloc(marker).set_ivars(AppDelegateIvars {
            shell,
            _display_observer: display_observer,
            shutdown,
            commands: RefCell::new(transport.commands),
            renderer_updates: RefCell::new(renderer_updates),
            renderer_waker,
            source: source.clone(),
            stopped: Cell::new(false),
            frames_started: Cell::new(false),
            clock: RefCell::new(None),
            listener: RefCell::new(Some(super::NativeListener::new(native_events))),
        });
        let delegate: Retained<Self> = unsafe { msg_send![super(delegate), init] };
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        delegate.receive_renderer_updates();
        app.finishLaunching();
        Ok(delegate)
    }

    pub(in crate::platform::macos) fn run(&self) {
        if self.ivars().stopped.get() {
            return;
        }
        self.ivars().frames_started.set(true);
        self.update_clock();
        NSApplication::sharedApplication(self.mtm()).run();
        if !self.ivars().stopped.get() {
            self.stop();
        }
    }

    pub(in crate::platform::macos) fn pump_cleanup(&self) {
        unsafe {
            CFRunLoop::run_in_mode(objc2_core_foundation::kCFRunLoopDefaultMode, 0.01, true);
        }
    }

    pub(super) fn on_frame(&self) {
        self.ivars().shell.on_frame();
    }

    pub(super) fn with(operation: impl FnOnce(&Self)) {
        let marker = MainThreadMarker::new().expect("native UI requires main thread");
        let app = NSApplication::sharedApplication(marker);
        let Some(delegate) = app.delegate() else {
            return;
        };
        let object: &AnyObject = delegate.as_ref();
        let delegate = object.downcast_ref::<Self>().expect("Dome app delegate");
        if !delegate.ivars().stopped.get() {
            operation(delegate);
        }
    }

    pub(in crate::platform::macos) fn stop(&self) {
        self.ivars().stopped.set(true);
        self.ivars().shutdown.send_replace(true);
        self.stop_frames();
        self.ivars().shell.stop_rendering();
        self.stop_pump();
    }

    pub(super) fn update_clock(&self) {
        let state = self.ivars();
        if state.stopped.get() || !state.frames_started.get() {
            return;
        }
        let screens = NSScreen::screens(self.mtm());
        let candidates: Vec<_> = screens
            .iter()
            .filter_map(|screen| {
                let display = get_display_id(&screen).ok()?;
                Some((display, screen.maximumFramesPerSecond()))
            })
            .collect();
        let previous = state.clock.borrow().as_ref().map(|clock| clock.display());
        let selected = select_display(&candidates, previous);
        let refresh = selected.and_then(|id| {
            candidates
                .iter()
                .find(|(display, _)| *display == id)
                .map(|(_, refresh)| *refresh)
        });
        if state.clock.borrow().as_ref().is_some_and(|clock| {
            Some(clock.display()) == selected && Some(clock.refresh()) == refresh
        }) {
            return;
        }
        state.clock.take();
        let Some(display) = selected else {
            return;
        };
        let screen = screens
            .iter()
            .find(|screen| get_display_id(screen).ok() == Some(display))
            .expect("selected live display");
        state.clock.replace(Some(DisplayLinkRegistration::new(
            &screen,
            display,
            refresh.expect("selected refresh"),
        )));
    }

    fn receive_commands(&self) {
        self.receive_renderer_updates();
        let count = self.ivars().commands.borrow().len();
        for _ in 0..count {
            if self.ivars().stopped.get() {
                break;
            }
            let command = self.ivars().commands.borrow_mut().try_recv();
            match command {
                Ok(command) if matches!(command.inner(), DesktopShellCommand::Stop) => {
                    let span = command.span().clone();
                    span.in_scope(|| self.stop());
                }
                Err(mpsc::error::TryRecvError::Disconnected) => self.stop(),
                Ok(command) => self.ivars().shell.receive(command),
                Err(mpsc::error::TryRecvError::Empty) => break,
            }
        }
        if !self.ivars().commands.borrow().is_empty() || self.ivars().shell.has_pending_commands() {
            self.ivars().source.signal();
            CFRunLoop::main().expect("main run loop").wake_up();
        }
    }

    fn receive_renderer_updates(&self) {
        if self.ivars().stopped.get() {
            return;
        }
        let updates = receive_updates(
            &mut *self.ivars().renderer_updates.borrow_mut(),
            &self.ivars().renderer_waker,
        );
        self.ivars().shell.apply_published_updates(updates);
    }

    fn stop_frames(&self) {
        self.ivars().clock.take();
    }

    fn stop_pump(&self) {
        let app = NSApplication::sharedApplication(self.mtm());
        app.stop(None);
        // Stopping AppKit does not wake its event wait. A posted event releases that wait.
        if let Some(event) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined, NSPoint::new(0.0, 0.0), NSEventModifierFlags::empty(), 0.0, 0, None, 0, 0, 0,
        ) { app.postEvent_atStart(&event, true); }
    }
}

fn receive_updates<S>(updates: &mut S, waker: &std::task::Waker) -> Vec<S::Item>
where
    S: Stream + Unpin,
{
    let mut context = std::task::Context::from_waker(waker);
    let mut received = Vec::new();
    while let std::task::Poll::Ready(Some(update)) =
        std::pin::Pin::new(&mut *updates).poll_next(&mut context)
    {
        received.push(update);
    }
    received
}

fn create_command_source() -> CFRetained<CFRunLoopSource> {
    let mut context = CFRunLoopSourceContext {
        version: 0,
        info: std::ptr::null_mut(),
        retain: None,
        release: None,
        copyDescription: None,
        equal: None,
        hash: None,
        schedule: None,
        cancel: None,
        perform: Some(perform_commands),
    };
    unsafe { CFRunLoopSource::new(None, 0, &mut context).expect("native command source") }
}

unsafe extern "C-unwind" fn perform_commands(_info: *mut c_void) {
    AppDelegate::with(AppDelegate::receive_commands);
}

struct DesktopShellWake {
    source: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
}

// Signaling a source and waking its run loop are thread-safe and do not access AppKit objects.
unsafe impl Send for DesktopShellWake {}
unsafe impl Sync for DesktopShellWake {}

impl std::task::Wake for DesktopShellWake {
    fn wake(self: std::sync::Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        self.source.signal();
        self.run_loop.wake_up();
    }
}

#[cfg(test)]
mod tests {
    use super::receive_updates;

    #[test]
    fn publication_intake_stops_at_the_stream_pending_boundary() {
        use std::task::Poll;

        let mut polls = 0;
        let mut updates = futures::stream::poll_fn(move |context| {
            polls += 1;
            match polls {
                1 => Poll::Ready(Some(1)),
                2 => Poll::Ready(Some(2)),
                3 => {
                    context.waker().wake_by_ref();
                    Poll::Pending
                }
                4 => Poll::Ready(Some(3)),
                _ => Poll::Ready(None),
            }
        });
        let waker = futures::task::noop_waker();
        assert_eq!(receive_updates(&mut updates, &waker), [1, 2]);
        assert_eq!(receive_updates(&mut updates, &waker), [3]);
        assert!(receive_updates(&mut updates, &waker).is_empty());
    }
}
