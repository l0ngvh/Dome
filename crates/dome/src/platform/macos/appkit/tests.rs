use super::desktop_shell::{DesktopShellCommand, DesktopShellHandle, DesktopShellSender};

pub(in crate::platform::macos) fn desktop_shell_channel() -> (
    DesktopShellHandle,
    tokio::sync::mpsc::UnboundedReceiver<DesktopShellCommand>,
) {
    let (sender, commands) = DesktopShellSender::channel(std::task::Waker::noop().clone());
    (DesktopShellHandle::new(sender), commands)
}
