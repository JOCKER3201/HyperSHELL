// hyper-shell, no QML counterpart: the shell restarted in process after a panic (docs/SHELL-P7.md section 10). The
// shell is HyperWM with the shell inside; a panic in a shell call is caught by the embed contract, which drops the
// shell object and registers a new one from the shell's factory while the compositor, its clients and their windows
// stay. With `HYPER_SHELL_TEST_PANIC=1` the shell's dispatcher has the test-only call `debug panic`, which panics right
// inside the dispatcher call.
//
// The test starts the shell in a rig of its own (tests/common), opens a fixture window (`hypertk-toplevel`), runs
// `hyperctl dispatch hyper-shell debug panic` and checks that afterwards hyperctl and the shell's IPC answer, the
// window is where it was (same address, workspace, monitor and size), the shell's frame is on every output again, the
// panic is in the compositor's log, and so is HyperWM's own restart line ("embed: shell hyper-shell panicked,
// restarting it (restart 1)", crates/compositor/src/embed/registration.rs in HyperWM's repository). Where the shell
// drew on the compositor's device before the panic, HyperTK's "drawing on the compositor's device" (once per shell
// object) shows once more as well. HyperWM's restart policy allows 5 restarts in 60 s; the test panics once.
//
// HyperWM writes its restart line to its log file, which it does not flush while it runs (a pending HyperWM fix). When
// the line is missing the test fails with the evidence: HyperTK's "the shell starts again after 1 restarts"
// (src/embedded/start.rs) and the device line in the compositor's output show that the restart happened, while
// HyperWM's log file holds no `embed:` line at all. HyperTK's line alone never passes the test.
//
// Run: cargo test --offline -p hyper-shell --test rig_restart -- --ignored --test-threads=1, with
// HYPERTK_RIG_HYPERCTL set (hypertk-toplevel built in HyperTK or named by
// HYPERTK_TOPLEVEL).

mod common;

use std::process::{Child, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The panic message of the test-only call through the dispatcher (src/embedded/dispatchers.rs).
const PANIC_LINE: &str = "hyper-shell debug panic: the test-only panic";
/// HyperWM's line of the first restart of the shell registered as `hyper-shell` (its embed registration's
/// `restart_once`).
const RESTART_LINE: &str = "embed: shell hyper-shell panicked, restarting it (restart 1)";
/// HyperTK's line of a shell object that found the compositor's device (crates/hypertk/src/embedded/mod.rs); only with
/// a device that HyperTK draws on.
const DEVICE_LINE: &str = "drawing on the compositor's device";
/// The shell's own line when a restarted shell object starts it (src/embedded/start.rs).
const SHELL_RESTART_LINE: &str = "the shell starts again after 1 restarts";
/// What every line of HyperWM's embedding writes to its log starts with.
const EMBED_PREFIX: &str = "embed:";
/// The fixture window's app id.
const CLASS: &str = "org.example.RigRestart";

/// Polls `condition` every 50 ms until it holds or `timeout` passes.
fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        sleep(Duration::from_millis(50));
    }
}

