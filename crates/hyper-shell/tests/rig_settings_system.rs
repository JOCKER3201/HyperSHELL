// hyper-shell, no QML counterpart: the rig test of the system pages of HyperDE's settings (docs/SETTINGS.md sections
// 13.3 and 5.1, 5.3, 5.12 to 5.16): Appearance, Notifications, Users, Privacy and security, Applications, Date, time and
// region, and About. The shell starts with the Settings module over the rig's private bus and the test's settings
// files, with a fixture root for the system files (`HYPER_SETTINGS_ROOT`), a fixture data directory for the user's
// files, and a fake AccountsService on a private bus of the test (the shell's, and so the settings application's,
// system bus). The window opens on each page through the shell's IPC (`settings open`), a screenshot of every page is
// taken under the test's directory in `target/`, and one row per section is operated with `hypertk-pointer` (and
// `hypertk-keyboard` for a text field) while the settings files (hyper-shell.lua and the state file), the fixture
// files and the fake's call log are read back. The GNOME keys the shell's GTK bridge derives from hyper-shell.lua
// (`color-scheme` from the style, `accent-color` from the accent) are read from the rig's dconf database: the first
// test runs the rig's dconf writer. The housekeeping task is checked at the end: it cleans the fixture trash a minute
// after the shell started.
//
// Beyond one row per section, the cursor theme (the compositor's log shows the theme reached `setcursor`), the font
// row (a stand-in `fc-list` on the shell's PATH), the wallpaper chooser (the shell's own colours follow the image, and
// the style previews wear the same colours), the icon theme (the shell's themed icon appears), the Lock after row's
// Custom field and the user's picture are operated by pointer and keyboard as well.
//
// Run (every shell start makes a rig of its own, inside the test process): cargo test --offline -p hyper-shell
// --test rig_settings_system -- --ignored --test-threads=1, with `HYPERTK_RIG_HYPERCTL` set, the helper programs as
// `HYPERTK_POINTER` and `HYPERTK_KEYBOARD`, HyperTK's dconf writer as `HYPERTK_RIG_DCONF_SERVICE` (and `dconf` on the
// `PATH` or as `HYPERTK_RIG_DCONF`), and `HYPERTK_TEST_REAL_GPU=1` for the GPU.
//
// Owner: settings-system.

mod common;
#[path = "../../hyper-settings/src/pages/system/users/fake_accounts.rs"]
mod fake_accounts;

use std::collections::HashMap;
use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use hypertk::gvariant::{ToVariant, Variant};
use hypertk_dbus::testing::PrivateBus;
use serde_json::Value;

/// The shell's keys (`/org/hyperde/shell/…`).
fn shell_key(rest: &str) -> String {
    format!("/org/hyperde/shell/{rest}")
}

