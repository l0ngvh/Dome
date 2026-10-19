#[cfg(test)]
pub(super) use application_services::SimulatedNativeServices;
pub(super) use application_services::{NativeApplicationServices, NativeServices};
#[cfg(test)]
pub(super) use desktop_shell::DesktopShellCommand;
pub(super) use desktop_shell::DesktopShellHandle;
pub(super) use display::{DisplayObserver, MonitorInfo, MonitorObservation};
pub(super) use event_loop::AppDelegate;
pub(super) use menu_bar::load_icon;
pub(super) use running_application::{ApplicationObservation, RunningApp};
use workspace_notifications::NativeListener;

mod application_services;
mod desktop_shell;
mod display;
mod event_loop;
mod frame_clock;
mod menu_bar;
mod running_application;
mod workspace_notifications;

#[cfg(test)]
pub(super) mod tests;
