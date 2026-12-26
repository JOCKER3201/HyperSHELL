// hyper-shell, no QML counterpart: hyper-dialog in the rig, started as Hyprland starts `hyprland-dialog`
// (`--title`, `--text`, `--buttons "A;B;C"`, stdout on a pipe, the answer read from it), answered by a click and by
// keys, and closed the way the compositor closes a window.
//
// The program runs in the nested Hyprland of the rig with a private HOME and XDG_CONFIG_HOME under
// `CARGO_TARGET_TMPDIR` (no settings: the shell's defaults), `HYPER_SHELL_DATA_DIR` = the source tree's data
// directory (the font) and `HYPER_DIALOG_REPORT_LAYOUT=1`, whose stderr line names the buttons' rectangles. Input
// goes through `hypertk-pointer` (`$HYPERTK_POINTER`) and `hypertk-keyboard` (`$HYPERTK_KEYBOARD`), which are built
// next to the program when the tests are built with HyperTK's demo binaries (`cargo build -p hypertk-demo --bins` in
// HyperTK with the same target directory), else found in `PATH` or HyperTK's own target directory.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use hypertk::core::EventLoop;
use hypertk_svc_hyprland::{Client, Ipc, Monitor, SocketPaths};
use hypertk_xtask::rig::find_program;

/// The window class Hyprland's rules and tests know the dialog by.
const CLASS: &str = "hyprland-dialog";
/// How long a window may take to show (Vulkan, the compositor's round trips).
const SHOWS: Duration = Duration::from_secs(60);
/// How long a dialog may take to end after the answer.
const ENDS: Duration = Duration::from_secs(20);

/// The source tree's data directory (the shell's font).
fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// A fresh directory of a test under `CARGO_TARGET_TMPDIR`.
fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("rig-dialog-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// The variables of the rig the programs under test need.
fn rig_env() -> Vec<(OsString, OsString)> {
    const NAMES: &[&str] = &[
        "PATH",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_DATA_DIRS",
        "LD_LIBRARY_PATH",
        "RUST_BACKTRACE",
    ];
    std::env::vars_os()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            NAMES.contains(&name.as_ref())
                || name.starts_with("VK_")
                || name.starts_with("MESA_")
                || name.starts_with("__GLX_")
                || name.starts_with("__EGL_")
                || (name.starts_with("HYPERTK_") && !name.starts_with("HYPERTK_RIG_"))
        })
        .collect()
}

/// A tool of the rig: `$<variable>`, else in `PATH`, else beside the program under test (HyperTK's demo binaries
/// built in the same target directory), else in HyperTK's own target directory next to this workspace.
fn tool(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = find_program(name, variable) {
        return path;
    }
    let beside = Path::new(env!("CARGO_BIN_EXE_hyper-dialog")).with_file_name(name);
    let hypertk_target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../hypertk/target");
    [
        beside,
        hypertk_target.join("debug").join(name),
        hypertk_target.join("release").join(name),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file())
    .unwrap_or_else(|| {
        panic!("{name} is missing: build HyperTK's demo binaries (cargo build -p hypertk-demo --bins) or set {variable}")
    })
}

/// Hyprland's IPC from the test (the rig's instance).
struct Compositor {
    event_loop: EventLoop,
    ipc: Ipc,
}

impl Compositor {
    fn new() -> Compositor {
        let paths = SocketPaths::from_env().expect("the rig's Hyprland instance");
        Compositor {
            event_loop: EventLoop::new().expect("an event loop"),
            ipc: Ipc::new(paths),
        }
    }

    fn clients(&self) -> Vec<Client> {
        self.event_loop
            .block_on(self.ipc.clients())
            .expect("the loop runs")
            .expect("j/clients")
    }

    fn monitors(&self) -> Vec<Monitor> {
        self.event_loop
            .block_on(self.ipc.monitors(false))
            .expect("the loop runs")
            .expect("j/monitors")
    }

    fn dispatch(&self, args: &str) {
        self.event_loop
            .block_on(self.ipc.dispatch(args))
            .expect("the loop runs")
            .unwrap_or_else(|error| panic!("dispatch {args}: {error}"));
    }

    fn client_of(&self, pid: u32) -> Option<Client> {
        self.clients()
            .into_iter()
            .find(|client| u32::try_from(client.pid) == Ok(pid))
    }

