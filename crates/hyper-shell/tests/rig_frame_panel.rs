// hyper-shell, no QML counterpart: rig tests of the frame and the panel on every output of the rig (1280x720 at
// scale 1 and 1920x1080 at scale 1.5): the frame's and the exclusions' layer surfaces, the reserved area, the band's
// colour, the frame's layer while all apps is open and while the shell is home, the keyboard's inset lying over the
// bottom band, and the panel's clock where the QML's layout puts it (docs/SHELL.md, "Tests"); the owner's newest
// changes (docs/NEXT-PORT.md section 6): the strip along the top edge only over a fullscreen window on a touch screen,
// a phone-sized output's workspace rule (monocle, no gaps; again after a reload of Hyprland's configuration), its
// band for the gesture handle and its rounded cutout corners, and the panel's tray gone while the shade is open.
//
// Expected geometry comes from hyper-shell-logic's `density` and `profile` (the verified port of the QML's JS) with
// the outputs as `hyprctl monitors -j` reports them and the default settings; colours from `baseline.js` (dark, seed
// #6750A4); the workspace rule from `profile::phone_workspace_rule` and Hyprland's own answers (`hyprctl
// workspacerules -j`, `hyprctl workspaces -j`: Hyprland 0.57.2's src/ipc/s1/Commands.cpp). The shell runs with
// `HYPER_SHELL_INPUT` naming its devices and `HYPER_SHELL_DISPLAYS` a diagonal where a test needs one, so its profile
// does not depend on the rig's devices. Fullscreen windows are `hypertk-toplevel` made fullscreen by Hyprland's Lua
// dispatcher `hl.dsp.window.fullscreen` (internal mode 2); the rig keeps new Top-layer surfaces under an existing
// fullscreen window as HyperDE's hyper-shell sessions do (the owner's notes, entry 3).
//
// Owner: shell-surfaces; next-frame-dock in fleet 3 (docs/NEXT-PORT.md).

mod common;
mod dialogs_support;

use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use hyper_shell_logic::core::density::{self, Input};
use hyper_shell_logic::core::hyprland_decoration as decoration;
use hyper_shell_logic::core::profile::{self, Bands, Edge, Inputs};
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
/// EdgePull.qml's namespace.
const EDGE_PULL: &str = "hyper-shell:edge-pull";

/// A monitor as `hyprctl monitors -j` reports it.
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

