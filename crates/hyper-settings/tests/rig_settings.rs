// hyper-shell, no QML counterpart: the application in the rig: start, open, a value changed and read back, the search, the second instance, the Advanced page (docs/SETTINGS.md section 12.3).
//
// Owner: settings-core. Rig instance: `settings-core`.

mod common;

use std::time::{Duration, Instant};

use common::{RunningSettings, SETTLES, hyprctl, monitors, settings_clients};
use hypertk::dconf::Variant;
use serde_json::Value;

/// The row of a key in a report.
fn row<'a>(report: &'a Value, key: &str) -> Option<&'a Value> {
    report["rows"]
        .as_array()?
        .iter()
        .find(|row| row["key"] == key || row["id"] == key)
}

/// Waits until gsettings prints `expected` (or is unusable: then only `dconf_read` is checked by the caller).
fn wait_gsettings(app: &RunningSettings, schema: &str, key: &str, expected: &str) {
    let deadline = Instant::now() + SETTLES;
    loop {
        match app.gsettings_get(schema, key) {
            None => return,
            Some(value) if value == expected => return,
            Some(value) => {
                assert!(
                    Instant::now() < deadline,
                    "gsettings get {schema} {key}: {value}, not {expected}"
                );
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The window appears in `hyprctl clients` with class `hyper-settings`, title `Settings`, and the report lists both navigation groups and `advanced`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn starts_and_shows_the_window() {
    let app = RunningSettings::start("starts", &[], &[]);
    let clients = settings_clients();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0]["title"], "Settings");
    let report = app.wait_layout(|report| !report["nav"].as_array().is_none_or(Vec::is_empty));
    let ids: Vec<&str> = report["nav"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert!(ids.iter().any(|id| id.starts_with("shell/")), "{ids:?}");
    // The list may scroll: the compositor's pages and Advanced are in the page list `--pages` prints.
    let (status, pages) = app.run(&["--pages"]);
    assert_eq!(status, 0);
    assert!(pages.lines().any(|line| line.starts_with("compositor/")));
    assert!(pages.lines().any(|line| line == "advanced\tAdvanced"));
    assert!(report["width"].as_f64().unwrap() > 0.0);
}

/// `hyper-settings compositor/decoration` shows that page; `ipc settings open shell/display` answers '' and shows it; an unknown target answers `no page or key bogus`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn opens_a_page_from_the_command_line_and_ipc() {
    let app = RunningSettings::start("opens", &["compositor/decoration"], &[]);
    app.wait_layout(|report| report["page"] == "compositor/decoration");
    assert_eq!(
        app.ipc("current", &[]),
        (0, "compositor/decoration\n".to_owned())
    );
    assert_eq!(app.ipc("open", &["shell/display"]), (0, "\n".to_owned()));
    app.wait_layout(|report| report["page"] == "shell/display");
    assert_eq!(
        app.ipc("open", &["bogus"]),
        (0, "no page or key bogus\n".to_owned())
    );
    assert_eq!(app.ipc("current", &[]), (0, "shell/display\n".to_owned()));
}

/// A click on the row `/org/hyperde/hyperwm/animations/enabled` (page compositor/animations) → `gsettings get org.hyperde.hyperwm.animations enabled` prints `false`, and the report's value is `false`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn a_switch_click_is_written_to_dconf() {
    const KEY: &str = "/org/hyperde/hyperwm/animations/enabled";
    let app = RunningSettings::start("switch", &[KEY], &[]);
    let report = app.wait_layout(|report| row(report, KEY).is_some());
    let target = row(&report, KEY).unwrap();
    assert_eq!(target["value"], "true");
    app.click_rect(&target["control"]);
    app.wait_dconf(KEY, Some(Variant::Boolean(false)));
    wait_gsettings(&app, "org.hyperde.hyperwm.animations", "enabled", "false");
    app.wait_layout(|report| row(report, KEY).is_some_and(|row| row["value"] == "false"));
}

/// Typing `border size` into the search bar lists a result leading to `/org/hyperde/hyperwm/general/border-size`; clicking it opens compositor/gaps with that row in view.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn the_search_finds_a_key() {
    const KEY: &str = "/org/hyperde/hyperwm/general/border-size";
    let app = RunningSettings::start("search", &[], &[]);
    let report = app.wait_layout(|report| report["search_field"].is_object());
    app.click_rect(&report["search_field"]);
    app.keys(&["type", "border size"]);
    let report = app.wait_layout(|report| {
        report["results"]
            .as_array()
            .is_some_and(|results| results.iter().any(|result| result["id"] == KEY))
    });
    assert_eq!(report["search"], "border size");
    let result = report["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["id"] == KEY)
        .unwrap()
        .clone();
    assert_eq!(result["target"], "row");
    assert_eq!(result["page"], "compositor/gaps");
    app.click_rect(&result["rect"]);
    let report =
        app.wait_layout(|report| report["page"] == "compositor/gaps" && row(report, KEY).is_some());
    assert_eq!(report["location"], "page");
}

/// On `advanced`, filter `scroll-event-delay` (range 0..2000: a spin box), its + button → `gsettings get org.hyperde.hyperwm.binds scroll-event-delay` prints `int64 301` (gsettings annotates int64); the reset button → gsettings prints `int64 300` (the default) and `dconf_read` is `None`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn the_advanced_page_edits_and_resets_a_key() {
    const KEY: &str = "/org/hyperde/hyperwm/binds/scroll-event-delay";
    let app = RunningSettings::start("advanced", &["advanced"], &[]);
    let report = app.wait_layout(|report| report["advanced_filter"].is_object());
    app.click_rect(&report["advanced_filter"]);
    app.keys(&["type", "scroll-event-delay"]);
    let report = app.wait_layout(|report| {
        report["rows"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
            && row(report, KEY).is_some()
    });
    let increment = row(&report, KEY).unwrap()["parts"]["increment"].clone();
    app.click_rect(&increment);
    app.wait_dconf(KEY, Some(Variant::Int64(301)));
    wait_gsettings(
        &app,
        "org.hyperde.hyperwm.binds",
        "scroll-event-delay",
        // gsettings prints an int64 with its type (g_variant_print with type annotations).
        "int64 301",
    );
    let report = app.wait_layout(|report| {
        row(report, KEY)
            .is_some_and(|row| row["value"] == "301" && row["parts"]["reset"].is_object())
    });
    let reset = row(&report, KEY).unwrap()["parts"]["reset"].clone();
    app.click_rect(&reset);
    app.wait_dconf(KEY, None);
    wait_gsettings(
        &app,
        "org.hyperde.hyperwm.binds",
        "scroll-event-delay",
        "int64 300",
    );
    app.wait_layout(|report| row(report, KEY).is_some_and(|row| row["value"] == "300"));
}

/// `hyper-settings compositor/cursor` while one runs exits 0 and the running window shows compositor/cursor; only one client of class `hyper-settings`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn a_second_start_opens_in_the_running_window() {
    let app = RunningSettings::start("second", &[], &[]);
    let (status, _) = app.run(&["compositor/cursor"]);
    assert_eq!(status, 0, "{}", app.log());
    app.wait_layout(|report| report["page"] == "compositor/cursor");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(settings_clients().len(), 1);
}

