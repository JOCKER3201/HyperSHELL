// hyper-shell, no QML counterpart: screenshots for a visual review, taken in the rig. Not a check: every test here
// only writes PNG files (and prints what it wrote); the pictures are looked at by a person. Run it as the other rig
// tests are run, with `HYPERTK_SHOTS_DIR` naming the directory the pictures go to (default: the test's own
// directory under the target directory):
//
//   HYPERTK_SHOTS_DIR=/some/dir cargo test --offline --locked -p hyper-shell --test rig_verify_shots -- --ignored --test-threads=1 --nocapture
//
// settings_pages: every settings category and page, scrolled in steps so that every section shows; the appearance page's
// wallpaper section in both modes. desktop_and_dock: the desktop with the dock and close crops of both ends of the
// dock. app_grid: all apps on a 16:9 and on a 21:9 output. frame_corner: the frame's corners and sides next to a
// window. notification_bubble: a notification pop-up while the pointer rests on it (its close button shows).

#![allow(dead_code)]

mod common;
mod p2_core_support;
mod settings_support;
mod tiles_network_support;

#[path = "../src/services/fakes/bluez.rs"]
mod fake_bluez;
#[path = "../src/services/fakes/nm.rs"]
mod fake_nm;

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::thread::sleep;
use std::time::Duration;

use hypertk::gvariant::Variant;
use hypertk_dbus::testing::PrivateBus;
use serde_json::Value;
use settings_support::{
    CloseSettingsOnDrop, Rect, click_in_window, clients, layout, monitor_box, pointer, settings,
    wait_for, window, window_screenshot,
};
use tiles_network_support::fixture_program;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// A picture: width, height and straight RGBA8 pixels.
type Picture = (u32, u32, Vec<u8>);

/// Where the pictures go: `$HYPERTK_SHOTS_DIR`, else a directory of the test under the target directory.
/// A screenshot taken for a crop: its name, the picture, its scale and the box to crop.
type Shot = (String, Picture, f64, (f64, f64, f64, f64));

fn shots_dir() -> PathBuf {
    let dir = std::env::var_os("HYPERTK_SHOTS_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| common::test_dir("verify-shots"));
    std::fs::create_dir_all(&dir).expect("the shots directory");
    dir
}

/// Writes a picture as a PNG file.
fn write_png(path: &Path, picture: &Picture) {
    let file = std::fs::File::create(path).expect("a PNG file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), picture.0, picture.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("a PNG header")
        .write_image_data(&picture.2)
        .expect("PNG data");
}

/// Reads a PNG file as straight RGBA8.
fn read_png(path: &Path) -> Picture {
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(path).expect("a PNG file"),
    ));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buffer = vec![0; reader.output_buffer_size().expect("a buffer size")];
    let info = reader.next_frame(&mut buffer).expect("the frame");
    let bytes = &buffer[..info.buffer_size()];
    let rgba = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => bytes.to_vec(),
        (png::ColorType::Rgb, png::BitDepth::Eight) => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),
        other => panic!("an unexpected PNG format {other:?}"),
    };
    (info.width, info.height, rgba)
}

/// The part of `picture` at (`x`, `y`) of size `width` x `height` (clamped to the picture), every pixel repeated
/// `zoom` times in both directions.
fn crop(picture: &Picture, x: i64, y: i64, width: i64, height: i64, zoom: u32) -> Picture {
    let left = x.clamp(0, i64::from(picture.0));
    let top = y.clamp(0, i64::from(picture.1));
    let right = (x + width).clamp(left, i64::from(picture.0));
    let bottom = (y + height).clamp(top, i64::from(picture.1));
    let (out_width, out_height) = ((right - left) as u32 * zoom, (bottom - top) as u32 * zoom);
    let mut pixels = Vec::with_capacity((out_width * out_height * 4) as usize);
    for out_y in 0..out_height {
        let source_y = top as u32 + out_y / zoom;
        for out_x in 0..out_width {
            let source_x = left as u32 + out_x / zoom;
            let at = ((source_y * picture.0 + source_x) * 4) as usize;
            pixels.extend_from_slice(&picture.2[at..at + 4]);
        }
    }
    (out_width, out_height, pixels)
}

/// Whether two pictures of the same size differ in fewer than 0.3 % of the pixels of the region.
fn nearly_equal(a: &Picture, b: &Picture, region: Rect) -> bool {
    if (a.0, a.1) != (b.0, b.1) {
        return false;
    }
    let (left, top) = (region.x.max(0.0) as u32, region.y.max(0.0) as u32);
    let right = ((region.x + region.width) as u32).min(a.0);
    let bottom = ((region.y + region.height) as u32).min(a.1);
    let mut different = 0usize;
    let mut total = 0usize;
    for y in top..bottom {
        for x in left..right {
            let at = ((y * a.0 + x) * 4) as usize;
            total += 1;
            if a.2[at..at + 3] != b.2[at..at + 3] {
                different += 1;
            }
        }
    }
    different * 1000 <= total * 3
}

/// A fixture window (`hypertk-toplevel`), killed by its PID on drop.
struct TestWindow(Child);

