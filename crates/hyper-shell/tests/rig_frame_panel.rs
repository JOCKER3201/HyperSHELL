// hyper-shell, no QML counterpart: rig tests of the frame and the panel on every output of the rig (1280x720 at
// scale 1 and 1920x1080 at scale 1.5): the frame's and the exclusions' layer surfaces, the reserved area, the band's
// colour, the frame's layer while all apps is open and while the shell is home, the keyboard's inset lying over the
// bottom band, and the panel's clock at the start of the band with the date right of it on outputs larger than 10 inches
// or of unknown size (the owner's decision of 2026-12-30, docs/SHELL.md); the owner's newest changes (docs/NEXT-PORT.md
// section 6): the strip along the top edge only over a fullscreen window on a touch screen, a phone-sized output's
// monocle layout without gaps (the embed contract's per-output overrides, 1.6; also after a reload of HyperWM's
// configuration), its band for the gesture handle and its rounded cutout corners, and the panel's tray gone while the
// shade is open.
//
// Expected geometry comes from hyper-shell-logic's `density` and `profile` (the verified port of the QML's JS) with
// the outputs as `hyperctl monitors -j` reports them and the default settings; colours from `baseline.js` (dark, seed
// #6750A4); the workspace rules from HyperWM's own answers (`hyperctl workspacerules -j`: HyperWM's
// crates/compositor/src/ipc/s1/commands.rs). The shell runs with
// `HYPER_SHELL_INPUT` naming its devices and `HYPER_SHELL_DISPLAYS` a diagonal where a test needs one, so its profile
// does not depend on the rig's devices. Fullscreen windows are `hypertk-toplevel` made fullscreen by HyperWM's classic
// dispatcher `fullscreen` (internal mode 2). The shell's windows are scene elements of the compositor the shell runs
// in, read from its `debug layers` listing (tests/common's `layers`): level 2 is the Panel layer, level 3 the Raised
// layer over fullscreen windows.
//
// Owner: shell-surfaces; next-frame-dock in fleet 3 (docs/NEXT-PORT.md).

mod common;
mod dialogs_support;