/// GNOME's keys (`/org/gnome/desktop/…`).
fn gnome_key(rest: &str) -> String {
    format!("/org/gnome/desktop/{rest}")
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

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    fs::write(path, text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
}

/// Sets both times of an existing file.
fn age(path: &Path, seconds_ago: u64) {
    let then = SystemTime::now() - Duration::from_secs(seconds_ago);
    fs::File::open(path)
        .expect("open for times")
        .set_times(FileTimes::new().set_modified(then).set_accessed(then))
        .expect("set times");
}

/// A solid-colour PNG of 8 × 8 pixels, written the way the format says (stored deflate blocks, CRC-32 and Adler-32 from
/// their definitions), so that the test has an image whose colour it knows.
fn solid_png(r: u8, g: u8, b: u8) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
        out
    }
    // Eight rows of a filter byte (none) and eight pixels.
    let row: Vec<u8> = std::iter::once(0)
        .chain((0..8).flat_map(|_| [r, g, b]))
        .collect();
    let raw = row.repeat(8);
    let (mut a, mut sum) = (1_u32, 0_u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        sum = (sum + a) % 65_521;
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    zlib.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&((sum << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&8_u32.to_be_bytes());
    header.extend_from_slice(&8_u32.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend(chunk(b"IHDR", &header));
    png.extend(chunk(b"IDAT", &zlib));
    png.extend(chunk(b"IEND", &[]));
    png
}

// ---------------------------------------------------------------------------------------------------------------------
// The fixtures: files of invented values, never this machine's

/// What the test lays out for the shell: the system root, the user's data directory, the system's schema directories.
struct Fixture {
    /// `HYPER_SETTINGS_ROOT`.
    root: PathBuf,
    /// `XDG_DATA_HOME`.
    data_home: PathBuf,
    /// `TMPDIR`.
    tmp: PathBuf,
    /// `XDG_PICTURES_DIR`: the pictures the choosers start in.
    pictures: PathBuf,
    /// A directory of stand-in programs that comes first in the shell's `PATH` (`fc-list`).
    bin: PathBuf,
    /// `GSETTINGS_SCHEMA_DIR`: the system's directories (the shell's `XDG_DATA_DIRS` is the fixture's, where GLib
    /// would look for them otherwise); empty when the system has none.
    schemas: String,
}

/// The `glib-2.0/schemas` directories of the system (the rig's `XDG_DATA_DIRS`, else the specification's defaults).
fn system_schema_dirs() -> Vec<PathBuf> {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    dirs.split(':')
        .filter(|dir| dir.starts_with('/'))
        .map(|dir| Path::new(dir).join("glib-2.0/schemas"))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// The system's Vulkan driver files: the loader finds them through `XDG_DATA_DIRS`, which the test replaces for the
/// shell (so that its applications and themes are the fixture's), so they are named to it (`VK_DRIVER_FILES`).
fn vulkan_driver_files() -> String {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let mut files: Vec<String> = Vec::new();
    let directories = dirs
        .split(':')
        .filter(|dir| dir.starts_with('/'))
        .map(|dir| Path::new(dir).join("vulkan/icd.d"))
        .chain([PathBuf::from("/etc/vulkan/icd.d")]);
    for directory in directories {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .collect();
        found.sort();
        files.extend(found.iter().map(|path| path.display().to_string()));
    }
    files.join(":")
}

fn fixture(dir: &Path) -> Fixture {
    let root = dir.join("root");
    let data_home = dir.join("data");
    let tmp = dir.join("tmp");
    let share = root.join("usr/share");
    fs::create_dir_all(&tmp).expect("the temporary directory");
    let pictures = dir.join("pictures");
    let bin = dir.join("bin");
    // Pictures: a blue wallpaper and a picture for the user.
    fs::create_dir_all(&pictures).expect("the pictures directory");
    fs::write(
        pictures.join("fixture-wall.png"),
        solid_png(0x1e, 0x88, 0xe5),
    )
    .expect("a wallpaper");
    fs::write(pictures.join("me.png"), solid_png(0xe5, 0x39, 0x35)).expect("a picture");
    // A stand-in `fc-list` (fontconfig's `fc-list : family` format), which logs how it was asked.
    fs::create_dir_all(&bin).expect("the stand-ins' directory");
    {
        use std::os::unix::fs::PermissionsExt;
        let program = bin.join("fc-list");
        fs::write(
            &program,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nprintf 'Fixture Sans,Fixture Sans Alias\\nFixture Mono\\nFixture Serif\\n'\n",
                dir.join("fc-list.log").display()
            ),
        )
        .expect("the fc-list stand-in");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("its mode");
    }
    // The system's files (About, Date, time and region).
    write(&root.join("etc/hostname"), "fixture-host\n");
    write(
        &root.join("etc/os-release"),
        "PRETTY_NAME=\"Fixture OS 3\"\nLOGO=fixture-logo\nBUILD_ID=fixture-build-7\n",
    );
    // The firmware's facts (About's hardware model, firmware version and virtualization).
    write(
        &root.join("sys/class/dmi/id/sys_vendor"),
        "Fixture Systems Ltd.\n",
    );
    write(
        &root.join("sys/class/dmi/id/product_name"),
        "Fixture Model 9\n",
    );
    write(&root.join("sys/class/dmi/id/bios_version"), "F.12\n");
    write(
        &root.join("etc/locale.conf"),
        "LANG=sys_SYS.UTF-8\nLC_PAPER=paper_PP.UTF-8\n",
    );
    std::os::unix::fs::symlink(
        "../usr/share/zoneinfo/Fixture/City",
        root.join("etc/localtime"),
    )
    .expect("the zone link");
    write(
        &root.join("proc/cpuinfo"),
        "processor : 0\nmodel name : Fixture Chip\nprocessor : 1\nmodel name : Fixture Chip\n",
    );
    write(&root.join("proc/meminfo"), "MemTotal: 8388608 kB\n");
    write(
        &share.join("hwdata/pci.ids"),
        "1234  Fixture Graphics\n\t5678  Fixture GPU [Fixture One]\n",
    );
    write(&root.join("sys/class/drm/card0/device/vendor"), "0x1234\n");
    write(&root.join("sys/class/drm/card0/device/device"), "0x5678\n");
    // Applications that open web pages, one that notifies; themes of each kind.
    for (file, name, extra) in [
        (
            "alpha.desktop",
            "Alpha Browser",
            "MimeType=x-scheme-handler/http;text/html;\n",
        ),
        (
            "beta.desktop",
            "Beta Browser",
            "MimeType=x-scheme-handler/http;text/html;\n",
        ),
        (
            "org.example.Chat.desktop",
            "Fixture Chat",
            "X-GNOME-UsesNotifications=true\n",
        ),
    ] {
        write(
            &share.join("applications").join(file),
            &format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\n{extra}"),
        );
    }
    // An icon theme that has the operating system's logo (`LOGO=fixture-logo`): About shows it once the shell's icons
    // follow this theme.
    write(
        &share.join("icons/fixture-icons/index.theme"),
        "[Icon Theme]\nName=Fixture Icons\nDirectories=16x16/apps\n\n[16x16/apps]\nSize=16\nContext=Applications\nType=Fixed\n",
    );
    write(
        &share.join("icons/fixture-icons/16x16/apps/fixture-logo.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"><rect width=\"16\" height=\"16\" fill=\"#e53935\"/></svg>",
    );
    fs::create_dir_all(share.join("icons/fixture-cursors/cursors")).expect("a cursor theme");
    fs::create_dir_all(share.join("themes/FixtureGtk/gtk-3.0")).expect("a GTK theme");
    // The user's files: a history, a trash with an old item, an old temporary file (the autostart entry goes into the
    // rig's configuration directory once the shell runs: `user_config_home`).
    write(&data_home.join("recently-used.xbel"), "<xbel/>");
    // What the housekeeping finds a minute after the shell started: an old trashed item and an old temporary file.
    write(&data_home.join("Trash/files/auto.txt"), "x");
    write(
        &data_home.join("Trash/info/auto.txt.trashinfo"),
        "[Trash Info]\nPath=/somewhere/auto.txt\nDeletionDate=2020-01-01T00:00:00\n",
    );
    write(&tmp.join("auto-temporary"), "x");
    age(&tmp.join("auto-temporary"), 400 * 86_400);
    // The system's schemas (the shell keeps its own settings in hyper-shell.lua, which needs no schema).
    let schema_dirs: Vec<String> = system_schema_dirs()
        .iter()
        .map(|dir| dir.display().to_string())
        .collect();
    Fixture {
        root,
        data_home,
        tmp,
        pictures,
        bin,
        schemas: schema_dirs.join(":"),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The rig's helpers (the same as the other settings rig tests')

/// `hyperctl ARGS` in the running shell's rig: its stdout.
fn hyperctl(args: &[&str]) -> String {
    common::hyperctl(args)
}

fn hyperctl_json(args: &[&str]) -> Value {
    let mut full = vec!["-j"];
    full.extend(args);
    serde_json::from_str(&hyperctl(&full)).unwrap_or(Value::Null)
}

/// `settings FUNCTION ARGS...`: its answer without the final newline. `open`, `openWithToken`, `toggle` and `close`
/// go to the shell's `settings` target (`hyper-shell ipc`), which starts the settings application (the harness's
/// `HYPER_SHELL_SETTINGS_PROGRAM`) or forwards to the running one and answers '' once sent; everything else (`layout`,
/// `pages`, `current`, `back`, `search`) goes to the settings application's own IPC (`hyper-settings ipc settings`).
fn settings(function: &str, args: &[&str]) -> String {
    let (code, out) = if matches!(function, "open" | "openWithToken" | "toggle" | "close") {
        let mut full = vec!["settings", function];
        full.extend(args);
        common::ipc(&full)
    } else {
        let mut full = vec![function];
        full.extend(args);
        common::settings_app_ipc(&full)
    };
    assert_eq!(code, 0, "settings {function} {args:?}: {out}");
    out.trim_end_matches('\n').to_owned()
}

/// A rectangle of the layout report: window-local logical pixels.
#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn of(value: &Value) -> Option<Rect> {
        let number = |name: &str| value.get(name).and_then(Value::as_f64);
        Some(Rect {
            x: number("x")?,
            y: number("y")?,
            width: number("width")?,
            height: number("height")?,
        })
    }

    fn centre(self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// The settings window's client (`hyperctl -j clients`: class `hyper-settings`): where it is, and on which output.
fn window() -> Option<(f64, f64, String)> {
    let clients = hyperctl_json(&["clients"]);
    let client = clients
        .as_array()?
        .iter()
        .find(|client| client["class"] == "hyper-settings")?;
    let at = client["at"].as_array()?;
    let monitor = client["monitor"].as_i64()?;
    let name = common::monitors()
        .iter()
        .find(|candidate| candidate["id"].as_i64() == Some(monitor))
        .and_then(|candidate| candidate["name"].as_str().map(str::to_owned))?;
    Some((at.first()?.as_f64()?, at.get(1)?.as_f64()?, name))
}

/// The layout report (`HYPER_SHELL_DEV=1` in the application's environment), read from the settings application's own
/// IPC; `Null` while the window is closed or the application is not running (yet, or any more), since polling loops
/// call it.
fn layout() -> Value {
    match common::settings_ipc(&["layout"]) {
        (0, text) => serde_json::from_str(text.trim()).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// The row `id` (its id or its key) of the layout report.
fn report_row(id: &str) -> Option<Value> {
    layout()["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == id || row["key"] == id)
        .cloned()
}

/// The row's report; a row that is not in the report (scrolled away) is revealed first.
fn shown_row(id: &str) -> Option<Value> {
    if report_row(id).is_none() {
        let _ = common::ipc(&["settings", "open", id]);
        sleep(Duration::from_millis(1200));
    }
    report_row(id)
}

/// The row's `text` (what its control shows).
fn row_text(id: &str) -> String {
    shown_row(id)
        .and_then(|row| row["text"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn row_enabled(id: &str) -> bool {
    report_row(id).is_some_and(|row| row["enabled"].as_bool().unwrap_or(false))
}

fn monitor_box(name: &str) -> (f64, f64, f64, f64) {
    let monitor = common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"] == name)
        .unwrap_or_else(|| panic!("no monitor {name}"));
    let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
    let scale = number("scale").max(0.1);
    (
        number("x"),
        number("y"),
        (number("width") / scale).round(),
        (number("height") / scale).round(),
    )
}

/// `hypertk-pointer` on an output with `steps`.
fn pointer(output: &str, steps: &[String]) {
    let (_, _, width, height) = monitor_box(output);
    let status = common::rig_command(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ))
    .args(["--output", output, "--extent"])
    .args([width.to_string(), height.to_string()])
    .args(["wait", "300"])
    .args(steps)
    .args(["wait", "600"])
    .status()
    .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// `hypertk-keyboard STEPS...` into the focused client.
fn keyboard(steps: &[&str]) {
    let status = common::rig_command(common::hypertk_program(
        "hypertk-keyboard",
        "HYPERTK_KEYBOARD",
    ))
    .args(steps)
    .status()
    .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// A click at a window-local point of the settings window.
fn click_in_window(point: (f64, f64)) {
    let (window_x, window_y, output) = window().expect("the settings window is open");
    let (output_x, output_y, _, _) = monitor_box(&output);
    let x = (window_x - output_x + point.0).round();
    let y = (window_y - output_y + point.1).round();
    // The pointer comes from a point beside the target: a press at the point it rests on already is not delivered.
    pointer(
        &output,
        &[
            "move".to_owned(),
            (x - 30.0).to_string(),
            y.to_string(),
            "wait".to_owned(),
            "100".to_owned(),
            "move".to_owned(),
            x.to_string(),
            y.to_string(),
            "wait".to_owned(),
            "250".to_owned(),
            "click".to_owned(),
        ],
    );
}

/// Scrolls the row into the window when it is above or below the visible part (the report lists rows beyond it): a
/// target that is a row id reveals it.
fn reveal(id: &str) {
    let report = layout();
    let height = report["height"].as_f64().unwrap_or(f64::MAX);
    let hidden = report["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["id"] == id || row["key"] == id)
        .and_then(|row| Rect::of(&row["rect"]))
        // Above (under the header) or below the visible part.
        .is_none_or(|rect| rect.y < 90.0 || rect.y + rect.height > height - 24.0);
    if hidden {
        assert_eq!(settings("open", &[id]), "", "reveal {id}");
        // The scroll animates.
        sleep(Duration::from_millis(1200));
    }
}

/// A click on the row `id`: the part `part` of its control, else the row's middle.
fn click_row(id: &str, part: Option<&str>) {
    reveal(id);
    let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
    let rect = part
        .and_then(|part| Rect::of(&row["parts"][part]))
        .or_else(|| Rect::of(&row["rect"]))
        .unwrap_or_else(|| panic!("{id} has a rectangle"));
    click_in_window(rect.centre());
}

/// A click on the open menu's entry or dialog's button with this label.
fn click_entry(label: &str) {
    let report = layout();
    let entries = match report["overlay"].as_str() {
        Some("dialog") => report["dialog_buttons"].clone(),
        _ => report["menu"].clone(),
    };
    let rect = entries
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| {
            ["label", "title", "text"]
                .iter()
                .any(|name| entry[*name] == label)
        })
        .and_then(|entry| Rect::of(&entry["rect"]).or_else(|| Rect::of(entry)))
        .unwrap_or_else(|| panic!("the overlay has no entry {label}: {}", report["overlay"]));
    click_in_window(rect.centre());
}

/// The labels of the open menu's entries or dialog's buttons.
fn entry_labels() -> Vec<String> {
    let report = layout();
    let entries = match report["overlay"].as_str() {
        Some("dialog") => report["dialog_buttons"].clone(),
        _ => report["menu"].clone(),
    };
    entries
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            ["label", "title", "text"]
                .iter()
                .find_map(|name| entry[*name].as_str().map(str::to_owned))
        })
        .collect()
}

/// Picks `label` in the menu a dropdown row opens.
fn pick(id: &str, part: Option<&str>, label: &str) {
    click_row(id, part);
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"),
        "{id} opens a menu: {}",
        layout()
    );
    click_entry(label);
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "none"),
        "the menu closes"
    );
}

/// Answers a confirmation dialog with its accept button (the one that is not Cancel).
fn confirm_dialog() {
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "dialog"),
        "a confirmation asks first: {}",
        layout()
    );
    let accept = entry_labels()
        .into_iter()
        .find(|label| label != "Cancel")
        .expect("an accept button");
    click_entry(&accept);
}

fn shoot(dir: &Path, name: &str) {
    let (_, _, output) = window().expect("the settings window is open");
    let shots = dir.join("screenshots");
    fs::create_dir_all(&shots).expect("the screenshots' directory");
    let file = shots.join(format!("{}.ppm", name.replace('/', "-")));
    common::quick_screenshot(&output, &file);
    assert!(
        fs::metadata(&file).is_ok_and(|meta| meta.len() > 1000),
        "{name}: a screenshot"
    );
}

/// The scale of an output.
fn output_scale(name: &str) -> f64 {
    common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"] == name)
        .and_then(|monitor| monitor["scale"].as_f64())
        .unwrap_or(1.0)
        .max(0.1)
}

/// A screenshot of the output the settings window is on, kept undecoded under the test's directory.
struct Shot {
    width: u32,
    pixels: Vec<u8>,
    /// The window's origin on the output, in pixels, and its size in pixels.
    origin: (f64, f64),
    size: (f64, f64),
    scale: f64,
}

fn screenshot(dir: &Path, name: &str) -> Shot {
    let (window_x, window_y, output) = window().expect("the settings window is open");
    let shots = dir.join("screenshots");
    fs::create_dir_all(&shots).expect("the screenshots' directory");
    let file = shots.join(format!("{}.ppm", name.replace('/', "-")));
    common::quick_screenshot(&output, &file);
    let (width, _, pixels) = common::read_ppm(&file);
    let scale = output_scale(&output);
    let (output_x, output_y, _, _) = monitor_box(&output);
    let client = hyperctl_json(&["clients"])
        .as_array()
        .and_then(|clients| {
            clients
                .iter()
                .find(|client| client["class"] == "hyper-settings")
        })
        .cloned()
        .unwrap_or(Value::Null);
    let size = (
        client["size"][0].as_f64().unwrap_or(0.0),
        client["size"][1].as_f64().unwrap_or(0.0),
    );
    Shot {
        width,
        pixels,
        origin: ((window_x - output_x) * scale, (window_y - output_y) * scale),
        size: (size.0 * scale, size.1 * scale),
        scale,
    }
}

impl Shot {
    /// The colour at a window-local point (logical pixels).
    fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let px = (self.origin.0 + x * self.scale).round() as usize;
        let py = (self.origin.1 + y * self.scale).round() as usize;
        let offset = (py * self.width as usize + px) * 4;
        [
            self.pixels[offset],
            self.pixels[offset + 1],
            self.pixels[offset + 2],
        ]
    }

    /// The mean of blue minus red over the whole window: negative while its colours are warm, positive while they
    /// are cool (white text and icons cancel out).
    fn tint(&self) -> f64 {
        let (x0, y0) = (self.origin.0 as usize, self.origin.1 as usize);
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let (mut sum, mut count) = (0.0_f64, 0.0_f64);
        for y in (y0..y0 + height).step_by(3) {
            for x in (x0..x0 + width).step_by(3) {
                let offset = (y * self.width as usize + x) * 4;
                if offset + 2 < self.pixels.len() {
                    sum += f64::from(self.pixels[offset + 2]) - f64::from(self.pixels[offset]);
                    count += 1.0;
                }
            }
        }
        sum / count.max(1.0)
    }
}

/// Types a path into the chooser dialog that just opened and answers it with its Choose button. The chooser is a card
/// in the middle of the window; its path field is the top of its content, 24 dp (the gap), 280 dp (the list) and 8 dp
/// (the gap under the field) above the row of buttons, so a click 332 dp above them is in the field (a field is
/// 40 to 56 dp high).
fn choose_in_dialog(path: &Path) {
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "dialog"),
        "the chooser opens: {}",
        layout()
    );
    assert_eq!(entry_labels(), ["Cancel", "Choose"]);
    let report = layout();
    let buttons = report["dialog_buttons"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let choose = buttons
        .iter()
        .find(|entry| entry["label"] == "Choose")
        .and_then(|entry| Rect::of(&entry["rect"]))
        .expect("the Choose button's rectangle");
    click_in_window((
        report["width"].as_f64().unwrap_or(0.0) / 2.0,
        choose.y - 332.0,
    ));
    keyboard(&["key", "ctrl+a", "type", &path.display().to_string()]);
    click_entry("Choose");
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "none"),
        "the chooser closes: {}",
        layout()
    );
}