/// A fixture window (`hypertk-toplevel`), killed by its PID on drop.
struct Window(Child);

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The fixture window as `hyperctl -j clients` lists it.
fn client() -> Option<Value> {
    common::hyperctl_json(&["-j", "clients"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|client| client["class"].as_str() == Some(CLASS))
}

/// What must not change across the restart: the window's address, workspace, monitor, place and size.
fn placement(client: &Value) -> Value {
    serde_json::json!({
        "address": client["address"],
        "workspace": client["workspace"]["id"],
        "monitor": client["monitor"],
        "at": client["at"],
        "size": client["size"],
        "fullscreen": client["fullscreen"],
    })
}

/// The outputs on which the shell's frame is shown.
fn frame_outputs() -> Vec<String> {
    let mut outputs: Vec<String> = common::layers()
        .into_iter()
        .filter(|layer| layer.namespace == "hyper-shell:frame")
        .map(|layer| layer.output)
        .collect();
    outputs.sort();
    outputs.dedup();
    outputs
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_panicking_shell_is_restarted_and_the_windows_stay() {
    let shell = common::start_shell(&[("HYPER_SHELL_TEST_PANIC", "1")], Duration::from_secs(30));
    let all_outputs: Vec<String> = {
        let mut names: Vec<String> = common::monitors()
            .iter()
            .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
            .collect();
        names.sort();
        names
    };
    assert!(
        wait_for(Duration::from_secs(10), || frame_outputs() == all_outputs),
        "the frame on every output before the panic: {:?}",
        common::layers()
    );
    let _window = Window(
        common::rig_command(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", CLASS, "--title", CLASS, "--color", "3060c0"])
        .args(["--size", "640x400", "--seconds", "120", "--shm"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("hypertk-toplevel starts"),
    );
    assert!(
        wait_for(Duration::from_secs(20), || client().is_some()),
        "{CLASS} mapped"
    );
    // Settled: the same placement twice in a row.
    let mut before = placement(&client().expect("the window"));
    assert!(
        wait_for(Duration::from_secs(5), || {
            sleep(Duration::from_millis(200));
            let now = placement(&client().expect("the window"));
            let settled = now == before;
            before = now;
            settled
        }),
        "the window settles"
    );
    assert!(
        !shell.log_text().contains(RESTART_LINE),
        "no restart before the panic:\n{}",
        shell.log_text()
    );
    let starts_before = shell.log_text().matches(DEVICE_LINE).count();

    // The panic, inside the dispatcher call; HyperWM's answer to the call is not checked (the call did not finish).
    let _ = common::hyperctl(&["dispatch", "hyper-shell", "debug panic"]);

    // The restart, as HyperWM logs it or as the restarted shell does; HyperWM's line is checked at the end.
    assert!(
        wait_for(Duration::from_secs(10), || {
            let log = shell.log_text();
            log.contains(RESTART_LINE) || log.contains(SHELL_RESTART_LINE)
        }),
        "the shell is restarted (\"{RESTART_LINE}\" or \"{SHELL_RESTART_LINE}\"):\n{}",
        shell.log_text()
    );
    assert!(
        shell.log_text().contains(PANIC_LINE),
        "the panic's message is in the compositor's log:\n{}",
        shell.log_text()
    );
    if starts_before > 0 {
        assert!(
            wait_for(Duration::from_secs(10), || shell
                .log_text()
                .matches(DEVICE_LINE)
                .count()
                > starts_before),
            "the restarted shell object looked for the device again (\"{DEVICE_LINE}\" once more):\n{}",
            shell.log_text()
        );
    }
    // The compositor answers, and so does the restarted shell.
    assert!(
        common::hyperctl(&["version"]).contains("HyperWM"),
        "hyperctl answers after the restart"
    );
    assert!(
        wait_for(Duration::from_secs(10), || common::ipc(&[
            "shell", "version"
        ]) == (0, "0.0.1\n".to_owned())),
        "the restarted shell answers its IPC:\n{}",
        shell.log_text()
    );
    assert!(
        wait_for(Duration::from_secs(10), || frame_outputs() == all_outputs),
        "the restarted shell's frame on every output again: {:?}",
        common::layers()
    );
    // The window stayed where it was.
    let after = placement(&client().expect("the window survives the shell's restart"));
    assert_eq!(after, before, "the window is unchanged by the restart");
    assert!(
        shell
            .rig
            .compositor_pid()
            .is_some_and(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists()),
        "the compositor process is the same one"
    );
    // HyperWM's own restart line.
    if !wait_for(Duration::from_secs(5), || {
        shell.log_text().contains(RESTART_LINE)
    }) {
        panic!("{}", missing_restart_line(&shell, starts_before));
    }
}

/// Why HyperWM's restart line is missing, from the evidence in the logs: when the restarted shell's line (and, where
/// the shell draws on the compositor's device, the device line once more) is in the compositor's output while HyperWM's
/// log file holds no `embed:` line at all, the file is not flushed while HyperWM runs; otherwise the line is missing
/// for another reason, and the message says what the log file holds.
fn missing_restart_line(shell: &common::RunningShell, starts_before: usize) -> String {
    let output = std::fs::read_to_string(&shell.log).unwrap_or_default();
    let hyperwm_log = shell.rig.hyperwm_log();
    let file = hyperwm_log
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let embed_lines: Vec<&str> = file
        .lines()
        .filter(|line| line.contains(EMBED_PREFIX))
        .collect();
    let restarted = output.contains(SHELL_RESTART_LINE)
        && output.contains(PANIC_LINE)
        && (starts_before == 0 || output.matches(DEVICE_LINE).count() > starts_before);
    let evidence: Vec<&str> = output
        .lines()
        .filter(|line| {
            line.contains(SHELL_RESTART_LINE)
                || line.contains(PANIC_LINE)
                || line.contains(DEVICE_LINE)
        })
        .collect();
    let file_state = format!(
        "{} ({} bytes, {} lines, {} `{EMBED_PREFIX}` lines)",
        hyperwm_log.as_ref().map_or_else(
            || "no HyperWM log file".to_owned(),
            |path| path.display().to_string()
        ),
        file.len(),
        file.lines().count(),
        embed_lines.len()
    );
    if restarted && embed_lines.is_empty() {
        format!(
            "HyperWM's log is not flushed while it runs (pending HyperWM fix: log flushing); the restart itself \
             happened: {}\nHyperWM's log file: {file_state}",
            evidence.join("\n")
        )
    } else {
        format!(
            "HyperWM does not log that it restarts the shell (\"{RESTART_LINE}\"); HyperWM's log file: {file_state}, \
             its embed lines:\n{}\nthe compositor's output:\n{output}",
            embed_lines.join("\n")
        )
    }
}
