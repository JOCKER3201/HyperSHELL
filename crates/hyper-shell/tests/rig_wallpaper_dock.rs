// hyper-shell, no QML counterpart: rig tests of the wallpaper and the dock on the rig's outputs (1280x720 at scale 1
// and 1920x1080 at scale 1.5): the wallpaper's elements and the default wallpaper's pixels, `ipc shell home show`
// asking HyperWM's home, which hides the window in place under the desktop (visible and acceptsInput false in
// `hyperctl clients -j`, the desktop staying on the Desktop layer: docs/SHELL.md section 36, HyperWM's docs/HOME.md)
// and a click on its dock entry bringing it back, the dock's first apps from fixture desktop entries, the running
// apps' tiles and lines, a click activating a running app and a click launching a fixture app (docs/SHELL.md,
// "Tests"); the dock's home button: a click sends the windows under the desktop, a second one brings them back, and a
// press after HyperWM ended home on its own goes home again (the shell follows Event::Home; docs/NEXT-PORT.md
// section 6).
//
// Expected geometry comes from hyper-shell-logic's `density`, `profile` and `dock_model` (the verified port of the
// QML's JS) with the outputs as `hyperctl monitors -j` reports them and the default settings; colours from
// `baseline.js` (dark, seed #6750A4); the default wallpaper's pixels from `wallpaper.frag`'s formula, evaluated here.
// The shell runs with `HYPER_SHELL_INPUT` naming a pointer and a keyboard, so its profile does not depend on the rig's
// devices. Clicks go through `hypertk-pointer` (`zwlr_virtual_pointer_v1`) in the running shell's rig:
// `$HYPERTK_POINTER`, else HyperTK's target directory next to this workspace (`cargo build -p hypertk-demo --bin
// hypertk-pointer` there). The scene layers of the desktop and the frame (0 Desktop, 2 Panel, 3 Raised) come from
// ShellState.qml, raise.js and the shell's `debug layers`; whether a window is hidden by home from `hyperctl clients
// -j`.
//
// Owner: shell-wallpaper-dock; next-frame-dock in fleet 3 (docs/NEXT-PORT.md).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use hyper_shell_logic::core::density::{self, Input};
use hyper_shell_logic::core::profile::{self, Bands, Edge, Inputs};
use hyper_shell_logic::dock::dock_model::{self, PlaceInput, Placement};
use hyper_shell_logic::geometry::Rect;
use hypertk::core::geom::{Color, Size};
use hypertk::{App, AppOptions, ToplevelOptions, ToplevelWindow};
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

/// The variable that makes this test binary the fixture program (see `fixture_program`).
const FIXTURE_APP: &str = "HYPER_SHELL_RIG_FIXTURE_APP";

/// The fixture applications: one of each kind the dock's first places want (defaultApps.js `only`: the one shown app
/// of a category fills its place), so the dock's first apps are these three in this order.
const APPS: [(&str, &str, &str); 3] = [
    (
        "org.example.RigBrowser",
        "Rig Browser",
        "Network;WebBrowser;",
    ),
    ("org.example.RigFiles", "Rig Files", "System;FileManager;"),
    (
        "org.example.RigTerminal",
        "Rig Terminal",
        "System;TerminalEmulator;",
    ),
];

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

/// `hyperctl -j ARGS` in the running shell's rig, as JSON.
fn hyperctl(args: &[&str]) -> Value {
    let mut all = vec!["-j"];
    all.extend_from_slice(args);
    common::hyperctl_json(&all)
}

fn monitors() -> Vec<Monitor> {
    hyperctl(&["monitors"])
        .as_array()
        .expect("a list of monitors")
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
    width: f64,
    height: f64,
    bands: Bands,
    edge: Edge,
    thickness: f64,
    /// The frame's band on the dock's edge, which the strip adds on its window side.
    band: f64,
    icon_size: f64,
    spacing: f64,
    px_per_dp: f64,
    scale: f64,
}