/// What the test's settings files hold for a key (by its former dconf id), evaluated afresh; `None` while no file
/// sets it.
fn setting(shell: &common::RunningShell, path: &str) -> Option<Variant> {
    common::shell_setting(&shell.dir, path)
}

/// Writes a key into the test's settings files (`None`: resets it, so that its default applies).
fn write_setting(shell: &common::RunningShell, path: &str, value: Option<Variant>) {
    match value {
        Some(value) => common::set_shell_setting(&shell.dir, path, value),
        None => common::reset_shell_setting(&shell.dir, path),
    }
}

fn wait_for_key(
    shell: &common::RunningShell,
    path: &str,
    check: impl Fn(Option<Variant>) -> bool,
) -> bool {
    // The machine is shared with other builds and rigs: a write may take a while to show in the files.
    wait_for(Duration::from_secs(20), || check(setting(shell, path)))
}

/// Waits until the GNOME key `path` in the rig's dconf database (a key the shell's GTK bridge derives from
/// hyper-shell.lua, such as `color-scheme` from `dark_mode`) passes `check`; the shell must run with the rig's dconf
/// writer ([`start_system_shell`]'s `bridge`).
fn wait_for_mirror(
    shell: &common::RunningShell,
    path: &str,
    check: impl Fn(Option<Variant>) -> bool,
) -> bool {
    let dconf = common::dconf_client(&shell.dir);
    wait_for(Duration::from_secs(20), || check(dconf.read(path)))
}

fn is_string(value: Option<Variant>, expected: &str) -> bool {
    value.is_some_and(|value| value.as_str() == Some(expected))
}

fn is_bool(value: Option<Variant>, expected: bool) -> bool {
    value.and_then(|value| value.as_bool()) == Some(expected)
}

/// The key's effective boolean: its value, else its built-in default.
fn is_bool_or(value: Option<Variant>, default: bool, expected: bool) -> bool {
    value.and_then(|value| value.as_bool()).unwrap_or(default) == expected
}

/// Opens a page through the IPC and waits until the window shows it.
fn open(page: &str) {
    assert_eq!(settings("open", &[page]), "", "open {page}");
    assert!(
        wait_for(Duration::from_secs(10), || settings("current", &[]) == page
            && window().is_some()
            && layout()["page"] == page
            && layout()["rows"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())),
        "the window shows {page}: {}",
        layout()
    );
    // The page's enter transition (about 350 ms) settles.
    sleep(Duration::from_millis(700));
}

