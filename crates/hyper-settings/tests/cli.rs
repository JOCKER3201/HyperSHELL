// hyper-shell, no QML counterpart: the command line of the binary (docs/SETTINGS.md sections 3 and 12.1): help,
// version, usage errors and `--pages` with the schemas compiled into a test directory, without Wayland.
//
// Owner: settings-core.

mod common;

use std::process::{Command, Output, Stdio};

/// The binary with an empty environment (no Wayland, no session) plus `env`.
fn run(args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hyper-settings"))
        .args(args)
        .env_clear()
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .output()
        .expect("hyper-settings runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The usage text as `cli::USAGE` writes it (its first line).
const USAGE_FIRST_LINE: &str = "Usage: hyper-settings [PAGE | KEY] [--search TEXT]";

#[test]
fn help_prints_the_usage() {
    for flag in ["--help", "-h"] {
        let output = run(&[flag], &[]);
        assert_eq!(output.status.code(), Some(0), "{flag}");
        assert!(stdout(&output).starts_with(USAGE_FIRST_LINE), "{flag}");
        assert!(stdout(&output).contains("--pages"));
    }
}

#[test]
fn version_prints_its_line() {
    let output = run(&["--version"], &[]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "hyper-settings 0.0.1\n");
}

#[test]
fn usage_errors_exit_2_with_the_message() {
    for (args, message) in [
        (&["--bogus"][..], "hyper-settings: unknown option --bogus"),
        (
            &["--search"][..],
            "hyper-settings: --search requires a value",
        ),
        (&["a", "b"][..], "hyper-settings: too many arguments"),
    ] {
        let output = run(args, &[]);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let text = stderr(&output);
        assert!(text.starts_with(message), "{args:?}: {text}");
        assert!(text.contains(USAGE_FIRST_LINE));
        assert!(stdout(&output).is_empty());
    }
}

#[test]
fn pages_lists_both_sets_and_advanced_without_wayland() {
    let dir = common::test_dir("cli-pages");
    let schemas = common::schema_dir(&dir);
    let schemas = schemas.to_string_lossy().into_owned();
    let output = run(&["--pages"], &[("GSETTINGS_SCHEMA_DIR", &schemas)]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    let lines: Vec<(&str, &str)> = text
        .lines()
        .map(|line| line.split_once('\t').expect("id<TAB>title"))
        .collect();
    assert_eq!(lines.last(), Some(&("advanced", "Advanced")));
    assert!(
        lines.iter().any(|(id, _)| id.starts_with("shell/")),
        "{text}"
    );
    assert!(
        lines.iter().any(|(id, _)| id.starts_with("compositor/")),
        "{text}"
    );
    // The shell's pages come first.
    let first_compositor = lines
        .iter()
        .position(|(id, _)| id.starts_with("compositor/"))
        .unwrap();
    assert!(
        lines[..first_compositor]
            .iter()
            .all(|(id, _)| id.starts_with("shell/"))
    );
    // Without schemas: Advanced alone.
    let output = run(
        &["--pages"],
        &[
            ("GSETTINGS_SCHEMA_DIR", "/nonexistent-schemas"),
            ("XDG_DATA_DIRS", "/nonexistent"),
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "advanced\tAdvanced\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_wayland_the_start_fails_with_exit_1() {
    let dir = common::test_dir("cli-nowayland");
    let runtime = dir.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let runtime = runtime.to_string_lossy().into_owned();
    // A private runtime directory without a compositor socket: no instance answers and no Wayland connects.
    let output = run(
        &[],
        &[
            ("XDG_RUNTIME_DIR", &runtime),
            ("WAYLAND_DISPLAY", "wayland-none"),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let last = stderr(&output)
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned();
    assert!(last.starts_with("hyper-settings: "), "{last}");
    let _ = std::fs::remove_dir_all(&dir);
}
