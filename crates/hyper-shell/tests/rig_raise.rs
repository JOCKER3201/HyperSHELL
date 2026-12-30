// hyper-shell, no QML counterpart: rig tests of the shell over the windows (Core/ShellState.qml, Core/js/raise.js):
// `shell toggleHome` asks HyperWM's home, which hides the windows of the focused output's workspace in place (docs/SHELL.md
// section 36, HyperWM's docs/HOME.md: visible and acceptsInput false, the desktop and the frame never leaving their
// scene layers for three times the raise animation) and brings them back with the focus where it was; a window that
// opens ends home. Over a window in HyperWM's fullscreen mode (internal mode 2) the frame waits on the Desktop layer,
// under the window (raise.js's "bottom" while covered, `raise::frame_layer`), until the shell needs it: `shell drawer`
// over it brings the shell up first, the frame on the Raised layer (over fullscreen windows), and all apps once it is
// up; closing all apps takes the frame back to the Desktop layer; the shade over it keeps the shell up while it is open. A maximized window (mode 1) covers nothing, so the frame stays
// on the Panel layer, all apps included (docs/NEXT-PORT.md section 6).
//
// Expected values from ShellState.qml, raise.js and the owner's notes on the change, with the scene layers as the
// shell's `debug layers` numbers them (Desktop 0, Panel 2, Raised and Overlay 3), and from HyperWM's own answers
// (`hyperctl clients -j`). The windows are `hypertk-toplevel` (`$HYPERTK_TOPLEVEL`, else HyperTK's target directory)
// in the rig's environment of the shell under test; the fullscreen and maximized states come from HyperWM's classic
// dispatcher `fullscreen` (crates/config/src/dispatchers/parse.rs: mode "fullscreen" or "maximized", action "set").
//
// Owner: next-core (docs/NEXT-PORT.md).

mod common;

