// hyper-shell, no QML counterpart: rig tests of the display tiles (Night Light, Color correction, Color inversion,
// Extra dim, Dark theme, Auto-rotate, Flashlight, Keep awake, Battery Saver, Do Not Disturb) and their details
// (docs/SHELL.md, "P2: tests").
//
// The shell runs as the compositor of a rig of its own with a fixture LED tree (HYPER_SHELL_LEDS_DIR, laid out as
// /sys/class/leds; written by the test into its directory). Each tile's state is read from `ipc shade qsTiles`; quick
// settings show one tile at a time (the `quick_settings` layout written into the state file), found with the edit
// mode's `editTap` (which answers the tile a point hits) and clicked with `hypertk-pointer`: on its body, or on its
// icon target where the tile has details (a two-part tile, QsTile.qml). What a click did is read back from the
// settings files, the LED's file, HyperWM's options (`hyperctl`) and the shell's log. Night Light goes to HyperWM's
// gamma tables through the embed contract (`Host::set_gamma`): an output without a gamma table is logged and left
// untinted, which the test observes instead of assuming. The screen effects go to HyperWM's colour matrix
// (`Host::set_ctm`): Extra dim is drawn; Color inversion (and a correction whose matrix has a negative component)
// cannot be, which the shell logs and the tile says; no screen shader is set. Auto-rotate follows HyperWM's tablet-mode
// state, which reports no accelerometer in the rig: the tile is hidden. Keep awake holds an idle inhibitor of the
// compositor (`Host::inhibit_idle`), no surface. The details are opened with `ipc shade details <tile>` and checked by
// their chosen rows (the details rows' `primaryContainer` with the default theme, baseline.js dark).
//
// Expected values come from the QML files (labels, icons, texts), the fixtures, screenShader.js (P0) and HyperWM's
// answers, never from the code under test.
//
// Run: cargo test --offline -p hyper-shell --test rig_tiles_display -- --ignored --test-threads=1, with
// HYPERTK_RIG_HYPERCTL set (every shell start is a rig of its own, tests/common).
//
// Owner: p2-tiles-display.

mod common;

use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use hyper_shell_logic::core::screen_shader::{self, SrgbOutputs};
use hypertk::gvariant::ToVariant;
use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The modules the tiles need: the shade (with quick settings) over the wallpaper, and the idle policy, whose
/// `idle status` shows the inhibitor Keep awake holds.
const MODULES: &str = "Wallpaper,Shade,Idle";

/// The shade's namespace.
const SHADE: &str = "hyper-shell:shade";

/// Polls `condition` every 100 ms until it holds or `timeout` passes.
fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        sleep(Duration::from_millis(100));
    }
}

/// `hyper-shell ipc shade ARGS...`, its answer without the line end.
/// `idle status` as JSON.
fn idle_status() -> Value {
    let (code, text) = common::ipc(&["idle", "status"]);
    assert_eq!(code, 0, "idle status: {text}");
    serde_json::from_str(text.trim())
        .unwrap_or_else(|error| panic!("idle status {text:?}: {error}"))
}

fn shade(args: &[&str]) -> String {
    let mut full = vec!["shade"];
    full.extend_from_slice(args);
    let (code, out) = common::ipc(&full);
    assert_eq!(code, 0, "ipc shade {args:?}: {out}");
    out.trim_end_matches('\n').to_owned()
}

