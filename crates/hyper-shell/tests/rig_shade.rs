// hyper-shell, no QML counterpart: rig tests of the shade (Modules/Shade/Shade.qml, ShadeScreen.qml) on every output of
// the rig (by default 1280x720 at scale 1 and 1920x1080 at scale 1.5): opened by a click on the panel and closed by a
// click on its empty space, Escape and the IPC; pulled down by the played drag of the dev IPC (`dragBegin`, `dragMove`,
// `dragEnd`, what the panel reports while a finger drags it); its layer surface is the work area and takes the
// keyboard; its surface is drawn in the frame's cutout; `ipc shade layout` per the outputs' sizes; and the brightness
// slider against a fixture backlight (`HYPER_SHELL_BACKLIGHT_DIR`), dragged with `hypertk-pointer` and read back from
// the fixture's file and the screenshot (docs/SHELL.md, "P2: tests").
//
// The rig has no touch screen: `hypertk-pointer` is a mouse, and the QML takes a pull of the shade (the panel's and the
// shade's DragHandlers) from a finger or a pen only, so the pull is played through the dev IPC as the QML documents it
// ("for trying a pull of the shade from the panel without a finger") and the mouse clicks.
//
// Quick settings (docs/SHELL.md section 34, p2-shade): `ipc shade open quickSettings` shows every tile of the default
// layout the rig offers (the press router's answers, `editTap` of the dev IPC, probed over every page); `ipc shade
// pages` and `page 2` once the library's tiles fill more than a page; a click with `hypertk-pointer` on the Bluetooth
// tile's body opens its details (`status` ends in `bluetooth`); Escape closes the details, then the shade. The rig has
// no bluetoothd, so the test owns `org.bluez` on the shell's private system bus with the fake of
// tests/tiles_network_support/fake_service.rs: an adapter, powered, and a connected device, which offer the tile.
//
// The shell is the rig's compositor (tests/common starts it in a rig of its own); its windows are scene elements,
// listed by the shell's `debug layers` (tests/common's `layers`). The shell runs the modules the shade needs
// (`HYPER_SHELL_MODULES=Wallpaper,Notifications,Shade`).
//
// Expected geometry comes from hyper-shell-logic's `density`, `profile` and `shade_layout` (the verified port of the
// QML's JS) with the outputs as `hyperctl monitors -j` reports them and the default settings; colours from
// `baseline.js` (dark, seed #6750A4). The brightness slider shows on the built-in panel's output or on the only one
// (QuickSettingsContent.qml): with the rig's two outputs it is hidden, which the test checks; the slider itself is
// checked in a rig of one output, started by the test once at scale 1 and once at 1.5:   cargo test --offline -p
// hyper-shell --test rig_shade -- --ignored --test-threads=1
//
// Owner: p2-shade.

mod common;
#[allow(
    dead_code,
    reason = "the network tiles' fakes; this test uses the bluetoothd one only"
)]
#[path = "tiles_network_support/fake_service.rs"]
mod fake_service;

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use hyper_shell_logic::core::density::{self, Input, Metrics};
use hyper_shell_logic::core::profile::{self, Inputs};
use hyper_shell_logic::shade::shade_layout::{self, Mode};
use hyper_shell_logic::shade::tiles::tile_catalog;
use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The same for hyper-shell-logic.
const DESK: Inputs = Inputs {
    touch: false,
    pointer: true,
    keyboard: true,
    tablet_mode: false,
};
/// The shade's namespace.
const SHADE: &str = "hyper-shell:shade";

/// A monitor as `hyperctl monitors -j` reports it.
#[derive(Clone, Debug)]
struct Monitor {
    name: String,
    /// The monitor's place in the layout (logical px), where `hyperctl layers` counts from.
    x: i32,
    y: i32,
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

    /// density.measure of the monitor with the default settings.
    fn metrics(&self) -> Metrics {
        let (width, height) = self.logical();
        density::measure(&Input {
            mode_width: Some(self.width),
            mode_height: Some(self.height),
            mm_width: Some(self.physical_width),
            mm_height: Some(self.physical_height),
            logical_width: width,
            logical_height: height,
            scale: Some(self.scale),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        })
    }

    /// ScreenProfile's `dp(value)`.
    fn dp(&self, value: f64) -> f64 {
        let metrics = self.metrics();
        profile::snap(value * metrics.px_per_dp, metrics.scale)
    }

    /// ShadeScreen's `mode`.
    fn mode(&self) -> Mode {
        let metrics = self.metrics();
        shade_layout::mode(metrics.width_dp, metrics.height_dp)
    }

