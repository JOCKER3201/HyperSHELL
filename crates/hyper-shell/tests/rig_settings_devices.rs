// hyper-shell, no QML counterpart: the rig test of the device pages of HyperDE's settings (docs/SETTINGS.md section
// 13.3): Displays, Night Light, Keyboard shortcuts, Keyboard, Mouse and touchpad, Accessibility and Power. The shell
// starts with the Settings module over the rig's private bus and the test's settings files, each page opens through
// the shell's IPC (`settings open`), a screenshot of every page is taken under the test's directory in `target/`, and
// at least one row per section is operated with `hypertk-pointer` (and `hypertk-keyboard` for typing) while the effect
// is read back: `hyperctl getoption` for compositor options, `hyperctl -j monitors` for the outputs, `hyperctl -j
// configsources` for what hyperwm.lua stores (options and monitor rules), the test's hyper-shell.lua and state file
// for the shell's keys, and the call log of fake UPower and power-profiles-daemon services on the rig's bus. `display_modes` changes the mode (resolution, refresh
// rate) of real outputs and holds the Identify button; `output_variable_refresh_rate` shows what a display that cannot
// do variable refresh rate looks like (the rig's cannot); the checks that wait on the nested HyperWM ask again for a
// reply that is no JSON (it does not answer while it changes a mode or a colour format), a click the window did not
// see is repeated while its effect is not there, and a call of the shell's IPC that gets no answer within the client's
// wait is made again for up to a minute, with what the shell's main thread was doing (`/proc`, and `gdb`'s stacks when
// `HYPERTK_TEST_STACKS` is set) printed.
//
// Run (every shell start makes a rig of its own, inside the test process): cargo test --offline -p hyper-shell
// --test rig_settings_devices -- --ignored --test-threads=1, with `HYPERTK_RIG_HYPERCTL` set, the helper programs as
// `HYPERTK_POINTER` and `HYPERTK_KEYBOARD`, and `HYPERTK_TEST_REAL_GPU=1` for the GPU.
//
// Owner: settings-devices.

mod common;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hypertk::gvariant::Variant;
use hypertk_dbus::testing::PrivateBus;
use serde_json::Value;
use zbus::zvariant::{OwnedObjectPath, Value as ZValue};

/// The shell's keys the test reads and writes, by their former dconf ids (`/org/hyperde/shell/…`), which the settings'
/// rows keep.
fn shell_key(rest: &str) -> String {
    format!("/org/hyperde/shell/{rest}")
}

/// GNOME's keys.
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

/// `hyperctl ARGS` in the running shell's rig: its stdout.
fn hyperctl(args: &[&str]) -> String {
    common::hyperctl(args)
}

/// `hyperctl -j ARGS` parsed. The nested HyperWM is busy while it changes a mode, a scale or a colour format (and
/// while the machine is under load), and then does not answer within hyperctl's own time ("HyperWM IPC didn't respond
/// in time"): a reply that is no JSON is asked for again, for up to ten seconds, before it counts as null.
fn hyperctl_json(args: &[&str]) -> Value {
    let mut full = vec!["-j"];
    full.extend(args);
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(value) = serde_json::from_str(&hyperctl(&full)) {
            return value;
        }
        if Instant::now() >= end {
            return Value::Null;
        }
        sleep(Duration::from_millis(250));
    }
}

