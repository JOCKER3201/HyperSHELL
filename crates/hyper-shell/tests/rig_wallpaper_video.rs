// hyper-shell, no QML counterpart: the video wallpaper in the rig (docs/SHELL-P5.md, "Tests", p5-wallpaper-video): the
// shell with `HYPER_SHELL_MODULES=Wallpaper,Screensaver`, the wallpaper's settings written into the test's
// hyper-shell.lua, test videos made by the system's ffmpeg (testsrc2, 320 × 180, 30 frames; H.264, H.265, AV1, and HDR10 H.265)
// played on the real GPU (`HYPERTK_TEST_REAL_GPU=1`), the notice for a missing file and an unplayable one (any GPU),
// and the pause under a fullscreen window (`hypertk-toplevel`); an HDR10 video on an output the rig's HyperWM runs in
// its HDR preset (`cm = "hdr"`, its support forced on, the rig having no HDR display) takes the HDR path. Expected
// pictures are ffmpeg's own software decoding of the same files; expected texts and colours are mpvbackground's
// (crates/daemon/src/notice.rs); `status` is mpvbackground's `wallpaper` object. Nothing here comes from running the
// code under test.
//
// Run: cargo test --offline -p hyper-shell --test rig_wallpaper_video -- --ignored --test-threads=1, with
// HYPERTK_RIG_HYPERCTL set (every shell start is a rig of its own, tests/common)
// (`HYPERTK_TOPLEVEL` for the fullscreen window, `HYPERTK_TEST_REAL_GPU=1` for the videos).
//
// Owner: p5-wallpaper-video.

mod common;
mod wallpaper_video_support;

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use hypertk::gvariant::ToVariant;
use wallpaper_video_support::{
    Codec, NOT_SHOWN, STALLED, Window, colours_near, count_near, decode_rgb, decode_tone_mapped,
    device_failure, distance_to, encode, encode_hdr, external_image_handed_over, first_output,
    mean_luma, pixel, real_gpu, start, start_in, start_without_video, steady_frames_handed_over,
    wait_for, wallpaper_status, write_settings, write_video_settings,
};

/// The notice's title and detail colours (mpvbackground's `B0B0B0` and `787878`).
const TITLE: [u8; 3] = [0xB0, 0xB0, 0xB0];
const DETAIL: [u8; 3] = [0x78, 0x78, 0x78];

/// Waits until the wallpaper's view covers `output` (`shown_on` lists it).
fn wait_until_shown(output: &str, shell: &common::RunningShell) {
    assert!(
        wait_for(Duration::from_secs(20), || {
            wallpaper_status()["shown_on"]
                .as_array()
                .is_some_and(|screens| screens.iter().any(|screen| screen.as_str() == Some(output)))
        }),
        "the wallpaper video is not shown on {output}: {}\n{}",
        wallpaper_status(),
        shell.log_text()
    );
}

/// A screenshot of `output` taken after the wallpaper has been drawn.
fn screenshot(output: &str) -> (u32, u32, Vec<u8>) {
    common::screenshot(output)
}

/// Points around the picture's centre, as fractions of the screen (the video fills the 16:9 output): beside the very
/// centre, where the rig's cursor sits and testsrc2 has the edge between two bars.
const CENTRE_POINTS: [(f64, f64); 5] = [
    (0.47, 0.5),
    (0.53, 0.5),
    (0.47, 0.44),
    (0.53, 0.56),
    (0.44, 0.5),
];

/// How many of the centre points show a colour of ffmpeg's decoding near the same point of the frame (12 per channel,
/// 2 source pixels around), and what they showed.
fn centre_matches(shot: &(u32, u32, Vec<u8>), frames: &[Vec<u8>]) -> (usize, Vec<([u8; 3], u8)>) {
    let seen: Vec<([u8; 3], u8)> = CENTRE_POINTS
        .iter()
        .map(|&(fx, fy)| {
            let colour = pixel(
                shot,
                (fx * f64::from(shot.0)) as u32,
                (fy * f64::from(shot.1)) as u32,
            );
            (
                colour,
                distance_to(&colours_near(frames, fx, fy, 2), colour),
            )
        })
        .collect();
    (
        seen.iter().filter(|(_, distance)| *distance <= 12).count(),
        seen,
    )
}

