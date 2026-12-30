// hyper-shell, no QML counterpart: what the settings' rig tests share (docs/SETTINGS.md section 13.2): the settings
// IPC and its layout report, the settings window's client in HyperWM, clicks in it with `hypertk-pointer`, HyperWM's
// options, the shell's settings files (Lua) of the shell under test, screenshots of the window.
//
// Owner: settings-core.

#![allow(dead_code, reason = "each rig test uses part of the helpers")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::common;

/// The settings window's client class (hyper-settings' `APP_ID`).
pub const CLASS: &str = "hyper-settings";

/// Polls `condition` every 50 ms until it holds or `timeout` passes.
pub fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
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

/// The directories of the shell's settings files in the test's directory: `$CFG` (`HYPERDE_CONFIG_DIR`,
/// [`common::config_dir`]) and `$STATE` (`HYPERDE_STATE_DIR`, [`common::settings_state_dir`]), made empty. Every shell
/// a rig test starts in that directory uses them (`common::start_shell_in`).
pub fn lua_dirs(dir: &Path) -> (PathBuf, PathBuf) {
    let (config, state) = (common::config_dir(dir), common::settings_state_dir(dir));
    for sub in [&config, &state] {
        let _ = std::fs::remove_dir_all(sub);
        std::fs::create_dir_all(sub).expect("a settings directory");
    }
    (config, state)
}

/// The settings environment every shell started in the test's directory gets (`common::start_shell_in` sets it
/// through the rig): `$CFG` and `$STATE` as [`lua_dirs`] names them (made when missing, but not emptied, so files a
/// test wrote with [`write_config`] stay) and `$DEFAULTS` the test's defaults directory
/// ([`common::prepare_defaults`]: the source tree's packaged defaults and an empty `hyperwm.lua`, never those
/// installed on the machine). For a program a test runs itself.
pub fn lua_env(dir: &Path) -> Vec<(&'static str, String)> {
    let (config, state) = (common::config_dir(dir), common::settings_state_dir(dir));
    for sub in [&config, &state] {
        std::fs::create_dir_all(sub).expect("a settings directory");
    }
    let defaults = common::defaults_dir(dir);
    if !defaults.join("hyperwm.lua").is_file() {
        common::prepare_defaults(dir);
    }
    vec![
        ("HYPERDE_CONFIG_DIR", config.display().to_string()),
        ("HYPERDE_STATE_DIR", state.display().to_string()),
        ("HYPERDE_DEFAULTS_DIR", defaults.display().to_string()),
    ]
}

/// Writes `text` as `$CFG/<relative>` of the test's directory (`hyper-shell.lua`, `hyper-shell.lua.d/10-x.lua`),
/// atomically, so that a running shell's watcher reads it whole.
pub fn write_config(dir: &Path, relative: &str, text: &str) {
    let path = common::config_dir(dir).join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
    common::write_atomic(&path, text);
}

/// The text of the shell's state file of the test's directory ('' when missing).
pub fn read_state(dir: &Path) -> String {
    std::fs::read_to_string(common::settings_state_dir(dir).join("hyper-shell-state.lua"))
        .unwrap_or_default()
}