/// `gsettings set org.hyperde.hyperwm.general border-size 7` in the private environment → the row's report value is `7` within `SETTLES`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn an_external_change_shows_at_once() {
    const KEY: &str = "/org/hyperde/hyperwm/general/border-size";
    let app = RunningSettings::start("external", &[KEY], &[]);
    app.wait_layout(|report| row(report, KEY).is_some_and(|row| row["value"] == "1"));
    match app.gsettings(&["set", "org.hyperde.hyperwm.general", "border-size", "7"]) {
        Ok(_) => {}
        Err(reason) => {
            // Without gsettings the same change comes from another dconf client.
            println!("skipped gsettings: {reason}");
            app.dconf_write(KEY, Some(Variant::Int64(7)));
        }
    }
    app.wait_layout(|report| row(report, KEY).is_some_and(|row| row["value"] == "7"));
}

/// The px per dp the shell's density model (hyper-shell-logic's `density::measure`, as `ScreenProfile` feeds it) gives
/// for a monitor of `hyprctl monitors -j`, without diagonals and at display size 1.
fn monitor_dp(monitor: &Value) -> f64 {
    use hyper_shell_logic::core::density;
    let number = |name: &str| monitor[name].as_f64().unwrap_or(0.0);
    let (width, height, scale) = (number("width"), number("height"), number("scale"));
    let (logical_width, logical_height) = if monitor["transform"].as_i64().unwrap_or(0) & 1 == 1 {
        (height / scale, width / scale)
    } else {
        (width / scale, height / scale)
    };
    density::measure(&density::Input {
        mode_width: Some(width),
        mode_height: Some(height),
        mm_width: Some(number("physicalWidth")),
        mm_height: Some(number("physicalHeight")),
        logical_width,
        logical_height,
        scale: Some(scale),
        diagonal: Some(0.0),
        user_scale: Some(1.0),
    })
    .px_per_dp
}