impl Layout {
    fn of(monitor: &Monitor) -> Layout {
        let (width, height) = monitor.logical();
        let metrics = density::measure(&Input {
            mode_width: Some(monitor.width),
            mode_height: Some(monitor.height),
            mm_width: Some(monitor.physical_width),
            mm_height: Some(monitor.physical_height),
            logical_width: width,
            logical_height: height,
            scale: Some(monitor.scale),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        });
        let layout = profile::profile(&metrics, &DESK);
        let frame = profile::snap(layout.frame_thickness, metrics.scale);
        Layout {
            width,
            height,
            bands: Bands {
                top: frame.max(layout.panel_height),
                bottom: frame,
                left: frame,
                right: frame,
            },
            edge: profile::dock_edge(width, height, None),
            thickness: profile::dock_strip_thickness(layout.dock_thickness, frame),
            band: frame,
            icon_size: layout.dock_icon_size,
            spacing: layout.dock_spacing,
            px_per_dp: metrics.px_per_dp,
            scale: metrics.scale,
        }
    }

    fn dp(&self, value: f64) -> f64 {
        profile::snap(value * self.px_per_dp, self.scale)
    }

    fn work_area(&self) -> Rect {
        profile::work_area(
            self.width,
            self.height,
            &self.bands,
            self.edge,
            self.thickness,
            None,
        )
    }

    fn dock_rect(&self) -> Rect {
        profile::dock_strip(
            self.width,
            self.height,
            &self.bands,
            self.edge,
            self.thickness,
            None,
        )
    }

    /// Dock.qml `placeFor(count)` with the three buttons (all apps, the overview, home).
    fn placement(&self, apps: i32) -> Placement {
        dock_model::place(&PlaceInput {
            vertical: self.edge == Edge::Right,
            lead: self.band,
            strip: self.dock_rect(),
            span: self.work_area(),
            icon_size: self.icon_size,
            spacing: self.spacing,
            apps,
            buttons: Some(3),
        })
    }

    /// The centre of the entry in slot `index` (after the buttons), screen px.
    fn slot_center(&self, placement: &Placement, index: i32) -> (f64, f64) {
        let along = dock_model::slot_start(placement, index, 0.0) + placement.icon_size / 2.0;
        if placement.vertical {
            (placement.content.x + placement.icon_size / 2.0, along)
        } else {
            (along, placement.content.y + placement.icon_size / 2.0)
        }
    }

