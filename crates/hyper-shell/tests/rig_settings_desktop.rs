// hyper-shell, no QML counterpart: the rig test of the Desktop category of HyperDE's settings (docs/SETTINGS.md section
// 13.4): the shell starts with the Settings module over the rig's private bus and the test's settings files, the
// window opens on each page of Desktop through the shell's IPC (`settings open`), a screenshot of every page is taken
// under the test's directory in `target/`, and one row per page is operated with `hypertk-pointer` while the settings
// files are read back (hyper-shell.lua and the state file; a switch, a dropdown, a slider, a button group, an action
// with its confirmation). One switch of each compositor page is checked in hyperwm.lua (`hyperctl configsources`) and
// against the nested HyperWM (`hyperctl getoption`); HyperWM's lists and every value type of its options are written
// into hyperwm.lua and checked the same way.
//
// Run (every shell start makes a rig of its own, inside the test process): cargo test --offline -p hyper-shell
// --test rig_settings_desktop -- --ignored --test-threads=1, with `HYPERTK_RIG_HYPERCTL` set, the helper programs as
// `HYPERTK_POINTER`, and `HYPERTK_TEST_REAL_GPU=1` for the GPU.
//
// Owner: settings-desktop.

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hypertk::gvariant::{ToVariant, Variant};
use serde_json::Value;

/// The shell's keys the test reads and writes, by their former dconf ids (`/org/hyperde/shell/…`), which the settings'
/// rows keep.
fn shell_key(rest: &str) -> String {
    format!("/org/hyperde/shell/{rest}")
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

/// `hyperctl ARGS` in the running shell's rig: its stdout.
fn hyperctl(args: &[&str]) -> String {
    common::hyperctl(args)
}

/// `hyperctl -j ARGS` parsed.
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

    /// A point a few pixels inside the right end (a slider's maximum snaps from there; the very last pixel is at the
    /// mercy of the rounding of the pointer's coordinates).
    fn right_end(self) -> (f64, f64) {
        (self.x + self.width - 4.0, self.y + self.height / 2.0)
    }
}

/// The settings window's client (`hyperctl -j clients`: class `hyper-settings`): where it is, in the layout's pixels.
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

/// The content pane's rectangle of a layout report: its `pane` entry, or, when the report names the focused pane there
/// instead (`"sidebar"` or `"content"`), the window less the sidebar (the rows' own rectangles are what the test
/// clicks; the pane only tells which of them are in view).
fn pane_of(report: &Value) -> Option<Rect> {
    Rect::of(&report["pane"]).or_else(|| {
        let sidebar = report["sidebar"].as_array()?.first()?;
        let sidebar = Rect::of(&sidebar["rect"])?;
        let (width, height) = (report["width"].as_f64()?, report["height"].as_f64()?);
        let x = sidebar.x + sidebar.width + sidebar.x;
        Some(Rect {
            x,
            y: sidebar.x,
            width: width - x - sidebar.x,
            height: height - 2.0 * sidebar.x,
        })
    })
}

