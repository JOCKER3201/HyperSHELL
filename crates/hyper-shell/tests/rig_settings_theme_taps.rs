// hyper-shell, no QML counterpart: the rig test of the taps on the colour rows of Appearance > Style (docs/SETTINGS.md
// section 5.1): the accent swatches and the Colour source buttons tapped with `hypertk-pointer`, quickly and slowly,
// with a large theme image (a 4K-class picture) and without one, from either colour source. The settings window runs
// inside the shell, so a slow step on its thread stalls the whole shell and a press held up past the long-press time
// is no tap. The test checks that every tap lands in hyper-shell.lua (a reader evaluates the file again and again and
// records every value the seed takes), that the window's own colours (the layout report's `theme`) follow the last tap, and that the shell's
// thread keeps answering: a prober thread calls the shell's IPC (served on that thread) without pause and the longest
// answer is measured while the taps go on. The measurements are printed.
//
// A JPEG photograph can be given as `HYPER_SHELL_TEST_PHOTO` (the test makes a detailed 3840 x 2160 PNG otherwise).
//
// Run (every shell start makes a rig of its own, inside the test process): cargo test --offline -p hyper-shell
// --test rig_settings_theme_taps -- --ignored --test-threads=1, with `HYPERTK_RIG_HYPERCTL` set, the helper programs
// as `HYPERTK_POINTER`, and `HYPERTK_TEST_REAL_GPU=1` for the GPU.
//
// Owner: settings-system.

mod common;
mod settings_support;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep};
use std::time::{Duration, Instant};

use hyper_settings::pages::system::appearance::ACCENTS;
use hyper_settings::pages::system::appearance::preview::{role_in, role_table_for, source_of_seed};
use hypertk::gvariant::{ToVariant, Variant};
use settings_support::{
    CloseSettingsOnDrop, Rect, clients, layout, monitor_box, report_row, settings, wait_for, window,
};

/// A pointer-first desk (the rig has no touch screen).
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// The longest the shell's thread may be held up while the taps go on: a press held up longer than the long-press time
/// (400 ms) is no tap. The bound leaves room for the debug build on a software renderer on a shared machine.
const LONGEST_STALL: Duration = Duration::from_millis(350);

/// The shell's keys by their former dconf ids (`/org/hyperde/shell/…`), which the settings' rows keep.
fn shell_key(rest: &str) -> String {
    format!("/org/hyperde/shell/{rest}")
}

/// The shell with the settings, the layout report on.
fn start(dir: &Path) -> common::RunningShell {
    common::start_shell_in(
        dir,
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", "Settings"),
        ],
        Duration::from_secs(40),
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// The large image

fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0_u32; 256];
    for (n, entry) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *entry = c;
    }
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc = table[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
    out
}

/// A detailed opaque RGB PNG of `width` × `height` (waves and noise; stored deflate blocks, so no encoder is needed).
fn detailed_png(width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((width * 3 + 1) * height) as usize);
    let mut state = 0x2545_f491_u32;
    let mut noise = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state % 41) as f32 - 20.0
    };
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let (fx, fy) = (x as f32, y as f32);
            let r = 128.0 + 100.0 * (fx / 97.0).sin() + noise();
            let g = 110.0 + 90.0 * (fy / 61.0 + fx / 400.0).sin() + noise();
            let b = 140.0 + 80.0 * ((fx + fy) / 150.0).cos() + noise();
            raw.extend([r, g, b].map(|value| value.clamp(0.0, 255.0) as u8));
        }
    }
    let (mut a, mut sum) = (1_u32, 0_u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        sum = (sum + a) % 65_521;
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&((sum << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend(chunk(b"IHDR", &header));
    png.extend(chunk(b"IDAT", &zlib));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// The large theme image under the test's directory: `HYPER_SHELL_TEST_PHOTO` when given, else a detailed 4K PNG.
fn large_image(dir: &Path) -> PathBuf {
    let pictures = dir.join("pictures");
    std::fs::create_dir_all(&pictures).expect("the pictures directory");
    if let Some(photo) =
        std::env::var_os("HYPER_SHELL_TEST_PHOTO").filter(|photo| !photo.is_empty())
    {
        let target = pictures.join("photo.jpg");
        std::fs::copy(&photo, &target).expect("the photo is copied");
        return target;
    }
    let target = pictures.join("detailed-4k.png");
    std::fs::write(&target, detailed_png(3840, 2160)).expect("the large image");
    target
}

// ---------------------------------------------------------------------------------------------------------------------
// Measuring

/// Calls the shell's IPC without pause on a thread of its own; each answer's time and when it was asked.
struct Prober {
    stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<(Instant, Duration)>>>,
    thread: Option<JoinHandle<()>>,
}

impl Prober {
    fn start() -> Prober {
        let stop = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(Vec::new()));
        let thread = {
            let (stop, samples) = (stop.clone(), samples.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let asked = Instant::now();
                    let _ = common::settings_ipc(&["current"]);
                    samples
                        .lock()
                        .expect("the samples")
                        .push((asked, asked.elapsed()));
                    sleep(Duration::from_millis(5));
                }
            })
        };
        Prober {
            stop,
            samples,
            thread: Some(thread),
        }
    }

    /// The longest answer and the median one among the calls asked since `since`.
    fn since(&self, since: Instant) -> (Duration, Duration, usize) {
        let mut times: Vec<Duration> = self
            .samples
            .lock()
            .expect("the samples")
            .iter()
            .filter(|(asked, _)| *asked >= since)
            .map(|(_, took)| *took)
            .collect();
        times.sort();
        let longest = times.last().copied().unwrap_or_default();
        let median = times.get(times.len() / 2).copied().unwrap_or_default();
        (longest, median, times.len())
    }
}

