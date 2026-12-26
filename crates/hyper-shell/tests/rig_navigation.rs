// hyper-shell, no QML counterpart: rig tests of gesture navigation (Modules/Navigation) on the rig's first output:
// with a touch-only `HYPER_SHELL_INPUT` the gesture handle is drawn at the bottom centre; played swipes (`navigation
// swipe`, synthetic `bottomswipe` data built from gesture.js's thresholds, never recordings of a machine): a slow swipe
// up with a rest opens the overview, a fast one goes home (the wallpaper in the overlay layer), one along the edge
// switches windows between two fixture clients (`hyprctl activewindow`); `navigation replay` plays a fixture recording
// (tests/fixtures/p3-drawer-navigation/navigation/swipe-next.txt) (docs/SHELL-P3.md, "Tests"). The owner's newest
// changes (docs/NEXT-PORT.md section 6): a quick swipe up, played by `navigation replay` from a recording built here
// from gesture.js's thresholds, goes home with the overview's layer never mapped (`hyprctl layers` sampled through the
// swipe) and a second one brings the windows back (the desktop leaves the overlay layer); a slow swipe brings the
// overview in once past the pause slop, before the finger lifts.
//
// hypertk-pointer cannot drive navigation: only a touchscreen produces `bottomswipe`, and the rig has none; the
// module's own dev hooks play the events, as the QML's do. Expected geometry comes from hyper-shell-logic (`density`,
// `profile`, `gesture`) with the output as `hyprctl monitors -j` reports it; the handle's size is
// `navigation_window::handle_size`'s rule (SystemUI's 108 dp, Launcher3's 220 dp on a large screen, 4 dp high). The
// fixture clients are `hypertk-toplevel` (`$HYPERTK_TOPLEVEL`, else HyperTK's target directory beside this workspace),
// started and stopped by this test.
//
// Owner: p3-drawer-navigation; the owner's newest changes: next-p3 (docs/NEXT-PORT.md).

mod common;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::density::{self, Input};
use hyper_shell_logic::core::profile::{self, Inputs};
use hyper_shell_logic::navigation::gesture;
use serde_json::Value;

/// Navigation.qml's `exitAnimation` (the card leaving), ms.
const EXIT_MS: u64 = 220;
/// Navigation.qml's `dispatchTimer` (a switch waiting for an overlay to let go of the keyboard), ms.
const DISPATCH_DELAY_MS: u64 = 260;
/// The input devices the shell is told it has: a touchscreen only, so the screen is touch first.
const INPUT: &str = r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;
const TOUCH: Inputs = Inputs {
    touch: true,
    pointer: false,
    keyboard: false,
    tablet_mode: false,
};

/// The rig's first output with what ScreenProfile.qml computes for it.
struct Screen {
    name: String,
    width: f64,
    height: f64,
    scale: f64,
    px_per_dp: f64,
    metrics_scale: f64,
    large_screen: bool,
    bottom_band: f64,
}

impl Screen {
    fn first() -> Screen {
        let monitor = common::monitors().into_iter().next().expect("a monitor");
        let number = |name: &str| monitor[name].as_f64().unwrap_or(0.0);
        let scale = number("scale").max(1.0);
        let (width, height) = (number("width") / scale, number("height") / scale);
        let metrics = density::measure(&Input {
            mode_width: Some(number("width")),
            mode_height: Some(number("height")),
            mm_width: Some(number("physicalWidth")),
            mm_height: Some(number("physicalHeight")),
            logical_width: width,
            logical_height: height,
            scale: Some(scale),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        });
        let layout = profile::profile(&metrics, &TOUCH);
        let frame = profile::snap(layout.frame_thickness, metrics.scale);
        Screen {
            name: monitor["name"].as_str().unwrap_or_default().to_owned(),
            width,
            height,
            scale,
            px_per_dp: metrics.px_per_dp,
            metrics_scale: metrics.scale,
            large_screen: layout.large_screen,
            // The frame's bottom band: the frame's own thickness (the dock is on another edge or stashed above it).
            bottom_band: frame,
        }
    }

    fn dp(&self, value: f64) -> f64 {
        profile::snap(value * self.px_per_dp, self.metrics_scale)
    }
}

/// A directory of the test under `CARGO_TARGET_TMPDIR`, made empty.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("rig-navigation")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// A program of HyperTK's demo crate: `$<variable>`, else HyperTK's target directory beside this workspace.
fn hypertk_program(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let hypertk_target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../hypertk/target");
    let candidates = [
        hypertk_target.join("debug").join(name),
        hypertk_target.join("release").join(name),
    ];
    candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "{} missing: build it in HyperTK (cargo build -p hypertk-demo --bins) or set {variable}",
                candidates[0].display()
            )
        })
}