/// Puts a monitor's scale back when the test ends (also when it fails): the rig runs the next tests.
struct ScaleGuard {
    output: String,
    scale: f64,
}

impl ScaleGuard {
    fn set(output: &str, scale: f64) -> String {
        hyprctl(&[
            "eval",
            &format!(
                r#"hl.monitor({{ output = "{output}", mode = "preferred", position = "auto", scale = {scale} }})"#
            ),
        ])
    }
}

impl Drop for ScaleGuard {
    fn drop(&mut self) {
        ScaleGuard::set(&self.output, self.scale);
    }
}

/// The density follows the window's monitor (section 7.3): a new scale of that monitor (a monitor rule) changes the
/// report's `dp` to what the density model gives for the monitor; review regression: Hyprland's monitors were read
/// again only for a screen they did not list, so the old scale stayed.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-settings -- --ignored --test-threads=1"]
fn the_density_follows_a_new_scale_of_the_monitor() {
    let app = RunningSettings::start("density", &[], &[]);
    let report = app.wait_layout(|report| report["dp"].as_f64().is_some());
    let client = settings_clients()
        .into_iter()
        .find(|client| client["pid"].as_u64() == Some(u64::from(app.pid())))
        .expect("the window is a client");
    let monitor = monitors()
        .into_iter()
        .find(|monitor| monitor["id"] == client["monitor"])
        .expect("the window's monitor");
    let output = monitor["name"].as_str().unwrap_or_default().to_owned();
    let before = monitor_dp(&monitor);
    let dp = report["dp"].as_f64().unwrap();
    assert!(
        (dp - before).abs() < 1e-3,
        "dp {dp}, the model gives {before} on {output}"
    );
    let old_scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let new_scale = if (old_scale - 2.0).abs() < 1e-6 {
        1.0
    } else {
        2.0
    };
    let _guard = ScaleGuard {
        output: output.clone(),
        scale: old_scale,
    };
    let answer = ScaleGuard::set(&output, new_scale);
    let deadline = Instant::now() + SETTLES;
    let rescaled = loop {
        let current = monitors()
            .into_iter()
            .find(|monitor| monitor["name"] == output.as_str())
            .expect("the monitor stays");
        if (current["scale"].as_f64().unwrap_or(0.0) - new_scale).abs() < 1e-6 {
            break current;
        }
        assert!(
            Instant::now() < deadline,
            "{output} did not take scale {new_scale}: {answer}"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    let after = monitor_dp(&rescaled);
    assert!(
        (after - before).abs() > 1e-3,
        "the model gives {before} at both scales"
    );
    app.wait_layout(|report| {
        report["dp"]
            .as_f64()
            .is_some_and(|dp| (dp - after).abs() < 1e-3)
    });
}
