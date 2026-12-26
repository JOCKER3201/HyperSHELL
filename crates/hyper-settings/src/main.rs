// hyper-shell, no QML counterpart: hyper-settings, HyperDE's settings application (docs/SETTINGS.md is the contract).
//
// Owner: contract (final).

//! hyper-settings: the shell's settings (`org.hyperde.shell`) and the compositor's (`org.hyperde.hyperwm`) on designed
//! pages, and every key of both schemas on the generated Advanced page, in the shell's Material 3 look, on HyperTK.
//!
//! The module list is fixed by the contract; owners add private submodules only inside their own modules'
//! directories.

#![forbid(unsafe_code)]

mod advanced;
mod app;
mod cli;
mod controls;
mod fonts;
mod metrics;
mod nav;
mod overlay;
mod page;
mod page_view;
mod pages;
mod registry;
mod schema;
mod search;
mod store;
mod style;
mod theme;
mod window;

#[cfg(test)]
mod testing;

fn main() -> std::process::ExitCode {
    cli::main()
}