/// The rig's monitors (`hyprctl monitors -j`).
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
                dock_thickness: layout.dock_thickness,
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

    /// ScreenShell's exclusion sizes (left, top, right, bottom) as Hyprland reserves them: `ceil` of each. The keyboard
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
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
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
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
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
        // The middle of the left band, halfway down; the middle of the top band, halfway across (between the
        // panel's groups).
        for (x, y) in [
            (layout.left / 2.0, height / 2.0),
            (width / 2.0, layout.top / 2.0),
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
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn all_apps_leaves_the_frame_over_the_windows_and_home_raises_it() {
    let _shell = start();
    let monitors = monitors();
    let level = |output: &str| frames_of(output).first().map(|f| f.level);
    for monitor in &monitors {
        assert!(wait_for(Duration::from_secs(10), || level(&monitor.name) == Some(2)));
    }
    // `drawer` opens all apps on the focused screen; all apps no longer raises the shell (the owner's notes, entry 1):
    // the frame draws all apps' surface where it is, over the windows.
    let focused = dialogs_support::focused_monitor().name;
    assert_eq!(common::ipc(&["shell", "drawer"]).0, 0);
    assert!(wait_for(Duration::from_secs(10), || {
        let (_, state) = common::ipc(&["appdrawer", "state"]);
        serde_json::from_str::<Value>(state.trim())
            .is_ok_and(|state| state["screens"][&focused]["state"] == "open")
    }));
    for monitor in &monitors {
        assert_eq!(
            level(&monitor.name),
            Some(2),
            "{}: the frame stays on the top layer with all apps open",
            monitor.name
        );
    }
    assert_eq!(common::ipc(&["shell", "close"]).0, 0);
    // Home (`shell toggleHome`, the dock's home button): the frame goes over the desktop into the overlay layer, and
    // back with the second one.
    assert_eq!(common::ipc(&["shell", "toggleHome"]).0, 0);
    assert!(
        wait_for(Duration::from_secs(10), || level(&focused) == Some(3)),
        "{focused}: the frame in the overlay layer at home"
    );
    assert_eq!(common::ipc(&["shell", "toggleHome"]).0, 0);
    for monitor in &monitors {
        assert!(
            wait_for(Duration::from_secs(10), || level(&monitor.name) == Some(2)),
            "{}: back on the top layer",
            monitor.name
        );
    }
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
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

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn panel_clock_stands_at_the_start_inset() {
    let _shell = start();
    let band = baseline_dark("surfaceContainer");
    let text = baseline_dark("onSurface");
    for monitor in monitors() {
        let layout = Layout::of(&monitor);
        assert!(wait_for(Duration::from_secs(10), || frames_of(
            &monitor.name
        )
        .len()
            == 1));
        sleep(Duration::from_millis(500));
        let shot = common::screenshot(&monitor.name);
        let s = monitor.scale;
        let (width, _) = monitor.logical();
        // The clock's ink in the top band, in the start half (the panel's start group: x = startInset 5, centred
        // vertically, dp(14) medium text).
        let top = (layout.top * s) as u32;
        let half = (width / 2.0 * s) as u32;
        let mut ink = Vec::new();
        let mut strong = 0;
        for y in 0..top {
            for x in 0..half {
                let at = pixel(&shot, x, y);
                if distance(at, band) > 24 {
                    ink.push((x, y));
                    if distance(at, text) <= 24 {
                        strong += 1;
                    }
                }
            }
        }
        assert!(
            !ink.is_empty(),
            "{}: no clock in the top band",
            monitor.name
        );
        assert!(
            strong > 0,
            "{}: no pixel of the clock in onSurface",
            monitor.name
        );
        let left = ink.iter().map(|p| p.0).min().unwrap() as f64 / s;
        let right = ink.iter().map(|p| p.0).max().unwrap() as f64 / s;
        let (y0, y1) = (
            ink.iter().map(|p| p.1).min().unwrap() as f64 / s,
            ink.iter().map(|p| p.1).max().unwrap() as f64 / s,
        );
        // The first glyph's side bearing is a pixel or two at most.
        assert!(
            (5.0..=5.0 + layout.dp(3.0)).contains(&left),
            "{}: the clock starts at {left}, expected 5 (+ the side bearing)",
            monitor.name
        );
        // "HH:mm" in dp(14): narrower than four em.
        assert!(
            right - left < layout.dp(14.0) * 4.0,
            "{}: {left}..{right}",
            monitor.name
        );
        // Centred in the band: its ink's middle within a dp of the band's middle (digits have no descenders).
        let middle = (y0 + y1) / 2.0;
        assert!(
            (middle - layout.top / 2.0).abs() <= layout.dp(2.0),
            "{}: the clock's middle at {middle}, the band's at {}",
            monitor.name,
            layout.top / 2.0
        );
    }
}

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

/// An integer option of Hyprland (`hyprctl -j getoption NAME`'s `int`).
fn int_option(name: &str) -> f64 {
    hyprctl_json(&["getoption", name])["int"]
        .as_f64()
        .unwrap_or_else(|| panic!("getoption {name}"))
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
    /// A `hypertk-toplevel` of app id `class`, waited for until Hyprland lists it.
    fn open(class: &str) -> Window {
        let child = Command::new(common::hypertk_program(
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

    /// The window as `hyprctl clients -j` lists it.
    fn client(&self) -> Option<Value> {
        hyprctl_json(&["clients"])
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|client| client["class"].as_str() == Some(self.class.as_str()))
    }

    /// Hyprland's internal fullscreen mode of the window (0 none, 1 maximized, 2 fullscreen).
    fn fullscreen_mode(&self) -> i64 {
        self.client()
            .and_then(|client| client["fullscreen"].as_i64())
            .unwrap_or(-1)
    }

    /// `hl.dsp.window.fullscreen({ mode, action })` on this window, waited for until Hyprland reports `expected`.
    fn fullscreen(&self, mode: &str, action: &str, expected: i64) {
        dispatch(&format!(
            r#"hl.dsp.window.fullscreen({{ mode = "{mode}", action = "{action}", window = "class:^{}$" }})"#,
            self.class
        ));
        assert!(
            wait_for(Duration::from_secs(10), || self.fullscreen_mode()
                == expected),
            "{} in fullscreen mode {expected} (is {})",
            self.class,
            self.fullscreen_mode()
        );
    }
}

/// The strip's layer surfaces on `output`.
fn strips_of(output: &str) -> Vec<common::LayerInfo> {
    common::layers()
        .into_iter()
        .filter(|layer| layer.output == output && layer.namespace == EDGE_PULL)
        .collect()
}

/// `HYPER_SHELL_DISPLAYS` giving `output` the phone-sized diagonal.
fn phone_displays(output: &str) -> String {
    format!(r#"{{"{output}": {{"diagonal": {PHONE_DIAGONAL}}}}}"#)
}

// The strip along the top edge (Modules/Frame/EdgePull.qml) is there only while a window in Hyprland's fullscreen mode
// covers the screen, the shell is not up over it and the screen has a touchscreen: overlay layer, at the top, as tall
// as the panel's band.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn the_edge_strip_shows_only_over_a_fullscreen_window_on_a_touch_screen() {
    // HyperDE's setting for hyper-shell sessions (the owner's notes, entry 3) comes with the layer rules at the start.
    let shell = common::start_shell(
        &[("HYPER_SHELL_INPUT", TOUCH_INPUT)],
        Duration::from_secs(60),
    );
    let window = Window::open("org.example.RigEdgePull");
    let monitor = dialogs_support::focused_monitor();
    let output = monitor.name.clone();
    let layout = Layout::with(
        &Monitor {
            name: monitor.name.clone(),
            width: monitor.width,
            height: monitor.height,
            physical_width: monitor.physical_width,
            physical_height: monitor.physical_height,
            scale: monitor.scale,
        },
        &TOUCH,
        0.0,
    )
    .0;
    sleep(Duration::from_millis(500));
    assert!(
        strips_of(&output).is_empty(),
        "no strip over a normal window"
    );
    // A maximized window (mode 1) leaves the panel shown: no strip.
    window.fullscreen("maximized", "set", 1);
    sleep(Duration::from_millis(500));
    assert!(
        strips_of(&output).is_empty(),
        "no strip over a maximized window"
    );
    window.fullscreen("maximized", "unset", 0);
    // Fullscreen (mode 2): the strip, in the overlay layer, along the top edge, max(1, round(topBand)) tall.
    window.fullscreen("fullscreen", "set", 2);
    assert!(
        wait_for(Duration::from_secs(10), || strips_of(&output).len() == 1),
        "{output}: the strip over the fullscreen window (layers {:?})\n{}",
        common::layers(),
        shell.log_text()
    );
    let strip = &strips_of(&output)[0];
    assert_eq!(strip.level, 3, "the overlay layer");
    assert_eq!(strip.y, 0);
    assert_eq!(
        strip.h,
        layout.top.round().max(1.0) as i32,
        "as tall as the panel's band"
    );
    assert_eq!(strip.w, (monitor.width / monitor.scale).round() as i32);
    // The shell up over the window (home): no strip; back down: the strip again.
    assert_eq!(common::ipc(&["shell", "toggleHome"]).0, 0);
    assert!(
        wait_for(Duration::from_secs(10), || strips_of(&output).is_empty()),
        "no strip while the shell is up"
    );
    assert_eq!(common::ipc(&["shell", "toggleHome"]).0, 0);
    assert!(wait_for(Duration::from_secs(10), || strips_of(&output)
        .len()
        == 1));
    // Out of fullscreen: gone.
    window.fullscreen("fullscreen", "unset", 0);
    assert!(wait_for(Duration::from_secs(10), || strips_of(&output).is_empty()));
    drop(shell);

    // Without a touchscreen there is never a strip.
    let _shell = start();
    window.fullscreen("fullscreen", "set", 2);
    sleep(Duration::from_secs(1));
    assert!(strips_of(&output).is_empty(), "no strip for a pointer");
    window.fullscreen("fullscreen", "unset", 0);
}

// A phone-sized output (7 inches and less) gets Hyprland's monocle layout and no gaps through a workspace rule for the
// monitor (Modules/Frame/SmallScreenLayout.qml), and the rule comes again after a reload of Hyprland's configuration,
// which drops rules made at runtime. The other output keeps its layout and gaps.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_phone_sized_output_gets_one_window_at_a_time_and_no_gaps() {
    // The shell's phone rule outlives it: dropped after the shell, for the tests after this one.
    let _reset = common::ResetHyprlandOnDrop;
    let monitors = monitors();
    let phone = monitors[0].name.clone();
    let other = monitors[1].name.clone();
    let displays = phone_displays(&phone);
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", TOUCH_INPUT),
            ("HYPER_SHELL_DISPLAYS", &displays),
        ],
        Duration::from_secs(60),
    );
    let rule_of = |output: &str| {
        let workspace = format!("m[{output}]");
        hyprctl_json(&["workspacerules"])
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|rule| rule["workspaceString"].as_str() == Some(workspace.as_str()))
    };
    let check = |when: &str| {
        assert!(
            wait_for(Duration::from_secs(10), || rule_of(&phone).is_some()),
            "{when}: the rule m[{phone}] (rules {})\n{}",
            hyprctl(&["-j", "workspacerules"]),
            shell.log_text()
        );
        let rule = rule_of(&phone).unwrap_or_default();
        // profile.js phoneWorkspaceRule: gaps_in = 0, gaps_out = 0 (top, right, bottom, left).
        assert_eq!(
            rule["gapsIn"],
            serde_json::json!([0, 0, 0, 0]),
            "{when}: {rule}"
        );
        assert_eq!(
            rule["gapsOut"],
            serde_json::json!([0, 0, 0, 0]),
            "{when}: {rule}"
        );
        assert!(
            rule_of(&other).is_none(),
            "{when}: no rule for the larger output"
        );
        // layout = "monocle": the phone's active workspace tiles in monocle.
        let active: Value = hyprctl_json(&["monitors"])
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(phone.as_str()))
            .map(|monitor| monitor["activeWorkspace"]["id"].clone())
            .unwrap_or_default();
        assert!(
            wait_for(Duration::from_secs(10), || {
                hyprctl_json(&["workspaces"])
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .any(|workspace| {
                        workspace["id"] == active && workspace["tiledLayout"] == "monocle"
                    })
            }),
            "{when}: the phone's workspace {active} in monocle ({})",
            hyprctl(&["-j", "workspaces"])
        );
    };
    check("at start");
    // A reload drops the rule; the shell sends it again on configreloaded. (The reload drops the runtime layer rules
    // too: put them back for the tests after this one.)
    assert_eq!(hyprctl(&["reload"]).trim(), "ok");
    common::hyperde_layer_rules();
    check("after hyprctl reload");
}