/// The shell with the dev hooks and a touchscreen only.
fn start(name: &str) -> common::RunningShell {
    let dir = scratch(name);
    let mut shell = common::start_shell_in(
        &dir,
        &[("HYPER_SHELL_INPUT", INPUT), ("HYPER_SHELL_DEV", "1")],
        Duration::from_secs(30),
    );
    // The windows map in the frames after the shell answered.
    sleep(Duration::from_millis(500));
    let _ = &mut shell;
    shell
}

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

/// `hyprctl -j ARGS` in the rig, as JSON.
fn hyprctl(args: &[&str]) -> Value {
    let output = Command::new("hyprctl")
        .arg("-j")
        .args(args)
        .output()
        .expect("hyprctl in the rig");
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

/// The class of Hyprland's active window.
fn active_class() -> String {
    hyprctl(&["activewindow"])["class"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// `navigation swipe DATA`: the outcome's name.
fn swipe(data: &str) -> String {
    let (code, answer) = common::ipc(&["navigation", "swipe", data]);
    assert_eq!(code, 0, "navigation swipe {data}: {answer}");
    answer.trim().to_owned()
}

/// A fixture client of the test: hypertk-toplevel with `app_id`, mapped (seen in `hyprctl clients`).
struct Client(Child);

impl Client {
    fn start(app_id: &str, color: &str) -> Client {
        let passed: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter(|(name, _)| {
                let name = name.to_string_lossy();
                matches!(
                    name.as_ref(),
                    "PATH" | "WAYLAND_DISPLAY" | "XDG_RUNTIME_DIR" | "LD_LIBRARY_PATH"
                ) || name.starts_with("VK_")
                    || name.starts_with("MESA_")
            })
            .collect();
        let child = Command::new(hypertk_program("hypertk-toplevel", "HYPERTK_TOPLEVEL"))
            .args([
                "--app-id",
                app_id,
                "--title",
                app_id,
                "--color",
                color,
                "--seconds",
                "60",
            ])
            .env_clear()
            .envs(passed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("hypertk-toplevel starts");
        let client = Client(child);
        assert!(
            wait_for(Duration::from_secs(10), || {
                hyprctl(&["clients"])
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|client| client["class"].as_str() == Some(app_id))
            }),
            "{app_id} did not map"
        );
        client
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The begin of a swipe at the bottom centre of the screen.
fn begin(screen: &Screen) -> String {
    format!(
        "begin,{},0,{},{}",
        screen.name,
        (screen.width / 2.0).round(),
        (screen.height - 2.0).round()
    )
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn the_handle_is_drawn_at_the_bottom_centre_of_a_touch_first_screen() {
    let screen = Screen::first();
    let shell = start("handle");
    assert!(
        wait_for(Duration::from_secs(5), || common::layers().iter().any(
            |layer| layer.output == screen.name
                && layer.namespace == "hyper-shell:navigation"
                && layer.level == 3
        )),
        "no navigation window on {}:\n{}",
        screen.name,
        shell.log_text()
    );
    sleep(Duration::from_millis(500));
    let shot = common::screenshot(&screen.name);
    let pixel = |x: f64, y: f64| {
        let (width, height, data) = &shot;
        let px = ((x * screen.scale) as u32).min(width - 1);
        let py = ((y * screen.scale) as u32).min(height - 1);
        let i = ((py * width + px) * 4) as usize;
        [data[i], data[i + 1], data[i + 2]]
    };
    let band = screen.bottom_band.max(screen.dp(8.0));
    let handle_width = screen.dp(if screen.large_screen { 220.0 } else { 108.0 });
    let y = screen.height - band / 2.0;
    let centre = pixel(screen.width / 2.0, y);
    let beside = pixel(screen.width / 2.0 + handle_width / 2.0 + screen.dp(24.0), y);
    let inside_left = pixel(screen.width / 2.0 - handle_width / 2.0 + screen.dp(8.0), y);
    let difference = |a: [u8; 3], b: [u8; 3]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap_or(0)
    };
    assert!(
        difference(centre, beside) > 40,
        "the handle ({centre:?}) does not stand out from the band beside it ({beside:?})"
    );
    assert!(
        difference(centre, inside_left) < 24,
        "the handle is {handle_width} px wide: {centre:?} vs {inside_left:?}"
    );
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_slow_swipe_up_with_a_rest_opens_the_overview() {
    let screen = Screen::first();
    let shell = start("slow");
    assert_eq!(swipe(&begin(&screen)), "none");
    // Up by 10 dp every 16 ms to 120 dp (below the release distance), then a rest past PAUSE_TIMEOUT.
    let mut t = 0.0;
    let mut dy = 0.0;
    while dy > -120.0 * screen.px_per_dp {
        t += 16.0;
        dy -= 10.0 * screen.px_per_dp;
        swipe(&format!("move,{t},0,{}", dy.round()));
    }
    // 0.625 dp per ms, slower than a home fling: past the pause slop the overview follows the finger already.
    const _: () = assert!(10.0 / 16.0 < gesture::HOME_FLING_SPEED);
    assert!(
        wait_for(Duration::from_secs(3), || common::layers().iter().any(
            |layer| layer.output == screen.name && layer.namespace == "hyper-shell:recents"
        )),
        "the overview did not come in before the lift:\n{}",
        shell.log_text()
    );
    sleep(Duration::from_millis(gesture::PAUSE_TIMEOUT as u64 + 100));
    let outcome = swipe(&format!("end,{},0,{}", t + 400.0, dy.round()));
    assert_eq!(outcome, "recents");
    assert!(
        wait_for(Duration::from_secs(5), || common::layers().iter().any(
            |layer| layer.output == screen.name && layer.namespace == "hyper-shell:recents"
        )),
        "the overview did not map:\n{}",
        shell.log_text()
    );
    assert!(wait_for(Duration::from_secs(5), || {
        let (code, state) = common::ipc(&["recents", "state"]);
        code == 0 && state.trim() != "closed" && !state.trim().is_empty()
    }));
    let _ = common::ipc(&["shell", "close"]);
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_fast_swipe_up_goes_home() {
    let screen = Screen::first();
    let shell = start("fast");
    let px = screen.px_per_dp;
    assert_eq!(swipe(&begin(&screen)), "none");
    swipe(&format!("move,16,0,{}", (-30.0 * px).round()));
    swipe(&format!("move,32,0,{}", (-90.0 * px).round()));
    // 70 dp in 16 ms: faster than HOME_FLING_SPEED, never paused.
    const _: () = assert!(70.0 / 16.0 > gesture::HOME_FLING_SPEED);
    let outcome = swipe(&format!("end,48,0,{}", (-160.0 * px).round()));
    assert_eq!(outcome, "home");
    assert!(
        wait_for(Duration::from_secs(5), || common::layers().iter().any(
            |layer| {
                layer.output == screen.name
                    && layer.namespace == "hyper-shell:wallpaper"
                    && layer.level == 3
            }
        )),
        "the desktop did not come over the windows: {:?}\n{}",
        common::layers(),
        shell.log_text()
    );
    let _ = common::ipc(&["shell", "close"]);
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn along_the_edge_switches_windows_and_a_replay_plays_a_recording() {
    // Hyprland's default tiling, whatever earlier tests left: on a workspace in monocle (a phone-sized output's rule,
    // which a shell sends and never takes back) the hidden window is not focusable, and `cycle_next` has nothing to go to.
    common::reset_hyprland();
    let screen = Screen::first();
    let shell = start("switch");
    let first = Client::start("org.example.RigNavFirst", "aa3333");
    let second = Client::start("org.example.RigNavSecond", "33aa33");
    assert!(wait_for(Duration::from_secs(5), || active_class()
        == "org.example.RigNavSecond"));
    // Rightwards, flat, past SWITCH_DISTANCE: the previous window.
    let px = screen.px_per_dp;
    assert_eq!(swipe(&begin(&screen)), "none");
    let step = (gesture::SWITCH_DISTANCE + 12.0) * px / 4.0;
    for i in 1..=4 {
        swipe(&format!(
            "move,{},{},0",
            16 * i,
            (step * f64::from(i)).round()
        ));
    }
    let outcome = swipe(&format!("end,300,{},0", (step * 4.0).round()));
    assert_eq!(outcome, "previous");
    assert!(
        wait_for(Duration::from_secs(10), || active_class()
            == "org.example.RigNavFirst"),
        "the previous window was not focused: {}\n{}",
        active_class(),
        shell.log_text()
    );
    // The first swipe settles before the second starts: its card leaves (EXIT_MS) and no switch is left pending
    // (DISPATCH_DELAY_MS), as a finger lifting and landing again would leave them. A loaded machine stretches both, so
    // with a margin.
    sleep(Duration::from_millis(EXIT_MS + DISPATCH_DELAY_MS + 500));
    // The fixture recording: leftwards, the next window.
    let recording = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/p3-drawer-navigation/navigation/swipe-next.txt"),
    )
    .expect("the fixture recording");
    let (code, answer) = common::ipc(&["navigation", "replay", &screen.name, &recording]);
    assert_eq!((code, answer.trim()), (0, "11 events over 160 ms"));
    assert!(
        wait_for(Duration::from_secs(10), || active_class()
            == "org.example.RigNavSecond"),
        "the next window was not focused: {}\nclients: {}\n{}",
        active_class(),
        hyprctl(&["clients"]),
        shell.log_text()
    );
    drop(second);
    drop(first);
}

/// A quick swipe up as a `navigation replay` recording (`SECONDS bottomswipe>>DATA` lines), built from gesture.js's
/// thresholds: from 2 px above the bottom centre, 48 dp up every 16 ms (3 dp per ms, three times a home fling) for
/// six steps, then lifted; never slower than HOME_FLING_SPEED, so the overview is never shown.
fn quick_swipe_recording(screen: &Screen) -> String {
    const STEP_DP: f64 = 48.0;
    const _: () = assert!(STEP_DP / 16.0 > gesture::HOME_FLING_SPEED);
    let px = screen.px_per_dp;
    let mut lines = vec![format!(
        "10.000 bottomswipe>>begin,{},0,{},{}",
        screen.name,
        (screen.width / 2.0).round(),
        (screen.height - 2.0).round()
    )];
    let mut dy = 0.0;
    for step in 1..=6 {
        dy = -STEP_DP * px * f64::from(step);
        lines.push(format!(
            "{:.3} bottomswipe>>move,{},0,{}",
            10.0 + 0.016 * f64::from(step),
            16 * step,
            dy.round()
        ));
    }
    lines.push(format!("10.112 bottomswipe>>end,112,0,{}", dy.round()));
    lines.join("\n")
}

/// Plays a recording and samples `hyprctl layers` until `done` holds (at most 5 s): whether the overview's layer was
/// ever mapped on the screen meanwhile.
fn replay_watching_the_overview(screen: &Screen, recording: &str, done: impl Fn() -> bool) -> bool {
    let (code, answer) = common::ipc(&["navigation", "replay", &screen.name, recording]);
    assert_eq!((code, answer.trim()), (0, "8 events over 112 ms"));
    let mut overview_seen = false;
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let layers = common::layers();
        overview_seen |= layers
            .iter()
            .any(|layer| layer.output == screen.name && layer.namespace == "hyper-shell:recents");
        if done() || Instant::now() >= end {
            break;
        }
        sleep(Duration::from_millis(10));
    }
    // A little longer: an overview that came late would map now.
    for _ in 0..20 {
        overview_seen |= common::layers()
            .iter()
            .any(|layer| layer.output == screen.name && layer.namespace == "hyper-shell:recents");
        sleep(Duration::from_millis(10));
    }
    overview_seen
}

/// Whether the desktop is over the windows on the screen (the wallpaper in the overlay layer).
fn desktop_raised(screen: &Screen) -> bool {
    common::layers().iter().any(|layer| {
        layer.output == screen.name
            && layer.namespace == "hyper-shell:wallpaper"
            && layer.level == 3
    })
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_quick_swipe_goes_home_without_the_overview_and_a_second_brings_the_windows_back() {
    let screen = Screen::first();
    let shell = start("quick");
    let client = Client::start("org.example.RigNavQuick", "3355aa");
    assert!(wait_for(Duration::from_secs(5), || active_class()
        == "org.example.RigNavQuick"));
    assert!(!desktop_raised(&screen), "the windows show at first");
    let recording = quick_swipe_recording(&screen);
    let seen = replay_watching_the_overview(&screen, &recording, || desktop_raised(&screen));
    assert!(
        desktop_raised(&screen),
        "the quick swipe did not go home: {:?}\n{}",
        common::layers(),
        shell.log_text()
    );
    assert!(
        !seen,
        "the overview's layer was mapped during a quick swipe"
    );
    // The second quick swipe, on the desktop: the windows come back.
    sleep(Duration::from_millis(500));
    let seen = replay_watching_the_overview(&screen, &recording, || !desktop_raised(&screen));
    assert!(
        wait_for(Duration::from_secs(5), || !desktop_raised(&screen)),
        "the second quick swipe did not bring the windows back: {:?}\n{}",
        common::layers(),
        shell.log_text()
    );
    assert!(
        !seen,
        "the overview's layer was mapped during the second swipe"
    );
    drop(client);
    let _ = common::ipc(&["shell", "close"]);
}