    /// DockButton.qml's line of the entry in slot `index`: its centre, and the step along the edge from it to a point
    /// inside the long line (16 dp) but outside the short one (6 dp).
    fn line(&self, placement: &Placement, index: i32) -> ((f64, f64), (f64, f64)) {
        let (x, y) = self.slot_center(placement, index);
        let padding = profile::dock_icon_margin(self.thickness, self.icon_size, self.band);
        let beyond = self.dp(5.0);
        if placement.vertical {
            ((x + self.icon_size / 2.0 + padding / 2.0, y), (0.0, beyond))
        } else {
            ((x, y + self.icon_size / 2.0 + padding / 2.0), (beyond, 0.0))
        }
    }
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

fn unit(rgb: [u8; 3]) -> [f64; 3] {
    rgb.map(|c| f64::from(c) / 255.0)
}

/// wallpaper.frag `toLinear` (`step(0.04045, c)`: the curve from 0.04045 on).
fn to_linear(c: f64) -> f64 {
    if c >= 0.04045 {
        ((c + 0.055) / 1.055).powf(2.4)
    } else {
        c / 12.92
    }
}

/// wallpaper.frag `toSrgb`.
fn to_srgb(c: f64) -> f64 {
    if c >= 0.0031308 {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    } else {
        c * 12.92
    }
}

/// wallpaper.frag's default wallpaper at a point (logical px) of a `width` × `height` view, without the dither
/// (±0.5/255): surface lit by primaryContainer from the bottom-left, tertiaryContainer from the top-right and
/// secondaryContainer in between, mixed in linear light.
fn wallpaper_at(x: f64, y: f64, width: f64, height: f64) -> [f64; 3] {
    let glow = |cx: f64, cy: f64, reach: f64| {
        let d = ((x - cx * width).powi(2) + (y - cy * height).powi(2)).sqrt()
            / (reach * width.max(height));
        (-3.0 * d * d).exp()
    };
    let base = unit(baseline_dark("surface")).map(to_linear);
    let glows = [
        (
            unit(baseline_dark("primaryContainer")),
            0.9 * glow(0.0, 1.0, 0.95),
        ),
        (
            unit(baseline_dark("tertiaryContainer")),
            0.8 * glow(1.0, 0.0, 0.7),
        ),
        (
            unit(baseline_dark("secondaryContainer")),
            0.35 * glow(0.62, 0.55, 0.4),
        ),
    ];
    let mut color = base;
    for (glow_color, amount) in glows {
        let linear = glow_color.map(to_linear);
        for k in 0..3 {
            color[k] = color[k] * (1.0 - amount) + linear[k] * amount;
        }
    }
    color.map(|c| to_srgb(c).clamp(0.0, 1.0) * 255.0)
}

/// Polls `condition` every 50 ms until it holds or `timeout` passes, dispatching `app`'s loop (a toplevel of the test
/// answers the compositor) when there is one.
fn wait_for(app: Option<&App>, timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        match app {
            Some(app) => app
                .event_loop()
                .dispatch(Some(Duration::from_millis(50)))
                .expect("the test's loop"),
            None => sleep(Duration::from_millis(50)),
        }
    }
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

/// A screenshot of an output once it stopped changing (two in a row 300 ms apart are equal; the dock's entries move
/// in 150 ms when they change), at most `timeout`.
fn settled_shot(app: Option<&App>, output: &str, timeout: Duration) -> (u32, u32, Vec<u8>) {
    let end = Instant::now() + timeout;
    let mut last = common::screenshot(output);
    loop {
        wait_for(app, Duration::from_millis(300), || false);
        let next = common::screenshot(output);
        if next == last || Instant::now() >= end {
            return next;
        }
        last = next;
    }
}

/// The wallpaper's layer surfaces of an output.
fn wallpapers_of(output: &str) -> Vec<common::LayerInfo> {
    common::layers()
        .into_iter()
        .filter(|layer| layer.output == output && layer.namespace == "hyper-shell:wallpaper")
        .collect()
}

/// A directory of the test under `CARGO_TARGET_TMPDIR`, made empty.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("rig-wallpaper-dock")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// The fixture applications' desktop files in `<dir>/share/applications`; each starts this test binary as the fixture
/// program with its own app id. Returns the data directory.
fn fixture_applications(dir: &Path) -> PathBuf {
    let data = dir.join("share");
    let applications = data.join("applications");
    std::fs::create_dir_all(&applications).expect("the applications directory");
    let exe = std::env::current_exe().expect("the test binary");
    for (id, name, categories) in APPS {
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nCategories={categories}\n\
             Exec=/usr/bin/env {FIXTURE_APP}={id} \"{}\" --exact fixture_program --ignored --nocapture\n",
            exe.display()
        );
        std::fs::write(applications.join(format!("{id}.desktop")), text).expect("a desktop file");
    }
    data
}

/// The shell with the fixture applications as its only ones (`XDG_DATA_DIRS`; the rig's `HOME` has none).
fn start_with_fixture(name: &str) -> common::RunningShell {
    let dir = scratch(name);
    let data = fixture_applications(&dir);
    let config = dir.join("etc");
    std::fs::create_dir_all(&config).expect("the configuration directory");
    let data = data.to_string_lossy().into_owned();
    let config = config.to_string_lossy().into_owned();
    let drivers = vulkan_drivers();
    common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("XDG_DATA_DIRS", &data),
            ("XDG_CONFIG_DIRS", &config),
            ("VK_DRIVER_FILES", &drivers),
        ],
        Duration::from_secs(30),
    )
}

/// The Vulkan drivers' manifests of the system's data directories (`$XDG_DATA_DIRS`, else the specification's
/// default), `:`-separated: the Vulkan loader looks for them under `XDG_DATA_DIRS`, which the fixture replaces.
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