    fn active_pid(&self) -> Option<u32> {
        self.event_loop
            .block_on(self.ipc.active_window())
            .expect("the loop runs")
            .ok()
            .flatten()
            .and_then(|client| u32::try_from(client.pid).ok())
    }
}

/// A dialog under test: killed (by its PID) and reaped on drop.
struct Dialog {
    child: Child,
    stderr: PathBuf,
}

/// What a dialog ended with.
struct Ended {
    code: Option<i32>,
    stdout: String,
}

impl Dialog {
    /// Starts `program` with `args` as Hyprland starts `hyprland-dialog`: stdout on a pipe, the exec rule's
    /// variable in the environment when `exec_rule` is given.
    fn start(program: &Path, args: &[&str], name: &str, exec_rule: Option<&str>) -> Dialog {
        let dir = test_dir(name);
        let stderr = dir.join("stderr.log");
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(rig_env())
            .env("HOME", dir.join("home"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("QT_QPA_PLATFORM", "wayland")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(
                std::fs::File::create(&stderr).expect("a log file"),
            ));
        if let Some(token) = exec_rule {
            command.env("HL_EXEC_RULE_TOKEN", token);
        }
        if program == Path::new(env!("CARGO_BIN_EXE_hyper-dialog")) {
            command
                .env("HYPER_SHELL_DATA_DIR", data_dir())
                .env("HYPER_DIALOG_REPORT_LAYOUT", "1")
                .env("HYPERTK_LOG", "warn");
        }
        std::fs::create_dir_all(dir.join("home")).expect("a home directory");
        std::fs::create_dir_all(dir.join("config")).expect("a config home");
        let child = command.spawn().expect("the dialog starts");
        Dialog { child, stderr }
    }

    /// `hyper-dialog` as Hyprland runs it: the three buttons of the tests.
    fn hyper(name: &str) -> Dialog {
        Dialog::start(
            Path::new(env!("CARGO_BIN_EXE_hyper-dialog")),
            &[
                "--title",
                "Question",
                "--text",
                "Which one?",
                "--buttons",
                "One;Two;Three",
            ],
            name,
            None,
        )
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.stderr).unwrap_or_default()
    }