/// The embedded video path's failure lines (wallpaper/video/embedded.rs, wallpaper/video/mod.rs): a host that takes no
/// external image, or a player that could not be made, leaves the still wallpaper or black. A device that comes after
/// the shell's start is no failure while it comes ([`device_failure`]).
const NOT_PLAYED: [&str; 2] = ["; the still wallpaper shows", "; the screen shows black"];

/// The video went to the compositor as an external image on every output: the device was there for the video
/// backend, and no failure line of the embedded path.
fn assert_external_image(shell: &common::RunningShell) {
    let log = shell.log_text();
    if let Some(reason) = device_failure(&log) {
        panic!("{reason}:\n{log}");
    }
    for line in NOT_PLAYED {
        assert!(!log.contains(line), "{line:?}:\n{log}");
    }
}

/// The picture on `output` is not the video (`what` says what was seen): the failure says from the shell's log whether
/// the player kept handing frames to HyperWM (HyperWM does not show them), stalled after its first frame (shell side)
/// or handed none.
fn not_shown(output: &str, what: &str, shell: &common::RunningShell) -> ! {
    let log = shell.log_text();
    if steady_frames_handed_over(&log, output, "wallpaper") {
        panic!("{output}: {NOT_SHOWN}: {what}\n{log}");
    }
    if external_image_handed_over(&log, output, "wallpaper") {
        panic!("{output}: {STALLED}: {what}\n{log}");
    }
    panic!("{output}: {what}; the shell handed no external image to HyperWM\n{log}");
}

/// The video plays on `output`: two screenshots 1 s apart differ, and the centre shows colours of ffmpeg's decoding of
/// the file (most of the centre points: an edge of a moving object, scaled up, blends two colours).
fn assert_plays(output: &str, video: &Path, shell: &common::RunningShell) {
    assert_external_image(shell);
    let frames = decode_rgb(video);
    assert_eq!(
        frames.len(),
        wallpaper_video_support::FRAMES as usize,
        "ffmpeg decodes every frame"
    );
    // Up to 10 s for the first frames (probe, device, session).
    let mut last = Vec::new();
    let shown = wait_for(Duration::from_secs(10), || {
        let (matching, seen) = centre_matches(&screenshot(output), &frames);
        last = seen;
        matching >= 3
    });
    if !shown {
        not_shown(
            output,
            &format!("the centre {last:?} does not show the video"),
            shell,
        );
    }
    let first = screenshot(output);
    sleep(Duration::from_secs(1));
    let second = screenshot(output);
    assert_ne!(first.2, second.2, "{output}: the picture does not move");
    let (matching, seen) = centre_matches(&second, &frames);
    println!("{output}: centre points (colour, distance) {seen:?}");
    assert!(
        matching >= 3,
        "{output}: the centre {seen:?} 1 s later does not show the video"
    );
}