/// The test's own app (for its toplevels).
fn test_app() -> App {
    App::new(AppOptions {
        app_id: "hyper-shell-rig-test".into(),
        // The running shell's socket: the test process's own environment is not the rig's.
        wayland_display: Some(common::rig_wayland_display()),
        disable_accessibility: true,
        ..AppOptions::default()
    })
    .expect("a connection to the rig's compositor")
}

/// A toplevel of the test with `app_id` (no desktop entry has it), filled with a plain colour, mapped.
fn open_toplevel(app: &App, app_id: &str) -> ToplevelWindow {
    let window = ToplevelWindow::new(
        app,
        ToplevelOptions {
            title: app_id.into(),
            app_id: app_id.into(),
            size: Size::new(320.0, 240.0),
            ..ToplevelOptions::default()
        },
    )
    .expect("a toplevel");
    window.color().set(Color::new(0.2, 0.4, 0.6, 1.0));
    assert!(
        wait_for(Some(app), Duration::from_secs(10), || window.mapped()),
        "{app_id}: the toplevel did not map"
    );
    window
}

/// HyperWM's clients' classes.
fn client_classes() -> Vec<String> {
    hyperctl(&["clients"])
        .as_array()
        .map(|clients| {
            clients
                .iter()
                .filter_map(|client| client["class"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The client of `class` as `hyperctl clients -j` lists it.
fn client_of(class: &str) -> Option<Value> {
    hyperctl(&["clients"])
        .as_array()
        .into_iter()
        .flatten()
        .find(|client| client["class"].as_str() == Some(class))
        .cloned()
}

/// The name of the workspace of the client of `class` ("" when HyperWM lists none).
fn workspace_of(class: &str) -> String {
    client_of(class)
        .and_then(|client| client["workspace"]["name"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Whether HyperWM's home hides the client of `class` in place on `workspace`: still on it, not hidden in HyperWM's
/// sense, but neither visible nor taking input (HyperWM's docs/HOME.md section 2.2).
fn home_on(class: &str, workspace: &str) -> bool {
    client_of(class).is_some_and(|client| {
        client["workspace"]["name"].as_str() == Some(workspace)
            && client["visible"].as_bool() == Some(false)
            && client["acceptsInput"].as_bool() == Some(false)
            && client["hidden"].as_bool() == Some(false)
    })
}

/// Whether the client of `class` is shown on `workspace`: visible and taking input.
fn shown_on(class: &str, workspace: &str) -> bool {
    client_of(class).is_some_and(|client| {
        client["workspace"]["name"].as_str() == Some(workspace)
            && client["visible"].as_bool() == Some(true)
            && client["acceptsInput"].as_bool() == Some(true)
    })
}

/// The address of the client of `class` ("" when HyperWM lists none).
fn address_of(class: &str) -> String {
    client_of(class)
        .and_then(|client| client["address"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The class of HyperWM's active window.
fn active_class() -> String {
    hyperctl(&["activewindow"])["class"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// `hypertk-pointer`: `$HYPERTK_POINTER`, else HyperTK's target directory beside this workspace.
fn pointer_program() -> PathBuf {
    if let Some(path) = std::env::var_os("HYPERTK_POINTER").filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let hypertk_target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../hypertk/target");
    let candidates = [
        hypertk_target.join("debug/hypertk-pointer"),
        hypertk_target.join("release/hypertk-pointer"),
    ];
    candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "{} missing: build it in HyperTK (cargo build -p hypertk-demo --bin hypertk-pointer) or set \
                 HYPERTK_POINTER",
                candidates[0].display()
            )
        })
}

/// A left click at a point of an output (logical px).
fn click(monitor: &Monitor, (x, y): (f64, f64)) {
    let (width, height) = monitor.logical();
    let status = common::rig_command(pointer_program())
        .args(["--output", &monitor.name, "--extent"])
        .args([width.round().to_string(), height.round().to_string()])
        // The virtual pointer needs a moment to join the seat, and the seat's pointer goes away with it: it stays a
        // while after the click.
        .args([
            "wait",
            "300",
            "move",
            &x.round().to_string(),
            &y.round().to_string(),
        ])
        .args(["wait", "500", "click", "wait", "1000"])
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// Kills the clients of `class` (processes this test started, by PID).
fn kill_clients(class: &str) {
    let clients = hyperctl(&["clients"]);
    for client in clients.as_array().into_iter().flatten() {
        if client["class"].as_str() == Some(class)
            && let Some(pid) = client["pid"].as_i64().filter(|pid| *pid > 0)
        {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

/// Not a test of its own: the program the fixture desktop entries start. With `HYPER_SHELL_RIG_FIXTURE_APP` set (by
/// the entry's `Exec`) it opens a toplevel with that app id in the rig and keeps it for at most two minutes; run any
/// other way (the rig run of the ignored tests) it returns at once.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn fixture_program() {
    let Some(app_id) = std::env::var(FIXTURE_APP).ok().filter(|id| !id.is_empty()) else {
        return;
    };
    let app = App::new(AppOptions {
        app_id: app_id.clone(),
        disable_accessibility: true,
        ..AppOptions::default()
    })
    .expect("the fixture's connection");
    let _window = open_toplevel(&app, &app_id);
    wait_for(Some(&app), Duration::from_secs(120), || false);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_default_wallpaper_on_every_output_on_the_background_layer() {
    let _shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let monitors = monitors();
    assert_eq!(monitors.len(), 2, "the rig's two outputs");
    for monitor in &monitors {
        let (width, height) = monitor.logical();
        assert!(
            wait_for(None, Duration::from_secs(10), || wallpapers_of(
                &monitor.name
            )
            .len()
                == 1),
            "{}: one hyper-shell:wallpaper",
            monitor.name
        );
        let wallpaper = &wallpapers_of(&monitor.name)[0];
        assert_eq!(
            wallpaper.level, 0,
            "{}: on the background layer",
            monitor.name
        );
        assert_eq!(
            (wallpaper.w, wallpaper.h),
            (width.round() as i32, height.round() as i32),
            "{}: over the whole output",
            monitor.name
        );
        // The theme and the first frames settle.
        sleep(Duration::from_millis(500));
        let shot = common::screenshot(&monitor.name);
        let area = Layout::of(monitor).work_area();
        // Points of the frame's cutout (where no window is, the wallpaper shows), away from its edges and shadow.
        for (fx, fy) in [(0.3, 0.3), (0.5, 0.5), (0.7, 0.7), (0.3, 0.7), (0.7, 0.3)] {
            let x = area.x + area.width * fx;
            let y = area.y + area.height * fy;
            // The pixel's centre in logical px, as the shader sees it.
            let s = monitor.scale;
            let (cx, cy) = (((x * s).floor() + 0.5) / s, ((y * s).floor() + 0.5) / s);
            let expected = wallpaper_at(cx, cy, width, height);
            let got = pixel_at(&shot, s, x, y);
            for k in 0..3 {
                assert!(
                    (f64::from(got[k]) - expected[k]).abs() <= 2.0,
                    "{}: wallpaper pixel at ({x:.1}, {y:.1}) is {got:?}, wallpaper.frag gives {expected:?}",
                    monitor.name
                );
            }
        }
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn home_sends_the_window_under_the_desktop_and_the_dock_brings_it_back() {
    let shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let monitors = monitors();
    let monitor = &monitors[0];
    let level = |output: &str| wallpapers_of(output).first().map(|layer| layer.level);
    // A window of the test, in front: the dock shows it as a running app (no items: the rig's HOME has no
    // applications, so the dock has no first apps).
    let app = test_app();
    let class = "org.example.RigHome";
    let _window = open_toplevel(&app, class);
    assert!(wait_for(
        Some(&app),
        Duration::from_secs(10),
        || active_class() == class
    ));
    let workspace = workspace_of(class);
    for monitor in &monitors {
        assert!(wait_for(Some(&app), Duration::from_secs(10), || level(
            &monitor.name
        ) == Some(
            0
        )));
    }
    // `home show` asks HyperWM's home on the focused screen: the window is hidden in place, under the desktop, which
    // stays on the Desktop layer on every screen; the window is no longer the active one.
    assert_eq!(common::ipc(&["shell", "home", "show"]).0, 0);
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || home_on(
            class, &workspace
        )),
        "the window hidden in place at home: {:?}",
        hyperctl(&["clients"])
    );
    assert_ne!(active_class(), class, "no hidden window keeps the focus");
    wait_for(Some(&app), Duration::from_millis(600), || false);
    assert!(
        monitors.iter().all(|other| level(&other.name) == Some(0)),
        "no desktop is raised: {:?}",
        common::layers()
    );
    // A click on the running app in the dock (its window is hidden) ends home: the window comes back, shown on its
    // workspace with the focus.
    let home_output = hyperctl(&["monitors"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|monitor| monitor["focused"].as_bool() == Some(true))
        .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let monitor = monitors
        .iter()
        .find(|m| m.name == home_output)
        .unwrap_or(monitor);
    let layout = Layout::of(monitor);
    let placement = layout.placement(1);
    settled_shot(Some(&app), &monitor.name, Duration::from_secs(5));
    click(monitor, layout.slot_center(&placement, 0));
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || shown_on(
            class, &workspace
        ) && active_class()
            == class),
        "the window back once home ended (active: {}, clients: {:?})\n{}",
        active_class(),
        hyperctl(&["clients"]),
        shell.log_text()
    );
    assert_eq!(level(&monitor.name), Some(0));
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_dock_shows_its_first_apps_and_the_running_ones() {
    let shell = start_with_fixture("first-apps");
    let monitors = monitors();
    let monitor = &monitors[0];
    let layout = Layout::of(monitor);
    assert_eq!(
        layout.edge,
        Edge::Right,
        "a landscape output: the dock on the right"
    );
    let tile = baseline_dark("tertiaryContainer");
    let band = baseline_dark("surfaceContainer");
    let primary = baseline_dark("primary");
    let line = baseline_dark("onSurfaceVariant");

    // Two toplevels of apps without desktop entries: the first is not in front once the second came.
    let app = test_app();
    let _first = open_toplevel(&app, "org.example.RigRunningA");
    let _second = open_toplevel(&app, "org.example.RigRunningB");
    assert!(wait_for(
        Some(&app),
        Duration::from_secs(10),
        || active_class() == "org.example.RigRunningB"
    ));

    // DockDefaults chose the three fixture apps; the two running apps follow them.
    let placement = layout.placement(5);
    let s = monitor.scale;
    let tile_point = |index: i32| {
        let (x, y) = layout.slot_center(&placement, index);
        // Inside the tile, beside its letter.
        (x, y + layout.icon_size * 0.35)
    };
    let shows_tiles = |shot: &(u32, u32, Vec<u8>)| {
        (0..5).all(|index| {
            let (x, y) = tile_point(index);
            distance(pixel_at(shot, s, x, y), tile) <= 3
        })
    };
    let mut shot = common::screenshot(&monitor.name);
    assert!(
        wait_for(Some(&app), Duration::from_secs(15), || {
            shot = settled_shot(Some(&app), &monitor.name, Duration::from_secs(5));
            shows_tiles(&shot)
        }),
        "{}: the letter tiles (tertiaryContainer {tile:?}) of three first apps and two running ones at {:?}",
        monitor.name,
        (0..5)
            .map(|index| {
                let (x, y) = tile_point(index);
                pixel_at(&shot, s, x, y)
            })
            .collect::<Vec<_>>()
    );
    // Nothing in a sixth slot: the dock's band.
    let (x, y) = tile_point(5);
    if placement.vertical && y < layout.height - layout.bands.bottom {
        assert!(
            distance(pixel_at(&shot, s, x, y), band) <= 3,
            "{}: no sixth entry",
            monitor.name
        );
    }
    // The first running app: the short line (6 dp) in onSurfaceVariant; the second, in front: the long one in primary.
    let ((lx, ly), (dx, dy)) = layout.line(&placement, 3);
    let (at, beyond) = (
        pixel_at(&shot, s, lx, ly),
        pixel_at(&shot, s, lx + dx, ly + dy),
    );
    // Where the line-coloured pixels are along the edge near the slot (for the failure message).
    let found: Vec<i32> = (-40..=40)
        .filter(|step| {
            let step = f64::from(*step);
            let (x, y) = if placement.vertical {
                (lx, ly + step)
            } else {
                (lx + step, ly)
            };
            distance(pixel_at(&shot, s, x, y), line) <= 3
        })
        .collect();
    let across: Vec<i32> = (-30..=30)
        .filter(|step| {
            let step = f64::from(*step);
            let (x, y) = if placement.vertical {
                (lx + step, ly + dy)
            } else {
                (lx + dx, ly + step)
            };
            distance(pixel_at(&shot, s, x, y), line) <= 3
        })
        .collect();
    assert!(
        distance(at, line) <= 3 && distance(beyond, band) <= 3,
        "{}: the short line in {line:?} under the first running app: {at:?} at ({lx}, {ly}), {beyond:?} beyond \
         (line pixels along {found:?}, across {across:?}; active: {}, clients: {:?})\n{}",
        monitor.name,
        active_class(),
        client_classes(),
        shell.log_text()
    );
    let ((lx, ly), (dx, dy)) = layout.line(&placement, 4);
    let beyond = pixel_at(&shot, s, lx + dx, ly + dy);
    assert!(
        distance(beyond, primary) <= 3,
        "{}: the long line, found {beyond:?}",
        monitor.name
    );

    // A click on the first running app activates it: its line grows to 16 dp in primary.
    click(monitor, layout.slot_center(&placement, 3));
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || active_class()
            == "org.example.RigRunningA"),
        "the click activated the window (active: {})",
        active_class()
    );
    let ((lx, ly), (dx, dy)) = layout.line(&placement, 3);
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || {
            let shot = common::screenshot(&monitor.name);
            distance(pixel_at(&shot, s, lx + dx, ly + dy), primary) <= 3
                && distance(pixel_at(&shot, s, lx, ly), primary) <= 3
        }),
        "{}: the long line in primary under the activated app",
        monitor.name
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_click_on_a_dock_icon_launches_its_app() {
    let shell = start_with_fixture("launch");
    let monitors = monitors();
    let monitor = &monitors[0];
    let layout = Layout::of(monitor);
    let placement = layout.placement(3);
    let s = monitor.scale;
    let tile = baseline_dark("tertiaryContainer");
    let primary = baseline_dark("primary");
    let (x, y) = layout.slot_center(&placement, 0);
    assert!(
        wait_for(None, Duration::from_secs(15), || {
            let shot = settled_shot(None, &monitor.name, Duration::from_secs(5));
            distance(pixel_at(&shot, s, x, y + layout.icon_size * 0.35), tile) <= 3
        }),
        "{}: the first app's tile",
        monitor.name
    );
    // The browser's entry starts the fixture program, whose window has the entry's id as its app id.
    let class = APPS[0].0;
    click(monitor, (x, y));
    let launched = wait_for(None, Duration::from_secs(20), || {
        client_classes().iter().any(|c| c == class)
    });
    let lined = launched && {
        let ((lx, ly), _) = layout.line(&placement, 0);
        wait_for(None, Duration::from_secs(10), || {
            let shot = common::screenshot(&monitor.name);
            distance(pixel_at(&shot, s, lx, ly), primary) <= 3
        })
    };
    kill_clients(class);
    assert!(
        launched,
        "the click launched {class} (clients: {:?})\n{}",
        client_classes(),
        shell.log_text()
    );
    assert!(
        lined,
        "{}: the launched app's window marks its icon (primary line, in front)",
        monitor.name
    );
}

/// The frame's layer surface of an output.
fn frame_level(output: &str) -> Option<u32> {
    common::layers()
        .into_iter()
        .find(|layer| layer.output == output && layer.namespace == "hyper-shell:frame")
        .map(|layer| layer.level)
}

// The dock's third button (home, after the overview's; Android's home key): a click asks HyperWM's home, which hides
// the windows in place (the desktop and the frame stay in their layers), a second click brings the windows back
// (ShellState.toggleHome). The shell follows HyperWM's home state (Event::Home): after HyperWM ended home on its own (an
// activation of the hidden window), a press still goes home instead of trying to leave it.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_home_button_sends_the_windows_under_the_desktop_and_a_second_press_brings_them_back() {
    let shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(30));
    let monitors = monitors();
    let app = test_app();
    let class = "org.example.RigHomeButton";
    let _window = open_toplevel(&app, class);
    assert!(wait_for(
        Some(&app),
        Duration::from_secs(10),
        || active_class() == class
    ));
    // The window's output: the focused one.
    let focused = hyperctl(&["monitors"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|monitor| monitor["focused"].as_bool() == Some(true))
        .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
        .expect("a focused monitor");
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.name == focused)
        .expect("the focused monitor");
    let level = |output: &str| wallpapers_of(output).first().map(|layer| layer.level);
    let in_place = |output: &str| level(output) == Some(0) && frame_level(output) == Some(2);
    assert!(wait_for(Some(&app), Duration::from_secs(10), || in_place(
        &monitor.name
    )));
    // Home's button: the slot before the items (one running app: the window of the test).
    let layout = Layout::of(monitor);
    let placement = layout.placement(1);
    let home = layout.slot_center(&placement, -1);
    let workspace = workspace_of(class);
    settled_shot(Some(&app), &monitor.name, Duration::from_secs(5));
    click(monitor, home);
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || home_on(
            class, &workspace
        )),
        "{}: the window hidden in place (clients: {:?})\n{}",
        monitor.name,
        hyperctl(&["clients"]),
        shell.log_text()
    );
    assert_ne!(active_class(), class, "no hidden window keeps the focus");
    wait_for(Some(&app), Duration::from_millis(600), || false);
    assert!(
        in_place(&monitor.name),
        "{}: the desktop and the frame stay in their layers (layers: {:?})",
        monitor.name,
        common::layers()
    );
    let others_stay = monitors
        .iter()
        .filter(|other| other.name != monitor.name)
        .all(|other| level(&other.name) == Some(0));
    assert!(others_stay, "no other screen changes");
    // The dock stands where it was: a second click brings the windows back. The pointer moves a little first: in the
    // rig a press at the very place of the last one, with no motion since, may not reach the shell (observed in the
    // rig with the old raised frame; kept as a precaution).
    click(monitor, (home.0 + 3.0, home.1 + 3.0));
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || {
            shown_on(class, &workspace) && active_class() == class
        }),
        "{}: the window back with the focus (clients: {:?})\n{}",
        monitor.name,
        hyperctl(&["clients"]),
        shell.log_text()
    );
    assert!(in_place(&monitor.name));
    // Home again, ended by HyperWM on its own: the hidden window activated through HyperWM's focuswindow.
    click(monitor, home);
    assert!(wait_for(Some(&app), Duration::from_secs(10), || home_on(
        class, &workspace
    )));
    common::dispatch("focuswindow", &format!("address:{}", address_of(class)));
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || shown_on(
            class, &workspace
        )),
        "the activation ends home: {:?}",
        hyperctl(&["clients"])
    );
    wait_for(Some(&app), Duration::from_millis(600), || false);
    // The shell followed: the button goes home again.
    click(monitor, (home.0 - 3.0, home.1 - 3.0));
    assert!(
        wait_for(Some(&app), Duration::from_secs(10), || home_on(
            class, &workspace
        )),
        "{}: a press after HyperWM ended home goes home (clients: {:?})\n{}",
        monitor.name,
        hyperctl(&["clients"]),
        shell.log_text()
    );
    assert!(in_place(&monitor.name));
    assert!(
        client_classes().iter().any(|other| other == class),
        "the window is still there"
    );
}