/// `hyperctl ARGS` in the rig: its stdout.
pub fn hyperctl(args: &[&str]) -> String {
    let program = std::env::var_os("HYPERTK_RIG_HYPERCTL")
        .filter(|program| !program.is_empty())
        .map_or_else(|| PathBuf::from("hyperctl"), PathBuf::from);
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .envs(crate::common::passed_env().into_iter().filter(|(name, _)| {
            matches!(
                name.to_str(),
                Some("PATH" | "XDG_RUNTIME_DIR" | "HYPERWM_INSTANCE_SIGNATURE" | "WAYLAND_DISPLAY")
            )
        }))
        .stdin(Stdio::null())
        .output()
        .expect("hyperctl runs");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `hyperctl -j ARGS` parsed.
pub fn hyperctl_json(args: &[&str]) -> Value {
    let mut full = vec!["-j"];
    full.extend(args);
    serde_json::from_str(&hyperctl(&full)).unwrap_or(Value::Null)
}

/// HyperWM's value of an option: its JSON member (`int`, `float`, `bool` or `str`).
pub fn option(name: &str) -> Value {
    let reply = hyperctl_json(&["getoption", name]);
    for member in ["int", "float", "bool", "str"] {
        if let Some(value) = reply.get(member) {
            return value.clone();
        }
    }
    Value::Null
}

/// `settings FUNCTION ARGS...`: its answer without the final newline. `open`, `openWithToken`, `toggle` and `close`
/// go to the shell's `settings` target (`hyper-shell ipc`), which starts the settings application (the harness's
/// `HYPER_SHELL_SETTINGS_PROGRAM`) or forwards to the running one and answers '' once sent; everything else (`layout`,
/// `pages`, `current`, `back`, `search`) goes to the settings application's own IPC (`hyper-settings ipc settings`).
pub fn settings(function: &str, args: &[&str]) -> String {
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

/// The layout report (`HYPER_SHELL_DEV=1` in the application's environment), read from the settings application's own
/// IPC; `Null` while the window is closed or the application is not running (yet, or any more), since polling loops
/// call it.
pub fn layout() -> Value {
    match common::settings_ipc(&["layout"]) {
        (0, text) => serde_json::from_str(text.trim()).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// The row `id` (or the row of the key `id`) of the layout report.
pub fn report_row(id: &str) -> Option<Value> {
    layout()["rows"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == id || row["key"] == id)
        .cloned()
}

/// A rectangle of the layout report: window-local logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// From the report's `{"x","y","width","height"}`.
    pub fn of(value: &Value) -> Option<Rect> {
        let number = |name: &str| value.get(name).and_then(Value::as_f64);
        Some(Rect {
            x: number("x")?,
            y: number("y")?,
            width: number("width")?,
            height: number("height")?,
        })
    }

    /// Its centre.
    pub fn centre(self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// The settings windows (`hyperctl -j clients` of class `hyper-settings`).
pub fn clients() -> Vec<Value> {
    hyperctl_json(&["clients"])
        .as_array()
        .map(|all| {
            all.iter()
                .filter(|client| client["class"] == CLASS)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// The monitor `name`'s position and logical size in the layout.
pub fn monitor_box(name: &str) -> (f64, f64, f64, f64) {
    let monitor = common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"] == name)
        .unwrap_or_else(|| panic!("no monitor {name}"));
    let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
    let scale = number("scale").max(0.1);
    let (width, height) = if number("transform") as i64 % 2 == 1 {
        (number("height"), number("width"))
    } else {
        (number("width"), number("height"))
    };
    (
        number("x"),
        number("y"),
        (width / scale).round(),
        (height / scale).round(),
    )
}

/// The settings window's position, size and output.
pub fn window() -> Option<(f64, f64, f64, f64, String)> {
    let client = clients().into_iter().next()?;
    let at = client["at"].as_array()?;
    let size = client["size"].as_array()?;
    let monitor = client["monitor"].as_i64()?;
    let name = common::monitors()
        .iter()
        .find(|candidate| candidate["id"].as_i64() == Some(monitor))
        .and_then(|candidate| candidate["name"].as_str().map(str::to_owned))?;
    Some((
        at.first()?.as_f64()?,
        at.get(1)?.as_f64()?,
        size.first()?.as_f64()?,
        size.get(1)?.as_f64()?,
        name,
    ))
}

/// `hypertk-pointer` on an output with `steps`.
pub fn pointer(output: &str, steps: &[String]) {
    let (_, _, width, height) = monitor_box(output);
    let status = crate::common::rig_command(common::hypertk_program(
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

/// A left click at a point of an output (logical px).
pub fn click_on_output(output: &str, (x, y): (f64, f64)) {
    pointer(
        output,
        &[
            "move".to_owned(),
            x.round().to_string(),
            y.round().to_string(),
            "wait".to_owned(),
            "250".to_owned(),
            "click".to_owned(),
        ],
    );
}

/// A click at a window-local point of the settings window.
pub fn click_in_window(point: (f64, f64)) {
    let (window_x, window_y, _, _, output) = window().expect("the settings window is open");
    let (output_x, output_y, _, _) = monitor_box(&output);
    click_on_output(
        &output,
        (window_x - output_x + point.0, window_y - output_y + point.1),
    );
}

/// A screenshot of the settings window's area (grim of the rig) under the test's directory.
pub fn window_screenshot(dir: &Path, name: &str) -> PathBuf {
    let (x, y, width, height, _) = window().expect("the settings window is open");
    let file = dir.join(format!("{}.png", name.replace('/', "_")));
    let program = std::env::var_os("HYPERTK_RIG_GRIM")
        .filter(|program| !program.is_empty())
        .map_or_else(|| PathBuf::from("grim"), PathBuf::from);
    let output = Command::new(program)
        .arg("-g")
        .arg(format!(
            "{},{} {}x{}",
            x as i64, y as i64, width as i64, height as i64
        ))
        .arg(&file)
        .env_clear()
        .envs(crate::common::passed_env().into_iter().filter(|(name, _)| {
            matches!(
                name.to_str(),
                Some("PATH" | "XDG_RUNTIME_DIR" | "WAYLAND_DISPLAY")
            )
        }))
        .stdin(Stdio::null())
        .output()
        .expect("grim runs");
    assert!(
        output.status.success(),
        "grim: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    file
}

/// Closes a settings window a test left open (by the IPC; nothing when the shell is gone).
pub struct CloseSettingsOnDrop;

impl Drop for CloseSettingsOnDrop {
    fn drop(&mut self) {
        if common::shell_runs() {
            let _ = common::ipc(&["settings", "close"]);
        }
    }
}