use std::process::{Child, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
const WALLPAPER: &str = "hyper-shell:wallpaper";
const FRAME: &str = "hyper-shell:frame";
const SHADE: &str = "hyper-shell:shade";
/// The scene layers as the shell's `debug layers` numbers them: Desktop 0, Panel 2, Raised and Overlay 3.
const DESKTOP: u32 = 0;
const PANEL: u32 = 2;
const RAISED: u32 = 3;
/// raise.js `DURATION_MS`.
const DURATION: Duration = Duration::from_millis(300);

/// `hyperctl ARGS` in the shell's rig: its stdout.
fn hyperctl(shell: &common::RunningShell, args: &[&str]) -> String {
    let output = shell.rig.hyperctl(args).expect("hyperctl in the rig");
    assert!(output.status.success(), "hyperctl {args:?} failed");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `hyperctl -j ARGS` as JSON.
fn hyperctl_json(shell: &common::RunningShell, args: &[&str]) -> Value {
    let mut all = vec!["-j"];
    all.extend_from_slice(args);
    let text = hyperctl(shell, &all);
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("hyperctl {args:?}: {error}: {text}"))
}

/// `hyperctl dispatch NAME ARGUMENT`, which must answer "ok".
fn dispatch(shell: &common::RunningShell, name: &str, argument: &str) {
    let answer = hyperctl(shell, &["dispatch", name, argument]);
    assert_eq!(answer.trim(), "ok", "dispatch {name} {argument}: {answer}");
}

/// HyperWM's monitors.
fn monitors(shell: &common::RunningShell) -> Vec<Value> {
    hyperctl_json(shell, &["monitors"])
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The focused monitor's name.
fn focused_output(shell: &common::RunningShell) -> String {
    monitors(shell)
        .into_iter()
        .find(|monitor| monitor["focused"].as_bool() == Some(true))
        .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
        .expect("a focused monitor")
}

/// The address of HyperWM's active window ("" for none).
fn active_address(shell: &common::RunningShell) -> String {
    hyperctl_json(shell, &["activewindow"])["address"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The scene layer of the shell's window `namespace` on `output`, if it is there.
fn level(output: &str, namespace: &str) -> Option<u32> {
    common::layers()
        .into_iter()
        .find(|layer| layer.output == output && layer.namespace == namespace)
        .map(|layer| layer.level)
}

/// Whether the desktop and the frame are in their scene layers on `output`.
fn desktop_and_frame_in_place(output: &str) -> bool {
    level(output, WALLPAPER) == Some(DESKTOP) && level(output, FRAME) == Some(PANEL)
}

/// What HyperWM says of the windows and the focus, and the shell's layers (for messages).
fn hyperwm_state(shell: &common::RunningShell) -> String {
    let clients: Vec<String> = hyperctl_json(shell, &["clients"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|client| {
            format!(
                "{} {} on {} (visible {}, acceptsInput {}, hidden {}, focus {})",
                client["class"].as_str().unwrap_or_default(),
                client["address"].as_str().unwrap_or_default(),
                client["workspace"]["name"].as_str().unwrap_or_default(),
                client["visible"],
                client["acceptsInput"],
                client["hidden"],
                client["focusHistoryID"]
            )
        })
        .collect();
    format!(
        "active {:?}; clients {clients:?}; layers {:?}",
        active_address(shell),
        common::layers()
            .iter()
            .map(|layer| format!("{} {} {}", layer.output, layer.namespace, layer.level))
            .collect::<Vec<_>>()
    )
}

/// Waits (bounded) until `done`.
fn wait_for(shell: &common::RunningShell, what: &str, timeout: Duration, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < timeout,
            "timed out waiting for {what}: {}\n{}",
            hyperwm_state(shell),
            shell.log_text()
        );
        sleep(Duration::from_millis(20));
    }
}

/// The shell (a fresh rig with the shell as its compositor), its desktop and frame in their layers.
fn start_shell(extra_env: &[(&str, &str)]) -> common::RunningShell {
    let mut env = vec![("HYPER_SHELL_INPUT", INPUT), ("HYPER_SHELL_DEV", "1")];
    env.extend_from_slice(extra_env);
    let shell = common::start_shell(&env, Duration::from_secs(60));
    let output = focused_output(&shell);
    wait_for(
        &shell,
        "the desktop and the frame in their layers",
        Duration::from_secs(20),
        || desktop_and_frame_in_place(&output),
    );
    shell
}

fn ipc_ok(args: &[&str]) {
    let (code, text) = common::ipc(args);
    assert_eq!(code, 0, "{args:?}: {text}");
}

/// A fixture window, killed by its PID on drop.
struct Window<'a> {
    shell: &'a common::RunningShell,
    child: Child,
    class: String,
}

impl Drop for Window<'_> {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl<'a> Window<'a> {
    /// A `hypertk-toplevel` of app id `class` in `color` in the shell's rig, waited for until HyperWM lists it.
    fn open(shell: &'a common::RunningShell, class: &str, color: &str) -> Window<'a> {
        let child = shell
            .rig
            .command(common::hypertk_program(
                "hypertk-toplevel",
                "HYPERTK_TOPLEVEL",
            ))
            .args(["--app-id", class, "--title", class, "--color", color])
            .args(["--size", "640x400", "--seconds", "120", "--shm"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("hypertk-toplevel starts");
        let window = Window {
            shell,
            child,
            class: class.to_owned(),
        };
        wait_for(
            shell,
            &format!("{class} mapped"),
            Duration::from_secs(20),
            || window.client().is_some(),
        );
        window
    }

    /// The window as `hyperctl clients -j` lists it.
    fn client(&self) -> Option<Value> {
        hyperctl_json(self.shell, &["clients"])
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|client| client["class"].as_str() == Some(self.class.as_str()))
    }

    /// The name of its workspace.
    fn workspace(&self) -> String {
        self.client()
            .and_then(|client| client["workspace"]["name"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    /// Its address as `hyperctl clients -j` gives it (`0x...`).
    fn address(&self) -> String {
        self.client()
            .and_then(|client| client["address"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    /// HyperWM's internal fullscreen mode of the window.
    fn fullscreen_mode(&self) -> i64 {
        self.client()
            .and_then(|client| client["fullscreen"].as_i64())
            .unwrap_or(-1)
    }

    /// Hidden by home on `workspace`: still there, mapped and not hidden in HyperWM's sense, but neither visible nor
    /// taking input.
    fn is_home_on(&self, workspace: &str) -> bool {
        self.client().is_some_and(|client| {
            client["workspace"]["name"].as_str() == Some(workspace)
                && client["visible"].as_bool() == Some(false)
                && client["acceptsInput"].as_bool() == Some(false)
                && client["hidden"].as_bool() == Some(false)
        })
    }

    /// Shown on `workspace`: visible and taking input.
    fn is_shown_on(&self, workspace: &str) -> bool {
        self.client().is_some_and(|client| {
            client["workspace"]["name"].as_str() == Some(workspace)
                && client["visible"].as_bool() == Some(true)
                && client["acceptsInput"].as_bool() == Some(true)
        })
    }

    /// `fullscreen MODE set` on this window, waited for until HyperWM reports `expected`.
    fn set_fullscreen(&self, mode: &str, expected: i64) {
        dispatch(
            self.shell,
            "fullscreen",
            &format!("{mode} set,address:{}", self.address()),
        );
        wait_for(
            self.shell,
            &format!("{} in fullscreen mode {expected}", self.class),
            Duration::from_secs(10),
            || self.fullscreen_mode() == expected,
        );
    }
}

/// Waits until every window is hidden by home in place, on `workspace`, and checks that none of them is HyperWM's
/// active window.
fn wait_home(shell: &common::RunningShell, windows: &[&Window], workspace: &str) {
    wait_for(
        shell,
        &format!("the windows hidden in place on {workspace}"),
        Duration::from_secs(10),
        || windows.iter().all(|window| window.is_home_on(workspace)),
    );
    for window in windows {
        assert!(
            !window.workspace().is_empty() && !window.workspace().starts_with("special:"),
            "{} keeps its workspace: {}",
            window.class,
            hyperwm_state(shell)
        );
    }
    let active = active_address(shell);
    assert!(
        windows.iter().all(|window| window.address() != active),
        "no hidden window is the active window: {}",
        hyperwm_state(shell)
    );
}

/// Waits until every window is shown again on `workspace`.
fn wait_shown(shell: &common::RunningShell, windows: &[&Window], workspace: &str) {
    wait_for(
        shell,
        &format!("the windows shown on {workspace}"),
        Duration::from_secs(10),
        || windows.iter().all(|window| window.is_shown_on(workspace)),
    );
}

/// The mean absolute difference of two screenshots' RGB channels (same size), 0 to 255.
fn difference(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>)) -> f64 {
    assert_eq!((a.0, a.1), (b.0, b.1), "screenshots of one output");
    let mut sum = 0u64;
    let mut count = 0u64;
    for (pa, pb) in a.2.as_chunks::<4>().0.iter().zip(b.2.as_chunks::<4>().0) {
        for (ca, cb) in pa.iter().zip(pb).take(3) {
            sum += u64::from(ca.abs_diff(*cb));
            count += 1;
        }
    }
    sum as f64 / count.max(1) as f64
}

/// The state of all apps on `output` (`appdrawer state`: "closed", "opening", "open", "closing", "dragging").
fn drawer_state(output: &str) -> String {
    let (code, text) = common::ipc(&["appdrawer", "state"]);
    assert_eq!(code, 0, "appdrawer state: {text}");
    let state: Value = serde_json::from_str(text.trim()).expect("appdrawer state's JSON");
    state["screens"][output]["state"]
        .as_str()
        .unwrap_or("closed")
        .to_owned()
}

/// Waits until the desktop is on the Desktop layer and the frame on `frame` on `output`.
fn wait_for_frame(shell: &common::RunningShell, output: &str, frame: u32) {
    wait_for(
        shell,
        &format!("the desktop on the Desktop layer and the frame on layer {frame} on {output}"),
        Duration::from_secs(5),
        || level(output, WALLPAPER) == Some(DESKTOP) && level(output, FRAME) == Some(frame),
    );
}

/// Samples the desktop's and the frame's layers on `output` for `duration`: whether they stayed in place all along.
fn layers_kept_for(output: &str, duration: Duration) -> bool {
    let start = Instant::now();
    let mut kept = true;
    while start.elapsed() < duration {
        kept &= desktop_and_frame_in_place(output);
        sleep(Duration::from_millis(20));
    }
    kept
}

// `shell toggleHome` hides the windows of the focused output's workspace in place while the desktop and the frame stay
// in their layers for three times the raise animation, and a second one brings them back with the focus where it was.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn toggle_home_sends_the_windows_under_the_desktop_and_brings_them_back() {
    let shell = start_shell(&[]);
    let output = focused_output(&shell);
    let first = Window::open(&shell, "org.example.RigRaiseHomeA", "c03040");
    let second = Window::open(&shell, "org.example.RigRaiseHomeB", "40c030");
    let workspace = second.workspace();
    assert_eq!(
        first.workspace(),
        workspace,
        "both on the focused workspace"
    );
    wait_shown(&shell, &[&first, &second], &workspace);
    wait_for(
        &shell,
        "the second window focused",
        Duration::from_secs(5),
        || active_address(&shell) == second.address(),
    );
    sleep(DURATION * 2);
    let before = common::screenshot(&output);
    ipc_ok(&["shell", "toggleHome"]);
    // Both go; the desktop and the frame stay where they are all along (sampled through the change).
    let kept = layers_kept_for(&output, DURATION * 3);
    wait_home(&shell, &[&first, &second], &workspace);
    assert!(
        kept,
        "the desktop and the frame left their layers: {:?}",
        common::layers()
    );
    // The desktop shows where the windows were.
    sleep(DURATION * 2);
    let home = common::screenshot(&output);
    let changed = difference(&before, &home);
    assert!(
        changed > 255.0 * 0.05,
        "the picture at home differs from the windows' ({changed:.2} of 255)"
    );
    // Back: shown on their workspace, the second window focused again, the layers unchanged.
    ipc_ok(&["shell", "toggleHome"]);
    let kept = layers_kept_for(&output, DURATION * 3);
    wait_shown(&shell, &[&first, &second], &workspace);
    wait_for(
        &shell,
        "the focus back on the second window",
        Duration::from_secs(5),
        || active_address(&shell) == second.address(),
    );
    assert!(
        kept,
        "the desktop and the frame left their layers: {:?}",
        common::layers()
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// Home ends when a window opens on the screen's workspace: the hidden window comes back and the new one is in front;
// the desktop and the frame never leave their layers.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_window_that_opens_ends_home() {
    let shell = start_shell(&[]);
    let output = focused_output(&shell);
    let hidden = Window::open(&shell, "org.example.RigRaiseHidden", "c03040");
    let workspace = hidden.workspace();
    wait_shown(&shell, &[&hidden], &workspace);
    ipc_ok(&["shell", "home", "show"]);
    let kept = layers_kept_for(&output, DURATION * 3);
    wait_home(&shell, &[&hidden], &workspace);
    let opened = Window::open(&shell, "org.example.RigRaiseOpened", "40c030");
    let kept_after = layers_kept_for(&output, DURATION * 3);
    wait_shown(&shell, &[&hidden, &opened], &workspace);
    wait_for(
        &shell,
        "the new window in front",
        Duration::from_secs(5),
        || active_address(&shell) == opened.address(),
    );
    assert!(
        kept && kept_after,
        "the desktop and the frame left their layers: {:?}",
        common::layers()
    );
}

// Over a window in HyperWM's fullscreen mode the frame waits on the Desktop layer, under it; all apps over it raises
// the shell first (the frame on the Raised layer, over the fullscreen window) and comes in only once the shell is up,
// and the shell goes back after it, the frame to the Desktop layer. The desktop stays on the Desktop layer all along.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn all_apps_over_a_fullscreen_window_raises_the_shell_first() {
    let shell = start_shell(&[]);
    let output = focused_output(&shell);
    let window = Window::open(&shell, "org.example.RigRaiseFullscreen", "c03040");
    window.set_fullscreen("fullscreen", 2);
    wait_for_frame(&shell, &output, DESKTOP);
    let start = Instant::now();
    ipc_ok(&["shell", "drawer"]);
    // The shell first: the frame raised, all apps still closed.
    assert_eq!(
        drawer_state(&output),
        "closed",
        "all apps waits for the shell"
    );
    wait_for_frame(&shell, &output, RAISED);
    wait_for(&shell, "all apps coming in", Duration::from_secs(5), || {
        drawer_state(&output) != "closed"
    });
    let opened = start.elapsed();
    assert!(
        opened >= DURATION - Duration::from_millis(50),
        "all apps comes in once the shell is up ({opened:?})"
    );
    wait_for(&shell, "all apps open", Duration::from_secs(5), || {
        drawer_state(&output) == "open"
    });
    assert_eq!(
        level(&output, FRAME),
        Some(RAISED),
        "the frame stays raised while all apps is open"
    );
    assert_eq!(level(&output, WALLPAPER), Some(DESKTOP));
    // Closed: all apps goes first, then the shell, and the frame is back on the Desktop layer under the window.
    ipc_ok(&["shell", "drawer"]);
    wait_for(&shell, "all apps closed", Duration::from_secs(5), || {
        drawer_state(&output) == "closed"
    });
    wait_for_frame(&shell, &output, DESKTOP);
    assert_eq!(window.fullscreen_mode(), 2, "the window stays fullscreen");
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// The shade over a window in HyperWM's fullscreen mode: the shell comes up first (the frame raised), the shade opens
// once it is up, and the shell stays up under the shade while it is open (its hold), going back only after the shade
// has closed (ShellState.qml: raiseSettled, endRevealIfIdle, holdOverlay; the owner's notes, entry 1: "the shell
// first, then quick settings with their surface"). Added by review-next.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_shade_over_a_fullscreen_window_keeps_the_shell_up_while_it_is_open() {
    let shell = start_shell(&[]);
    let output = focused_output(&shell);
    let window = Window::open(&shell, "org.example.RigRaiseShade", "c03040");
    window.set_fullscreen("fullscreen", 2);
    wait_for_frame(&shell, &output, DESKTOP);
    ipc_ok(&["shell", "shade", "quickSettings"]);
    wait_for_frame(&shell, &output, RAISED);
    wait_for(&shell, "the shade's window", Duration::from_secs(5), || {
        level(&output, SHADE).is_some()
    });
    // Long after the shell's way up: it is still up under the open shade.
    sleep(DURATION * 4);
    assert_eq!(level(&output, SHADE), Some(RAISED), "the shade is open");
    assert_eq!(level(&output, FRAME), Some(RAISED), "the frame stays up");
    assert_eq!(
        level(&output, WALLPAPER),
        Some(DESKTOP),
        "the desktop stays on its layer"
    );
    // Closed: the shade goes first, then the shell, and the frame is back on the Desktop layer under the window.
    ipc_ok(&["shell", "close"]);
    wait_for(&shell, "the shade gone", Duration::from_secs(5), || {
        level(&output, SHADE).is_none()
    });
    wait_for_frame(&shell, &output, DESKTOP);
    assert_eq!(window.fullscreen_mode(), 2, "the window stays fullscreen");
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// A maximized window (mode 1) covers nothing of the shell: the frame stays on the Panel layer, also while all apps is
// open (nothing to raise over); fullscreen after all raises the frame for all apps.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_maximized_window_leaves_the_frame_in_the_panel_layer() {
    let shell = start_shell(&[]);
    let output = focused_output(&shell);
    let window = Window::open(&shell, "org.example.RigRaiseMaximized", "c03040");
    window.set_fullscreen("maximized", 1);
    sleep(DURATION * 2);
    assert_eq!(level(&output, FRAME), Some(PANEL));
    assert_eq!(level(&output, WALLPAPER), Some(DESKTOP));
    ipc_ok(&["shell", "drawer"]);
    wait_for(&shell, "all apps open", Duration::from_secs(5), || {
        drawer_state(&output) == "open"
    });
    assert_eq!(
        level(&output, FRAME),
        Some(PANEL),
        "no raise over a maximized window"
    );
    ipc_ok(&["shell", "drawer"]);
    wait_for(&shell, "all apps closed", Duration::from_secs(5), || {
        drawer_state(&output) == "closed"
    });
    // Fullscreen after all: the frame under the window, all apps raises it; back to maximized: the Panel layer.
    window.set_fullscreen("fullscreen", 2);
    wait_for_frame(&shell, &output, DESKTOP);
    ipc_ok(&["shell", "drawer"]);
    wait_for_frame(&shell, &output, RAISED);
    ipc_ok(&["shell", "drawer"]);
    wait_for_frame(&shell, &output, DESKTOP);
    window.set_fullscreen("maximized", 1);
    wait_for_frame(&shell, &output, PANEL);
}
