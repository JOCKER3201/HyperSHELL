// hyper-shell, no QML counterpart: rig tests of all apps (Modules/AppDrawer) on the rig's first output: `ipc shell
// drawer` maps all apps' window on the overlay layer and `appdrawer state` reaches open at progress 1; a search played
// by IPC and Enter start the first result (a fixture application, seen in `hyperctl clients`) and close all apps;
// typing through hypertk-keyboard filters the same way; with 40 fixture applications a wheel scroll of hypertk-pointer
// over the grid moves it (the grid's pixels change and the line under the header appears); hypertk-pointer's mouse drag
// of a cell onto the dock pins the app (docs/SHELL-P3.md, "Tests"). The open test also checks on every output that the
// grid's metrics in `appdrawer state` follow the 16:9 rule: the grid stands in a box of min(available width,
// screen height × 16 / 9) centred in all apps' area, and its columns are those a 16:9 screen of that height has.
//
// Expected geometry comes from hyper-shell-logic (`density`, `profile`, `all_apps_layout`: the verified port of the
// QML's JS) with the output as `hyperctl monitors -j` reports it; the dock's rect and items from `home state`. The
// fixture applications run `hypertk-toplevel` (`$HYPERTK_TOPLEVEL`, else HyperTK's target directory beside this
// workspace) with their own app ids for 30 s; the test stops the ones still running by their PIDs. Programs:
// `$HYPERTK_POINTER`, `$HYPERTK_KEYBOARD`, else HyperTK's target directory. `common::start_shell` starts the shell as
// the compositor of a rig of its own.
//
// The owner's newest changes (docs/NEXT-PORT.md section 6, the owner's notes, entries 19, 20 and 23), with a
// touch-only shell and the first output of the test's rig set to the test's size: on a 10.1-inch 800 x 1280 portrait
// output with the dock at the bottom, `appdrawer drag` from 55 px up is the dock's and opens all apps (the pull from
// the lowest 18 px is HyperWM's navigation gesture, not the shell's); on a 13.3-inch 1366 x 768 landscape output with
// the dock on the right, a pull in from 3 px off the right edge opens all apps; at home, all apps pulled in from the
// desktop settles open and the desktop stays over the windows.
//
// Owner: p3-drawer-navigation; the owner's newest changes: next-p3 (docs/NEXT-PORT.md).

mod common;

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::app_drawer::all_apps_layout::{self, DockEdge, Layout};
use hyper_shell_logic::core::density::{self, Input};
use hyper_shell_logic::core::profile::{self, Bands, Edge, Inputs};
use hyper_shell_logic::geometry::Rect;
use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
const DESK: Inputs = Inputs {
    touch: false,
    pointer: true,
    keyboard: true,
    tablet_mode: false,
};

/// The rig's first output with what ScreenProfile.qml and DrawerContent.qml compute for it.
struct Screen {
    name: String,
    width: f64,
    height: f64,
    scale: f64,
    /// All apps' area (`profile.drawerArea`).
    area: Rect,
    /// All apps' layout (`metrics`).
    layout: Layout,
    px_per_dp: f64,
    metrics_scale: f64,
}

impl Screen {
    fn first() -> Screen {
        Screen::of(common::monitors().into_iter().next().expect("a monitor"))
    }

    /// The rig's output named `name`.
    fn named(name: &str) -> Screen {
        Screen::of(
            common::monitors()
                .into_iter()
                .find(|monitor| monitor["name"].as_str() == Some(name))
                .unwrap_or_else(|| panic!("no monitor {name}")),
        )
    }

