// hyper-shell, no QML counterpart: HyperDE's settings in the rig (docs/SETTINGS.md section 13.2): the shell's IPC
// starts the settings application, which shows the one settings window (a toplevel of class `hyper-settings` in its
// own process); a second open raises it (HyperWM's active window) and changes the page, the quick settings' button
// opens it, HyperWM's dispatcher `hyper-shell settings toggle` opens and closes it, `close` closes it; the application
// is driven and read through its own IPC (`hyper-settings ipc settings`); the layout report needs
// `HYPER_SHELL_DEV=1`, the avatar opens Users, the search finds a row and highlights it, every category and page is
// visited with a screenshot (drawn, with rows, a hub's pages or an unavailable page's reason), a compositor option set
// on a page changes HyperWM's option and its line in hyperwm.lua and survives `hyperctl reload`, and the cursor and
// icon-theme effects (written into hyper-shell.lua) reach HyperWM (`setcursor` answered "ok") and the application's own
// App.
//
// Owner: settings-core.

mod common;
mod settings_support;

use std::process::{Child, Stdio};
use std::time::Duration;

use hyper_shell_logic::core::baseline;
use serde_json::Value;
use settings_support::{
    CloseSettingsOnDrop, Rect, click_in_window, click_on_output, clients, hyperctl, layout, option,
    report_row, settings, wait_for, window_screenshot,
};

/// A pointer-first desk (the rig has no touch screen).
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// The shell with the settings (and the shade for the button test), the layout report on.
fn start(dir: &std::path::Path, modules: &str) -> common::RunningShell {
    common::start_shell_in(
        dir,
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", modules),
        ],
        Duration::from_secs(40),
    )
}

/// Waits until the settings window is mapped (one client) and its report answers.
fn wait_open() {
    assert!(
        wait_for(Duration::from_secs(20), || clients().len() == 1
            && layout().is_object()),
        "the settings window did not open: {:?}",
        clients()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_ipc_opens_raises_and_closes_one_window() {
    let dir = common::test_dir("settings-core-ipc");
    let shell = start(&dir, "Settings");
    let _close = CloseSettingsOnDrop;
    // Before the first open no settings application runs: its own IPC has nobody to answer.
    assert_ne!(
        common::settings_ipc(&["current"]).0,
        0,
        "no settings application runs before the first open"
    );
    assert_eq!(settings("open", &[""]), "");
    wait_open();
    // The first category of section 4.1.
    assert_eq!(settings("current", &[]), "appearance");
    let report = layout();
    assert_eq!(report["page"], "appearance");
    assert!(
        report["sidebar"]
            .as_array()
            .is_some_and(|list| !list.is_empty())
    );
    // A second open raises the same window and changes the page.
    assert_eq!(settings("open", &["network"]), "");
    assert!(wait_for(Duration::from_secs(5), || settings(
        "current",
        &[]
    ) == "network"));
    assert_eq!(clients().len(), 1, "one window");
    // An unknown target: the shell answers '' once it sent the request (it runs on HyperWM's thread and never waits
    // for the application), and the application keeps its window and its page.
    assert_eq!(settings("open", &["no-such-page"]), "");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(clients().len(), 1);
    assert_eq!(settings("current", &[]), "network");
    // `pages` lists the shown pages as JSON.
    let pages: Value = serde_json::from_str(&settings("pages", &[])).expect("JSON");
    let ids: Vec<&str> = pages
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|page| page["id"].as_str())
        .collect();
    assert!(
        ids.contains(&"desktop/home") && ids.contains(&"advanced"),
        "{ids:?}"
    );
    // Back goes to the previous page; close closes.
    assert_eq!(settings("back", &[]), "true");
    assert!(wait_for(Duration::from_secs(5), || settings(
        "current",
        &[]
    ) == "appearance"));
    settings("close", &[]);
    assert!(
        wait_for(Duration::from_secs(10), || clients().is_empty()),
        "closed"
    );
    // The application quits with its window (hyper-settings' app.rs): its IPC has nobody to answer any more.
    assert!(
        wait_for(Duration::from_secs(5), || common::settings_ipc(&[
            "current"
        ])
        .0 != 0),
        "the settings application ended with its window"
    );
    // Toggle opens again at the start, then closes.
    settings("toggle", &[]);
    wait_open();
    settings("toggle", &[]);
    assert!(wait_for(Duration::from_secs(10), || clients().is_empty()));
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

/// The distinct colours of the content pane in the settings window's screenshot (`window_screenshot`'s PNG), sampled
/// every 4 px; an error says why it could not be read.
fn pane_colours(report: &Value, shot: &std::path::Path) -> Result<usize, String> {
    let pane = Rect::of(&report["pane"]).ok_or("no pane in the report")?;
    let file = std::fs::File::open(shot).map_err(|error| error.to_string())?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|error| error.to_string())?;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or("no buffer size")?];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    let channels = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        other => return Err(format!("an unexpected format {other:?}")),
    };
    let logical_width = report["width"].as_f64().unwrap_or(1.0).max(1.0);
    let scale = f64::from(info.width) / logical_width;
    let (width, height) = (info.width, info.height);
    let left = (pane.x * scale) as u32;
    let top = (pane.y * scale) as u32;
    let right = (((pane.x + pane.width) * scale) as u32).min(width);
    let bottom = (((pane.y + pane.height) * scale) as u32).min(height);
    let mut colours = std::collections::HashSet::new();
    for y in (top..bottom).step_by(4) {
        for x in (left..right).step_by(4) {
            let i = ((y * width + x) * channels) as usize;
            colours.insert([buffer[i], buffer[i + 1], buffer[i + 2]]);
        }
    }
    Ok(colours.len())
}

