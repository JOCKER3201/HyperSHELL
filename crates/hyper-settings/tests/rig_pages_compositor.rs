// hyper-shell, no QML counterpart: the compositor's pages in the rig (docs/SETTINGS.md section 12.3).
//
// Owner: settings-pages-compositor. Rig instance: `settings-pages-compositor`.

mod common;

use std::time::{Duration, Instant};

use common::{RunningSettings, SETTLES};
use hypertk::dconf::Variant;
use serde_json::Value;

/// The report's row with this id (a key's path for an automatic row).
fn row<'a>(report: &'a Value, id: &str) -> Option<&'a Value> {
    report["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == id)
}

/// Opens a page or key through IPC, once the window is up (a target given on the command line is revealed while the window
/// still gets its size).
fn open(app: &RunningSettings, target: &str) {
    let (status, answer) = app.ipc("open", &[target]);
    assert_eq!(status, 0, "ipc settings open {target}");
    assert_eq!(answer.trim(), "", "ipc settings open {target}");
}

/// Waits until gsettings prints `expected` (or is unusable: then only the dconf read of the caller counts).
fn wait_gsettings(app: &RunningSettings, schema: &str, key: &str, expected: &str) {
    let deadline = Instant::now() + SETTLES;
    loop {
        match app.gsettings_get(schema, key) {
            None => return,
            Some(value) if value == expected => return,
            Some(value) => assert!(
                Instant::now() < deadline,
                "gsettings get {schema} {key}: {value}, not {expected}"
            ),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The rectangle of a part of a report row.
fn part<'a>(row: &'a Value, name: &str) -> &'a Value {
    &row["parts"][name]
}

/// On compositor/decoration a click on `Blur` (`/org/hyperde/hyperwm/decoration/blur/enabled`) → gsettings prints `false`; the blur rows that depend on it report `enabled: false`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn the_decoration_page_turns_blur_off() {
    const BLUR: &str = "/org/hyperde/hyperwm/decoration/blur/enabled";
    const SIZE: &str = "/org/hyperde/hyperwm/decoration/blur/size";
    // Opening the key through IPC shows its page with the row in view.
    let app = RunningSettings::start("pages-compositor-blur", &["compositor/decoration"], &[]);
    open(&app, BLUR);
    let report =
        app.wait_layout(|report| row(report, BLUR).is_some() && row(report, SIZE).is_some());
    assert_eq!(report["page"], "compositor/decoration");
    assert_eq!(row(&report, BLUR).unwrap()["value"], "true");
    assert_eq!(row(&report, SIZE).unwrap()["enabled"], true);
    app.click_rect(&row(&report, BLUR).unwrap()["control"]);
    let report = app.wait_layout(|report| {
        row(report, BLUR).is_some_and(|row| row["value"] == "false")
            && row(report, SIZE).is_some_and(|row| row["enabled"] == false)
    });
    // The switch itself stays usable, as do rows that do not depend on blur.
    assert_eq!(row(&report, BLUR).unwrap()["enabled"], true);
    app.wait_dconf(BLUR, Some(Variant::Boolean(false)));
    wait_gsettings(
        &app,
        "org.hyperde.hyperwm.decoration.blur",
        "enabled",
        "false",
    );
}

/// On compositor/gaps a click at the right end of `Border size`'s slider track → gsettings `get org.hyperde.hyperwm.general border-size` prints the range's maximum as `int64 20` (the key is a 64-bit integer, which gsettings annotates).
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn a_slider_drag_writes_the_value() {
    const BORDER: &str = "/org/hyperde/hyperwm/general/border-size";
    let app = RunningSettings::start("pages-compositor-slider", &["compositor/gaps"], &[]);
    open(&app, BORDER);
    let report = app.wait_layout(|report| row(report, BORDER).is_some());
    assert_eq!(report["page"], "compositor/gaps");
    assert_eq!(
        row(&report, BORDER).unwrap()["value"],
        "1",
        "the schema's default"
    );
    let track = part(row(&report, BORDER).unwrap(), "track").clone();
    assert!(track.is_object(), "a slider reports its track: {report}");
    // One pixel inside the right end of the track.
    let (x, y, width, height) = (
        track["x"].as_f64().unwrap(),
        track["y"].as_f64().unwrap(),
        track["width"].as_f64().unwrap(),
        track["height"].as_f64().unwrap(),
    );
    app.click(x + width - 1.0, y + height / 2.0);
    app.wait_layout(|report| row(report, BORDER).is_some_and(|row| row["value"] == "20"));
    // The range is 0..20 in the schema.
    app.wait_dconf(BORDER, Some(Variant::Int64(20)));
    // The key is a 64-bit integer: gsettings annotates its type.
    wait_gsettings(
        &app,
        "org.hyperde.hyperwm.general",
        "border-size",
        "int64 20",
    );
}

/// On compositor/cursor the menu of `/org/hyperde/hyperwm/cursor/no-hardware-cursors`, its second item → gsettings prints that nick (quoted).
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn a_choice_menu_writes_the_nick() {
    const CURSORS: &str = "/org/hyperde/hyperwm/cursor/no-hardware-cursors";
    let app = RunningSettings::start("pages-compositor-menu", &["compositor/cursor"], &[]);
    open(&app, CURSORS);
    let report = app.wait_layout(|report| row(report, CURSORS).is_some());
    assert_eq!(report["page"], "compositor/cursor");
    assert_eq!(
        row(&report, CURSORS).unwrap()["value"],
        "'Auto'",
        "the schema's default"
    );
    app.click_rect(&row(&report, CURSORS).unwrap()["control"]);
    let report = app.wait_layout(|report| report["overlay"] == "menu");
    // The schema's enum order: Disabled, Enabled, Auto.
    let labels: Vec<&str> = report["menu"]
        .as_array()
        .expect("the menu's items")
        .iter()
        .map(|item| item["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Disabled", "Enabled", "Auto"]);
    app.click_rect(&report["menu"][1]["rect"]);
    app.wait_layout(|report| row(report, CURSORS).is_some_and(|row| row["value"] == "'Enabled'"));
    app.wait_dconf(CURSORS, Some(Variant::String("Enabled".to_owned())));
    wait_gsettings(
        &app,
        "org.hyperde.hyperwm.cursor",
        "no-hardware-cursors",
        "'Enabled'",
    );
}
