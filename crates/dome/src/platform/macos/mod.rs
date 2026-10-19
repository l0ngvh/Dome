pub(in crate::platform::macos) use events::EventSender;
pub(crate) use startup::run_app;

mod accessibility;
mod appkit;
mod compositor;
mod dispatcher;
mod events;
mod keyboard;
mod login_item;
pub(in crate::platform) mod overlays;
mod shell_commands;
mod startup;
mod timers;
mod window_server;