impl Drop for Prober {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Reads a key of the shell's settings files every few milliseconds on a thread of its own (a fresh evaluation each
/// time) and records each value it takes, with when it was first seen.
struct KeyLog {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<(Instant, String)>>>,
    thread: Option<JoinHandle<()>>,
}

impl KeyLog {
    fn start(dir: &Path, path: &str) -> KeyLog {
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let thread = {
            let (stop, seen, dir, path) =
                (stop.clone(), seen.clone(), dir.to_owned(), path.to_owned());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let value = common::shell_setting(&dir, &path)
                        .and_then(|value| value.as_str().map(str::to_lowercase))
                        .unwrap_or_default();
                    let mut seen = seen.lock().expect("the values");
                    if seen.last().is_none_or(|(_, last)| *last != value) {
                        seen.push((Instant::now(), value));
                    }
                    drop(seen);
                    sleep(Duration::from_millis(3));
                }
            })
        };
        KeyLog {
            stop,
            seen,
            thread: Some(thread),
        }
    }

    /// The values seen since `since`, in order.
    fn since(&self, since: Instant) -> Vec<(Instant, String)> {
        self.seen
            .lock()
            .expect("the values")
            .iter()
            .filter(|(at, _)| *at >= since)
            .cloned()
            .collect()
    }

    /// The value now.
    fn last(&self) -> String {
        self.seen
            .lock()
            .expect("the values")
            .last()
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    }
}

impl Drop for KeyLog {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Tapping

/// Where on its output a window-local point of the settings window is.
fn on_output(point: (f64, f64)) -> (String, f64, f64) {
    let (window_x, window_y, _, _, output) = window().expect("the settings window is open");
    let (output_x, output_y, _, _) = monitor_box(&output);
    (
        output.clone(),
        (window_x - output_x + point.0).round(),
        (window_y - output_y + point.1).round(),
    )
}

/// The centre of a part of a row's control (window-local).
fn part_centre(id: &str, part: &str) -> (f64, f64) {
    let row = report_row(id).unwrap_or_else(|| panic!("the report has no row {id}"));
    Rect::of(&row["parts"][part])
        .unwrap_or_else(|| panic!("{id} has no part {part}: {row}"))
        .centre()
}

/// Taps window-local points in turn with one `hypertk-pointer` run: a move onto each, `settle` ms, a click, `gap` ms.
/// Returns when the last click was sent.
fn tap_points(points: &[(f64, f64)], settle: u64, gap: u64) -> Instant {
    let mut output_name = String::new();
    let mut steps: Vec<String> = Vec::new();
    for (index, point) in points.iter().enumerate() {
        let (output, x, y) = on_output(*point);
        output_name = output;
        // The pointer comes from beside the first target: a press where it rests already is not delivered.
        if index == 0 {
            steps.extend([
                "move".into(),
                (x - 30.0).to_string(),
                y.to_string(),
                "wait".into(),
                "100".into(),
            ]);
        }
        steps.extend([
            "move".into(),
            x.to_string(),
            y.to_string(),
            "wait".into(),
            settle.to_string(),
            "click".into(),
        ]);
        if index + 1 < points.len() {
            steps.extend(["wait".into(), gap.to_string()]);
        }
    }
    let (_, _, width, height) = monitor_box(&output_name);
    let status = common::rig_command(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ))
    .args(["--output", &output_name, "--extent"])
    .args([width.to_string(), height.to_string()])
    .args(["wait", "150"])
    .args(&steps)
    .status()
    .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
    Instant::now()
}

/// The colour a role has in the window now (the layout report's `theme`).
fn window_role(name: &str) -> String {
    layout()["theme"][name]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// `#rrggbb` of a role of the scheme the shell makes from an accent in the dark mode (tonal spot).
fn expected_primary(hex: &str) -> String {
    let table = role_table_for(source_of_seed(hex).expect("a seed"), "scheme-tonal-spot");
    let color = role_in(&table, "primary", true);
    let channel = |value: f32| (value * 255.0).round() as u32;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.r),
        channel(color.g),
        channel(color.b)
    )
}

