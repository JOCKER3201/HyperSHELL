// hyper-shell, no QML counterpart: the shell's dialogs for the polkit, NetworkManager and BlueZ agents (phase P2;
// docs/SHELL.md, "Agents and dialogs").
//
// This file is final (docs/SHELL.md, "Ownership"); the files are p2-osd-power-tray-dialogs'.

pub mod dialog_card;
pub mod dialog_window;
#[allow(clippy::module_inception)]
pub mod dialogs;
pub mod end_session;
pub mod end_session_dialog;
pub mod pairing_dialog;
pub mod password_field;
pub mod polkit_dialog;
pub mod secrets_dialog;
