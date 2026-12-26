// hyper-shell, no QML counterpart: rig tests of the shell's startup, IPC, screens and windows (docs/SHELL.md, "Tests").
//
// Owner: shell-core.

mod common;

use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// A mouse and a keyboard, no touchscreen: the profile does not depend on the rig's virtual devices.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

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

/// The rig's outputs (`hyprctl monitors -j`).
fn outputs() -> Vec<String> {
    common::monitors()
        .iter()
        .filter_map(|monitor| {
            monitor
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

fn namespaces_on(output: &str) -> Vec<String> {
    common::layers()
        .into_iter()
        .filter(|layer| layer.output == output)
        .map(|layer| layer.namespace)
        .collect()
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn the_shell_answers_its_version_over_ipc() {
    let _shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    // Core/Version.qml through ShellState's IpcHandler: `qs ipc call shell version` prints 0.0.1.
    assert_eq!(
        common::ipc(&["shell", "version"]),
        (0, "0.0.1\n".to_owned())
    );
    assert_eq!(
        common::ipc(&["call", "shell", "version"]),
        (0, "0.0.1\n".to_owned())
    );
    // An unknown function is an error answer (exit code 1).
    assert_eq!(common::ipc(&["shell", "nothing"]).0, 1);
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn ipc_show_lists_shell_then_frame() {
    // P1's modules only: the P2 and P3 modules register their targets after these (tests/rig_p2_core.rs).
    let _shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", "Wallpaper"),
        ],
        Duration::from_secs(30),
    );
    // ShellState.qml's and KeyboardState.qml's IpcHandlers, in the order the shell registers them (docs/SHELL.md
    // section 9); `ipc show` prints `target T` and `  function f(p: type): type` lines.
    let expected = "\
target shell
  function drawer(): void
  function home(): void
  function toggleHome(): void
  function recents(): void
  function shade(panel: string): void
  function power(): void
  function lock(): void
  function close(): void
  function version(): string
  function wallpaper(path: string): string
target frame
  function inset(output: string, px: real): string
  function menu(output: string, host: string, x: real, y: real): string
  function state(): string
";
    assert_eq!(common::ipc(&["show"]), (0, expected.to_owned()));
    // frame without HYPER_SHELL_DEV=1.
    assert_eq!(
        common::ipc(&["frame", "inset", "HTK-1", "200"]),
        (0, "HYPER_SHELL_DEV=1 needed\n".to_owned())
    );
    assert_eq!(
        common::ipc(&["shell", "wallpaper", "relative.png"]),
        (0, "the wallpaper's path must be absolute\n".to_owned())
    );
    assert_eq!(
        common::ipc(&["shell", "wallpaper", ""]),
        (0, "the default wallpaper\n".to_owned())
    );
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_second_instance_exits_with_1() {
    let shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let dir = common::test_dir("second");
    std::fs::create_dir_all(dir.join("home")).unwrap();
    let log = dir.join("second.log");
    let mut second = common::spawn_command(&dir, &[("HYPER_SHELL_INPUT", INPUT)]);
    second.stderr(std::fs::File::create(&log).unwrap());
    let mut child = second.spawn().expect("the second instance starts");
    let mut status = None;
    assert!(
        wait_for(Duration::from_secs(30), || {
            status = child.try_wait().unwrap();
            status.is_some()
        }),
        "the second instance kept running"
    );
    assert_eq!(status.unwrap().code(), Some(1));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(
        text.contains("another hyper-shell is running ("),
        "the second instance's log: {text}"
    );
    // The first one still answers.
    assert_eq!(common::ipc(&["shell", "version"]).0, 0);
    drop(shell);
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn sigterm_exits_0_and_removes_the_socket() {
    let mut shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let socket = std::path::Path::new(&std::env::var_os("XDG_RUNTIME_DIR").unwrap())
        .join("hypertk-ipc/hyper-shell.sock");
    assert!(socket.exists());
    let killed = Command::new("kill")
        .args(["-TERM", &shell.child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(killed.success());
    let mut status = None;
    assert!(
        wait_for(Duration::from_secs(20), || {
            status = shell.child.try_wait().unwrap();
            status.is_some()
        }),
        "the shell did not end on SIGTERM:\n{}",
        shell.log_text()
    );
    assert_eq!(status.unwrap().code(), Some(0), "{}", shell.log_text());
    assert!(!socket.exists(), "the IPC socket is gone");
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn the_debug_overlay_shows_on_every_output() {
    let _shell = common::start_shell(
        &[("HYPER_SHELL_INPUT", INPUT), ("HYPER_SHELL_DEBUG", "1")],
        Duration::from_secs(30),
    );
    let outputs = outputs();
    assert_eq!(outputs.len(), 2, "the rig's two outputs");
    for output in &outputs {
        assert!(
            wait_for(Duration::from_secs(10), || {
                common::layers().iter().any(|layer| {
                    &layer.output == output
                        && layer.namespace == "hyper-shell:debug"
                        && layer.level == 3
                })
            }),
            "no hyper-shell:debug on {output}: {:?}",
            common::layers()
        );
    }
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn only_the_modules_asked_for_load() {
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", "Lock, Frobnicate"),
        ],
        Duration::from_secs(30),
    );
    let outputs = outputs();
    // The frame is there (ScreenShell), the wallpaper is not (not asked for). Lock is a module since P4; a name that
    // is no module is logged and skipped (shell.rs, as shell.qml's Loader of a missing file). Regression
    // (integration-shell): this test still asked for Lock as a module that did not exist yet.
    for output in &outputs {
        assert!(
            wait_for(Duration::from_secs(10), || namespaces_on(output)
                .iter()
                .any(|namespace| namespace == "hyper-shell:frame")),
            "no frame on {output}"
        );
        assert!(
            !namespaces_on(output)
                .iter()
                .any(|namespace| namespace == "hyper-shell:wallpaper"),
            "a wallpaper on {output}"
        );
    }
    assert!(
        wait_for(Duration::from_secs(5), || shell
            .log_text()
            .contains("no module Frobnicate")),
        "{}",
        shell.log_text()
    );
    assert!(
        !shell.log_text().contains("no module Lock"),
        "{}",
        shell.log_text()
    );
    // Only the asked module's target besides the shell's own (`shell`, `frame`).
    let (code, text) = common::ipc(&["show"]);
    assert_eq!(code, 0, "{text}");
    let targets: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("target "))
        .collect();
    assert_eq!(targets, ["shell", "frame", "lock"], "{text}");
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_value_that_is_not_json_is_logged_as_the_qml_logs_it() {
    let shell = common::start_shell(&[("HYPER_SHELL_INPUT", "{touch")], Duration::from_secs(30));
    // Overrides.qml: console.warn(`${name} is not JSON: ${error}`).
    assert!(
        shell.log_text().contains("HYPER_SHELL_INPUT is not JSON: "),
        "{}",
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_migrated_settings_json_turns_the_frame_light() {
    let dir = common::test_dir("migration");
    let settings = dir.join("config/hyper-shell/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/settings/dark-mode-off.json"),
        &settings,
    )
    .unwrap();
    let shell = common::start_shell_in(
        &dir,
        &[("HYPER_SHELL_INPUT", INPUT)],
        Duration::from_secs(30),
    );
    assert!(
        shell.log_text().contains("settings: migrated 1 keys from "),
        "{}",
        shell.log_text()
    );
    // The marker and the key are in the database.
    let client = common::dconf_client(&dir);
    assert_eq!(
        client
            .read("/org/hyperde/shell/settings-json-migrated")
            .and_then(|value| value.as_bool()),
        Some(true)
    );
    assert_eq!(
        client
            .read("/org/hyperde/shell/dark-mode")
            .and_then(|value| value.as_bool()),
        Some(false)
    );
    // The frame's band in baseline.js's light surfaceContainer, #f2ecf4: the left band's outermost column, half way
    // down (the left band is the frame's own on every output; the dock is on the right of the rig's landscape outputs).
    let light = [0xf2, 0xec, 0xf4];
    for output in outputs() {
        let mut seen = [0; 3];
        let matched = wait_for(Duration::from_secs(10), || {
            let (width, height, rgba) = common::screenshot(&output);
            let _ = width;
            let index = ((height / 2) * width * 4) as usize;
            seen = [rgba[index], rgba[index + 1], rgba[index + 2]];
            seen.iter().zip(light).all(|(a, b)| a.abs_diff(b) <= 2)
        });
        assert!(
            matched,
            "{output}: the left band is {seen:02x?}, not #f2ecf4"
        );
    }
}