    /// ShadeScreen's `dims` (desktop sizing on a large screen laid out for a pointer).
    fn dims(&self) -> shade_layout::Dimensions {
        let layout = profile::profile(&self.metrics(), &DESK);
        shade_layout::dimensions(shade_layout::desktop_sizing(
            layout.large_screen,
            layout.touch_first,
        ))
    }
}

/// The rig's monitors (`hyperctl monitors -j`).
fn monitors() -> Vec<Monitor> {
    common::monitors()
        .iter()
        .map(|m| Monitor {
            name: m["name"].as_str().unwrap_or_default().to_owned(),
            x: m["x"].as_i64().unwrap_or(0) as i32,
            y: m["y"].as_i64().unwrap_or(0) as i32,
            width: m["width"].as_f64().unwrap_or(0.0),
            height: m["height"].as_f64().unwrap_or(0.0),
            physical_width: m["physicalWidth"].as_f64().unwrap_or(0.0),
            physical_height: m["physicalHeight"].as_f64().unwrap_or(0.0),
            scale: m["scale"].as_f64().unwrap_or(1.0),
        })
        .collect()
}

/// A `#rrggbb` role of the baseline, dark, as 8-bit components.
fn baseline_dark(role: &str) -> [u8; 3] {
    let hex = baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, colours)| colours[0])
        .expect("a baseline role");
    let value = u32::from_str_radix(&hex[1..], 16).expect("a hex colour");
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

/// The largest difference of two colours' components.
fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0)
}

/// A pixel of a screenshot at a point of the output (logical px).
fn pixel_at(shot: &(u32, u32, Vec<u8>), scale: f64, x: f64, y: f64) -> [u8; 3] {
    let (width, height, _) = shot;
    let px = ((x * scale) as u32).min(width - 1);
    let py = ((y * scale) as u32).min(height - 1);
    physical_pixel(shot, px, py)
}

