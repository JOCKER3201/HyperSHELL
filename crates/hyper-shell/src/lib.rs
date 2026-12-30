// Ported from hyper-shell (Apache-2.0):
//   tools/hyper-shell.in
// See LICENSES/Apache-2.0.txt.
//
// PORT: the launcher script becomes the binary's command line (src/main.rs): `hyper-shell` is HyperWM with the shell
// inside (no QML runtime), `hyper-shell ipc TARGET FUNCTION [ARGS]` calls the running shell through HyperTK's IPC;
// `--version` and `--help` are the compositor's.

//! hyper-shell, Android's system interface as a desktop shell, on HyperTK: the QML shell ported 1:1 (docs/PORT-MAP.md;
//! the structure of this crate and the contract of phase P1 are in docs/SHELL.md).
//!
//! The crate is a library with one binary, `hyper-shell`: HyperWM with the shell inside (docs/SHELL-P7.md). The shell
//! runs only there, the way gnome-shell runs inside mutter: its services are HyperWM's in-process compositor service
//! (`embedded`), and HyperWM's own home, overview and gesture navigation replace the QML's home driver, Recents and
//! Navigation modules. The module declarations are fixed by the contracts (docs/SHELL.md, "Ownership";
//! docs/SHELL-P7.md section 2); builders add private submodules only inside their own files.

// The only `unsafe` is `localtime_r` in services/clock.rs (the panel's clock in the local time zone).
#![deny(unsafe_op_in_unsafe_fn)]

mod app_drawer;
mod bridge;
mod context;
mod core;
mod debug;
mod dialogs;
mod dock;
mod frame;
mod home;
mod idle;
mod ipc;
mod keyboard;
mod lock;
mod notifications;
mod osd;
mod panel;
mod power_menu;
mod screen_shell;
mod screensaver;
mod services;
mod settings_app;
mod shade;
mod shaders;
mod shell;
mod wallpaper;
mod widgets;

pub mod embedded;
