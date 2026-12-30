// hyper-shell, no QML counterpart: rig tests of the shell's startup, IPC, screens and windows (docs/SHELL.md, "Tests").
// The shell is HyperWM with the shell inside, nested in a rig of its own: SIGTERM ends the compositor with exit code 0
// and removes the shell's IPC socket; a second instance runs the compositor without the shell (it never stops a session
// started by mistake) and says so; a setting written to hyper-shell.lua before the start reaches the frame.
//
// Owner: shell-core.

mod common;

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

/// The rig's outputs (`hyperctl monitors -j`).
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
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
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
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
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
    // section 9), then the embedded shell's `debug` target, registered after the modules on every start (its `panic`
    // only with HYPER_SHELL_TEST_PANIC=1); `ipc show` prints `target T` and `  function f(p: type): type` lines.
    let expected = "\
target shell
  function drawer(): void
  function home(action: string): string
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
target debug
  function layers(): string
  function decoration(): string
  function workspaceRules(): string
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

// A second hyper-shell nested in the same labwc (the rig's parent environment) while the first runs: it finds the
// first shell's IPC socket, says so on stderr and runs the compositor without the shell; the first shell still
// answers. The second one is stopped by its process id.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_second_instance_runs_the_compositor_without_the_shell() {
    let shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let dir = common::test_dir("second");
    std::fs::create_dir_all(dir.join("home")).unwrap();
    let log = dir.join("second.log");
    let mut second = common::spawn_command(&dir, &[("HYPER_SHELL_INPUT", INPUT)]);
    second.stderr(std::fs::File::create(&log).unwrap());
    let mut child = second.spawn().expect("the second instance starts");
    let said = wait_for(Duration::from_secs(30), || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("another hyper-shell is running; the compositor runs without the shell")
    });
    let early_exit = child.try_wait().ok().flatten();
    // The first one still answers.
    let first = common::ipc(&["shell", "version"]);
    let _ = child.kill();
    let _ = child.wait();
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(said, "the second instance's log: {text}");
    assert_eq!(
        early_exit, None,
        "the second instance keeps running its compositor: {text}"
    );
    assert_eq!(first, (0, "0.0.1\n".to_owned()), "{}", shell.log_text());
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// SIGTERM to the compositor (the shell's process): it ends with exit code 0 and the shell's IPC socket is gone.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn sigterm_exits_0_and_removes_the_socket() {
    let mut shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let socket = common::rig_runtime_dir().join("hypertk-ipc/hyper-shell.sock");
    assert!(socket.exists(), "{} exists", socket.display());
    shell
        .rig
        .signal_compositor("TERM")
        .expect("SIGTERM to the compositor");
    let status = shell
        .rig
        .wait_compositor(Duration::from_secs(20))
        .expect("the compositor is the rig's child");
    let log = shell.log_text();
    let status = status.unwrap_or_else(|| panic!("the shell did not end on SIGTERM:\n{log}"));
    assert_eq!(status.code(), Some(0), "{log}");
    assert!(!socket.exists(), "the IPC socket is gone");
}

// The dark mode off in hyper-shell.lua before the shell starts (the settings' key `dark_mode`): the frame's
// band is baseline.js's light surfaceContainer, #f2ecf4 (the left band's outermost column, half way down; the left
// band is the frame's own on every output, the dock is on the right of the rig's landscape outputs). Replaces the test
// of the removed settings.json migration, which reached the same key through that file.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_dark_mode_off_in_the_settings_file_turns_the_frame_light() {
    let _shell = common::start_shell_with(common::ShellStart {
        env: vec![("HYPER_SHELL_INPUT".to_owned(), INPUT.to_owned())],
        files: vec![(
            "hyper-shell.lua".to_owned(),
            "hypershell.config{ dark_mode = false }\n".to_owned(),
        )],
        ..common::ShellStart::default()
    });
    let light = [0xf2, 0xec, 0xf4];
    for output in outputs() {
        let mut seen = [0; 3];
        let matched = wait_for(Duration::from_secs(10), || {
            let (width, height, rgba) = common::screenshot(&output);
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

// With every module, the shell's targets are the embedded shell's: no gesture navigation and no overview of its own
// (HyperWM has them), and the settings target only opens, toggles and closes the settings application.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn ipc_show_lists_the_embedded_shells_targets() {
    let _shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let (code, text) = common::ipc(&["show"]);
    assert_eq!(code, 0, "{text}");
    let targets: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("target "))
        .collect();
    assert_eq!(targets.first(), Some(&"shell"), "{text}");
    for gone in ["navigation", "recents"] {
        assert!(!targets.contains(&gone), "a {gone} target: {text}");
    }
    // The debug target is always there (the harness reads `debug layers`; `decoration` and `workspaceRules` report
    // what the shell read through Host::option and Host::workspace_rules); its test-only `panic` only with
    // HYPER_SHELL_TEST_PANIC=1, which this start does not set.
    assert!(targets.contains(&"debug"), "no debug target: {text}");
    assert_eq!(
        functions_of(&text, "debug"),
        ["layers", "decoration", "workspaceRules"],
        "{text}"
    );
    assert_eq!(
        functions_of(&text, "settings"),
        ["open", "openWithToken", "toggle", "close"],
        "{text}"
    );
}

/// The function names of `target` in an `ipc show` listing, in their order.
fn functions_of<'a>(text: &'a str, target: &str) -> Vec<&'a str> {
    let header = format!("target {target}");
    text.lines()
        .skip_while(|line| *line != header)
        .skip(1)
        .take_while(|line| !line.starts_with("target "))
        .filter_map(|line| line.trim().strip_prefix("function "))
        .filter_map(|function| function.split('(').next())
        .collect()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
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
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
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
    // The debug target is registered after the modules, on every start.
    assert_eq!(targets, ["shell", "frame", "lock", "debug"], "{text}");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_value_that_is_not_json_is_logged_as_the_qml_logs_it() {
    let shell = common::start_shell(&[("HYPER_SHELL_INPUT", "{touch")], Duration::from_secs(30));
    // Overrides.qml: console.warn(`${name} is not JSON: ${error}`).
    assert!(
        shell.log_text().contains("HYPER_SHELL_INPUT is not JSON: "),
        "{}",
        shell.log_text()
    );
}