/// The client environment of a fixture window: the running shell's rig's.
fn client_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    common::passed_env()
}

/// A `hypertk-toplevel` of app id `class` (another window to take the focus), killed by its PID on drop.
struct OtherWindow(Child);

impl OtherWindow {
    fn open(class: &str) -> OtherWindow {
        let child = common::rig_command(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", class, "--title", class, "--color", "3050c0"])
        .args(["--size", "480x320", "--seconds", "120", "--shm"])
        .env_clear()
        .envs(client_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("hypertk-toplevel starts");
        let window = OtherWindow(child);
        assert!(
            wait_for(Duration::from_secs(20), || active_class() == class),
            "{class} is mapped and focused: {}",
            active_class()
        );
        window
    }
}

impl Drop for OtherWindow {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The class of HyperWM's active window (`hyperctl -j activewindow`).
fn active_class() -> String {
    settings_support::hyperctl_json(&["activewindow"])["class"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_second_open_raises_the_window() {
    let dir = common::test_dir("settings-core-raise");
    let shell = start(&dir, "Settings");
    let _close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &[""]), "");
    wait_open();
    assert!(wait_for(Duration::from_secs(5), || active_class()
        == settings_support::CLASS));
    // Another window takes the focus; a second open through the shell reaches the running application, which focuses
    // its window again (its own HyperWM IPC focuswindow: the embedded shell cannot mint an activation token) and shows
    // the page.
    let other = OtherWindow::open("settings-rig-other");
    assert_eq!(settings("open", &["network"]), "");
    assert!(
        wait_for(Duration::from_secs(8), || active_class()
            == settings_support::CLASS),
        "raised: the active window is {}",
        active_class()
    );
    assert_eq!(settings("current", &[]), "network");
    assert_eq!(clients().len(), 1, "one window");
    let pid = clients()[0]["pid"].as_i64().expect("its pid");
    assert_ne!(
        pid,
        i64::from(shell.pid()),
        "the settings application's own process holds the window, not the shell's"
    );
    let program = std::fs::read_link(format!("/proc/{pid}/exe")).expect("the window's program");
    assert_eq!(
        program.file_name().and_then(|name| name.to_str()),
        Some("hyper-settings"),
        "{}",
        program.display()
    );
    // With a caller's token the shell forwards it to the application; the page changes either way and no second window
    // opens. (A token HyperWM would honour needs a focused client to ask for it; the rig has none to hand.)
    drop(other);
    assert_eq!(
        settings("openWithToken", &["network/wifi", "rig-token"]),
        ""
    );
    assert!(wait_for(Duration::from_secs(5), || settings(
        "current",
        &[]
    ) == "network/wifi"));
    assert_eq!(clients().len(), 1);
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_layout_report_needs_the_dev_switch_and_the_avatar_opens_users() {
    // Without HYPER_SHELL_DEV=1 `layout` answers ''.
    let dir = common::test_dir("settings-core-nodev");
    let shell = common::start_shell_in(
        &dir,
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", "Settings"),
        ],
        Duration::from_secs(40),
    );
    let close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &["about"]), "");
    assert!(wait_for(Duration::from_secs(20), || clients().len() == 1));
    assert_eq!(settings("layout", &[]), "");
    assert_eq!(settings("current", &[]), "about");
    drop(close);
    assert!(wait_for(Duration::from_secs(10), || clients().is_empty()));
    drop(shell);
    // With it: the avatar (in the search field) opens Users.
    let dir = common::test_dir("settings-core-avatar");
    let _shell = start(&dir, "Settings");
    let _close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &["about"]), "");
    wait_open();
    let avatar = Rect::of(&layout()["avatar"]).expect("the avatar shows");
    click_in_window(avatar.centre());
    assert!(
        wait_for(Duration::from_secs(5), || settings("current", &[])
            == "users"),
        "{}",
        settings("current", &[])
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_cursor_and_icon_theme_effects_reach_the_compositor_and_the_settings() {
    const SIZE: &str = "/org/gnome/desktop/interface/cursor-size";
    const ICONS: &str = "/org/gnome/desktop/interface/icon-theme";
    let dir = common::test_dir("settings-core-effects");
    let _shell = start(&dir, "Settings");
    // An icon theme of the test's own in the home of the shell and of the application it starts (the icon theme
    // specification's `$HOME/.icons`): the rig's private `HOME`, which the rig creates afresh at every start, so the
    // theme is laid out once the shell runs. A theme that is not found leaves the App on 'hicolor'.
    let theme = std::path::Path::new(&common::rig_text("HOME")).join(".icons/rig-icons");
    std::fs::create_dir_all(&theme).expect("the theme's directory");
    std::fs::write(
        theme.join("index.theme"),
        "[Icon Theme]\nName=rig-icons\nComment=a test theme\nDirectories=\n",
    )
    .expect("index.theme");
    let _close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &["appearance/themes"]), "");
    wait_open();
    // The size alone, written into hyper-shell.lua by another process (this test) while the application runs: the
    // application applies it with HyperWM's `setcursor 32` (the session's theme kept), and HyperWM answers "ok".
    common::set_shell_setting(&dir, SIZE, hypertk::gvariant::Variant::Int32(32));
    let answered = |request: &str| {
        layout()["compositor"].as_array().is_some_and(|history| {
            history
                .iter()
                .any(|entry| entry["request"] == request && entry["answer"] == "ok")
        })
    };
    assert!(
        wait_for(Duration::from_secs(10), || answered("setcursor 32")),
        "{}",
        layout()["compositor"]
    );
    // The icon theme, written into hyper-shell.lua by another process (this test): the settings application's own App
    // takes it. (The shell follows the same key with its own watcher; no IPC of the shell reports its App's icon theme,
    // so that half is not observed here.)
    common::set_shell_setting(
        &dir,
        ICONS,
        hypertk::gvariant::Variant::String("rig-icons".into()),
    );
    assert!(
        wait_for(Duration::from_secs(10), || layout()["icon_theme"]
            == "rig-icons"),
        "{}",
        layout()["icon_theme"]
    );
    assert!(answered("icon theme rig-icons"));
    // Clean up: the keys go; the defaults are applied once (the session's cursor theme at 24).
    common::reset_shell_setting(&dir, SIZE);
    common::reset_shell_setting(&dir, ICONS);
    assert!(wait_for(Duration::from_secs(10), || answered(
        "setcursor 24"
    )));
}

