// hyper-shell, no QML counterpart: the `hyper-settings` program's command line (docs/SETTINGS.md section 12.2), run
// with a cleared environment: help, version, usage errors, `--pages` without a window, the App's error when there is
// neither a running instance nor a Wayland display, `ipc` against no instance, and what a second start sends to the
// running instance (a fake IPC server on the `hyper-settings` socket speaking HyperTK's wire format, version 1, in a
// private runtime directory): `openWithToken(TARGET, $XDG_ACTIVATION_TOKEN)`, then `search(TEXT)`; the instance's
// refusal on stderr with exit 1.
//
// Owner: settings-core.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The program with a cleared environment and a private, empty runtime directory (no instance answers there, no
/// Wayland display). The directory is short (socket paths must fit `sun_path`, whatever the target directory) and lives
/// until the program has exited.
fn launcher(args: &[&str]) -> Output {
    let runtime = hypertk::core::testing::ShortTempDir::new("hsrun").expect("a runtime directory");
    Command::new(env!("CARGO_BIN_EXE_hyper-settings"))
        .args(args)
        .env_clear()
        .env("XDG_RUNTIME_DIR", runtime.path())
        .output()
        .expect("the program runs")
}

#[test]
fn help_and_version_print_on_stdout() {
    for flag in ["--help", "-h"] {
        let output = launcher(&[flag]);
        assert!(output.status.success());
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.starts_with("Usage: hyper-settings"), "{text}");
    }
    let output = launcher(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "hyper-settings 0.0.1\n"
    );
}

#[test]
fn usage_errors_exit_2_with_the_message_and_the_usage() {
    for (args, message) in [
        (&["--bogus"][..], "hyper-settings: unknown option --bogus"),
        (
            &["--search"][..],
            "hyper-settings: --search requires a value",
        ),
        (&["a", "b"][..], "hyper-settings: too many arguments"),
    ] {
        let output = launcher(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.starts_with(message), "{text}");
        assert!(text.contains("Usage: hyper-settings"), "{text}");
    }
}

