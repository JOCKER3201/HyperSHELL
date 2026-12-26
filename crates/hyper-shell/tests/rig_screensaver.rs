// hyper-shell, no QML counterpart: rig tests of the screensaver (docs/SHELL-P5.md sections 9, 11 and 16): the idle
// policy shows it after its timeout on every output and pointer motion from `hypertk-pointer` dismisses it; without a
// video it shows mpvbackground's notice (B0B0B0 and 787878 text on black at one of the nine places, the cursor hidden
// over it); the IPC target's
// answers; manual control ignores input; an output that appears while it is shown gets a surface and one that goes
// loses it (headless outputs made with `hyprctl output create headless`); on a GPU with Vulkan Video decoding
// (`HYPERTK_TEST_REAL_GPU=1`) an H.264 video made with the system's ffmpeg plays, its colours those of ffmpeg's own
// decoding, and an HDR10 one takes the HDR path on an output the rig's Hyprland runs in its HDR preset (`cm = "hdr"`,
// support forced on: the rig has no HDR display).
//
// Run in the rig (its own instance): HYPERTK_RIG_HYPRLAND=<Hyprland> cargo xtask rig run --instance p5-screensaver --
// cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1, with the helper program as
// `HYPERTK_POINTER`.
//
// Owner: p5-screensaver.

mod common;
mod screensaver_support;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use hypertk::gvariant::{ToVariant, Variant};

use screensaver_support::{
    call, decoded_frames, first_monitor, make_video, monitor_names, near, pixel, pointer_moves,
    quiet_idle, screensaver_layers, start, status, wait_for, write,
};

/// The notice's places (mpvbackground's notice.rs `POSITIONS`, as fractions of the width and height).
const POSITIONS: [(f64, f64); 9] = [
    (0.50, 0.50),
    (0.42, 0.38),
    (0.58, 0.62),
    (0.40, 0.60),
    (0.60, 0.40),
    (0.45, 0.66),
    (0.55, 0.34),
    (0.38, 0.50),
    (0.62, 0.50),
];
/// mpvbackground's notice colours: the title B0B0B0, the details 787878.
const TITLE: [u8; 3] = [0xB0, 0xB0, 0xB0];
const DETAIL: [u8; 3] = [0x78, 0x78, 0x78];