/// The row `id` of the layout report.
fn report_row(id: &str) -> Option<Value> {
    layout()["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == id || row["key"] == id)
        .cloned()
}

/// The monitor `name`'s position and logical size in the layout.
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
    // The pointer always arrives from the corner: a press where the pointer already rests (the last click's place is the
    // same place on the next page) is not delivered as a click on what is there now.
    .args(["move", "2", "2", "wait", "150"])
    .args(["wait", "300"])
    .args(steps)
    .args(["wait", "600"])
    .status()
    .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// A click at a window-local point of the settings window.
fn click_in_window(point: (f64, f64)) {
    let (window_x, window_y, output) = window().expect("the settings window is open");
    let (output_x, output_y, _, _) = monitor_box(&output);
    let x = (window_x - output_x + point.0).round();
    let y = (window_y - output_y + point.1).round();
    pointer(
        &output,
        &[
            "move".to_owned(),
            x.to_string(),
            y.to_string(),
            "wait".to_owned(),
            "250".to_owned(),
            "click".to_owned(),
        ],
    );
}

/// Scrolls the row `id` into the pane (opening a row id scrolls to it, as a search hit does) and waits until the
/// whole row is inside the pane.
fn reveal(id: &str) {
    assert_eq!(settings("open", &[id]), "", "open {id}");
    assert!(
        wait_for(Duration::from_secs(10), || {
            let report = layout();
            let (Some(row), Some(pane)) = (
                report["rows"]
                    .as_array()
                    .and_then(|rows| rows.iter().find(|row| row["id"] == id || row["key"] == id)),
                pane_of(&report),
            ) else {
                return false;
            };
            Rect::of(&row["rect"]).is_some_and(|rect| {
                rect.y >= pane.y && rect.y + rect.height <= pane.y + pane.height
            })
        }),
        "the row {id} scrolls into view: {}",
        layout()
    );
    // The scroll's animation settles: a press on a page that still moves only stops it, so the row's place must stay
    // the same for a while before anything is clicked.
    let place = || {
        report_row(id)
            .and_then(|row| Rect::of(&row["rect"]))
            .map(|rect| rect.y)
    };
    let mut last = place();
    let mut steady = 0;
    while steady < 5 {
        sleep(Duration::from_millis(120));
        let now = place();
        if now == last {
            steady += 1;
        } else {
            steady = 0;
            last = now;
        }
    }
    sleep(Duration::from_millis(600));
}

/// A click on the row `id` (its middle, or the part `part` of its control).
fn click_row(id: &str, part: Option<&str>) {
    reveal(id);
    let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
    let rect = part
        .and_then(|part| Rect::of(&row["parts"][part]))
        .or_else(|| Rect::of(&row["rect"]))
        .unwrap_or_else(|| panic!("{id} has a rectangle"));
    click_in_window(rect.centre());
}

/// A click at the right end of a row's part (a slider's track).
fn click_right_end(id: &str, part: &str) {
    reveal(id);
    let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
    let rect = Rect::of(&row["parts"][part]).unwrap_or_else(|| panic!("{id} has a part {part}"));
    click_in_window(rect.right_end());
}

/// Clicks the part of the row `id` (as [`click_row`]) until `done` holds, at most three times, each press followed by a
/// wait of up to four seconds for its effect. A press that arrives while the pane still settles from the scroll that
/// brought the row into view (slow frames on a loaded machine) only stops the flickable and is no click, and the
/// rows' effects are what the test is about, so a press without one is made again; the state each press waits for
/// is the same for all of them, so one that did act is not made twice.
fn click_row_until(id: &str, part: Option<&str>, done: impl Fn() -> bool) {
    click_row(id, part);
    for _ in 0..2 {
        if wait_for(Duration::from_secs(4), &done) {
            return;
        }
        eprintln!("the press on {id} had no effect, pressing again");
        click_again(id, part);
    }
}

/// The presses the settings window received so far (its layout report's `presses`): their count and where the last
/// one was, in window coordinates.
fn window_presses() -> (u64, Value) {
    let report = layout();
    (
        report["presses"]["count"].as_u64().unwrap_or(0),
        report["presses"]["last"].clone(),
    )
}

/// The settings window's last pointer events other than moves (its layout report's `presses.events`).
fn window_pointer_events() -> Value {
    layout()["presses"]["events"].clone()
}

/// The shell's elements on every output, one `output level namespace x,y wxh` entry each (`visible` or `hidden`).
fn shell_elements() -> String {
    common::all_layers()
        .iter()
        .map(|layer| {
            format!(
                "{} {} {} {},{} {}x{} {}",
                layer.output,
                layer.level,
                layer.namespace,
                layer.x,
                layer.y,
                layer.w,
                layer.h,
                if layer.visible { "visible" } else { "hidden" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Presses the boolean row `id` (as [`click_row_until`], at most three times) until its key holds `want`, and traces
/// each press: where it was aimed, whether the window received it and where, every value the key took within the four
/// seconds after it (a value that flips and flips back shows as both), the pointer's position afterwards and the
/// window's place. Returns the trace.
fn traced_presses(shell: &common::RunningShell, id: &str, want: bool) -> String {
    let value = || common::shell_setting(&shell.dir, id).and_then(|value| value.as_bool());
    let mut trace = Vec::new();
    for attempt in 0..3 {
        if attempt == 0 {
            reveal(id);
        }
        let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
        let aim = Rect::of(&row["rect"])
            .unwrap_or_else(|| panic!("{id} has a rectangle"))
            .centre();
        let (before, _) = window_presses();
        let elements_before = shell_elements();
        click_in_window(aim);
        let mut seen: Vec<Option<bool>> = vec![value()];
        let end = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < end {
            let now = value();
            if seen.last() != Some(&now) {
                seen.push(now);
            }
            if now == Some(want) {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        let (after, last) = window_presses();
        trace.push(format!(
            "press {}: aimed at {aim:?} in the window, the window received {} press(es) (last at {last}), the key \
             took {seen:?}, the window's last pointer events {}, the pointer at {}, the window {:?}, the row {}, the \
             shell's elements before the press [{elements_before}] and after it [{}]",
            attempt + 1,
            after.saturating_sub(before),
            window_pointer_events(),
            common::hyperctl(&["cursorpos"]).trim(),
            window(),
            row,
            shell_elements()
        ));
        eprintln!("{}", trace.last().map(String::as_str).unwrap_or(""));
        if value() == Some(want) {
            break;
        }
    }
    trace.join("; ")
}

/// [`click_right_end`] until `done` holds, as [`click_row_until`].
fn click_right_end_until(id: &str, part: &str, done: impl Fn() -> bool) {
    click_right_end(id, part);
    for _ in 0..2 {
        if wait_for(Duration::from_secs(4), &done) {
            return;
        }
        eprintln!("the press on {id} had no effect, pressing again");
        reveal_free_click(id, part);
    }
}

/// A press on the row's part where it is now (no scroll to it first).
fn click_again(id: &str, part: Option<&str>) {
    let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
    let rect = part
        .and_then(|part| Rect::of(&row["parts"][part]))
        .or_else(|| Rect::of(&row["rect"]))
        .unwrap_or_else(|| panic!("{id} has a rectangle"));
    click_in_window(rect.centre());
}

/// A press at the right end of the row's part where it is now.
fn reveal_free_click(id: &str, part: &str) {
    let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
    let rect = Rect::of(&row["parts"][part]).unwrap_or_else(|| panic!("{id} has a part {part}"));
    click_in_window(rect.right_end());
}

/// Whether the overlay of the window is of this kind.
fn overlay_is(kind: &'static str) -> impl Fn() -> bool {
    move || layout()["overlay"] == kind
}

/// Whether the key holds a value that `check` accepts.
fn key_is(
    shell: &common::RunningShell,
    path: &str,
    check: impl Fn(Option<Variant>) -> bool,
) -> impl Fn() -> bool {
    let (dir, path) = (shell.dir.clone(), path.to_owned());
    move || check(common::shell_setting(&dir, &path))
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

/// A screenshot of the window's output under the test's directory.
fn shoot(dir: &Path, name: &str) {
    let (_, _, output) = window().expect("the settings window is open");
    let shots = dir.join("screenshots");
    std::fs::create_dir_all(&shots).expect("the screenshots' directory");
    let file = shots.join(format!("{}.ppm", name.replace('/', "-")));
    common::quick_screenshot(&output, &file);
    assert!(
        std::fs::metadata(&file).is_ok_and(|meta| meta.len() > 1000),
        "{name}: a screenshot"
    );
}

/// What the test's settings files hold for a key (by its former dconf id), evaluated afresh; `None` while no file
/// sets it.
fn setting(shell: &common::RunningShell, path: &str) -> Option<Variant> {
    common::shell_setting(&shell.dir, path)
}

/// Writes a value into the test's settings files (hyper-shell.lua, or the state file for a state key).
fn write_setting(shell: &common::RunningShell, path: &str, value: Variant) {
    common::set_shell_setting(&shell.dir, path, value);
}

/// Opens a page through the IPC and waits until the window shows it.
fn open(page: &str) {
    assert_eq!(settings("open", &[page]), "", "open {page}");
    assert!(
        wait_for(Duration::from_secs(10), || settings("current", &[]) == page
            && window().is_some()
            && layout()["page"] == page
            && ["rows", "hub"].iter().any(|list| layout()[*list]
                .as_array()
                .is_some_and(|items| !items.is_empty()))),
        "the window shows {page}: {}",
        layout()
    );
    // The page's enter transition (about 350 ms) settles.
    sleep(Duration::from_millis(700));
}

/// Waits until the key holds a value.
fn wait_for_key(
    shell: &common::RunningShell,
    path: &str,
    check: impl Fn(Option<Variant>) -> bool,
) -> bool {
    wait_for(Duration::from_secs(5), || check(setting(shell, path)))
}

/// The shell's home_items layout in the test's state file, parsed (`Null` when the key is not set).
fn home_json(shell: &common::RunningShell) -> Value {
    setting(shell, &shell_key("home-items"))
        .and_then(|value| value.as_str().map(str::to_owned))
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

/// The apps of the layout's dock, in order (a folder shows as `folder:NAME`).
fn dock_of(layout: &Value) -> Vec<String> {
    layout["dock"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|id| {
            let item = &layout["items"][id];
            match item["kind"].as_str() {
                Some("folder") => format!("folder:{}", item["name"].as_str().unwrap_or_default()),
                _ => item["app"].as_str().unwrap_or_default().to_owned(),
            }
        })
        .collect()
}

/// A drag from the middle of the part `part` of the row `id`, `down` pixels towards the end of the page.
fn drag_part(id: &str, part: &str, down: f64) {
    reveal(id);
    let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
    let rect = Rect::of(&row["parts"][part]).unwrap_or_else(|| panic!("{id} has a part {part}"));
    let (window_x, window_y, output) = window().expect("the settings window is open");
    let (output_x, output_y, _, _) = monitor_box(&output);
    let (x, y) = rect.centre();
    let (x0, y0) = (
        (window_x - output_x + x).round(),
        (window_y - output_y + y).round(),
    );
    pointer(
        &output,
        &[
            "drag".to_owned(),
            x0.to_string(),
            y0.to_string(),
            x0.to_string(),
            (y0 + down).round().to_string(),
            "500".to_owned(),
        ],
    );
}

/// `hypertk-keyboard key CHORD` into the focused client (the settings window).
fn key(chord: &str) {
    let status = common::rig_command(common::hypertk_program(
        "hypertk-keyboard",
        "HYPERTK_KEYBOARD",
    ))
    .args(["wait", "300", "key", chord, "wait", "500"])
    .status()
    .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// Moves the keyboard focus to the drag handle of the dock item `id`: Ctrl+Tab switches between the sidebar and the
/// page (the page focuses its first control in view), Tab walks on from there. The layout report names the focused item
/// (its debug name, then what else it knows of it).
fn focus_handle(id: &str) {
    let name = format!("pinned-handle:{id}");
    let focused = || {
        layout()["focus"]
            .as_str()
            .is_some_and(|focus| focus.trim_start_matches('"').starts_with(&name))
    };
    for _ in 0..2 {
        if layout()["pane"].as_str() == Some("content") && !layout()["focus"].is_null() {
            break;
        }
        key("ctrl+Tab");
    }
    for _ in 0..40 {
        if focused() {
            return;
        }
        key("Tab");
    }
    panic!("the focus did not reach {name}: {}", layout()["focus"]);
}

/// A boolean option of the nested HyperWM (`hyperctl getoption`); `None` when it has no such option.
fn ipc_bool(option: &str) -> Option<bool> {
    let text = hyperctl(&["getoption", option]);
    if text.contains("bool: true") || text.contains("int: 1") {
        Some(true)
    } else if text.contains("bool: false") || text.contains("int: 0") {
        Some(false)
    } else {
        None
    }
}

/// The values the test last saw settle, per key ([`settle`]), against which [`key_changed`] tells a change.
#[derive(Default)]
struct Settled(std::cell::RefCell<std::collections::BTreeMap<String, Option<Variant>>>);

/// Waits until the key at `path` holds a value other than the one [`settle`] saw last (a reset and the shell's answer
/// to it both differ from what the test wrote).
fn key_changed(
    shell: &common::RunningShell,
    settled: &Settled,
    path: &str,
    timeout: Duration,
) -> bool {
    let before = settled.0.borrow().get(path).cloned().flatten();
    wait_for(timeout, || setting(shell, path) != before)
}

/// Waits until the key's value has stopped changing (the shell answers a write of the test with a rewrite of its own,
/// and the answer to a reset is only told apart from it once that is over), then remembers the value for
/// [`key_changed`].
fn settle(shell: &common::RunningShell, settled: &Settled, path: &str) {
    let mut last = setting(shell, path);
    let mut steady = 0;
    while steady < 4 {
        sleep(Duration::from_millis(200));
        let now = setting(shell, path);
        if now == last {
            steady += 1;
        } else {
            steady = 0;
            last = now;
        }
    }
    settled.0.borrow_mut().insert(path.to_owned(), last);
}

/// The shell's data home under the test's directory: the rig exports a `XDG_DATA_HOME` of its own, which the shell
/// would otherwise read its catalog from, so the test gives the shell this one (`start_shell_in`'s extra environment).
fn data_home(dir: &Path) -> PathBuf {
    dir.join("home/.local/share")
}

/// A desktop entry the shell's catalog lists, in the shell's own data home (names sort first in the "Add an app"
/// menu).
fn write_app(dir: &Path, id: &str, name: &str) {
    let applications = data_home(dir).join("applications");
    std::fs::create_dir_all(&applications).expect("the applications directory");
    std::fs::write(
        applications.join(format!("{id}.desktop")),
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\n"),
    )
    .expect("a desktop entry");
}

/// One switch of each compositor page: the page, its row (the option as hyperwm.lua and `hyperctl configsources` name
/// it), the HyperWM option it sets (as `hyperctl getoption` names it).
const COMPOSITOR_SWITCHES: [(&str, &str, &str); 18] = [
    (
        "displays",
        "misc.mouse_move_enables_dpms",
        "misc:mouse_move_enables_dpms",
    ),
    (
        "keyboard",
        "input.resolve_binds_by_sym",
        "input:resolve_binds_by_sym",
    ),
    ("mouse", "input.force_no_accel", "input:force_no_accel"),
    ("touchpad", "input.touchpad.flip_x", "input:touchpad:flip_x"),
    (
        "touch",
        "input.touchdevice.enabled",
        "input:touchdevice:enabled",
    ),
    (
        "gestures",
        "gestures.workspace_swipe_touch",
        "gestures:workspace_swipe_touch",
    ),
    ("layout", "dwindle.preserve_split", "dwindle:preserve_split"),
    (
        "gaps",
        "general.resize_on_border",
        "general:resize_on_border",
    ),
    (
        "decoration",
        "decoration.dim_inactive",
        "decoration:dim_inactive",
    ),
    (
        "animations",
        "animations.workspace_wraparound",
        "animations:workspace_wraparound",
    ),
    (
        "workspaces",
        "binds.allow_workspace_cycles",
        "binds:allow_workspace_cycles",
    ),
    ("cursor", "cursor.hide_on_touch", "cursor:hide_on_touch"),
    (
        "windows",
        "general.no_focus_fallback",
        "general:no_focus_fallback",
    ),
    (
        "bindings",
        "binds.pass_mouse_when_bound",
        "binds:pass_mouse_when_bound",
    ),
    (
        "startup",
        "ecosystem.no_update_news",
        "ecosystem:no_update_news",
    ),
    (
        "rendering",
        "render.new_render_scheduling",
        "render:new_render_scheduling",
    ),
    (
        "system",
        "misc.disable_default_wallpaper",
        "misc:disable_default_wallpaper",
    ),
    ("developer", "debug.disable_time", "debug:disable_time"),
];

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_desktop -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn every_page_of_desktop_opens_and_one_row_of_each_works() {
    let dir = common::test_dir("rig-settings-desktop");
    // Three apps the shell's catalog lists: the dock's rows and the "Add an app" menu name them.
    write_app(&dir, "aaa-rig-fixture", "AAA Rig Fixture");
    write_app(&dir, "aab-rig-second", "AAB Rig Second");
    write_app(&dir, "aac-rig-third", "AAC Rig Third");
    let data_home_text = data_home(&dir).display().to_string();
    let shell = common::start_shell_in(
        &dir,
        &[
            ("HYPER_SHELL_MODULES", "Settings"),
            ("HYPER_SHELL_DEV", "1"),
            ("XDG_DATA_HOME", &data_home_text),
        ],
        Duration::from_secs(30),
    );
    // The rig turns HyperWM's animations off, and the Animations page enables its other rows only while they are on
    // (pages/desktop/compositor/animations.rs), so its switch below needs them on. Written once the shell runs (its
    // start writes the rig's hyperwm.lua anew) and before the settings open.
    common::set_hyperwm_option("animations.enabled", "true");
    // The values the keys settled on: a reset is seen as the change it is, however the shell answers it.
    let watcher = Settled::default();
    // The category lists its pages on its hub; the compositor's on their own card.
    open("desktop");
    let report = layout();
    let hub: Vec<String> = report["hub"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
        .collect();
    for page in [
        "desktop/home",
        "desktop/quick-settings",
        "desktop/lock-screen",
        "desktop/keyboards",
        "desktop/wallpaper",
        "desktop/screensaver",
        "desktop/idle",
        "desktop/effects",
        "desktop/frame",
        "desktop/recording",
        "desktop/compositor-status",
        "desktop/compositor/gaps",
    ] {
        assert!(
            hub.iter().any(|id| id == page),
            "the hub lists {page}: {hub:?}"
        );
    }
    shoot(&dir, "desktop");
    // The compositor card's first page says how the compositor's settings are kept and applied.
    open("desktop/compositor-status");
    shoot(&dir, "desktop/compositor-status");
    let schema_row = report_row("desktop/compositor-status/schema").expect("the schema row");
    assert_eq!(schema_row["title"], "Settings schema");

    // Home and dock: each reset asks first, and does nothing until the answer. The shell answers the home screen's
    // reset by filling its dock again, so what the test waits for is the change of the key, not its absence.
    open("desktop/home");
    shoot(&dir, "desktop/home");
    let home = shell_key("home-items");
    write_setting(&shell, &home, "{\"version\": 1}".to_variant());
    assert!(wait_for_key(&shell, &home, |value| value.is_some()));
    settle(&shell, &watcher, &home);
    click_row_until(&home, Some("button"), overlay_is("dialog"));
    assert!(
        wait_for(Duration::from_secs(5), || layout()["overlay"] == "dialog"),
        "the reset asks first: {}",
        layout()
    );
    assert!(
        setting(&shell, &home).is_some(),
        "nothing is reset before the answer"
    );
    click_entry("Reset home screen");
    assert!(
        key_changed(&shell, &watcher, &home, Duration::from_secs(10)),
        "the home screen's layout was reset"
    );
    // The reset also lets the shell choose the dock's first apps again; what it does with that is over before the
    // test puts a dock of its own in the layout.
    assert!(
        wait_for_key(&shell, &shell_key("dock-defaults-applied"), |value| value
            .and_then(|value| value.as_bool())
            == Some(true)),
        "the shell has chosen the dock's first apps again"
    );
    settle(&shell, &watcher, &home);

    // "Clear app suggestions" and the keyboards' "Reset floating positions".
    let launched = shell_key("apps-launched");
    write_setting(
        &shell,
        &launched,
        Variant::parse(
            "{'org.example.app': 1700000000000}",
            Some(&hypertk::gvariant::VariantType::new("a{sx}").expect("a type")),
        )
        .expect("a value"),
    );
    assert!(wait_for_key(&shell, &launched, |value| value.is_some()));
    click_row_until(&launched, Some("button"), overlay_is("dialog"));
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "dialog"));
    assert!(
        setting(&shell, &launched).is_some(),
        "the suggestions stay until the answer"
    );
    click_entry("Clear app suggestions");
    assert!(
        wait_for_key(&shell, &launched, |value| value.is_none()),
        "the app suggestions are cleared"
    );

    // Pinned apps. The dock holds two of the apps; the rows have a drag handle and a button each.
    let dock = |apps: &[&str]| {
        let items: Vec<String> = apps
            .iter()
            .enumerate()
            .map(|(at, app)| format!("\"{}\": {{\"kind\": \"app\", \"app\": \"{app}\"}}", at + 1))
            .collect();
        let ids: Vec<String> = (1..=apps.len()).map(|id| format!("\"{id}\"")).collect();
        format!(
            "{{\"version\": 1, \"next\": {}, \"items\": {{{}}}, \"dock\": [{}]}}",
            apps.len() + 1,
            items.join(", "),
            ids.join(", ")
        )
    };
    write_setting(
        &shell,
        &home,
        dock(&["aaa-rig-fixture", "aab-rig-second"]).to_variant(),
    );
    let pinned = shell_key("pinned-apps");
    assert!(
        wait_for(Duration::from_secs(10), || report_row(&pinned).is_some_and(
            |row| {
                Rect::of(&row["parts"]["handle1"]).is_some()
                    && Rect::of(&row["parts"]["remove1"]).is_some()
            }
        )),
        "a handle and a button for each of the dock's two rows: {:?}",
        report_row(&pinned)
    );
    // Add: the menu lists the installed apps that are not in the dock, a pick puts the app at its end.
    click_row_until(&pinned, Some("add"), overlay_is("menu"));
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"));
    click_entry("AAC Rig Third");
    assert!(
        wait_for(Duration::from_secs(10), || dock_of(&home_json(&shell))
            == ["aaa-rig-fixture", "aab-rig-second", "aac-rig-third"]),
        "the app is at the end of the dock under the shell's id for it: {:?}",
        home_json(&shell)
    );
    assert!(
        setting(&shell, &pinned)
            .is_none_or(|pins| pins.as_strv().is_some_and(|pins| pins.is_empty())),
        "the legacy pins hold nothing: the dock is the layout's"
    );
    // Move: dragging the first row's handle one row down swaps it with the second.
    let rect = report_row(&pinned)
        .and_then(|row| Rect::of(&row["parts"]["handle0"]))
        .expect("the first handle");
    drag_part(&pinned, "handle0", rect.height + 2.0);
    assert!(
        wait_for(Duration::from_secs(10), || dock_of(&home_json(&shell))
            == ["aab-rig-second", "aaa-rig-fixture", "aac-rig-third"]),
        "a drag of one row moved the app one place: {:?}",
        home_json(&shell)
    );
    // The keyboard: Ctrl+Down on the focused handle moves the app one place down, Ctrl+Up one place up.
    let dock_ids = || -> Vec<String> {
        home_json(&shell)["dock"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect()
    };
    focus_handle(&dock_ids()[0]);
    key("ctrl+Down");
    assert!(
        wait_for(Duration::from_secs(10), || dock_of(&home_json(&shell))
            == ["aaa-rig-fixture", "aab-rig-second", "aac-rig-third"]),
        "Ctrl+Down moved the first app one place down: {:?}",
        home_json(&shell)
    );
    focus_handle(&dock_ids()[1]);
    key("ctrl+Up");
    assert!(
        wait_for(Duration::from_secs(10), || dock_of(&home_json(&shell))
            == ["aab-rig-second", "aaa-rig-fixture", "aac-rig-third"]),
        "Ctrl+Up moved the second app one place up: {:?}",
        home_json(&shell)
    );
    // Unpin: the button of the first row takes its app out of the dock.
    click_row_until(&pinned, Some("remove0"), || {
        dock_of(&home_json(&shell)) == ["aaa-rig-fixture", "aac-rig-third"]
    });
    assert!(
        wait_for(Duration::from_secs(10), || dock_of(&home_json(&shell))
            == ["aaa-rig-fixture", "aac-rig-third"]),
        "the app left the dock: {:?}",
        home_json(&shell)
    );
    // A folder in the dock is taken out with its apps, after asking.
    write_setting(
        &shell,
        &home,
        concat!(
            "{\"version\": 1, \"next\": 4, \"items\": {",
            "\"1\": {\"kind\": \"app\", \"app\": \"aaa-rig-fixture\"}, ",
            "\"2\": {\"kind\": \"app\", \"app\": \"aab-rig-second\"}, ",
            "\"3\": {\"kind\": \"folder\", \"name\": \"Rig folder\", \"items\": [\"1\", \"2\"]}",
            "}, \"dock\": [\"3\"]}"
        )
        .to_variant(),
    );
    assert!(
        wait_for(Duration::from_secs(10), || dock_of(&home_json(&shell))
            == ["folder:Rig folder"]
            && report_row(&pinned)
                .is_some_and(
                    |row| Rect::of(&row["parts"]["remove0"]).is_some()
                )),
        "the dock shows the folder: {:?}",
        home_json(&shell)
    );
    click_row_until(&pinned, Some("remove0"), overlay_is("dialog"));
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "dialog"));
    assert_eq!(
        dock_of(&home_json(&shell)),
        ["folder:Rig folder"],
        "the folder stays until the answer"
    );
    click_entry("Remove");
    assert!(
        wait_for(Duration::from_secs(10), || dock_of(&home_json(&shell))
            .is_empty()),
        "the folder left the dock: {:?}",
        home_json(&shell)
    );

    // Quick settings.
    open("desktop/quick-settings");
    shoot(&dir, "desktop/quick-settings");
    let tiles = shell_key("quick-settings");
    write_setting(&shell, &tiles, "{\"version\": 1}".to_variant());
    assert!(wait_for_key(&shell, &tiles, |value| value.is_some()));
    settle(&shell, &watcher, &tiles);
    click_row_until(&tiles, Some("button"), overlay_is("dialog"));
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "dialog"));
    assert!(
        setting(&shell, &tiles).is_some(),
        "nothing is reset before the answer"
    );
    click_entry("Reset tiles");
    assert!(
        key_changed(&shell, &watcher, &tiles, Duration::from_secs(10)),
        "the tiles' layout was reset"
    );

    // Lock screen: a dropdown of times.
    open("desktop/lock-screen");
    shoot(&dir, "desktop/lock-screen");
    let locked = shell_key("idle/locked-displays-off");
    click_row_until(&locked, Some("dropdown"), overlay_is("menu"));
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"));
    click_entry("30 s");
    assert!(
        wait_for_key(&shell, &locked, |value| value
            .and_then(|value| value.as_u64())
            == Some(30)),
        "the lock screen's screens-off delay is 30 s"
    );

    // On-screen keyboards: the first output's dropdown, then Floating; the reset puts the positions back.
    open("desktop/keyboards");
    shoot(&dir, "desktop/keyboards");
    let modes = shell_key("keyboard-modes");
    assert!(
        wait_for(Duration::from_secs(5), || {
            report_row(&modes).is_some_and(|row| Rect::of(&row["parts"]["dropdown0"]).is_some())
        }),
        "a dropdown for the output: {}",
        layout()
    );
    click_row_until(&modes, Some("dropdown0"), overlay_is("menu"));
    assert!(wait_for(Duration::from_secs(5), || layout()["overlay"] == "menu"));
    click_entry("Floating");
    assert!(
        wait_for_key(&shell, &modes, |value| value
            .is_some_and(|value| value.print(false).contains("floating"))),
        "an output's keyboard floats"
    );
    let positions = shell_key("keyboard-positions");
    write_setting(
        &shell,
        &positions,
        Variant::parse(
            "{'DP-1': (10.0, 20.0)}",
            Some(&hypertk::gvariant::VariantType::new("a{s(dd)}").expect("a type")),
        )
        .expect("a value"),
    );
    assert!(wait_for_key(&shell, &positions, |value| value.is_some()));
    click_row_until(
        &positions,
        Some("button"),
        key_is(&shell, &positions, |value| value.is_none()),
    );
    assert!(
        wait_for_key(&shell, &positions, |value| value.is_none()),
        "the floating positions are back to their default"
    );

    // Wallpaper: the one place for wallpapers. The image row (Choose image, Use default) is the first row, above the
    // switch that draws the wallpaper; the video wallpaper's switch follows.
    open("desktop/wallpaper");
    shoot(&dir, "desktop/wallpaper");
    let top = |id: &str| {
        report_row(id)
            .and_then(|row| row["rect"]["y"].as_f64())
            .unwrap_or_else(|| panic!("the report has no row {id}: {}", layout()))
    };
    let image = shell_key("wallpaper");
    assert!(
        report_row(&image).is_some_and(|row| row["parts"]["choose"].is_object()),
        "the image row has its chooser: {:?}",
        report_row(&image)
    );
    assert!(
        top(&image) < top(&shell_key("draw-wallpaper")),
        "the image comes above Draw the wallpaper"
    );
    // The theme's image (docs/SETTINGS.md section 5.1): the shell took the (empty) image once at its first start, and
    // copies the still wallpaper's image into theme-wallpaper whoever writes it.
    let theme_image = shell_key("theme-wallpaper");
    let text_is = |want: &'static str| {
        move |value: Option<Variant>| value.as_ref().and_then(Variant::as_str) == Some(want)
    };
    assert!(
        wait_for_key(&shell, &theme_image, text_is("")),
        "the upgrade wrote theme-wallpaper: {:?}",
        setting(&shell, &theme_image)
    );
    write_setting(&shell, &image, "/fixture/still-a.png".to_variant());
    assert!(
        wait_for_key(&shell, &theme_image, text_is("/fixture/still-a.png")),
        "theme-wallpaper follows the still wallpaper: {:?}",
        setting(&shell, &theme_image)
    );
    let video = shell_key("wallpaper-video/enabled");
    let trace = traced_presses(&shell, &video, true);
    assert!(
        wait_for_key(&shell, &video, |value| value
            .and_then(|value| value.as_bool())
            == Some(true)),
        "the presses turned the video wallpaper on: {trace}"
    );
    // While the video wallpaper plays, a new image does not reach the theme: the colours stay.
    write_setting(&shell, &image, "/fixture/still-b.png".to_variant());
    sleep(Duration::from_millis(1500));
    assert_eq!(
        setting(&shell, &theme_image),
        Some("/fixture/still-a.png".to_variant()),
        "theme-wallpaper stays while the video plays"
    );
    // The video off: the still wallpaper's image is the theme's again; on again for the rest of the test. Every press
    // is traced (whether the window received it, where, and every value the key took meanwhile), so a press without
    // effect says where it went.
    let trace = traced_presses(&shell, &video, false);
    assert!(
        wait_for_key(&shell, &video, |value| value
            .and_then(|value| value.as_bool())
            == Some(false)),
        "the presses turned the video wallpaper off; the presses: {trace}; the overlay {}, the shell's elements {}",
        layout()["overlay"],
        common::ipc(&["debug", "layers"]).1
    );
    assert!(
        wait_for_key(&shell, &theme_image, text_is("/fixture/still-b.png")),
        "theme-wallpaper follows again with the video off: {:?} (video enabled: {:?}); the shell's theme and \
         wallpaper lines:\n{}",
        setting(&shell, &theme_image),
        setting(&shell, &video),
        shell
            .log_text()
            .lines()
            .filter(|line| line.contains("theme") || line.contains("wallpaper"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    click_row_until(
        &video,
        None,
        key_is(&shell, &video, |value| {
            value.and_then(|value| value.as_bool()) == Some(true)
        }),
    );

    // Screen saver: manual control.
    open("desktop/screensaver");
    shoot(&dir, "desktop/screensaver");
    let manual = shell_key("screensaver/manual-control");
    click_row_until(
        &manual,
        None,
        key_is(&shell, &manual, |value| {
            value.and_then(|value| value.as_bool()) == Some(true)
        }),
    );
    assert!(wait_for_key(&shell, &manual, |value| value
        .and_then(|value| value.as_bool())
        == Some(true)));

    // Idle: the policy's switch (on by default).
    open("desktop/idle");
    shoot(&dir, "desktop/idle");
    let idle = shell_key("idle/enabled");
    click_row_until(
        &idle,
        None,
        key_is(&shell, &idle, |value| {
            value.and_then(|value| value.as_bool()) == Some(false)
        }),
    );
    assert!(wait_for_key(&shell, &idle, |value| value
        .and_then(|value| value.as_bool())
        == Some(false)));

    // Screen effects: invert colours.
    open("desktop/effects");
    shoot(&dir, "desktop/effects");
    let invert = shell_key("invert-colors");
    click_row_until(
        &invert,
        None,
        key_is(&shell, &invert, |value| {
            value.and_then(|value| value.as_bool()) == Some(true)
        }),
    );
    assert!(wait_for_key(&shell, &invert, |value| value
        .and_then(|value| value.as_bool())
        == Some(true)));

    // Frame: the slider's end is twice the default.
    open("desktop/frame");
    shoot(&dir, "desktop/frame");
    let scale = shell_key("frame-scale");
    click_right_end_until(
        &scale,
        "track",
        key_is(&shell, &scale, |value| {
            value.and_then(|value| value.as_f64()) == Some(2.0)
        }),
    );
    assert!(
        wait_for_key(&shell, &scale, |value| value
            .and_then(|value| value.as_f64())
            == Some(2.0)),
        "the frame is twice as thick: {:?}, {:?}",
        setting(&shell, &scale),
        report_row(&scale)
    );

    // Recording: the third segment is the microphone.
    open("desktop/recording");
    shoot(&dir, "desktop/recording");
    let audio = shell_key("screen-record-audio");
    click_row_until(
        &audio,
        Some("segment2"),
        key_is(&shell, &audio, |value| {
            value.is_some_and(|value| value.as_str() == Some("microphone"))
        }),
    );
    assert!(wait_for_key(&shell, &audio, |value| value
        .is_some_and(|value| value.as_str() == Some("microphone"))));

    // The compositor's pages: every one opens, and one switch of each is clicked: the option is stored in hyperwm.lua
    // (`hyperctl configsources` names the file as its origin) and the nested HyperWM, which reloads by itself on every
    // change of the file, answers `hyperctl getoption` with it.
    let stored_switch =
        |key: &str| common::hyperwm_stored_option(key).and_then(|value| value.as_bool());
    for (stem, key, option) in COMPOSITOR_SWITCHES {
        let page = format!("desktop/compositor/{stem}");
        open(&page);
        shoot(&dir, &page);
        let before = ipc_bool(option);
        assert!(
            before.is_some(),
            "{page}: HyperWM has the option {option}: {}",
            hyperctl(&["getoption", option])
        );
        click_row_until(key, None, || stored_switch(key).is_some());
        assert!(
            wait_for(Duration::from_secs(5), || stored_switch(key).is_some()),
            "{page}: the switch stored {key} in hyperwm.lua: {:?}; the file:\n{}",
            report_row(key),
            common::hyperwm_config_text()
        );
        let stored = stored_switch(key).expect("a stored switch");
        assert!(
            wait_for(Duration::from_secs(10), || ipc_bool(option) == Some(stored)),
            "{page}: HyperWM follows the stored {key} ({stored}): {}",
            hyperctl(&["getoption", option])
        );
        if stem == "gaps" {
            // The one whose value the compositor did not have: the click changed it.
            assert_eq!(before, Some(false), "{page}: HyperWM's own value was off");
            assert!(stored);
        }
    }
    // `hyperctl reload` re-reads the files: what is stored stays applied.
    hyperctl(&["reload"]);
    assert!(
        wait_for(Duration::from_secs(10), || ipc_bool(
            "general:resize_on_border"
        ) == Some(true)),
        "after a reload HyperWM still holds the stored option: {}",
        hyperctl(&["getoption", "general:resize_on_border"])
    );
    // Reset an option (its field leaves hyperwm.lua): HyperWM's default comes back (HyperWM reloads by itself), the
    // others stay applied.
    common::reset_hyperwm_option("general.resize_on_border");
    assert!(
        wait_for(Duration::from_secs(10), || ipc_bool(
            "general:resize_on_border"
        ) == Some(false)),
        "after a reset key HyperWM's default is back: {}",
        hyperctl(&["getoption", "general:resize_on_border"])
    );
}

/// One entry for each of the nine lists HyperWM applies when they change, as `hyperwm.add` calls of hyperwm.lua.
const APPLIED_LISTS: [(&str, &str); 9] = [
    (
        "curves",
        r#"hyperwm.add("curves", { name = "rigcurve", type = "bezier", points = { { 0.25, 0.1 }, { 0.25, 1.0 } } })"#,
    ),
    (
        "animations",
        r#"hyperwm.add("animations", { leaf = "windows", enabled = true, speed = 7.0, bezier = "rigcurve" })"#,
    ),
    (
        "gestures",
        r#"hyperwm.add("gestures", { fingers = 3, direction = "horizontal", action = "workspace" })"#,
    ),
    (
        "env",
        r#"hyperwm.add("env", { name = "RIG_LIST_VARIABLE", value = "one" })"#,
    ),
    (
        "devices",
        r#"hyperwm.add("devices", { name = "rig-list-device", sensitivity = 0.5 })"#,
    ),
    (
        "window_rules",
        r#"hyperwm.add("window_rules", { name = "rig-window-rule", match = { class = "^rig-list-class$" }, float = true })"#,
    ),
    (
        "layer_rules",
        r#"hyperwm.add("layer_rules", { name = "rig-layer-rule", match = { namespace = "^rig-list-layer$" }, blur = true })"#,
    ),
    (
        "workspace_rules",
        r#"hyperwm.add("workspace_rules", { workspace = "7", persistent = true })"#,
    ),
    (
        "binds",
        r#"hyperwm.add("binds", { keys = "SUPER + F12", dispatcher = "exec", arg = "true" })"#,
    ),
];

/// A window rule with an effect HyperWM does not have.
const BAD_RULE: &str = r#"hyperwm.add("window_rules", { name = "rig-bad-rule", match = { class = "^rig-bad$" }, no_such_effect = true })"#;

/// A fixture window of app id `class` (`hypertk-toplevel`), killed by its PID on drop.
struct FixtureWindow(std::process::Child);

impl FixtureWindow {
    fn open(class: &str) -> FixtureWindow {
        let env = common::passed_env();
        let child = common::rig_command(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", class, "--title", class, "--color", "3050c0"])
        .args(["--size", "480x320", "--seconds", "120", "--shm"])
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("hypertk-toplevel starts");
        FixtureWindow(child)
    }
}

impl Drop for FixtureWindow {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The client of HyperWM (`hyperctl -j clients`) with this class.
fn client_of(class: &str) -> Option<Value> {
    hyperctl_json(&["clients"])
        .as_array()?
        .iter()
        .find(|client| client["class"] == class)
        .cloned()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_desktop -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_nine_applied_lists_are_accepted_by_hyperwm() {
    let dir = common::test_dir("rig-settings-lists");
    let _shell = common::start_shell_in(
        &dir,
        &[
            ("HYPER_SHELL_MODULES", "Settings"),
            ("HYPER_SHELL_DEV", "1"),
        ],
        Duration::from_secs(30),
    );
    // The control: a rule with an effect HyperWM does not have is refused, and `hyperctl configerrors` names its line
    // of hyperwm.lua, so no line naming an entry below means HyperWM took it.
    let control = common::hyperwm_lua_refusals(BAD_RULE);
    assert!(
        control
            .iter()
            .any(|line| line.contains("window rule: unknown field 'no_such_effect'")),
        "a rule HyperWM refuses is named in configerrors with its line: {control:?}"
    );
    // One entry appended for each list; HyperWM reloads by itself after each change, and the control's line (still in
    // the file, above the new ones) is the only one refused.
    for (name, lua) in APPLIED_LISTS {
        let refused = common::hyperwm_lua_refusals(lua);
        assert!(
            refused.is_empty(),
            "HyperWM took the entry of {name}: {refused:?}"
        );
    }
    let refused = common::rewrite_hyperwm_lua(&common::hyperwm_config_text(), None);
    assert_eq!(
        refused, control,
        "only the control's entry of hyperwm.lua is refused"
    );
    // What HyperWM can be asked about shows the entries.
    let binds = hyperctl_json(&["binds"]);
    assert!(
        binds.as_array().is_some_and(|binds| binds
            .iter()
            .any(|bind| bind["key"] == "F12" && bind["modmask"] == 64)),
        "the bind of the binds list: {binds}"
    );
    let animations = hyperctl(&["animations"]);
    assert!(
        animations
            .contains("name: rigcurve\n\t\tX0: 0.25\n\t\tY0: 0.10\n\t\tX1: 0.25\n\t\tY1: 1.00"),
        "the curve of the curves list: {animations}"
    );
    assert!(
        animations.contains("name: windows\n\t\toverridden: 1\n\t\tbezier: rigcurve\n\t\tenabled: 1\n\t\tspeed: 7.00"),
        "the node of the animations list: {animations}"
    );
    let workspace_rules = hyperctl_json(&["workspacerules"]);
    assert!(
        workspace_rules.as_array().is_some_and(|rules| rules
            .iter()
            .any(|rule| rule["workspaceString"] == "7" && rule["persistent"] == true)),
        "the rule of the workspace rules list: {workspace_rules}"
    );
    // The window rule acts on a window that matches it: it floats (a tiled window of the rig's would not).
    let _window = FixtureWindow::open("rig-list-class");
    assert!(
        wait_for(Duration::from_secs(20), || client_of("rig-list-class")
            .is_some_and(|client| client["floating"] == true)),
        "a window of the matched class floats: {:?}",
        client_of("rig-list-class")
    );
}

/// One option of each value type of HyperWM's options in hyperwm.lua: the option's key, the value as Lua code, the
/// nested HyperWM's option, and what `hyperctl -j getoption` answers by HyperWM's own formats (integers, floats,
/// strings, a vec2 as two numbers, a gap as "top right bottom left", a weight as its number, a gradient as its colours
/// in hexadecimal and its angle in degrees).
struct TypedOption {
    kind: &'static str,
    key: &'static str,
    lua: &'static str,
    option: &'static str,
    /// `None` for a type `hyperctl getoption` cannot print (it answers "invalid type" for a font weight): the evidence
    /// is then that `hyperctl configerrors` names no error of the key after HyperWM's reload.
    holds: Option<fn(&Value) -> bool>,
}

/// The answer's value: the one field that is neither the option's name nor whether the user set it.
fn option_value(answer: &Value) -> Option<&Value> {
    answer
        .as_object()?
        .iter()
        .find(|(name, _)| !matches!(name.as_str(), "option" | "set"))
        .map(|(_, value)| value)
}

/// Whether a gradient's text names these colours (hexadecimal, either case, with or without `0x`) and this angle.
fn gradient_is(value: &Value, colors: &[&str], angle: &str) -> bool {
    let text = value.as_str().unwrap_or_default().to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    colors.iter().all(|color| {
        words
            .iter()
            .any(|word| word.trim_start_matches("0x") == *color)
    }) && words.last() == Some(&angle)
}

const TYPED_OPTIONS: [TypedOption; 10] = [
    TypedOption {
        kind: "bool",
        key: "general.resize_on_border",
        lua: "true",
        option: "general:resize_on_border",
        holds: Some(|value| value == &Value::Bool(true)),
    },
    TypedOption {
        kind: "int",
        key: "general.border_size",
        lua: "7",
        option: "general:border_size",
        holds: Some(|value| value.as_i64() == Some(7)),
    },
    TypedOption {
        kind: "float",
        key: "decoration.active_opacity",
        lua: "0.75",
        option: "decoration:active_opacity",
        holds: Some(|value| {
            value
                .as_f64()
                .is_some_and(|number| (number - 0.75).abs() < 1e-6)
        }),
    },
    TypedOption {
        kind: "string",
        key: "misc.swallow_regex",
        lua: r#""^rigterm$""#,
        option: "misc:swallow_regex",
        holds: Some(|value| value.as_str() == Some("^rigterm$")),
    },
    // HyperWM's own map of this option: directional 0, current 1.
    TypedOption {
        kind: "enum",
        key: "dwindle.split_bias",
        lua: r#""current""#,
        option: "dwindle:split_bias",
        holds: Some(|value| value.as_i64() == Some(1)),
    },
    // 0xFF112233 (as `getoption` answers a colour: an integer).
    TypedOption {
        kind: "colour",
        key: "misc.background_color",
        lua: r#""rgba(112233ff)""#,
        option: "misc:background_color",
        holds: Some(|value| value.as_i64() == Some(0xFF11_2233)),
    },
    TypedOption {
        kind: "gradient",
        key: "general.col.active_border",
        lua: r#""rgba(112233ff) rgba(445566ff) 45deg""#,
        option: "general:col.active_border",
        holds: Some(|value| gradient_is(value, &["ff112233", "ff445566"], "45deg")),
    },
    TypedOption {
        kind: "vec2",
        key: "decoration.shadow.offset",
        lua: "{ 3.0, 4.0 }",
        option: "decoration:shadow:offset",
        holds: Some(|value| {
            value
                .as_array()
                .is_some_and(|pair| pair.iter().filter_map(Value::as_f64).eq([3.0, 4.0]))
        }),
    },
    TypedOption {
        kind: "css gap",
        key: "general.gaps_in",
        lua: "{ 3, 4, 5, 6 }",
        option: "general:gaps_in",
        holds: Some(|value| value.as_str() == Some("3 4 5 6")),
    },
    TypedOption {
        kind: "font weight",
        key: "group.groupbar.font_weight_active",
        lua: "700",
        option: "group:groupbar:font_weight_active",
        holds: None,
    },
];

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_desktop -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn every_value_type_of_the_applied_options_reaches_hyperwm() {
    let dir = common::test_dir("rig-settings-types");
    let _shell = common::start_shell_in(
        &dir,
        &[
            ("HYPER_SHELL_MODULES", "Settings"),
            ("HYPER_SHELL_DEV", "1"),
        ],
        Duration::from_secs(30),
    );
    for option in &TYPED_OPTIONS {
        let Some(holds) = option.holds else {
            // Not printable by `hyperctl getoption`: the evidence is that `hyperctl configerrors` names no error of
            // the written line after HyperWM's reload.
            let refused = common::set_hyperwm_option_refusals(option.key, option.lua);
            assert!(
                refused.is_empty(),
                "{}: HyperWM took {} = {}: {refused:?}",
                option.kind,
                option.key,
                option.lua
            );
            continue;
        };
        // The nested HyperWM knows the option and does not hold the value yet.
        let ask = || hyperctl_json(&["getoption", option.option]);
        assert!(
            option_value(&ask()).is_some(),
            "{}: HyperWM knows {}: {}",
            option.kind,
            option.option,
            ask()
        );
        assert!(
            !option_value(&ask()).is_some_and(holds),
            "{}: {} does not hold the value before the test: {}",
            option.kind,
            option.option,
            ask()
        );
        common::set_hyperwm_option(option.key, option.lua);
        assert!(
            wait_for(Duration::from_secs(10), || option_value(&ask())
                .is_some_and(holds)),
            "{}: HyperWM holds {} after {} = {} is written: {}",
            option.kind,
            option.option,
            option.key,
            option.lua,
            ask()
        );
    }
}
