// hyper-shell, no QML counterpart: HyperWM's overview follows the shell's theme in the rig with the real compositor
// (the settings specification's section 5; the embed contract's `Host::set_shell_theme`, D.1). The embedded
// compositor evaluates no file of the shell: its overview waits for the shell's push (`ThemeSource::for_shell`) and
// has no watcher of `hyper-shell.lua` or the state file, so colours that follow a change of those files reach it only
// through the push.
//
// HyperWM has no IPC readout of the theme it was handed (`hyperctl overviewdev state` lists the overview's desks and
// rows, not its colours), so the observable is the overview as drawn: a screenshot of the output with the overview
// open, in which the close buttons (the selected window's cover and the desk's dismiss button) are filled with the
// theme's `primary` colour. The expected colours are computed with HyperWM's own theme functions (`role_table_for` of
// the palette's source colour, `source_color_of_image` for an image), the ones the overview draws with. The shell
// runs with only its Wallpaper module, on a wallpaper image of one colour and a window of one grey; its frame (the
// bar and the dock) follows the theme too, so only the work area inside the frame's reserved space is counted, where
// the overview draws over the wallpaper. The shell's palette comes from the wallpaper (`theme_source = "wallpaper"`):
// - at the start: the dark scheme of the wallpaper's colour;
// - after `dark_mode = false` in hyper-shell.lua: the light scheme of the same colour;
// - after `theme_wallpaper` in the state file names another image: the light scheme of that image's colour.
//
// Run: cargo test --offline -p hyper-shell --test rig_overview_theme -- --ignored --test-threads=1, with
// `HYPERTK_RIG_HYPERCTL` set, `HYPERTK_TOPLEVEL` naming HyperTK's helper and `HYPERTK_TEST_REAL_GPU=1` for the GPU.
//
// Owner: settings-e2e.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use hypertk::gvariant::ToVariant;
use hyperwm_compositor::overview::theme::{role_table_for, source_color_of_image};
use serde_json::Value;

/// The output the overview opens on (1280x720 at scale 1).
const OUTPUT: &str = "HTK-1";
/// The wallpaper's one colour (teal).
const WALLPAPER_RGB: [u8; 3] = [0x00, 0x89, 0x7b];
/// The colour of the image `theme_wallpaper` names later (red).
const THEME_IMAGE_RGB: [u8; 3] = [0xe5, 0x39, 0x35];
/// The window's one colour (a neutral grey, which no scheme's `primary` is).
const WINDOW_RGB: &str = "606060";
/// How far a screenshot's channel may be from the expected colour.
const TOLERANCE: u8 = 4;
/// How many pixels of a colour make the two close buttons at least: circles around their icons, the window's 48 dp
/// and the desk's 24 dp (about 1800 in all since the window's grew from 24 dp; about 730 before).
const BUTTON_PIXELS: usize = 400;
/// How many pixels of another scheme's `primary` may show (anti-aliased edges that happen to come close).
const STRAY_PIXELS: usize = 20;