/// A pixel of a screenshot at a physical position.
fn physical_pixel(shot: &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 3] {
    let (width, _, data) = shot;
    let i = ((y * width + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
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

/// `hyper-shell ipc shade ARGS...`'s answer without its newline.
fn shade(args: &[&str]) -> String {
    let mut full = vec!["shade"];
    full.extend_from_slice(args);
    let (code, out) = common::ipc(&full);
    assert_eq!(code, 0, "ipc shade {args:?}: {out}");
    out.trim_end_matches('\n').to_owned()
}

/// The shade's layer surface on an output, when mapped, in the output's logical px (`hyperctl layers` gives the
/// layout's).
fn shade_layer(output: &str) -> Option<common::LayerInfo> {
    let monitor = monitors()
        .into_iter()
        .find(|monitor| monitor.name == output)?;
    common::layers()
        .into_iter()
        .find(|layer| layer.output == output && layer.namespace == SHADE)
        .map(|layer| common::LayerInfo {
            x: layer.x - monitor.x,
            y: layer.y - monitor.y,
            ..layer
        })
}

/// `hypertk-pointer` on an output with `steps` (after a moment for the virtual pointer to join the seat; it stays a
/// while after the last step).
fn pointer(monitor: &Monitor, steps: &[String]) {
    let (width, height) = monitor.logical();
    let status = crate::common::rig_command(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ))
    .args(["--output", &monitor.name, "--extent"])
    .args([width.round().to_string(), height.round().to_string()])
    .args(["wait", "300"])
    .args(steps)
    .args(["wait", "800"])
    .status()
    .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// A left click at a point of an output (logical px).
fn click(monitor: &Monitor, (x, y): (f64, f64)) {
    pointer(
        monitor,
        &[
            "move".to_owned(),
            x.round().to_string(),
            y.round().to_string(),
            "wait".to_owned(),
            "300".to_owned(),
            "click".to_owned(),
        ],
    );
}

/// `hypertk-keyboard key CHORD`.
fn key(chord: &str) {
    let status = crate::common::rig_command(common::hypertk_program(
        "hypertk-keyboard",
        "HYPERTK_KEYBOARD",
    ))
    .args(["wait", "300", "key", chord, "wait", "300"])
    .status()
    .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// The modules the tests start: the shade and what it is drawn with (the desktop under it, the notifications' list in
/// it); the frame and its panel come with every screen.
const MODULES: &str = "Wallpaper,Notifications,Shade";

/// What a page settle that only the screenshots advance means: the shell's window was rendered for each screenshot,
/// but the frames its window clock asks for while the 250 ms settle runs (`Host::schedule_frame`, then
/// `RenderOutcome::needs_frame`) produced no frame, so the pager's animation ticks once per screenshot and the first
/// screenshot still shows the old page. Which side drops the request is not pinned: HyperWM's frame scheduling on the
/// nested headless output, or HyperTK's embedded `frames_requested` bookkeeping (an output stays marked as requested
/// after `needs_frame` until `Shell::render` runs, and no further `schedule_frame` is sent for it meanwhile).
const NO_FRAMES: &str = "the shell's window was rendered only for the screenshots; its own frame requests \
(Host::schedule_frame / RenderOutcome::needs_frame) produced no frame, so the page's 250 ms settle advanced only when a \
second screenshot forced another render. The cause is in HyperWM's frame scheduling on the nested headless output or in \
HyperTK's embedded frames_requested bookkeeping (not yet pinned)";

/// The shade's empty space at the bottom of its layer (logical px of the output): three points across it, 8 px above
/// the bottom (the single shade's content ends far above it; the split shade's notifications are short).
fn empty_space(layer: &common::LayerInfo) -> [(f64, f64); 3] {
    let y = f64::from(layer.y + layer.h) - 8.0;
    [0.25, 0.5, 0.75].map(|at| (f64::from(layer.x) + at * f64::from(layer.w), y))
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_shade_opens_and_closes_on_every_output() {
    let _shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", MODULES),
        ],
        Duration::from_secs(30),
    );
    let monitors = monitors();
    assert!(!monitors.is_empty());
    let surface = baseline_dark("surface");
    for monitor in &monitors {
        let (width, height) = monitor.logical();
        let reserved = common::reserved(&monitor.name);
        assert_eq!(shade(&["status"]), "closed");
        assert!(
            shade_layer(&monitor.name).is_none(),
            "no layer while closed"
        );

        // A click on the panel opens the shade on its output with the notifications.
        click(monitor, (width / 2.0, f64::from(reserved[1]) / 2.0));
        assert!(
            wait_for(Duration::from_secs(5), || shade(&["status"])
                == format!("{} notifications -", monitor.name)),
            "{}: the panel's click opens the shade: {}",
            monitor.name,
            shade(&["status"])
        );
        assert!(wait_for(Duration::from_secs(5), || shade_layer(
            &monitor.name
        )
        .is_some()));
        let layer = shade_layer(&monitor.name).expect("the shade's layer");
        assert_eq!(layer.level, 3, "the overlay layer");
        // The window is the work area: within the frame's bands, the panel and the dock (the exclusions'
        // reservations round the same bands up).
        assert!((layer.x - reserved[0]).abs() <= 1, "{layer:?} {reserved:?}");
        assert!((layer.y - reserved[1]).abs() <= 1, "{layer:?} {reserved:?}");
        assert!(
            (f64::from(layer.x + layer.w) - (width - f64::from(reserved[2]))).abs() <= 1.0,
            "{layer:?} {reserved:?}"
        );
        assert!(
            (f64::from(layer.y + layer.h) - (height - f64::from(reserved[3]))).abs() <= 1.0,
            "{layer:?} {reserved:?}"
        );

        // Its surface, all apps' colour, fills the frame's cutout once it settled (500 ms).
        sleep(Duration::from_millis(800));
        let shot = common::screenshot(&monitor.name);
        for (x, y) in empty_space(&layer) {
            let pixel = pixel_at(&shot, monitor.scale, x, y);
            assert!(
                distance(pixel, surface) <= 2,
                "{}: the shade's surface at ({x}, {y}): {pixel:?}, not {surface:?}",
                monitor.name
            );
        }

        // It has the keyboard: Escape closes it.
        key("Escape");
        assert!(
            wait_for(Duration::from_secs(5), || shade(&["status"]) == "closed"),
            "{}: Escape closes the shade",
            monitor.name
        );
        assert!(wait_for(Duration::from_secs(5), || shade_layer(
            &monitor.name
        )
        .is_none()));
        sleep(Duration::from_millis(300));
        let shot = common::screenshot(&monitor.name);
        let closed_pixels: Vec<[u8; 3]> = empty_space(&layer)
            .iter()
            .map(|&(x, y)| pixel_at(&shot, monitor.scale, x, y))
            .collect();
        assert!(
            closed_pixels
                .iter()
                .any(|pixel| distance(*pixel, surface) > 2),
            "{}: the wallpaper again: {closed_pixels:?}",
            monitor.name
        );

        // The played pull: the shade follows the drag, and a release past a third opens it.
        assert_eq!(shade(&["dragBegin", &monitor.name]), "ok");
        assert_eq!(shade(&["dragMove", "60"]), "ok");
        assert!(wait_for(Duration::from_secs(5), || shade_layer(
            &monitor.name
        )
        .is_some()));
        assert_eq!(shade(&["status"]), "closed", "dragging is not open yet");
        assert_eq!(shade(&["dragMove", "4000"]), "ok");
        assert_eq!(shade(&["dragEnd", "0"]), "ok");
        assert_eq!(
            shade(&["status"]),
            format!("{} notifications -", monitor.name)
        );

        // A click on its empty space closes it.
        sleep(Duration::from_millis(800));
        let layer = shade_layer(&monitor.name).expect("the shade's layer");
        let (x, y) = empty_space(&layer)[1];
        click(monitor, (x, y));
        assert!(
            wait_for(Duration::from_secs(5), || shade(&["status"]) == "closed"),
            "{}: a click on the empty space closes the shade",
            monitor.name
        );

        // A short pull settles back closed.
        assert_eq!(shade(&["dragBegin", &monitor.name]), "ok");
        assert_eq!(shade(&["dragMove", "10"]), "ok");
        assert_eq!(shade(&["dragEnd", "0"]), "ok");
        assert_eq!(shade(&["status"]), "closed");
        assert!(wait_for(Duration::from_secs(5), || shade_layer(
            &monitor.name
        )
        .is_none()));
    }

    // `layout`: each screen's mode (shadeLayout.mode of its dp size).
    let expected: Vec<String> = monitors
        .iter()
        .map(|monitor| {
            format!(
                "{} {}",
                monitor.name,
                match monitor.mode() {
                    Mode::Single => "single",
                    Mode::Split => "split",
                }
            )
        })
        .collect();
    let mut answered: Vec<String> = shade(&["layout"]).lines().map(str::to_owned).collect();
    answered.sort();
    let mut expected = expected;
    expected.sort();
    assert_eq!(answered, expected);
}

/// The brightness slider's track in a screenshot of the shade: the middle row of the band of rows holding a run of at
/// least 30 px of secondaryContainer (the track after the thumb), the track's start (the first primary pixel of that
/// row) and end (the run's end), and the band's height, in physical pixels.
fn find_track(shot: &(u32, u32, Vec<u8>), layer: &common::LayerInfo, scale: f64) -> Option<Track> {
    let primary = baseline_dark("primary");
    let secondary = baseline_dark("secondaryContainer");
    let (width, height, _) = shot;
    let left = ((f64::from(layer.x) * scale) as u32).min(width - 1);
    let right = ((f64::from(layer.x + layer.w) * scale) as u32).min(*width);
    let top = ((f64::from(layer.y) * scale) as u32).min(height - 1);
    let bottom = ((f64::from(layer.y + layer.h) * scale) as u32).min(*height);
    let run_of = |y: u32| -> Option<(u32, u32)> {
        let mut best: Option<(u32, u32)> = None;
        let mut start = None;
        for x in left..right {
            let on = distance(physical_pixel(shot, x, y), secondary) <= 3;
            match (on, start) {
                (true, None) => start = Some(x),
                (false, Some(from)) => {
                    if best.is_none_or(|(a, b)| x - from > b - a) {
                        best = Some((from, x));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(from) = start
            && best.is_none_or(|(a, b)| right - from > b - a)
        {
            best = Some((from, right));
        }
        best.filter(|(a, b)| b - a >= 30)
    };
    let rows: Vec<u32> = (top..bottom).filter(|&y| run_of(y).is_some()).collect();
    let first = *rows.first()?;
    // The first band only (the volume slider, when there is one, is below it).
    let band: Vec<u32> = rows
        .iter()
        .copied()
        .enumerate()
        .take_while(|(i, y)| *y == first + *i as u32)
        .map(|(_, y)| y)
        .collect();
    let middle = band[band.len() / 2];
    let (run_start, run_end) = run_of(middle)?;
    let start =
        (left..run_start).find(|&x| distance(physical_pixel(shot, x, middle), primary) <= 3)?;
    Some(Track {
        y: middle,
        start,
        end: run_end,
        run_start,
        height: band.len() as u32,
    })
}

/// A slider track found in a screenshot (physical px).
#[derive(Debug, Clone, Copy)]
struct Track {
    y: u32,
    start: u32,
    end: u32,
    /// Where the part after the thumb starts.
    run_start: u32,
    height: u32,
}

/// QsSlider's value shown by a track: from where the part after the thumb starts (`thumbX + thumbWidth + gap`),
/// with `iconArea` = the track's height, `travel = width - iconArea - thumbWidth`, all in logical px.
fn shown_value(track: &Track, monitor: &Monitor) -> f64 {
    let scale = monitor.scale;
    let dims = monitor.dims();
    let thumb_width = monitor.dp(dims.thumb_width);
    let gap = monitor.dp(dims.thumb_width + 2.0);
    let icon_area = monitor.dp(dims.track_height);
    let width = f64::from(track.end - track.start) / scale;
    let travel = (width - icon_area - thumb_width).max(1.0);
    let thumb_x = f64::from(track.run_start - track.start) / scale - thumb_width - gap;
    (thumb_x - icon_area) / travel
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_brightness_slider_follows_a_fixture_backlight() {
    // The rig's two outputs (the slider hidden on both), then a rig of one output at scale 1 and one at 1.5. The 1.5
    // case uses a 1920x1080 mode (1280x720 logical): HyperWM only takes a scale that gives whole logical pixels, so
    // 1280x720 at 1.5 (853.33 logical px wide) would settle at the nearest valid scale (1.6) and never reach the
    // configured one.
    brightness_slider_on(common::default_outputs());
    for (width, height, scale) in [(1280, 720, 1.0), (1920, 1080, 1.5)] {
        brightness_slider_on(vec![common::RigOutput {
            width,
            height,
            scale,
        }]);
    }
}

/// The brightness slider against a fixture backlight in a rig of `outputs`.
fn brightness_slider_on(outputs: Vec<common::RigOutput>) {
    let dir = common::test_dir("backlight");
    let device = dir.join("backlight").join("rig_backlight");
    std::fs::create_dir_all(&device).expect("the fixture tree");
    for (file, value) in [
        ("max_brightness", "1000"),
        ("brightness", "500"),
        ("actual_brightness", "500"),
        ("type", "raw"),
    ] {
        std::fs::write(device.join(file), format!("{value}\n")).expect("a fixture file");
    }
    let backlight_dir = dir.join("backlight");
    let _shell = common::start_shell_with(common::ShellStart {
        dir: Some(dir.clone()),
        env: vec![
            ("HYPER_SHELL_INPUT".to_owned(), INPUT.to_owned()),
            ("HYPER_SHELL_MODULES".to_owned(), MODULES.to_owned()),
            (
                "HYPER_SHELL_BACKLIGHT_DIR".to_owned(),
                backlight_dir.to_str().expect("a UTF-8 path").to_owned(),
            ),
        ],
        outputs,
        ..common::ShellStart::default()
    });
    let monitors = monitors();
    for monitor in &monitors {
        // QuickSettingsContent's showBrightness: the built-in panel's output, or the only one.
        let built_in = ["eDP", "LVDS", "DSI"]
            .iter()
            .any(|prefix| monitor.name.starts_with(prefix));
        let shown = built_in || monitors.len() == 1;
        assert_eq!(shade(&["openOn", &monitor.name, "quickSettings"]), "");
        assert!(wait_for(Duration::from_secs(5), || shade_layer(
            &monitor.name
        )
        .is_some()));
        sleep(Duration::from_millis(900));
        let layer = shade_layer(&monitor.name).expect("the shade's layer");
        let shot = common::screenshot(&monitor.name);
        let track = find_track(&shot, &layer, monitor.scale);
        if !shown {
            assert!(
                track.is_none(),
                "{}: the slider shows only on the built-in panel's output or the only one: {track:?}",
                monitor.name
            );
            assert_eq!(shade(&["close"]), "");
            continue;
        }
        let track = track.unwrap_or_else(|| panic!("{}: no brightness slider", monitor.name));
        // The track is as tall as the dimensions say.
        let track_height = monitor.dp(monitor.dims().track_height) * monitor.scale;
        assert!(
            (f64::from(track.height) - track_height).abs() <= 2.0,
            "{}: {track:?}, {track_height}",
            monitor.name
        );
        // 500 of 1000.
        let value = shown_value(&track, monitor);
        assert!(
            (value - 0.5).abs() < 0.02,
            "{}: the slider at {value}",
            monitor.name
        );

        // A drag to 80 % of the travel: the fixture's brightness is written (brightnessctl's percent of the maximum:
        // round(round(v × 100) × 1000 / 100)).
        let dims = monitor.dims();
        let start = f64::from(track.start) / monitor.scale;
        let end = f64::from(track.end) / monitor.scale;
        let icon_area = monitor.dp(dims.track_height);
        let thumb_width = monitor.dp(dims.thumb_width);
        let travel = end - start - icon_area - thumb_width;
        let y = f64::from(track.y) / monitor.scale;
        let from_x = start + icon_area + thumb_width / 2.0 + 0.5 * travel;
        let to_x = (start + icon_area + thumb_width / 2.0 + 0.8 * travel).round();
        pointer(
            monitor,
            &[
                "drag".to_owned(),
                from_x.round().to_string(),
                y.round().to_string(),
                to_x.to_string(),
                y.round().to_string(),
                "400".to_owned(),
            ],
        );
        let wanted =
            shade_layout::slider_value(to_x - start - icon_area - thumb_width / 2.0, travel);
        let raw = hyper_shell_logic::js::round(
            hyper_shell_logic::js::round(wanted * 100.0).max(1.0) * 10.0,
        );
        let file = device.join("brightness");
        assert!(
            wait_for(Duration::from_secs(5), || std::fs::read_to_string(&file)
                .ok()
                .and_then(|text| text.trim().parse::<f64>().ok())
                .is_some_and(|written| (written - raw).abs() <= 10.0)),
            "{}: the brightness written: {:?}, wanted {raw}",
            monitor.name,
            std::fs::read_to_string(&file)
        );
        sleep(Duration::from_millis(300));
        let shot = common::screenshot(&monitor.name);
        let moved = find_track(&shot, &layer, monitor.scale).expect("the slider");
        let value = shown_value(&moved, monitor);
        assert!(
            (value - wanted).abs() < 0.02,
            "{}: the slider at {value}, wanted {wanted}",
            monitor.name
        );
        assert_eq!(shade(&["close"]), "");
        assert!(wait_for(Duration::from_secs(5), || shade_layer(
            &monitor.name
        )
        .is_none()));
    }
}

/// `qsLayout` as JSON.
fn qs_layout() -> Value {
    serde_json::from_str(&shade(&["qsLayout"])).expect("qsLayout is JSON")
}

/// The keys of a list of `qsLayout` (`shown`).
fn layout_keys(layout: &Value, list: &str) -> Vec<String> {
    layout[list]
        .as_array()
        .map(|keys| {
            keys.iter()
                .filter_map(|key| key.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// `qsTiles`: `key, icon, label, secondary, flags` per tile offered.
fn qs_tiles() -> Vec<Vec<String>> {
    shade(&["qsTiles"])
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

/// `editTap x y`'s key when it hits a tile (output logical px; the edit mode's press router).
fn tile_at(x: f64, y: f64) -> Option<String> {
    shade(&["editTap", &format!("{x}"), &format!("{y}")])
        .strip_prefix("tile ")
        .map(str::to_owned)
}

/// A tile's box on the output (logical px, to within the probe's steps).
#[derive(Clone, Copy, Debug, PartialEq)]
struct TileBox {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

/// The tiles of the page shown, probed with `editTap` in the edit mode: down the start of the layer to each row (a
/// row's first tile always stands at its start), then across the row's middle.
fn tiles_on_page(layer: &common::LayerInfo) -> BTreeMap<String, TileBox> {
    let (left, top) = (f64::from(layer.x), f64::from(layer.y));
    let (right, bottom) = (left + f64::from(layer.w), top + f64::from(layer.h));
    let x = left + 40.0;
    let mut rows = Vec::new();
    let mut y = top + 4.0;
    while y < bottom {
        if tile_at(x, y).is_some() {
            let row_top = y;
            while y < bottom && tile_at(x, y + 2.0).is_some() {
                y += 2.0;
            }
            rows.push((row_top, y));
        }
        y += 4.0;
    }
    let mut boxes: BTreeMap<String, TileBox> = BTreeMap::new();
    for (row_top, row_bottom) in rows {
        let middle = (row_top + row_bottom) / 2.0;
        let mut probe = left;
        while probe < right {
            if let Some(key) = tile_at(probe, middle) {
                let entry = boxes.entry(key).or_insert(TileBox {
                    left: probe,
                    top: row_top,
                    right: probe,
                    bottom: row_bottom,
                });
                entry.right = probe;
            }
            probe += 4.0;
        }
    }
    boxes
}

/// `pages`' `current/count`.
fn pages() -> (usize, usize) {
    let answer = shade(&["pages"]);
    let mut parts = answer.split('/').map(|n| n.parse::<usize>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(current), Some(count)) => (current, count),
        _ => panic!("pages answers current/count: {answer}"),
    }
}

/// Every page's tiles in the edit mode (`page n` for each).
fn tiles_on_every_page(layer: &common::LayerInfo, screen: &str) -> Vec<BTreeMap<String, TileBox>> {
    assert_eq!(shade(&["edit", "on"]), format!("editing {screen}"));
    sleep(Duration::from_millis(600));
    let (_, count) = pages();
    let mut found = Vec::new();
    for n in 1..=count {
        assert_eq!(shade(&["page", &n.to_string()]), format!("{n}/{count}"));
        sleep(Duration::from_millis(600));
        found.push(tiles_on_page(layer));
    }
    assert_eq!(shade(&["page", "1"]), format!("1/{count}"));
    assert_eq!(shade(&["edit", "off"]), "idle");
    sleep(Duration::from_millis(600));
    found
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn quick_settings_pages_and_the_bluetooth_details() {
    let bluez = fake_service::FakeService::start(fake_service::Kind::Bluez, fake_service::bluez());
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", MODULES),
        ],
        Duration::from_secs(30),
    );
    let log = || shell.log_text();

    // `open quickSettings`: on the focused output, quick settings, no details.
    assert_eq!(shade(&["open", "quickSettings"]), "");
    let mut status = String::new();
    assert!(
        wait_for(Duration::from_secs(5), || {
            status = shade(&["status"]);
            status.ends_with(" quickSettings -")
        }),
        "{status}\n{}",
        log()
    );
    let screen = status
        .split_whitespace()
        .next()
        .expect("the screen")
        .to_owned();
    let monitor = monitors()
        .into_iter()
        .find(|monitor| monitor.name == screen)
        .expect("the shade's monitor");
    assert!(wait_for(Duration::from_secs(5), || shade_layer(&screen).is_some()));
    sleep(Duration::from_millis(900));
    let layer = shade_layer(&screen).expect("the shade's layer");

    // The fake bluetoothd offers the Bluetooth tile: the adapter's connected device (BluetoothTile.qml's secondary),
    // with details "bluetooth".
    let mut bt_row = Vec::new();
    assert!(
        wait_for(Duration::from_secs(10), || {
            bt_row = qs_tiles()
                .into_iter()
                .find(|row| row.first().is_some_and(|key| key == "bt"))
                .unwrap_or_default();
            bt_row.len() == 5 && bt_row[3] == "Rig Headphones"
        }),
        "{bt_row:?}\n{}",
        log()
    );
    assert!(!bt_row[4].contains("unavailable"), "{bt_row:?}");
    assert!(bt_row[4].contains("details:bluetooth"), "{bt_row:?}");

    // Every tile of the default layout the rig offers is shown (tile_catalog's DEFAULT_ORDER; QuickSettingsModel
    // leaves out the tiles not offered), in its order, and is on a page.
    let offered: BTreeSet<String> = qs_tiles()
        .into_iter()
        .filter_map(|row| row.into_iter().next())
        .collect();
    let expected: Vec<String> = tile_catalog::DEFAULT_ORDER
        .iter()
        .filter(|key| offered.contains(**key))
        .map(|key| (*key).to_owned())
        .collect();
    let layout = qs_layout();
    assert_eq!(layout["saved"], serde_json::json!({}), "nothing saved yet");
    assert_eq!(layout_keys(&layout, "shown"), expected, "{layout}");
    assert_eq!(&expected[..2], ["internet", "bt"]);
    let on_pages = tiles_on_every_page(&layer, &screen);
    let probed: BTreeSet<String> = on_pages
        .iter()
        .flat_map(|page| page.keys().cloned())
        .collect();
    assert_eq!(
        probed,
        expected.iter().cloned().collect::<BTreeSet<_>>(),
        "the tiles on the pages"
    );
    let bt = *on_pages[0].get("bt").expect("Bluetooth on the first page");
    let internet = *on_pages[0]
        .get("internet")
        .expect("Internet on the first page");
    assert!(internet.right < bt.left, "{internet:?} {bt:?}");

    // `pages` and `page 2`: every library tile placed and every tile large fill more than a page.
    let library = qs_layout()["library"].clone();
    for group in library.as_array().into_iter().flatten() {
        for key in group["keys"].as_array().into_iter().flatten() {
            assert_eq!(
                shade(&["editAdd", key.as_str().unwrap_or_default()]),
                "added"
            );
        }
    }
    for key in layout_keys(&qs_layout(), "shown") {
        assert_eq!(shade(&["editResize", &key, "large"]), "resized");
    }
    sleep(Duration::from_millis(600));
    let (current, count) = pages();
    assert_eq!(current, 1);
    assert!(count >= 2, "{current}/{count}");
    let before = common::screenshot(&screen);
    assert_eq!(shade(&["page", "2"]), format!("2/{count}"));
    assert_eq!(pages(), (2, count));
    sleep(Duration::from_millis(600));
    // By pixels: the Bluetooth tile's place shows another page.
    let after = common::screenshot(&screen);
    let middle = (bt.top + bt.bottom) / 2.0;
    let samples: Vec<(f64, f64)> = (0..8)
        .map(|i| {
            (
                bt.left + (bt.right - bt.left) * (f64::from(i) + 0.5) / 8.0,
                middle,
            )
        })
        .collect();
    let changed_in = |shot: &(u32, u32, Vec<u8>)| {
        samples
            .iter()
            .filter(|&&(x, y)| {
                distance(
                    pixel_at(&before, monitor.scale, x, y),
                    pixel_at(shot, monitor.scale, x, y),
                ) > 8
            })
            .count()
    };
    let changed = changed_in(&after);
    if changed < 2 {
        // Not page 2 yet: a second screenshot tells a settle that got no frames from a page that is not drawn.
        sleep(Duration::from_millis(400));
        let again = common::screenshot(&screen);
        assert!(
            changed_in(&again) < 2,
            "{NO_FRAMES} (page 2 under ({}, {middle}))",
            bt.left
        );
    }
    assert!(changed >= 2, "page 2 under ({}, {middle})", bt.left);
    assert_eq!(shade(&["page", "1"]), format!("1/{count}"));
    sleep(Duration::from_millis(600));

    // A click on the large Bluetooth tile's body (past its icon target): its details.
    click(&monitor, (bt.right - 12.0, middle));
    assert!(
        wait_for(Duration::from_secs(5), || shade(&["status"])
            == format!("{screen} quickSettings bluetooth")),
        "{}\n{}",
        shade(&["status"]),
        log()
    );
    assert!(
        bluez.calls().iter().all(|call| !call.starts_with("Set ")),
        "{:?}",
        bluez.calls()
    );

    // Escape closes the details, then the shade.
    key("Escape");
    assert!(
        wait_for(Duration::from_secs(5), || shade(&["status"])
            == format!("{screen} quickSettings -")),
        "Escape closes the details first: {}",
        shade(&["status"])
    );
    key("Escape");
    assert!(
        wait_for(Duration::from_secs(5), || shade(&["status"]) == "closed"),
        "then the shade: {}",
        shade(&["status"])
    );
    assert!(wait_for(Duration::from_secs(5), || shade_layer(&screen).is_none()));
    assert!(!log().contains("panicked"), "{}", log());
}

/// tests/common's safety defaults: a shell under test never gets the machine's rfkill, LEDs, backlight or printers
/// unless a test names its own stand-in (and then that one); its compositor environment also names the test's private
/// system bus, the source tree's data directory and the settings application next to the shell.
#[test]
fn shells_under_test_get_the_safety_defaults() {
    let dir = common::test_dir("safety-defaults");
    let env_of = |env: Vec<(std::ffi::OsString, std::ffi::OsString)>| -> BTreeMap<String, String> {
        env.into_iter()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    value.to_string_lossy().into_owned(),
                )
            })
            .collect()
    };
    let bus = std::ffi::OsStr::new("unix:path=/rig/bus");
    let env = env_of(common::compositor_env(&dir, &[], Some(bus)));
    let rfkill = &env["HYPER_SHELL_RFKILL"];
    assert!(rfkill.starts_with(&dir.display().to_string()), "{rfkill}");
    for name in ["HYPER_SHELL_LEDS_DIR", "HYPER_SHELL_BACKLIGHT_DIR"] {
        let tree = std::path::Path::new(&env[name]);
        assert!(tree.starts_with(&dir), "{name}: {}", tree.display());
        assert_eq!(
            std::fs::read_dir(tree).unwrap().count(),
            0,
            "{name} is empty"
        );
    }
    for name in common::SAFETY_VARIABLES {
        assert!(env.contains_key(name), "{name}");
    }
    assert_eq!(env["DBUS_SYSTEM_BUS_ADDRESS"], "unix:path=/rig/bus");
    assert_eq!(
        env["HYPER_SHELL_DATA_DIR"],
        common::data_dir().display().to_string()
    );
    assert_eq!(
        env["HYPER_SHELL_SETTINGS_PROGRAM"],
        common::settings_program_path().display().to_string()
    );
    assert_eq!(env["HYPERTK_LOG"], "info");
    // Nothing of the caller's session: the rig gives the compositor its display, bus, runtime directory and home.
    for name in [
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
        "HOME",
    ] {
        assert!(!env.contains_key(name), "{name} is the rig's to give");
    }
    // The stand-in lists two radios and never touches /dev/rfkill.
    let listing = Command::new(rfkill)
        .arg("-J")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&listing.stdout),
        common::rfkill_listing(false)
    );
    // A test's own stand-in wins, and its other variables come last.
    let env = env_of(common::compositor_env(
        &dir,
        &[
            ("HYPER_SHELL_BACKLIGHT_DIR", "/fixture/backlight"),
            ("HYPERTK_LOG", "debug"),
        ],
        Some(bus),
    ));
    assert_eq!(env["HYPER_SHELL_BACKLIGHT_DIR"], "/fixture/backlight");
    assert_eq!(env["HYPERTK_LOG"], "debug");
    assert!(env.contains_key("HYPER_SHELL_RFKILL"));
    // HyperTK's helpers are looked for in this test's own target directory first.
    let own = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .unwrap();
    assert_eq!(
        common::hypertk_program_candidates("hypertk-pointer")[0],
        own.join("debug/hypertk-pointer")
    );
}