/// `qsTiles`: per tile `[key, icon, label, secondary, flags]`.
fn tiles() -> Vec<Vec<String>> {
    shade(&["qsTiles"])
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

fn tile(key: &str) -> Option<Vec<String>> {
    tiles().into_iter().find(|tile| tile[0] == key)
}

/// `hyperctl ARGS` in the running shell's rig, what it printed.
fn hyperctl(args: &[&str]) -> String {
    common::hyperctl(args)
}

/// Why an effect is not drawn: HyperWM's colour matrix takes no negative component (core/screen_effects.rs NO_MATRIX).
const NOT_DRAWN: &str = "is not drawn: the embed contract's colour matrix";
/// The shell's line when HyperWM refuses Keep awake's idle inhibitor (core/keep_awake.rs).
const KEEP_AWAKE_REFUSED: &str = "keep awake: the compositor takes no inhibitor";

/// The screen shader `getoption` names (its `str:` line); HyperWM's "[[EMPTY]]" is none, as the QML's apply script
/// reads it.
fn shader_option(reply: &str) -> String {
    let value = reply
        .lines()
        .find_map(|line| line.strip_prefix("str:"))
        .unwrap_or_default()
        .trim();
    if value == "[[EMPTY]]" {
        String::new()
    } else {
        value.to_owned()
    }
}

/// A `#rrggbb` role of the baseline, dark (the default theme).
fn baseline_dark(role: &str) -> [u8; 3] {
    let hex = baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, colours)| colours[0])
        .expect("a baseline role");
    let value = u32::from_str_radix(&hex[1..], 16).expect("a hex colour");
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

/// A box of an output (logical px).
#[derive(Clone, Copy, Debug)]
struct Box2 {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

/// The shell with the fixtures, its output and where quick settings are.
struct Rig {
    shell: common::RunningShell,
    dir: PathBuf,
    screen: String,
    scale: f64,
    extent: (f64, f64),
}

impl Rig {
    fn start(name: &str) -> Rig {
        let dir = common::test_dir(name);
        // A torch LED (svc-hardware's fixture layout), off.
        let led = dir.join("sys/class/leds/white:torch");
        std::fs::create_dir_all(&led).expect("the LED's directory");
        std::fs::write(led.join("max_brightness"), "255\n").expect("max_brightness");
        std::fs::write(led.join("brightness"), "0\n").expect("brightness");
        let leds = dir.join("sys/class/leds").display().to_string();
        let shell = common::start_shell_in(
            &dir,
            &[
                ("HYPER_SHELL_INPUT", INPUT),
                ("HYPER_SHELL_DEV", "1"),
                ("HYPER_SHELL_MODULES", MODULES),
                ("HYPER_SHELL_LEDS_DIR", &leds),
            ],
            Duration::from_secs(30),
        );
        let mut rig = Rig {
            shell,
            dir,
            screen: String::new(),
            scale: 1.0,
            extent: (0.0, 0.0),
        };
        rig.open_quick_settings();
        rig
    }

    fn log(&self) -> String {
        self.shell.log_text()
    }

    /// `ipc shade open quickSettings`, then where it opened.
    fn open_quick_settings(&mut self) {
        assert_eq!(shade(&["open", "quickSettings"]), "");
        let mut status = String::new();
        assert!(
            wait_for(Duration::from_secs(10), || {
                status = shade(&["status"]);
                status.split_whitespace().nth(1) == Some("quickSettings")
            }),
            "the shade did not open on quick settings: {status}\n{}",
            self.log()
        );
        self.screen = status.split_whitespace().next().unwrap().to_owned();
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(self.screen.as_str()))
            .expect("the shade's monitor");
        self.scale = monitor["scale"].as_f64().unwrap_or(1.0);
        self.extent = (
            monitor["width"].as_f64().unwrap_or(0.0) / self.scale,
            monitor["height"].as_f64().unwrap_or(0.0) / self.scale,
        );
        assert!(wait_for(Duration::from_secs(5), || self
            .shade_layer()
            .is_some()));
        sleep(Duration::from_millis(900));
    }

    fn shade_layer(&self) -> Option<common::LayerInfo> {
        common::layers()
            .into_iter()
            .find(|layer| layer.output == self.screen && layer.namespace == SHADE)
    }