fn write_setting(shell: &common::RunningShell, path: &str, value: Variant) {
    common::set_shell_setting(&shell.dir, path, value);
}

fn setting_text(shell: &common::RunningShell, path: &str) -> String {
    common::shell_setting(&shell.dir, path)
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Brings the seed row into view (the report lists rows beyond the visible part too).
fn reveal(id: &str) {
    let report = layout();
    let height = report["height"].as_f64().unwrap_or(f64::MAX);
    let hidden = report_row(id)
        .and_then(|row| Rect::of(&row["rect"]))
        .is_none_or(|rect| rect.y < 90.0 || rect.y + rect.height > height - 24.0);
    if hidden {
        assert_eq!(settings("open", &[id]), "", "reveal {id}");
        sleep(Duration::from_millis(1200));
    }
}

/// One burst over the nine swatches, `gap` ms between taps, starting from a seed none of them has: every tap lands in
/// hyper-shell.lua, in order; the window wears the last one's colours; the shell's thread keeps answering. Returns the label
/// with the longest answer of the IPC while the taps went on.
fn accent_burst(
    shell: &common::RunningShell,
    seeds: &KeyLog,
    prober: &Prober,
    label: &str,
    gap: u64,
) -> (String, Duration) {
    let seed = shell_key("seed-color");
    write_setting(shell, &seed, "#123456".to_variant());
    assert!(
        wait_for(Duration::from_secs(10), || seeds.last() == "#123456"),
        "{label}: the start seed"
    );
    reveal(&seed);
    let points: Vec<(f64, f64)> = (0..ACCENTS.len())
        .map(|index| part_centre(&seed, &format!("swatch{index}")))
        .collect();
    let started = Instant::now();
    let sent = tap_points(&points, 60, gap);
    let expected: Vec<String> = ACCENTS
        .iter()
        .map(|(_, _, hex)| (*hex).to_owned())
        .collect();
    let last = expected.last().cloned().expect("an accent");
    assert!(
        wait_for(Duration::from_secs(10), || seeds.last() == last),
        "{label}: the last tap lands: {:?} (IPC longest, median, calls: {:?})",
        seeds.since(started),
        prober.since(started)
    );
    let landed = seeds.since(started);
    let values: Vec<&String> = landed.iter().map(|(_, value)| value).collect();
    assert_eq!(
        values,
        expected.iter().collect::<Vec<_>>(),
        "{label}: every tap lands in hyper-shell.lua, in order"
    );
    let late = landed
        .last()
        .map_or(Duration::ZERO, |(at, _)| at.saturating_duration_since(sent));
    // The window's colours follow the last tap.
    let want = expected_primary(&last);
    assert!(
        wait_for(Duration::from_secs(5), || window_role("primary") == want),
        "{label}: the window wears the last accent: {} against {want}",
        window_role("primary")
    );
    let (longest, median, count) = prober.since(started);
    println!(
        "{label}: 9 taps {gap} ms apart: all landed; the last {late:?} after its click; IPC longest {longest:?}, median {median:?} ({count} calls)"
    );
    assert_eq!(
        setting_text(shell, &shell_key("theme-source")),
        "accent",
        "{label}: an accent tap picks the accent as the source"
    );
    (label.to_owned(), longest)
}

/// Taps the Colour source buttons in turn (`rounds` times From the wallpaper then Accent colour, `gap` ms apart): every
/// tap lands; returns the label with the longest IPC answer meanwhile.
fn source_switches(
    shell: &common::RunningShell,
    prober: &Prober,
    label: &str,
    rounds: usize,
    gap: u64,
) -> (String, Duration) {
    let source = shell_key("theme-source");
    reveal(&source);
    let wallpaper = part_centre(&source, "segment0");
    let accent = part_centre(&source, "segment1");
    let points: Vec<(f64, f64)> = (0..rounds).flat_map(|_| [wallpaper, accent]).collect();
    let log = KeyLog::start(&shell.dir, &source);
    sleep(Duration::from_millis(100));
    let started = Instant::now();
    tap_points(&points, 60, gap);
    assert!(
        wait_for(Duration::from_secs(10), || log.since(started).len()
            >= rounds * 2),
        "{label}: every switch lands: {:?} (IPC longest, median, calls: {:?})",
        log.since(started),
        prober.since(started)
    );
    let values: Vec<String> = log
        .since(started)
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    let expected: Vec<String> = (0..rounds)
        .flat_map(|_| ["wallpaper".to_owned(), "accent".to_owned()])
        .collect();
    assert_eq!(values, expected, "{label}: the switches land in order");
    sleep(Duration::from_millis(300));
    let (longest, median, count) = prober.since(started);
    println!(
        "{label}: {} switches {gap} ms apart: all landed; IPC longest {longest:?}, median {median:?} ({count} calls)",
        rounds * 2
    );
    (label.to_owned(), longest)
}

// ---------------------------------------------------------------------------------------------------------------------
// The test

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_settings_theme_taps -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn every_tap_on_the_colour_rows_lands_at_once_with_a_large_theme_image_or_none() {
    let dir = common::test_dir("rig-settings-theme-taps");
    let image = large_image(&dir);
    let shell = start(&dir);
    let _close = CloseSettingsOnDrop;
    let seed = shell_key("seed-color");
    let source = shell_key("theme-source");
    let theme_image = shell_key("theme-wallpaper");
    // The still wallpaper is the large image: the shell keeps it as the theme's (as the colours' image).
    write_setting(
        &shell,
        &shell_key("wallpaper"),
        image.display().to_string().to_variant(),
    );
    assert!(
        wait_for(Duration::from_secs(20), || setting_text(
            &shell,
            &theme_image
        ) == image.display().to_string()),
        "the shell keeps the image as the theme's: {:?}",
        setting_text(&shell, &theme_image)
    );
    write_setting(&shell, &source, "accent".to_variant());
    assert_eq!(settings("open", &["appearance/style"]), "");
    assert!(
        wait_for(Duration::from_secs(20), || clients().len() == 1
            && layout()["page"] == "appearance/style"),
        "the window shows Appearance > Style: {}",
        layout()
    );
    sleep(Duration::from_millis(800));
    assert!(
        layout()["theme"]["primary"].is_string(),
        "the layout report has the window's theme: {}",
        layout()["theme"]
    );
    let seeds = KeyLog::start(&shell.dir, &seed);
    let prober = Prober::start();
    sleep(Duration::from_millis(500));
    // With the image kept and the accent as the source: slowly, then quickly; the Colour source switched to
    // the wallpaper and back, slowly and quickly.
    let mut stalls: Vec<(String, Duration)> = vec![
        accent_burst(&shell, &seeds, &prober, "image, accent, slow", 700),
        accent_burst(&shell, &seeds, &prober, "image, accent, quick", 120),
        source_switches(&shell, &prober, "image, switches, slow", 2, 900),
        source_switches(&shell, &prober, "image, switches, quick", 3, 150),
    ];
    // From the wallpaper, then accent taps (the first one picks the accent).
    write_setting(&shell, &source, "wallpaper".to_variant());
    sleep(Duration::from_millis(1500));
    stalls.push(accent_burst(
        &shell,
        &seeds,
        &prober,
        "image, from wallpaper, quick",
        120,
    ));
    // Palette style changes while the colours come from the image.
    write_setting(&shell, &source, "wallpaper".to_variant());
    sleep(Duration::from_millis(1500));
    let started = Instant::now();
    for palette in [
        "scheme-vibrant",
        "scheme-tonal-spot",
        "scheme-expressive",
        "scheme-tonal-spot",
    ] {
        write_setting(&shell, &shell_key("color-scheme"), palette.to_variant());
        sleep(Duration::from_millis(300));
    }
    let (longest, median, _) = prober.since(started);
    println!("image, from wallpaper, palette changes: IPC longest {longest:?}, median {median:?}");
    stalls.push(("image, palette changes".to_owned(), longest));

    // Without a theme image: the same taps.
    write_setting(&shell, &shell_key("wallpaper"), "".to_variant());
    assert!(
        wait_for(Duration::from_secs(20), || setting_text(
            &shell,
            &theme_image
        )
        .is_empty()),
        "no theme image: {:?}",
        setting_text(&shell, &theme_image)
    );
    write_setting(&shell, &source, "accent".to_variant());
    sleep(Duration::from_millis(800));
    stalls.push(accent_burst(
        &shell,
        &seeds,
        &prober,
        "no image, accent, quick",
        120,
    ));
    stalls.push(source_switches(
        &shell,
        &prober,
        "no image, switches, quick",
        3,
        150,
    ));
    write_setting(&shell, &source, "wallpaper".to_variant());
    sleep(Duration::from_millis(500));
    stalls.push(accent_burst(
        &shell,
        &seeds,
        &prober,
        "no image, from wallpaper, quick",
        120,
    ));

    drop(prober);
    let too_long: Vec<&(String, Duration)> = stalls
        .iter()
        .filter(|(_, longest)| *longest > LONGEST_STALL)
        .collect();
    assert!(
        too_long.is_empty(),
        "the shell's thread was held up past {LONGEST_STALL:?}: {too_long:?} (all: {stalls:?})"
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}
