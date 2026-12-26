// hyper-shell, no QML counterpart: rig tests of the shell over the windows (Core/ShellState.qml, Core/js/raise.js):
// `shell toggleHome` moves the desktop and the frame into the overlay layer and back, the way back takes about
// raise.js's 300 ms (the desktop leaves the overlay layer only once it has gone back) and the picture changes during
// the way up; a window that opens ends home; a window in Hyprland's fullscreen mode (internal mode 2) puts the frame in
// the Bottom layer, `shell drawer` over it brings the shell up first and all apps once it is up, and closing all apps
// takes the frame back to the Bottom layer, and the shade over it keeps the shell up while it is open; a maximized
// window (mode 1) leaves the frame in the Top layer (docs/NEXT-PORT.md section 6).
//
// Expected values from ShellState.qml, raise.js and the owner's notes on the change (the layers of the desktop and the
// frame: 0 background, 1 bottom, 2 top, 3 overlay) and from Hyprland's own answers (`hyprctl layers -j`, `hyprctl
// clients -j`). The windows are `hypertk-toplevel` (`$HYPERTK_TOPLEVEL`, else HyperTK's target directory); the
// fullscreen and maximized states come from Hyprland's Lua dispatcher `hl.dsp.window.fullscreen` (Hyprland 0.57.2,
// src/config/lua/bindings/LuaBindingsDispatchers.cpp: mode "fullscreen" or "maximized"). As HyperDE's hyper-shell
// sessions are, the rig's Hyprland keeps new Top-layer surfaces under an existing fullscreen window
// (`layers:allow_new_top_layers_over_existing_fullscreen = false`, set with HyperDE's layer rules before every shell
// starts: `common::hyperde_layer_rules`). The picture on the way up is sampled with quick screenshots from the call on,
// as one screenshot after the call may come before the shell's first frame of the way or after its last.
//
// Owner: next-core (docs/NEXT-PORT.md).

mod common;

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
const WALLPAPER: &str = "hyper-shell:wallpaper";
const FRAME: &str = "hyper-shell:frame";
const SHADE: &str = "hyper-shell:shade";
const BOTTOM: u32 = 1;
const TOP: u32 = 2;
const OVERLAY: u32 = 3;
const BACKGROUND: u32 = 0;
/// raise.js `DURATION_MS`.
const DURATION: Duration = Duration::from_millis(300);
/// Hyprland's option behind HyperDE's setting for hyper-shell sessions (the owner's notes, entry 3).
const ABOVE_FULLSCREEN_OPTION: &str = "layers:allow_new_top_layers_over_existing_fullscreen";

/// `hyprctl ARGS` in the rig: its stdout.
fn hyprctl(args: &[&str]) -> String {
    let program = std::env::var_os("HYPERTK_RIG_HYPRCTL")
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| "hyprctl".into());
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl in the rig");
    assert!(output.status.success(), "hyprctl {args:?} failed");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `hyprctl -j ARGS` as JSON.
fn hyprctl_json(args: &[&str]) -> Value {
    let mut all = vec!["-j"];
    all.extend_from_slice(args);
    let text = hyprctl(&all);
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("hyprctl {args:?}: {error}: {text}"))
}

/// A Lua dispatcher (`hyprctl dispatch`), which answers "ok".
fn dispatch(call: &str) {
    assert_eq!(hyprctl(&["dispatch", call]).trim(), "ok", "dispatch {call}");
}

/// The focused monitor's name.
fn focused_output() -> String {
    common::monitors()
        .into_iter()
        .find(|monitor| monitor["focused"].as_bool() == Some(true))
        .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
        .expect("a focused monitor")
}

/// The layer of the shell's surface `namespace` on `output`, if it is mapped there.
fn level(output: &str, namespace: &str) -> Option<u32> {
    common::layers()
        .into_iter()
        .find(|layer| layer.output == output && layer.namespace == namespace)
        .map(|layer| layer.level)
}

/// Waits (bounded) until `done`; the time it took.
fn wait_for(what: &str, timeout: Duration, done: impl Fn() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        sleep(Duration::from_millis(10));
    }
    start.elapsed()
}

/// Waits until the desktop and the frame on `output` are in the layers given.
fn wait_for_layers(output: &str, wallpaper: u32, frame: u32, timeout: Duration) -> Duration {
    wait_for(
        &format!("the desktop in layer {wallpaper} and the frame in layer {frame} on {output}"),
        timeout,
        || level(output, WALLPAPER) == Some(wallpaper) && level(output, FRAME) == Some(frame),
    )
}

