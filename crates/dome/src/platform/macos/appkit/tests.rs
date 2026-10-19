use dome_core::Logical;

use super::desktop_shell::{DesktopShellCommand, DesktopShellHandle, DesktopShellSender};
use crate::platform::macos::window_server::OrderedWindowSample;
use crate::platform::overlay_scene::NativeAppearanceUpdate;

/// A command the desktop shell received, reduced to what a test outside the
/// shell can observe.
pub(in crate::platform::macos) enum ShellCommand {
    NativePresentation(NativeAppearanceUpdate<Logical>),
    BorderSample(Option<OrderedWindowSample>),
    Other,
}

/// The receiving end of a desktop shell channel.
pub(in crate::platform::macos) struct ShellCommands(
    tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
);

impl ShellCommands {
    /// Drains the commands queued so far, in send order.
    pub(in crate::platform::macos) fn drain(&mut self) -> Vec<ShellCommand> {
        let mut commands = Vec::new();
        while let Ok(command) = self.0.try_recv() {
            commands.push(match command {
                DesktopShellCommand::NativePresentation(update) => {
                    ShellCommand::NativePresentation(update)
                }
                DesktopShellCommand::BorderSample(sample) => ShellCommand::BorderSample(sample),
                _ => ShellCommand::Other,
            });
        }
        commands
    }
}

pub(in crate::platform::macos) fn desktop_shell_channel() -> (DesktopShellHandle, ShellCommands) {
    let (sender, commands) = DesktopShellSender::channel(std::task::Waker::noop().clone());
    (DesktopShellHandle::new(sender), ShellCommands(commands))
}