use std::process::{Child, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use hyper_shell_logic::core::density::{self, Input};
use hyper_shell_logic::core::profile::{self, Bands, Edge, Inputs};
use hyper_shell_logic::core::window_decoration as decoration;
use serde_json::Value;

use dialogs_support::fake_services;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The same for hyper-shell-logic.
const DESK: Inputs = Inputs {
    touch: false,
    pointer: true,
    keyboard: true,
    tablet_mode: false,
};
/// A touchscreen and nothing else.
const TOUCH_INPUT: &str =
    r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;
const TOUCH: Inputs = Inputs {
    touch: true,
    pointer: false,
    keyboard: false,
    tablet_mode: false,
};
/// The phone-sized diagonal the tests give the first output (`HYPER_SHELL_DISPLAYS`), inches.
const PHONE_DIAGONAL: f64 = 6.5;

/// A monitor as `hyperctl monitors -j` reports it.
#[derive(Clone, Debug)]
struct Monitor {
    name: String,
    width: f64,
    height: f64,
    physical_width: f64,
    physical_height: f64,
    scale: f64,
}

impl Monitor {
    fn logical(&self) -> (f64, f64) {
        (self.width / self.scale, self.height / self.scale)
    }
}

/// The rig's monitors (`hyperctl monitors -j`).
fn monitors() -> Vec<Monitor> {
    common::monitors()
        .iter()
        .map(|m| Monitor {
            name: m["name"].as_str().unwrap_or_default().to_owned(),
            width: m["width"].as_f64().unwrap_or(0.0),
            height: m["height"].as_f64().unwrap_or(0.0),
            physical_width: m["physicalWidth"].as_f64().unwrap_or(0.0),
            physical_height: m["physicalHeight"].as_f64().unwrap_or(0.0),
            scale: m["scale"].as_f64().unwrap_or(1.0),
        })
        .collect()
}

/// What ScreenProfile.qml computes for a monitor with the default settings and `DESK`.
#[derive(Clone, Copy, Debug)]
struct Layout {
    top: f64,
    bottom: f64,
    left: f64,
    right: f64,
    dock_edge: Edge,
    dock_thickness: f64,
    px_per_dp: f64,
    scale: f64,
}

impl Layout {
    fn of(monitor: &Monitor) -> Layout {
        Layout::with(monitor, &DESK, 0.0).0
    }

    /// The layout with the inputs given and a diagonal (0: the monitor's own), and the profile it comes from.
    fn with(monitor: &Monitor, inputs: &Inputs, diagonal: f64) -> (Layout, profile::Profile) {
        let (width, height) = monitor.logical();
        let metrics = density::measure(&Input {
            mode_width: Some(monitor.width),
            mode_height: Some(monitor.height),
            mm_width: Some(monitor.physical_width),
            mm_height: Some(monitor.physical_height),
            logical_width: width,
            logical_height: height,
            scale: Some(monitor.scale),
            diagonal: Some(diagonal),
            user_scale: Some(1.0),
        });
        let layout = profile::profile(&metrics, inputs);
        // frameThickness: snap(layout.frameThickness × Settings.frameScale (1), metrics.scale).
        let frame = profile::snap(layout.frame_thickness, metrics.scale);
        (
            Layout {
                top: frame.max(layout.panel_height),
                // ScreenProfile.bottomBand: the frame's, or the gesture handle's band on a screen with no frame.
                bottom: profile::bottom_band(
                    frame,
                    layout.touch_first,
                    layout.navigation_bar_height,
                ),
                left: frame,
                right: frame,
                dock_edge: profile::dock_edge(width, height, None),
                dock_thickness: profile::dock_strip_thickness(layout.dock_thickness, frame),
                px_per_dp: metrics.px_per_dp,
                scale: metrics.scale,
            },
            layout,
        )
    }

    fn bands(&self) -> Bands {
        Bands {
            top: self.top,
            bottom: self.bottom,
            left: self.left,
            right: self.right,
        }
    }

    /// `dp(value)`.
    fn dp(&self, value: f64) -> f64 {
        profile::snap(value * self.px_per_dp, self.scale)
    }

    /// ScreenShell's exclusion sizes (left, top, right, bottom) as HyperWM reserves them: `ceil` of each. The keyboard
    /// lies over the bottom band (`profile::bottom_inset`: the higher of the two), a bottom dock gives way to it.
    fn reserved(&self, keyboard_inset: f64) -> [i32; 4] {
        let dock = |edge: Edge| {
            if self.dock_edge == edge {
                self.dock_thickness
            } else {
                0.0
            }
        };
        let gives_way = profile::dock_gives_way(self.dock_edge, Some(keyboard_inset));
        let bottom = profile::bottom_inset(&self.bands(), Some(keyboard_inset))
            + if gives_way { 0.0 } else { dock(Edge::Bottom) };
        [
            self.left.ceil() as i32,
            self.top.ceil() as i32,
            (self.right + dock(Edge::Right)).ceil() as i32,
            bottom.ceil() as i32,
        ]
    }
}

/// A `#rrggbb` role of the baseline, dark.
fn baseline_dark(role: &str) -> [u8; 3] {
    let hex = baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, colours)| colours[0])
        .expect("a baseline role");
    let value = u32::from_str_radix(&hex[1..], 16).expect("a hex colour");
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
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

/// The frame's layer surfaces of an output.
fn frames_of(output: &str) -> Vec<common::LayerInfo> {
    common::layers()
        .into_iter()
        .filter(|layer| layer.output == output && layer.namespace == "hyper-shell:frame")
        .collect()
}

/// A pixel of a screenshot.
fn pixel(shot: &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 3] {
    let (width, _, data) = shot;
    let i = ((y * width + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
}

fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0)
}