    /// Quick settings with only `key`, as a large tile (the state key `quick_settings`: tile_catalog's layout).
    fn show_only(&self, key: &str) {
        let layout = format!(r#"{{"version": 1, "tiles": [{{"key": "{key}", "size": "large"}}]}}"#);
        common::set_shell_setting(&self.dir, "quick_settings", layout.to_variant());
        assert!(
            wait_for(Duration::from_secs(10), || {
                tiles()
                    .first()
                    .is_some_and(|tile| tile[0] == key && !tile[4].contains("library"))
            }),
            "{key} is not the only placed tile: {:?}",
            tiles()
        );
        sleep(Duration::from_millis(500));
    }

    /// The only placed tile's box (logical px of the output), probed with `editTap` in the edit mode.
    fn tile_box(&self, key: &str) -> Box2 {
        let Box2 {
            left,
            top,
            right,
            bottom,
        } = self.shade_box();
        assert_eq!(shade(&["edit", "on"]), format!("editing {}", self.screen));
        let hit = |x: f64, y: f64| {
            shade(&["editTap", &format!("{x}"), &format!("{y}")]) == format!("tile {key}")
        };
        // The first hit going down the layer at a few columns.
        let mut found = None;
        'search: for column in [0.1, 0.25, 0.4] {
            let x = left + (right - left) * column;
            let mut y = top + 4.0;
            while y < bottom {
                if hit(x, y) {
                    found = Some((x, y));
                    break 'search;
                }
                y += 6.0;
            }
        }
        let (x, y) = found.unwrap_or_else(|| panic!("{key} not found in the shade"));
        let step = 2.0;
        let mut b = Box2 {
            left: x,
            top: y,
            right: x,
            bottom: y,
        };
        while b.bottom + step < bottom && hit(x, b.bottom + step) {
            b.bottom += step;
        }
        let middle = (b.top + b.bottom) / 2.0;
        while b.left - step > left && hit(b.left - step, middle) {
            b.left -= step;
        }
        while b.right + step < right && hit(b.right + step, middle) {
            b.right += step;
        }
        assert_eq!(shade(&["edit", "off"]), "idle");
        sleep(Duration::from_millis(300));
        b
    }

    /// A left click at a point of the output (logical px) with `hypertk-pointer`.
    fn click(&self, (x, y): (f64, f64)) {
        let status = crate::common::rig_command(common::hypertk_program(
            "hypertk-pointer",
            "HYPERTK_POINTER",
        ))
        .args(["--output", &self.screen, "--extent"])
        .args([
            self.extent.0.round().to_string(),
            self.extent.1.round().to_string(),
        ])
        // Moved there from a point beside it: a new virtual pointer that only "moves" to where the cursor already
        // is makes no motion, and the surface under it is not entered again.
        .args(["wait", "300", "move"])
        .args([(x + 6.0).round().to_string(), (y + 6.0).round().to_string()])
        .args(["wait", "100", "move"])
        .args([x.round().to_string(), y.round().to_string()])
        .args(["wait", "300", "click", "wait", "800"])
        .status()
        .expect("hypertk-pointer");
        assert!(status.success(), "hypertk-pointer: {status}");
    }

    /// Clicks the only placed tile: its body, or its icon target (a large tile's start, as wide as the tile is tall at
    /// most) when it has details.
    fn tap(&self, key: &str) {
        let b = self.tile_box(key);
        let middle = (b.top + b.bottom) / 2.0;
        let two_part = tile(key).is_some_and(|row| row[4].contains("details:"));
        let x = if two_part {
            b.left + (b.bottom - b.top) / 2.0
        } else {
            (b.left + b.right) / 2.0
        };
        println!("{key}: the tile at {b:?}, clicked at ({x}, {middle})");
        self.click((x, middle));
        println!(
            "{key} after the click: {:?}, {}, {}",
            tile(key),
            shade(&["status"]),
            shade(&["qsState"])
        );
    }

    /// `details("")`: back from a tile's details to the tiles.
    fn back_from_details(&self) {
        assert_eq!(shade(&["details", ""]), "");
        assert!(
            wait_for(Duration::from_secs(5), || shade(&["status"])
                .ends_with(" -")),
            "the details did not close: {}",
            shade(&["status"])
        );
        sleep(Duration::from_millis(600));
    }

