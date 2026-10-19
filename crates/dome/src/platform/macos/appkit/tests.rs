use super::desktop_shell::{DesktopShellCommand, DesktopShellHandle, DesktopShellSender};
use crate::platform::macos::overlays::scene::NativeAppearanceUpdate;
use crate::platform::macos::window_server::OrderedWindowSample;

/// A command the desktop shell received, reduced to what a test outside the
/// shell can observe.
pub(in crate::platform::macos) enum ShellCommand {
    NativePresentation(NativeAppearanceUpdate),
    SceneUpdate(crate::platform::scene::DesktopShellSceneUpdate<dome_core::Logical>),
    BorderSample(Option<OrderedWindowSample>),
    SetOverlayFocus(bool),
    Other,
}

/// The receiving end of a desktop shell channel.
pub(in crate::platform::macos) struct ShellCommands(
    tokio::sync::mpsc::UnboundedReceiver<tracing::instrument::Instrumented<DesktopShellCommand>>,
);

impl ShellCommands {
    /// Drains the commands queued so far, in send order.
    pub(in crate::platform::macos) fn drain(&mut self) -> Vec<ShellCommand> {
        let mut commands = Vec::new();
        while let Ok(command) = self.0.try_recv() {
            commands.push(match command.into_inner() {
                DesktopShellCommand::NativePresentation(update) => {
                    ShellCommand::NativePresentation(update)
                }
                DesktopShellCommand::SceneUpdate(update) => ShellCommand::SceneUpdate(update),
                DesktopShellCommand::BorderSample(sample) => ShellCommand::BorderSample(sample),
                DesktopShellCommand::SetOverlayFocus(authorized) => {
                    ShellCommand::SetOverlayFocus(authorized)
                }
                _ => ShellCommand::Other,
            });
        }
        commands
    }
}

// `DesktopShell::apply_command` cannot be constructed headlessly: its constructor
// requires AppKit image, menu, and native-overlay owners. Compositor tests therefore
// cover delivery of focus and border-sample commands, while scene tests cover the
// publication gate and redraw state that those command arms update.
pub(in crate::platform::macos) fn desktop_shell_channel() -> (DesktopShellHandle, ShellCommands) {
    let (sender, commands) = DesktopShellSender::channel(std::task::Waker::noop().clone());
    (DesktopShellHandle::new(sender), ShellCommands(commands))
}