fn start() -> common::RunningShell {
    common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30))
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn frame_and_exclusions_on_every_output() {
    let _shell = start();
    let monitors = monitors();
    assert_eq!(monitors.len(), 2, "the rig's two outputs");
    for monitor in &monitors {
        let layout = Layout::of(monitor);
        let (width, height) = monitor.logical();
        assert!(
            wait_for(Duration::from_secs(10), || frames_of(&monitor.name).len()
                == 1),
            "{}: one hyper-shell:frame",
            monitor.name
        );
        let frame = &frames_of(&monitor.name)[0];
        assert_eq!(
            frame.level, 2,
            "{}: the frame on the top layer",
            monitor.name
        );
        assert_eq!(
            (frame.w, frame.h),
            (width.round() as i32, height.round() as i32),
            "{}: the frame covers the output",
            monitor.name
        );
        let exclusions = || {
            common::layers()
                .into_iter()
                .filter(|l| {
                    l.output == monitor.name && l.namespace == "hyper-shell:frame-exclusion"
                })
                .count()
        };
        assert!(
            wait_for(Duration::from_secs(10), || exclusions() == 4),
            "{}: four exclusions, found {}",
            monitor.name,
            exclusions()
        );
        // The bands plus the dock's thickness on its edge.
        let expected = layout.reserved(0.0);
        assert!(
            wait_for(Duration::from_secs(10), || common::reserved(&monitor.name)
                == expected),
            "{}: reserved {:?}, expected {expected:?} ({layout:?})",
            monitor.name,
            common::reserved(&monitor.name)
        );
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn band_pixels_are_surface_container() {
    let _shell = start();
    let band = baseline_dark("surfaceContainer");
    assert_eq!(band, [0x21, 0x1f, 0x24]);
    for monitor in monitors() {
        let layout = Layout::of(&monitor);
        assert!(wait_for(Duration::from_secs(10), || frames_of(
            &monitor.name
        )
        .len()
            == 1));
        // Let the theme and the first frames settle.
        sleep(Duration::from_millis(500));
        let shot = common::screenshot(&monitor.name);
        let s = monitor.scale;
        let (width, height) = monitor.logical();
        // The middle of the left band, halfway down; the middle of the top band, a quarter across (right of the clock
        // and the date; no notification icons here).
        for (x, y) in [
            (layout.left / 2.0, height / 2.0),
            (width / 4.0, layout.top / 2.0),
        ] {
            let at = pixel(&shot, (x * s) as u32, (y * s) as u32);
            assert!(
                distance(at, band) <= 2,
                "{}: band pixel at ({x}, {y}) is {at:?}, expected {band:?}",
                monitor.name
            );
        }
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn all_apps_and_home_leave_the_frame_over_the_windows() {
    let _shell = start();
    let monitors = monitors();
    let level = |output: &str| frames_of(output).first().map(|f| f.level);
    for monitor in &monitors {
        assert!(wait_for(Duration::from_secs(10), || level(&monitor.name) == Some(2)));
    }
    // `drawer` opens all apps on the focused screen; over windows that are not fullscreen all apps raises nothing (the
    // owner's notes, entry 1): the frame draws all apps' surface where it is, on the Panel layer, over the windows.
    let focused = dialogs_support::focused_monitor().name;
    let drawer_open = |screen: &str| {
        let (_, state) = common::ipc(&["appdrawer", "state"]);
        serde_json::from_str::<Value>(state.trim())
            .is_ok_and(|state| state["screens"][screen]["state"] == "open")
    };
    assert_eq!(common::ipc(&["shell", "drawer"]).0, 0);
    assert!(wait_for(Duration::from_secs(10), || drawer_open(&focused)));
    for monitor in &monitors {
        assert_eq!(
            level(&monitor.name),
            Some(2),
            "{}: the frame stays on the Panel layer with all apps open over normal windows",
            monitor.name
        );
    }
    assert_eq!(common::ipc(&["shell", "close"]).0, 0);
    assert!(wait_for(Duration::from_secs(10), || !drawer_open(&focused)));
    // Over a fullscreen window all apps brings the shell up first: the frame goes to the Raised layer (over
    // fullscreen windows, level 3) on that screen while all apps is open, and back under the window after.
    let window = Window::open("org.example.RigFrameRaise");
    let screen = window
        .client()
        .and_then(|client| {
            let id = client["monitor"].as_i64()?;
            common::monitors()
                .into_iter()
                .find(|monitor| monitor["id"].as_i64() == Some(id))?
                .get("name")?
                .as_str()
                .map(str::to_owned)
        })
        .expect("the window's monitor");
    // Covered by the fullscreen window, the frame waits under it on the Desktop layer (level 0; raise.js's "bottom"
    // while covered, `raise::frame_layer`).
    window.fullscreen("fullscreen", "set", 2);
    assert!(
        wait_for(Duration::from_secs(10), || level(&screen) == Some(0)),
        "{screen}: the frame under the fullscreen window (layers {:?})",
        common::layers()
    );
    assert_eq!(common::ipc(&["shell", "drawer"]).0, 0);
    assert!(wait_for(Duration::from_secs(10), || drawer_open(&screen)));
    assert!(
        wait_for(Duration::from_secs(10), || level(&screen) == Some(3)),
        "{screen}: the frame on the Raised layer while all apps is open over the fullscreen window (layers {:?})",
        common::layers()
    );
    for monitor in monitors.iter().filter(|monitor| monitor.name != screen) {
        assert_eq!(
            level(&monitor.name),
            Some(2),
            "{}: not raised",
            monitor.name
        );
    }
    assert_eq!(common::ipc(&["shell", "close"]).0, 0);
    assert!(
        wait_for(Duration::from_secs(10), || level(&screen) == Some(0)),
        "{screen}: the frame back under the fullscreen window once all apps has closed"
    );
    window.fullscreen("fullscreen", "unset", 0);
    assert!(
        wait_for(Duration::from_secs(10), || level(&screen) == Some(2)),
        "{screen}: the frame back on the Panel layer once the window left fullscreen"
    );
    // Home (`shell toggleHome`, the dock's home button) is HyperWM's: it hides the windows and raises nothing
    // (docs/SHELL.md section 36): the frame stays on the Panel layer, and with the second toggle too.
    assert_eq!(common::ipc(&["shell", "toggleHome"]).0, 0);
    sleep(Duration::from_millis(600));
    assert_eq!(
        level(&focused),
        Some(2),
        "{focused}: the frame stays on the Panel layer at home"
    );
    assert_eq!(common::ipc(&["shell", "toggleHome"]).0, 0);
    for monitor in &monitors {
        assert!(
            wait_for(Duration::from_secs(10), || level(&monitor.name) == Some(2)),
            "{}: back on the Panel layer",
            monitor.name
        );
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn frame_inset_grows_the_bottom_reservation() {
    let _shell = common::start_shell(
        &[("HYPER_SHELL_INPUT", INPUT), ("HYPER_SHELL_DEV", "1")],
        Duration::from_secs(30),
    );
    for monitor in monitors() {
        let layout = Layout::of(&monitor);
        let before = layout.reserved(0.0);
        assert!(wait_for(Duration::from_secs(10), || common::reserved(
            &monitor.name
        ) == before));
        let (code, answer) = common::ipc(&["frame", "inset", &monitor.name, "200"]);
        assert_eq!(code, 0);
        assert!(
            answer.contains(&format!("\"{}\":200", monitor.name)),
            "{answer}"
        );
        let after = layout.reserved(200.0);
        // The rig's outputs are landscape: the dock is on the right, and the keyboard (200) lies over the bottom band:
        // the bottom reservation is the keyboard's.
        assert_eq!(layout.dock_edge, Edge::Right);
        assert!(layout.bottom < 200.0);
        assert_eq!(after[3], 200);
        assert!(
            wait_for(Duration::from_secs(10), || common::reserved(&monitor.name)
                == after),
            "{}: reserved {:?}, expected {after:?}",
            monitor.name,
            common::reserved(&monitor.name)
        );
        assert_eq!(common::ipc(&["frame", "inset", &monitor.name, "0"]).0, 0);
        assert!(wait_for(Duration::from_secs(10), || common::reserved(
            &monitor.name
        ) == before));
    }
}

/// The ink of the panel in an output's top band: per device column, whether a pixel of the band (rows above
/// `top` logical px) differs from the band's colour by more than 24, and whether one is the text's colour (onSurface).
fn band_ink(shot: &(u32, u32, Vec<u8>), scale: f64, top: f64) -> Vec<(bool, bool)> {
    let band = baseline_dark("surfaceContainer");
    let text = baseline_dark("onSurface");
    let rows = (top * scale) as u32;
    (0..shot.0)
        .map(|x| {
            let (mut ink, mut strong) = (false, false);
            for y in 0..rows {
                let at = pixel(shot, x, y);
                if distance(at, band) > 24 {
                    ink = true;
                    strong |= distance(at, text) <= 24;
                }
            }
            (ink, strong)
        })
        .collect()
}

/// The runs of ink columns (first, last device column) from `from` on, runs closer than `join` device px joined.
fn ink_runs(ink: &[(bool, bool)], from: usize, join: f64) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (x, &(on, _)) in ink.iter().enumerate().skip(from) {
        if !on {
            continue;
        }
        match runs.last_mut() {
            Some(run) if (x - run.1) as f64 <= join => run.1 = x,
            _ => runs.push((x, x)),
        }
    }
    runs
}

/// The panel's start inset, logical px (`Panel::start_inset`).
const START_INSET: f64 = 5.0;

/// The clock's and the date's ink in an output's top band, in logical px: the clock's (left, right) and the date's
/// (left, right) if any ink stands right of the clock before the end group's part of the band (its last quarter).
/// Nothing else stands in the band's start half here (no notifications). Columns closer than dp(4) belong to the same
/// text: the clock's glyphs stand closer, the date a gap of dp(6) plus the side bearings away.
fn clock_and_date(monitor: &Monitor, layout: &Layout) -> ((f64, f64), Option<(f64, f64)>) {
    let shot = common::screenshot(&monitor.name);
    let s = monitor.scale;
    let ink = band_ink(&shot, s, layout.top);
    let width = shot.0 as usize;
    let first = ink[..width / 2]
        .iter()
        .position(|&(on, _)| on)
        .unwrap_or_else(|| panic!("{}: no clock in the top band's start half", monitor.name));
    let runs = ink_runs(&ink[..width * 3 / 4], first, layout.dp(4.0) * s);
    let clock = runs[0];
    assert!(
        ink[clock.0..=clock.1].iter().any(|&(_, strong)| strong),
        "{}: no pixel of the clock in onSurface",
        monitor.name
    );
    let to_logical = |(a, b): (usize, usize)| (a as f64 / s, (b + 1) as f64 / s);
    (to_logical(clock), runs.get(1).copied().map(to_logical))
}

// The panel's clock stands first at the start inset, as Panel.qml puts it (the owner's decision of 2026-12-30,
// docs/SHELL.md, after the centred clock of 2026-12-28); the date stands right of it on an output larger than 10 inches
// or of unknown physical size (the rig's headless outputs report none), and not on a phone-sized one.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_clock_stands_at_the_start_and_the_date_right_of_it_on_large_outputs() {
    let check = |phone: Option<&str>| {
        for monitor in monitors() {
            assert_eq!(
                monitor.physical_width, 0.0,
                "{}: the rig's outputs report no physical size",
                monitor.name
            );
            let phone_sized = phone == Some(monitor.name.as_str());
            let diagonal = if phone_sized { PHONE_DIAGONAL } else { 0.0 };
            let layout = Layout::with(&monitor, &DESK, diagonal).0;
            assert!(wait_for(Duration::from_secs(10), || frames_of(
                &monitor.name
            )
            .len()
                == 1));
            sleep(Duration::from_millis(500));
            let ((left, right), date) = clock_and_date(&monitor, &layout);
            // "HH:mm" in dp(14): narrower than four em.
            assert!(
                right - left < layout.dp(14.0) * 4.0,
                "{}: the clock's ink {left}..{right}",
                monitor.name
            );
            // At the start inset (5 px): the ink starts there, give or take the first glyph's side bearing.
            assert!(
                left >= START_INSET - 1.0 && left <= START_INSET + layout.dp(4.0),
                "{} (phone-sized: {phone_sized}): the clock's ink {left}..{right}, the start inset {START_INSET}",
                monitor.name
            );
            if phone_sized {
                assert_eq!(
                    date, None,
                    "{}: a phone-sized output shows no date",
                    monitor.name
                );
            } else {
                let (date_left, date_right) = date.unwrap_or_else(|| {
                    panic!(
                        "{}: no date right of the clock ({left}..{right})",
                        monitor.name
                    )
                });
                // A gap of dp(6) right of the clock (plus the side bearings), and wider than the clock.
                let gap = date_left - right;
                assert!(
                    gap >= layout.dp(4.0) && gap <= layout.dp(6.0) + layout.dp(4.0),
                    "{}: the date's ink starts {gap} right of the clock's",
                    monitor.name
                );
                assert!(
                    date_right - date_left > right - left,
                    "{}: the date's ink {date_left}..{date_right}",
                    monitor.name
                );
            }
        }
    };
    {
        let _shell = start();
        check(None);
    }
    // The first output phone-sized: no date there, the date still on the other.
    let phone = hypertk_xtask::rig::output_name(0);
    let displays = phone_displays(&phone);
    let _shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DISPLAYS", &displays),
        ],
        Duration::from_secs(30),
    );
    check(Some(&phone));
}

/// `hyperctl ARGS` in the rig: its stdout.
fn hyperctl(args: &[&str]) -> String {
    common::hyperctl(args)
}

/// `hyperctl -j ARGS` as JSON.
fn hyperctl_json(args: &[&str]) -> Value {
    let mut all = vec!["-j"];
    all.extend_from_slice(args);
    let text = hyperctl(&all);
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("hyperctl {args:?}: {error}: {text}"))
}

/// An integer option of HyperWM (`hyperctl -j getoption NAME`'s `int`; -1 when it cannot be read).
fn option_int(name: &str) -> f64 {
    decoration::integer(&hyperctl(&["-j", "getoption", name]))
}

/// What the shell logged while it could not read HyperWM's decoration options (before the embed contract's
/// Host::option, 1.6); it must not appear any more.
const OPTIONS_UNKNOWN: &str = "stay unknown (-1)";

/// The variables of the rig a Wayland client needs.
fn client_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    crate::common::passed_env()
        .into_iter()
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

/// A fixture window (`hypertk-toplevel`), killed by its PID on drop.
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
    /// A `hypertk-toplevel` of app id `class`, waited for until HyperWM lists it.
    fn open(class: &str) -> Window {
        let child = crate::common::rig_command(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", class, "--title", class, "--color", "3060c0"])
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
        assert!(
            wait_for(Duration::from_secs(20), || window.client().is_some()),
            "{class} mapped"
        );
        window
    }

    /// The window as `hyperctl clients -j` lists it.
    fn client(&self) -> Option<Value> {
        hyperctl_json(&["clients"])
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|client| client["class"].as_str() == Some(self.class.as_str()))
    }

    /// HyperWM's internal fullscreen mode of the window (0 none, 1 maximized, 2 fullscreen).
    fn fullscreen_mode(&self) -> i64 {
        self.client()
            .and_then(|client| client["fullscreen"].as_i64())
            .unwrap_or(-1)
    }

    /// `fullscreen MODE ACTION` on this window, waited for until HyperWM reports `expected`.
    fn fullscreen(&self, mode: &str, action: &str, expected: i64) {
        common::dispatch(
            "fullscreen",
            &format!("{mode} {action},class:^{}$", self.class),
        );
        assert!(
            wait_for(Duration::from_secs(10), || self.fullscreen_mode()
                == expected),
            "{} in fullscreen mode {expected} (is {})",
            self.class,
            self.fullscreen_mode()
        );
    }
}

