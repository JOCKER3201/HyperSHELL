// hyper-shell, no QML counterpart.
//
//! `cargo xtask`: hyper-shell workspace tasks. `license-check`, `check-glibc` and `rig` (HyperTK's test rig) are
//! the tasks of HyperTK's `hypertk-xtask` library, applied to this workspace; `shell` and `compare` run the QML shell
//! and the Rust shell in that rig ([`shells`]), through the P2 and P3 scenes ([`scenes`]), and measure the
//! differences ([`report`]).

mod fixture_tray;
mod report;
mod scenes;
mod shells;

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
hyper-shell's tasks (besides HyperTK's tasks below):
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root =
        hypertk_xtask::workspace_root(manifest_dir).unwrap_or_else(|| manifest_dir.join(".."));
    match args.first().map(String::as_str) {
        Some(task @ ("shell" | "compare")) => shells::run_cli(task, &args[1..], &root),
        // Run by `compare` inside the rig: the tray scene's item.
        Some("fixture-tray-item") => match fixture_tray::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("xtask fixture-tray-item: {error}");
                ExitCode::FAILURE
            }
        },
        Some("help" | "--help" | "-h") => {
            println!("{USAGE}{}", shells::USAGE);
            hypertk_xtask::cli::run(&args, &root)
        }
        _ => hypertk_xtask::cli::run(&args, &root),
    }
}
