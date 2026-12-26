// hyper-shell, no QML counterpart: what the video wallpaper's rig tests share (docs/SHELL-P5.md, "Tests",
// p5-wallpaper-video): test videos made at test time with the system's ffmpeg (an external tool; never committed),
// ffmpeg's own software decoding of the same file as the expected pictures, the wallpaper's settings written before the
// shell starts, `screensaver status`'s `wallpaper` object, screenshots of the first output, and a fullscreen window.
//
// Owner: p5-wallpaper-video.

#![allow(
    dead_code,
    reason = "shared helpers: a test binary uses a part of them"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hypertk::gvariant::{ToVariant, Variant};
use serde_json::Value;

use super::common;

/// The modules the tests load: the wallpaper (whose windows hold the video's views) and the screensaver (whose
/// `status` carries the wallpaper's object).
pub const MODULES: &str = "Wallpaper,Screensaver";
/// The test videos' size and length (docs/SHELL-P5.md, "Tests").
pub const WIDTH: u32 = 320;
pub const HEIGHT: u32 = 180;
pub const FRAMES: u32 = 30;
/// 30 frames at 24 per second: the loop takes 1.25 s, so two screenshots 1 s apart never show the same frame.
pub const RATE: u32 = 24;

/// Whether the real GPU may be used (`HYPERTK_TEST_REAL_GPU=1`); prints "skipped: ..." otherwise.
pub fn real_gpu(test: &str) -> bool {
    let real = std::env::var("HYPERTK_TEST_REAL_GPU").is_ok_and(|value| value == "1");
    if !real {
        println!("skipped: {test} needs HYPERTK_TEST_REAL_GPU=1");
    }
    real
}

/// A system tool with an empty environment but `PATH`.
fn tool(name: &str) -> Command {
    let mut command = Command::new(name);
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| key == "PATH"))
        .stdin(Stdio::null());
    command
}