/// A baseline dark role as RGB.
fn baseline_dark(role: &str) -> [u8; 3] {
    let hex = baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, colours)| colours[0])
        .expect("a baseline role");
    let value = u32::from_str_radix(&hex[1..], 16).expect("a hex colour");
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_quick_settings_button_opens_the_settings() {
    let dir = common::test_dir("settings-core-button");
    let shell = start(&dir, "Wallpaper,Notifications,Shade,Settings");
    let _close = CloseSettingsOnDrop;
    let monitor = common::monitors().into_iter().next().expect("an output");
    let name = monitor["name"].as_str().expect("its name").to_owned();
    let scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let (code, out) = common::ipc(&["shade", "openOn", &name, "quickSettings"]);
    assert_eq!((code, out.trim()), (0, ""));
    let layer = || {
        common::layers()
            .into_iter()
            .find(|layer| layer.output == name && layer.namespace == "hyper-shell:shade")
    };
    assert!(
        wait_for(Duration::from_secs(5), || layer().is_some()),
        "the shade shows"
    );
    std::thread::sleep(Duration::from_millis(1200));
    let shade = layer().expect("the shade's layer");
    let (output_x, output_y, _, _) = settings_support::monitor_box(&name);
    // The power button is the toolbar's rightmost `primaryContainer` disc (its target, 36 dp); the settings button is
    // one target and the 8 dp spacing left of it (docs/SETTINGS.md section 3.3, the toolbar's Row).
    let (width, height, pixels) = common::screenshot(&name);
    let wanted = baseline_dark("primaryContainer");
    let left = ((f64::from(shade.x) - output_x) * scale).max(0.0) as u32;
    let top = ((f64::from(shade.y) - output_y) * scale).max(0.0) as u32;
    let right = (((f64::from(shade.x + shade.w) - output_x) * scale) as u32).min(width);
    let bottom = ((((f64::from(shade.y) - output_y) + f64::from(shade.h) * 0.35) * scale) as u32)
        .min(height);
    let matches = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        (0..3).all(|c| pixels[i + c].abs_diff(wanted[c]) <= 6)
    };
    let mut hits: Vec<(u32, u32)> = Vec::new();
    for y in top..bottom {
        for x in left..right {
            if matches(x, y) {
                hits.push((x, y));
            }
        }
    }
    assert!(
        !hits.is_empty(),
        "the power button's colour in the shade's top"
    );
    let first_row = hits.iter().map(|(_, y)| *y).min().unwrap_or(0);
    let toolbar: Vec<(u32, u32)> = hits
        .iter()
        .copied()
        .filter(|(_, y)| *y < first_row + (80.0 * scale) as u32)
        .collect();
    let max_x = toolbar.iter().map(|(x, _)| *x).max().unwrap_or(0);
    let disc: Vec<(u32, u32)> = toolbar
        .iter()
        .copied()
        .filter(|(x, _)| *x + (100.0 * scale) as u32 >= max_x)
        .collect();
    let min_x = disc.iter().map(|(x, _)| *x).min().unwrap_or(0);
    let (min_y, max_y) = (
        disc.iter().map(|(_, y)| *y).min().unwrap_or(0),
        disc.iter().map(|(_, y)| *y).max().unwrap_or(0),
    );
    let diameter = f64::from(max_x - min_x + 1);
    let dp = diameter / 36.0;
    let centre_x = f64::from(min_x + max_x) / 2.0;
    let centre_y = f64::from(min_y + max_y) / 2.0;
    let settings_x = (centre_x - (36.0 + 8.0) * dp) / scale;
    click_on_output(&name, (settings_x, centre_y / scale));
    wait_open();
    // The gear started the settings application: a `hyper-settings` toplevel of its own process.
    let window = clients().into_iter().next().expect("the settings window");
    assert_eq!(window["class"], settings_support::CLASS, "{window}");
    let pid = window["pid"].as_i64().expect("its pid");
    assert_ne!(pid, i64::from(shell.pid()), "not the shell's process");
    // The shade closed.
    assert!(
        wait_for(Duration::from_secs(5), || layer().is_none()),
        "the shade closes"
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_search_finds_a_row_and_highlights_it() {
    let dir = common::test_dir("settings-core-search");
    let _shell = start(&dir, "Settings");
    let _close = CloseSettingsOnDrop;
    // The search is the application's own function: the application runs first (the shell's `settings open`).
    assert_eq!(settings("open", &[""]), "");
    wait_open();
    settings("search", &["proxy mode"]);
    let result = || {
        layout()["sidebar"].as_array().and_then(|results| {
            results
                .iter()
                .find(|result| result["id"] == "/system/proxy/mode")
                .cloned()
        })
    };
    assert!(
        wait_for(Duration::from_secs(5), || result().is_some()),
        "{}",
        layout()
    );
    let rect = Rect::of(&result().expect("the result")["rect"]).expect("its rectangle");
    click_in_window(rect.centre());
    assert!(wait_for(Duration::from_secs(5), || settings(
        "current",
        &[]
    ) == "network/proxy"));
    let row = report_row("/system/proxy/mode").expect("the row on screen");
    assert_eq!(row["highlighted"], Value::Bool(true), "{row}");
    // The search stays until back ends it.
    assert_eq!(layout()["search"], "proxy mode");
    assert_eq!(settings("back", &[]), "true");
    assert_eq!(layout()["search"], "");
    window_screenshot(&dir, "search-proxy");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn every_category_and_page_is_visited() {
    let dir = common::test_dir("settings-core-pages");
    let shell = start(&dir, "Settings");
    let _close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &[""]), "");
    wait_open();
    let report = layout();
    let categories: Vec<String> = report["sidebar"]
        .as_array()
        .expect("the categories")
        .iter()
        .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
        .collect();
    let pages: Value = serde_json::from_str(&settings("pages", &[])).expect("JSON");
    let mut targets = categories.clone();
    targets.extend(
        pages
            .as_array()
            .expect("the pages")
            .iter()
            .filter_map(|page| page["id"].as_str().map(str::to_owned)),
    );
    targets.dedup();
    for target in &targets {
        assert_eq!(settings("open", &[target]), "", "{target}");
        assert!(
            wait_for(Duration::from_secs(5), || settings("current", &[])
                == *target),
            "{target}"
        );
        std::thread::sleep(Duration::from_millis(700));
        let shot = window_screenshot(&dir, target);
        assert!(shot.is_file(), "{target}");
        let report = layout();
        assert_eq!(report["page"], target.as_str());
        assert_eq!(
            report["header"]["title"].as_str().map(str::is_empty),
            Some(false),
            "{target}"
        );
        // Something to show: rows, a hub's pages, or an unavailable page's reason (DMS's empty state).
        let count = |field: &str| report[field].as_array().map_or(0, Vec::len);
        let reason = report["unavailable"].as_str().unwrap_or_default();
        assert!(
            count("rows") > 0 || count("hub") > 0 || !reason.is_empty(),
            "{target}: no rows, no hub entries and no reason: {report}"
        );
        if !reason.is_empty() {
            assert_eq!(
                count("rows"),
                0,
                "{target}: an unavailable page shows only its reason"
            );
        }
        // The window is drawn: its content pane has the page's colours, not one flat colour.
        let colours = pane_colours(&report, &shot);
        assert!(
            colours.as_ref().is_ok_and(|count| *count >= 4),
            "{target}: the window looks blank: {colours:?}"
        );
    }
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
    println!(
        "visited {} targets; screenshots in {}",
        targets.len(),
        dir.display()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_compositor_option_is_written_to_hyperwm_lua_reaches_hyperwm_and_survives_a_reload() {
    const ROW: &str = "cursor.hide_on_key_press";
    let dir = common::test_dir("settings-core-compositor");
    let _shell = start(&dir, "Settings");
    let _close = CloseSettingsOnDrop;
    let before = option("cursor:hide_on_key_press");
    assert_eq!(settings("open", &[ROW]), "");
    wait_open();
    assert!(
        wait_for(Duration::from_secs(5), || report_row(ROW).is_some()),
        "{}",
        layout()
    );
    // After the page's enter transition (150 + 350 ms).
    std::thread::sleep(Duration::from_millis(700));
    let row = report_row(ROW).expect("the row");
    let expected = row["value"] != "true";
    let rect = Rect::of(&row["rect"]).expect("its rectangle");
    click_in_window(rect.centre());
    // The page writes the option into the rig's hyperwm.lua (HyperWM's main file, which the rig wrote at the start).
    let written = format!("{expected}");
    assert!(
        wait_for(Duration::from_secs(5), || {
            let text = common::hyperwm_config_text();
            text.lines()
                .any(|line| line.contains("hide_on_key_press") && line.contains(written.as_str()))
        }),
        "the option in hyperwm.lua:\n{}",
        common::hyperwm_config_text()
    );
    // HyperWM reloads by itself and `getoption` shows the value (a boolean option answers with `bool`, or `int` 0/1).
    let is_expected = || {
        let value = option("cursor:hide_on_key_press");
        value.as_bool().or_else(|| value.as_i64().map(|n| n != 0)) == Some(expected)
    };
    assert!(
        wait_for(Duration::from_secs(8), is_expected),
        "HyperWM's option: {} (before {before}); the row now: {}; the settings' compositor history: {}",
        option("cursor:hide_on_key_press"),
        report_row(ROW).unwrap_or_default(),
        layout()["compositor"]
    );
    // `hyperctl reload` re-reads the files: the value stays.
    assert_eq!(hyperctl(&["reload"]).trim(), "ok");
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        wait_for(Duration::from_secs(8), is_expected),
        "kept over the reload: {}",
        option("cursor:hide_on_key_press")
    );
    assert!(
        common::hyperctl(&["configerrors"])
            .lines()
            .all(|line| !line.contains("hyperwm.lua")),
        "HyperWM refused none of hyperwm.lua: {}",
        common::hyperctl(&["configerrors"])
    );
}

// HyperWM's dispatcher `hyper-shell` with the shell's `settings toggle` (what a key binding runs): the first opens the
// settings application's window, the second closes it.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_settings_toggle_dispatcher_opens_and_closes_the_settings() {
    let dir = common::test_dir("settings-core-dispatcher");
    let shell = start(&dir, "Settings");
    let _close = CloseSettingsOnDrop;
    assert!(clients().is_empty(), "no settings window at first");
    let answer = hyperctl(&["dispatch", "hyper-shell", "settings toggle"]);
    assert_eq!(answer.trim(), "ok", "{answer}");
    wait_open();
    assert_eq!(clients()[0]["class"], settings_support::CLASS);
    let answer = hyperctl(&["dispatch", "hyper-shell", "settings toggle"]);
    assert_eq!(answer.trim(), "ok", "{answer}");
    assert!(
        wait_for(Duration::from_secs(10), || clients().is_empty()),
        "the second toggle closes the window: {:?}",
        clients()
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}