/// The monitors as `hyperctl -j monitors` lists them (enabled ones), asked again like [`hyperctl_json`].
fn monitors() -> Vec<Value> {
    hyperctl_json(&["monitors"])
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// HyperWM's value of an option: its JSON member (`int`, `float`, `bool` or `str`).
fn option(name: &str) -> Value {
    let reply = hyperctl_json(&["getoption", name]);
    for member in ["int", "float", "bool", "str"] {
        if let Some(value) = reply.get(member) {
            return value.clone();
        }
    }
    Value::Null
}

/// Waits until HyperWM's option is this value (numbers compare as numbers).
fn wait_for_option(name: &str, expected: &Value) -> bool {
    wait_for(Duration::from_secs(8), || {
        let now = option(name);
        match (now.as_f64(), expected.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-6,
            _ => now == *expected,
        }
    })
}

/// A monitor of `hyperctl -j monitors all` by name.
fn monitor(name: &str) -> Value {
    hyperctl_json(&["monitors", "all"])
        .as_array()
        .and_then(|all| all.iter().find(|monitor| monitor["name"] == name))
        .cloned()
        .unwrap_or(Value::Null)
}

/// The index of an output in `monitors all` (the order of the cards on the page).
fn monitor_index(name: &str) -> usize {
    hyperctl_json(&["monitors", "all"])
        .as_array()
        .and_then(|all| all.iter().position(|monitor| monitor["name"] == name))
        .unwrap_or_else(|| panic!("no monitor {name}"))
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

    fn right_end(self) -> (f64, f64) {
        (self.x + self.width - 1.0, self.y + self.height / 2.0)
    }
}

/// The monitor `name`'s position and logical size in the layout.
fn monitor_box(name: &str) -> (f64, f64, f64, f64) {
    let monitor = monitors()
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

/// The settings window's client (`hyperctl -j clients`: class `hyper-settings`): where it is, and on which output.
fn window() -> Option<(f64, f64, String)> {
    let clients = hyperctl_json(&["clients"]);
    let client = clients
        .as_array()?
        .iter()
        .find(|client| client["class"] == "hyper-settings")?;
    let at = client["at"].as_array()?;
    let monitor = client["monitor"].as_i64()?;
    let name = monitors()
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

/// The row `id` of the layout report.
fn report_row(id: &str) -> Option<Value> {
    layout()["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == id || row["key"] == id)
        .cloned()
}

/// A part of a row, as a rectangle.
fn part(id: &str, name: &str) -> Option<Rect> {
    Rect::of(&report_row(id)?["parts"][name])
}

/// The last request of the compositor's history (the layout report's `compositor`) that starts with `prefix`: the
/// request as sent and HyperWM's answer.
fn compositor_answer(prefix: &str) -> Option<(String, String)> {
    layout()["compositor"]
        .as_array()?
        .iter()
        .rev()
        .find(|entry| {
            entry["request"]
                .as_str()
                .is_some_and(|request| request.starts_with(prefix))
        })
        .map(|entry| {
            (
                entry["request"].as_str().unwrap_or_default().to_owned(),
                entry["answer"].as_str().unwrap_or_default().to_owned(),
            )
        })
}

/// The outputs that show the settings' identify overlay (`hyperctl -j layers`).
fn identify_overlays() -> Vec<String> {
    let mut shown = Vec::new();
    let layers = hyperctl_json(&["layers"]);
    for (output, monitor) in layers.as_object().into_iter().flatten() {
        for surfaces in monitor["levels"]
            .as_object()
            .into_iter()
            .flat_map(|l| l.values())
        {
            for surface in surfaces.as_array().into_iter().flatten() {
                if surface["namespace"] == "hyper-shell:monitor-identify" {
                    shown.push(output.clone());
                }
            }
        }
    }
    shown
}

/// Makes sure the report has the row: the report lists the rows inside the window only, and opening a row's id
/// scrolls it into view.
fn ensure_row(id: &str) {
    if report_row(id).is_none() {
        let _ = settings("open", &[id]);
        let _ = wait_for(Duration::from_secs(5), || report_row(id).is_some());
        sleep(Duration::from_millis(700));
    }
}

/// Waits until the row has the part.
fn wait_for_part(id: &str, name: &str) -> bool {
    ensure_row(id);
    wait_for(Duration::from_secs(8), || part(id, name).is_some())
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

/// A window-local point as a point of its output.
fn on_output(point: (f64, f64)) -> (String, f64, f64) {
    let (window_x, window_y, output) = window().expect("the settings window is open");
    let (output_x, output_y, _, _) = monitor_box(&output);
    (
        output,
        (window_x - output_x + point.0).round(),
        (window_y - output_y + point.1).round(),
    )
}

/// A click at a window-local point of the settings window.
fn click_in_window(point: (f64, f64)) {
    // A move to where the pointer already is sends no motion, and a click needs a surface under the pointer: every
    // click lands a pixel from the last one.
    thread_local! {
        static CLICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    let nudge = CLICKS.with(|clicks| {
        clicks.set(clicks.get() + 1);
        f64::from(clicks.get() % 2)
    });
    let (output, x, y) = on_output((point.0 - nudge, point.1));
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

/// A drag between two window-local points.
fn drag_in_window(from: (f64, f64), to: (f64, f64)) {
    let (output, from_x, from_y) = on_output(from);
    let (_, to_x, to_y) = on_output(to);
    pointer(
        &output,
        &[
            "drag".to_owned(),
            from_x.to_string(),
            from_y.to_string(),
            to_x.to_string(),
            to_y.to_string(),
            "600".to_owned(),
        ],
    );
}

/// The rectangle of a row, or of one of its parts.
fn target_rect(id: &str, part_name: Option<&str>) -> Option<Rect> {
    let row = report_row(id)?;
    match part_name {
        Some(name) => Rect::of(&row["parts"][name]),
        None => Rect::of(&row["rect"]),
    }
}

/// Scrolls the page with the wheel over its content until the row (or its part) is inside the window; the report's
/// rectangles are window-local, the page is taller than the window.
fn reveal(id: &str, part_name: Option<&str>) {
    ensure_row(id);
    let height = layout()["height"].as_f64().unwrap_or(600.0);
    // The wheel's sign is the pointer helper's: found by watching which way the page moves.
    let mut sign = 1;
    for attempt in 0..80 {
        // A row scrolled out of the window is not in the report: opening its id brings it back.
        let Some(rect) = target_rect(id, part_name) else {
            let _ = settings("open", &[id]);
            sleep(Duration::from_millis(900));
            continue;
        };
        if rect.y >= 50.0 && rect.y + rect.height <= height - 20.0 {
            return;
        }
        let down = rect.y + rect.height > height - 20.0;
        // A move to where the pointer already is sends no motion, and the wheel needs a surface under it: each try
        // is a few pixels from the last.
        let (output, x, y) = on_output((382.0 + f64::from(attempt % 3) * 7.0, 320.0));
        pointer(
            &output,
            &[
                "move".to_owned(),
                x.to_string(),
                y.to_string(),
                "scroll".to_owned(),
                (if down { 3 * sign } else { -3 * sign }).to_string(),
            ],
        );
        sleep(Duration::from_millis(500));
        if let Some(after) = target_rect(id, part_name)
            && ((down && after.y > rect.y) || (!down && after.y < rect.y))
        {
            sign = -sign;
        }
    }
    panic!(
        "{id} {part_name:?} could not be scrolled into the window: {}",
        layout()
    );
}

/// A click on the row `id` (its middle, or the part `part` of its control).
fn click_row(id: &str, part_name: Option<&str>) {
    reveal(id, part_name);
    let rect = target_rect(id, part_name).unwrap_or_else(|| panic!("{id} has a rectangle"));
    click_in_window(rect.centre());
}

/// A click at the right end of a row's part (a slider's track).
fn click_right_end(id: &str, part_name: &str) {
    reveal(id, Some(part_name));
    let rect = part(id, part_name).unwrap_or_else(|| panic!("{id} has a part {part_name}"));
    click_in_window(rect.right_end());
}

/// Clicks the right end of a row's part until `took_effect` holds, as [`click_until`] does for the middle.
fn click_right_end_until(id: &str, part_name: &str, took_effect: impl Fn() -> bool) {
    for _ in 0..3 {
        click_right_end(id, part_name);
        if wait_for(Duration::from_secs(6), &took_effect) {
            return;
        }
    }
    panic!(
        "a click on the end of {id} {part_name:?} changed nothing: {}",
        layout()
    );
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

/// Types text and keys into the focused client with `hypertk-keyboard`.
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

/// What the test's settings files hold for a shell key (by its former dconf id), evaluated afresh; `None` while no
/// file sets it.
fn setting(shell: &common::RunningShell, path: &str) -> Option<Variant> {
    common::shell_setting(&shell.dir, path)
}

/// The value hyperwm.lua stores for a compositor option (the row's id, `input.repeat_delay`), `None` while the file
/// does not set it.
fn stored(key: &str) -> Option<Value> {
    common::hyperwm_stored_option(key)
}

/// Waits until hyperwm.lua stores a value of the compositor option `key` that `check` accepts.
fn wait_for_stored(key: &str, check: impl Fn(Option<Value>) -> bool) -> bool {
    wait_for(Duration::from_secs(8), || check(stored(key)))
}

/// Waits until hyperwm.lua stores a text of the compositor option `key` that contains `text`.
fn wait_for_stored_text(key: &str, text: &str) -> bool {
    wait_for_stored(key, |value| {
        value.is_some_and(|value| value.as_str().is_some_and(|stored| stored.contains(text)))
    })
}

/// Waits until the key holds a value.
fn wait_for_key(
    shell: &common::RunningShell,
    path: &str,
    check: impl Fn(Option<Variant>) -> bool,
) -> bool {
    wait_for(Duration::from_secs(8), || check(setting(shell, path)))
}

/// The fields of an output's monitor rule as hyperwm.lua stores it (`hyperctl -j configsources`: the file's entries
/// for one output merged field by field; the rig's own entry first, a test's or the settings' later ones over it), as
/// JSON text ('' without one).
fn stored_rule(output: &str) -> String {
    stored_rule_fields(output).map_or_else(String::new, |fields| fields.to_string())
}

/// [`stored_rule`]'s fields as JSON.
fn stored_rule_fields(output: &str) -> Option<Value> {
    common::hyperwm_list_entries("monitors")
        .into_iter()
        .rfind(|entry| entry["fields"]["output"] == output)
        .map(|entry| entry["fields"].clone())
}

/// Every monitor rule hyperwm.lua stores, as JSON text.
fn stored_rules() -> String {
    Value::Array(
        common::hyperwm_list_entries("monitors")
            .into_iter()
            .map(|entry| entry["fields"].clone())
            .collect(),
    )
    .to_string()
}

/// Waits until a monitor rule of hyperwm.lua for `output` has fields that `check` accepts.
fn wait_for_rule(output: &str, check: impl Fn(&Value) -> bool) -> bool {
    wait_for(Duration::from_secs(8), || {
        stored_rule_fields(output).is_some_and(|fields| check(&fields))
    })
}

/// Whether the settings application's compositor history has a request starting with `prefix` that HyperWM answered
/// "ok" (the layout report's `compositor`, `HYPER_SHELL_DEV=1`).
fn answered_starting(prefix: &str) -> bool {
    wait_for(Duration::from_secs(5), || {
        layout()["compositor"].as_array().is_some_and(|history| {
            history.iter().any(|entry| {
                entry["request"]
                    .as_str()
                    .is_some_and(|request| request.starts_with(prefix))
                    && entry["answer"] == "ok"
            })
        })
    })
}

/// Waits until the shell key's GVariant text contains `text`.
fn wait_for_text(shell: &common::RunningShell, path: &str, text: &str) -> bool {
    wait_for_key(shell, path, |value| {
        value.is_some_and(|value| value.print(false).contains(text))
    })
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

/// Opens a category's hub through the IPC and waits until the window lists its pages.
fn open_hub(category: &str) {
    assert_eq!(settings("open", &[category]), "", "open {category}");
    assert!(
        wait_for(Duration::from_secs(10), || window().is_some()
            && layout()["page"] == category
            && layout()["hub"]
                .as_array()
                .is_some_and(|hub| !hub.is_empty())),
        "the window lists the pages of {category}: {}",
        layout()
    );
    sleep(Duration::from_millis(700));
}

/// Whether the report's overlay is this kind.
fn overlay_is(kind: &str) -> bool {
    layout()["overlay"] == kind
}

/// Whether a dialog is open that has a button with this label.
fn dialog_has(label: &str) -> bool {
    layout()["dialog_buttons"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|button| {
            ["label", "title", "text"]
                .iter()
                .any(|name| button[*name] == label)
        })
}

/// Picks an entry of a dropdown: opens its menu through the part (the core's own dropdowns have none: a tap on the row
/// opens them), clicks the entry.
fn pick(id: &str, part_name: &str, label: &str) {
    ensure_row(id);
    let part_name = part(id, part_name).map(|_| part_name);
    // A click the window did not see (it was busy drawing the page that had just changed) leaves the menu closed, and
    // opening a closed menu again is harmless.
    let mut opened = false;
    for _ in 0..3 {
        click_row(id, part_name);
        if wait_for(Duration::from_secs(5), || overlay_is("menu")) {
            opened = true;
            break;
        }
    }
    assert!(opened, "the menu of {id} opens: {}", layout());
    click_entry(label);
}

/// Clicks a row's part until `took_effect` holds: a click the window did not see is clicked again, but only while the
/// change the click makes is not there (a switch clicked twice would be off again).
fn click_until(id: &str, part_name: Option<&str>, took_effect: impl Fn() -> bool) {
    for _ in 0..3 {
        click_row(id, part_name);
        if wait_for(Duration::from_secs(6), &took_effect) {
            return;
        }
    }
    panic!(
        "a click on {id} {part_name:?} changed nothing: {}",
        layout()
    );
}

/// Asks "Keep these display settings?" to keep (`keep`) or revert.
fn answer_confirmation(keep: bool) {
    assert!(
        wait_for(Duration::from_secs(8), || overlay_is("dialog")
            && dialog_has("Keep")
            && dialog_has("Revert")),
        "the display change asks first: {}",
        layout()
    );
    click_entry(if keep { "Keep" } else { "Revert" });
    assert!(wait_for(Duration::from_secs(5), || overlay_is("none")));
}

/// The calls a fake service received.
type Log = Arc<Mutex<Vec<String>>>;

/// A fake UPower with a discharging battery at 57 % (the display device only), written from UPower's interface
/// description.
struct FakeDevice {
    /// `ChargeThresholdEnabled`, written by `EnableChargeThreshold`.
    limited: Arc<Mutex<bool>>,
    log: Log,
}

#[zbus::interface(name = "org.freedesktop.UPower.Device")]
impl FakeDevice {
    #[zbus(property)]
    fn capacity(&self) -> f64 {
        91.0
    }
    #[zbus(property)]
    fn charge_threshold_supported(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn charge_threshold_enabled(&self) -> bool {
        *self.limited.lock().unwrap()
    }
    #[zbus(property)]
    fn charge_end_threshold(&self) -> u32 {
        80
    }
    #[zbus(name = "EnableChargeThreshold")]
    async fn enable_charge_threshold(
        &self,
        enable: bool,
        #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.log
            .lock()
            .unwrap()
            .push(format!("EnableChargeThreshold({enable})"));
        *self.limited.lock().unwrap() = enable;
        self.charge_threshold_enabled_changed(&emitter).await?;
        Ok(())
    }

    #[zbus(property)]
    fn native_path(&self) -> String {
        "BAT0".to_owned()
    }
    #[zbus(property, name = "Type")]
    fn kind(&self) -> u32 {
        2
    }
    #[zbus(property)]
    fn state(&self) -> u32 {
        2
    }
    #[zbus(property)]
    fn percentage(&self) -> f64 {
        57.0
    }
    #[zbus(property)]
    fn time_to_empty(&self) -> i64 {
        4320
    }
    #[zbus(property)]
    fn time_to_full(&self) -> i64 {
        0
    }
    #[zbus(property)]
    fn icon_name(&self) -> String {
        "battery-good-symbolic".to_owned()
    }
    #[zbus(property)]
    fn is_present(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn is_rechargeable(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn power_supply(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn energy(&self) -> f64 {
        28.5
    }
    #[zbus(property)]
    fn energy_full(&self) -> f64 {
        50.0
    }
    #[zbus(property)]
    fn energy_rate(&self) -> f64 {
        12.25
    }
    #[zbus(property)]
    fn warning_level(&self) -> u32 {
        1
    }
    #[zbus(property)]
    fn vendor(&self) -> String {
        "Acme".to_owned()
    }
    #[zbus(property)]
    fn model(&self) -> String {
        "B-1".to_owned()
    }
}

const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
/// The battery's own object, as UPower names it.
const BATTERY_DEVICE: &str = "/org/freedesktop/UPower/devices/battery_BAT0";

struct FakeDaemon;

#[zbus::interface(name = "org.freedesktop.UPower")]
impl FakeDaemon {
    #[zbus(name = "EnumerateDevices")]
    fn enumerate_devices(&self) -> Vec<OwnedObjectPath> {
        vec![OwnedObjectPath::try_from(BATTERY_DEVICE).unwrap()]
    }

    #[zbus(name = "GetDisplayDevice")]
    fn get_display_device(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(DISPLAY_DEVICE).unwrap()
    }

    #[zbus(property)]
    fn on_battery(&self) -> bool {
        true
    }
}

/// A fake power-profiles-daemon, written from its documented interface.
struct FakeProfiles {
    active: Arc<Mutex<String>>,
    log: Log,
}

#[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
impl FakeProfiles {
    #[zbus(property)]
    fn active_profile(&self) -> String {
        self.active.lock().unwrap().clone()
    }

    #[zbus(property)]
    fn set_active_profile(&mut self, value: String) {
        self.log
            .lock()
            .unwrap()
            .push(format!("ActiveProfile={value}"));
        *self.active.lock().unwrap() = value;
    }

    #[zbus(property)]
    fn profiles(&self) -> Vec<HashMap<String, ZValue<'static>>> {
        ["power-saver", "balanced", "performance"]
            .into_iter()
            .map(|profile| {
                HashMap::from([
                    ("Profile".to_owned(), ZValue::from(profile.to_owned())),
                    ("Driver".to_owned(), ZValue::from("placeholder".to_owned())),
                ])
            })
            .collect()
    }

    #[zbus(property)]
    fn performance_degraded(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn actions(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The fakes on a private bus of the test, which the shell (and so the settings application it starts) is given as its
/// system bus: UPower and power-profiles-daemon. The rig, and with it the rig's own bus, exists only once the shell
/// starts, and the application may read UPower as soon as it opens. The bus and the connections stay until the value
/// is dropped.
struct PowerFakes {
    _upower: zbus::blocking::Connection,
    _profiles: zbus::blocking::Connection,
    bus: PrivateBus,
    log: Log,
}

fn power_fakes() -> PowerFakes {
    let bus = PrivateBus::start("rigpow").expect("dbus-daemon for the power fakes");
    let address = bus.address().to_owned();
    let log: Log = Arc::default();
    let limited = Arc::new(Mutex::new(false));
    let device = || FakeDevice {
        limited: limited.clone(),
        log: log.clone(),
    };
    let upower = zbus::blocking::connection::Builder::address(address.as_str())
        .unwrap()
        .serve_at("/org/freedesktop/UPower", FakeDaemon)
        .unwrap()
        .serve_at(DISPLAY_DEVICE, device())
        .unwrap()
        .serve_at(BATTERY_DEVICE, device())
        .unwrap()
        .name("org.freedesktop.UPower")
        .unwrap()
        .build()
        .expect("the fake UPower");
    let profiles = zbus::blocking::connection::Builder::address(address.as_str())
        .unwrap()
        .serve_at(
            "/org/freedesktop/UPower/PowerProfiles",
            FakeProfiles {
                active: Arc::new(Mutex::new("balanced".to_owned())),
                log: log.clone(),
            },
        )
        .unwrap()
        .name("org.freedesktop.UPower.PowerProfiles")
        .unwrap()
        .build()
        .expect("the fake power-profiles-daemon");
    PowerFakes {
        _upower: upower,
        _profiles: profiles,
        bus,
        log,
    }
}

/// The shell with only the Settings module, over the test's settings files.
fn start(dir: &Path) -> common::RunningShell {
    start_with_env(dir, &[])
}

/// [`start`] with `more` variables in the shell's (and so the settings application's) environment.
fn start_with_env(dir: &Path, more: &[(&str, &str)]) -> common::RunningShell {
    let mut env = vec![
        ("HYPER_SHELL_MODULES", "Settings"),
        ("HYPER_SHELL_DEV", "1"),
    ];
    env.extend_from_slice(more);
    common::start_shell_in(dir, &env, Duration::from_secs(30))
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_devices -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn displays_and_night_light() {
    let dir = common::test_dir("rig-settings-devices-displays");
    let shell = start(&dir);

    // The categories list their pages on their hubs.
    open_hub("displays");
    let hub: Vec<String> = layout()["hub"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
        .collect();
    assert!(hub.contains(&"displays/screens".to_owned()), "{hub:?}");
    assert!(hub.contains(&"displays/night-light".to_owned()), "{hub:?}");
    shoot(&dir, "displays");

    open("displays/screens");
    shoot(&dir, "displays/screens");
    let first = monitor_index("HTK-1");
    let second = monitor_index("HTK-2");
    let outputs = "displays/outputs";
    for name in [
        "arrangement",
        "monitor0",
        &format!("scale{first}"),
        &format!("orientation{first}"),
        &format!("use{second}"),
    ] {
        assert!(
            wait_for_part(outputs, name),
            "the outputs row has {name}: {}",
            layout()
        );
    }

    // The cards below the arrangement, for the side-by-side look at DMS's output cards (docs/SETTINGS.md 5.5).
    reveal(outputs, Some(&format!("scale{first}")));
    shoot(&dir, "displays/screens-card");
    reveal(outputs, Some(&format!("vrr{first}")));
    shoot(&dir, "displays/screens-card-lower");

    // Scale: asks to keep, keeps; HyperWM and the stored rule follow.
    pick(outputs, &format!("scale{first}"), "125 %");
    answer_confirmation(true);
    assert!(
        wait_for(Duration::from_secs(20), || (monitor("HTK-1")["scale"]
            .as_f64()
            .unwrap_or(0.0)
            - 1.25)
            .abs()
            < 1e-3),
        "HTK-1 is scaled to 125 %: {}",
        monitor("HTK-1")
    );
    assert!(
        wait_for_rule("HTK-1", |fields| fields["scale"]
            .as_str()
            .is_some_and(|scale| scale.parse::<f64>() == Ok(1.25))),
        "the rule is stored: {}",
        stored_rule("HTK-1")
    );
    shoot(&dir, "displays/screens-scaled");

    // Orientation: reverted when the user says so.
    pick(outputs, &format!("orientation{first}"), "Portrait right");
    assert!(
        wait_for(Duration::from_secs(20), || monitor("HTK-1")["transform"]
            == 1),
        "the output turns first: {}",
        monitor("HTK-1")
    );
    answer_confirmation(false);
    assert!(
        wait_for(Duration::from_secs(20), || monitor("HTK-1")["transform"]
            == 0),
        "Revert turns it back: {}",
        monitor("HTK-1")
    );
    assert!(
        wait_for_rule("HTK-1", |fields| fields["transform"].is_null()
            || fields["transform"] == 0),
        "the stored rule is back too: {}",
        stored_rule("HTK-1")
    );

    // Not answering reverts after 15 seconds.
    pick(outputs, &format!("scale{first}"), "200 %");
    assert!(wait_for(Duration::from_secs(20), || overlay_is("dialog")));
    assert!(
        wait_for(Duration::from_secs(24), || overlay_is("none")),
        "the countdown ends the question: {}",
        layout()
    );
    assert!(
        wait_for(Duration::from_secs(20), || (monitor("HTK-1")["scale"]
            .as_f64()
            .unwrap_or(0.0)
            - 1.25)
            .abs()
            < 1e-3),
        "the countdown reverts the scale: {}",
        monitor("HTK-1")
    );

    // Ten bits per colour needs no question. The click is made until the rule that says so is stored; the nested
    // HyperWM then takes its time to change the format of the output (it does not answer meanwhile).
    click_until(outputs, Some(&format!("tenbit{first}")), || {
        stored_rule_fields("HTK-1").is_some_and(|fields| fields["bitdepth"] == 10)
    });
    assert!(
        wait_for(Duration::from_secs(30), || {
            monitor("HTK-1")["currentFormat"]
                .as_str()
                .is_some_and(|format| format.contains("2101010"))
        }),
        "ten bits: {}",
        monitor("HTK-1")
    );
    assert!(!overlay_is("dialog"), "no question for ten bits");

    // Arrangement: HTK-2 dragged under HTK-1 snaps to its edges.
    reveal(outputs, Some("arrangement"));
    let (rect0, rect1) = (
        part(outputs, "monitor0").expect("the first rectangle"),
        part(outputs, "monitor1").expect("the second rectangle"),
    );
    let (from, to) = (
        rect1.centre(),
        (
            rect1.centre().0 + (rect0.x - rect1.x),
            rect1.centre().1 + (rect0.y + rect0.height - rect1.y) + 2.0,
        ),
    );
    drag_in_window(from, to);
    answer_confirmation(true);
    let first_box = monitor_box("HTK-1");
    assert!(
        wait_for(Duration::from_secs(20), || {
            let moved = monitor("HTK-2");
            moved["x"].as_i64() == Some(first_box.0 as i64)
                && moved["y"].as_i64() == Some((first_box.1 + first_box.3) as i64)
        }),
        "HTK-2 sits under HTK-1: {} / {:?}",
        monitor("HTK-2"),
        first_box
    );

    // Turning an output off and on again.
    click_row(outputs, Some(&format!("use{second}")));
    answer_confirmation(true);
    assert!(wait_for(
        Duration::from_secs(20),
        || monitor("HTK-2")["disabled"] == true
    ));
    click_row(outputs, Some(&format!("use{second}")));
    answer_confirmation(true);
    assert!(wait_for(
        Duration::from_secs(20),
        || monitor("HTK-2")["disabled"] == false
    ));

    // The default variable refresh rate is a compositor option.
    pick("misc.vrr", "dropdown", "On");
    assert!(
        wait_for_option("misc:vrr", &Value::from(1)),
        "{}",
        hyperctl(&["getoption", "misc:vrr"])
    );
    assert!(
        wait_for_stored("misc.vrr", |value| value
            .is_some_and(|value| value == "on" || value == 1)),
        "hyperwm.lua stores misc.vrr: {:?}",
        stored("misc.vrr")
    );

    // The diagonal of a screen: a key of the shell.
    open("displays/screens");
    assert!(
        wait_for_part("displays/screen-size", "increment0"),
        "{}",
        layout()
    );
    click_row("displays/screen-size", Some("increment0"));
    assert!(
        wait_for_text(&shell, &shell_key("displays"), "diagonal"),
        "the diagonal of the first output is stored"
    );
    // A tenth of an inch is a legal diagonal and makes the shell's density absurd: back to the display's own size.
    common::reset_shell_setting(&shell.dir, &shell_key("displays"));
    assert!(
        wait_for(Duration::from_secs(10), || layout()["dp"]
            .as_f64()
            .is_some_and(|dp| dp < 5.0)),
        "the window follows the shell's density back: {}",
        layout()
    );
    sleep(Duration::from_millis(900));

    // Night Light.
    open("displays/night-light");
    shoot(&dir, "displays/night-light");
    let on = shell_key("night-light");
    click_row(&on, None);
    assert!(wait_for_key(&shell, &on, |value| value
        .and_then(|v| v.as_bool())
        == Some(true)));
    let temperature = shell_key("night-light-temperature");
    click_right_end(&temperature, "track");
    assert!(wait_for_key(&shell, &temperature, |value| value
        .and_then(|value| value.as_u64())
        == Some(6000)));
    // The custom schedule shows its times.
    let schedule = shell_key("night-light-schedule");
    assert!(report_row(&shell_key("night-light-start")).is_none());
    click_row(&schedule, Some("segment1"));
    assert!(wait_for_key(&shell, &schedule, |value| value
        .is_some_and(|value| value.as_str() == Some("custom"))));
    assert!(
        wait_for(Duration::from_secs(5), || report_row(&shell_key(
            "night-light-start"
        ))
        .is_some()),
        "the times show: {}",
        layout()
    );
    shoot(&dir, "displays/night-light-custom");

    // The size of the interface (last: it scales this window too).
    open("displays/screens");
    let size = shell_key("display-size");
    click_right_end_until(&size, "track", || {
        setting(&shell, &size).and_then(|value| value.as_f64()) == Some(2.0)
    });
}

/// Resolution and Refresh rate move a real output's mode: the headless outputs of the rig offer one mode each, so the
/// test makes the running modes differ from the offered ones first (a custom mode, as a virtual output has), and the
/// page then lists the offered mode beside the running one.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_devices -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn display_modes() {
    // The shell first: its start makes the rig, whose hyperwm.lua the rule below goes to (the page reads the outputs
    // when it opens).
    let dir = common::test_dir("rig-settings-devices-modes");
    let _shell = start(&dir);
    // HTK-2 offers 1920 x 1080 at 60 Hz and runs it at 50 Hz.
    let second_before = monitor("HTK-2");
    let (x, y) = (
        second_before["x"].as_i64().unwrap_or(0),
        second_before["y"].as_i64().unwrap_or(0),
    );
    // A monitor rule for HTK-2 appended to hyperwm.lua (it updates the rig's rule for that output).
    common::append_hyperwm_lua(&format!(
        "hyperwm.add(\"monitors\", {{ output = \"HTK-2\", mode = \"1920x1080@50\", position = \"{x}x{y}\", scale = \"1\" }})"
    ));
    assert!(
        wait_for(Duration::from_secs(10), || (monitor("HTK-2")["refreshRate"]
            .as_f64()
            .unwrap_or(0.0)
            - 50.0)
            .abs()
            < 0.5),
        "HTK-2 runs at 50 Hz: {}",
        monitor("HTK-2")
    );
    open("displays/screens");
    let outputs = "displays/outputs";
    let first = monitor_index("HTK-1");
    let second = monitor_index("HTK-2");
    for name in [format!("resolution{first}"), format!("rate{second}")] {
        assert!(
            wait_for_part(outputs, &name),
            "the outputs row has {name}: {}",
            layout()
        );
    }
    shoot(&dir, "displays/modes");

    // Identify: while the button is held, every enabled output shows its overlay; letting go closes them.
    assert!(
        wait_for_part(outputs, "identify"),
        "the arrangement has its Identify button: {}",
        layout()
    );
    reveal(outputs, Some("identify"));
    let (output, x, y) = on_output(part(outputs, "identify").expect("the button").centre());
    let holder = std::thread::spawn(move || {
        pointer(
            &output,
            &[
                "move".to_owned(),
                x.to_string(),
                y.to_string(),
                "wait".to_owned(),
                "300".to_owned(),
                "down".to_owned(),
                "wait".to_owned(),
                "5000".to_owned(),
                "up".to_owned(),
            ],
        );
    });
    assert!(
        wait_for(Duration::from_secs(10), || {
            let shown = identify_overlays();
            shown.iter().any(|output| output == "HTK-1")
                && shown.iter().any(|output| output == "HTK-2")
        }),
        "every output shows its overlay while the button is held: {:?}",
        identify_overlays()
    );
    holder.join().expect("the pointer helper");
    assert!(
        wait_for(Duration::from_secs(10), || identify_overlays().is_empty()),
        "the overlays close when the button is let go: {:?}",
        identify_overlays()
    );

    // Refresh rate: back to the offered 60 Hz, at the same size. The change is previewed in HyperWM's run-time
    // layer (`keyword monitor`, HyperWM's docs/KEYWORD.md): `monitors` shows the candidate while hyperwm.lua keeps
    // the stored rule; Revert drops it (`keyword reset monitor`) and the stored 50 Hz is back.
    let runs_at = |name: &str, hz: f64| {
        let now = monitor(name);
        (now["refreshRate"].as_f64().unwrap_or(0.0) - hz).abs() < 0.5
            && now["width"] == 1920
            && now["height"] == 1080
    };
    pick(outputs, &format!("rate{second}"), "60 Hz");
    assert!(
        wait_for(Duration::from_secs(10), || runs_at("HTK-2", 60.0)),
        "the preview runs HTK-2 at 60 Hz: {}",
        monitor("HTK-2")
    );
    assert!(
        answered_starting("keyword monitor HTK-2, 1920x1080@60"),
        "the preview went through keyword: {}",
        layout()["compositor"]
    );
    let stored_htk2 = stored_rule("HTK-2");
    assert!(
        stored_htk2.contains("1920x1080@50") && !stored_htk2.contains("1920x1080@60"),
        "hyperwm.lua keeps the stored rule during the preview: {stored_htk2}"
    );
    answer_confirmation(false);
    assert!(
        wait_for(Duration::from_secs(10), || runs_at("HTK-2", 50.0)),
        "the revert puts the stored 50 Hz back: {}",
        monitor("HTK-2")
    );
    assert!(
        answered_starting("keyword reset monitor HTK-2"),
        "the revert went through keyword reset: {}",
        layout()["compositor"]
    );
    assert_eq!(
        stored_rule("HTK-2"),
        stored_htk2,
        "the revert writes nothing"
    );
    // Again, kept: the rule is stored (and the stored rule is what runs).
    pick(outputs, &format!("rate{second}"), "60 Hz");
    assert!(wait_for(Duration::from_secs(10), || runs_at("HTK-2", 60.0)));
    answer_confirmation(true);
    assert!(
        wait_for(Duration::from_secs(10), || stored_rule("HTK-2")
            .contains("1920x1080@60")),
        "Keep stores the rule: {}",
        stored_rule("HTK-2")
    );
    assert!(
        wait_for(Duration::from_secs(10), || runs_at("HTK-2", 60.0)),
        "HTK-2 runs 1920 x 1080 at 60 Hz: {}",
        monitor("HTK-2")
    );
    assert!(
        wait_for(Duration::from_secs(8), || stored_rules()
            .contains("1920x1080@60")),
        "the rule keeps the mode: {}",
        stored_rules()
    );

    // Resolution: HTK-1 runs 1280 x 720 and offers 1920 x 1080.
    assert_eq!(
        (
            monitor("HTK-1")["width"].as_i64(),
            monitor("HTK-1")["height"].as_i64()
        ),
        (Some(1280), Some(720)),
        "the rig's first output runs a custom mode: {}",
        monitor("HTK-1")
    );
    pick(outputs, &format!("resolution{first}"), "1920 × 1080");
    assert!(
        wait_for(Duration::from_secs(10), || {
            let now = monitor("HTK-1");
            now["width"] == 1920 && now["height"] == 1080
        }),
        "the preview runs HTK-1 at 1920 x 1080: {}",
        monitor("HTK-1")
    );
    assert!(
        !stored_rule("HTK-1").contains("1920x1080"),
        "nothing is stored before Keep: {}",
        stored_rule("HTK-1")
    );
    answer_confirmation(true);
    assert!(
        wait_for(Duration::from_secs(10), || stored_rule("HTK-1")
            .contains("1920x1080@60")),
        "the rule of HTK-1 is stored: {}",
        stored_rule("HTK-1")
    );
    assert!(
        wait_for(Duration::from_secs(10), || {
            let now = monitor("HTK-1");
            now["width"] == 1920 && now["height"] == 1080
        }),
        "HTK-1 runs 1920 x 1080: {}",
        monitor("HTK-1")
    );
    shoot(&dir, "displays/modes-changed");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_devices -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn input_pages() {
    // The shell first: its start makes the rig, whose hyperwm.lua the binds below go to (the page reads the
    // compositor's list when it opens).
    let dir = common::test_dir("rig-settings-devices-input");
    let _shell = start(&dir);
    // Shortcuts to list: entries of HyperWM's binds list (classic dispatchers; a mouse drag is the `mouse` dispatcher
    // with `movewindow` as its argument, as HyperWM's packaged mode defaults write it).
    common::append_hyperwm_lua(concat!(
        "hyperwm.bind{ keys = \"SUPER + Q\", dispatcher = \"exec\", arg = \"terminal\" }\n",
        "hyperwm.bind{ keys = \"SUPER + C\", dispatcher = \"killactive\", description = \"Close the window\" }\n",
        "hyperwm.bind{ keys = \"SUPER + mouse:272\", dispatcher = \"mouse\", arg = \"movewindow\", mouse = true }\n",
    ));
    let binds = hyperctl_json(&["binds"]).as_array().map_or(0, Vec::len);

    open_hub("input");
    let hub: Vec<String> = layout()["hub"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
        .collect();
    for page in ["input/shortcuts", "input/keyboard", "input/mouse"] {
        assert!(hub.contains(&page.to_owned()), "{page}: {hub:?}");
    }

    // Shortcuts: the compositor's list, filtered.
    open("input/shortcuts");
    shoot(&dir, "input/shortcuts");
    let list = "input/shortcuts/list";
    assert!(
        wait_for(Duration::from_secs(8), || report_row(list).is_some_and(
            |row| row["text"] == format!("{binds} of {binds} shortcuts")
        )),
        "{binds} shortcuts: {:?}",
        report_row(list)
    );
    assert!(wait_for_part(list, "filter"));
    click_row(list, Some("filter"));
    keyboard(&["type", "close"]);
    assert!(
        wait_for(Duration::from_secs(5), || report_row(list).is_some_and(
            |row| row["text"] == format!("1 of {binds} shortcuts")
        )),
        "the filter narrows the list: {:?}",
        report_row(list)
    );
    shoot(&dir, "input/shortcuts-filtered");

    // Keyboard: the switch, the compose key, the sources, the repeat.
    open("input/keyboard");
    shoot(&dir, "input/keyboard");
    pick("input/keyboard/switch", "dropdown", "Alt+Shift");
    assert!(
        wait_for(Duration::from_secs(8), || option("input:kb_options")
            .as_str()
            .is_some_and(|options| options.contains("grp:alt_shift_toggle"))),
        "{}",
        hyperctl(&["getoption", "input:kb_options"])
    );
    pick("input/keyboard/compose", "dropdown", "Right Alt");
    assert!(
        wait_for(Duration::from_secs(8), || option("input:kb_options")
            .as_str()
            .is_some_and(|options| options.contains("compose:ralt")
                && options.contains("grp:alt_shift_toggle"))),
        "{}",
        hyperctl(&["getoption", "input:kb_options"])
    );
    assert!(wait_for_stored_text("input.kb_options", "compose:ralt"));
    // A second input source, found by typing its name.
    assert!(
        wait_for_part("input/keyboard/sources", "add"),
        "{}",
        layout()
    );
    click_row("input/keyboard/sources", Some("add"));
    assert!(
        wait_for(Duration::from_secs(5), || overlay_is("dialog")),
        "{}",
        layout()
    );
    keyboard(&["type", "polish", "key", "Return"]);
    assert!(
        wait_for(Duration::from_secs(8), || option("input:kb_layout")
            .as_str()
            .is_some_and(|layouts| layouts.ends_with(",pl"))),
        "the layout is added: {}",
        hyperctl(&["getoption", "input:kb_layout"])
    );
    assert!(wait_for_stored_text("input.kb_layout", ",pl"));
    // The repeat delay's slider ends at 2000 ms.
    click_right_end("input/keyboard/repeat-delay", "track");
    assert!(wait_for_option("input:repeat_delay", &Value::from(2000)));
    assert!(wait_for_stored("input.repeat_delay", |value| value
        .and_then(|value| value.as_i64())
        == Some(2000)));
    // Repeat keys off writes rate 0 and locks the speed; on restores the rate.
    click_row("input/keyboard/repeat", None);
    assert!(wait_for_option("input:repeat_rate", &Value::from(0)));
    assert!(
        wait_for(Duration::from_secs(5), || report_row(
            "input/keyboard/repeat-speed"
        )
        .is_some_and(|row| row["enabled"] == false)),
        "the speed is locked while keys do not repeat: {:?}",
        report_row("input/keyboard/repeat-speed")
    );
    click_row("input/keyboard/repeat", None);
    assert!(
        wait_for_option("input:repeat_rate", &Value::from(25)),
        "repeat keys on again: {} / {:?} / {:?}",
        hyperctl(&["getoption", "input:repeat_rate"]),
        stored("input.repeat_rate"),
        report_row("input/keyboard/repeat")
    );
    click_row("input.numlock_by_default", None);
    assert!(wait_for_option(
        "input:numlock_by_default",
        &Value::from(true)
    ));
    shoot(&dir, "input/keyboard-changed");

    // Mouse: primary button, speed, acceleration, scrolling.
    open("input/mouse");
    shoot(&dir, "input/mouse");
    click_row("input.left_handed", Some("segment1"));
    assert!(wait_for_option("input:left_handed", &Value::from(true)));
    click_right_end("input.sensitivity", "track");
    assert!(wait_for_option("input:sensitivity", &Value::from(1.0)));
    assert!(wait_for_stored("input.sensitivity", |value| value
        .and_then(|value| value.as_f64())
        == Some(1.0)));
    click_row("input/mouse/acceleration", None);
    assert!(wait_for_option("input:accel_profile", &Value::from("flat")));
    click_row("input/mouse/acceleration", None);
    assert!(wait_for_option(
        "input:accel_profile",
        &Value::from("adaptive")
    ));
    click_row("input.natural_scroll", None);
    assert!(wait_for_option("input:natural_scroll", &Value::from(true)));
    // The rig has no touchpad: the Touchpad section is one note that says so (its rows are hidden), and a stored
    // value is applied after a reload.
    let tap = "input.touchpad.tap-to-click";
    let typing = "input.touchpad.disable_while_typing";
    ensure_row("input/mouse/no-touchpad");
    let note = report_row("input/mouse/no-touchpad").expect("the no-touchpad note");
    assert!(
        note["title"]
            .as_str()
            .is_some_and(|text| text.contains("No touchpad")),
        "{note}"
    );
    for key in [tap, typing, "input/mouse/touchpad"] {
        assert!(
            report_row(key).is_none(),
            "the touchpad row {key} is hidden without a touchpad: {}",
            layout()["rows"]
        );
    }
    for key in [tap, typing] {
        assert_eq!(stored(key), None, "hyperwm.lua does not store {key}");
    }
    // What can be checked is the way from the stored value to the compositor: both options hold the stored value, also
    // after a reload.
    common::set_hyperwm_option(tap, "false");
    common::set_hyperwm_option(typing, "false");
    assert_eq!(hyperctl(&["reload"]).trim(), "ok");
    assert!(
        wait_for_option("input:touchpad:tap-to-click", &Value::from(false)),
        "the stored value is still held after a reload: {}",
        hyperctl(&["getoption", "input:touchpad:tap-to-click"])
    );
    assert!(
        wait_for_option("input:touchpad:disable_while_typing", &Value::from(false)),
        "the stored value is still held after a reload: {}",
        hyperctl(&["getoption", "input:touchpad:disable_while_typing"])
    );
    shoot(&dir, "input/mouse-changed");
}

/// The variable refresh rate of one output. The rig's outputs are headless and report no VRR capability, so the page
/// switches the dropdown off, as it does for any display that cannot do it (the unit tests operate it with a display
/// that can, and read the rule it writes). What the rig checks is what a person sees on such a display: the compositor's
/// own report, a dropdown that does not open, and no rule written.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_devices -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn output_variable_refresh_rate() {
    let dir = common::test_dir("rig-settings-devices-vrr");
    let _shell = start(&dir);
    let before = stored_rules();
    assert_eq!(
        monitor("HTK-1")["hardwareDetails"]["vrrCapable"],
        false,
        "the rig's output cannot do variable refresh rate: {}",
        monitor("HTK-1")
    );
    open("displays/screens");
    let first = monitor_index("HTK-1");
    let outputs = "displays/outputs";
    let dropdown = format!("vrr{first}");
    assert!(
        wait_for_part(outputs, &dropdown),
        "the outputs row has {dropdown}: {}",
        layout()
    );
    for _ in 0..2 {
        click_row(outputs, Some(&dropdown));
        sleep(Duration::from_millis(900));
        assert!(
            !overlay_is("menu"),
            "a display without variable refresh rate opens no menu: {}",
            layout()
        );
    }
    assert_eq!(stored_rules(), before, "no rule was written");
    shoot(&dir, "displays/vrr");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_devices -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn accessibility_and_power_pages() {
    let fakes = power_fakes();
    let dir = common::test_dir("rig-settings-devices-access");
    let shell = start_with_env(&dir, &[("DBUS_SYSTEM_BUS_ADDRESS", fakes.bus.address())]);

    open("accessibility");
    shoot(&dir, "accessibility");
    // Seeing: GNOME's keys, with the compositor's animations following Reduce animation.
    let contrast = gnome_key("a11y/interface/high-contrast");
    click_row(&contrast, None);
    assert!(wait_for_key(&shell, &contrast, |value| value
        .and_then(|v| v.as_bool())
        == Some(true)));
    let animations = gnome_key("interface/enable-animations");
    click_row(&animations, None);
    assert!(wait_for_key(&shell, &animations, |value| value
        .and_then(|v| v.as_bool())
        == Some(false)));
    assert!(
        wait_for_option("animations:enabled", &Value::from(false)),
        "{}",
        hyperctl(&["getoption", "animations:enabled"])
    );
    assert!(wait_for_stored("animations.enabled", |value| value
        .and_then(|value| value.as_bool())
        == Some(false)));
    click_row("accessibility/large-text", None);
    assert!(wait_for_key(
        &shell,
        &gnome_key("interface/text-scaling-factor"),
        |value| value.and_then(|value| value.as_f64()) == Some(1.25)
    ));
    click_row(&gnome_key("interface/cursor-size"), Some("segment2"));
    assert!(wait_for_key(
        &shell,
        &gnome_key("interface/cursor-size"),
        |value| value.and_then(|value| value.as_i64()) == Some(48)
    ));
    // The cursor size reaches the compositor: it answered the `setcursor` request of the effect with "ok".
    assert!(
        wait_for(Duration::from_secs(10), || compositor_answer("setcursor")
            .is_some_and(
                |(request, answer)| request.ends_with(" 48") && answer == "ok"
            )),
        "HyperWM took the cursor size: {:?}",
        layout()["compositor"]
    );
    // Zoom: on writes 2, the magnification follows the slider.
    click_row("accessibility/zoom", None);
    assert!(wait_for_option("cursor:zoom_factor", &Value::from(2.0)));
    click_right_end("accessibility/magnification", "track");
    assert!(wait_for_option("cursor:zoom_factor", &Value::from(5.0)));
    click_row("accessibility/zoom", None);
    assert!(wait_for_option("cursor:zoom_factor", &Value::from(1.0)));
    // Typing and pointing.
    ensure_row(&gnome_key("a11y/applications/screen-keyboard-enabled"));
    let keyboard_row = report_row(&gnome_key("a11y/applications/screen-keyboard-enabled"))
        .expect("the screen keyboard row");
    assert_eq!(keyboard_row["read_only"], true, "{keyboard_row}");
    assert!(
        keyboard_row["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("tablet mode"))
    );
    // Sound keys: GNOME's key is shown read-only with the reason (the compositor does not beep for the lock keys).
    ensure_row(&gnome_key("a11y/keyboard/togglekeys-enable"));
    let sound_keys =
        report_row(&gnome_key("a11y/keyboard/togglekeys-enable")).expect("the sound keys row");
    assert_eq!(sound_keys["read_only"], true, "{sound_keys}");
    assert!(
        sound_keys["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("Caps Lock")),
        "{sound_keys}"
    );
    click_row("cursor.hide_on_key_press", None);
    assert!(wait_for_option(
        "cursor:hide_on_key_press",
        &Value::from(true)
    ));
    let blink = gnome_key("interface/cursor-blink");
    click_row(&blink, None);
    assert!(wait_for_key(&shell, &blink, |value| value
        .and_then(|v| v.as_bool())
        == Some(false)));
    assert!(
        wait_for(Duration::from_secs(5), || report_row(&gnome_key(
            "interface/cursor-blink-time"
        ))
        .is_some_and(|row| row["enabled"] == false)),
        "the blink speed is locked while the cursor does not blink"
    );
    click_right_end(&gnome_key("peripherals/mouse/double-click"), "track");
    assert!(wait_for_key(
        &shell,
        &gnome_key("peripherals/mouse/double-click"),
        |value| value.and_then(|value| value.as_i64()) == Some(1000)
    ));
    shoot(&dir, "accessibility-changed");

    // Power: the battery and the power mode through the fakes, the delays through the shell's idle keys.
    open("power");
    shoot(&dir, "power");
    assert!(
        wait_for(Duration::from_secs(10), || report_row(
            "power/battery/charge"
        )
        .is_some_and(|row| row["text"] == "57 %")),
        "the battery reads 57 %: {:?}",
        report_row("power/battery/charge")
    );
    assert_eq!(
        report_row("power/battery/state").unwrap()["text"],
        "Discharging"
    );
    assert!(wait_for_part("power/mode", "segment2"), "{}", layout());
    click_row("power/mode", Some("segment2"));
    assert!(
        wait_for(Duration::from_secs(8), || fakes
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|call| call == "ActiveProfile=performance")),
        "power-profiles-daemon was asked for the performance mode: {:?}",
        fakes.log.lock().unwrap()
    );
    pick("power/blank-ac", "dropdown", "5 minutes");
    assert!(wait_for_key(
        &shell,
        &shell_key("idle/displays-off-ac"),
        |value| value.and_then(|value| value.as_u64()) == Some(300)
    ));
    pick("power/suspend-battery", "dropdown", "30 minutes");
    assert!(wait_for_key(
        &shell,
        &shell_key("idle/suspend-battery"),
        |value| value.and_then(|value| value.as_u64()) == Some(1800)
    ));
    pick(
        &shell_key("idle/suspend-action-ac"),
        "dropdown",
        "Hibernate",
    );
    assert!(wait_for_key(
        &shell,
        &shell_key("idle/suspend-action-ac"),
        |value| value.is_some_and(|value| value.as_str() == Some("hibernate"))
    ));
    // The battery's method is its own row and key: the AC key keeps what it was set to.
    pick(
        &shell_key("idle/suspend-action-battery"),
        "dropdown",
        "Suspend, then hibernate",
    );
    assert!(wait_for_key(
        &shell,
        &shell_key("idle/suspend-action-battery"),
        |value| value.is_some_and(|value| value.as_str() == Some("suspend-then-hibernate"))
    ));
    assert!(
        wait_for_key(&shell, &shell_key("idle/suspend-action-ac"), |value| value
            .is_some_and(|value| value.as_str() == Some("hibernate"))),
        "the AC method is untouched by the battery row"
    );
    // GNOME's Automatic Power Saver and Automatic Screen Brightness are notes with their reasons.
    for id in ["power/auto-power-saver", "power/auto-brightness"] {
        ensure_row(id);
        let note = report_row(id).unwrap_or_else(|| panic!("the note {id}"));
        assert_eq!(note["control"], "note", "{note}");
    }
    // The battery's health, and the charge limit through UPower's `EnableChargeThreshold` (the rows of the page below the
    // window's first screen are in the report once they are scrolled to).
    ensure_row("power/battery/health");
    assert!(
        wait_for(Duration::from_secs(10), || report_row(
            "power/battery/health"
        )
        .is_some_and(|row| row["text"] == "91 % of its original capacity")),
        "the health reads 91 %: {:?}",
        report_row("power/battery/health")
    );
    click_until("power/battery/limit", None, || {
        fakes
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|call| call == "EnableChargeThreshold(true)")
    });
    ensure_row("power/battery/health");
    assert!(
        wait_for(Duration::from_secs(10), || report_row(
            "power/battery/limit"
        )
        .is_some_and(|row| row["text"] == "On")
            && report_row("power/battery/health").is_some_and(
                |row| row["text"] == "91 % of its original capacity, charging stops at 80 %"
            )),
        "the limit shows as on: {:?} / {:?}",
        report_row("power/battery/limit"),
        report_row("power/battery/health")
    );
    ensure_row("power/power-button");
    let button = report_row("power/power-button").expect("the power button row");
    assert_eq!(button["read_only"], true, "{button}");
    assert!(
        button["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("administrator")),
        "{button}"
    );
    shoot(&dir, "power-changed");
}
