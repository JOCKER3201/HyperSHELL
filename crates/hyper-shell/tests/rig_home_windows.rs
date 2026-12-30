// hyper-shell, no QML counterpart: rig tests of home, which is HyperWM's (docs/SHELL.md section 36, HyperWM's
// docs/HOME.md): the shell asks HyperWM's `home` dispatcher, and HyperWM hides the windows of the output's workspace
// under the desktop. The windows stay where they are (their workspace, never a special one), mapped and not hidden in
// HyperWM's sense, but neither visible nor taking input (`hyperctl -j clients`: visible false, acceptsInput false,
// hidden false); no hidden window is HyperWM's active window; the desktop and the frame keep their scene layers (the
// shell's `debug layers`); the screen at home differs from the screen with the windows. Leaving home brings them back
// visible and taking input, the window that had the focus focused again and a fullscreen window still fullscreen. A
// hidden window activated through HyperWM (focuswindow, the dock) ends home; a window that opens while home ends it
// behind the new one; home is per output. The shell follows HyperWM's home state (Event::Home and, at start,
// OutputInfo::home): the shell's `home hide` acts only on an output the shell knows to be home, so a `home hide` that
// brings the windows back proves the shell's state. A shell restarted inside the compositor (the test-only panic)
// leaves the windows hidden and takes the home state from OutputInfo::home. HyperWM's own dispatcher goes home without
// any overview (`hyperctl overviewdev state` stays closed, the shell has no overview window).
//
// The windows are `hypertk-toplevel` (`$HYPERTK_TOPLEVEL`, else HyperTK's target directory), started in the rig's
// environment of the shell under test; HyperWM's answers come from `hyperctl -j clients`, `activewindow` and
// `monitors`, its dispatches from its classic dispatchers (`hyperctl dispatch NAME ARGUMENT`: `focuswindow`,
// `fullscreen`, `movewindow mon:`, `focusmonitor`, `home`; HyperWM's crates/config/src/dispatchers/parse.rs).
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
/// The scene layers as the shell's `debug layers` numbers them: Desktop 0, Panel 2.
const DESKTOP: u32 = 0;
const PANEL: u32 = 2;
/// The overview the shell had before HyperWM took gesture navigation over (it must never show).
const OVERVIEW_NAMESPACE: &str = "hyper-shell:recents";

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
                "{} {} on {} (visible {}, acceptsInput {}, hidden {}, focus {}, at {}, size {}, floating {}, \
                 fullscreen {}, grouped {})",
                client["class"].as_str().unwrap_or_default(),
                client["address"].as_str().unwrap_or_default(),
                client["workspace"]["name"].as_str().unwrap_or_default(),
                client["visible"],
                client["acceptsInput"],
                client["hidden"],
                client["focusHistoryID"],
                client["at"],
                client["size"],
                client["floating"],
                client["fullscreen"],
                client["grouped"]
            )
        })
        .collect();
    let workspaces: Vec<String> = hyperctl_json(shell, &["workspaces"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|workspace| {
            format!(
                "{} on {} ({} windows, layout {}, fullscreen {})",
                workspace["name"].as_str().unwrap_or_default(),
                workspace["monitor"].as_str().unwrap_or_default(),
                workspace["windows"],
                workspace["tiledLayout"],
                workspace["hasfullscreen"]
            )
        })
        .collect();
    let monitors: Vec<String> = monitors(shell)
        .iter()
        .map(|monitor| {
            format!(
                "{} (home {}, reserved {})",
                monitor["name"].as_str().unwrap_or_default(),
                monitor["home"],
                monitor["reserved"]
            )
        })
        .collect();
    format!(
        "active {:?}; clients {clients:?}; workspaces {workspaces:?}; monitors {monitors:?}; general:layout {}; \
         layers {:?}",
        active_address(shell),
        hyperctl(shell, &["getoption", "general:layout"]).trim(),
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
    let mut env = vec![("HYPER_SHELL_INPUT", INPUT)];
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

    /// HyperWM gives it the focus.
    fn focus(&self) {
        dispatch(
            self.shell,
            "focuswindow",
            &format!("address:{}", self.address()),
        );
        wait_for(
            self.shell,
            &format!("{} focused", self.class),
            Duration::from_secs(5),
            || active_address(self.shell) == self.address(),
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

/// The windows' visibility as HyperWM reports it: (visible, acceptsInput) of each, in order.
fn visibility(windows: &[&Window]) -> Vec<(Option<bool>, Option<bool>)> {
    windows
        .iter()
        .map(|window| {
            let client = window.client().unwrap_or(Value::Null);
            (
                client["visible"].as_bool(),
                client["acceptsInput"].as_bool(),
            )
        })
        .collect()
}

/// Whether HyperWM reports `output` at home (`hyperctl -j monitors`, its `home` field).
fn monitor_home(shell: &common::RunningShell, output: &str) -> Option<bool> {
    monitors(shell)
        .into_iter()
        .find(|monitor| monitor["name"].as_str() == Some(output))
        .and_then(|monitor| monitor["home"].as_bool())
}

/// Waits until `output` has left home and every window is back on `workspace` as it was before home (`before`, from
/// [`visibility`]), not hidden in HyperWM's sense. Below a fullscreen window HyperWM blocks the other windows' input
/// (its focus block reason "below fullscreen"), so they were visible false and acceptsInput false before home and
/// are so again after it, while the fullscreen window is shown.
fn wait_back(
    shell: &common::RunningShell,
    output: &str,
    windows: &[&Window],
    workspace: &str,
    before: &[(Option<bool>, Option<bool>)],
) {
    wait_for(
        shell,
        &format!(
            "{output} out of home and the windows back on {workspace} as before home ({before:?})"
        ),
        Duration::from_secs(10),
        || {
            monitor_home(shell, output) == Some(false)
                && visibility(windows) == before
                && windows.iter().all(|window| {
                    window.client().is_some_and(|client| {
                        client["workspace"]["name"].as_str() == Some(workspace)
                            && client["hidden"].as_bool() == Some(false)
                    })
                })
        },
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

/// Whether HyperWM's overview is closed (`hyperctl overviewdev state`, answered when the compositor runs with
/// `HYPERWM_OVERVIEW_DEV=1`) and the shell shows no overview window on any output.
fn no_overview(shell: &common::RunningShell) -> bool {
    let state = hyperctl(shell, &["overviewdev", "state"]);
    let state = state.trim();
    assert!(
        state != "unknown request" && !state.is_empty(),
        "HyperWM answers no overview state (it needs HYPERWM_OVERVIEW_DEV=1): {state:?}"
    );
    let closed = state == "closed" || state == "recents is closed";
    closed
        && !common::layers()
            .iter()
            .any(|layer| layer.namespace == OVERVIEW_NAMESPACE)
}

// Three windows: home hides them in place (their workspace, visible and acceptsInput false, hidden false), no hidden
// window keeps the focus, the desktop and the frame stay in their scene layers all along and the desktop shows where
// the windows were; home again brings them back with the focus where it was. A fullscreen window goes under and comes
// back fullscreen and shown, the windows below it back as they were before home (HyperWM blocks the input of windows
// below a fullscreen window, so they are neither visible nor taking input then), HyperWM's monitor out of home. Home
// entered by HyperWM's own dispatcher is followed by the shell: its `home hide` brings the windows back.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn home_sends_the_windows_under_the_desktop_and_brings_them_back() {
    let shell = start_shell(&[]);
    let output = focused_output(&shell);
    let a = Window::open(&shell, "org.example.RigHomeA", "c03040");
    let b = Window::open(&shell, "org.example.RigHomeB", "30c040");
    let c = Window::open(&shell, "org.example.RigHomeC", "3040c0");
    let workspace = a.workspace();
    wait_shown(&shell, &[&a, &b, &c], &workspace);
    // The middle one has the focus.
    b.focus();
    sleep(Duration::from_millis(600));
    let windows = common::screenshot(&output);
    ipc_ok(&["shell", "toggleHome"]);
    let start = Instant::now();
    let mut kept = true;
    while start.elapsed() < Duration::from_millis(900) {
        kept &= desktop_and_frame_in_place(&output);
        sleep(Duration::from_millis(20));
    }
    wait_home(&shell, &[&a, &b, &c], &workspace);
    assert!(
        kept,
        "the desktop or the frame left its layer: {:?}",
        common::layers()
    );
    sleep(Duration::from_millis(600));
    let home = common::screenshot(&output);
    let changed = difference(&windows, &home);
    assert!(
        changed > 255.0 * 0.05,
        "the desktop shows where the windows were ({changed:.2} of 255)"
    );
    // Back.
    ipc_ok(&["shell", "toggleHome"]);
    wait_shown(&shell, &[&a, &b, &c], &workspace);
    wait_for(
        &shell,
        "the focus back on b",
        Duration::from_secs(5),
        || active_address(&shell) == b.address(),
    );
    assert!(desktop_and_frame_in_place(&output));
    // A fullscreen window goes and comes back fullscreen.
    dispatch(
        &shell,
        "fullscreen",
        &format!("fullscreen set,address:{}", c.address()),
    );
    wait_for(&shell, "c fullscreen", Duration::from_secs(5), || {
        c.fullscreen_mode() == 2
    });
    // The fullscreen window is shown; HyperWM blocks the input of the windows below it, which are then neither
    // visible nor taking input: that is the state home must bring back.
    wait_shown(&shell, &[&c], &workspace);
    sleep(Duration::from_millis(300));
    let before = visibility(&[&a, &b, &c]);
    let below = (Some(false), Some(false));
    let shown = (Some(true), Some(true));
    assert_eq!(
        before,
        [below, below, shown],
        "a and b below the fullscreen c: {}",
        hyperwm_state(&shell)
    );
    ipc_ok(&["shell", "home", "show"]);
    wait_home(&shell, &[&a, &b, &c], &workspace);
    assert_eq!(
        monitor_home(&shell, &output),
        Some(true),
        "{output} is home"
    );
    assert_eq!(c.fullscreen_mode(), 2, "c stays fullscreen while home");
    ipc_ok(&["shell", "home", "hide"]);
    wait_back(&shell, &output, &[&a, &b, &c], &workspace, &before);
    wait_shown(&shell, &[&c], &workspace);
    wait_for(&shell, "c fullscreen again", Duration::from_secs(5), || {
        c.fullscreen_mode() == 2
    });
    // Home entered by HyperWM's dispatcher, not through the shell: the shell follows it (Event::Home), so its `home
    // hide`, which acts only on an output the shell knows to be home, brings the windows back.
    dispatch(&shell, "home", &format!("show {output}"));
    wait_home(&shell, &[&a, &b, &c], &workspace);
    assert_eq!(
        monitor_home(&shell, &output),
        Some(true),
        "{output} is home"
    );
    sleep(Duration::from_millis(300));
    ipc_ok(&["shell", "home", "hide"]);
    wait_back(&shell, &output, &[&a, &b, &c], &workspace, &before);
    wait_shown(&shell, &[&c], &workspace);
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// A hidden window activated through HyperWM (focuswindow, as an app's or a notification's activation does): every
// hidden window of its workspace comes back and the activated one has the focus; the shell follows, so its next
// `toggleHome` goes home again instead of trying to leave it. The dock's activation of a hidden window is
// tests/rig_wallpaper_dock.rs's `home_sends_the_window_under_the_desktop_and_the_dock_brings_it_back`.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn an_activated_hidden_window_brings_them_back_with_the_focus() {
    let shell = start_shell(&[]);
    let a = Window::open(&shell, "org.example.RigHomeActA", "c03040");
    let b = Window::open(&shell, "org.example.RigHomeActB", "30c040");
    let workspace = a.workspace();
    wait_shown(&shell, &[&a, &b], &workspace);
    b.focus();
    ipc_ok(&["shell", "home", "show"]);
    wait_home(&shell, &[&a, &b], &workspace);
    sleep(Duration::from_millis(800));
    dispatch(&shell, "focuswindow", &format!("address:{}", a.address()));
    wait_shown(&shell, &[&a, &b], &workspace);
    wait_for(&shell, "a focused", Duration::from_secs(5), || {
        active_address(&shell) == a.address()
    });
    // HyperWM ended home on its own; the shell's state follows: toggleHome goes home.
    sleep(Duration::from_millis(300));
    ipc_ok(&["shell", "toggleHome"]);
    wait_home(&shell, &[&a, &b], &workspace);
    ipc_ok(&["shell", "toggleHome"]);
    wait_shown(&shell, &[&a, &b], &workspace);
    wait_for(
        &shell,
        "the focus back on a",
        Duration::from_secs(5),
        || active_address(&shell) == a.address(),
    );
}

// A window that opens on the workspace while home: the hidden windows come back and the new one is in front with the
// focus.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_new_window_while_home_brings_them_back_behind_it() {
    let shell = start_shell(&[]);
    let a = Window::open(&shell, "org.example.RigHomeNewA", "c03040");
    let b = Window::open(&shell, "org.example.RigHomeNewB", "30c040");
    let workspace = a.workspace();
    wait_shown(&shell, &[&a, &b], &workspace);
    ipc_ok(&["shell", "home", "show"]);
    wait_home(&shell, &[&a, &b], &workspace);
    sleep(Duration::from_millis(800));
    let c = Window::open(&shell, "org.example.RigHomeNewC", "3040c0");
    wait_shown(&shell, &[&a, &b, &c], &workspace);
    wait_for(
        &shell,
        "the new window in front",
        Duration::from_secs(5),
        || active_address(&shell) == c.address(),
    );
}

// Home is per output: HyperWM's `home show OUTPUT` (and the shell's toggleHome on the focused output) hides the
// windows of that output only; the other output's window stays visible and taking input.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn home_on_one_output_leaves_the_others() {
    let shell = start_shell(&[]);
    let names: Vec<String> = monitors(&shell)
        .iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .collect();
    assert!(names.len() >= 2, "the rig's two outputs: {names:?}");
    let first = focused_output(&shell);
    let other = names
        .iter()
        .find(|name| **name != first)
        .cloned()
        .expect("another output");
    let here = Window::open(&shell, "org.example.RigHomeHere", "c03040");
    let there = Window::open(&shell, "org.example.RigHomeThere", "30c040");
    dispatch(
        &shell,
        "movewindow",
        &format!("mon:{other},address:{}", there.address()),
    );
    let there_workspace = monitors(&shell)
        .iter()
        .find(|monitor| monitor["name"].as_str() == Some(other.as_str()))
        .and_then(|monitor| {
            monitor["activeWorkspace"]["name"]
                .as_str()
                .map(str::to_owned)
        })
        .expect("the other output's workspace");
    wait_shown(&shell, &[&there], &there_workspace);
    dispatch(&shell, "focusmonitor", &first);
    wait_for(
        &shell,
        "the first output focused",
        Duration::from_secs(5),
        || focused_output(&shell) == first,
    );
    let here_workspace = here.workspace();
    wait_shown(&shell, &[&here], &here_workspace);
    // The dispatcher with the output named.
    dispatch(&shell, "home", &format!("show {first}"));
    wait_home(&shell, &[&here], &here_workspace);
    sleep(Duration::from_millis(500));
    assert!(
        there.is_shown_on(&there_workspace),
        "the other output's window stays: {}",
        hyperwm_state(&shell)
    );
    assert!(desktop_and_frame_in_place(&first));
    assert!(desktop_and_frame_in_place(&other));
    dispatch(&shell, "home", &format!("hide {first}"));
    wait_shown(&shell, &[&here], &here_workspace);
    // The shell's toggle on the focused output: the same.
    ipc_ok(&["shell", "toggleHome"]);
    wait_home(&shell, &[&here], &here_workspace);
    sleep(Duration::from_millis(500));
    assert!(
        there.is_shown_on(&there_workspace),
        "the other output's window stays: {}",
        hyperwm_state(&shell)
    );
    ipc_ok(&["shell", "toggleHome"]);
    wait_shown(&shell, &[&here], &here_workspace);
}

// The shell restarted inside the compositor while home (the test-only panic of the dispatcher `hyper-shell debug
// panic`; HyperWM restarts the shell, the windows are untouched): the windows stay hidden in place, and the restarted
// shell takes the home state from OutputInfo::home with no `home show` of its own, so its `home hide` brings them
// back.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_restarted_shell_follows_the_compositors_home_state() {
    let shell = start_shell(&[("HYPER_SHELL_TEST_PANIC", "1")]);
    let a = Window::open(&shell, "org.example.RigHomeRestartA", "c03040");
    let b = Window::open(&shell, "org.example.RigHomeRestartB", "30c040");
    let workspace = a.workspace();
    wait_shown(&shell, &[&a, &b], &workspace);
    ipc_ok(&["shell", "home", "show"]);
    wait_home(&shell, &[&a, &b], &workspace);
    sleep(Duration::from_millis(500));
    // The panic: HyperWM catches it and starts the shell again in the same process.
    let pid = shell.rig.compositor_pid();
    // The dispatcher panics inside the call, so HyperWM answers a failure: the answer is ignored, as in rig_restart.
    let _ = shell
        .rig
        .hyperctl(&["dispatch", "hyper-shell", "debug panic"]);
    sleep(Duration::from_millis(500));
    wait_for(
        &shell,
        "the restarted shell to answer",
        Duration::from_secs(20),
        || common::ipc(&["shell", "version"]) == (0, "0.0.1\n".to_owned()),
    );
    assert_eq!(
        shell.rig.compositor_pid(),
        pid,
        "the shell restarted inside the same compositor"
    );
    let output = focused_output(&shell);
    wait_for(
        &shell,
        "the restarted shell's desktop and frame in their layers",
        Duration::from_secs(20),
        || desktop_and_frame_in_place(&output),
    );
    // Nothing brought the windows back: the restarted shell sent no `home hide`, and no `home show` either.
    sleep(Duration::from_millis(500));
    wait_home(&shell, &[&a, &b], &workspace);
    // The restarted shell knows the output is home (OutputInfo::home): its `home hide` acts.
    ipc_ok(&["shell", "home", "hide"]);
    wait_shown(&shell, &[&a, &b], &workspace);
}

// HyperWM's home dispatcher (what its bottom-edge swipe ends in; the rig has no touch device to swipe with) goes home
// without any overview: HyperWM's overview stays closed and the shell has no overview window, sampled through the
// transition; the desktop stays in its layer.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_home_dispatcher_goes_home_without_the_overview() {
    let shell = start_shell(&[("HYPERWM_OVERVIEW_DEV", "1")]);
    let output = focused_output(&shell);
    let window = Window::open(&shell, "org.example.RigHomeDispatch", "aa5533");
    let workspace = window.workspace();
    wait_shown(&shell, &[&window], &workspace);
    assert!(no_overview(&shell), "no overview at first");
    dispatch(&shell, "home", "show");
    let start = Instant::now();
    let mut overview_seen = false;
    while start.elapsed() < Duration::from_secs(2) {
        overview_seen |= !no_overview(&shell);
        sleep(Duration::from_millis(20));
    }
    wait_home(&shell, &[&window], &workspace);
    assert!(!overview_seen, "an overview showed while going home");
    assert!(
        desktop_and_frame_in_place(&output),
        "the desktop stays in its layer: {:?}",
        common::layers()
    );
    dispatch(&shell, "home", "hide");
    wait_shown(&shell, &[&window], &workspace);
}

// HyperWM's home dispatcher twice (the swipe home and the second swipe on the desktop): the windows come back with the
// focus, and no overview shows during either.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_second_home_dispatch_brings_the_windows_back_without_the_overview() {
    let shell = start_shell(&[("HYPERWM_OVERVIEW_DEV", "1")]);
    let window = Window::open(&shell, "org.example.RigHomeToggle", "3355aa");
    let workspace = window.workspace();
    wait_shown(&shell, &[&window], &workspace);
    window.focus();
    let watch = |done: &dyn Fn() -> bool| {
        let start = Instant::now();
        let mut seen = false;
        while !done() && start.elapsed() < Duration::from_secs(5) {
            seen |= !no_overview(&shell);
            sleep(Duration::from_millis(20));
        }
        seen
    };
    dispatch(&shell, "home", "toggle");
    let seen = watch(&|| window.is_home_on(&workspace));
    wait_home(&shell, &[&window], &workspace);
    assert!(!seen, "an overview showed while going home");
    sleep(Duration::from_millis(500));
    dispatch(&shell, "home", "toggle");
    let seen = watch(&|| window.is_shown_on(&workspace));
    wait_shown(&shell, &[&window], &workspace);
    assert!(!seen, "an overview showed while leaving home");
    wait_for(
        &shell,
        "the window has the focus again",
        Duration::from_secs(5),
        || active_address(&shell) == window.address(),
    );
}