/// `HYPER_SHELL_DISPLAYS` giving `output` the phone-sized diagonal.
fn phone_displays(output: &str) -> String {
    format!(r#"{{"{output}": {{"diagonal": {PHONE_DIAGONAL}}}}}"#)
}

/// A client's box as `hyperctl clients -j` lists it: (x, y, width, height), logical px in the global layout.
fn client_box(client: &Value) -> [f64; 4] {
    let pair = |key: &str| {
        let values = client[key].as_array().cloned().unwrap_or_default();
        let at = |i: usize| values.get(i).and_then(Value::as_f64).unwrap_or(f64::NAN);
        (at(0), at(1))
    };
    let ((x, y), (width, height)) = (pair("at"), pair("size"));
    [x, y, width, height]
}

/// An output's working area (its box less HyperWM's reserved area), logical px in the global layout.
fn working_area(output: &str) -> [f64; 4] {
    let monitor = common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"].as_str() == Some(output))
        .unwrap_or_else(|| panic!("no monitor {output}"));
    let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
    let scale = number("scale");
    let [left, top, right, bottom] = common::reserved(output).map(f64::from);
    [
        number("x") + left,
        number("y") + top,
        (number("width") / scale).round() - left - right,
        (number("height") / scale).round() - top - bottom,
    ]
}

/// The largest distance between the edges of a window's box and the area's.
fn edge_distance(window: [f64; 4], area: [f64; 4]) -> f64 {
    [
        (window[0] - area[0]).abs(),
        (window[1] - area[1]).abs(),
        (window[0] + window[2] - area[0] - area[2]).abs(),
        (window[1] + window[3] - area[1] - area[3]).abs(),
    ]
    .into_iter()
    .fold(0.0, f64::max)
}

// A phone-sized output (7 inches and less) gets the compositor's monocle layout and no gaps
// (Modules/Frame/SmallScreenLayout.qml): inside HyperWM the shell sets them through the embed contract's per-output
// overrides (Host::set_output_overrides, 1.6), at the start and again after a reload of HyperWM's configuration. A
// window on it fills its working area (up to HyperWM's border around it); a window on the other output keeps the outer
// gaps. The shell no longer logs that the phone layout is not applied.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_phone_sized_output_gets_the_monocle_layout_without_gaps() {
    const NOT_APPLIED: &str = "phone layout is not applied";
    let phone = hypertk_xtask::rig::output_name(0);
    let other = hypertk_xtask::rig::output_name(1);
    let displays = phone_displays(&phone);
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", TOUCH_INPUT),
            ("HYPER_SHELL_DISPLAYS", &displays),
        ],
        Duration::from_secs(60),
    );
    let border = option_int("general:border_size");
    let gaps_out = decoration::gaps_out(&hyperctl(&["-j", "getoption", "general:gaps_out"]));
    assert!(border >= 0.0, "HyperWM's general:border_size reads");
    // The outer gaps must stand out from the border for the two layouts to be told apart.
    assert!(
        gaps_out > border + 2.0,
        "HyperWM's general:gaps_out ({gaps_out}) is wider than its border ({border}) + 2"
    );
    let on_phone = Window::open("phone-monocle");
    let on_other = Window::open("phone-monocle-other");
    for (window, output) in [(&on_phone, &phone), (&on_other, &other)] {
        let address = window
            .client()
            .and_then(|client| client["address"].as_str().map(str::to_owned));
        let address = address.expect("the window's address");
        common::dispatch("movewindow", &format!("mon:{output},address:{address}"));
    }
    let monitor_id = |output: &str| {
        common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(output))
            .and_then(|monitor| monitor["id"].as_i64())
    };
    let check = |when: &str| {
        // The window on the phone-sized output fills its working area: no gap, whatever the border takes.
        let fills = wait_for(Duration::from_secs(10), || {
            on_phone.client().is_some_and(|client| {
                client["monitor"].as_i64() == monitor_id(&phone)
                    && edge_distance(client_box(&client), working_area(&phone)) <= border + 1.0
            })
        });
        assert!(
            fills,
            "{when}: the window on {phone} fills its working area {:?} (border {border}): {:?}\n{}",
            working_area(&phone),
            on_phone.client().map(|client| client_box(&client)),
            shell.log_text()
        );
        // The window on the other output keeps HyperWM's outer gaps.
        let gapped = wait_for(Duration::from_secs(10), || {
            on_other.client().is_some_and(|client| {
                client["monitor"].as_i64() == monitor_id(&other)
                    && edge_distance(client_box(&client), working_area(&other)) >= gaps_out - 1.0
            })
        });
        assert!(
            gapped,
            "{when}: the window on {other} keeps the outer gaps ({gaps_out}) in {:?}: {:?}",
            working_area(&other),
            on_other.client().map(|client| client_box(&client))
        );
        assert!(
            !shell.log_text().contains(NOT_APPLIED),
            "{when}: the shell logs that the phone layout is not applied\n{}",
            shell.log_text()
        );
    };
    check("at start");
    assert_eq!(hyperctl(&["reload"]).trim(), "ok");
    // Long enough for the reload to have reached the shell.
    sleep(Duration::from_secs(1));
    check("after hyperctl reload");
}