    /// The tile's row once `check` holds for it.
    fn expect_tile(&self, key: &str, check: impl Fn(&[String]) -> bool) -> Vec<String> {
        let mut row = Vec::new();
        let matched = wait_for(Duration::from_secs(15), || {
            row = tile(key).unwrap_or_default();
            row.len() == 5 && check(&row)
        });
        assert!(matched, "{key}: {row:?}\n{}", self.log());
        row
    }

    /// A key of the shell's settings or state, by its former dconf name under /org/hyperde/shell/.
    fn setting(&self, key: &str) -> Option<hypertk::gvariant::Variant> {
        common::shell_setting(&self.dir, &format!("/org/hyperde/shell/{key}"))
    }

    /// The shade's layer on its output (logical px; hyperctl gives global coordinates for a monitor not at the origin).
    fn shade_box(&self) -> Box2 {
        let layer = self.shade_layer().expect("the shade's layer");
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(self.screen.as_str()))
            .expect("the shade's monitor");
        let (origin_x, origin_y) = (
            monitor["x"].as_f64().unwrap_or(0.0),
            monitor["y"].as_f64().unwrap_or(0.0),
        );
        let local = |value: i32, origin: f64| {
            let value = f64::from(value);
            if value >= origin {
                value - origin
            } else {
                value
            }
        };
        let (left, top) = (local(layer.x, origin_x), local(layer.y, origin_y));
        Box2 {
            left,
            top,
            right: left + f64::from(layer.w),
            bottom: top + f64::from(layer.h),
        }
    }

    /// How many pixels of the shade's layer are within 6 of `colour`.
    fn count_in_shade(&self, colour: [u8; 3]) -> usize {
        let b = self.shade_box();
        let (width, height, rgba) = common::screenshot(&self.screen);
        let physical =
            |value: f64, limit: u32| ((value * self.scale).round().max(0.0) as u32).min(limit);
        let (x0, y0, x1, y1) = (
            physical(b.left, width),
            physical(b.top, height),
            physical(b.right, width),
            physical(b.bottom, height),
        );
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let at = ((y * width + x) * 4) as usize;
                if (0..3).all(|c| rgba[at + c].abs_diff(colour[c]) <= 6) {
                    count += 1;
                }
            }
        }
        count
    }
}