    /// An output as `hyperctl monitors -j` reports it.
    fn of(monitor: Value) -> Screen {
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
        let layout = profile::profile(&metrics, &DESK);
        let frame = profile::snap(layout.frame_thickness, metrics.scale);
        let bands = Bands {
            top: frame.max(layout.panel_height),
            bottom: frame,
            left: frame,
            right: frame,
        };
        let edge = profile::dock_edge(width, height, None);
        let area = profile::drawer_geometry(
            width,
            height,
            &bands,
            edge,
            profile::dock_strip_thickness(layout.dock_thickness, frame),
            1.0,
            metrics.scale,
            None,
        )
        .drawer;
        let dp = |value: f64| profile::snap(value * metrics.px_per_dp, metrics.scale);
        let all_apps = all_apps_layout::layout_for_screen(&all_apps_layout::Input {
            mode: all_apps_layout::mode(layout.large_screen, layout.touch_first),
            area_width: area.width,
            area_height: area.height,
            screen_width: width,
            screen_height: height,
            px_per_dp: Some(metrics.px_per_dp),
            dp: Some(&dp),
            touch_first: layout.touch_first,
            dock_edge: if edge == Edge::Bottom {
                DockEdge::Bottom
            } else {
                DockEdge::Right
            },
        });
        Screen {
            name: monitor["name"].as_str().unwrap_or_default().to_owned(),
            width,
            height,
            scale,
            area,
            layout: all_apps,
            px_per_dp: metrics.px_per_dp,
            metrics_scale: metrics.scale,
        }
    }

    fn dp(&self, value: f64) -> f64 {
        profile::snap(value * self.px_per_dp, self.metrics_scale)
    }

    /// The centre of the slot of result `index` while all apps is open and the list at its top (logical px).
    fn slot_center(&self, index: i32) -> (f64, f64) {
        let column = index % self.layout.columns;
        let row = index / self.layout.columns;
        (
            self.area.x + self.layout.grid_x + (f64::from(column) + 0.5) * self.layout.slot_width,
            self.area.y + self.layout.grid_y + (f64::from(row) + 0.5) * self.layout.slot_height,
        )
    }
}

/// A directory of the test under `CARGO_TARGET_TMPDIR`, made empty.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("rig-app-drawer")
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

/// The Vulkan drivers' manifests of the system's data directories (the fixture replaces `XDG_DATA_DIRS`).
fn vulkan_drivers() -> String {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let mut files = Vec::new();
    for dir in dirs.split(':').filter(|dir| !dir.is_empty()) {
        let Ok(entries) = std::fs::read_dir(Path::new(dir).join("vulkan/icd.d")) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .collect();
        found.sort();
        files.extend(
            found
                .into_iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
    }
    files.join(":")
}

/// The fixture applications' desktop files under `<dir>/share/applications`, each running hypertk-toplevel with its id
/// for 30 s. Returns the data directory.
fn fixture_applications(dir: &Path, apps: &[(String, String)]) -> PathBuf {
    let data = dir.join("share");
    let applications = data.join("applications");
    std::fs::create_dir_all(&applications).expect("the applications directory");
    let toplevel = hypertk_program("hypertk-toplevel", "HYPERTK_TOPLEVEL");
    for (id, name) in apps {
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={name}\n\
             Exec=\"{}\" --app-id {id} --title \"{name}\" --seconds 30\n",
            toplevel.display()
        );
        std::fs::write(applications.join(format!("{id}.desktop")), text).expect("a desktop file");
    }
    data
}

/// The shell (dev hooks on) with the fixture applications as its only ones.
fn start_with(name: &str, apps: &[(String, String)]) -> common::RunningShell {
    let dir = scratch(name);
    let data = fixture_applications(&dir, apps);
    let config = dir.join("etc");
    std::fs::create_dir_all(&config).expect("the configuration directory");
    let data = data.to_string_lossy().into_owned();
    let config = config.to_string_lossy().into_owned();
    let drivers = vulkan_drivers();
    common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("XDG_DATA_DIRS", &data),
            ("XDG_CONFIG_DIRS", &config),
            ("VK_DRIVER_FILES", &drivers),
        ],
        Duration::from_secs(30),
    )
}