/// Writes a PNG of one colour (64 x 64, opaque) at `path`.
fn write_png(path: &Path, rgb: [u8; 3]) {
    let file = std::fs::File::create(path).expect("the image's file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 64, 64);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = std::iter::repeat_n(rgb, 64 * 64).flatten().collect();
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .expect("the image written");
}

/// The `primary` colour (`[r, g, b]`) of the tonal spot scheme of an image's source colour in a mode, as HyperWM's
/// overview computes it.
fn primary_of_image(image: &Path, dark: bool) -> [u8; 3] {
    let source = source_color_of_image(image).expect("the image's source colour");
    let table = role_table_for(source, "scheme-tonal-spot");
    let argb = table.get("primary").expect("the scheme's primary")[usize::from(!dark)];
    [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8]
}

/// The work area of [`OUTPUT`] in its pixels (scale 1): left, top, right and bottom edges, inside the space the shell's
/// frame reserves (its bar and dock take colours of the theme too, so only what the overview draws over the wallpaper
/// is counted).
fn work_area(width: u32, height: u32) -> [u32; 4] {
    let [left, top, right, bottom] = common::reserved(OUTPUT).map(|inset| inset.max(0) as u32);
    [
        left,
        top,
        width.saturating_sub(right),
        height.saturating_sub(bottom),
    ]
}

/// How many pixels of a straight RGBA8 screenshot `width` pixels wide are within [`TOLERANCE`] of `rgb` inside `area`
/// ([`work_area`]).
fn pixels_of(rgba: &[u8], width: u32, area: [u32; 4], rgb: [u8; 3]) -> usize {
    let [left, top, right, bottom] = area;
    let (pixels, _) = rgba.as_chunks::<4>();
    pixels
        .iter()
        .enumerate()
        .filter(|(index, pixel)| {
            let (x, y) = ((*index as u32) % width, (*index as u32) / width);
            (left..right).contains(&x)
                && (top..bottom).contains(&y)
                && (0..3).all(|channel| pixel[channel].abs_diff(rgb[channel]) <= TOLERANCE)
        })
        .count()
}

/// Keeps a screenshot as `<dir>/<name>.png`, for a look after a run.
fn keep(dir: &Path, name: &str, width: u32, height: u32, rgba: &[u8]) {
    let file =
        std::fs::File::create(dir.join(format!("{name}.png"))).expect("the screenshot's file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(rgba))
        .expect("the screenshot written");
}

/// Takes screenshots of [`OUTPUT`] for up to ten seconds until `expected` fills the close buttons in the work area and
/// none of `others` shows there. Returns whether that happened and the last screenshot's counts (`expected`, then each
/// of `others`); the last screenshot is kept as `name`.
fn wait_for_primary(
    dir: &Path,
    name: &str,
    expected: [u8; 3],
    others: &[[u8; 3]],
) -> (bool, usize, Vec<usize>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (width, height, rgba) = common::screenshot(OUTPUT);
        let area = work_area(width, height);
        let found = pixels_of(&rgba, width, area, expected);
        let stray: Vec<usize> = others
            .iter()
            .map(|other| pixels_of(&rgba, width, area, *other))
            .collect();
        let done = found >= BUTTON_PIXELS && stray.iter().all(|count| *count <= STRAY_PIXELS);
        if done || Instant::now() >= deadline {
            println!("{name}: {found} pixels of {expected:?}, the others {stray:?}");
            keep(dir, name, width, height, &rgba);
            return (done, found, stray);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// A fixture window (`hypertk-toplevel`) of one grey, killed on drop.
struct FixtureWindow(Child);

impl FixtureWindow {
    fn open(class: &str) -> FixtureWindow {
        let child = common::rig_command(common::hypertk_program(
            "hypertk-toplevel",
            "HYPERTK_TOPLEVEL",
        ))
        .args(["--app-id", class, "--title", class, "--color", WINDOW_RGB])
        .args(["--size", "480x320", "--seconds", "120", "--shm"])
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

/// HyperWM's overview state (`hyperctl overviewdev state`, answered with `HYPERWM_OVERVIEW_DEV=1`): `closed` as a
/// JSON string, else the open overview.
fn overview_state() -> Value {
    let text = common::hyperctl(&["overviewdev", "state"]);
    serde_json::from_str(text.trim()).unwrap_or_else(|_| Value::String(text.trim().to_owned()))
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_overview_theme -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_overview_follows_the_shells_theme_through_the_push() {
    let dir = common::test_dir("overview-theme");
    let images = dir.join("images");
    std::fs::create_dir_all(&images).expect("the images' directory");
    let wallpaper: PathBuf = images.join("wallpaper.png");
    let theme_image: PathBuf = images.join("theme.png");
    write_png(&wallpaper, WALLPAPER_RGB);
    write_png(&theme_image, THEME_IMAGE_RGB);
    let shell_lua = format!(
        "hypershell.config{{\n    wallpaper = {},\n    theme_source = \"wallpaper\",\n    dark_mode = true,\n}}\n",
        common::lua_string(&wallpaper.display().to_string())
    );
    let shell = common::start_shell_with(common::ShellStart {
        dir: Some(dir.clone()),
        env: vec![
            (
                "HYPER_SHELL_INPUT".to_owned(),
                r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#
                    .to_owned(),
            ),
            ("HYPER_SHELL_MODULES".to_owned(), "Wallpaper".to_owned()),
            ("HYPERWM_OVERVIEW_DEV".to_owned(), "1".to_owned()),
        ],
        files: vec![("hyper-shell.lua".to_owned(), shell_lua)],
        timeout: Duration::from_secs(40),
        ..common::ShellStart::default()
    });
    let dark = primary_of_image(&wallpaper, true);
    let light = primary_of_image(&wallpaper, false);
    let other_light = primary_of_image(&theme_image, false);
    assert!(
        dark != light && light != other_light && dark != other_light,
        "three different colours: {dark:?} {light:?} {other_light:?}"
    );

    // A window, so that the overview has a selected cover with its close button.
    let _window = FixtureWindow::open("rig-overview-theme");
    assert!(
        wait_for(Duration::from_secs(20), || common::hyperctl_json(&[
            "-j", "clients"
        ])
        .as_array()
        .is_some_and(|clients| clients.iter().any(|client| client["class"]
            == "rig-overview-theme"
            && client["mapped"] == true))),
        "the window maps: {}",
        common::hyperctl(&["clients"])
    );
    common::dispatch("overview", &format!("open {OUTPUT}"));
    assert!(
        wait_for(Duration::from_secs(10), || overview_state()["phase"]
            == "open"),
        "the overview opens: {}",
        overview_state()
    );

    // At the start: the dark scheme of the wallpaper's colour (the shell's push after it registered).
    let (done, found, stray) = wait_for_primary(&dir, "1-dark", dark, &[light, other_light]);
    assert!(
        done,
        "the overview draws the start's primary {dark:?} ({found} pixels; the others {stray:?}); screenshots in {}",
        dir.display()
    );

    // dark_mode in hyper-shell.lua: the light scheme of the same colour.
    common::set_shell_setting(&dir, "dark_mode", false.to_variant());
    let (done, found, stray) = wait_for_primary(&dir, "2-light", light, &[dark, other_light]);
    assert!(
        done,
        "after dark_mode = false the overview draws {light:?} ({found} pixels; the others {stray:?})"
    );

    // theme_wallpaper in the state file: the light scheme of the other image's colour.
    common::set_shell_setting(
        &dir,
        "theme_wallpaper",
        theme_image.display().to_string().to_variant(),
    );
    assert!(
        std::fs::read_to_string(common::settings_state_dir(&dir).join("hyper-shell-state.lua"))
            .unwrap_or_default()
            .contains("theme.png"),
        "theme_wallpaper is written to the state file"
    );
    let (done, found, stray) = wait_for_primary(&dir, "3-theme-image", other_light, &[dark, light]);
    assert!(
        done,
        "after theme_wallpaper changed the overview draws {other_light:?} ({found} pixels; the others {stray:?})"
    );
    assert_eq!(
        overview_state()["phase"],
        "open",
        "the overview stayed open"
    );
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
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
        std::thread::sleep(Duration::from_millis(50));
    }
}
