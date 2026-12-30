// hyper-shell, no QML counterpart: hyper-settings, HyperDE's settings application (docs/SETTINGS.md is the contract).
//
// Owner: settings-core. The module list is the contract's (docs/SETTINGS.md section 3); owners add private submodules
// only inside their own modules' directories.

//! hyper-settings: every option of GNOME Settings that works on this system and the Desktop category with this
//! desktop's own options, in DankMaterialShell's settings look, on HyperTK.
//!
//! The `hyper-settings` program is the application ([`app::run`]: its own App, window, theme, fonts and clock, and its
//! IPC server `hyper-settings` with the target `settings`); the shell opens or raises it through that IPC, or starts
//! the program. The shell links the library only for what it shares with the application: the dispatcher list
//! ([`shell_dispatchers::SHELL_ACTIONS`]), the session's housekeeping tasks ([`session::SessionTasks`]) and the pages'
//! constants. Every module is public so that the page builders' code and tests reach the shared API.

#![forbid(unsafe_code)]

pub mod app;
pub mod cli;
pub mod compositor;
pub mod compositor_lists;
pub mod controls;
pub mod data;
pub mod frame;
pub mod host;
pub mod page;
pub mod pages;
pub mod registry;
pub mod search;
pub mod service;
pub mod services;
pub mod session;
pub mod shell_dispatchers;
pub mod style;
pub mod theme;

#[cfg(test)]
pub(crate) mod testing;

pub use host::{FontFamilies, Host, LocalDateTime, ThemeSource};
pub use service::{OpenError, SettingsService};

/// The version every part of hyper-settings reports (docs/SETTINGS.md: 0.0.1).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The name of the IPC target `settings` (docs/SETTINGS.md section 12.1): the application's on its own server
/// ([`app::APP_IPC_NAME`]), and the shell's, which opens or raises the application.
pub const IPC_TARGET: &str = "settings";

/// The settings window's app id (the desktop entry's name); the compositor's client class of the window.
pub const APP_ID: &str = "hyper-settings";

/// The shell's IPC name, whose target list tells which shell actions the pages offer (hyper-shell's `ipc::IPC_NAME`).
pub const SHELL_IPC_NAME: &str = "hyper-shell";