fn start_shell() -> common::RunningShell {
    let shell = common::start_shell(
        &[("HYPER_SHELL_INPUT", INPUT), ("HYPER_SHELL_DEV", "1")],
        Duration::from_secs(60),
    );
    let output = focused_output();
    wait_for_layers(&output, BACKGROUND, TOP, Duration::from_secs(20));
    shell
}

fn ipc_void(args: &[&str]) {
    let (code, text) = common::ipc(args);
    assert_eq!(code, 0, "{args:?}: {text}");
}

/// The variables of the rig a Wayland client needs.
fn client_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            [
                "WAYLAND_DISPLAY",
                "XDG_RUNTIME_DIR",
                "PATH",
                "LD_LIBRARY_PATH",
            ]
            .contains(&name.as_ref())
                || name.starts_with("VK_")
                || name.starts_with("MESA_")
        })
        .collect()
}

/// A fixture window, killed by its PID on drop.
struct Window {
    child: Child,
    class: String,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Window {
    /// A `hypertk-toplevel` of app id `class`, waited for until Hyprland lists it.
    fn open(class: &str) -> Window {
        let child = Command::new(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", class, "--title", class, "--color", "c03040"])
        .args(["--size", "640x400", "--seconds", "120", "--shm"])
        .env_clear()
        .envs(client_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("hypertk-toplevel starts");
        let window = Window {
            child,
            class: class.to_owned(),
        };
        wait_for(&format!("{class} mapped"), Duration::from_secs(20), || {
            window.client().is_some()
        });
        window
    }

    /// The window as `hyprctl clients -j` lists it.
    fn client(&self) -> Option<Value> {
        hyprctl_json(&["clients"])
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|client| client["class"].as_str() == Some(self.class.as_str()))
    }

    /// Hyprland's internal fullscreen mode of the window.
    fn fullscreen_mode(&self) -> i64 {
        self.client()
            .and_then(|client| client["fullscreen"].as_i64())
            .unwrap_or(-1)
    }

    /// `hl.dsp.window.fullscreen({ mode, action = "set" })` on this window, waited for until Hyprland reports `expected`.
    fn set_fullscreen(&self, mode: &str, expected: i64) {
        dispatch(&format!(
            r#"hl.dsp.window.fullscreen({{ mode = "{mode}", action = "set", window = "class:^{}$" }})"#,
            self.class
        ));
        wait_for(
            &format!("{} in fullscreen mode {expected}", self.class),
            Duration::from_secs(10),
            || self.fullscreen_mode() == expected,
        );
    }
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

/// Quick screenshots of `output` taken one after another on a thread from now until [`Sampler::stop`]; each with the
/// time its capture started.
struct Sampler {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<Vec<Sample>>>,
}

/// One quick screenshot: when its capture started and ended, and its file.
struct Sample {
    start: Instant,
    end: Instant,
    file: PathBuf,
}

impl Sampler {
    fn start(output: &str, name: &str) -> Sampler {
        let dir = common::test_dir(name);
        let stop = Arc::new(AtomicBool::new(false));
        let output = output.to_owned();
        let thread = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut samples = Vec::new();
                // Bounded: the way takes 300 ms, a test stops its sampler within a few seconds.
                while !stop.load(Ordering::SeqCst) && samples.len() < 400 {
                    let file = dir.join(format!("{}.ppm", samples.len()));
                    let start = Instant::now();
                    common::quick_screenshot(&output, &file);
                    samples.push(Sample {
                        start,
                        end: Instant::now(),
                        file,
                    });
                }
                samples
            })
        };
        Sampler {
            stop,
            thread: Some(thread),
        }
    }

