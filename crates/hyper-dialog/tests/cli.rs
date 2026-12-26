// hyper-shell, no QML counterpart: the program's command line as Hyprland and the shell's users meet it, run as a
// process (no window opens in any of these: the arguments are refused or answered before a connection is made).
//
// Expected values come from docs/DIALOG.md section 4 and the installed hyprland-qtutils' observed messages
// (`invalid arg ARG`, `--X requires a parameter`, exit status 1, nothing on stdout).

use std::process::{Command, Output, Stdio};

/// Runs the program with an empty environment (no display: a dialog could not open anyway).
fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hyper-dialog"))
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("hyper-dialog runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn an_unknown_option_is_refused_on_stderr_with_status_1() {
    let output = run(&["--title", "T", "--bogus", "x"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(text(&output.stderr), "invalid arg --bogus\n");
}

#[test]
fn an_option_at_the_end_without_its_value_is_refused() {
    for option in ["--title", "--text", "--buttons", "--apptitle"] {
        let output = run(&["--title", "T", option]);
        let expected = if option == "--title" {
            // The earlier `--title T` took its value; the last `--title` has none.
            "--title requires a parameter\n".to_owned()
        } else {
            format!("{option} requires a parameter\n")
        };
        assert_eq!(output.status.code(), Some(1), "{option}");
        assert_eq!(text(&output.stdout), "", "{option}");
        assert_eq!(text(&output.stderr), expected, "{option}");
    }
}

#[test]
fn a_stray_word_is_refused() {
    let output = run(&["stray"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stderr), "invalid arg stray\n");
}

#[test]
fn help_prints_the_usage_on_stdout_and_succeeds() {
    for flag in ["--help", "-h"] {
        let output = run(&[flag]);
        assert_eq!(output.status.code(), Some(0), "{flag}");
        assert_eq!(text(&output.stderr), "", "{flag}");
        let usage = text(&output.stdout);
        assert!(
            usage.starts_with(
                "Usage: hyper-dialog [--title TITLE] [--text TEXT] [--buttons \"A;B;C\"] [--apptitle NAME]\n"
            ),
            "{flag}: {usage}"
        );
        assert!(usage.contains("  --apptitle NAME    the window title (default: the heading)\n"));
        assert!(usage.ends_with(
            "Closing the window or pressing Escape answers nothing: no output, exit status 0.\n"
        ));
    }
}

#[test]
fn the_version_is_printed_on_stdout() {
    let output = run(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), "hyper-dialog 0.0.1\n");
    assert_eq!(text(&output.stderr), "");
}

#[test]
fn without_a_display_a_dialog_fails_on_stderr_alone() {
    // Docs/DIALOG.md section 6: no Wayland (or no Vulkan) is `hyper-dialog: <error>` on stderr, status 1, and nothing
    // on stdout.
    let output = run(&["--title", "T", "--buttons", "A;B"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), "");
    // Logging shares stderr (a warning may come first): the error is the last line.
    let stderr = text(&output.stderr);
    let last = stderr.lines().last().unwrap_or_default();
    assert!(last.starts_with("hyper-dialog: "), "{stderr}");
}

#[test]
fn the_program_name_does_not_matter() {
    // Installed as `hyprland-dialog` (a link to this program) it behaves the same.
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cli-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a test directory");
    let link = dir.join("hyprland-dialog");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_hyper-dialog"), &link).expect("a link");
    let output = Command::new(&link)
        .args(["--bogus"])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("the link runs");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stderr), "invalid arg --bogus\n");
}
