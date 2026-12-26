// hyper-shell, no QML counterpart: hyper-screenshot as a process, for what is decided before any connection (the
// command line): no compositor, no bus, an empty environment.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Output, Stdio};

fn run(args: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hyper-screenshot"))
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("hyper-screenshot starts")
}

#[test]
fn an_argument_that_is_not_utf8_is_a_usage_error() {
    // A Latin-1 file name: std::env::args would panic (exit status 101); converting it lossily would write a file
    // under a name nobody gave.
    let name = OsStr::from_bytes(b"shot-\xe9.png");
    let output = run(&[
        OsStr::new("full"),
        OsStr::new("--filename"),
        name,
        OsStr::new("--no-clipboard"),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Error: invalid argument \"shot-\u{fffd}.png\": not valid UTF-8"),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn usage_errors_exit_1_without_a_display() {
    // cobra: `Error: unknown flag: --x` and the hint, exit 1, before anything connects.
    let output = run(&[OsStr::new("full"), OsStr::new("--bogus")]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "Error: unknown flag: --bogus\nRun 'hyper-screenshot full --help' for usage.\n"
    );
    let output = run(&[OsStr::new("--version")]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"hyper-screenshot 0.0.1\n");
}