    /// Stops sampling: the samples captured wholly within `from` and `to`, decoded, and the capture times of all
    /// (ms from `from`, for messages).
    fn stop(mut self, from: Instant, to: Instant) -> (Vec<(u32, u32, Vec<u8>)>, String) {
        self.stop.store(true, Ordering::SeqCst);
        let samples = self
            .thread
            .take()
            .expect("a running sampler")
            .join()
            .expect("the sampler's thread");
        let ms = |at: Instant| {
            if at >= from {
                at.duration_since(from).as_millis() as i64
            } else {
                -(from.duration_since(at).as_millis() as i64)
            }
        };
        let times = samples
            .iter()
            .map(|sample| format!("{}..{}", ms(sample.start), ms(sample.end)))
            .collect::<Vec<_>>()
            .join(" ");
        let within = samples
            .iter()
            .filter(|sample| sample.start >= from && sample.end <= to)
            .map(|sample| common::read_ppm(&sample.file))
            .collect();
        (within, times)
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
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

// `shell toggleHome` puts the desktop and the frame in the overlay layer at once and grows them in; a second one takes
// them back, out of the overlay layer once the way down (300 ms) is over.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn toggle_home_raises_the_shell_and_takes_it_back() {
    let shell = start_shell();
    let output = focused_output();
    // A loaded machine can hold one quick screenshot over the whole way (300 ms): then the way was not sampled, and it
    // is taken again (back down first). A way that was sampled and never differed fails at once.
    const ATTEMPTS: usize = 4;
    for attempt in 1..=ATTEMPTS {
        let before = common::screenshot(&output);
        let sampler = Sampler::start(&output, "raise-way");
        let call = Instant::now();
        ipc_void(&["shell", "toggleHome"]);
        // Into the overlay layer at once, both.
        let up = wait_for_layers(&output, OVERLAY, OVERLAY, Duration::from_secs(5));
        assert!(
            up < DURATION,
            "into the overlay layer at the start of the way ({up:?})"
        );
        // The samples cover the way (300 ms from the shell's first frame of it) and the settled picture after it.
        sleep(DURATION * 2);
        let (during, times) = sampler.stop(call, call + DURATION);
        sleep(DURATION);
        let after = common::screenshot(&output);
        // With no window, the shell up looks as the shell in its place; on the way it is smaller and translucent: some
        // sample taken on the way differs from the settled picture more than the settled ones differ from each other.
        let settled = difference(&before, &after);
        let moving = during
            .iter()
            .map(|sample| difference(sample, &after))
            .fold(0.0, f64::max);
        eprintln!(
            "the way up, attempt {attempt}: {} samples on the way (captures, ms from the call: {times}), the most \
             different {moving:.2}, the settled ones {settled:.2}",
            during.len()
        );
        if during.is_empty() && attempt < ATTEMPTS {
            ipc_void(&["shell", "toggleHome"]);
            wait_for_layers(&output, BACKGROUND, TOP, Duration::from_secs(5));
            sleep(DURATION);
            continue;
        }
        assert!(
            !during.is_empty(),
            "no screenshot fell on the way in {ATTEMPTS} attempts (captures, ms from the call: {times})"
        );
        assert!(
            moving > settled + 1.0,
            "the picture on the way differs ({moving:.2}, the most of {} samples) from the settled ones \
             ({settled:.2})",
            during.len()
        );
        break;
    }
    // Back: the desktop leaves the overlay layer only once its way down is over.
    let start = Instant::now();
    ipc_void(&["shell", "toggleHome"]);
    wait_for_layers(&output, BACKGROUND, TOP, Duration::from_secs(5));
    let down = start.elapsed();
    assert!(
        down >= DURATION - Duration::from_millis(50) && down < DURATION * 5,
        "the way down takes about 300 ms ({down:?})"
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// HyperDE's setting for hyper-shell sessions comes with its layer rules before every shell starts (docs/NEXT-PORT.md
// section 8): from Hyprland's default (true), a shell start leaves new Top-layer surfaces under a fullscreen window.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_shell_start_keeps_new_top_layers_under_a_fullscreen_window() {
    let option = || hyprctl_json(&["getoption", ABOVE_FULLSCREEN_OPTION]);
    let reset = format!(
        "hl.config({{ layers = {{ {} = true }} }})",
        ABOVE_FULLSCREEN_OPTION.trim_start_matches("layers:")
    );
    assert_eq!(hyprctl(&["eval", &reset]).trim(), "ok");
    assert_eq!(option()["bool"], true, "Hyprland's default: {}", option());
    let _shell = start_shell();
    assert_eq!(option()["bool"], false, "after a shell start: {}", option());
}

// Home ends when a window opens on the screen.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_window_that_opens_ends_home() {
    let _shell = start_shell();
    let output = focused_output();
    ipc_void(&["shell", "home"]);
    wait_for_layers(&output, OVERLAY, OVERLAY, Duration::from_secs(5));
    sleep(DURATION * 2);
    let _window = Window::open("org.example.RigRaiseOpened");
    wait_for_layers(&output, BACKGROUND, TOP, Duration::from_secs(5));
}

// Over a window in Hyprland's fullscreen mode the frame waits in the Bottom layer; all apps over it comes in only once
// the shell is up, and the shell goes back after it, the frame to the Bottom layer.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn all_apps_over_a_fullscreen_window_raises_the_shell_first() {
    let shell = start_shell();
    let output = focused_output();
    let window = Window::open("org.example.RigRaiseFullscreen");
    window.set_fullscreen("fullscreen", 2);
    wait_for_layers(&output, BACKGROUND, BOTTOM, Duration::from_secs(5));
    let start = Instant::now();
    ipc_void(&["shell", "drawer"]);
    // The shell first: in the overlay layer at once, all apps still closed.
    assert_eq!(
        drawer_state(&output),
        "closed",
        "all apps waits for the shell"
    );
    wait_for_layers(&output, OVERLAY, OVERLAY, Duration::from_secs(5));
    wait_for("all apps coming in", Duration::from_secs(5), || {
        drawer_state(&output) != "closed"
    });
    let opened = start.elapsed();
    assert!(
        opened >= DURATION - Duration::from_millis(50),
        "all apps comes in once the shell is up ({opened:?})"
    );
    wait_for("all apps open", Duration::from_secs(5), || {
        drawer_state(&output) == "open"
    });
    assert_eq!(level(&output, FRAME), Some(OVERLAY));
    // Closed: all apps goes first, then the shell, and the frame waits in the Bottom layer again.
    ipc_void(&["shell", "drawer"]);
    wait_for("all apps closed", Duration::from_secs(5), || {
        drawer_state(&output) == "closed"
    });
    wait_for_layers(&output, BACKGROUND, BOTTOM, Duration::from_secs(5));
    assert_eq!(window.fullscreen_mode(), 2, "the window stays fullscreen");
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// The shade over a window in Hyprland's fullscreen mode: the shell comes up first, the shade opens once it is up, and
// the shell stays up under the shade while it is open (its hold), going back only after the shade has closed
// (ShellState.qml: raiseSettled, endRevealIfIdle, holdOverlay; the owner's notes, entry 1: "the shell first, then
// quick settings with their surface"). Added by review-next.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn the_shade_over_a_fullscreen_window_keeps_the_shell_up_while_it_is_open() {
    let shell = start_shell();
    let output = focused_output();
    let window = Window::open("org.example.RigRaiseShade");
    window.set_fullscreen("fullscreen", 2);
    wait_for_layers(&output, BACKGROUND, BOTTOM, Duration::from_secs(5));
    ipc_void(&["shell", "shade", "quickSettings"]);
    wait_for_layers(&output, OVERLAY, OVERLAY, Duration::from_secs(5));
    wait_for("the shade's window", Duration::from_secs(5), || {
        level(&output, SHADE).is_some()
    });
    // Long after the shell's way up: it is still up under the open shade.
    sleep(DURATION * 4);
    assert_eq!(level(&output, SHADE), Some(OVERLAY), "the shade is open");
    assert_eq!(
        level(&output, WALLPAPER),
        Some(OVERLAY),
        "the desktop stays up"
    );
    assert_eq!(level(&output, FRAME), Some(OVERLAY), "the frame stays up");
    // Closed: the shade goes first, then the shell, and the frame waits in the Bottom layer again.
    ipc_void(&["shell", "close"]);
    wait_for("the shade gone", Duration::from_secs(5), || {
        level(&output, SHADE).is_none()
    });
    wait_for_layers(&output, BACKGROUND, BOTTOM, Duration::from_secs(5));
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

// A maximized window (mode 1) leaves the frame over it, in the Top layer.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_maximized_window_leaves_the_frame_in_the_top_layer() {
    let _shell = start_shell();
    let output = focused_output();
    let window = Window::open("org.example.RigRaiseMaximized");
    window.set_fullscreen("maximized", 1);
    sleep(DURATION * 2);
    assert_eq!(level(&output, FRAME), Some(TOP));
    assert_eq!(level(&output, WALLPAPER), Some(BACKGROUND));
    // Fullscreen after all: the Bottom layer; back to maximized: the Top layer again.
    window.set_fullscreen("fullscreen", 2);
    wait_for_layers(&output, BACKGROUND, BOTTOM, Duration::from_secs(5));
    window.set_fullscreen("maximized", 1);
    wait_for_layers(&output, BACKGROUND, TOP, Duration::from_secs(5));
}