#[test]
fn without_an_instance_or_a_wayland_display_the_app_error_exits_1() {
    let output = launcher(&["network/wifi"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stderr);
    // The App's error (it cannot connect to a compositor), on the program's own line; nothing else happened.
    assert!(
        text.lines().any(|line| line
            .starts_with("hyper-settings: the application could not start (Wayland connection): ")),
        "{text}"
    );
    assert!(!text.contains("panicked"), "{text}");
    assert_eq!(output.stdout, b"");
}

#[test]
fn ipc_against_no_instance_fails_with_a_clear_message() {
    let output = launcher(&["ipc", "show"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        text,
        "hyper-settings: no settings application is running (start it with `hyper-settings`)\n"
    );
    // Without words: the usage of the IPC command line, exit 2.
    let output = launcher(&["ipc"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("hyper-settings ipc show"));
}

#[test]
fn pages_lists_the_designed_pages_of_the_embedded_catalogues() {
    // The model comes from the catalogues built into the program (no installed schema is read): every designed page,
    // whatever the environment (docs/SETTINGS.md section 4.5).
    let runtime = hypertk::core::testing::ShortTempDir::new("hsrun").expect("a runtime directory");
    let empty = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("launcher-no-data");
    std::fs::create_dir_all(&empty).expect("an empty data directory");
    let output = Command::new(env!("CARGO_BIN_EXE_hyper-settings"))
        .arg("--pages")
        .env_clear()
        .env("XDG_RUNTIME_DIR", runtime.path())
        .env("XDG_DATA_HOME", &empty)
        .env("XDG_DATA_DIRS", &empty)
        .output()
        .expect("the program runs");
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines.iter().all(|line| line.split('\t').count() == 2),
        "{text}"
    );
    // Section 4.1's ids and titles.
    assert!(lines.contains(&"desktop/home\tHome and dock"), "{text}");
    assert!(lines.contains(&"appearance\tAppearance"), "{text}");
    assert!(lines.contains(&"power\tPower and lock"), "{text}");
    // The compositor's own pages are gone: its options are set in the Lua files.
    assert!(
        !lines.iter().any(|line| line.contains("compositor")),
        "{text}"
    );
    // There is no page of generated keys: whatever no page shows is set in the Lua files.
    assert!(
        !lines.iter().any(|line| line.starts_with("advanced")),
        "{text}"
    );
}

/// A fake running instance: an IPC server at `<runtime>/hypertk-ipc/hyper-settings.sock`; it records each call as
/// `function(arg, arg)` and answers `openWithToken` with `open_answer` (`{"ok": TEXT}`), every other call with
/// `{"ok": null}`; it serves until `calls` connections or 10 s.
fn fake_instance(
    runtime: &Path,
    open_answer: &'static str,
    calls: usize,
) -> (Arc<Mutex<Vec<String>>>, std::thread::JoinHandle<()>) {
    let dir = runtime.join("hypertk-ipc");
    std::fs::create_dir_all(&dir).expect("the IPC directory");
    let listener = UnixListener::bind(dir.join("hyper-settings.sock")).expect("the socket");
    listener.set_nonblocking(true).expect("non-blocking");
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    let thread = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(10);
        let mut served = 0;
        while served < calls && Instant::now() < end {
            let (stream, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
            };
            stream.set_nonblocking(false).expect("blocking");
            let mut line = String::new();
            BufReader::new(&stream)
                .read_line(&mut line)
                .expect("the request");
            let request: serde_json::Value = serde_json::from_str(&line).expect("JSON");
            let call = &request["call"];
            assert_eq!(call["target"], "settings", "{request}");
            let function = call["function"].as_str().expect("a function").to_owned();
            let args: Vec<String> = call["args"]
                .as_array()
                .expect("arguments")
                .iter()
                .map(|arg| arg.as_str().expect("string arguments").to_owned())
                .collect();
            seen.lock()
                .unwrap()
                .push(format!("{function}({})", args.join(", ")));
            let answer = if function == "openWithToken" {
                serde_json::json!({ "ok": open_answer })
            } else {
                serde_json::json!({ "ok": null })
            };
            let mut stream = stream;
            writeln!(stream, "{answer}").expect("the answer");
            served += 1;
        }
    });
    (log, thread)
}

/// The program against a runtime directory, with `token` as `XDG_ACTIVATION_TOKEN` when given.
fn launcher_in(runtime: &Path, args: &[&str], token: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hyper-settings"));
    command
        .args(args)
        .env_clear()
        .env("XDG_RUNTIME_DIR", runtime);
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    command.output().expect("the program runs")
}

#[test]
fn a_second_start_forwards_the_target_with_the_token_then_the_search() {
    let runtime = hypertk::core::testing::ShortTempDir::new("launch").expect("a runtime directory");
    let (log, server) = fake_instance(runtime.path(), "", 2);
    let output = launcher_in(
        runtime.path(),
        &["network/wifi", "--search", "proxy"],
        Some("activation-123"),
    );
    server.join().expect("the fake ends");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"");
    assert_eq!(
        *log.lock().unwrap(),
        [
            "openWithToken(network/wifi, activation-123)",
            "search(proxy)"
        ]
    );
    // Without a target or a token: the current page, an empty token, no search.
    let runtime = hypertk::core::testing::ShortTempDir::new("launch").expect("a runtime directory");
    let (log, server) = fake_instance(runtime.path(), "", 1);
    let output = launcher_in(runtime.path(), &[], None);
    server.join().expect("the fake ends");
    assert!(output.status.success());
    assert_eq!(*log.lock().unwrap(), ["openWithToken(, )"]);
}

#[test]
fn the_running_instances_refusal_is_printed_and_exits_1() {
    let runtime = hypertk::core::testing::ShortTempDir::new("launch").expect("a runtime directory");
    let (log, server) = fake_instance(runtime.path(), "no page or key nope", 1);
    let output = launcher_in(runtime.path(), &["nope", "--search", "x"], Some("t"));
    server.join().expect("the fake ends");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "hyper-settings: no page or key nope\n"
    );
    // The search is not sent after a refusal.
    assert_eq!(*log.lock().unwrap(), ["openWithToken(nope, t)"]);
}
