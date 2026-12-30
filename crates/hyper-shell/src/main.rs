// Ported from hyper-shell (Apache-2.0):
//   tools/hyper-shell.in
// See LICENSES/Apache-2.0.txt.
//
// PORT: the launcher's `ipc` case is this binary's `ipc` command (`hypertk::ipc::run_cli("hyper-shell", ...)`); running
// the shell is running HyperWM with the shell inside, and `--version`/`--help` are the compositor's.

//! The `hyper-shell` binary: the HyperWM compositor with the shell inside
//! (docs/SHELL-P7.md section 4). The command line is the compositor's (`hyper-shell --help` is HyperWM's), plus one
//! command of the shell's own: `hyper-shell ipc TARGET FUNCTION [ARGS]` (also `ipc call ...` and `ipc show`) calls
//! the running shell through HyperTK's IPC and never starts the compositor.
//!
//! Only one shell runs per session (section 4.3): when another shell answers on the shell's IPC socket, the binary
//! logs it and runs the compositor alone.
//!
//! The compositor's `--safe-mode` also reaches the embedded shell: only the defaults of hyper-shell.lua load, as with
//! `HYPERDE_SAFE_MODE=1`.

mod loop_driver;

use std::os::unix::net::UnixStream;

/// Whether another shell answers on the shell's IPC socket.
fn another_shell_runs() -> bool {
    hypertk::ipc::socket_path(hyper_shell::embedded::IPC_NAME)
        .is_some_and(|path| UnixStream::connect(path).is_ok())
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    // The shell's IPC client, before anything of the compositor: the compositor's own command line (start-hyperwm
    // passes `--watchdog-fd` first) never starts with `ipc`.
    if args.get(1).map(String::as_str) == Some("ipc") {
        return hypertk::ipc::run_cli(hyper_shell::embedded::IPC_NAME, &args[2..]);
    }
    // The shell's and HyperTK's log lines (stderr, `HYPERTK_LOG`); without it every one of them is lost.
    if let Err(error) = hypertk::core::log::init() {
        eprintln!("hyper-shell: no logger: {error}");
    }
    let factory = if another_shell_runs() {
        eprintln!(
            "hyper-shell: another hyper-shell is running; the compositor runs without the shell"
        );
        None
    } else {
        // The compositor reads its own command line; the flag is the same word there.
        let safe_mode = args.iter().skip(1).any(|arg| arg == "--safe-mode");
        Some(hyper_shell::embedded::shell_factory(
            loop_driver::compositor_loop(),
            safe_mode,
        ))
    };
    let code = hyperwm_compositor::main::main(args, factory);
    std::process::ExitCode::from(u8::try_from(code).unwrap_or(1))
}
