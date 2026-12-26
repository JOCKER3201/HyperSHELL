// Ported from hyper-shell (Apache-2.0):
//   tools/hyper-shell.in
// See LICENSES/Apache-2.0.txt.
//
// PORT: the launcher script becomes the binary's command line (`cli.rs`): `hyper-shell` runs the shell itself (no QML
// runtime), `hyper-shell ipc TARGET FUNCTION [ARGS]` calls it through HyperTK's IPC, `hyper-shell --version`.

//! hyper-shell, Android's system interface as a desktop shell, on HyperTK: the QML shell ported 1:1 (docs/PORT-MAP.md;
//! the structure of this crate and the contract of phase P1 are in docs/SHELL.md).
//!
//! This file is final: the module declarations are fixed by the contract (docs/SHELL.md, "Ownership"); builders add
//! private submodules only inside their own files.

// The only `unsafe` is `localtime_r` in services/clock.rs (the panel's clock in the local time zone).
#![deny(unsafe_op_in_unsafe_fn)]

mod app_drawer;
mod cli;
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
mod navigation;
mod notifications;
mod osd;
mod panel;
mod power_menu;
mod recents;
mod screen_shell;
mod screensaver;
mod services;
mod shade;
mod shaders;
mod shell;
mod wallpaper;
mod widgets;

fn main() -> std::process::ExitCode {
    cli::main()
}
