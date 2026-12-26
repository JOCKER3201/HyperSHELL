// hyper-shell, no QML counterpart: Modules/Lock (phase P4): the lock screen, Android's keyguard and bouncer on the
// session lock, checked by PAM, locked by the shell, by IPC, by logind and by the idle policy (docs/SHELL-P4.md).
//
// This file is final (docs/SHELL-P4.md, "Ownership"); every file below is p4-lock's.

pub mod auth_controller;
pub mod bouncer;
#[allow(clippy::module_inception)]
pub mod lock;
pub mod lock_clock;
pub mod lock_notification_source;
pub mod lock_notifications;
pub mod lock_screen;
pub mod lock_status_bar;
pub mod logind_lock;
pub mod media_card;
pub mod notification_icon;
pub mod pam_authenticator;
pub mod password_field;