// A phone-sized output with a touchscreen has no frame at the sides and the gesture handle's band at the bottom
// (profile.js bottomBand: NAVIGATION_BAR_DP); the cutout's corners are rounded all the same, at least at the frame's
// own radius where Hyprland does not round the windows (profile.js cutoutCornerRadius).
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_phone_sized_output_has_the_handles_band_and_rounded_cutout_corners() {
    // The shell's phone rule outlives it: dropped after the shell, for the tests after this one.
    let _reset = common::ResetHyprlandOnDrop;
    let monitors = monitors();
    let monitor = monitors[0].clone();
    let displays = phone_displays(&monitor.name);
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", TOUCH_INPUT),
            ("HYPER_SHELL_DISPLAYS", &displays),
        ],
        Duration::from_secs(60),
    );
    let (layout, profile_of) = Layout::with(&monitor, &TOUCH, PHONE_DIAGONAL);
    assert!(profile::phone_sized(PHONE_DIAGONAL));
    assert_eq!(layout.left, 0.0, "no frame at the sides");
    assert!(profile_of.touch_first);
    assert_eq!(
        layout.bottom, profile_of.navigation_bar_height,
        "the handle's band"
    );
    assert!(layout.bottom > 0.0);
    // The band and the dock (on the right of a landscape output) as Hyprland reserves them.
    let expected = layout.reserved(0.0);
    assert!(
        wait_for(Duration::from_secs(10), || common::reserved(&monitor.name)
            == expected),
        "{}: reserved {:?}, expected {expected:?} ({layout:?})\n{}",
        monitor.name,
        common::reserved(&monitor.name),
        shell.log_text()
    );
    // The cutout's top-left corner: ScreenProfile.frameRadius from Hyprland's decoration (no gaps on a phone-sized
    // screen), Profile.cutoutRadius of the work area.
    let (width, height) = monitor.logical();
    let area = profile::work_area(
        width,
        height,
        &layout.bands(),
        layout.dock_edge,
        layout.dock_thickness,
        None,
    );
    let rounding = int_option("decoration:rounding");
    let border = int_option("general:border_size");
    let decoration_radius = decoration::cutout_radius(rounding, border, 0.0).trunc();
    let frame_radius = profile::cutout_corner_radius(
        decoration_radius,
        rounding,
        profile_of.frame_radius,
        layout.scale,
    );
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
}

// The panel's tray (a fake StatusNotifierItem on the rig's bus) fades out as the shade comes in and is gone once it is
// all the way open (shadeLayout.js trayAlpha), and comes back once it has closed.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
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