/// `editTap`'s `tile <key>` needs the dev functions; every test starts the shell with HYPER_SHELL_DEV=1.
fn row(
    key: &str,
    icon: &str,
    label: &str,
    secondary: &str,
    on: bool,
) -> impl Fn(&[String]) -> bool {
    let expected = [
        key.to_owned(),
        icon.to_owned(),
        label.to_owned(),
        secondary.to_owned(),
    ];
    move |row: &[String]| {
        row[..4] == expected[..]
            && row[4].split_whitespace().next() == Some(if on { "on" } else { "off" })
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn each_tile_shows_its_backend_and_a_tap_reaches_it() {
    let rig = Rig::start("tiles-display");
    // The fixtures' states (Dark theme on and Do Not Disturb off are the schema's defaults).
    rig.expect_tile("dark", row("dark", "contrast", "Dark theme", "On", true));
    rig.expect_tile(
        "dnd",
        row("dnd", "do_not_disturb_on", "Do Not Disturb", "Off", false),
    );
    rig.expect_tile(
        "flashlight",
        row("flashlight", "flashlight_off", "Flashlight", "", false),
    );
    // Auto-rotate: HyperWM reports no accelerometer in the rig (its tablet-mode state has no orientation), so the
    // tile is not offered.
    assert!(tile("rotation").is_none(), "{:?}", tiles());
    let keep = rig.expect_tile(
        "keep_awake",
        row("keep_awake", "local_cafe", "Keep awake", "Off", false),
    );
    assert!(keep[4].contains("details:"), "{keep:?}");
    // No power-profiles-daemon on the rig's bus: Battery Saver is not offered.
    assert!(tile("battery").is_none(), "{:?}", tiles());

    // Dark theme: a tap flips `dark-mode`.
    rig.show_only("dark");
    rig.tap("dark");
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .setting("dark-mode")
            .and_then(|value| value.as_bool())
            == Some(false)),
        "dark-mode did not turn off\n{}",
        rig.log()
    );
    rig.expect_tile("dark", row("dark", "contrast", "Dark theme", "Off", false));
    // And back (the details' colours below are the dark theme's).
    rig.tap("dark");
    rig.expect_tile("dark", row("dark", "contrast", "Dark theme", "On", true));
    assert!(wait_for(Duration::from_secs(10), || rig
        .setting("dark-mode")
        .and_then(|value| value.as_bool())
        == Some(true)));

    // Do Not Disturb: `do-not-disturb`.
    rig.show_only("dnd");
    rig.tap("dnd");
    assert!(wait_for(Duration::from_secs(10), || rig
        .setting("do-not-disturb")
        .and_then(|value| value.as_bool())
        == Some(true)));
    rig.expect_tile(
        "dnd",
        row("dnd", "do_not_disturb_on", "Do Not Disturb", "On", true),
    );

    // Flashlight: max_brightness written to the LED's file.
    rig.show_only("flashlight");
    rig.tap("flashlight");
    let brightness = rig.dir.join("sys/class/leds/white:torch/brightness");
    assert!(
        wait_for(Duration::from_secs(10), || std::fs::read_to_string(
            &brightness
        )
        .is_ok_and(|text| text.trim() == "255")),
        "the torch was not switched on\n{}",
        rig.log()
    );
    rig.expect_tile(
        "flashlight",
        row("flashlight", "flashlight_on", "Flashlight", "", true),
    );

    // Keep awake: a tap on its icon turns it on until turned off; while on the shell holds an idle inhibitor of the
    // compositor, which HyperWM takes (a refusal is logged).
    rig.show_only("keep_awake");
    rig.tap("keep_awake");
    rig.expect_tile(
        "keep_awake",
        row("keep_awake", "local_cafe", "Keeping awake", "On", true),
    );
    assert!(wait_for(Duration::from_secs(10), || rig
        .setting("keep-awake")
        .and_then(|value| value.as_bool())
        == Some(true)));
    assert!(
        wait_for(Duration::from_secs(5), || idle_status()["inhibited"]
            == true),
        "Keep awake holds an inhibitor: {}",
        idle_status()
    );
    assert_eq!(idle_status()["inhibitors"][0]["source"], "keep-awake");
    // Its details: "Until I turn it off" chosen (a row in the primary container).
    assert_eq!(shade(&["details", "keep_awake"]), "");
    assert!(wait_for(Duration::from_secs(5), || shade(&["status"])
        .ends_with(" keep_awake")));
    sleep(Duration::from_millis(600));
    assert!(rig.count_in_shade(baseline_dark("primaryContainer")) > 200);
    rig.back_from_details();
    rig.tap("keep_awake");
    rig.expect_tile(
        "keep_awake",
        row("keep_awake", "local_cafe", "Keep awake", "Off", false),
    );
    assert!(
        wait_for(Duration::from_secs(5), || idle_status()["inhibited"]
            == false),
        "Keep awake let its inhibitor go: {}",
        idle_status()
    );
    assert!(
        !rig.log().contains(KEEP_AWAKE_REFUSED),
        "HyperWM took the shell's idle inhibitor:\n{}",
        rig.log()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn night_light_in_the_nested_hyperwm() {
    let rig = Rig::start("tiles-display-night");
    // Night Light is offered only while an enabled output has a gamma table (OutputInfo::gamma_size above 0). The
    // rig's outputs are headless outputs nested in labwc: when HyperWM reports no gamma table on any of them, the
    // shell's log says so with each output's gamma_size, and the test fails with that environment reason instead of
    // passing on the missing tile.
    if !wait_for(Duration::from_secs(15), || tile("night").is_some()) {
        let log = rig.log();
        let evidence = log
            .lines()
            .rev()
            .find_map(|line| {
                line.split_once("night light: unavailable: no enabled output has a gamma table (")
                    .map(|(_, rest)| rest.trim_end_matches(')').to_owned())
            })
            .unwrap_or_else(|| {
                panic!(
                    "night: {:?} with no gamma evidence in the log:\n{log}",
                    tile("night")
                )
            });
        let monitors: Vec<String> = common::monitors()
            .iter()
            .map(|monitor| {
                format!(
                    "{} {}x{}@{}",
                    monitor["name"].as_str().unwrap_or("?"),
                    monitor["width"],
                    monitor["height"],
                    monitor["scale"]
                )
            })
            .collect();
        panic!(
            "no gamma ramps on the nested headless outputs (environment): {evidence}; monitors: {}",
            monitors.join(", ")
        );
    }
    // HyperWM offers gamma control (wlr-gamma-control) and CTM control: Night Light is offered.
    let night = rig.expect_tile(
        "night",
        row("night", "nightlight", "Night Light", "", false),
    );
    assert!(night[4].contains("details:"), "{night:?}");
    rig.show_only("night");
    rig.tap("night");
    rig.expect_tile("night", row("night", "nightlight", "Night Light", "", true));
    assert!(wait_for(Duration::from_secs(10), || rig
        .setting("night-light")
        .and_then(|value| value.as_bool())
        == Some(true)));
    sleep(Duration::from_millis(1000));
    let log = rig.log();
    // Which path the nested outputs took, as the compositor answered.
    let outputs: Vec<String> = common::monitors()
        .iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .collect();
    let untinted: Vec<&String> = outputs
        .iter()
        .filter(|output| log.contains(&format!("night light: {output} has no gamma table")))
        .collect();
    println!("night light: outputs without a gamma table (left untinted): {untinted:?}");
    assert!(
        untinted.len() < outputs.len(),
        "no output of the rig has a gamma table, so nothing was tinted:\n{log}"
    );
    for output in &outputs {
        assert!(
            !log.contains(&format!("night light: {output}: ")),
            "HyperWM refused {output}'s gamma table:\n{log}"
        );
    }
    assert!(
        !log.contains("night light: no output takes the tint"),
        "no output took the tint:\n{log}"
    );

    // Its details: the schedule "None" chosen; a custom schedule shows its times.
    assert_eq!(shade(&["details", "night"]), "");
    assert!(wait_for(Duration::from_secs(5), || shade(&["status"])
        .ends_with(" night")));
    sleep(Duration::from_millis(600));
    assert!(rig.count_in_shade(baseline_dark("primaryContainer")) > 200);
    rig.back_from_details();

    // Off: saved off, the tint released.
    rig.tap("night");
    rig.expect_tile(
        "night",
        row("night", "nightlight", "Night Light", "", false),
    );
    assert!(wait_for(Duration::from_secs(10), || rig
        .setting("night-light")
        .and_then(|value| value.as_bool())
        == Some(false)));
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_screen_effects_go_to_the_compositors_colour_matrix() {
    let rig = Rig::start("tiles-display-effects");
    let monitors = Value::Array(common::monitors());
    let outputs: SrgbOutputs = screen_shader::srgb_outputs(&monitors);
    println!("the rig's monitors in sRGB mode: {outputs:?}");
    if outputs.ids.is_empty() {
        // No monitor in sRGB mode: the effects' tiles are not offered.
        for key in ["inversion", "color_correction", "reduce_brightness"] {
            assert!(tile(key).is_none(), "{key}: {:?}", tiles());
        }
        return;
    }
    rig.expect_tile(
        "inversion",
        row(
            "inversion",
            "invert_colors_off",
            "Color inversion",
            "",
            false,
        ),
    );
    let correction = rig.expect_tile(
        "color_correction",
        row("color_correction", "palette", "Color correction", "", false),
    );
    assert!(correction[4].contains("details:"));
    rig.expect_tile(
        "reduce_brightness",
        row(
            "reduce_brightness",
            "brightness_low",
            "Extra dim",
            "",
            false,
        ),
    );
    let before = hyperctl(&["getoption", "decoration:screen_shader"]);

    // Extra dim: a scaling matrix, drawn by HyperWM's colour matrix (`Host::set_ctm`): no refusal, nothing logged as
    // not drawn.
    rig.show_only("reduce_brightness");
    rig.tap("reduce_brightness");
    rig.expect_tile("reduce_brightness", |row: &[String]| {
        row[0] == "reduce_brightness" && row[4].split_whitespace().next() == Some("on")
    });
    sleep(Duration::from_millis(1000));
    let log = rig.log();
    assert!(
        !log.contains("screen effects: HTK-"),
        "HyperWM refused a colour matrix:\n{log}"
    );
    assert!(!log.contains(NOT_DRAWN), "Extra dim is drawn:\n{log}");
    rig.tap("reduce_brightness");
    rig.expect_tile("reduce_brightness", |row: &[String]| {
        row[0] == "reduce_brightness" && row[4].split_whitespace().next() == Some("off")
    });

    // Color inversion: the tile follows the setting, but an inversion needs an offset and negative components, which
    // HyperWM's colour matrix does not take (and the embed contract has no other call to draw it): the shell says so
    // in its log, the compositor's screen shader stays as it was, and the tile, on, says it is not drawn
    // (shade/tiles/color_inversion_tile.rs NOT_DRAWN).
    rig.show_only("inversion");
    rig.tap("inversion");
    rig.expect_tile(
        "inversion",
        row(
            "inversion",
            "invert_colors",
            "Color inversion",
            "Not available here",
            true,
        ),
    );
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .log()
            .contains(&format!("screen effects: invert {NOT_DRAWN}"))),
        "the shell names why the effects are not drawn:\n{}",
        rig.log()
    );
    sleep(Duration::from_millis(1000));
    assert_eq!(
        shader_option(&hyperctl(&["getoption", "decoration:screen_shader"])),
        shader_option(&before),
        "the shell set no screen shader"
    );

    // Color correction: on. Its matrix goes to HyperWM's colour matrix unless it has a negative component; which of
    // the two happened is read from the shell's log, and the tile says "Not available here" exactly when it is not
    // drawn (it names the mode otherwise).
    rig.show_only("color_correction");
    rig.tap("color_correction");
    rig.expect_tile("color_correction", |row: &[String]| {
        row[0] == "color_correction" && row[4].split_whitespace().next() == Some("on")
    });
    sleep(Duration::from_millis(1000));
    let correction_drawn = !rig
        .log()
        .contains(&format!("screen effects: correction {NOT_DRAWN}"));
    let correction = rig.expect_tile("color_correction", |row: &[String]| {
        row[0] == "color_correction" && row[4].split_whitespace().next() == Some("on")
    });
    assert_eq!(
        correction[3] == "Not available here",
        !correction_drawn,
        "the tile says whether the correction is drawn: {correction:?}\n{}",
        rig.log()
    );
    // Its details: the chosen mode in the primary container.
    assert_eq!(shade(&["details", "color_correction"]), "");
    assert!(wait_for(Duration::from_secs(5), || shade(&["status"])
        .ends_with(" color_correction")));
    sleep(Duration::from_millis(600));
    assert!(rig.count_in_shade(baseline_dark("primaryContainer")) > 200);
    rig.back_from_details();

    // Everything off again: the shader set back to what it was before the first effect.
    rig.tap("color_correction");
    rig.expect_tile(
        "color_correction",
        row("color_correction", "palette", "Color correction", "", false),
    );
    rig.show_only("inversion");
    rig.tap("inversion");
    rig.expect_tile(
        "inversion",
        row(
            "inversion",
            "invert_colors_off",
            "Color inversion",
            "",
            false,
        ),
    );
    assert_eq!(
        shader_option(&hyperctl(&["getoption", "decoration:screen_shader"])),
        shader_option(&before),
        "the screen shader is as it was before the first effect"
    );
}