/// The three named fixture applications.
fn rig_apps() -> Vec<(String, String)> {
    [
        ("org.example.RigFiles", "Rig Files"),
        ("org.example.RigClock", "Rig Clock"),
        ("org.example.RigNotes", "Rig Notes"),
    ]
    .iter()
    .map(|(id, name)| ((*id).to_owned(), (*name).to_owned()))
    .collect()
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

/// `hyperctl -j ARGS` in the rig, as JSON.
fn hyperctl(args: &[&str]) -> Value {
    let mut full = vec!["-j"];
    full.extend(args);
    serde_json::from_str(&common::hyperctl(&full)).unwrap_or(Value::Null)
}

/// HyperWM's clients of a class: their PIDs.
fn client_pids(class: &str) -> Vec<i64> {
    hyperctl(&["clients"])
        .as_array()
        .into_iter()
        .flatten()
        .filter(|client| client["class"].as_str() == Some(class))
        .filter_map(|client| client["pid"].as_i64())
        .collect()
}

/// Stops the fixture applications this test started (their windows' PIDs).
fn stop_clients(class: &str) {
    for pid in client_pids(class) {
        if let Some(pid) = rustix::process::Pid::from_raw(pid as i32) {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
    }
}

/// `appdrawer state` as JSON.
fn drawer_state() -> Value {
    let (code, text) = common::ipc(&["appdrawer", "state"]);
    assert_eq!(code, 0, "appdrawer state: {text}");
    serde_json::from_str(text.trim()).expect("the state's JSON")
}

/// The state and progress of all apps on a screen.
fn screen_state(screen: &str) -> (String, f64) {
    let state = drawer_state();
    let entry = &state["screens"][screen];
    (
        entry["state"].as_str().unwrap_or_default().to_owned(),
        entry["progress"].as_f64().unwrap_or(-1.0),
    )
}

/// The grid's metrics `appdrawer state` reports for an open all apps on `screen` follow the 16:9 rule
/// (`all_apps_layout::grid_extent`): the grid's box is min(available width, screen height × 16 / 9) centred in the
/// available width, the columns are those of the layout computed here and fit in the box, and the grid is centred.
fn assert_grid_follows_the_screen(screen: &Screen) {
    let state = drawer_state();
    let grid = &state["screens"][screen.name.as_str()]["grid"];
    let number = |name: &str| {
        grid[name]
            .as_f64()
            .unwrap_or_else(|| panic!("no grid {name} for {} in {state}", screen.name))
    };
    let close = |a: f64, b: f64| (a - b).abs() <= 0.5;
    let (available_x, available_width) = (number("availableX"), number("availableWidth"));
    let (area_x, area_width) = (number("areaX"), number("areaWidth"));
    let (x, width, slot) = (number("x"), number("width"), number("slotWidth"));
    let columns = number("columns");
    let what = format!("{}: {grid}", screen.name);
    assert!(
        close(number("screenHeight"), screen.height),
        "screen height {what}"
    );
    assert!(
        close(available_width, screen.area.width),
        "available width (all apps' area {:?}) {what}",
        screen.area
    );
    let box_width = available_width.min(screen.height * 16.0 / 9.0);
    assert!(close(area_width, box_width), "box width {what}");
    assert!(
        close(area_x, available_x + (available_width - box_width) / 2.0),
        "box x {what}"
    );
    assert!(columns >= 1.0, "columns {what}");
    assert!(columns <= (area_width / slot).floor(), "columns fit {what}");
    assert_eq!(
        columns as i32, screen.layout.columns,
        "the layout's columns {what}"
    );
    assert!(close(width, columns * slot), "grid width {what}");
    assert!(
        close(x * 2.0 + width, area_x * 2.0 + area_width),
        "grid centred in the box {what}"
    );
    assert!(close(x, screen.layout.grid_x), "grid x {what}");
}

/// Opens all apps on the first screen by IPC and waits until it is open.
fn open_drawer(screen: &Screen) {
    let (code, _) = common::ipc(&["appdrawer", "toggle", &screen.name]);
    assert_eq!(code, 0);
    assert!(
        wait_for(Duration::from_secs(5), || screen_state(&screen.name)
            == ("open".to_owned(), 1.0)),
        "all apps did not open: {:?}",
        screen_state(&screen.name)
    );
    // The list's delegates and the zone (16 ms later) are made in the frames after it settled.
    sleep(Duration::from_millis(300));
}

/// Runs hypertk-pointer on the screen with `steps`.
fn pointer(screen: &Screen, steps: &[String]) {
    let status = crate::common::rig_command(hypertk_program("hypertk-pointer", "HYPERTK_POINTER"))
        .args(["--output", &screen.name, "--extent"])
        .args([
            screen.width.round().to_string(),
            screen.height.round().to_string(),
        ])
        .args(steps)
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// Runs hypertk-keyboard with `steps`.
fn keyboard(steps: &[&str]) {
    let status =
        crate::common::rig_command(hypertk_program("hypertk-keyboard", "HYPERTK_KEYBOARD"))
            .args(steps)
            .status()
            .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// A pixel of a screenshot at a point of the output (logical px).
fn pixel_at(shot: &(u32, u32, Vec<u8>), scale: f64, x: f64, y: f64) -> [u8; 3] {
    let (width, height, data) = shot;
    let px = ((x * scale) as u32).min(width - 1);
    let py = ((y * scale) as u32).min(height - 1);
    let i = ((py * width + px) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
}

fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0)
}

/// A screenshot once it stopped changing (two in a row 300 ms apart are equal), at most `timeout`.
fn settled_shot(output: &str, timeout: Duration) -> (u32, u32, Vec<u8>) {
    let end = Instant::now() + timeout;
    let mut last = common::screenshot(output);
    loop {
        sleep(Duration::from_millis(300));
        let next = common::screenshot(output);
        if next == last || Instant::now() >= end {
            return next;
        }
        last = next;
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_drawer_opens_on_the_overlay_layer_to_progress_one() {
    let shell = start_with("open", &rig_apps());
    let screen = Screen::first();
    let (code, _) = common::ipc(&["shell", "drawer"]);
    assert_eq!(code, 0);
    let mut open = String::new();
    assert!(
        wait_for(Duration::from_secs(5), || {
            let state = drawer_state();
            open = state["open"].as_str().unwrap_or_default().to_owned();
            !open.is_empty() && screen_state(&open) == ("open".to_owned(), 1.0)
        }),
        "all apps did not open: {}\n{}",
        drawer_state(),
        shell.log_text()
    );
    let layers = common::layers();
    assert!(
        layers.iter().any(|layer| layer.output == open
            && layer.namespace == "hyper-shell:appdrawer"
            && layer.level == 3),
        "no all apps window on the overlay layer of {open}: {layers:?}"
    );
    assert_grid_follows_the_screen(&Screen::named(&open));
    // Closed again: the window goes once all apps settled closed.
    let (code, _) = common::ipc(&["appdrawer", "toggle", &open]);
    assert_eq!(code, 0);
    assert!(wait_for(Duration::from_secs(5), || {
        !common::layers()
            .iter()
            .any(|layer| layer.namespace == "hyper-shell:appdrawer")
    }));
    // The grid on every other output follows its own screen.
    let others: Vec<String> = common::monitors()
        .iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .filter(|name| *name != open)
        .collect();
    assert!(!others.is_empty(), "the rig has a second output");
    for name in others {
        let other = Screen::named(&name);
        open_drawer(&other);
        assert_grid_follows_the_screen(&other);
        let (code, _) = common::ipc(&["appdrawer", "toggle", &name]);
        assert_eq!(code, 0);
        assert!(wait_for(Duration::from_secs(5), || matches!(
            screen_state(&name).0.as_str(),
            "closed"
        )));
    }
    let _ = screen;
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_search_and_enter_start_the_first_result_and_close_all_apps() {
    let shell = start_with("search", &rig_apps());
    let screen = Screen::first();
    open_drawer(&screen);
    let (code, _) = common::ipc(&["appdrawer", "search", "Rig F"]);
    assert_eq!(code, 0);
    sleep(Duration::from_millis(200));
    let (code, answer) = common::ipc(&["appdrawer", "key", "enter"]);
    assert_eq!((code, answer.trim()), (0, "ok"));
    assert!(
        wait_for(Duration::from_secs(10), || !client_pids(
            "org.example.RigFiles"
        )
        .is_empty()),
        "Rig Files did not start:\n{}",
        shell.log_text()
    );
    assert!(wait_for(Duration::from_secs(5), || matches!(
        screen_state(&screen.name).0.as_str(),
        "closing" | "closed"
    )));
    stop_clients("org.example.RigFiles");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn typing_filters_and_return_starts_the_match() {
    let shell = start_with("typing", &rig_apps());
    let screen = Screen::first();
    open_drawer(&screen);
    keyboard(&[
        "wait", "300", "type", "Rig C", "wait", "300", "key", "Return", "wait", "300",
    ]);
    assert!(
        wait_for(Duration::from_secs(10), || !client_pids(
            "org.example.RigClock"
        )
        .is_empty()),
        "Rig Clock did not start:\n{}",
        shell.log_text()
    );
    assert!(client_pids("org.example.RigFiles").is_empty());
    stop_clients("org.example.RigClock");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_wheel_scroll_over_the_grid_moves_it_and_shows_the_header_line() {
    let apps: Vec<(String, String)> = (0..40)
        .map(|i| {
            (
                format!("org.example.RigApp{i:02}"),
                format!("Rig App {i:02}"),
            )
        })
        .collect();
    let _shell = start_with("wheel", &apps);
    let screen = Screen::first();
    open_drawer(&screen);
    let before = settled_shot(&screen.name, Duration::from_secs(3));
    let (x, y) = screen.slot_center(screen.layout.columns);
    pointer(
        &screen,
        &[
            "wait".into(),
            "300".into(),
            "move".into(),
            x.round().to_string(),
            y.round().to_string(),
            "wait".into(),
            "200".into(),
            "scroll".into(),
            "3".into(),
            "wait".into(),
            "800".into(),
        ],
    );
    let after = settled_shot(&screen.name, Duration::from_secs(3));
    // The grid's pixels changed (its cells moved up).
    let grid_top = screen.area.y + screen.layout.grid_y;
    let changed = (0..20)
        .flat_map(|row| (0..20).map(move |col| (row, col)))
        .filter(|(row, col)| {
            let px = screen.area.x
                + screen.layout.grid_x
                + screen.layout.grid_width * (f64::from(*col) + 0.5) / 20.0;
            let py = grid_top
                + (screen.area.height - screen.layout.grid_y) * (f64::from(*row) + 0.5) / 20.0;
            distance(
                pixel_at(&before, screen.scale, px, py),
                pixel_at(&after, screen.scale, px, py),
            ) > 16
        })
        .count();
    assert!(
        changed > 10,
        "the grid did not move: {changed} of 400 points changed"
    );
    // The line under the header (gridY - dp(4)) appears once the list left its top.
    let line_y = screen.area.y + screen.layout.grid_y - screen.dp(4.0) + 0.5;
    let line_x = screen.area.x + screen.layout.content.x + screen.layout.content.width / 2.0;
    assert!(
        distance(
            pixel_at(&before, screen.scale, line_x, line_y),
            pixel_at(&after, screen.scale, line_x, line_y),
        ) > 4,
        "no header line at ({line_x}, {line_y})"
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_mouse_drag_of_a_cell_onto_the_dock_pins_the_app() {
    let shell = start_with("pin", &rig_apps());
    let screen = Screen::first();
    let home = |field: &str| -> Value {
        let (code, text) = common::ipc(&["home", "state"]);
        assert_eq!(code, 0, "home state: {text}");
        let state: Value = serde_json::from_str(text.trim()).expect("home state's JSON");
        state[field].clone()
    };
    let docked = || home("dockItems").as_array().map_or(0, Vec::len);
    let before = docked();
    // The dock leads all apps across the screen: its rect once all apps is open.
    open_drawer(&screen);
    let dock = home("dock")[&screen.name]["rect"].clone();
    let number = |name: &str| dock[name].as_f64().unwrap_or(0.0);
    assert!(number("width") > 0.0, "the dock's rect: {dock}");
    let target = (
        number("x") + number("width") / 2.0,
        number("y") + number("height") / 2.0,
    );
    let from = screen.slot_center(0);
    pointer(
        &screen,
        &[
            "wait".into(),
            "300".into(),
            "drag".into(),
            from.0.round().to_string(),
            from.1.round().to_string(),
            target.0.round().to_string(),
            target.1.round().to_string(),
            "600".into(),
            "wait".into(),
            "800".into(),
        ],
    );
    assert!(
        wait_for(Duration::from_secs(5), || docked() > before),
        "the dock did not grow ({before}): {}\n{}",
        home("dockItems"),
        shell.log_text()
    );
}

/// The touch-only input of the owner's newest checks.
const TOUCH_INPUT: &str =
    r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;

/// A touch-only shell (dev hooks on) in a rig whose first output (`HTK-1`) is `width` x `height` at scale 1 with the
/// given diagonal (the second is the default one), with the fixture applications.
fn start_touch(name: &str, (width, height): (u32, u32), diagonal: f64) -> common::RunningShell {
    let output = hypertk_xtask::rig::output_name(0);
    let dir = scratch(name);
    let data = fixture_applications(&dir, &rig_apps());
    let config = dir.join("etc");
    std::fs::create_dir_all(&config).expect("the configuration directory");
    let data = data.to_string_lossy().into_owned();
    let config = config.to_string_lossy().into_owned();
    let drivers = vulkan_drivers();
    let displays = format!(r#"{{"{output}": {{"diagonal": {diagonal}}}}}"#);
    let mut outputs = common::default_outputs();
    outputs[0] = common::RigOutput {
        width,
        height,
        scale: 1.0,
    };
    let env = [
        ("HYPER_SHELL_INPUT", TOUCH_INPUT),
        ("HYPER_SHELL_DISPLAYS", displays.as_str()),
        ("HYPER_SHELL_DEV", "1"),
        ("XDG_DATA_DIRS", data.as_str()),
        ("XDG_CONFIG_DIRS", config.as_str()),
        ("VK_DRIVER_FILES", drivers.as_str()),
    ];
    let shell = common::start_shell_with(common::ShellStart {
        env: env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        outputs,
        ..common::ShellStart::default()
    });
    // The windows map in the frames after the shell answered.
    sleep(Duration::from_millis(500));
    shell
}

/// `appdrawer drag OUTPUT X Y DX DY MS`: the surface the finger went down on.
fn played_drag(output: &str, from: (f64, f64), by: (f64, f64), ms: u64) -> String {
    let number = |value: f64| format!("{value:.1}");
    let (code, answer) = common::ipc(&[
        "appdrawer",
        "drag",
        output,
        &number(from.0),
        &number(from.1),
        &number(by.0),
        &number(by.1),
        &ms.to_string(),
    ]);
    assert_eq!(code, 0, "appdrawer drag: {answer}");
    answer.trim().to_owned()
}

/// The dock's rect as `home state` reports it for the screen.
fn dock_rect(output: &str) -> Option<Rect> {
    let (code, text) = common::ipc(&["home", "state"]);
    if code != 0 {
        return None;
    }
    let state: Value = serde_json::from_str(text.trim()).ok()?;
    let rect = &state["dock"][output]["rect"];
    let field = |name: &str| rect[name].as_f64();
    Some(Rect::new(
        field("x")?,
        field("y")?,
        field("width")?,
        field("height")?,
    ))
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_pull_from_higher_up_a_bottom_dock_opens_all_apps() {
    let output = hypertk_xtask::rig::output_name(0);
    let shell = start_touch("bottom-dock", (800, 1280), 10.1);
    // The dock stands at the bottom of a portrait screen and covers both points.
    assert_eq!(profile::dock_edge(800.0, 1280.0, None), Edge::Bottom);
    let dock = {
        let mut found = None;
        assert!(
            wait_for(Duration::from_secs(5), || {
                found = dock_rect(&output);
                found.is_some_and(|rect| rect.height > 0.0)
            }),
            "no dock in home state:\n{}",
            shell.log_text()
        );
        found.expect("the dock's rect")
    };
    assert!(
        dock.y <= 1280.0 - 55.0 && dock.y + dock.height >= 1280.0 - 18.0,
        "{dock:?}"
    );
    let x = dock.x + dock.width / 2.0;
    // The lowest 18 px of the dock were the shell's navigation pull, which is HyperWM's own gesture now (the shell's
    // navigation module is gone and the rig has no touch device to drive HyperWM's): only the dock's half is checked.
    // 55 px above the edge: the dock's drag, all apps opens.
    assert_eq!(
        played_drag(&output, (x, 1280.0 - 55.0), (0.0, -600.0), 300),
        "dock"
    );
    assert!(
        wait_for(Duration::from_secs(5), || screen_state(&output)
            == ("open".to_owned(), 1.0)),
        "all apps did not open: {:?}\n{}",
        screen_state(&output),
        shell.log_text()
    );
    let _ = common::ipc(&["shell", "close"]);
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_pull_in_from_the_side_edge_the_dock_stands_on_opens_all_apps() {
    let output = hypertk_xtask::rig::output_name(0);
    let shell = start_touch("side-edge", (1366, 768), 13.3);
    assert_eq!(profile::dock_edge(1366.0, 768.0, None), Edge::Right);
    assert!(
        wait_for(Duration::from_secs(5), || dock_rect(&output)
            .is_some_and(|rect| rect.height > 0.0)),
        "no dock in home state:\n{}",
        shell.log_text()
    );
    // 3 px off the right edge, 500 px to the left.
    assert_eq!(
        played_drag(&output, (1366.0 - 3.0, 384.0), (-500.0, 0.0), 300),
        "edge"
    );
    assert!(
        wait_for(Duration::from_secs(5), || screen_state(&output)
            == ("open".to_owned(), 1.0)),
        "all apps did not open: {:?}\n{}",
        screen_state(&output),
        shell.log_text()
    );
    let _ = common::ipc(&["shell", "close"]);
    assert!(wait_for(Duration::from_secs(5), || screen_state(&output).0
        == "closed"));
    // A short pull of 40 px springs back closed.
    assert_eq!(
        played_drag(&output, (1366.0 - 3.0, 384.0), (-40.0, 0.0), 300),
        "edge"
    );
    sleep(Duration::from_millis(1500));
    assert_eq!(screen_state(&output).0, "closed");
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn at_home_all_apps_pulled_in_from_the_desktop_comes_in_and_stays() {
    let output = hypertk_xtask::rig::output_name(0);
    let shell = start_touch("home-pull", (1366, 768), 13.3);
    let background = || {
        common::layers().iter().any(|layer| {
            layer.output == output && layer.namespace == "hyper-shell:wallpaper" && layer.level == 0
        })
    };
    // Home raises nothing (docs/SHELL.md section 36): the desktop stays in the background layer.
    let (code, answer) = common::ipc(&["shell", "home", "show"]);
    assert_eq!((code, answer.trim()), (0, ""));
    sleep(Duration::from_millis(500));
    assert!(
        background(),
        "the desktop left the background layer at home:\n{}",
        shell.log_text()
    );
    // From the middle of the desktop towards the left (the dock stands on the right): the desktop's pull.
    assert_eq!(
        played_drag(&output, (500.0, 384.0), (-400.0, 0.0), 300),
        "desktop"
    );
    assert!(
        wait_for(Duration::from_secs(5), || screen_state(&output)
            == ("open".to_owned(), 1.0)),
        "all apps fell back: {:?}\n{}",
        screen_state(&output),
        shell.log_text()
    );
    sleep(Duration::from_millis(500));
    assert_eq!(
        screen_state(&output),
        ("open".to_owned(), 1.0),
        "it stays open"
    );
    assert!(background(), "the desktop stays in the background layer");
    let _ = common::ipc(&["shell", "close"]);
    drop(shell);
}