fn plays(codec: Codec) {
    let test = format!("the_video_wallpaper_plays_on_the_real_gpu({codec:?})");
    if !real_gpu(&test) {
        return;
    }
    let dir = common::test_dir(&format!("wallpaper-video-{}", codec.log_name()));
    let Some(video) = encode(&dir, codec) else {
        return;
    };
    let shell = start_in(&dir, &video);
    let (output, _, _) = first_output();
    wait_until_shown(&output, &shell);
    assert!(
        wait_for(Duration::from_secs(15), || shell.log_text().contains(
            &format!("video {}: {}", video.display(), codec.log_name())
        )),
        "the probe found {}:\n{}",
        codec.log_name(),
        shell.log_text()
    );
    assert_plays(&output, &video, &shell);
    // The device and external-image lines of the start, for the reader of a passing run (`--nocapture`).
    for line in shell.log_text().lines().filter(|line| {
        line.contains("compositor's device")
            || line.contains("cannot take images")
            || line.contains("video: external image ")
    }) {
        println!("{line}");
    }
    let status = wallpaper_status();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["notice"], serde_json::Value::Null);
    assert_eq!(status["video"], video.display().to_string());
    assert_eq!(status["video_hdr"], false);
    assert_eq!(status["paused_on"], serde_json::json!([]));
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_video_wallpaper_plays_on_the_real_gpu_h264() {
    plays(Codec::H264);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_video_wallpaper_plays_on_the_real_gpu_h265() {
    plays(Codec::H265);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_video_wallpaper_plays_on_the_real_gpu_av1() {
    plays(Codec::Av1);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_missing_file_shows_the_notice() {
    let dir = common::test_dir("wallpaper-video-missing");
    let missing = dir.join("no-such-video.mp4");
    let shell = start_in(&dir, &missing);
    let (output, _, _) = first_output();
    wait_until_shown(&output, &shell);
    let status = wallpaper_status();
    assert_eq!(
        status["notice"],
        format!("Video file not found ({})", missing.display()),
        "{status}"
    );
    assert_eq!(status["video_hdr"], false);
    // The notice on black: the title's and the details' colours, around one of the nine places.
    let mut counts = (0, 0);
    let drawn = wait_for(Duration::from_secs(10), || {
        let shot = screenshot(&output);
        counts = (count_near(&shot, TITLE, 2), count_near(&shot, DETAIL, 2));
        counts.0 > 20 && counts.1 > 20
    });
    assert!(
        drawn,
        "{output}: the notice's colours (title, details) {counts:?}\n{}",
        shell.log_text()
    );
    let shot = screenshot(&output);
    let (width, height) = (shot.0, shot.1);
    let near_a_place = |x: u32, y: u32| {
        let (fx, fy) = (
            f64::from(x) / f64::from(width),
            f64::from(y) / f64::from(height),
        );
        (0.2..=0.8).contains(&fx) && (0.25..=0.75).contains(&fy)
    };
    let mut title_pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            if (0..3).all(|c| pixel(&shot, x, y)[c].abs_diff(TITLE[c]) <= 2) {
                title_pixels.push((x, y));
            }
        }
    }
    let near = title_pixels
        .iter()
        .filter(|(x, y)| near_a_place(*x, *y))
        .count();
    assert!(
        near * 10 >= title_pixels.len() * 9,
        "the title is near the middle ({near} of {})",
        title_pixels.len()
    );
    // Black around it: the corners of the middle band.
    assert_eq!(
        pixel(&shot, width / 10, height / 2),
        [0, 0, 0],
        "black beside the notice"
    );
    assert!(
        shell
            .log_text()
            .contains("does not exist; the wallpaper shows a notice")
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn an_unsupported_format_shows_the_notice() {
    let dir = common::test_dir("wallpaper-video-unsupported");
    // A file that is no video: the probe finds no container.
    let file = dir.join("not-a-video.mp4");
    std::fs::write(&file, b"this is plain text, not a video file\n").expect("the file");
    let shell = start_in(&dir, &file);
    let (output, _, _) = first_output();
    wait_until_shown(&output, &shell);
    assert!(
        wait_for(Duration::from_secs(15), || wallpaper_status()["notice"]
            .as_str()
            .is_some_and(|notice| notice.starts_with(&format!(
                "Video format not supported ({}: ",
                file.display()
            )))),
        "the notice: {}\n{}",
        wallpaper_status(),
        shell.log_text()
    );
    assert!(
        shell
            .log_text()
            .contains(&format!("video {} cannot be played: ", file.display())),
        "{}",
        shell.log_text()
    );
    let mut counts = (0, 0);
    assert!(
        wait_for(Duration::from_secs(10), || {
            let shot = screenshot(&output);
            counts = (count_near(&shot, TITLE, 2), count_near(&shot, DETAIL, 2));
            counts.0 > 20 && counts.1 > 20
        }),
        "{output}: the notice's colours {counts:?}"
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn it_pauses_under_a_fullscreen_window() {
    let dir = common::test_dir("wallpaper-video-fullscreen");
    // A video when the GPU may decode it; else a missing file, which covers the screen all the same.
    let video = if std::env::var("HYPERTK_TEST_REAL_GPU").is_ok_and(|value| value == "1") {
        encode(&dir, Codec::H264).unwrap_or_else(|| dir.join("missing.mp4"))
    } else {
        dir.join("missing.mp4")
    };
    let shell = start_in(&dir, &video);
    let window = Window::open("org.example.RigWallpaperFullscreen");
    let output = window.monitor().expect("the window's monitor");
    wait_until_shown(&output, &shell);
    assert_eq!(
        wallpaper_status()["paused_on"],
        serde_json::json!([]),
        "plays beside a normal window"
    );
    window.fullscreen("set", 2);
    assert!(
        wait_for(Duration::from_secs(10), || wallpaper_status()["paused_on"]
            .as_array()
            .is_some_and(|screens| screens
                .iter()
                .any(|screen| screen.as_str() == Some(&output)))),
        "paused under the fullscreen window: {}\n{}",
        wallpaper_status(),
        shell.log_text()
    );
    window.fullscreen("unset", 0);
    assert!(
        wait_for(Duration::from_secs(10), || wallpaper_status()["paused_on"]
            == serde_json::json!([])),
        "playing again: {}",
        wallpaper_status()
    );
    drop(window);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn an_hdr_video_on_an_sdr_output_is_tone_mapped() {
    if !real_gpu("an_hdr_video_on_an_sdr_output_is_tone_mapped") {
        return;
    }
    let dir = common::test_dir("wallpaper-video-hdr");
    let Some(video) = encode_hdr(&dir) else {
        return;
    };
    let shell = start_in(&dir, &video);
    let (output, _, _) = first_output();
    wait_until_shown(&output, &shell);
    assert!(
        wait_for(Duration::from_secs(15), || wallpaper_status()["video_hdr"]
            == true),
        "the probe says HDR: {}\n{}",
        wallpaper_status(),
        shell.log_text()
    );
    assert!(
        shell
            .log_text()
            .contains(&format!("video {}: hevc, HDR", video.display()))
    );
    let Some(reference) = decode_tone_mapped(&video) else {
        return;
    };
    let expected = reference
        .iter()
        .map(|frame| mean_luma(frame, 3))
        .sum::<f64>()
        / reference.len() as f64;
    // The picture fills the output (16:9 on 16:9) or is fitted on black: measure the video's own rectangle.
    sleep(Duration::from_secs(2));
    let shot = screenshot(&output);
    let (width, height) = (f64::from(shot.0), f64::from(shot.1));
    let scale = (width / f64::from(wallpaper_video_support::WIDTH))
        .min(height / f64::from(wallpaper_video_support::HEIGHT));
    let (w, h) = (
        f64::from(wallpaper_video_support::WIDTH) * scale,
        f64::from(wallpaper_video_support::HEIGHT) * scale,
    );
    let (x0, y0) = (((width - w) / 2.0) as u32, ((height - h) / 2.0) as u32);
    let mut pixels = Vec::new();
    for y in y0..y0 + h as u32 {
        let start = ((y * shot.0 + x0) * 4) as usize;
        pixels.extend_from_slice(&shot.2[start..start + (w as usize) * 4]);
    }
    let measured = mean_luma(&pixels, 4);
    println!("mean luma {measured:.1}, ffmpeg's tone-mapped decoding {expected:.1}");
    assert!(
        (measured - expected).abs() <= expected * 0.15,
        "mean luma {measured:.1}, ffmpeg's tone-mapped decoding {expected:.1} (15 %)"
    );
}

/// Turning the wallpaper off in the settings while the shell runs takes the views away.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn turning_it_off_removes_it() {
    let (shell, dir) = start("wallpaper-video-off", Path::new("/nonexistent/clip.mp4"));
    let (output, _, _) = first_output();
    wait_until_shown(&output, &shell);
    write_settings(&dir, &[("enabled", false.to_variant())]);
    assert!(
        wait_for(Duration::from_secs(10), || wallpaper_status()["shown_on"]
            == serde_json::json!([])),
        "{}",
        wallpaper_status()
    );
    let status = wallpaper_status();
    assert_eq!(status["enabled"], false);
    assert_eq!(status["notice"], serde_json::Value::Null);
}

/// An output of the rig's HyperWM in its HDR preset for the length of a test (a monitor rule with `cm` "hdr", 10 bits
/// and `supports_wide_color`/`supports_hdr` forced on: the rig's headless outputs have no EDID); the monitor rules as
/// they were when dropped.
struct HdrOutput {
    _rule: common::MonitorRule,
}

impl HdrOutput {
    fn new(name: &str) -> HdrOutput {
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("no monitor {name}"));
        let rule = common::MonitorRule::set(
            name,
            &format!(
                "{}, cm = \"hdr\", bitdepth = 10, supports_wide_color = 1, supports_hdr = 1",
                common::monitor_place(&monitor)
            ),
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
        HdrOutput { _rule: rule }
    }
}

/// docs/SHELL-P5.md section 7 (mpvbackground's "mpv options per screen" and `new_screen` line): an HDR video in
/// passthrough mode on an output whose colour description says PQ, with a compositor that describes PQ surfaces with
/// luminances, takes the HDR path (the frames handed to HyperWM as an external image tagged PQ/BT.2020); the SDR
/// output beside it the SDR path.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn an_hdr_video_on_an_hdr_output_takes_the_hdr_path() {
    if !real_gpu("an_hdr_video_on_an_hdr_output_takes_the_hdr_path") {
        return;
    }
    let dir = common::test_dir("wallpaper-video-hdr-output");
    let Some(video) = encode_hdr(&dir) else {
        return;
    };
    // The first output goes into HyperWM's HDR preset once the shell (HyperWM with the shell inside) runs, and only
    // then is the video turned on, so that its player is made for the output's PQ description (nothing here relies on
    // the wallpaper re-making a player when an output's description changes).
    let shell = start_without_video(&dir);
    let names: Vec<String> = common::monitors()
        .iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .collect();
    assert!(names.len() >= 2, "the rig has two outputs: {names:?}");
    let (hdr_name, sdr_name) = (names[0].clone(), names[1].clone());
    let hdr_output = HdrOutput::new(&hdr_name);
    write_video_settings(&dir, &video);
    wait_until_shown(&hdr_name, &shell);
    wait_until_shown(&sdr_name, &shell);
    let hdr_line = format!(
        "wallpaper video: {hdr_name}: playing {} (HDR path)",
        video.display()
    );
    let sdr_line = format!(
        "wallpaper video: {sdr_name}: playing {} (SDR path)",
        video.display()
    );
    assert!(
        wait_for(Duration::from_secs(15), || {
            let log = shell.log_text();
            log.contains(&hdr_line) && log.contains(&sdr_line)
        }),
        "{hdr_line:?} and {sdr_line:?}: {}\n{}",
        wallpaper_status(),
        shell.log_text()
    );
    let (_, answer) = common::ipc(&["screensaver", "status"]);
    let status: serde_json::Value =
        serde_json::from_str(answer.trim()).unwrap_or_else(|error| panic!("{error}: {answer}"));
    assert_eq!(
        status["color_management"], true,
        "the compositor describes PQ surfaces with luminances"
    );
    // Inside HyperWM the frames go to the compositor as the wallpaper window's external image
    // (`Host::set_external_image`, HyperTK's embedded video output): neither output fell back to the still wallpaper or
    // to black.
    assert_external_image(&shell);
    // The picture is there: the external image shows the video (not black) in the output's centre.
    sleep(Duration::from_secs(1));
    let shot = screenshot(&hdr_name);
    let luma = mean_luma(&shot.2, 4);
    println!("the HDR output's mean luma: {luma:.1}");
    if luma <= 10.0 {
        not_shown(
            &hdr_name,
            &format!("the HDR output is black (mean luma {luma:.1})"),
            &shell,
        );
    }
    drop(shell);
    drop(hdr_output);
}