/// Runs ffmpeg with `args`; its stdout on success.
fn ffmpeg(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = tool("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(args)
        .output()
        .map_err(|error| format!("ffmpeg does not run: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "ffmpeg {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

/// Whether the system's ffmpeg has the encoder `name`.
pub fn has_encoder(name: &str) -> bool {
    ffmpeg(&["-encoders"]).is_ok_and(|list| {
        String::from_utf8_lossy(&list)
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    })
}

/// Whether the system's ffmpeg has the filter `name`.
pub fn has_filter(name: &str) -> bool {
    ffmpeg(&["-filters"]).is_ok_and(|list| {
        String::from_utf8_lossy(&list)
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    })
}

/// A codec of the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
    Av1,
}

impl Codec {
    /// The name the shell's log uses (mpv's: `h264`, `hevc`, `av1`).
    pub fn log_name(self) -> &'static str {
        match self {
            Codec::H264 => "h264",
            Codec::H265 => "hevc",
            Codec::Av1 => "av1",
        }
    }

    /// The encoder and its options: libx264, libx265, the first AV1 encoder the system's ffmpeg has.
    fn encoder(self) -> Option<Vec<&'static str>> {
        match self {
            Codec::H264 => {
                has_encoder("libx264").then(|| vec!["-c:v", "libx264", "-preset", "veryfast"])
            }
            Codec::H265 => has_encoder("libx265").then(|| {
                vec![
                    "-c:v",
                    "libx265",
                    "-preset",
                    "veryfast",
                    "-tag:v",
                    "hvc1",
                    "-x265-params",
                    "log-level=error",
                ]
            }),
            Codec::Av1 => {
                if has_encoder("libaom-av1") {
                    Some(vec!["-c:v", "libaom-av1", "-cpu-used", "8", "-row-mt", "1"])
                } else if has_encoder("librav1e") {
                    Some(vec!["-c:v", "librav1e", "-speed", "10"])
                } else if has_encoder("libsvtav1") {
                    Some(vec!["-c:v", "libsvtav1", "-preset", "12"])
                } else {
                    None
                }
            }
        }
    }
}

/// `testsrc2`, `WIDTH` × `HEIGHT`, `FRAMES` frames at `RATE`, 8-bit 4:2:0 tagged BT.709, in MP4 under `dir`; `None`
/// (printed) when the system's ffmpeg lacks the encoder.
pub fn encode(dir: &Path, codec: Codec) -> Option<PathBuf> {
    let Some(encoder) = codec.encoder() else {
        println!("skipped: the system's ffmpeg has no encoder for {codec:?}");
        return None;
    };
    let path = dir.join(format!("testsrc2-{}.mp4", codec.log_name()));
    let source = format!("testsrc2=size={WIDTH}x{HEIGHT}:rate={RATE}");
    let frames = FRAMES.to_string();
    let output = path.display().to_string();
    let mut args = vec!["-y", "-f", "lavfi", "-i", &source, "-frames:v", &frames];
    args.extend(encoder);
    args.extend([
        "-pix_fmt",
        "yuv420p",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
        "-colorspace",
        "bt709",
        "-color_range",
        "tv",
        "-an",
        &output,
    ]);
    ffmpeg(&args).unwrap_or_else(|error| panic!("{error}"));
    Some(path)
}

/// An HDR10 test video: libx265 Main 10, PQ and BT.2020 tagged (in the stream and the container), with mastering
/// metadata; `None` without libx265.
pub fn encode_hdr(dir: &Path) -> Option<PathBuf> {
    if !has_encoder("libx265") {
        println!("skipped: the system's ffmpeg has no libx265");
        return None;
    }
    let path = dir.join("testsrc2-hdr10.mp4");
    let source = format!("testsrc2=size={WIDTH}x{HEIGHT}:rate={RATE}");
    let frames = FRAMES.to_string();
    let output = path.display().to_string();
    ffmpeg(&[
        "-y",
        "-f",
        "lavfi",
        "-i",
        &source,
        "-frames:v",
        &frames,
        "-c:v",
        "libx265",
        "-preset",
        "veryfast",
        "-tag:v",
        "hvc1",
        "-pix_fmt",
        "yuv420p10le",
        "-x265-params",
        "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:hdr10=1:max-cll=1000,400:\
         master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,50)",
        "-color_primaries",
        "bt2020",
        "-color_trc",
        "smpte2084",
        "-colorspace",
        "bt2020nc",
        "-color_range",
        "tv",
        "-an",
        &output,
    ])
    .unwrap_or_else(|error| panic!("{error}"));
    Some(path)
}

/// ffmpeg's software decoding of `path` as RGB24 frames of `WIDTH` × `HEIGHT` (BT.709 limited range in), every frame.
pub fn decode_rgb(path: &Path) -> Vec<Vec<u8>> {
    let input = path.display().to_string();
    let bytes = ffmpeg(&[
        "-i",
        &input,
        "-fps_mode",
        "passthrough",
        "-vf",
        "scale=in_color_matrix=bt709:in_range=tv:out_range=pc,format=rgb24",
        "-f",
        "rawvideo",
        "-",
    ])
    .unwrap_or_else(|error| panic!("{error}"));
    let frame = (WIDTH * HEIGHT * 3) as usize;
    bytes.chunks_exact(frame).map(<[u8]>::to_vec).collect()
}

/// ffmpeg's tone-mapped decoding of an HDR10 file (zscale to linear light, BT.709 primaries, `tonemap`, BT.709
/// gamma), RGB24 frames; `None` when the system's ffmpeg lacks zscale or tonemap.
pub fn decode_tone_mapped(path: &Path) -> Option<Vec<Vec<u8>>> {
    if !has_filter("zscale") || !has_filter("tonemap") {
        println!("ffmpeg has no zscale/tonemap: only video_hdr is checked");
        return None;
    }
    let input = path.display().to_string();
    let bytes = ffmpeg(&[
        "-i",
        &input,
        "-fps_mode",
        "passthrough",
        "-vf",
        "zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,\
         zscale=t=bt709:m=bt709:r=pc,format=rgb24",
        "-f",
        "rawvideo",
        "-",
    ])
    .unwrap_or_else(|error| panic!("{error}"));
    let frame = (WIDTH * HEIGHT * 3) as usize;
    Some(bytes.chunks_exact(frame).map(<[u8]>::to_vec).collect())
}

/// The colours ffmpeg's decoding shows within `radius` source pixels of the frame point (`fx`, `fy`) (fractions), over
/// every frame.
pub fn colours_near(frames: &[Vec<u8>], fx: f64, fy: f64, radius: i64) -> Vec<[u8; 3]> {
    let cx = (fx * f64::from(WIDTH)) as i64;
    let cy = (fy * f64::from(HEIGHT)) as i64;
    let mut colours = Vec::new();
    for frame in frames {
        for y in (cy - radius).max(0)..=(cy + radius).min(i64::from(HEIGHT) - 1) {
            for x in (cx - radius).max(0)..=(cx + radius).min(i64::from(WIDTH) - 1) {
                let i = ((y * i64::from(WIDTH) + x) * 3) as usize;
                colours.push([frame[i], frame[i + 1], frame[i + 2]]);
            }
        }
    }
    colours
}

/// The largest channel difference between `pixel` and the nearest of `colours`.
pub fn distance_to(colours: &[[u8; 3]], pixel: [u8; 3]) -> u8 {
    colours
        .iter()
        .map(|colour| {
            (0..3)
                .map(|channel| colour[channel].abs_diff(pixel[channel]))
                .max()
                .unwrap_or(0)
        })
        .min()
        .unwrap_or(u8::MAX)
}

/// Mean BT.709 luma of RGB24 or RGBA pixels (`stride` 3 or 4), 0 to 255.
pub fn mean_luma(pixels: &[u8], stride: usize) -> f64 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for pixel in pixels.chunks_exact(stride) {
        sum += 0.2126 * f64::from(pixel[0])
            + 0.7152 * f64::from(pixel[1])
            + 0.0722 * f64::from(pixel[2]);
        count += 1.0;
    }
    if count > 0.0 { sum / count } else { 0.0 }
}

/// The first output of the rig: its name and logical size.
pub fn first_output() -> (String, f64, f64) {
    let monitor = common::monitors()
        .into_iter()
        .next()
        .expect("a monitor in the rig");
    let name = monitor["name"].as_str().expect("its name").to_owned();
    let scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let width = monitor["width"].as_f64().unwrap_or(0.0) / scale;
    let height = monitor["height"].as_f64().unwrap_or(0.0) / scale;
    (name, width, height)
}

/// Writes the wallpaper's keys (`wallpaper-video`) and turns the screensaver off (its status still answers) in the
/// test's database before the shell starts.
pub fn write_settings(dir: &Path, wallpaper: &[(&str, Variant)]) {
    let client = common::dconf_client(dir);
    client
        .write(
            "/org/hyperde/shell/screensaver/enabled",
            Some(false.to_variant()),
        )
        .expect("a write");
    for (key, value) in wallpaper {
        client
            .write(
                &format!("/org/hyperde/shell/wallpaper-video/{key}"),
                Some(value.clone()),
            )
            .expect("a write");
    }
    let _ = client.sync();
}

/// The shell with the wallpaper's settings: the wallpaper on, `video`, on every screen.
pub fn start(name: &str, video: &Path) -> (common::RunningShell, PathBuf) {
    let dir = common::test_dir(name);
    let shell = start_in(&dir, video);
    (shell, dir)
}

/// [`start`] in a given test directory. The keys go in once the shell (and with it the test's dconf writer) runs: the
/// settings apply at once, so the wallpaper starts as it would after a change in the settings app.
pub fn start_in(dir: &Path, video: &Path) -> common::RunningShell {
    let settings = [
        ("enabled", true.to_variant()),
        ("video", video.display().to_string().to_variant()),
    ];
    let gamepads = dir.join("gamepads");
    std::fs::create_dir_all(gamepads.join("sys")).expect("an empty gamepad root");
    std::fs::create_dir_all(gamepads.join("dev")).expect("an empty gamepad root");
    let gamepads = gamepads.display().to_string();
    let shell = common::start_shell_in(
        dir,
        &[
            ("HYPER_SHELL_MODULES", MODULES),
            ("HYPER_SHELL_GAMEPAD_ROOT", &gamepads),
        ],
        Duration::from_secs(60),
    );
    write_settings(dir, &settings);
    shell
}

/// `screensaver status`'s `wallpaper` object.
pub fn wallpaper_status() -> Value {
    let (code, answer) = common::ipc(&["screensaver", "status"]);
    assert_eq!(code, 0, "screensaver status: {answer}");
    let status: Value =
        serde_json::from_str(answer.trim()).unwrap_or_else(|error| panic!("{error}: {answer}"));
    status["wallpaper"].clone()
}

/// Polls `condition` every 100 ms until it holds or `timeout` passes.
pub fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        sleep(Duration::from_millis(100));
    }
}

