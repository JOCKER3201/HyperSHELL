//! hyper-settings, no QML counterpart: the dispatcher actions the shell registers with the compositor (hyper-shell-rust
//! docs/SHELL-P7.md section 9).
//!
//! [`SHELL_ACTIONS`] is the list itself: the shell registers it with HyperWM (its `embedded::DISPATCHERS` is this
//! constant). The settings application has no page that offers the actions: the compositor's key bindings and gestures
//! are set in the Lua files.

/// One dispatcher action the shell registers (docs/SHELL-P7.md section 9): the dispatcher's name, the argument of
/// this action and a label for Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DispatcherAction {
    /// The dispatcher (`hyper-shell`).
    pub dispatcher: &'static str,
    /// Its argument for this action (an IPC call: `TARGET FUNCTION [ARGS]`).
    pub argument: &'static str,
    /// What the action does, for Settings.
    pub label: &'static str,
}

impl DispatcherAction {
    /// The `TARGET` and `FUNCTION` words of the argument; `None` when it has fewer than two words.
    pub fn target_function(&self) -> Option<(&'static str, &'static str)> {
        let mut words = self.argument.split_whitespace();
        Some((words.next()?, words.next()?))
    }
}

const fn action(argument: &'static str, label: &'static str) -> DispatcherAction {
    DispatcherAction {
        dispatcher: SHELL_DISPATCHER,
        argument,
        label,
    }
}

/// The dispatcher actions of the shell (docs/SHELL-P7.md section 9): one per IPC function a key binding or a gesture
/// makes sense for.
pub const SHELL_ACTIONS: &[DispatcherAction] = &[
    action("shell drawer", "Open or close all apps"),
    action("shell toggleHome", "Go home or back to the windows"),
    action("shell recents", "Open or close the overview"),
    action(
        "shell shade notifications",
        "Open or close the notifications",
    ),
    action("shell shade quickSettings", "Open or close quick settings"),
    action("shell power", "Open or close the power menu"),
    action("shell lock", "Lock the screen"),
    action("shell close", "Close what the shell shows"),
    action("settings toggle", "Open or close Settings"),
];

/// The dispatcher every shell action runs through.
pub const SHELL_DISPATCHER: &str = "hyper-shell";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shell_action_is_the_shell_dispatcher_with_a_target_and_a_function() {
        assert!(SHELL_ACTIONS.iter().all(|action| {
            action.dispatcher == SHELL_DISPATCHER && action.target_function().is_some()
        }));
        assert!(
            SHELL_ACTIONS
                .iter()
                .any(|action| action.argument == "settings toggle")
        );
    }
}