// A phone-sized output with a touchscreen has no frame at the sides and the gesture handle's band at the bottom
// (profile.js bottomBand: NAVIGATION_BAR_DP); the cutout's corners are rounded all the same, at least at the frame's
// own radius where HyperWM does not round the windows (profile.js cutoutCornerRadius).
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_phone_sized_output_has_the_handles_band_and_rounded_cutout_corners() {
    let displays = phone_displays(&hypertk_xtask::rig::output_name(0));
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", TOUCH_INPUT),
            ("HYPER_SHELL_DISPLAYS", &displays),
        ],
        Duration::from_secs(60),
    );
    let monitor = monitors()[0].clone();
    let (layout, profile_of) = Layout::with(&monitor, &TOUCH, PHONE_DIAGONAL);
    assert!(profile::phone_sized(PHONE_DIAGONAL));
    assert_eq!(layout.left, 0.0, "no frame at the sides");
    assert!(profile_of.touch_first);
    assert_eq!(
        layout.bottom, profile_of.navigation_bar_height,
        "the handle's band"
    );
    assert!(layout.bottom > 0.0);
    // The band and the dock (on the right of a landscape output) as HyperWM reserves them.
    let expected = layout.reserved(0.0);
    assert!(
        wait_for(Duration::from_secs(10), || common::reserved(&monitor.name)
            == expected),
        "{}: reserved {:?}, expected {expected:?} ({layout:?})\n{}",
        monitor.name,
        common::reserved(&monitor.name),
        shell.log_text()
    );
    // The cutout's top-left corner: ScreenProfile.frameRadius, Profile.cutoutRadius of the work area, from HyperWM's
    // decoration:rounding and general:border_size, which the embedded shell reads through the embed contract's
    // Host::option (1.6), and no outer gaps on a phone-sized output (its monocle layout has none). The radius with
    // HyperWM's global gaps is told apart below by a point inside the expected arc.
    assert!(
        !shell.log_text().contains(OPTIONS_UNKNOWN),
        "the shell reads HyperWM's decoration options\n{}",
        shell.log_text()
    );
    let (width, height) = monitor.logical();
    let area = profile::work_area(
        width,
        height,
        &layout.bands(),
        layout.dock_edge,
        layout.dock_thickness,
        None,
    );
    let (rounding, border) = (
        option_int("decoration:rounding"),
        option_int("general:border_size"),
    );
    assert!(
        rounding >= 0.0 && border >= 0.0,
        "HyperWM's decoration options read: rounding {rounding}, border {border}"
    );
    let decoration_radius = decoration::cutout_radius(rounding, border, 0.0).trunc();
    let frame_radius =
        profile::cutout_corner_radius(decoration_radius, profile_of.frame_radius, layout.scale);
    let radius = profile::cutout_radius(frame_radius, &area);
    assert!(radius >= 6.0, "a rounded corner ({radius})");
    sleep(Duration::from_millis(800));
    let shot = common::screenshot(&monitor.name);
    let band = baseline_dark("surfaceContainer");
    let s = monitor.scale;
    let at = |x: f64, y: f64| pixel(&shot, (x * s) as u32, (y * s) as u32);
    // Just inside the square corner, outside the arc: the band's surface.
    let corner = at(area.x + radius * 0.15, area.y + radius * 0.15);
    assert!(
        distance(corner, band) <= 3,
        "{}: the corner at ({}, {}) is {corner:?}, the band {band:?} (radius {radius})",
        monitor.name,
        area.x + radius * 0.15,
        area.y + radius * 0.15
    );
    // The cutout's middle is not the band (so the comparison above tells the two apart).
    let middle = at(area.x + area.width / 2.0, area.y + area.height / 2.0);
    assert!(
        distance(middle, band) > 6,
        "the cutout shows the wallpaper: {middle:?}"
    );
    // The bottom-left corner, above the handle's band, is rounded too.
    let bottom = at(area.x + radius * 0.15, area.y + area.height - radius * 0.15);
    assert!(distance(bottom, band) <= 3, "the bottom corner {bottom:?}");
    // On the diagonal, a point (t, t) from the corner lies outside an arc of radius r while t < r (1 - 1/sqrt 2), about
    // 0.29 r. At t = 0.5 r it is inside the expected arc (the cutout), and outside the arc HyperWM's global gaps would
    // give whenever that radius is at least 1.75 times larger: then the corners were cut for the gaps the phone
    // layout takes away.
    let global_gaps = decoration::gaps_out(&hyperctl(&["-j", "getoption", "general:gaps_out"]));
    let with_gaps = profile::cutout_radius(
        profile::cutout_corner_radius(
            decoration::cutout_radius(rounding, border, global_gaps).trunc(),
            profile_of.frame_radius,
            layout.scale,
        ),
        &area,
    );
    if with_gaps >= radius * 1.75 {
        let inner = at(area.x + radius * 0.5, area.y + radius * 0.5);
        assert!(
            distance(inner, band) > 6,
            "{}: the point ({}, {}) inside the expected arc (radius {radius}) is the band's {inner:?}: the corner is \
             cut with HyperWM's global gaps {global_gaps} (radius {with_gaps}), not without gaps",
            monitor.name,
            area.x + radius * 0.5,
            area.y + radius * 0.5
        );
    } else {
        eprintln!(
            "{}: HyperWM's global gaps ({global_gaps}) give radius {with_gaps}, too close to {radius} to tell apart",
            monitor.name
        );
    }
}

