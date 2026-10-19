use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use dome_core::WindowHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::platform) enum NativeCommand {
    Activate(WindowHandle, dome_core::core_handle::FocusTrace),
    FocusSink(dome_core::core_handle::FocusTrace),
}

#[derive(Default)]
pub(in crate::platform) struct NativeCommands {
    pending: RefCell<VecDeque<NativeCommand>>,
    draining: Cell<bool>,
}

impl NativeCommands {
    pub(super) fn push(&self, command: NativeCommand) {
        self.pending.borrow_mut().push_back(command);
    }

    pub(super) fn has_pending(&self) -> bool {
        !self.pending.borrow().is_empty()
    }

    pub(super) fn is_idle(&self) -> bool {
        !self.draining.get() && self.pending.borrow().is_empty()
    }

    pub(super) fn drain(
        &self,
        tracking_menu: impl Fn() -> bool,
        mut execute: impl FnMut(NativeCommand),
    ) {
        if self.draining.replace(true) {
            return;
        }
        let _guard = DrainGuard(&self.draining);
        let count = self.pending.borrow().len();
        for _ in 0..count {
            if tracking_menu() {
                break;
            }
            let command = self.pending.borrow_mut().pop_front();
            match command {
                Some(command) => execute(command),
                None => break,
            }
        }
    }
}

struct DrainGuard<'a>(&'a Cell<bool>);
impl Drop for DrainGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activation(window: isize) -> NativeCommand {
        NativeCommand::Activate(
            WindowHandle::new(window),
            dome_core::core_handle::FocusTrace::new("synthetic_activation", None),
        )
    }

    #[test]
    fn menu_completion_preserves_older_commands() {
        let commands = NativeCommands::default();
        let first = activation(1);
        let second = activation(2);
        let sink = NativeCommand::FocusSink(dome_core::core_handle::FocusTrace::new(
            "synthetic_sink",
            None,
        ));
        commands.push(first);
        commands.push(sink);
        commands.push(second);
        commands.drain(|| true, |_| panic!("menu still tracking"));
        assert!(commands.has_pending());
        assert!(!commands.is_idle());
        let mut submitted = Vec::new();
        commands.drain(|| false, |command| submitted.push(command));
        assert_eq!(submitted, [first, sink, second]);
        assert!(!commands.has_pending());
        assert!(commands.is_idle());
    }

    #[test]
    fn reentrant_arrival_does_not_overtake_the_existing_prefix() {
        let commands = NativeCommands::default();
        let first = activation(1);
        let second = activation(2);
        let sink = NativeCommand::FocusSink(dome_core::core_handle::FocusTrace::new(
            "synthetic_sink",
            None,
        ));
        commands.push(first);
        commands.push(sink);
        let submitted = RefCell::new(Vec::new());
        commands.drain(
            || false,
            |command| {
                submitted.borrow_mut().push(command);
                if command == first {
                    commands.push(second);
                    commands.drain(|| false, |_| panic!("nested drain"));
                }
            },
        );
        assert_eq!(*submitted.borrow(), [first, sink]);
        assert!(!commands.is_idle());
        commands.drain(|| false, |command| submitted.borrow_mut().push(command));
        assert_eq!(*submitted.borrow(), [first, sink, second]);
        assert!(commands.is_idle());
    }

    #[test]
    fn menu_started_during_activation_holds_submitted_work() {
        let commands = NativeCommands::default();
        let menu = Cell::new(false);
        let first = activation(1);
        let second = activation(2);
        let sink = NativeCommand::FocusSink(dome_core::core_handle::FocusTrace::new(
            "synthetic_sink",
            None,
        ));
        commands.push(first);
        commands.push(sink);
        let mut executed = Vec::new();
        commands.drain(
            || menu.get(),
            |command| {
                executed.push(command);
                menu.set(true);
            },
        );
        commands.push(second);
        commands.drain(
            || menu.get(),
            |_| panic!("drain cannot bypass menu tracking"),
        );
        assert!(!commands.is_idle());
        assert_eq!(executed, [first]);
        menu.set(false);
        commands.drain(|| menu.get(), |command| executed.push(command));
        assert_eq!(executed, [first, sink, second]);
        assert!(commands.is_idle());
    }
}
