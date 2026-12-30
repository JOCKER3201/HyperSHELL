// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/cmd/dms/main.go (the dispatch of `dms screenshot` and `dms color pick`)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: one program with the two command trees of `dms` (docs/SCREENSHOT.md, "Command line") on HyperTK instead of
// DMS's own Wayland client.

//! hyper-screenshot, HyperDE's screenshot application and colour picker: DankMaterialShell's `dms screenshot` and
//! `dms color pick` ported to Rust on HyperTK (docs/SCREENSHOT.md is the contract).
//!
//! The module list is fixed by the contract; private submodules may be added inside any module's directory.

// The only `unsafe` is `libc::getuid` (lock.rs), `libc::localtime_r` (paths.rs), `libc::kill` (scroll/binds.rs) and,
// in a test, `libc::raise` (session.rs).
#![deny(unsafe_op_in_unsafe_fn)]

mod canvas;
mod capture;
mod cli;
mod clipboard;
mod colorpicker;
mod config;
mod encode;
mod hyperwm;
mod lock;
mod notify;
mod paths;
mod run;
mod scroll;
mod selector;
mod session;
mod shell_ipc;
mod state;
mod stitch;
mod theme;

fn main() -> std::process::ExitCode {
    cli::main()
}

#[cfg(test)]
mod test_support {
    use std::path::PathBuf;

    /// The target directory's `tmp`, where cargo's `CARGO_TARGET_TMPDIR` points for integration tests; unit tests of
    /// a binary do not get that variable, so it is found from the test executable (`<target>/<profile>/deps/…`).
    pub fn tmp_dir() -> PathBuf {
        let exe = std::env::current_exe().expect("the test executable");
        let target = exe
            .parent()
            .and_then(|deps| deps.parent())
            .and_then(|profile| profile.parent())
            .expect("the target directory");
        let dir = target.join("tmp");
        std::fs::create_dir_all(&dir).expect("the target's tmp directory");
        dir
    }
}