// The panel's tray (a fake StatusNotifierItem on the rig's bus) fades out as the shade comes in and is gone once it is
// all the way open (shadeLayout.js trayAlpha), and comes back once it has closed.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_panels_tray_is_gone_while_the_shade_is_open() {
    let shell = start();
    let name = format!("org.kde.StatusNotifierItem-{}-7", std::process::id());
    // A solid magenta pixmap (ARGB, network byte order).
    let item = fake_services::tray_item(&name, [255, 255, 0, 255]);
    assert!(
        fake_services::register_tray_item(&item, &name, Duration::from_secs(15)),
        "the shell's watcher took the item:\n{}",
        shell.log_text()
    );
    let monitor = dialogs_support::focused_monitor();
    let top = Layout::of(&Monitor {
        name: monitor.name.clone(),
        width: monitor.width,
        height: monitor.height,
        physical_width: monitor.physical_width,
        physical_height: monitor.physical_height,
        scale: monitor.scale,
    })
    .top;
    // Magenta pixels in the end half of the top band (the tray stands at the start of the end group), and pixels on
    // the way between magenta and the band's colour (a faded icon).
    let band = baseline_dark("surfaceContainer");
    let count = || {
        let (width, _, pixels) = common::screenshot(&monitor.name);
        let rows = (top * monitor.scale).floor() as u32;
        let (mut full, mut faded) = (0, 0);
        for y in 0..rows {
            for x in width / 2..width {
                let i = ((y * width + x) * 4) as usize;
                let (r, g, b) = (pixels[i], pixels[i + 1], pixels[i + 2]);
                if r > 230 && g < 40 && b > 230 {
                    full += 1;
                } else if r > band[0].saturating_add(40)
                    && b > band[2].saturating_add(40)
                    && g < r / 2
                {
                    faded += 1;
                }
            }
        }
        (full, faded)
    };
    assert!(
        wait_for(Duration::from_secs(10), || count().0 >= 25),
        "{}: the tray's icon in the panel with the shade closed:\n{}",
        monitor.name,
        shell.log_text()
    );
    // Open the shade on this output; screenshots on the way may catch the icon faded.
    assert_eq!(
        common::ipc(&["shade", "openOn", &monitor.name, "notifications"]).0,
        0
    );
    let mut caught_faded = false;
    let gone = wait_for(Duration::from_secs(10), || {
        let (full, faded) = count();
        caught_faded |= full == 0 && faded > 0;
        full == 0 && faded == 0
    });
    assert!(
        gone,
        "{}: the tray's icon gone from the panel with the shade open (faded on the way: {caught_faded}):\n{}",
        monitor.name,
        shell.log_text()
    );
    assert_eq!(common::ipc(&["shade", "close"]).0, 0);
    assert!(
        wait_for(Duration::from_secs(10), || count().0 >= 25),
        "{}: the tray's icon back once the shade has closed",
        monitor.name
    );
}
