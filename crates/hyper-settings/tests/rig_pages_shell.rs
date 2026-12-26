// hyper-shell, no QML counterpart: the shell's pages in the rig (docs/SETTINGS.md section 12.3).
//
// Owner: settings-pages-shell. Rig instance: `settings-pages-shell`.

mod common;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{RunningSettings, SETTLES};
use hyper_shell_logic::core::baseline::ROLES;
use hypertk::dconf::Variant;
use serde_json::Value;

/// The report's row with this id (a key's path for an automatic row).
fn row<'a>(report: &'a Value, id: &str) -> Option<&'a Value> {
    report["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == id)
}

/// A baseline role's colour in the dark (`0`) or light (`1`) mode, as bytes.
fn baseline(role: &str, mode: usize) -> [u8; 3] {
    let (_, colours) = ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .unwrap_or_else(|| panic!("a baseline role {role}"));
    let text = colours[mode].trim_start_matches('#');
    let byte = |at: usize| u8::from_str_radix(&text[at..at + 2], 16).expect("a hex colour");
    [byte(0), byte(2), byte(4)]
}

/// The pixel at the window-local point (`x`, `y`) in the compositor's layout, read with the rig's grim as a one-pixel
/// PPM (`grim -g "X,Y 1x1" -t ppm -`).
fn window_pixel(app: &RunningSettings, x: f64, y: f64) -> [u8; 3] {
    let (at_x, at_y, _, _) = app.window_rect();
    let region = format!("{},{} 1x1", (at_x + x).round(), (at_y + y).round());
    let program = std::env::var_os("HYPERTK_RIG_GRIM").unwrap_or_else(|| "grim".into());
    let mut command = Command::new(program);
    command
        .args(["-g", &region, "-t", "ppm", "-"])
        .env_clear()
        .stdin(Stdio::null());
    for name in ["PATH", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let output = command.output().expect("grim runs");
    assert!(
        output.status.success(),
        "grim: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // "P6\n1 1\n255\n" and the three bytes of the pixel.
    let data = output.stdout;
    assert!(
        data.starts_with(b"P6"),
        "a binary PPM, got {} bytes",
        data.len()
    );
    let pixel = &data[data.len() - 3..];
    [pixel[0], pixel[1], pixel[2]]
}

/// Whether every channel is within `tolerance` of the colour.
fn near(pixel: [u8; 3], colour: [u8; 3], tolerance: u8) -> bool {
    pixel
        .iter()
        .zip(colour)
        .all(|(have, want)| have.abs_diff(want) <= tolerance)
}

/// Polls the window's pixel until it is near `colour` (the theme regenerates a moment after the key changes).
fn wait_pixel(app: &RunningSettings, x: f64, y: f64, colour: [u8; 3]) {
    let deadline = Instant::now() + SETTLES;
    loop {
        let pixel = window_pixel(app, x, y);
        if near(pixel, colour, 2) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the pixel is {pixel:?}, not {colour:?}\n{}",
            app.log()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// On shell/wallpaper a click on `Dark theme` (`/org/hyperde/shell/dark-mode`) → gsettings prints `false`, and a grim screenshot of the window's background equals the baseline light `surface` (#fdf7ff, hyper-shell-logic's `core::baseline::ROLES`) within 2 per channel.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn dark_theme_off_turns_the_window_light() {
    const DARK: &str = "/org/hyperde/shell/dark-mode";
    // The colours come before the video wallpaper's rows, so the row is on the page's first screen.
    let app = RunningSettings::start("pages-shell-dark", &["shell/wallpaper"], &[]);
    let report = app.wait_layout(|report| row(report, DARK).is_some());
    assert_eq!(report["page"], "shell/wallpaper");
    assert_eq!(
        row(&report, DARK).unwrap()["value"],
        "true",
        "the schema's default"
    );
    // The window's background is `surface`: the 12 dp margin at the navigation pane's start shows it. The pixel is
    // read at 4 logical pixels from the window's left edge, half way down.
    let height = report["height"].as_f64().expect("the window's height");
    wait_pixel(&app, 4.0, height / 2.0, baseline("surface", 0));
    app.click_rect(&row(&report, DARK).unwrap()["control"]);
    app.wait_layout(|report| row(report, DARK).is_some_and(|row| row["value"] == "false"));
    app.wait_dconf(DARK, Some(Variant::Boolean(false)));
    if let Some(printed) = app.gsettings_get("org.hyperde.shell", "dark-mode") {
        assert_eq!(printed, "false");
    }
    wait_pixel(&app, 4.0, height / 2.0, baseline("surface", 1));
}

/// On shell/notifications a click on `Do Not Disturb` → gsettings `get org.hyperde.shell do-not-disturb` prints `true`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn do_not_disturb_is_written() {
    const DND: &str = "/org/hyperde/shell/do-not-disturb";
    let app = RunningSettings::start("pages-shell-dnd", &["shell/notifications"], &[]);
    let report = app.wait_layout(|report| row(report, DND).is_some());
    assert_eq!(report["page"], "shell/notifications");
    assert_eq!(
        row(&report, DND).unwrap()["value"],
        "false",
        "the schema's default"
    );
    app.click_rect(&row(&report, DND).unwrap()["control"]);
    app.wait_layout(|report| row(report, DND).is_some_and(|row| row["value"] == "true"));
    app.wait_dconf(DND, Some(Variant::Boolean(true)));
    if let Some(printed) = app.gsettings_get("org.hyperde.shell", "do-not-disturb") {
        assert_eq!(printed, "true");
    }
    // A change from outside (another program writing the key) shows in the row.
    app.dconf_write(DND, Some(Variant::Boolean(false)));
    app.wait_layout(|report| row(report, DND).is_some_and(|row| row["value"] == "false"));
}

/// On shell/display a click at the slider's right end → `display-size` reads the designed maximum.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn display_size_slider_writes_a_step() {
    const SIZE: &str = "/org/hyperde/shell/display-size";
    let app = RunningSettings::start("pages-shell-size", &["shell/display"], &[]);
    let report = app.wait_layout(|report| row(report, SIZE).is_some());
    assert_eq!(report["page"], "shell/display");
    assert_eq!(
        row(&report, SIZE).unwrap()["value"],
        "1.0",
        "the schema's default"
    );
    let track = row(&report, SIZE).unwrap()["parts"]["track"].clone();
    assert!(track.is_object(), "a slider reports its track: {report}");
    let number = |name: &str| track[name].as_f64().unwrap();
    // One pixel inside the right end of the track.
    app.click(
        number("x") + number("width") - 1.0,
        number("y") + number("height") / 2.0,
    );
    // The designed range is 0.5 to 2.0 (docs/SETTINGS.md section 4.6).
    app.wait_layout(|report| row(report, SIZE).is_some_and(|row| row["value"] == "2.0"));
    app.wait_dconf(SIZE, Some(Variant::Double(2.0)));
    if let Some(printed) = app.gsettings_get("org.hyperde.shell", "display-size") {
        assert_eq!(printed, "2.0");
    }
}