impl TestWindow {
    /// A window of app id `class` and size `size` ("640x400"), waited for until HyperWM lists it.
    fn open(class: &str, size: &str) -> TestWindow {
        let child = common::rig_command(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", class, "--title", class, "--color", "3050c0"])
        .args(["--size", size, "--seconds", "300", "--shm"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("hypertk-toplevel starts");
        let window = TestWindow(child);
        assert!(
            wait_for(Duration::from_secs(20), || client(class).is_some()),
            "{class} did not map"
        );
        window
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The client of app id `class` as `hyperctl -j clients` lists it.
fn client(class: &str) -> Option<Value> {
    common::hyperctl_json(&["clients", "-j"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|client| client["class"].as_str() == Some(class))
}

/// An output of the rig at scale 1, left to right.
fn output(width: u32, height: u32) -> common::RigOutput {
    common::RigOutput {
        width,
        height,
        scale: 1.0,
    }
}

/// Prints one line of the list the review index is made from.
fn report(file: &Path, what: &str) {
    println!(
        "SHOT\t{}\t{what}",
        file.file_name().unwrap_or_default().to_string_lossy()
    );
}

/// Saves a picture as `<name>.png` in the shots directory and lists it.
fn save(dir: &Path, name: &str, picture: &Picture, what: &str) {
    let file = dir.join(format!("{name}.png"));
    write_png(&file, picture);
    report(&file, what);
}

/// The Vulkan drivers' manifests of the system's data directories (a fixture replaces `XDG_DATA_DIRS`).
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

/// Fixture applications: desktop files under `<dir>/share/applications`, each running `hypertk-toplevel` with its own
/// app id for five minutes. Returns the data directory.
fn fixture_applications(dir: &Path, names: &[&str]) -> PathBuf {
    let data = dir.join("share");
    let applications = data.join("applications");
    std::fs::create_dir_all(&applications).expect("the applications directory");
    let toplevel = common::hypertk_program("hypertk-toplevel", "HYPERTK_TOPLEVEL");
    for name in names {
        let id = format!("org.example.{}", name.replace(' ', ""));
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={name}\n\
             Exec=\"{}\" --app-id {id} --title \"{name}\" --seconds 300\n",
            toplevel.display()
        );
        std::fs::write(applications.join(format!("{id}.desktop")), text).expect("a desktop file");
    }
    data
}

/// Names of fixture applications for the dock and the app grid.
const APPS: &[&str] = &[
    "Files",
    "Clock",
    "Notes",
    "Calendar",
    "Terminal",
    "Browser",
    "Mail",
    "Music",
    "Photos",
    "Videos",
    "Maps",
    "Weather",
    "Calculator",
    "Contacts",
    "Settings Demo",
    "Text Editor",
    "Archive Manager",
    "Disk Usage",
    "System Monitor",
    "Image Viewer",
    "Document Viewer",
    "Screenshot Tool",
    "Fonts",
    "Characters",
    "Passwords",
    "Backups",
    "Camera",
    "Recorder",
    "Sketchpad",
    "Spreadsheet",
    "Slides",
    "Chess",
    "Puzzle",
    "Dictionary",
    "Translator",
    "Clocks World",
    "Timer",
    "Stopwatch",
    "Radio",
    "Podcasts",
];

/// A shell with the full desktop on `outputs` and the fixture applications as its only ones.
fn start_desktop(name: &str, outputs: Vec<common::RigOutput>) -> common::RunningShell {
    start_desktop_with(name, outputs, &[])
}

/// [`start_desktop`] with more variables for the shell.
fn start_desktop_with(
    name: &str,
    outputs: Vec<common::RigOutput>,
    extra: &[(&str, &str)],
) -> common::RunningShell {
    let dir = common::test_dir(name);
    let data = fixture_applications(&dir, APPS);
    let config = dir.join("etc");
    std::fs::create_dir_all(&config).expect("the configuration directory");
    // The dock's items: seven apps and a folder of two, written into the test's state file before the start (the
    // dock's first apps are then not chosen from the machine's defaults).
    let app = |name: &str| format!("org.example.{}", name.replace(' ', ""));
    let model = serde_json::json!({
        "version": 1,
        "next": 12,
        "items": {
            "1": {"kind": "app", "app": app("Files")},
            "2": {"kind": "app", "app": app("Terminal")},
            "3": {"kind": "app", "app": app("Browser")},
            "4": {"kind": "app", "app": app("Mail")},
            "5": {"kind": "app", "app": app("Music")},
            "6": {"kind": "app", "app": app("Photos")},
            "7": {"kind": "app", "app": app("Calendar")},
            "8": {"kind": "folder", "name": "Tools", "items": ["9", "10"]},
            "9": {"kind": "app", "app": app("Calculator")},
            "10": {"kind": "app", "app": app("Clock")},
        },
        "dock": ["1", "2", "3", "4", "5", "6", "7", "8"],
        "allApps": [],
        "desktop": {},
    });
    common::prepare_defaults(&dir);
    common::set_shell_setting(&dir, "home_items", Variant::String(model.to_string()));
    common::set_shell_setting(&dir, "dock_defaults_applied", Variant::Boolean(true));
    common::start_shell_with(common::ShellStart {
        dir: Some(dir),
        env: vec![
            ("HYPER_SHELL_INPUT".into(), INPUT.into()),
            ("HYPER_SHELL_DEV".into(), "1".into()),
            ("XDG_DATA_DIRS".into(), data.to_string_lossy().into_owned()),
            (
                "XDG_CONFIG_DIRS".into(),
                config.to_string_lossy().into_owned(),
            ),
            ("VK_DRIVER_FILES".into(), vulkan_drivers()),
        ]
        .into_iter()
        .chain(
            extra
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
        )
        .collect(),
        outputs,
        timeout: Duration::from_secs(60),
        ..common::ShellStart::default()
    })
}

/// `hyper-shell ipc home state` as JSON.
fn home_state() -> Value {
    let (code, text) = common::ipc(&["home", "state"]);
    assert_eq!(code, 0, "home state: {text}");
    serde_json::from_str(text.trim()).expect("the home state's JSON")
}

/// An output's position and scale as `hyperctl monitors -j` reports them: (x, y, scale).
fn place_of(output: &str) -> (f64, f64, f64) {
    let monitor = common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"].as_str() == Some(output))
        .unwrap_or_else(|| panic!("no monitor {output}"));
    let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
    (number("x"), number("y"), number("scale").max(0.1))
}

/// A crop of a screenshot of an output by a rectangle in the output's logical pixels, zoomed.
fn crop_logical(
    shot: &Picture,
    scale: f64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    zoom: u32,
) -> Picture {
    crop(
        shot,
        (x * scale).floor() as i64,
        (y * scale).floor() as i64,
        (width * scale).ceil() as i64,
        (height * scale).ceil() as i64,
        zoom,
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------------------------

/// The pages to shoot (ids of crates/hyper-settings/src/registry.rs, as the review asked for them).
const PAGES: &[&str] = &[
    "appearance",
    "appearance/themes",
    "desktop/home",
    "desktop/quick-settings",
    "desktop/keyboards",
    "desktop/screensaver",
    "desktop/recording",
    "desktop/session",
    "desktop/background-apps",
    "desktop/screen-sharing",
    "notifications",
    "sound",
    "displays/screens",
    "displays/night-light",
    "input/shortcuts",
    "input/keyboard",
    "input/mouse",
    "accessibility",
    "power",
    "network/wifi",
    "network/wired",
    "network/vpn",
    "network/mobile",
    "network/hotspot",
    "network/proxy",
    "network/status",
    "bluetooth",
    "users",
    "privacy",
    "apps",
    "region/datetime",
    "region/language",
    "printers",
    "about",
];

/// The most pictures of one page.
const MOST_SHOTS: usize = 16;

/// The settings application's row places (id, top) of the rows the report lists.
fn row_places() -> Vec<(String, f64)> {
    layout()["rows"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    Some((row["id"].as_str()?.to_owned(), row["rect"]["y"].as_f64()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Rolls the wheel `notches` over the left edge of the settings window's content pane (positive: down). The edge is
/// outside every row's controls, so no slider or menu takes the wheel.
fn scroll_pane(pane: Rect, notches: i32) {
    let (window_x, window_y, _, _, output) = window().expect("the settings window is open");
    let (output_x, output_y, _, _) = monitor_box(&output);
    let x = window_x - output_x + pane.x + 8.0;
    let y = window_y - output_y + pane.y + pane.height / 2.0;
    pointer(
        &output,
        &[
            // A pointer that is already where it is told to move sends no motion, and a wheel turn needs the
            // pointer to have entered the content: come from a point above it first.
            "move".to_owned(),
            x.round().to_string(),
            (y - 60.0).round().to_string(),
            "wait".to_owned(),
            "150".to_owned(),
            "move".to_owned(),
            x.round().to_string(),
            y.round().to_string(),
            "wait".to_owned(),
            "200".to_owned(),
            "scroll".to_owned(),
            notches.to_string(),
        ],
    );
}

/// How many logical pixels the content moves per wheel notch: two notches on the current page, read from the places
/// of the rows both reports list; the page is scrolled back to its top. Falls back to 48.
fn pixels_per_notch(pane: Rect) -> f64 {
    let before = row_places();
    scroll_pane(pane, 2);
    sleep(Duration::from_millis(1200));
    let after = row_places();
    let mut shifts: Vec<f64> = before
        .iter()
        .filter_map(|(id, y)| {
            after
                .iter()
                .find(|(other, _)| other == id)
                .map(|(_, moved)| (y - moved) / 2.0)
        })
        .filter(|shift| *shift > 1.0)
        .collect();
    scroll_pane(pane, -40);
    sleep(Duration::from_millis(1200));
    if shifts.is_empty() {
        return 48.0;
    }
    shifts.sort_by(f64::total_cmp);
    shifts[shifts.len() / 2]
}

/// Opens `target`, waits for it, and takes a picture of the window, then one after each wheel step of about 80 % of
/// the pane's height until the page no longer moves. Returns how many pictures were taken.
fn shoot_page(dir: &Path, target: &str, title: &str, per_notch: f64) -> usize {
    assert_eq!(settings("open", &[target]), "", "{target}");
    let opened = wait_for(Duration::from_secs(10), || {
        settings("current", &[]) == target
    });
    if !opened {
        println!(
            "PROBLEM\t{target} did not become the current page ({})",
            settings("current", &[])
        );
    }
    sleep(Duration::from_millis(1200));
    let report_now = layout();
    let hub = report_now["hub"]
        .as_array()
        .is_some_and(|hub| !hub.is_empty());
    let pane = Rect::of(&report_now["pane"]).expect("the pane");
    let notches = ((0.8 * pane.height / per_notch).floor() as i32).max(1);
    let base = format!(
        "settings-{}{}",
        if hub { "hub-" } else { "" },
        target.replace('/', "-")
    );
    let kind = if hub { "category hub" } else { "page" };
    let first = window_screenshot(dir, &format!("{base}-01"));
    report(&first, &format!("settings {kind} {target} ({title}), top"));
    let mut previous = read_png(&first);
    let mut taken = 1;
    while taken < MOST_SHOTS {
        scroll_pane(pane, notches);
        sleep(Duration::from_millis(1000));
        let file = window_screenshot(dir, &format!("{base}-{:02}", taken + 1));
        let now = read_png(&file);
        if nearly_equal(&previous, &now, pane) {
            let _ = std::fs::remove_file(&file);
            break;
        }
        taken += 1;
        report(
            &file,
            &format!(
                "settings {kind} {target} ({title}), scrolled down, step {}",
                taken - 1
            ),
        );
        previous = now;
    }
    taken
}

/// The shell with the settings application's fakes: NetworkManager and bluetoothd on the shell's private system bus,
/// a private PipeWire daemon, stand-ins for CUPS's programs. Kept alive by the caller.
struct SettingsRig {
    shell: common::RunningShell,
    _nm: fake_nm::FakeNm,
    _bluez: fake_bluez::FakeBluez,
    _pipewire: Option<p2_core_support::pipewire::Daemon>,
    _bus: PrivateBus,
}

const PRINTERS: &str =
    "printer Photo_Printer is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
printer Office_Laser is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
system default destination: Office_Laser";

const JOBS: &str =
    "Office_Laser-7           rigger           2048000   Mon 21 Dec 2026 10:05:00 AM UTC";

impl SettingsRig {
    fn start(outputs: Vec<common::RigOutput>) -> SettingsRig {
        let dir = common::test_dir("verify-settings");
        let cups = dir.join("cups");
        std::fs::create_dir_all(&cups).expect("the stand-ins' directory");
        fixture_program(
            &cups,
            "lpstat",
            &format!(
                r#"case "$1" in
  -r) echo "scheduler is running" ;;
  -p) cat <<'EOT'
{PRINTERS}
EOT
  ;;
  -o) cat <<'EOT'
{JOBS}
EOT
  ;;
esac
exit 0"#
            ),
        );
        fixture_program(&cups, "lpoptions", "exit 0");
        fixture_program(&cups, "cancel", "exit 0");
        let bus = PrivateBus::start("rigvs").expect("dbus-daemon for the fakes' bus");
        let nm = fake_nm::FakeNm::start(&bus);
        let bluez = fake_bluez::FakeBluez::start(&bus);
        let pipewire = p2_core_support::pipewire::Daemon::start(&dir.join("pw"));
        let mut env: Vec<(String, String)> = vec![
            ("HYPER_SHELL_INPUT".into(), INPUT.into()),
            ("HYPER_SHELL_MODULES".into(), "Settings".into()),
            ("HYPER_SHELL_DEV".into(), "1".into()),
            ("USER".into(), "rigger".into()),
            ("DBUS_SYSTEM_BUS_ADDRESS".into(), bus.address().to_owned()),
            ("HYPER_SHELL_CUPS_BIN".into(), cups.display().to_string()),
            (
                "HYPER_SHELL_LPSTAT".into(),
                cups.join("lpstat").display().to_string(),
            ),
        ];
        if let Some(daemon) = &pipewire {
            daemon.set_metadata("default.audio.sink", r#"{"name":"test-sink"}"#);
            daemon.set_metadata("default.audio.source", r#"{"name":"test-source"}"#);
            env.push((
                "PIPEWIRE_REMOTE".into(),
                daemon.socket().display().to_string(),
            ));
        }
        let shell = common::start_shell_with(common::ShellStart {
            dir: Some(dir),
            env,
            outputs,
            timeout: Duration::from_secs(60),
            ..common::ShellStart::default()
        });
        SettingsRig {
            shell,
            _nm: nm,
            _bluez: bluez,
            _pipewire: pipewire,
            _bus: bus,
        }
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn settings_pages() {
    let dir = shots_dir();
    let rig = SettingsRig::start(vec![output(1920, 1080)]);
    let _close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &["appearance"]), "");
    assert!(
        wait_for(Duration::from_secs(20), || clients().len() == 1
            && layout().is_object()),
        "the settings window did not open"
    );
    sleep(Duration::from_millis(1500));
    let (_, _, width, height, output_name) = window().expect("the window");
    println!("INFO\tsettings window {width}x{height} on {output_name}");
    let pages: Value = serde_json::from_str(&settings("pages", &[])).expect("the pages' JSON");
    let listed: Vec<(String, String, bool)> = pages
        .as_array()
        .expect("a list")
        .iter()
        .map(|page| {
            (
                page["id"].as_str().unwrap_or_default().to_owned(),
                page["title"].as_str().unwrap_or_default().to_owned(),
                page["available"].as_bool().unwrap_or(false),
            )
        })
        .collect();
    for wanted in PAGES {
        if !listed.iter().any(|(id, _, _)| id == wanted) {
            println!("PROBLEM\tthe page {wanted} is not in the settings application's page list");
        }
    }
    for (id, _, _) in &listed {
        if !PAGES.contains(&id.as_str()) {
            println!(
                "PROBLEM\tthe page {id} is in the page list but was not asked for (shot anyway)"
            );
        }
    }
    let pane = Rect::of(&layout()["pane"]).expect("the pane");
    let per_notch = pixels_per_notch(pane);
    println!("INFO\t{per_notch:.1} px per wheel notch");
    // Every category (a hub shows its pages' list), then every page.
    let sidebar: Vec<(String, String)> = layout()["sidebar"]
        .as_array()
        .expect("the sidebar")
        .iter()
        .filter_map(|entry| {
            Some((
                entry["id"].as_str()?.to_owned(),
                entry["title"].as_str().unwrap_or_default().to_owned(),
            ))
        })
        .collect();
    let mut targets = sidebar;
    for (id, title, _) in &listed {
        if !targets.iter().any(|(known, _)| known == id) {
            targets.push((id.clone(), title.clone()));
        }
    }
    for (target, title) in &targets {
        let shots = shoot_page(&dir, target, title, per_notch);
        println!("INFO\t{target}: {shots} picture(s)");
    }
    // The page list again, now that the services have answered: a page that still says it is unavailable.
    let pages: Value = serde_json::from_str(&settings("pages", &[])).expect("the pages' JSON");
    for page in pages.as_array().into_iter().flatten() {
        if page["available"] == false {
            println!(
                "INFO\t{} ({}) says available=false in `pages` after all pages were visited",
                page["id"], page["title"]
            );
        }
    }
    // The appearance page's wallpaper section in both modes.
    const TYPE_ROW: &str = "/org/hyperde/shell/wallpaper-video/enabled";
    let type_row = || {
        layout()["rows"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == TYPE_ROW).cloned())
            .expect("the wallpaper type row")
    };
    assert_eq!(settings("open", &[TYPE_ROW]), "");
    sleep(Duration::from_millis(1500));
    let still = window_screenshot(&dir, "settings-appearance-wallpaper-still");
    report(
        &still,
        "appearance page, Wallpaper section, mode Still image (the row is scrolled to and highlighted)",
    );
    click_in_window(
        Rect::of(&type_row()["parts"]["segment1"])
            .expect("the Video segment")
            .centre(),
    );
    sleep(Duration::from_millis(1500));
    assert_eq!(settings("open", &[TYPE_ROW]), "");
    sleep(Duration::from_millis(1500));
    let shown = window_screenshot(&dir, "settings-appearance-wallpaper-video-01");
    report(
        &shown,
        "appearance page, Wallpaper section, mode Video (the row is scrolled to and highlighted)",
    );
    let pane = Rect::of(&layout()["pane"]).expect("the pane");
    scroll_pane(
        pane,
        ((0.5 * pane.height / per_notch).floor() as i32).max(1),
    );
    sleep(Duration::from_millis(1000));
    let more = window_screenshot(&dir, "settings-appearance-wallpaper-video-02");
    report(
        &more,
        "appearance page, Wallpaper section in Video mode, scrolled down half a pane",
    );
    // Back to the still image.
    assert_eq!(settings("open", &[TYPE_ROW]), "");
    sleep(Duration::from_millis(1000));
    click_in_window(
        Rect::of(&type_row()["parts"]["segment0"])
            .expect("the Still segment")
            .centre(),
    );
    sleep(Duration::from_millis(500));
    for line in rig
        .shell
        .log_text()
        .lines()
        .filter(|line| line.contains("panicked"))
    {
        println!("PROBLEM\tthe shell's log has: {line}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The desktop and the dock
// ---------------------------------------------------------------------------------------------------------------

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn desktop_and_dock() {
    let dir = shots_dir();
    let _shell = start_desktop("verify-dock", common::default_outputs());
    // The shell's desktop settles (wallpaper, dock items, first frames).
    sleep(Duration::from_secs(3));
    let state = home_state();
    println!(
        "INFO\thome state keys: {}",
        state.as_object().map_or(String::new(), |o| o
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", "))
    );
    let outputs: Vec<String> = common::monitors()
        .iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .collect();
    let mut taken = Vec::new();
    for name in &outputs {
        let shot = common::screenshot(name);
        let (_, _, scale) = place_of(name);
        let rect = &home_state()["dock"][name.as_str()]["rect"];
        let number = |key: &str| rect[key].as_f64().unwrap_or(0.0);
        let (x, y, w, h) = (number("x"), number("y"), number("width"), number("height"));
        println!(
            "INFO\t{name}: dock rect x={x} y={y} w={w} h={h}, scale {scale}, items {}",
            home_state()["dockItems"]
        );
        save(
            &dir,
            &format!("desktop-dock-{name}"),
            &shot,
            &format!("the whole desktop on {name} with the dock, no window open"),
        );
        taken.push((name.clone(), shot, scale, (x, y, w, h)));
    }
    let crops = |tag: &str, taken: &[Shot], what: &str| {
        for (name, shot, scale, (x, y, w, h)) in taken {
            let margin = 24.0;
            let reach = 260.0_f64.min(if w >= h { *w } else { *h });
            let (first, second) = if w >= h {
                (
                    (x - margin, y - margin, reach + margin, h + 2.0 * margin),
                    (x + w - reach, y - margin, reach + margin, h + 2.0 * margin),
                )
            } else {
                (
                    (x - margin, y - margin, w + 2.0 * margin, reach + margin),
                    (x - margin, y + h - reach, w + 2.0 * margin, reach + margin),
                )
            };
            let (start_name, end_name) = if w >= h {
                ("left", "right")
            } else {
                ("top", "bottom")
            };
            for (end, (cx, cy, cw, ch)) in [(start_name, first), (end_name, second)] {
                let picture = crop_logical(shot, *scale, cx, cy, cw, ch, 3);
                save(
                    &dir,
                    &format!("dock-end-{end}-{tag}-{name}"),
                    &picture,
                    &format!(
                        "{what}: the {end} end of the dock on {name}, 3x zoom, 24 px of margin around the dock"
                    ),
                );
            }
        }
    };
    crops("idle", &taken, "no window open");
    // With a running app: the dock shows its indicator and the item order may change.
    let window = TestWindow::open("org.example.Files", "640x400");
    sleep(Duration::from_secs(2));
    let mut taken = Vec::new();
    for name in &outputs {
        let shot = common::screenshot(name);
        let (_, _, scale) = place_of(name);
        let rect = &home_state()["dock"][name.as_str()]["rect"];
        let number = |key: &str| rect[key].as_f64().unwrap_or(0.0);
        save(
            &dir,
            &format!("desktop-window-dock-{name}"),
            &shot,
            &format!("the whole desktop on {name} with one window open and the dock"),
        );
        taken.push((
            name.clone(),
            shot,
            scale,
            (number("x"), number("y"), number("width"), number("height")),
        ));
    }
    crops("running", &taken, "one window open");
    drop(window);
}

// ---------------------------------------------------------------------------------------------------------------
// All apps on 16:9 and 21:9
// ---------------------------------------------------------------------------------------------------------------

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn app_grid() {
    let dir = shots_dir();
    let _shell = start_desktop("verify-grid", vec![output(1920, 1080), output(2560, 1080)]);
    sleep(Duration::from_secs(3));
    for (name, ratio) in [("HTK-1", "16:9 (1920x1080)"), ("HTK-2", "21:9 (2560x1080)")] {
        let (code, _) = common::ipc(&["appdrawer", "toggle", name]);
        assert_eq!(code, 0);
        let opened = wait_for(Duration::from_secs(8), || {
            let (_, text) = common::ipc(&["appdrawer", "state"]);
            serde_json::from_str::<Value>(text.trim()).is_ok_and(|state| {
                state["screens"][name]["state"] == "open"
                    && state["screens"][name]["progress"] == 1.0
            })
        });
        if !opened {
            println!("PROBLEM\tall apps did not open on {name}");
        }
        sleep(Duration::from_millis(1000));
        let (_, state) = common::ipc(&["appdrawer", "state"]);
        println!("INFO\t{name} all apps state: {}", state.trim());
        let shot = common::screenshot(name);
        let (_, _, scale) = place_of(name);
        let logical_width = f64::from(shot.0) / scale;
        for (end, x) in [("left", 0.0), ("right", logical_width - 260.0)] {
            save(
                &dir,
                &format!("app-grid-top-{end}-{}", name.to_lowercase()),
                &crop_logical(&shot, scale, x, 0.0, 260.0, 120.0, 3),
                &format!(
                    "{name}: the {end} 260 px of the top 120 px (the search field's gap to the {end} edge and to the top), 3x zoom"
                ),
            );
        }
        save(
            &dir,
            &format!("app-grid-{}", name.to_lowercase()),
            &shot,
            &format!("all apps open on {name}, a {ratio} output, 40 fixture applications"),
        );
        let (code, _) = common::ipc(&["appdrawer", "toggle", name]);
        assert_eq!(code, 0);
        assert!(wait_for(Duration::from_secs(8), || {
            let (_, text) = common::ipc(&["appdrawer", "state"]);
            serde_json::from_str::<Value>(text.trim())
                .is_ok_and(|state| state["screens"][name]["state"] == "closed")
        }));
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The frame next to a window
// ---------------------------------------------------------------------------------------------------------------

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn frame_corner() {
    let dir = shots_dir();
    let _shell = start_desktop("verify-frame", vec![output(1280, 720)]);
    sleep(Duration::from_secs(3));
    let window = TestWindow::open("org.example.Files", "640x400");
    assert!(
        wait_for(Duration::from_secs(10), || {
            let Some(client) = client("org.example.Files") else {
                return false;
            };
            client["size"][0].as_f64().unwrap_or(0.0) > 800.0
        }),
        "the window did not tile to the work area: {:?}",
        client("org.example.Files")
    );
    sleep(Duration::from_secs(2));
    let name = "HTK-1";
    let (output_x, output_y, scale) = place_of(name);
    let client = client("org.example.Files").expect("the window");
    let number = |value: &Value| value.as_f64().unwrap_or(0.0);
    let (wx, wy) = (
        number(&client["at"][0]) - output_x,
        number(&client["at"][1]) - output_y,
    );
    let (ww, wh) = (number(&client["size"][0]), number(&client["size"][1]));
    let reserved = common::reserved(name);
    println!(
        "INFO\twindow at ({wx}, {wy}) size {ww}x{wh} on {name} (scale {scale}); reserved left/top/right/bottom {reserved:?}"
    );
    println!(
        "INFO\tgap between the reserved area and the window: left {}, top {}, right {}, bottom {}",
        wx - f64::from(reserved[0]),
        wy - f64::from(reserved[1]),
        1280.0 - f64::from(reserved[2]) - (wx + ww),
        720.0 - f64::from(reserved[3]) - (wy + wh)
    );
    let shot = common::screenshot(name);
    save(
        &dir,
        "frame-window-whole",
        &shot,
        "the whole output with one tiled window, frame and dock around it",
    );
    let span = 90.0;
    let corner = |tag: &str, x: f64, y: f64, what: &str| {
        let picture = crop_logical(&shot, scale, x, y, span, span, 5);
        save(&dir, &format!("frame-corner-{tag}"), &picture, what);
    };
    // Each crop starts or ends at the output's edge, so that the frame's band, its rounded cutout and the window's
    // corner are all in it.
    corner(
        "top-left",
        0.0,
        wy - span + 40.0,
        "frame corner at the top left, next to the window's corner, 5x zoom (logical 90x90 px)",
    );
    corner(
        "top-right",
        wx + ww - span + 40.0,
        wy - span + 40.0,
        "frame corner at the top right, 5x zoom (logical 90x90 px)",
    );
    corner(
        "bottom-left",
        wx - 40.0,
        wy + wh - 50.0,
        "frame corner at the bottom left, 5x zoom (logical 90x90 px)",
    );
    corner(
        "bottom-right",
        wx + ww - 50.0,
        wy + wh - 50.0,
        "frame corner at the bottom right, 5x zoom (logical 90x90 px)",
    );
    let side = |tag: &str, x: f64, y: f64, w: f64, h: f64, what: &str| {
        let picture = crop_logical(&shot, scale, x, y, w, h, 4);
        save(&dir, &format!("frame-side-{tag}"), &picture, what);
    };
    side(
        "left",
        wx - 60.0,
        wy + wh / 2.0 - 45.0,
        120.0,
        90.0,
        "the left side midway: the frame's edge, the gap and the window's edge, 4x zoom (logical 120x90 px)",
    );
    side(
        "right",
        wx + ww - 60.0,
        wy + wh / 2.0 - 45.0,
        120.0,
        90.0,
        "the right side midway, 4x zoom (logical 120x90 px)",
    );
    side(
        "top",
        wx + ww / 2.0 - 60.0,
        wy - 60.0,
        120.0,
        90.0,
        "the top side midway, 4x zoom (logical 120x90 px)",
    );
    side(
        "bottom",
        wx + ww / 2.0 - 60.0,
        wy + wh - 40.0,
        120.0,
        90.0,
        "the bottom side midway, 4x zoom (logical 120x90 px)",
    );
    drop(window);
}

/// The bounding box (left, top, right, bottom, in pixels) of the pixels that differ by more than 24 in a colour channel.
fn changed_box(before: &Picture, after: &Picture) -> (f64, f64, f64, f64) {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..before.1.min(after.1) {
        for x in 0..before.0.min(after.0) {
            let at = ((y * before.0 + x) * 4) as usize;
            let different = (0..3).any(|k| before.2[at + k].abs_diff(after.2[at + k]) > 24);
            if different {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    assert!(left != u32::MAX, "nothing changed between the two pictures");
    (
        f64::from(left),
        f64::from(top),
        f64::from(right),
        f64::from(bottom),
    )
}

// ---------------------------------------------------------------------------------------------------------------
// A notification bubble with its close button
// ---------------------------------------------------------------------------------------------------------------

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn notification_bubble() {
    let dir = shots_dir();
    let shell = start_desktop("verify-notify", vec![output(1280, 720)]);
    // The notification server owns its name once the shell runs a moment.
    sleep(Duration::from_secs(4));
    let name = "HTK-1";
    let (_, _, scale) = place_of(name);
    let before = common::screenshot(name);
    let send = common::rig_command("notify-send")
        .args([
            "-a",
            "Rig Mail",
            "New message",
            "The review build is ready; the notes are in the usual place.",
        ])
        .env_clear()
        .envs(
            common::passed_env()
                .into_iter()
                .filter(|(name, _)| name == "DBUS_SESSION_BUS_ADDRESS" || name == "PATH"),
        )
        .stdin(Stdio::null())
        .status()
        .expect("notify-send runs");
    assert!(send.success(), "notify-send: {send}\n{}", shell.log_text());
    let popups = || -> Vec<common::LayerInfo> {
        common::layers()
            .into_iter()
            .filter(|layer| layer.namespace == "hyper-shell:notifications" && layer.output == name)
            .collect()
    };
    assert!(
        wait_for(Duration::from_secs(6), || !popups().is_empty()),
        "no pop-up:\n{}",
        shell.log_text()
    );
    // The pop-up slides in. Its window covers the output (only the card takes input), so the card is found as the
    // area that differs from the picture taken before the notification.
    sleep(Duration::from_millis(1200));
    let rest = common::screenshot(name);
    let (left, top, right, bottom) = changed_box(&before, &rest);
    println!("INFO\tthe card (changed area) is x {left}..{right}, y {top}..{bottom} of the output");
    let pad = 40.0;
    let region = (
        left - pad,
        top - pad,
        right - left + 2.0 * pad,
        bottom - top + 2.0 * pad,
    );
    save(
        &dir,
        "notification-bubble-pointer-away-whole",
        &rest,
        "the whole output with a notification pop-up, pointer elsewhere (the close button is hidden)",
    );
    save(
        &dir,
        "notification-bubble-pointer-away",
        &crop_logical(&rest, scale, region.0, region.1, region.2, region.3, 3),
        "the pop-up with the pointer elsewhere, 3x zoom",
    );
    // The pointer rests on the card: the close button shows. The pointer program stays alive for the hold.
    let (width, height) = (1280.0, 720.0);
    let middle = ((left + right) / 2.0, (top + bottom) / 2.0);
    let mut hold = common::rig_command(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ))
    .args([
        "--output",
        name,
        "--extent",
        &format!("{width}"),
        &format!("{height}"),
    ])
    .args([
        "wait",
        "300",
        "move",
        &format!("{}", middle.0.round()),
        &format!("{}", middle.1.round()),
        "wait",
        "9000",
    ])
    .stdin(Stdio::null())
    .spawn()
    .expect("hypertk-pointer");
    sleep(Duration::from_millis(1800));
    if popups().is_empty() {
        println!("PROBLEM\tthe pop-up went away while the pointer rested on it");
    }
    let held = common::screenshot(name);
    save(
        &dir,
        "notification-bubble-hover-whole",
        &held,
        "the whole output with the pointer resting on the notification pop-up (the close X shows)",
    );
    save(
        &dir,
        "notification-bubble-hover",
        &crop_logical(&held, scale, region.0, region.1, region.2, region.3, 3),
        "the pop-up with the pointer resting on it, close X visible, 3x zoom",
    );
    save(
        &dir,
        "notification-bubble-hover-1x",
        &crop_logical(&held, scale, region.0, region.1, region.2, region.3, 1),
        "the same crop at 1x, as it appears on screen",
    );
    let _ = hold.kill();
    let _ = hold.wait();
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn appearance_windows() {
    let dir = shots_dir();
    let _rig = SettingsRig::start(vec![output(1920, 1080)]);
    let _close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &["general.gaps_in"]), "");
    assert!(wait_for(Duration::from_secs(20), || clients().len() == 1
        && layout().is_object()));
    sleep(Duration::from_millis(1500));
    let row = |id: &str| {
        layout()["rows"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == id).cloned())
            .unwrap_or_else(|| panic!("no row {id}"))
    };
    for id in ["general.gaps_in", "general.gaps_out"] {
        println!("INFO\t{id} parts: {}", row(id)["parts"]);
    }
    // Both pairs of gaps as they come: linked, one "All sides" field each.
    let pane = Rect::of(&layout()["pane"]).expect("the pane");
    let _ = pane;
    assert_eq!(settings("open", &["general.gaps_out"]), "");
    sleep(Duration::from_millis(1500));
    let linked = window_screenshot(&dir, "settings-appearance-windows-linked");
    report(
        &linked,
        "appearance page, Windows section: inner and outer gaps linked (one All sides field each)",
    );
    let link = Rect::of(&row("general.gaps_out")["parts"]["link"]).or_else(|| {
        row("general.gaps_out")["parts"]
            .as_object()
            .and_then(|parts| parts.iter().find(|(name, _)| name.contains("link")))
            .and_then(|(_, rect)| Rect::of(rect))
    });
    let link = link.expect("a link part on the outer gaps row");
    click_in_window(link.centre());
    sleep(Duration::from_millis(1500));
    assert_eq!(settings("open", &["general.gaps_out"]), "");
    sleep(Duration::from_millis(1500));
    println!(
        "INFO\tafter unlinking: {}",
        row("general.gaps_out")["parts"]
    );
    let unlinked = window_screenshot(&dir, "settings-appearance-windows-unlinked");
    report(
        &unlinked,
        "appearance page, Windows section after unlinking the outer gaps (four fields; inner gaps still linked)",
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Rounding changed live, theme changes, sidebar highlight, overview
// ---------------------------------------------------------------------------------------------------------------

/// Sets HyperWM's `decoration:rounding` through the rig's `hyperwm.lua` and waits until HyperWM has it and the shell
/// had time to follow.
fn set_rounding(value: u32) {
    common::set_hyperwm_option("decoration.rounding", &value.to_string());
    assert!(
        wait_for(Duration::from_secs(10), || settings_support::option(
            "decoration:rounding"
        )
        .as_f64()
            == Some(f64::from(value))),
        "rounding {value} did not reach HyperWM"
    );
    sleep(Duration::from_millis(2500));
}

/// The window of app id `class` as (x, y, width, height) in its output's logical pixels.
fn window_box(class: &str, output_name: &str) -> (f64, f64, f64, f64) {
    let (output_x, output_y, _) = place_of(output_name);
    let client = client(class).unwrap_or_else(|| panic!("no window {class}"));
    let number = |value: &Value| value.as_f64().unwrap_or(0.0);
    (
        number(&client["at"][0]) - output_x,
        number(&client["at"][1]) - output_y,
        number(&client["size"][0]),
        number(&client["size"][1]),
    )
}

/// Waits until the window of app id `class` has tiled to the work area.
fn wait_tiled(class: &str) {
    assert!(
        wait_for(Duration::from_secs(10), || client(class).is_some_and(
            |client| client["size"][0].as_f64().unwrap_or(0.0) > 800.0
        )),
        "the window did not tile to the work area"
    );
    sleep(Duration::from_secs(2));
}

/// `notify-send ARGS` on the rig's session bus.
fn notify(args: &[&str]) {
    let status = common::rig_command("notify-send")
        .args(args)
        .env_clear()
        .envs(
            common::passed_env()
                .into_iter()
                .filter(|(name, _)| name == "DBUS_SESSION_BUS_ADDRESS" || name == "PATH"),
        )
        .stdin(Stdio::null())
        .status()
        .expect("notify-send runs");
    assert!(status.success(), "notify-send: {status}");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn rounding_live() {
    let dir = shots_dir();
    let _shell = start_desktop("verify-rounding", vec![output(1280, 720)]);
    sleep(Duration::from_secs(4));
    let name = "HTK-1";
    let (_, _, scale) = place_of(name);
    let window = TestWindow::open("org.example.Files", "640x400");
    wait_tiled("org.example.Files");
    set_rounding(0);
    let before = common::screenshot(name);
    // A critical notification stays up for every shot.
    notify(&[
        "-u",
        "critical",
        "-a",
        "Rig Mail",
        "New message",
        "The review build is ready.",
    ]);
    sleep(Duration::from_millis(2000));
    let (bl, bt, br, bb) = changed_box(&before, &common::screenshot(name));
    let (wx, wy, ww, wh) = window_box("org.example.Files", name);
    let dock = home_state()["dock"][name]["rect"].clone();
    let number = |key: &str| dock[key].as_f64().unwrap_or(0.0);
    for (change, rounding) in [0u32, 24].into_iter().enumerate() {
        set_rounding(rounding);
        let shot = common::screenshot(name);
        let tag = format!("rounding-{rounding}");
        let change = change + 1;
        save(
            &dir,
            &format!("desktop-{tag}"),
            &shot,
            &format!(
                "{name}: window, frame, dock and a notification bubble at decoration:rounding {rounding}, changed live (value {change} of 2, no restart)"
            ),
        );
        save(
            &dir,
            &format!("frame-corner-top-left-{tag}"),
            &crop_logical(&shot, scale, 0.0, wy - 50.0, 90.0, 90.0, 5),
            &format!("frame cutout corner and window corner (top left) at rounding {rounding}, 5x"),
        );
        save(
            &dir,
            &format!("frame-corner-bottom-right-{tag}"),
            &crop_logical(&shot, scale, wx + ww - 50.0, wy + wh - 50.0, 90.0, 90.0, 5),
            &format!(
                "frame cutout corner and window corner (bottom right) at rounding {rounding}, 5x"
            ),
        );
        save(
            &dir,
            &format!("dock-top-end-{tag}"),
            &crop_logical(
                &shot,
                scale,
                number("x") - 24.0,
                number("y") - 24.0,
                number("width") + 48.0,
                240.0,
                3,
            ),
            &format!("top end of the dock at rounding {rounding}, 3x"),
        );
        save(
            &dir,
            &format!("bubble-{tag}"),
            &crop_logical(
                &shot,
                scale,
                bl - 30.0,
                bt - 30.0,
                br - bl + 60.0,
                bb - bt + 60.0,
                3,
            ),
            &format!("the notification bubble at rounding {rounding}, 3x"),
        );
    }
    drop(window);
    // The settings window stays open while the rounding changes.
    assert_eq!(settings("open", &["appearance"]), "");
    assert!(wait_for(Duration::from_secs(20), || clients().len() == 1
        && layout().is_object()));
    let _close = CloseSettingsOnDrop;
    for (round, rounding) in [24u32, 0, 24].into_iter().enumerate() {
        set_rounding(rounding);
        for (page, label) in [
            ("/org/hyperde/shell/dark-mode", "style"),
            ("general.gaps_out", "windows"),
            ("about", "about"),
        ] {
            assert_eq!(settings("open", &[page]), "");
            sleep(Duration::from_millis(1500));
            let file = window_screenshot(
                &dir,
                &format!("settings-rounding-{rounding}-{label}-{}", round + 1),
            );
            report(
                &file,
                &format!(
                    "settings window ({label}) at decoration:rounding {rounding}, changed live with the window open (change {} of 3)",
                    round + 1
                ),
            );
        }
    }
}

/// The pixels across a window's left edge at mid height: the 8 columns around it as rgb.
fn border_pixels(shot: &Picture, scale: f64, wx: f64, wy: f64, wh: f64) -> Vec<[u8; 3]> {
    let y = ((wy + wh / 2.0) * scale) as u32;
    (-4i32..4)
        .map(|dx| {
            let x = (((wx * scale) as i32) + dx).max(0) as u32;
            let at = ((y * shot.0 + x) * 4) as usize;
            [shot.2[at], shot.2[at + 1], shot.2[at + 2]]
        })
        .collect()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn border_colour_after_theme_changes() {
    let dir = shots_dir();
    let shell = start_desktop("verify-border", vec![output(1280, 720)]);
    sleep(Duration::from_secs(4));
    let name = "HTK-1";
    let (_, _, scale) = place_of(name);
    let _window = TestWindow::open("org.example.Files", "640x400");
    wait_tiled("org.example.Files");
    let (wx, wy, _, wh) = window_box("org.example.Files", name);
    common::set_shell_setting(&shell.dir, "theme_source", Variant::String("accent".into()));
    let mut seen: Vec<Vec<[u8; 3]>> = Vec::new();
    for (step, seed) in [
        ("1-start", "#2e7d32"),
        ("2-first-change", "#c62828"),
        ("3-second-change", "#1565c0"),
    ] {
        common::set_shell_setting(&shell.dir, "seed_color", Variant::String(seed.into()));
        sleep(Duration::from_secs(4));
        let shot = common::screenshot(name);
        let pixels = border_pixels(&shot, scale, wx, wy, wh);
        println!("INFO\tborder pixels at {step} (accent {seed}): {pixels:?}");
        save(
            &dir,
            &format!("border-{step}-whole"),
            &shot,
            &format!("whole output, accent colour {seed} ({step})"),
        );
        save(
            &dir,
            &format!("border-{step}-corner"),
            &crop_logical(&shot, scale, wx - 25.0, wy - 25.0, 80.0, 80.0, 6),
            &format!("window top-left corner and border, accent colour {seed} ({step}), 6x"),
        );
        seen.push(pixels);
    }
    for pair in seen.windows(2) {
        if pair[0] == pair[1] {
            println!(
                "PROBLEM\tthe border pixels did not change between two consecutive theme changes"
            );
        }
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn sidebar_highlight() {
    let dir = shots_dir();
    let _rig = SettingsRig::start(vec![output(1920, 1080)]);
    let _close = CloseSettingsOnDrop;
    assert_eq!(settings("open", &["appearance"]), "");
    assert!(wait_for(Duration::from_secs(20), || clients().len() == 1
        && layout().is_object()));
    // A group's corners show only with a rounding: at 0 every corner is square.
    set_rounding(24);
    // The groups of registry.rs: displays..bluetooth is one group of six.
    for (page, what) in [
        ("displays", "top of a six-item group"),
        ("accessibility", "middle of a six-item group"),
        ("bluetooth", "bottom of a six-item group"),
        ("about", "a single-item group (the last)"),
        ("appearance", "a single-item group (the first)"),
        ("notifications", "top of a two-item group"),
        ("sound", "bottom of a two-item group"),
    ] {
        assert_eq!(settings("open", &[page]), "");
        sleep(Duration::from_millis(1500));
        let report_now = layout();
        let file = window_screenshot(&dir, &format!("sidebar-active-{page}-r24"));
        let picture = read_png(&file);
        report(
            &file,
            &format!("settings window with {page} active at decoration:rounding 24: {what}"),
        );
        let entry = report_now["sidebar"]
            .as_array()
            .and_then(|list| list.iter().find(|entry| entry["id"] == page).cloned());
        if let Some(rect) = entry.and_then(|entry| Rect::of(&entry["rect"])) {
            save(
                &dir,
                &format!("sidebar-active-{page}-r24-crop"),
                &crop(
                    &picture,
                    (rect.x - 24.0) as i64,
                    (rect.y - 90.0) as i64,
                    (rect.width + 48.0) as i64,
                    (rect.height + 180.0) as i64,
                    3,
                ),
                &format!("the sidebar around the active item {page} ({what}) at rounding 24, 3x"),
            );
        }
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn overview_selected_window() {
    let dir = shots_dir();
    let _shell = start_desktop_with(
        "verify-overview",
        vec![output(1280, 720)],
        &[("HYPERWM_OVERVIEW_DEV", "1")],
    );
    sleep(Duration::from_secs(4));
    let name = "HTK-1";
    let (_, _, scale) = place_of(name);
    let _window = TestWindow::open("org.example.Files", "640x400");
    wait_tiled("org.example.Files");
    common::dispatch("overview", &format!("open {name}"));
    assert!(wait_for(Duration::from_secs(10), || {
        serde_json::from_str::<Value>(common::hyperctl(&["overviewdev", "state"]).trim())
            .is_ok_and(|state| state["phase"] == "open")
    }));
    sleep(Duration::from_secs(2));
    let state = common::hyperctl(&["overviewdev", "state"]);
    println!(
        "INFO\toverview state: {}",
        state.trim().chars().take(2500).collect::<String>()
    );
    let shot = common::screenshot(name);
    save(
        &dir,
        "overview-whole",
        &shot,
        "HyperWM's overview with one window (selected)",
    );
    // The selected cover (a 640x400 window at 1280x720) stands at about (308, 201) 601 px wide: its chip at the top left
    // and its close X at the top right.
    save(
        &dir,
        "overview-chip-and-close",
        &crop_logical(&shot, scale, 296.0, 190.0, 630.0, 70.0, 3),
        "the selected window's chip (left) and close X (right) in the overview, 3x",
    );
    save(
        &dir,
        "overview-upper-half",
        &crop_logical(&shot, scale, 0.0, 0.0, 1280.0, 360.0, 1),
        "upper half of the overview at 1x",
    );
    // The same at rounding 24: the chips, the covers and the navigation card follow it.
    set_rounding(24);
    let shot = common::screenshot(name);
    save(
        &dir,
        "overview-whole-r24",
        &shot,
        "HyperWM's overview with one window (selected) at decoration:rounding 24",
    );
    save(
        &dir,
        "overview-chip-and-close-r24",
        &crop_logical(&shot, scale, 296.0, 190.0, 630.0, 70.0, 3),
        "the selected window's chip (left) and close X (right) at rounding 24, 3x",
    );
}
