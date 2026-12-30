// hyper-shell, no QML counterpart: what the screensaver's rig tests share (docs/SHELL-P5.md section 16): the shell with
// the screensaver's modules and its settings, the `screensaver` IPC target, pointer motion from `hypertk-pointer`,
// test videos made at test time with the system's ffmpeg (an independent encoder and, for the expected colours, an
// independent decoder: run as an external program, never read), and pixel checks of screenshots.
//
// Owner: p5-screensaver.

#![allow(
    dead_code,
    reason = "a support module of the rig tests: not every test binary uses every helper"
)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hypertk::gvariant::{ToVariant, Variant};
use serde_json::Value;

use crate::common;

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

/// The idle stages off (no dim, lock, displays off or suspend, no fade), the screensaver's timeout as given.
pub fn quiet_idle(screensaver_secs: u32) -> Vec<(String, Variant)> {
    let mut keys: Vec<(String, Variant)> = [
        "fade-seconds",
        "dim-ac",
        "dim-battery",
        "lock-ac",
        "lock-battery",
        "displays-off-ac",
        "displays-off-battery",
        "suspend-ac",
        "suspend-battery",
    ]
    .into_iter()
    .map(|key| (format!("idle/{key}"), 0u32.to_variant()))
    .collect();
    for key in ["idle/screensaver-ac", "idle/screensaver-battery"] {
        keys.push((key.to_owned(), screensaver_secs.to_variant()));
    }
    keys
}

/// The shell with `modules` and an empty gamepad tree; `keys` (the former dconf paths under /org/hyperde/shell/, which
/// name the keys of hyper-shell.lua) written into the test's settings files before the start, so that the shell
/// starts with them (a later [`write`] applies through the shell's watcher).
pub fn start(modules: &str, keys: &[(String, Variant)]) -> common::RunningShell {
    let dir = common::test_dir("rig-screensaver");
    write_in(&dir, keys);
    let gamepads = dir.join("gamepads");
    std::fs::create_dir_all(gamepads.join("sys")).expect("the empty gamepad tree");
    std::fs::create_dir_all(gamepads.join("dev")).expect("the empty gamepad tree");
    let gamepads = gamepads.display().to_string();
    common::start_shell_in(
        &dir,
        &[
            ("HYPER_SHELL_MODULES", modules),
            ("HYPER_SHELL_GAMEPAD_ROOT", &gamepads),
        ],
        Duration::from_secs(30),
    )
}

/// Writes keys (the former dconf paths under /org/hyperde/shell/) of the running shell's settings files.
pub fn write(shell: &common::RunningShell, keys: &[(String, Variant)]) {
    write_in(&shell.dir, keys);
}

/// Writes keys (the former dconf paths under /org/hyperde/shell/) of the settings files of the test's directory.
pub fn write_in(dir: &std::path::Path, keys: &[(String, Variant)]) {
    let ids: Vec<String> = keys
        .iter()
        .map(|(key, _)| format!("/org/hyperde/shell/{key}"))
        .collect();
    let keys: Vec<(&str, Variant)> = ids
        .iter()
        .zip(keys)
        .map(|(id, (_, value))| (id.as_str(), value.clone()))
        .collect();
    common::set_shell_settings(dir, &keys);
}

/// `hyper-shell ipc screensaver FUNCTION`: its answer (trimmed).
pub fn call(function: &str) -> String {
    let (code, text) = common::ipc(&["screensaver", function]);
    assert_eq!(code, 0, "screensaver {function}: {text}");
    text.trim().to_owned()
}

/// `screensaver status` as JSON.
pub fn status() -> Value {
    let text = call("status");
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("screensaver status {text:?}: {error}"))
}

/// The outputs with a `hyper-shell:screensaver` layer.
pub fn screensaver_layers() -> Vec<String> {
    let mut outputs: Vec<String> = common::layers()
        .into_iter()
        .filter(|layer| layer.namespace == "hyper-shell:screensaver")
        .map(|layer| layer.output)
        .collect();
    outputs.sort();
    outputs
}

/// The monitors' names, sorted.
pub fn monitor_names() -> Vec<String> {
    let mut names: Vec<String> = common::monitors()
        .iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    names
}

/// The first monitor: (name, logical width, logical height).
pub fn first_monitor() -> (String, f64, f64) {
    let monitor = common::monitors()
        .into_iter()
        .next()
        .expect("a monitor in the rig");
    let name = monitor["name"].as_str().unwrap_or("HTK-1").to_owned();
    let scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let logical = |key: &str| (monitor[key].as_f64().unwrap_or(0.0) / scale).round();
    (name, logical("width"), logical("height"))
}

/// `hypertk-pointer` on the first output: `moves` motions of `distance` logical px around the middle, 200 ms apart
/// (a child, reaped by the caller). The virtual pointer needs a moment to join the seat (the seat's pointer appears
/// with it), and the seat's pointer goes away with it: it waits 400 ms first and stays `hold_ms` after the last move.
pub fn pointer_moves(moves: usize, distance: f64, hold_ms: u32) -> Child {
    let (name, width, height) = first_monitor();
    let mut command = crate::common::rig_command(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ));
    command
        .args(["--output", &name, "--extent"])
        .args([width.to_string(), height.to_string()])
        .args(["wait", "400"]);
    for index in 0..moves {
        let x = (width / 2.0 + if index % 2 == 0 { distance } else { -distance }).round();
        command
            .args(["move", &x.to_string(), &(height / 2.0).round().to_string()])
            .args(["wait", "200"]);
    }
    command.args(["wait", &hold_ms.to_string()]);
    command.spawn().expect("hypertk-pointer runs")
}

/// The system's ffmpeg in `PATH`.
pub fn ffmpeg() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("ffmpeg"))
        .find(|candidate| candidate.is_file())
}

/// Makes a test video with ffmpeg (`testsrc2`, `size`, `frames` frames, `codec` with its extra arguments) at `path`;
/// false when ffmpeg or the encoder is missing.
pub fn make_video(path: &Path, size: &str, frames: u32, codec: &[&str]) -> bool {
    let Some(ffmpeg) = ffmpeg() else {
        return false;
    };
    let status = Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(format!("testsrc2=size={size}:rate=25"))
        .args(["-frames:v", &frames.to_string(), "-pix_fmt", "yuv420p"])
        .args(["-c:v"])
        .args(codec)
        .arg(path)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::null())
        .status();
    matches!(status, Ok(status) if status.success()) && path.is_file()
}

/// ffmpeg's own software decoding of `path` as RGB24 frames of `width` × `height`.
pub fn decoded_frames(path: &Path, width: usize, height: usize) -> Vec<Vec<u8>> {
    let ffmpeg = ffmpeg().expect("ffmpeg");
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::null())
        .output()
        .expect("ffmpeg decodes");
    assert!(
        output.status.success(),
        "ffmpeg: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
        .stdout
        .chunks_exact(width * height * 3)
        .map(<[u8]>::to_vec)
        .collect()
}

/// The RGBA pixel at (`x`, `y`) of a screenshot.
pub fn pixel(width: u32, rgba: &[u8], x: u32, y: u32) -> [u8; 3] {
    let at = ((y * width + x) * 4) as usize;
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}

/// Whether two colours are within `tolerance` per channel.
pub fn near(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tolerance)
}