fn key(name: &str, value: Variant) -> (String, Variant) {
    (name.to_owned(), value)
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run --instance p5-screensaver -- cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1"]
fn the_idle_policy_starts_it_and_input_dismisses_it() {
    let shell = start("Wallpaper,Idle,Screensaver", &quiet_idle(2));
    let outputs = monitor_names();
    let shown = wait_for(Duration::from_secs(10), || {
        screensaver_layers() == outputs && status()["state"] == "shown"
    });
    assert!(
        shown,
        "not shown on {outputs:?} within 10 s: {:?} {}\n{}",
        screensaver_layers(),
        status(),
        shell.log_text()
    );
    assert_eq!(status()["forced"], false);
    assert!(
        shell
            .log_text()
            .contains("screensaver: shown (idle timeout)")
    );
    // The dismiss watch has its quiet second, then a motion of 40 px dismisses.
    sleep(Duration::from_millis(1500));
    let mut pointer = pointer_moves(3, 40.0, 0);
    let gone = wait_for(Duration::from_secs(3), || {
        screensaver_layers().is_empty() && status()["state"] == "waiting"
    });
    // Not back within the next 1.5 s (a whole timeout of 2 s counts again from the last input).
    let back = gone
        && wait_for(Duration::from_millis(1500), || {
            !screensaver_layers().is_empty()
        });
    let _ = pointer.wait();
    assert!(
        gone,
        "input did not dismiss it: {}\n{}",
        status(),
        shell.log_text()
    );
    assert!(!back, "back too soon: {}", shell.log_text());
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run --instance p5-screensaver -- cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1"]
fn the_notice_shows_without_a_video() {
    let shell = start("Screensaver", &[]);
    assert_eq!(call("run"), "ok");
    let (output, _, _) = first_monitor();
    assert!(
        wait_for(Duration::from_secs(5), || screensaver_layers()
            .contains(&output)),
        "no window on {output}: {}",
        shell.log_text()
    );
    assert_eq!(status()["notice"], "No video selected");
    // The pointer enters the window with one motion (the first motion after entering never dismisses): the cursor is
    // hidden over it.
    let mut pointer = pointer_moves(1, 100.0, 3000);
    sleep(Duration::from_millis(1600));
    assert_eq!(status()["state"], "shown", "one motion does not dismiss it");
    // Taken while the virtual pointer is still on the seat.
    let (width, height, rgba) = common::screenshot(&output);
    let _ = pointer.wait();
    // Black but for grey text: every pixel grey and no brighter than the title; both colours present.
    let mut lit = Vec::new();
    let (mut title, mut detail) = (0, 0);
    for y in 0..height {
        for x in 0..width {
            let [r, g, b] = pixel(width, &rgba, x, y);
            assert!(
                r.abs_diff(g) <= 3 && g.abs_diff(b) <= 3 && r <= TITLE[0] + 3,
                "a pixel that is not the notice's at ({x}, {y}): {r:02x}{g:02x}{b:02x}"
            );
            if r > 8 {
                lit.push((x, y));
            }
            if near([r, g, b], TITLE, 3) {
                title += 1;
            }
            if near([r, g, b], DETAIL, 3) {
                detail += 1;
            }
        }
    }
    assert!(
        title > 20,
        "the title colour B0B0B0 is missing ({title} pixels)"
    );
    assert!(
        detail > 20,
        "the detail colour 787878 is missing ({detail} pixels)"
    );
    // The text's middle sits around one of the nine places.
    let (min_x, max_x) = lit
        .iter()
        .fold((u32::MAX, 0), |(lo, hi), (x, _)| (lo.min(*x), hi.max(*x)));
    let (min_y, max_y) = lit
        .iter()
        .fold((u32::MAX, 0), |(lo, hi), (_, y)| (lo.min(*y), hi.max(*y)));
    let centre = (
        f64::from(min_x + max_x) / 2.0 / f64::from(width),
        f64::from(min_y + max_y) / 2.0 / f64::from(height),
    );
    assert!(
        POSITIONS
            .iter()
            .any(|(px, py)| (centre.0 - px).abs() < 0.03 && (centre.1 - py).abs() < 0.04),
        "the notice's middle {centre:?} is at none of the places"
    );
    assert_eq!(call("kill"), "ok");
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run --instance p5-screensaver -- cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1"]
fn commands_through_ipc() {
    let shell = start("Idle,Screensaver", &quiet_idle(0));
    let outputs = monitor_names();
    assert_eq!(status()["state"], "waiting");
    assert_eq!(call("run"), "ok");
    assert!(wait_for(Duration::from_secs(5), || screensaver_layers() == outputs));
    let now = status();
    assert_eq!(now["state"], "shown");
    assert_eq!(now["forced"], true);
    assert_eq!(now["shown_on"], serde_json::json!(outputs));
    assert_eq!(now["idle_timeout_secs"], 0);
    assert_eq!(call("kill"), "ok");
    assert!(wait_for(Duration::from_secs(3), || screensaver_layers().is_empty()));
    assert_eq!(status()["state"], "waiting");
    assert_eq!(call("toggle"), "ok");
    assert_eq!(status()["state"], "shown");
    assert_eq!(call("toggle"), "ok");
    assert_eq!(status()["state"], "waiting");
    assert_eq!(call("preview"), "ok");
    assert_eq!(status()["state"], "shown");
    assert_eq!(call("reload"), "ok");
    assert_eq!(status()["state"], "shown", "a reload keeps it shown");
    assert_eq!(status()["forced"], true);
    assert_eq!(call("kill"), "ok");
    // Turned off in the settings: what would show it is refused.
    write(&shell, &[key("screensaver/enabled", false.to_variant())]);
    assert!(wait_for(
        Duration::from_secs(3),
        || status()["screensaver_enabled"] == false
    ));
    let refusal = "error: the screensaver is turned off in the settings";
    assert_eq!(call("run"), refusal);
    assert_eq!(call("toggle"), refusal);
    assert_eq!(call("preview"), refusal);
    assert_eq!(call("kill"), "ok");
    assert_eq!(call("reload"), "ok");
    assert_eq!(status()["state"], "waiting");
    assert!(screensaver_layers().is_empty());
    assert!(
        shell
            .log_text()
            .contains("screensaver: activate request refused")
    );
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run --instance p5-screensaver -- cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1"]
fn manual_control_ignores_input() {
    let shell = start(
        "Idle,Screensaver",
        &[
            quiet_idle(0),
            vec![key("screensaver/manual-control", true.to_variant())],
        ]
        .concat(),
    );
    assert!(wait_for(
        Duration::from_secs(3),
        || status()["manual_control"] == true
    ));
    assert_eq!(call("run"), "ok");
    assert!(wait_for(Duration::from_secs(5), || !screensaver_layers().is_empty()));
    sleep(Duration::from_millis(1500));
    let mut pointer = pointer_moves(10, 40.0, 500);
    let _ = pointer.wait();
    sleep(Duration::from_millis(500));
    assert_eq!(
        status()["state"],
        "shown",
        "input does not hide it: {}",
        shell.log_text()
    );
    assert!(!screensaver_layers().is_empty());
    assert_eq!(call("kill"), "ok");
    assert!(wait_for(Duration::from_secs(3), || screensaver_layers().is_empty()));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run --instance p5-screensaver -- cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1"]
fn the_video_plays_on_the_real_gpu() {
    if std::env::var_os("HYPERTK_TEST_REAL_GPU").is_none_or(|value| value != "1") {
        println!("skipped: needs HYPERTK_TEST_REAL_GPU=1");
        return;
    }
    let dir = common::test_dir("rig-screensaver-video");
    let video = dir.join("testsrc2.mp4");
    if !make_video(&video, "320x180", 30, &["libx264"]) {
        println!("skipped: the system's ffmpeg cannot make an H.264 video");
        return;
    }
    let shell = start(
        "Screensaver",
        &[key(
            "screensaver/video",
            video.display().to_string().to_variant(),
        )],
    );
    let path = video.display().to_string();
    assert!(wait_for(Duration::from_secs(5), || status()["video"]
        .as_str()
        == Some(path.as_str())));
    assert_eq!(call("run"), "ok");
    let (output, _, _) = first_monitor();
    assert!(wait_for(Duration::from_secs(5), || screensaver_layers()
        .contains(&output)));
    assert!(
        wait_for(Duration::from_secs(10), || status()["notice"].is_null()),
        "a notice instead of the video: {}\n{}",
        status(),
        shell.log_text()
    );
    sleep(Duration::from_secs(2));
    // 500 ms apart: the 30-frame loop lasts 1.2 s at the file's 25 frames per second, 1 s at 30; a screenshot a
    // second later can show the same frame again.
    let (width, height, first) = common::screenshot(&output);
    sleep(Duration::from_millis(500));
    let (_, _, second) = common::screenshot(&output);
    assert_ne!(
        first,
        second,
        "the video does not move:\n{}",
        shell.log_text()
    );
    // The colours are among those of ffmpeg's own decoding of the file (the frame fills the 16:9 output). The places
    // are inside testsrc2's bars, away from their edges, where the scaling filter blends neighbours: the centre
    // itself is the edge between two bars.
    let frames = decoded_frames(&video, 320, 180);
    assert_eq!(frames.len(), 30);
    for (vx, vy) in [(200u32, 60u32), (100, 60), (40, 120), (160, 90)] {
        let colours: Vec<[u8; 3]> = frames
            .iter()
            .map(|frame| {
                let at = ((vy * 320 + vx) * 3) as usize;
                [frame[at], frame[at + 1], frame[at + 2]]
            })
            .collect();
        let sx = ((f64::from(vx) + 0.5) * f64::from(width) / 320.0) as u32;
        let sy = ((f64::from(vy) + 0.5) * f64::from(height) / 180.0) as u32;
        if (vx, vy) == (160, 90) {
            // The centre: a blend of the two bars' colours (yellow and blue).
            let centre = pixel(width, &first, sx, sy);
            assert!(
                centre[2] > 128,
                "the centre {centre:?} is not near the blue bar's edge"
            );
            continue;
        }
        for shot in [&first, &second] {
            let seen = pixel(width, shot, sx, sy);
            assert!(
                colours.iter().any(|colour| near(*colour, seen, 12)),
                "({sx}, {sy}) shows {seen:?}, none of the decoded colours at ({vx}, {vy}) {colours:?}"
            );
        }
    }
    assert_eq!(status()["state"], "shown");
    assert_eq!(call("kill"), "ok");
}

/// `hyprctl ARGS` in the rig (its program from `HYPERTK_RIG_HYPRCTL`, else `PATH`), with only the rig's variables.
fn hyprctl(args: &[&str]) -> String {
    let program = std::env::var_os("HYPERTK_RIG_HYPRCTL")
        .filter(|program| !program.is_empty())
        .map_or_else(|| PathBuf::from("hyprctl"), PathBuf::from);
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| {
            matches!(
                name.to_str(),
                Some(
                    "PATH" | "XDG_RUNTIME_DIR" | "HYPRLAND_INSTANCE_SIGNATURE" | "WAYLAND_DISPLAY"
                )
            )
        }))
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl runs");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A headless output of the rig's Hyprland for the length of a test (removed when dropped, also when the test fails).
struct ExtraOutput {
    name: &'static str,
}

impl ExtraOutput {
    fn create(name: &'static str) -> ExtraOutput {
        let answer = hyprctl(&["output", "create", "headless", name]);
        let output = ExtraOutput { name };
        assert!(
            wait_for(Duration::from_secs(5), || monitor_names()
                .iter()
                .any(|monitor| monitor == name)),
            "hyprctl output create headless {name}: {answer}"
        );
        output
    }
}

impl Drop for ExtraOutput {
    fn drop(&mut self) {
        hyprctl(&["output", "remove", self.name]);
        let name = self.name;
        wait_for(Duration::from_secs(5), || {
            !monitor_names().iter().any(|monitor| monitor == name)
        });
    }
}

/// `status`'s `shown_on`, sorted.
fn shown_on() -> Vec<String> {
    let mut screens: Vec<String> = status()["shown_on"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|screen| screen.as_str().map(str::to_owned))
        .collect();
    screens.sort();
    screens
}

/// docs/SHELL-P5.md section 9 and mpvbackground's DESIGN.md ("Overlay surfaces": outputs that appear while Shown get
/// a surface; surfaces of outputs that go away are destroyed).
#[test]
#[ignore = "needs the rig: cargo xtask rig run --instance p5-screensaver -- cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1"]
fn outputs_that_come_and_go_while_shown() {
    const EXTRA: &str = "HTK-SAVER-EXTRA";
    let shell = start("Idle,Screensaver", &quiet_idle(0));
    let outputs = monitor_names();
    assert_eq!(call("run"), "ok");
    assert!(
        wait_for(Duration::from_secs(5), || screensaver_layers() == outputs),
        "{:?} {}\n{}",
        screensaver_layers(),
        status(),
        shell.log_text()
    );
    let mut with_extra = outputs.clone();
    with_extra.push(EXTRA.to_owned());
    with_extra.sort();
    let extra = ExtraOutput::create(EXTRA);
    assert!(
        wait_for(Duration::from_secs(5), || screensaver_layers()
            == with_extra
            && shown_on() == with_extra),
        "the new output got no surface: {:?} {}\n{}",
        screensaver_layers(),
        status(),
        shell.log_text()
    );
    assert_eq!(status()["state"], "shown");
    drop(extra);
    assert!(
        wait_for(Duration::from_secs(5), || screensaver_layers() == outputs
            && shown_on() == outputs),
        "{:?} {}",
        screensaver_layers(),
        status()
    );
    assert_eq!(status()["state"], "shown", "still shown on the others");
    // Hidden: an output that appears gets nothing.
    assert_eq!(call("kill"), "ok");
    assert!(wait_for(Duration::from_secs(3), || screensaver_layers().is_empty()));
    let extra = ExtraOutput::create(EXTRA);
    sleep(Duration::from_millis(500));
    assert!(
        screensaver_layers().is_empty(),
        "{:?}",
        screensaver_layers()
    );
    assert!(shown_on().is_empty());
    drop(extra);
}

/// An output of the rig's Hyprland in its HDR preset for the length of a test (Hyprland 0.57.2's `hl.monitor` with
/// `cm = "hdr"`, 10 bits and `supports_wide_color`/`supports_hdr` forced on: the rig's headless outputs have no EDID);
/// its own rule again when dropped.
struct HdrOutput {
    name: String,
    /// `mode`, `position` and `scale` of its rule now.
    place: String,
}

impl HdrOutput {
    fn new(name: &str) -> HdrOutput {
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("no monitor {name}"));
        let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
        let place = format!(
            "mode = \"{}x{}@60\", position = \"{}x{}\", scale = {}",
            number("width"),
            number("height"),
            number("x"),
            number("y"),
            number("scale")
        );
        let output = HdrOutput {
            name: name.to_owned(),
            place,
        };
        let rule = format!(
            "hl.monitor({{ output = \"{name}\", {}, cm = \"hdr\", bitdepth = 10, supports_wide_color = 1, \
             supports_hdr = 1 }})",
            output.place
        );
        assert_eq!(
            hyprctl(&["eval", &rule]).trim(),
            "ok",
            "hyprctl eval {rule}"
        );
        assert!(
            wait_for(Duration::from_secs(5), || common::monitors().iter().any(
                |monitor| {
                    monitor["name"].as_str() == Some(name)
                        && monitor["colorManagementPreset"].as_str() == Some("hdr")
                }
            )),
            "{name} is not in the HDR preset: {:?}",
            common::monitors()
        );
        output
    }
}

impl Drop for HdrOutput {
    fn drop(&mut self) {
        let rule = format!(
            "hl.monitor({{ output = \"{}\", {}, cm = \"srgb\", bitdepth = 8, supports_wide_color = 0, \
             supports_hdr = 0 }})",
            self.name, self.place
        );
        hyprctl(&["eval", &rule]);
    }
}

/// docs/SHELL-P5.md section 7 and mpvbackground's `new_screen` line (`{name}: screensaver playing {path} (HDR path)`):
/// on an output whose description says PQ an HDR10 video in passthrough mode takes the HDR path, the line says so
/// when the surface is made, and the player's subsurface passes the frames through; the SDR output beside it takes the
/// SDR path.
#[test]
#[ignore = "needs the rig: cargo xtask rig run --instance p5-screensaver -- cargo test --offline -p hyper-shell --test rig_screensaver -- --ignored --test-threads=1"]
fn an_hdr_video_takes_the_hdr_path_on_an_hdr_output() {
    if std::env::var_os("HYPERTK_TEST_REAL_GPU").is_none_or(|value| value != "1") {
        println!("skipped: needs HYPERTK_TEST_REAL_GPU=1");
        return;
    }
    let dir = common::test_dir("rig-screensaver-hdr");
    let video = dir.join("testsrc2-hdr10.mp4");
    let hdr10 = [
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
        "-an",
    ];
    if !make_video(&video, "320x180", 30, &hdr10) {
        println!("skipped: the system's ffmpeg cannot make an HDR10 H.265 video");
        return;
    }
    let names = monitor_names();
    assert!(names.len() >= 2, "the rig has two outputs: {names:?}");
    let (hdr_name, sdr_name) = (names[0].clone(), names[1].clone());
    let hdr_output = HdrOutput::new(&hdr_name);
    let shell = start(
        "Screensaver",
        &[key(
            "screensaver/video",
            video.display().to_string().to_variant(),
        )],
    );
    let path = video.display().to_string();
    assert!(wait_for(Duration::from_secs(5), || status()["video"]
        .as_str()
        == Some(path.as_str())));
    assert!(
        wait_for(Duration::from_secs(10), || status()["video_hdr"] == true),
        "the probe says HDR: {}\n{}",
        status(),
        shell.log_text()
    );
    assert_eq!(status()["color_management"], true);
    assert_eq!(call("run"), "ok");
    let hdr_line = format!("screensaver: {hdr_name}: playing {path} (HDR path)");
    let sdr_line = format!("screensaver: {sdr_name}: playing {path} (SDR path)");
    let passthrough = format!("video: {hdr_name}: the HDR path is in use (passthrough)");
    assert!(
        wait_for(Duration::from_secs(15), || {
            let log = shell.log_text();
            log.contains(&hdr_line) && log.contains(&sdr_line) && log.contains(&passthrough)
        }),
        "{hdr_line:?}, {sdr_line:?} and {passthrough:?}: {}\n{}",
        status(),
        shell.log_text()
    );
    assert!(
        !shell
            .log_text()
            .contains(&format!("video: {sdr_name}: the HDR path is in use")),
        "the SDR output stays tone mapped: {}",
        shell.log_text()
    );
    assert_eq!(call("kill"), "ok");
    assert!(wait_for(Duration::from_secs(3), || screensaver_layers().is_empty()));
    drop(shell);
    drop(hdr_output);
}