    /// The window of the dialog in Hyprland's clients, once it shows.
    fn window(&mut self, compositor: &Compositor) -> Client {
        let deadline = Instant::now() + SHOWS;
        loop {
            if let Some(client) = compositor
                .client_of(self.pid())
                .filter(|client| client.mapped)
            {
                return client;
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                panic!(
                    "the dialog ended ({status}) before it showed:\n{}",
                    self.log()
                );
            }
            assert!(
                Instant::now() < deadline,
                "the dialog did not show:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The layout line the dev hook writes on stderr.
    fn report(&mut self) -> String {
        let deadline = Instant::now() + SHOWS;
        loop {
            if let Some(line) = self
                .log()
                .lines()
                .find(|line| line.starts_with("hyper-dialog layout "))
            {
                return line.to_owned();
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                panic!(
                    "the dialog ended ({status}) before it reported:\n{}",
                    self.log()
                );
            }
            assert!(
                Instant::now() < deadline,
                "no layout report:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits for the end, then reads what was written to stdout.
    fn end(&mut self) -> Ended {
        let deadline = Instant::now() + ENDS;
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!("the dialog did not end:\n{}", self.log());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut stdout = String::new();
        if let Some(mut pipe) = self.child.stdout.take() {
            let _ = pipe.read_to_string(&mut stdout);
        }
        Ended {
            code: status.code(),
            stdout,
        }
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The numbers after `"label":"<label>"` in a layout line: `(x, y, width, height)`.
fn rect_in(line: &str, label: &str) -> (f64, f64, f64, f64) {
    let marker = format!("{{\"label\":\"{label}\",");
    let start = line
        .find(&marker)
        .unwrap_or_else(|| panic!("no {label} in {line}"))
        + marker.len();
    let end = line[start..].find('}').expect("a closing brace") + start;
    let field = |name: &str| -> f64 {
        let text = &line[start..end];
        let at = text
            .find(&format!("\"{name}\":"))
            .unwrap_or_else(|| panic!("no {name} in {text}"))
            + name.len()
            + 3;
        let number: String = text[at..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
            .collect();
        number
            .parse()
            .unwrap_or_else(|_| panic!("{name} of {label} is no number in {text}"))
    };
    (field("x"), field("y"), field("width"), field("height"))
}

/// A top-level number of a layout line (`"width"`, `"height"` before the buttons).
fn size_in(line: &str) -> (f64, f64) {
    let head = &line[..line.find("\"buttons\"").expect("buttons")];
    let field = |name: &str| -> f64 {
        let at = head.find(&format!("\"{name}\":")).expect("a field") + name.len() + 3;
        let number: String = head[at..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
            .collect();
        number.parse().expect("a number")
    };
    (field("width"), field("height"))
}

/// Clicks at a point of the dialog's window (window-local logical px), through the rig's virtual pointer.
fn click_in_window(compositor: &Compositor, client: &Client, point: (f64, f64)) {
    let monitor = compositor
        .monitors()
        .into_iter()
        .find(|monitor| monitor.id == client.monitor)
        .expect("the window's monitor");
    let (width, height) = (
        f64::from(monitor.width) / monitor.scale,
        f64::from(monitor.height) / monitor.scale,
    );
    // The pointer is created on the output: positions are relative to it.
    let x = f64::from(client.at[0] - monitor.x) + point.0;
    let y = f64::from(client.at[1] - monitor.y) + point.1;
    let status = Command::new(tool("hypertk-pointer", "HYPERTK_POINTER"))
        .args(["--output", &monitor.name, "--extent"])
        .args([width.round().to_string(), height.round().to_string()])
        // The virtual pointer needs a moment to join the seat, and stays a while after the click.
        .args([
            "wait",
            "300",
            "move",
            &x.round().to_string(),
            &y.round().to_string(),
        ])
        .args(["wait", "300", "click", "wait", "500"])
        .env_clear()
        .envs(rig_env())
        .stdin(Stdio::null())
        .status()
        .expect("hypertk-pointer runs");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// Types keys into the focused window through the rig's virtual keyboard (`hypertk-keyboard` steps).
fn keys(steps: &[&str]) {
    let status = Command::new(tool("hypertk-keyboard", "HYPERTK_KEYBOARD"))
        .args(["wait", "400"])
        .args(steps)
        .args(["wait", "300"])
        .env_clear()
        .envs(rig_env())
        .stdin(Stdio::null())
        .status()
        .expect("hypertk-keyboard runs");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// Waits until the dialog's window has the keyboard focus (the active window).
fn wait_for_focus(compositor: &Compositor, dialog: &Dialog) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while compositor.active_pid() != Some(dialog.pid()) {
        assert!(
            Instant::now() < deadline,
            "the dialog did not get the focus:\n{}",
            dialog.log()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-dialog -- --ignored --test-threads=1"]
fn a_click_on_the_second_button_prints_two() {
    let compositor = Compositor::new();
    let mut dialog = Dialog::hyper("click");
    let client = dialog.window(&compositor);
    assert_eq!(client.class, CLASS);
    assert_eq!(client.title, "Question");
    assert!(client.floating, "a window of a fixed size is floating");
    let report = dialog.report();
    // The window is as large as the card.
    let (width, height) = size_in(&report);
    assert_eq!(f64::from(client.size[0]), width, "{report}");
    assert_eq!(f64::from(client.size[1]), height, "{report}");
    let (x, y, w, h) = rect_in(&report, "Two");
    click_in_window(&compositor, &client, (x + w / 2.0, y + h / 2.0));
    let ended = dialog.end();
    assert_eq!(ended.stdout, "Two\n");
    assert_eq!(ended.code, Some(0));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-dialog -- --ignored --test-threads=1"]
fn tab_tab_return_prints_two() {
    let compositor = Compositor::new();
    let mut dialog = Dialog::hyper("keys");
    dialog.window(&compositor);
    wait_for_focus(&compositor, &dialog);
    keys(&[
        "key", "Tab", "wait", "100", "key", "Tab", "wait", "100", "key", "Return",
    ]);
    let ended = dialog.end();
    assert_eq!(ended.stdout, "Two\n");
    assert_eq!(ended.code, Some(0));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-dialog -- --ignored --test-threads=1"]
fn return_without_focus_answers_nothing_and_escape_closes() {
    let compositor = Compositor::new();
    let mut dialog = Dialog::hyper("escape");
    dialog.window(&compositor);
    wait_for_focus(&compositor, &dialog);
    // A stray Return answers nothing: the dialog is still there afterwards.
    keys(&["key", "Return"]);
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        matches!(dialog.child.try_wait(), Ok(None)),
        "Return without a focused button ended the dialog:\n{}",
        dialog.log()
    );
    keys(&["key", "Escape"]);
    let ended = dialog.end();
    assert_eq!(ended.stdout, "");
    assert_eq!(ended.code, Some(0));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-dialog -- --ignored --test-threads=1"]
fn the_compositors_close_ends_without_an_answer() {
    let compositor = Compositor::new();
    let mut dialog = Dialog::hyper("close");
    dialog.window(&compositor);
    // Hyprland's kill-active binding sends xdg_toplevel.close to the window.
    compositor.dispatch(&format!(
        "hl.dsp.window.close({{ window = \"pid:{}\" }})",
        dialog.pid()
    ));
    let ended = dialog.end();
    assert_eq!(ended.stdout, "");
    assert_eq!(ended.code, Some(0));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-dialog -- --ignored --test-threads=1"]
fn the_environment_of_the_exec_rule_stays_in_the_process() {
    // Hyprland places the dialog by a window rule whose token it puts in the process's environment and reads from
    // there (`HL_EXEC_RULE_TOKEN`): the program must neither clear nor change its environment.
    let compositor = Compositor::new();
    let mut dialog = Dialog::start(
        Path::new(env!("CARGO_BIN_EXE_hyper-dialog")),
        &["--title", "Rule", "--buttons", "Ok"],
        "rule",
        Some("rig-token-1"),
    );
    dialog.window(&compositor);
    let environ = std::fs::read(format!("/proc/{}/environ", dialog.pid()))
        .expect("the process's environment");
    let environ = String::from_utf8_lossy(&environ).into_owned();
    assert!(
        environ
            .split('\0')
            .any(|entry| entry == "HL_EXEC_RULE_TOKEN=rig-token-1"),
        "the token is gone from the environment"
    );
    compositor.dispatch(&format!(
        "hl.dsp.window.close({{ window = \"pid:{}\" }})",
        dialog.pid()
    ));
    let ended = dialog.end();
    assert_eq!((ended.stdout.as_str(), ended.code), ("", Some(0)));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-dialog -- --ignored --test-threads=1"]
fn the_installed_hyprland_dialog_ends_the_same_way_on_close() {
    // docs/DIALOG.md section 6: hyprland-qtutils' program leaves its loop with status 0 when its window closes; the
    // same close on hyper-dialog gives the same stdout and status. Skipped when no `hyprland-dialog` is installed
    // (the test then prints why).
    let Some(installed) = find_program("hyprland-dialog", "HYPERTK_RIG_HYPRLAND_DIALOG") else {
        eprintln!("skipped: no hyprland-dialog in PATH");
        return;
    };
    let compositor = Compositor::new();
    let mut theirs = Dialog::start(
        &installed,
        &[
            "--title",
            "Question",
            "--text",
            "Which one?",
            "--buttons",
            "One;Two;Three",
        ],
        "installed",
        None,
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let shown = loop {
        if let Some(client) = compositor
            .client_of(theirs.pid())
            .filter(|client| client.mapped)
        {
            break Some(client);
        }
        if matches!(theirs.child.try_wait(), Ok(Some(_))) || Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let Some(client) = shown else {
        eprintln!(
            "skipped: the installed hyprland-dialog showed no window in the rig:\n{}",
            theirs.log()
        );
        return;
    };
    eprintln!(
        "the installed hyprland-dialog's window: class {:?}, floating {}",
        client.class, client.floating
    );
    compositor.dispatch(&format!(
        "hl.dsp.window.close({{ window = \"pid:{}\" }})",
        theirs.pid()
    ));
    let them = theirs.end();

    let mut ours = Dialog::hyper("installed-ours");
    ours.window(&compositor);
    compositor.dispatch(&format!(
        "hl.dsp.window.close({{ window = \"pid:{}\" }})",
        ours.pid()
    ));
    let us = ours.end();
    assert_eq!(
        (us.stdout.as_str(), us.code),
        (them.stdout.as_str(), them.code),
        "hyper-dialog and the installed hyprland-dialog end differently on the compositor's close"
    );
}
