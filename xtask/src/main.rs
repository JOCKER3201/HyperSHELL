// hyper-shell, no upstream counterpart.
//
//! `cargo xtask`: hyper-shell workspace tasks. `license-check`, `check-glibc` and `rig` (HyperTK's test rig) are
//! the tasks of HyperTK's `hypertk-xtask` library, applied to this workspace; `shell` starts the shell in that rig
//! ([`shells`]) and reaches the rig it started.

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
        Some("shell") => shells::run_cli(&args[1..], &root),
        Some("help" | "--help" | "-h") => {
            println!("{USAGE}{}", shells::USAGE);
            hypertk_xtask::cli::run(&args, &root)
        }
        _ => hypertk_xtask::cli::run(&args, &root),
    }
}