/// The ids of the rows the window shows now.
fn row_ids() -> Vec<String> {
    layout()["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect()
}

/// The page lists these rows (one scrolled away is revealed first).
fn assert_rows(page: &str, expected: &[&str]) {
    for id in expected {
        assert!(
            shown_row(id).is_some(),
            "{page} shows {id}: {:?}",
            row_ids()
        );
    }
}

/// The shell with the given modules (the settings module among them), over the fixture: the rig's private bus and the
/// test's settings files, the fixture root for the system files, the system's schema directories, stand-in programs
/// first on the `PATH`. `more` adds variables to the shell's environment. With `bridge` the rig also runs its dconf
/// writer, so that the shell's GTK bridge writes GNOME's keys into the rig's database ([`wait_for_mirror`]).
fn start_system_shell(
    dir: &Path,
    fixture: &Fixture,
    modules: &str,
    more: &[(&str, &str)],
    bridge: bool,
) -> common::RunningShell {
    let root = fixture.root.display().to_string();
    let share = fixture.root.join("usr/share").display().to_string();
    let data_home = fixture.data_home.display().to_string();
    let tmp = fixture.tmp.display().to_string();
    let vulkan = vulkan_driver_files();
    let pictures = fixture.pictures.display().to_string();
    let path = format!(
        "{}:{}",
        fixture.bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut env: Vec<(&str, &str)> = vec![
        ("HYPER_SHELL_MODULES", modules),
        ("HYPER_SHELL_DEV", "1"),
        ("HYPER_SETTINGS_ROOT", &root),
        ("XDG_DATA_DIRS", &share),
        ("XDG_DATA_HOME", &data_home),
        ("TMPDIR", &tmp),
        ("XDG_PICTURES_DIR", &pictures),
        ("PATH", &path),
        ("USER", fake_accounts::USER_NAME),
        ("LANG", "xx_YY.UTF-8"),
        ("VK_DRIVER_FILES", &vulkan),
    ];
    if !fixture.schemas.is_empty() {
        env.push(("GSETTINGS_SCHEMA_DIR", &fixture.schemas));
    }
    env.extend_from_slice(more);
    let shell = common::start_shell_with(common::ShellStart {
        dir: Some(dir.to_owned()),
        env: env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        dconf: bridge,
        ..common::ShellStart::default()
    });
    // The user's autostart entry, in the configuration directory the shell and the application it starts use.
    write(
        &user_config_home().join("autostart/sync.desktop"),
        "[Desktop Entry]\nType=Application\nName=Fixture Sync\nExec=sync-tool\n",
    );
    shell
}

/// The user's configuration directory of the running shell (`XDG_CONFIG_HOME`), where the settings application keeps
/// `mimeapps.list` and reads the autostart entries: the rig's own, under its private `HOME`, which the rig creates
/// afresh at every start, so the entry is written after it.
fn user_config_home() -> PathBuf {
    PathBuf::from(common::rig_text("XDG_CONFIG_HOME"))
}

// ---------------------------------------------------------------------------------------------------------------------
// The test

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_system -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL and HYPERTK_RIG_DCONF_SERVICE set"]
fn every_system_page_opens_and_one_row_of_each_section_works() {
    let dir = common::test_dir("rig-settings-system");
    let fixture = fixture(&dir);
    // The fake AccountsService on a private bus of the test, given to the shell (and so to the settings application it
    // starts) as its system bus: the rig, and with it the rig's own bus, exists only once the shell starts, and the
    // application may read AccountsService as soon as it opens.
    let bus = PrivateBus::start("rigsys").expect("dbus-daemon for the fake AccountsService");
    let accounts = zbus::blocking::connection::Builder::address(bus.address())
        .expect("the private bus address")
        .build()
        .expect("a connection to the private bus");
    let user = fake_accounts::shared();
    fake_accounts::serve(&accounts, &user);
    let started = Instant::now();
    let shell = start_system_shell(
        &dir,
        &fixture,
        "Settings",
        &[("DBUS_SYSTEM_BUS_ADDRESS", bus.address())],
        true,
    );
    // The housekeeping's rules, set at once so that its first run (a minute after the start) finds them.
    write_setting(
        &shell,
        "/org/gnome/desktop/privacy/remove-old-trash-files",
        Some(true.to_variant()),
    );
    write_setting(
        &shell,
        "/org/gnome/desktop/privacy/remove-old-temp-files",
        Some(true.to_variant()),
    );
    write_setting(
        &shell,
        "/org/gnome/desktop/privacy/old-files-age",
        Some(7u32.to_variant()),
    );

    // The IPC lists the pages of this module (the application's own function: the shell starts the application
    // first).
    assert_eq!(settings("open", &[""]), "");
    let pages: Value = serde_json::from_str(&settings("pages", &[])).expect("pages is JSON");
    for page in [
        "appearance/style",
        "appearance/fonts",
        "appearance/themes",
        "notifications",
        "users",
        "privacy",
        "apps/default",
        "apps/autostart",
        "region/datetime",
        "region/language",
        "about",
    ] {
        assert!(
            pages
                .as_array()
                .into_iter()
                .flatten()
                .any(|entry| entry["id"] == page),
            "pages lists {page}: {pages}"
        );
    }

    // ---- Appearance › Style: the style, the colour source, the accent (with their GNOME mirrors), the palette, the
    // wallpaper's effect and the shortcut to Desktop › Wallpaper, where the image is chosen.
    open("appearance/style");
    shoot(&dir, "appearance/style");
    let dark = shell_key("dark-mode");
    let source = shell_key("theme-source");
    let theme_image = shell_key("theme-wallpaper");
    assert_rows(
        "appearance/style",
        &[
            &dark,
            &source,
            "appearance/style/wallpaper-colours",
            &shell_key("seed-color"),
            &shell_key("color-scheme"),
            "appearance/style/wallpaper",
        ],
    );
    // The shell took the (empty) image once at its first start and set the one-time flag.
    assert!(
        wait_for_key(&shell, &theme_image, |value| is_string(value, "")),
        "the upgrade wrote theme-wallpaper: {:?}",
        setting(&shell, &theme_image)
    );
    let adopted = shell_key("theme-wallpaper-adopted");
    assert!(
        wait_for_key(&shell, &adopted, |value| is_bool(value, true)),
        "the upgrade set theme-wallpaper-adopted: {:?}",
        setting(&shell, &adopted)
    );
    assert!(
        report_row(&shell_key("wallpaper")).is_none(),
        "the image is not chosen on Appearance: {:?}",
        row_ids()
    );
    click_row(&dark, Some("segment0"));
    assert!(
        wait_for_key(&shell, &dark, |value| is_bool(value, false)),
        "Light: {:?}",
        report_row(&dark)
    );
    assert!(
        wait_for_mirror(&shell, &gnome_key("interface/color-scheme"), |value| {
            is_string(value, "default")
        }),
        "GTK 4 applications follow through the colour-scheme mirror"
    );
    click_row(&dark, Some("segment1"));
    assert!(
        wait_for_key(&shell, &dark, |value| is_bool_or(value, true, true)),
        "Dark"
    );
    assert!(wait_for_mirror(
        &shell,
        &gnome_key("interface/color-scheme"),
        |value| is_string(value, "prefer-dark")
    ));
    // GNOME's fourth accent, yellow (swatch 3), with its mirror; picking it makes the accent the colour source.
    let seed = shell_key("seed-color");
    reveal(&seed);
    assert!(
        row_enabled(&seed),
        "the accent can always be chosen: {:?}",
        report_row(&seed)
    );
    click_row(&seed, Some("swatch3"));
    assert!(wait_for_key(&shell, &seed, |value| is_string(
        value, "#c88800"
    )));
    assert!(wait_for_mirror(
        &shell,
        &gnome_key("interface/accent-color"),
        |value| is_string(value, "yellow")
    ));
    assert!(
        wait_for_key(&shell, &source, |value| is_string(value, "accent")),
        "picking an accent picks the accent as the source: {:?}",
        setting(&shell, &source)
    );
    // The Custom swatch opens the colour dialog; the first thing Tab reaches in it is the hex field. A typed green gets
    // GNOME's green accent, and the shell's seed is the typed colour.
    click_row(&seed, Some("custom"));
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "dialog"),
        "the colour dialog opens: {}",
        layout()
    );
    keyboard(&[
        "key", "Tab", "key", "ctrl+a", "type", "#20b030", "key", "Return",
    ]);
    click_entry("OK");
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "none"),
        "the colour dialog closes"
    );
    assert!(
        wait_for_key(&shell, &seed, |value| value
            .as_ref()
            .and_then(|value| value.as_str().map(str::to_lowercase))
            .is_some_and(
                |seed| seed.starts_with("#20b0") || seed.starts_with("#1fb0")
            )),
        "the typed colour is the seed: {:?}",
        setting(&shell, &seed)
    );
    assert!(wait_for_mirror(
        &shell,
        &gnome_key("interface/accent-color"),
        |value| is_string(value, "green")
    ));
    // Back to yellow, which the screenshots below are made of.
    click_row(&seed, Some("swatch3"));
    assert!(wait_for_key(&shell, &seed, |value| is_string(
        value, "#c88800"
    )));
    pick(&shell_key("color-scheme"), Some("dropdown"), "Vibrant");
    assert!(wait_for_key(&shell, &shell_key("color-scheme"), |value| {
        is_string(value, "scheme-vibrant")
    }));
    // The wallpaper by pointer: the shortcut row opens Desktop > Wallpaper, where Choose image opens the chooser at the
    // pictures directory; the shell keeps the image as the theme's (the still wallpaper is shown), but the accent is the
    // source: the window stays warm. From the wallpaper, the image's colour becomes the shell's colours (the window
    // turns from warm to cool: its accent so far is yellow), and the previews wear the colours the shell has now.
    let wallpaper = shell_key("wallpaper");
    let wallpaper_file = fixture.pictures.join("fixture-wall.png");
    let warm = screenshot(&dir, "appearance/style-yellow").tint();
    assert!(warm < 0.0, "a yellow accent makes a warm window: {warm}");
    click_row("appearance/style/wallpaper", None);
    assert!(
        wait_for(Duration::from_secs(10), || settings("current", &[])
            == "desktop/wallpaper"
            && layout()["page"] == "desktop/wallpaper"),
        "the shortcut opens Desktop > Wallpaper: {}",
        layout()
    );
    sleep(Duration::from_millis(700));
    assert!(
        shown_row(&wallpaper).is_some(),
        "Desktop > Wallpaper has the image row: {:?}",
        row_ids()
    );
    click_row(&wallpaper, Some("choose"));
    choose_in_dialog(&wallpaper_file);
    assert!(
        wait_for_key(&shell, &wallpaper, |value| is_string(
            value,
            &wallpaper_file.display().to_string()
        )),
        "the chosen image is the wallpaper: {:?}",
        setting(&shell, &wallpaper)
    );
    assert!(
        wait_for_key(&shell, &theme_image, |value| is_string(
            value,
            &wallpaper_file.display().to_string()
        )),
        "the shell keeps the still wallpaper's image as the theme's: {:?}",
        setting(&shell, &theme_image)
    );
    open("appearance/style");
    reveal(&seed);
    assert!(
        wait_for(Duration::from_secs(5), || row_enabled(&seed)),
        "the accent stays choosable over an image: {:?}",
        report_row(&seed)
    );
    sleep(Duration::from_millis(500));
    let still_warm = screenshot(&dir, "appearance/style-accent-over-image").tint();
    assert!(
        still_warm < 0.0,
        "with the accent as the source the image does not colour the shell: {still_warm}"
    );
    click_row(&source, Some("segment0"));
    assert!(
        wait_for_key(&shell, &source, |value| is_string(value, "wallpaper")),
        "From the wallpaper: {:?}",
        report_row(&source)
    );
    assert!(
        wait_for(Duration::from_secs(15), || screenshot(
            &dir,
            "appearance/style-blue"
        )
        .tint()
            > 0.0),
        "the shell's colours follow the image (a blue one): {}",
        screenshot(&dir, "appearance/style-blue-last").tint()
    );
    reveal("appearance/style/previews");
    let shot = screenshot(&dir, "appearance/style-previews");
    let previews = report_row("appearance/style/previews").expect("the previews row");
    let tile = Rect::of(&previews["parts"]["tile1"]).expect("the dark tile");
    // Tonal spot, vibrant by the palette chosen above, from the image's blue (#1e88e5).
    let expected = hyper_settings::pages::system::appearance::preview::role_table_for(
        0xff1e_88e5,
        "scheme-vibrant",
    );
    let surface =
        hyper_settings::pages::system::appearance::preview::role_in(&expected, "surface", true);
    let channel = |value: f32| (value * 255.0).round() as i32;
    let pixel = shot.at(tile.x + 10.0, tile.y + 70.0);
    for (got, want) in pixel.iter().zip([surface.r, surface.g, surface.b]) {
        assert!(
            (i32::from(*got) - channel(want)).abs() <= 2,
            "the dark tile wears the shell's dark surface: {pixel:?} against {surface:?}"
        );
    }
    // ... and it is the surface the shell itself paints its window with (the window's left edge is its background).
    let window_surface = shot.at(3.0, shot.size.1 / shot.scale / 2.0);
    for (got, want) in pixel.iter().zip(window_surface) {
        assert!(
            (i32::from(*got) - i32::from(want)).abs() <= 2,
            "the tile and the shell's window have the same surface: {pixel:?} against {window_surface:?}"
        );
    }
    open("desktop/wallpaper");
    click_row(&wallpaper, Some("clear"));
    assert!(
        wait_for_key(&shell, &wallpaper, |value| value.is_none()
            || is_string(value, "")),
        "Use default: {:?}",
        setting(&shell, &wallpaper)
    );
    open("appearance/style");
    reveal(&seed);
    assert!(wait_for(Duration::from_secs(10), || row_enabled(&seed)));
    assert!(
        wait_for(Duration::from_secs(15), || screenshot(
            &dir,
            "appearance/style-yellow-again"
        )
        .tint()
            < 0.0),
        "the colours go back to the accent's"
    );
    // An image written by another program reaches the theme's image too (the shell keeps it, not the window); the accent
    // row stays enabled and the note that explains the colour source stays.
    write_setting(
        &shell,
        &shell_key("wallpaper"),
        Some("/fixture/wallpaper.png".to_variant()),
    );
    assert!(
        wait_for_key(&shell, &theme_image, |value| is_string(
            value,
            "/fixture/wallpaper.png"
        )),
        "theme-wallpaper follows another writer: {:?}",
        setting(&shell, &theme_image)
    );
    reveal(&seed);
    assert!(
        wait_for(Duration::from_secs(5), || row_enabled(&seed)
            && row_ids()
                .iter()
                .any(|id| id == "appearance/style/wallpaper-colours")),
        "the accent stays on over a wallpaper image: {}",
        layout()
    );
    write_setting(&shell, &shell_key("wallpaper"), None);
    assert!(wait_for_key(&shell, &theme_image, |value| is_string(
        value, ""
    )));
    assert!(row_enabled(&seed));

    // ---- Appearance › Fonts: rendering is manual before hinting counts; a font follows its key.
    open("appearance/fonts");
    shoot(&dir, "appearance/fonts");
    // DMS's font card opens with the sample lines: the three drawn, one under the other.
    let preview = report_row("appearance/fonts/preview").expect("the font preview row");
    let lines: Vec<Rect> = ["interface", "document", "monospace"]
        .iter()
        .map(|part| {
            Rect::of(&preview["parts"][part]).unwrap_or_else(|| panic!("{part}: {preview}"))
        })
        .collect();
    assert!(
        lines
            .iter()
            .all(|line| line.width > 0.0 && line.height > 0.0)
            && lines[0].y < lines[1].y
            && lines[1].y < lines[2].y,
        "{preview}"
    );
    let hinting = gnome_key("interface/font-hinting");
    let rendering = gnome_key("interface/font-rendering");
    assert!(!row_enabled(&hinting), "hinting waits for manual rendering");
    click_row(&rendering, Some("segment1"));
    assert!(
        wait_for_key(&shell, &rendering, |value| is_string(value, "manual")),
        "manual rendering: {:?}",
        report_row(&rendering)
    );
    assert!(
        wait_for(Duration::from_secs(5), || row_enabled(&hinting)),
        "{}",
        layout()
    );
    pick(&hinting, Some("dropdown"), "Full");
    assert!(wait_for_key(&shell, &hinting, |value| is_string(
        value, "full"
    )));
    write_setting(
        &shell,
        &gnome_key("interface/font-name"),
        Some("Fixture Sans 13".to_variant()),
    );
    assert!(
        wait_for(Duration::from_secs(5), || row_text(&gnome_key(
            "interface/font-name"
        ))
        .contains("Fixture Sans")),
        "the font row follows its key: {}",
        row_text(&gnome_key("interface/font-name"))
    );

    // The family dropdown lists what `fc-list : family` printed (the stand-in on the shell's PATH); a pick and a typed
    // size are written to the key.
    let font_name = gnome_key("interface/font-name");
    click_row(&font_name, Some("family"));
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"),
        "{}",
        layout()
    );
    assert_eq!(
        entry_labels(),
        ["Fixture Mono", "Fixture Sans", "Fixture Serif"]
    );
    click_entry("Fixture Serif");
    assert!(
        wait_for_key(&shell, &font_name, |value| is_string(
            value,
            "Fixture Serif 13"
        )),
        "the family is picked and the size stays: {:?}",
        setting(&shell, &font_name)
    );
    click_row(&font_name, Some("size"));
    keyboard(&["key", "ctrl+a", "type", "16", "key", "Return"]);
    assert!(
        wait_for_key(&shell, &font_name, |value| is_string(
            value,
            "Fixture Serif 16"
        )),
        "the typed size is written: {:?}",
        setting(&shell, &font_name)
    );
    assert!(
        fs::read_to_string(dir.join("fc-list.log"))
            .is_ok_and(|log| log.lines().all(|line| line == ": family") && !log.is_empty()),
        "fc-list was asked for the families"
    );

    // ---- Appearance › Icons and cursor: the themes found in the fixture's data directory.
    open("appearance/themes");
    shoot(&dir, "appearance/themes");
    let icon_theme = gnome_key("interface/icon-theme");
    click_row(&icon_theme, None);
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"),
        "{}",
        layout()
    );
    assert!(
        entry_labels().iter().any(|label| label == "Fixture Icons"),
        "the installed icon themes are offered: {:?}",
        entry_labels()
    );
    click_entry("Fixture Icons");
    assert!(wait_for_key(&shell, &icon_theme, |value| is_string(
        value,
        "fixture-icons"
    )));
    let gtk_theme = gnome_key("interface/gtk-theme");
    click_row(&gtk_theme, None);
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"));
    click_entry("FixtureGtk");
    assert!(wait_for_key(&shell, &gtk_theme, |value| is_string(
        value,
        "FixtureGtk"
    )));

    // The cursor theme by pointer: the key is written and the compositor was told (`setcursor`: HyperWM logs the
    // theme it was asked to load).
    let cursor_theme = gnome_key("interface/cursor-theme");
    click_row(&cursor_theme, None);
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"));
    assert!(
        entry_labels()
            .iter()
            .any(|label| label == "fixture-cursors"),
        "the installed cursor themes are offered: {:?}",
        entry_labels()
    );
    click_entry("fixture-cursors");
    assert!(wait_for_key(&shell, &cursor_theme, |value| is_string(
        value,
        "fixture-cursors"
    )));
    // The helper sent `setcursor fixture-cursors <size>`; HyperWM refuses nothing it is asked here (a refusal shows in
    // the window's snackbar as "Not applied: ..."), and it takes the same request from the test: the theme is one
    // the compositor can load. (The nested HyperWM's log does not show the load, and its cursor is not in a
    // screenshot: the request's text is checked against a fake HyperWM in the unit tests.)
    sleep(Duration::from_secs(2));
    assert!(
        layout()["snackbar"].is_null(),
        "the compositor took the cursor theme: {}",
        layout()["snackbar"]
    );
    assert_eq!(
        hyperctl(&["setcursor", "fixture-cursors", "24"]).trim(),
        "ok",
        "the compositor loads the fixture cursor theme"
    );

    // ---- Notifications: do not disturb works, GNOME's rows say they are read-only, the app list shows the app.
    open("notifications");
    shoot(&dir, "notifications");
    let dnd = shell_key("do-not-disturb");
    assert!(
        !row_ids().iter().any(|id| id == "notifications/dnd-content"),
        "the card has no content while Do not disturb is off"
    );
    click_row(&dnd, None);
    assert!(wait_for_key(&shell, &dnd, |value| is_bool(value, true)));
    assert!(
        wait_for(Duration::from_secs(5), || row_ids()
            .iter()
            .any(|id| id == "notifications/dnd-content")),
        "the card's content shows while it is on: {:?}",
        row_ids()
    );
    sleep(Duration::from_millis(500));
    click_row(&dnd, None);
    assert!(
        wait_for_key(&shell, &dnd, |value| is_bool_or(value, false, false)),
        "do not disturb is off again: {:?} {:?}",
        setting(&shell, &dnd),
        report_row(&dnd)
    );
    // GNOME's global switches take input and write GNOME's keys, which the shell reads.
    let banners_id = gnome_key("notifications/show-banners");
    let banners = report_row(&banners_id).expect("the banners row");
    assert_eq!(banners["read_only"], false, "{banners}");
    click_row(&banners_id, None);
    assert!(
        wait_for_key(&shell, &banners_id, |value| is_bool(value, false)),
        "show-banners was switched off: {:?}",
        setting(&shell, &banners_id)
    );
    click_row(&banners_id, None);
    assert!(wait_for_key(&shell, &banners_id, |value| is_bool_or(
        value, true, true
    )));
    assert_eq!(row_text("notifications/apps"), "1 application");
    // Each application has four switches: GNOME Settings' Sound alerts switch is gone, since the shell plays no
    // notification sounds and no key backs it.
    let apps = report_row("notifications/apps").expect("the applications row");
    for part in ["enable", "banners", "lock-screen", "content"] {
        assert!(
            Rect::of(&apps["parts"][part]).is_some(),
            "the application has a {part} switch: {}",
            apps["parts"]
        );
    }
    assert!(
        apps["parts"].get("sound").is_none(),
        "no sound alerts switch: {}",
        apps["parts"]
    );
    // A switch of the application writes its key under `notifications.apps`.
    let chat = |key: &str| gnome_key(&format!("notifications/application/org-example-chat/{key}"));
    click_row("notifications/apps", Some("banners"));
    assert!(
        wait_for_key(&shell, &chat("show-banners"), |value| is_bool(value, false)),
        "the application's banners were switched off: {:?}",
        setting(&shell, &chat("show-banners"))
    );

    // ---- Users: the fake AccountsService's user; the name is changed through the text field.
    open("users");
    shoot(&dir, "users");
    assert!(
        wait_for(Duration::from_secs(10), || row_text("users/user-name")
            == "tester"),
        "the user's facts come from the service: {}",
        layout()
    );
    assert_eq!(row_text("users/account-type"), "Administrator");
    assert_eq!(row_text("users/language"), "xx_YY.UTF-8");
    // AccountsService's login time and automatic login (the fake has never logged anybody in).
    assert_eq!(row_text("users/last-login"), "Never");
    assert_eq!(row_text("users/automatic-login"), "Off");
    assert_eq!(row_text("users/name"), "Test User");
    click_row("users/name", Some("field"));
    keyboard(&["key", "ctrl+a", "type", "Renamed User", "key", "Return"]);
    assert!(
        wait_for(Duration::from_secs(10), || user
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|call| call == "SetRealName(Renamed User)")),
        "the service was asked: {:?}",
        user.lock().unwrap().calls
    );

    // The picture: Change picture opens the chooser, the service gets the file; Remove clears it.
    let picture = fixture.pictures.join("me.png");
    click_row("users/picture", Some("change"));
    choose_in_dialog(&picture);
    let set = format!("SetIconFile({})", picture.display());
    assert!(
        wait_for(Duration::from_secs(10), || user
            .lock()
            .unwrap()
            .calls
            .contains(&set)),
        "the service was asked for the picture: {:?}",
        user.lock().unwrap().calls
    );
    assert!(
        wait_for(Duration::from_secs(5), || row_text("users/picture")
            == "Picture set"),
        "{}",
        row_text("users/picture")
    );
    click_row("users/picture", Some("remove"));
    assert!(
        wait_for(Duration::from_secs(10), || user
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|call| call == "SetIconFile()")),
        "the service was asked to remove it: {:?}",
        user.lock().unwrap().calls
    );

    // ---- Privacy and security: a delay, a switch, the history, the trash and the temporary files.
    open("privacy");
    shoot(&dir, "privacy");
    let lock_ac = shell_key("idle/lock-ac");
    pick(&lock_ac, Some("dropdown"), "5 minutes");
    assert!(wait_for_key(&shell, &lock_ac, |value| value
        .and_then(|value| value.as_u64())
        == Some(300)));
    // Custom opens a field that takes any time.
    pick(&lock_ac, Some("dropdown"), "Custom");
    click_row(&lock_ac, Some("field"));
    keyboard(&["key", "ctrl+a", "type", "7 min", "key", "Return"]);
    assert!(
        wait_for_key(&shell, &lock_ac, |value| value
            .and_then(|value| value.as_u64())
            == Some(420)),
        "a typed time is written: {:?}",
        setting(&shell, &lock_ac)
    );
    assert_eq!(row_text(&lock_ac), "7 minutes");
    // What this system cannot serve is said, row by row.
    for id in [
        "privacy/location",
        "privacy/camera",
        "privacy/microphone",
        "privacy/diagnostics",
        "privacy/thunderbolt",
        "privacy/connectivity",
    ] {
        let row = shown_row(id).unwrap_or_else(|| panic!("privacy shows {id}"));
        assert_eq!(row["read_only"], true, "{row}");
        assert!(
            row["reason"]
                .as_str()
                .is_some_and(|reason| reason.len() > 30),
            "{id} says why: {row}"
        );
    }
    let remember = gnome_key("privacy/remember-recent-files");
    click_row(&remember, None);
    assert!(wait_for_key(&shell, &remember, |value| is_bool(
        value, false
    )));
    click_row(&remember, None);
    assert!(wait_for_key(&shell, &remember, |value| is_bool_or(
        value, true, true
    )));
    assert!(fixture.data_home.join("recently-used.xbel").exists());
    click_row("privacy/clear-history", Some("button"));
    confirm_dialog();
    assert!(
        wait_for(Duration::from_secs(5), || !fixture
            .data_home
            .join("recently-used.xbel")
            .exists()),
        "the history is cleared"
    );

    // ---- Applications: the web browser, and the autostart list (read-only).
    open("apps/default");
    shoot(&dir, "apps/default");
    // DMS's four cards: kinds of each of them, and the terminal's reason.
    assert_rows(
        "apps/default",
        &[
            "apps/default/web",
            "apps/default/maps",
            "apps/default/archives",
            "apps/default/text",
            "apps/default/pdf",
            "apps/default/photos",
            "apps/default/terminal",
        ],
    );
    let terminal = report_row("apps/default/terminal").expect("the terminal row");
    assert_eq!(terminal["read_only"], true, "{terminal}");
    click_row("apps/default/web", None);
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"),
        "{}",
        layout()
    );
    assert_eq!(entry_labels(), ["Alpha Browser", "Beta Browser"]);
    click_entry("Beta Browser");
    let list = user_config_home().join("mimeapps.list");
    assert!(
        wait_for(Duration::from_secs(5), || fs::read_to_string(&list)
            .is_ok_and(|text| text
                .contains("x-scheme-handler/http=beta.desktop;")
                && text.contains("x-scheme-handler/https=beta.desktop;")
                && text.contains("text/html=beta.desktop;"))),
        "the user's list: {:?}",
        fs::read_to_string(&list)
    );
    open("apps/autostart");
    shoot(&dir, "apps/autostart");
    let entries = report_row("apps/autostart/entries").expect("the entries row");
    assert_eq!(entries["read_only"], true, "{entries}");
    assert_eq!(entries["text"], "1 entry");
    assert!(
        entries["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("no autostart runner")),
        "{entries}"
    );

    // ---- Date, time and region.
    open("region/datetime");
    shoot(&dir, "region/datetime");
    assert_eq!(row_text("region/datetime/zone"), "Fixture/City");
    let zone = report_row("region/datetime/zone").expect("the zone row");
    assert_eq!(zone["read_only"], true, "{zone}");
    let format = gnome_key("interface/clock-format");
    click_row(&format, Some("segment1"));
    assert!(wait_for_key(&shell, &format, |value| is_string(
        value, "12h"
    )));
    assert!(
        wait_for(Duration::from_secs(5), || {
            let now = row_text("region/datetime/now");
            now.ends_with("AM") || now.ends_with("PM")
        }),
        "the clock follows the format: {}",
        row_text("region/datetime/now")
    );
    for id in [
        "region/datetime/automatic-zone",
        "region/datetime/week-numbers",
    ] {
        let row = shown_row(id).unwrap_or_else(|| panic!("the page shows {id}"));
        assert_eq!(row["read_only"], true, "{row}");
        assert_eq!(
            row["text"], "Off",
            "GNOME's switch is shown as it is: {row}"
        );
    }
    open("region/language");
    shoot(&dir, "region/language");
    assert_eq!(row_text("region/language/language"), "xx_YY.UTF-8");
    assert!(row_text("region/language/formats").contains("paper_PP.UTF-8"));

    // ---- About: every fact from the fixture root.
    open("about");
    shoot(&dir, "about");
    assert_eq!(row_text("about/device-name"), "fixture-host");
    assert_eq!(row_text("about/os"), "Fixture OS 3");
    // The icon theme picked above reached the shell's icons: the operating system's logo comes from it (nothing else
    // in the fixture has that icon).
    let os = report_row("about/os").expect("the operating system row");
    assert!(
        Rect::of(&os["parts"]["logo"]).is_some_and(|logo| logo.width > 0.0),
        "the shell draws the logo of the icon theme: {os}"
    );
    assert!(
        matches!(row_text("about/os-type").as_str(), "64-bit" | "32-bit"),
        "{}",
        row_text("about/os-type")
    );
    let device = report_row("about/device-name").expect("the device name row");
    assert_eq!(device["read_only"], true, "{device}");
    assert_eq!(row_text("about/processor"), "Fixture Chip × 2");
    assert_eq!(row_text("about/memory"), "8.0 GiB");
    assert_eq!(row_text("about/graphics"), "Fixture One");
    assert_eq!(row_text("about/windowing"), "Wayland");
    // The facts GNOME's About has beyond those: the firmware's, the build, the virtualization, the updates' reason.
    assert_eq!(row_text("about/os-build"), "fixture-build-7");
    assert_eq!(
        row_text("about/hardware-model"),
        "Fixture Systems Ltd. Fixture Model 9"
    );
    assert_eq!(row_text("about/firmware"), "F.12");
    assert_eq!(row_text("about/virtualization"), "None");
    let updates = report_row("about/updates").expect("the software updates row");
    assert_eq!(updates["read_only"], true, "{updates}");
    assert!(
        updates["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("package manager")),
        "{updates}"
    );
    assert_eq!(row_text("about/shell"), "hyper-shell 0.0.1, HyperDE");
    assert!(
        wait_for(Duration::from_secs(10), || row_text("about/compositor")
            .starts_with("HyperWM ")),
        "the compositor's version: {}",
        row_text("about/compositor")
    );
    assert!(!row_text("about/kernel").is_empty());

    // ---- The housekeeping: a minute after the shell's start it took the old trash and the old temporary file.
    let first_run = Duration::from_secs(60) + Duration::from_secs(15);
    if let Some(left) = first_run.checked_sub(started.elapsed()) {
        sleep(left);
    }
    assert!(
        wait_for(Duration::from_secs(30), || !fixture
            .data_home
            .join("Trash/files/auto.txt")
            .exists()
            && !fixture
                .data_home
                .join("Trash/info/auto.txt.trashinfo")
                .exists()
            && !fixture.tmp.join("auto-temporary").exists()),
        "the housekeeping cleaned the old trash and the old temporary file:\n{}",
        shell.log_text()
    );

    // ---- Privacy and security, by hand: its next run is an hour away, so these items are the buttons' alone.
    write(&fixture.data_home.join("Trash/files/manual.txt"), "x");
    write(
        &fixture.data_home.join("Trash/info/manual.txt.trashinfo"),
        "[Trash Info]\nPath=/somewhere/manual.txt\nDeletionDate=2020-01-02T00:00:00\n",
    );
    write(&fixture.tmp.join("old-temporary"), "x");
    age(&fixture.tmp.join("old-temporary"), 400 * 86_400);
    open("privacy");
    click_row("privacy/empty-trash", Some("button"));
    confirm_dialog();
    assert!(
        wait_for(Duration::from_secs(10), || !fixture
            .data_home
            .join("Trash/files/manual.txt")
            .exists()
            && !fixture
                .data_home
                .join("Trash/info/manual.txt.trashinfo")
                .exists()),
        "the trash is emptied"
    );
    click_row("privacy/delete-temporary", Some("button"));
    confirm_dialog();
    assert!(
        wait_for(Duration::from_secs(10), || !fixture
            .tmp
            .join("old-temporary")
            .exists()),
        "the old temporary file is deleted"
    );
    drop(accounts);
}

// ---------------------------------------------------------------------------------------------------------------------
// The shell's reaction to the settings window, in the same rig (docs/SETTINGS.md sections 5.3 and 5.15, test code K)

/// The input devices the shell is told it has (a desktop: the panel's band is laid out for it).
const DESKTOP_INPUT: &str =
    r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// The namespace of the notification pop-ups.
const POP_UP_NAMESPACE: &str = "hyper-shell:notifications";

/// Whether any output shows a notification pop-up.
fn pop_up_shown() -> bool {
    common::layers()
        .iter()
        .any(|layer| layer.namespace == POP_UP_NAMESPACE)
}

/// `notify-send ARGS` on the rig's session bus (the shell's notification server).
fn notify_send(args: &[&str]) {
    let output = Command::new("notify-send")
        .args(args)
        .env_clear()
        .envs(
            common::passed_env()
                .into_iter()
                .filter(|(name, _)| name == "DBUS_SESSION_BUS_ADDRESS" || name == "PATH"),
        )
        .stdin(Stdio::null())
        .output()
        .expect("notify-send runs");
    assert!(
        output.status.success(),
        "notify-send {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `NameHasOwner("org.freedesktop.Notifications")` on the rig's session bus.
fn notification_server_is_up() -> bool {
    let address = common::rig_bus();
    let output = Command::new("dbus-send")
        .arg(format!("--bus={address}"))
        .args([
            "--print-reply",
            "--dest=org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus.NameHasOwner",
            "string:org.freedesktop.Notifications",
        ])
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "PATH"))
        .stdin(Stdio::null())
        .output()
        .expect("dbus-send runs");
    String::from_utf8_lossy(&output.stdout).contains("boolean true")
}

/// How many notifications the shell keeps (`ipc notifications count`).
fn notification_count() -> i64 {
    let (code, text) = common::ipc(&["notifications", "count"]);
    assert_eq!(code, 0, "ipc notifications count: {text}");
    text.trim().parse().unwrap_or(-1)
}

/// Dismisses every notification and waits until no pop-up is left.
fn clear_notifications() {
    assert_eq!(common::ipc(&["notifications", "clear"]).0, 0);
    assert!(
        wait_for(Duration::from_secs(5), || notification_count() == 0
            && !pop_up_shown()),
        "the notifications are cleared"
    );
}

/// The width in logical pixels of the ink the panel's clock leaves in the top band of an output. The clock is centred
/// in the band (docs/SHELL.md section 19), the date beside it on a large output (the rig's outputs report no physical
/// size, so they count as large; the date's text does not change with the clock format); the start of the band holds
/// the notification icons and the end the battery and the tray, so only the middle half is read. The band's
/// background is its most frequent colour on the middle row (the middle pixel may be the clock's own ink).
fn panel_clock_ink_width(output: &str) -> f64 {
    let file = common::test_dir("panel-clock").join("panel.ppm");
    common::quick_screenshot(output, &file);
    let (width, _, pixels) = common::read_ppm(&file);
    let scale = output_scale(output);
    let top = f64::from(common::reserved(output)[1]);
    assert!(top > 0.0, "{output}: the panel's band is reserved");
    let at = |x: u32, y: u32| -> [u8; 3] {
        let offset = ((y * width + x) * 4) as usize;
        [pixels[offset], pixels[offset + 1], pixels[offset + 2]]
    };
    let rows = (top * scale) as u32;
    let mut counts: HashMap<[u8; 3], u32> = HashMap::new();
    for x in 0..width {
        *counts.entry(at(x, rows / 2)).or_default() += 1;
    }
    let band = counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(colour, _)| colour)
        .expect("a band");
    let (mut left, mut right) = (u32::MAX, 0);
    for y in 0..rows {
        for x in width / 4..width * 3 / 4 {
            let pixel = at(x, y);
            if pixel.iter().zip(band).any(|(a, b)| a.abs_diff(b) > 24) {
                left = left.min(x);
                right = right.max(x);
            }
        }
    }
    assert!(left != u32::MAX, "{output}: no clock in the top band");
    f64::from(right - left) / scale
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_system -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_shells_clock_and_pop_ups_follow_the_switches_of_the_settings_window() {
    let dir = common::test_dir("rig-settings-system-shell");
    let fixture = fixture(&dir);
    let shell = start_system_shell(
        &dir,
        &fixture,
        "Settings,Notifications",
        &[("HYPER_SHELL_INPUT", DESKTOP_INPUT)],
        false,
    );
    assert!(
        wait_for(Duration::from_secs(15), notification_server_is_up),
        "the notification server did not start:\n{}",
        shell.log_text()
    );
    let output = common::monitors()
        .first()
        .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
        .expect("an output");

    // The settings window is the settings application's own process: what its switches write reaches the shell only
    // through hyper-shell.lua, which the shell watches.
    // ---- The panel's clock follows Clock format: 12 hours is wider than 24 hours (an am/pm marker), and back.
    open("region/datetime");
    let format = gnome_key("interface/clock-format");
    // Let the panel settle, then measure the 24-hour clock (GNOME's default while the key is unset).
    sleep(Duration::from_millis(1500));
    let twenty_four = panel_clock_ink_width(&output);
    click_row(&format, Some("segment1"));
    assert!(wait_for_key(&shell, &format, |value| is_string(
        value, "12h"
    )));
    assert!(
        wait_for(Duration::from_secs(10), || panel_clock_ink_width(&output)
            > twenty_four + 6.0),
        "the panel's clock follows the 12-hour format: was {twenty_four}, is {}",
        panel_clock_ink_width(&output)
    );
    eprintln!(
        "the panel's clock: {twenty_four:.1} px with 24 hours, {:.1} px with 12 hours",
        panel_clock_ink_width(&output)
    );
    click_row(&format, Some("segment0"));
    assert!(wait_for_key(&shell, &format, |value| is_string(
        value, "24h"
    )));
    assert!(
        wait_for(Duration::from_secs(10), || (panel_clock_ink_width(&output)
            - twenty_four)
            .abs()
            <= 6.0),
        "the panel's clock follows the 24-hour format again: was {twenty_four}, is {}",
        panel_clock_ink_width(&output)
    );

    // ---- Notifications: a pop-up shows while both banner switches are on, and a switch of the window silences it.
    open("notifications");
    let chat = |title: &str| {
        notify_send(&[
            "-a",
            "Fixture Chat",
            "-h",
            "string:desktop-entry:org.example.Chat",
            title,
            "Body",
        ]);
    };
    let other = |title: &str| notify_send(&["-a", "Other Program", title, "Body"]);
    let app_key =
        |key: &str| gnome_key(&format!("notifications/application/org-example-chat/{key}"));
    // Everything on: a pop-up.
    chat("Baseline");
    assert!(
        wait_for(Duration::from_secs(5), pop_up_shown),
        "a pop-up with every switch on:\n{}",
        shell.log_text()
    );
    clear_notifications();

    // The application's banners off (its switch in the application list): its notification is kept and shows no
    // pop-up; another program's still does.
    click_row("notifications/apps", Some("banners"));
    assert!(wait_for_key(&shell, &app_key("show-banners"), |value| {
        is_bool(value, false)
    }));
    chat("Quiet");
    assert!(wait_for(Duration::from_secs(5), || notification_count() == 1));
    assert!(
        !wait_for(Duration::from_millis(2000), pop_up_shown),
        "no pop-up with the application's banners off"
    );
    other("Elsewhere");
    assert!(
        wait_for(Duration::from_secs(5), pop_up_shown),
        "another program is not silenced"
    );
    clear_notifications();
    click_row("notifications/apps", Some("banners"));
    assert!(wait_for_key(&shell, &app_key("show-banners"), |value| {
        is_bool(value, true)
    }));
    chat("Loud again");
    assert!(
        wait_for(Duration::from_secs(5), pop_up_shown),
        "the application's pop-up is back"
    );
    clear_notifications();

    // The global Show banners switch off: nobody pops up, everything is kept; on again: they do.
    let banners = gnome_key("notifications/show-banners");
    click_row(&banners, None);
    assert!(wait_for_key(&shell, &banners, |value| is_bool(
        value, false
    )));
    other("Silent");
    assert!(wait_for(Duration::from_secs(5), || notification_count() == 1));
    assert!(
        !wait_for(Duration::from_millis(2000), pop_up_shown),
        "no pop-up with the global banners off"
    );
    clear_notifications();
    click_row(&banners, None);
    assert!(wait_for_key(&shell, &banners, |value| is_bool_or(
        value, true, true
    )));
    other("Heard");
    assert!(
        wait_for(Duration::from_secs(5), pop_up_shown),
        "pop-ups are back with the global banners on"
    );
    clear_notifications();

    // The application's Enabled switch off: its notifications are dropped at the door (not kept at all).
    click_row("notifications/apps", Some("enable"));
    assert!(wait_for_key(&shell, &app_key("enable"), |value| is_bool(
        value, false
    )));
    chat("Dropped");
    other("Counted");
    assert!(
        wait_for(Duration::from_secs(5), || notification_count() == 1),
        "only the other program's notification is kept: {}",
        notification_count()
    );
    assert!(
        !wait_for(Duration::from_millis(1500), || notification_count() > 1),
        "the disabled application's notification stays dropped"
    );
    clear_notifications();
    drop(shell);
}
