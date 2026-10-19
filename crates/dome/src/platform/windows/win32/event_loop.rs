use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::desktop_shell::{DesktopShell, DesktopShellCommand, DesktopShellHandle};
use super::frame_clock::FrameClock;
use super::message_only_window::MessageOnlyWindow;

pub(in crate::platform::windows) struct RunLoop {
    stopping: Cell<bool>,
    stopped: Cell<bool>,
    finishing: Cell<bool>,
    shutdown: tokio::sync::watch::Sender<bool>,
    message_only_window: Rc<MessageOnlyWindow>,
    shell: DesktopShell,
    clock: RefCell<Option<FrameClock>>,
}

impl RunLoop {
    pub(in crate::platform::windows) fn new(
        tray: Rc<super::tray::NativeTray>,
        desktop_shell: DesktopShellHandle,
        overlays: crate::platform::windows::overlays::NativeOverlays,
        renderer_updates: futures::stream::BoxStream<
            'static,
            dome_core::DomeUpdate<dome_core::Physical>,
        >,
        native_commands: tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
        message_only_window: Rc<MessageOnlyWindow>,
        shutdown: tokio::sync::watch::Sender<bool>,
    ) -> anyhow::Result<Rc<Self>> {
        let shell = DesktopShell::new(
            tray,
            desktop_shell,
            overlays,
            renderer_updates,
            native_commands,
        )?;
        let run_loop = Rc::new(Self {
            stopping: Cell::new(false),
            stopped: Cell::new(false),
            finishing: Cell::new(false),
            shutdown,
            message_only_window,
            shell,
            clock: RefCell::new(None),
        });
        run_loop
            .message_only_window
            .attach(Rc::downgrade(&run_loop));
        run_loop.shell.receive_updates();
        run_loop.shell.receive_native_commands();
        Ok(run_loop)
    }

    pub(super) fn on_frame(&self) {
        if !self.stopping.get() {
            self.shell.on_frame();
        }
        self.finish_stop();
    }

    pub(super) fn dispatch(&self, command: DesktopShellCommand) {
        if matches!(command, DesktopShellCommand::Stop) {
            self.stop();
        } else if !self.stopped.get() {
            if !self.stopping.get()
                || matches!(
                    command,
                    DesktopShellCommand::DeleteTab { .. }
                        | DesktopShellCommand::Activate(..)
                        | DesktopShellCommand::FocusSink(_)
                        | DesktopShellCommand::NativeCommandsReady
                )
            {
                self.shell.dispatch(command);
            }
            self.finish_stop();
        }
    }

    pub(in crate::platform::windows) fn stop(&self) {
        if !self.stopping.replace(true) {
            tracing::info!(
                operation = "native_stop",
                "Native owner stopping and draining commands"
            );
            self.shell.stop_rendering();
            self.shutdown.send_replace(true);
            self.clock.borrow_mut().take();
            unsafe {
                if let Err(error) = windows::Win32::UI::WindowsAndMessaging::EndMenu() {
                    tracing::debug!(%error, "No native menu to end");
                }
            }
        }
        self.finish_stop();
    }

    pub(in crate::platform::windows) fn cleanup_complete(&self) -> bool {
        self.stopped.get()
    }

    pub(in crate::platform::windows) fn run(&self) -> anyhow::Result<()> {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, MSG, TranslateMessage,
        };
        if self.stopped.get() {
            return Ok(());
        }
        if !self.stopping.get() {
            let clock = FrameClock::start(self.message_only_window.handle())?;
            self.clock.replace(Some(clock));
        }
        let mut message = MSG::default();
        while !self.stopped.get() {
            let result = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
            if result == -1 {
                let error = windows::core::Error::from_thread();
                tracing::error!(%error, operation = "GetMessageW", "Native message loop failed");
                return Err(error.into());
            }
            if result == 0 {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        Ok(())
    }

    fn finish_stop(&self) {
        if !self.stopping.get()
            || !self.shell.native_commands_drained()
            || self.stopped.get()
            || self.finishing.replace(true)
        {
            return;
        }
        self.message_only_window.close();
        self.shell.teardown();
        self.stopped.set(true);
        tracing::info!(
            operation = "native_stop",
            result = "completed",
            "Native owner cleanup completed"
        );
        unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
    }
}

impl Drop for RunLoop {
    fn drop(&mut self) {
        self.stop();
    }
}