/// A pixel of an RGBA screenshot.
pub fn pixel(shot: &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 3] {
    let (width, _, data) = shot;
    let i = ((y * width + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
}

/// How many pixels of the screenshot are within `tolerance` of `colour`.
pub fn count_near(shot: &(u32, u32, Vec<u8>), colour: [u8; 3], tolerance: u8) -> usize {
    shot.2
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| (0..3).all(|channel| pixel[channel].abs_diff(colour[channel]) <= tolerance))
        .count()
}

/// `hyprctl ARGS` in the rig.
fn hyprctl(args: &[&str]) -> String {
    let program = std::env::var_os("HYPERTK_RIG_HYPRCTL")
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| "hyprctl".into());
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl in the rig");
    assert!(output.status.success(), "hyprctl {args:?} failed");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The variables of the rig a Wayland client needs.
fn client_env() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            [
                "WAYLAND_DISPLAY",
                "XDG_RUNTIME_DIR",
                "PATH",
                "LD_LIBRARY_PATH",
            ]
            .contains(&name.as_ref())
                || name.starts_with("VK_")
                || name.starts_with("MESA_")
        })
        .collect()
}

/// A fixture window (`hypertk-toplevel`), killed by its PID on drop.
pub struct Window {
    child: Child,
    class: String,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Window {
    /// A `hypertk-toplevel` of app id `class`, waited for until Hyprland lists it.
    pub fn open(class: &str) -> Window {
        let child = Command::new(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", class, "--title", class, "--color", "3060c0"])
        .args(["--size", "640x400", "--seconds", "120", "--shm"])
        .env_clear()
        .envs(client_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("hypertk-toplevel starts");
        let window = Window {
            child,
            class: class.to_owned(),
        };
        assert!(
            wait_for(Duration::from_secs(20), || window.client().is_some()),
            "{class} mapped"
        );
        window
    }

    /// The window as `hyprctl clients -j` lists it.
    pub fn client(&self) -> Option<Value> {
        let text = hyprctl(&["-j", "clients"]);
        serde_json::from_str::<Value>(&text)
            .ok()?
            .as_array()?
            .iter()
            .find(|client| client["class"].as_str() == Some(self.class.as_str()))
            .cloned()
    }

    /// The monitor it is on (`hyprctl clients -j`'s `monitor` id, mapped to the monitor's name).
    pub fn monitor(&self) -> Option<String> {
        let id = self.client()?["monitor"].as_i64()?;
        common::monitors()
            .into_iter()
            .find(|monitor| monitor["id"].as_i64() == Some(id))
            .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
    }

    /// `hl.dsp.window.fullscreen({ mode = "fullscreen", action })`, waited for until Hyprland reports `expected`.
    pub fn fullscreen(&self, action: &str, expected: i64) {
        let call = format!(
            r#"hl.dsp.window.fullscreen({{ mode = "fullscreen", action = "{action}", window = "class:^{}$" }})"#,
            self.class
        );
        assert_eq!(
            hyprctl(&["dispatch", &call]).trim(),
            "ok",
            "dispatch {call}"
        );
        assert!(
            wait_for(Duration::from_secs(10), || {
                self.client()
                    .and_then(|client| client["fullscreen"].as_i64())
                    == Some(expected)
            }),
            "{} in fullscreen mode {expected}",
            self.class
        );
    }
}
