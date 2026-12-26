// hyper-shell, no QML counterpart: hyper-dialog, the dialog Hyprland runs as `hyprland-dialog` for its questions
// (docs/DIALOG.md is the contract).

//! hyper-dialog: Hyprland's `hyprland-dialog` command line and answer channel (the chosen button's label on stdout)
//! in HyperDE's look, on HyperTK.
//!
//! The module list is fixed by the contract; private submodules may be added inside any module's directory.

#![forbid(unsafe_code)]

mod cli;
mod dialog;
mod fonts;
mod markup;
mod metrics;
mod settings;
mod theme;

fn main() -> std::process::ExitCode {
    cli::main()
}
