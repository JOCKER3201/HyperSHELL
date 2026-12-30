// hyper-shell, no QML counterpart: the shell's own drawing on screen, checked against its own layout.
//
// The shell runs in a rig of its own (1280x720 at scale 1 and 1920x1080 at scale 1.5) with a private layout: the
// shell's settings at their defaults (no settings file), the rig's bus as the system bus, three fixture applications as
// the only desktop entries (`XDG_DATA_DIRS`), no system mimeapps.list, P1's modules only
// (`HYPER_SHELL_MODULES=Wallpaper`), a pointer and a keyboard (`HYPER_SHELL_INPUT`); every output is screenshot once
// complete and settled (see `settled`), as it starts (the desktop) and with a toplevel of the test running (an app id
// without a desktop entry). Every output must show the frame and the wallpaper (the shell's `debug layers`), a reserved
// area, the dock's tiles along its strip (found as runs of rows that differ from the band) and the panel's clock in its
// band on both screenshots, and the running toplevel adds one tile to every dock. The pure helpers' unit tests below
// run everywhere.
//
// The screenshots stay under `CARGO_TARGET_TMPDIR/rig-draws/`.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hypertk::core::geom::{Color, Size};
use hypertk::{App, AppOptions, ToplevelOptions, ToplevelWindow};

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// P1's modules.
const MODULES: &str = "Wallpaper";
/// The running toplevel's app id (no desktop entry has it).
const RUNNING: &str = "org.example.RigRunning";
/// The fixture applications (as `rig_wallpaper_dock` has them).
const APPS: [(&str, &str, &str); 3] = [
    (
        "org.example.RigBrowser",
        "Rig Browser",
        "Network;WebBrowser;",
    ),
    ("org.example.RigFiles", "Rig Files", "System;FileManager;"),
    (
        "org.example.RigTerminal",
        "Rig Terminal",
        "System;TerminalEmulator;",
    ),
];

/// A screenshot as straight RGBA8.
#[derive(Clone, PartialEq)]
struct Shot {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Shot {
    fn rgb(&self, x: u32, y: u32) -> [i32; 3] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            i32::from(self.rgba[i]),
            i32::from(self.rgba[i + 1]),
            i32::from(self.rgba[i + 2]),
        ]
    }

    fn save(&self, path: &Path) {
        let file = std::fs::File::create(path).expect("a screenshot file");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&self.rgba))
            .expect("the screenshot written");
    }
}

fn distance(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|k| (a[k] - b[k]).abs()).max().unwrap_or(0)
}

/// One output as `hyperctl monitors -j` reports it.
#[derive(Clone, Debug)]
struct Output {
    name: String,
    scale: f64,
    reserved: [i32; 4],
}

/// What the shell showed.
struct Capture {
    /// Per output: (desktop, running).
    shots: Vec<(Output, Shot, Shot)>,
    /// (output, level, namespace, x, y, w, h), sorted.
    layers: Vec<(String, u32, String, i32, i32, i32, i32)>,
}

fn outputs() -> Vec<Output> {
    common::monitors()
        .iter()
        .map(|monitor| {
            let name = monitor["name"].as_str().unwrap_or_default().to_owned();
            Output {
                scale: monitor["scale"].as_f64().unwrap_or(1.0),
                reserved: common::reserved(&name),
                name,
            }
        })
        .collect()
}

fn shot(output: &str) -> Shot {
    let (width, height, rgba) = common::screenshot(output);
    Shot {
        width,
        height,
        rgba,
    }
}

/// Dispatches the test's loop (its toplevel answers the compositor) for `duration`.
fn pump(app: &App, duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        app.event_loop()
            .dispatch(Some(Duration::from_millis(20)))
            .expect("the test's loop");
    }
}

/// How long a complete screen must stay unchanged to count as settled .
const SETTLE_WINDOW: Duration = Duration::from_secs(3);
/// How long a shell gets to reach its complete, settled state.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(60);

/// The screenshots of every output once the shell is complete and settled: every output shows the frame and the
/// wallpaper, every dock shows at least `min_tiles` tiles (the fixture applications, and the running one), and the
/// layer list, the reserved areas and every screenshot stayed unchanged for [`SETTLE_WINDOW`]. Two equal screenshots
/// a moment apart are not enough: the dock can show without the applications, and a smaller frame, for a while
/// as the shell starts.
fn settled(app: &App, min_tiles: usize) -> (Vec<Output>, Vec<Shot>) {
    let end = Instant::now() + SETTLE_TIMEOUT;
    let mut last = None;
    let mut since: Option<Instant> = None;
    loop {
        let layers = layer_list();
        let outputs = outputs();
        let shots: Vec<Shot> = outputs.iter().map(|o| shot(&o.name)).collect();
        let counts: Vec<usize> = outputs
            .iter()
            .zip(&shots)
            .map(|(output, shot)| dock_tiles(output, shot).len())
            .collect();
        let complete = outputs.iter().zip(&counts).all(|(output, &count)| {
            count >= min_tiles
                && ["hyper-shell:frame", "hyper-shell:wallpaper"]
                    .iter()
                    .all(|namespace| {
                        layers
                            .iter()
                            .any(|layer| layer.0 == output.name && layer.2 == *namespace)
                    })
        });
        let reserved: Vec<[i32; 4]> = outputs.iter().map(|output| output.reserved).collect();
        let sample = (layers, reserved, shots.clone());
        let now = Instant::now();
        since = match (complete, last.as_ref() == Some(&sample), since) {
            (false, _, _) => None,
            (true, true, Some(since)) => Some(since),
            (true, _, _) => Some(now),
        };
        if since.is_some_and(|since| now.duration_since(since) >= SETTLE_WINDOW) {
            return (outputs, shots);
        }
        assert!(
            now < end,
            "the shell did not reach a complete, settled screen within {SETTLE_TIMEOUT:?} (dock tiles {counts:?}, at \
             least {min_tiles} wanted; layers {:?})",
            sample.0
        );
        last = Some(sample);
        pump(app, Duration::from_millis(500));
    }
}

/// The dock's tiles on an output's screenshot.
fn dock_tiles(output: &Output, shot: &Shot) -> Vec<[u32; 4]> {
    let (band_bottom, strip) = regions(output, shot);
    if band_bottom < 2 {
        return Vec::new();
    }
    let band = shot.rgb(shot.width / 2, band_bottom - 2);
    tiles(shot, strip, output.reserved[2] >= output.reserved[3], band)
}

/// The fixture directories under `dir`: (data dir with the applications, empty config dir).
fn fixtures(dir: &Path) -> (PathBuf, PathBuf) {
    let data = dir.join("share");
    let applications = data.join("applications");
    let config = dir.join("etc");
    std::fs::create_dir_all(&applications).expect("the applications directory");
    std::fs::create_dir_all(&config).expect("the configuration directory");
    for (id, name, categories) in APPS {
        std::fs::write(
            applications.join(format!("{id}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={name}\nCategories={categories}\nExec=true\n"),
        )
        .expect("a desktop file");
    }
    (data, config)
}

/// The Vulkan drivers' manifests of the system's data directories (the fixture replaces `XDG_DATA_DIRS`, where the
/// Vulkan loader looks for them).
fn vulkan_drivers() -> String {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let mut files = Vec::new();
    for dir in dirs.split(':').filter(|dir| !dir.is_empty()) {
        let Ok(entries) = std::fs::read_dir(Path::new(dir).join("vulkan/icd.d")) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .collect();
        found.sort();
        files.extend(found.into_iter().map(|p| p.to_string_lossy().into_owned()));
    }
    files.join(":")
}

fn layer_list() -> Vec<(String, u32, String, i32, i32, i32, i32)> {
    let mut layers: Vec<_> = common::layers()
        .into_iter()
        .filter(|layer| layer.namespace.starts_with("hyper-shell:"))
        .map(|l| (l.output, l.level, l.namespace, l.x, l.y, l.w, l.h))
        .collect();
    layers.sort();
    layers
}

/// Runs the shell, takes its screenshots and layers, and ends it.
fn capture() -> Capture {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rig-draws");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    let (data, config) = fixtures(&dir);
    let (data, config, drivers) = (
        data.to_string_lossy().into_owned(),
        config.to_string_lossy().into_owned(),
        vulkan_drivers(),
    );
    let env = [
        ("HYPER_SHELL_INPUT", INPUT),
        ("HYPER_SHELL_MODULES", MODULES),
        ("XDG_DATA_DIRS", data.as_str()),
        ("XDG_CONFIG_DIRS", config.as_str()),
        ("VK_DRIVER_FILES", drivers.as_str()),
    ];
    let shell = common::start_shell_in(&dir, &env, Duration::from_secs(60));
    let app = test_app();
    let app = &app;
    // Complete: the three fixture applications in every dock (and later the running toplevel).
    let (outputs, desktop) = settled(app, APPS.len());
    let layers = layer_list();
    let window = ToplevelWindow::new(
        app,
        ToplevelOptions {
            title: RUNNING.into(),
            app_id: RUNNING.into(),
            size: Size::new(320.0, 240.0),
            ..ToplevelOptions::default()
        },
    )
    .expect("a toplevel");
    window.color().set(Color::new(0.2, 0.4, 0.6, 1.0));
    let end = Instant::now() + Duration::from_secs(10);
    while !window.mapped() {
        assert!(Instant::now() < end, "the toplevel did not map");
        pump(app, Duration::from_millis(50));
    }
    let (_, running) = settled(app, APPS.len() + 1);
    window.close();
    drop(window);
    pump(app, Duration::from_millis(300));
    drop(shell);

    let shots: Vec<(Output, Shot, Shot)> = outputs
        .into_iter()
        .zip(desktop)
        .zip(running)
        .map(|((o, d), r)| (o, d, r))
        .collect();
    for (output, desktop, running) in &shots {
        desktop.save(&dir.join(format!("{}.png", output.name)));
        running.save(&dir.join(format!("{}-running.png", output.name)));
    }
    Capture { shots, layers }
}

/// The panel's band and the dock's strip of an output in device px: (band bottom, strip rectangle x0, y0, x1, y1).
/// The dock is on the edge with the larger reservation after the frame's (right or bottom; the rig's outputs are
/// landscape, where it stands on the right).
fn regions(output: &Output, shot: &Shot) -> (u32, [u32; 4]) {
    let [left, top, right, bottom] = output.reserved;
    let s = output.scale;
    let band = (f64::from(top) * s).ceil() as u32;
    let strip = if right >= bottom {
        let x0 = (f64::from(shot.width) - f64::from(right) * s)
            .floor()
            .max(0.0) as u32;
        [x0, band, shot.width, shot.height]
    } else {
        let y0 = (f64::from(shot.height) - f64::from(bottom) * s)
            .floor()
            .max(0.0) as u32;
        [0, y0, shot.width, shot.height]
    };
    let _ = left;
    (band, strip)
}

/// The dock's tiles and buttons: runs of rows (or columns) along the strip that differ from the band's colour,
/// each as a rectangle (x0, y0, x1, y1), the strip's first 2 px on the frame's side (the cutout's edge) left out.
fn tiles(shot: &Shot, strip: [u32; 4], vertical: bool, band: [i32; 3]) -> Vec<[u32; 4]> {
    let differs = |x: u32, y: u32| distance(shot.rgb(x, y), band) > 6;
    let (along, across) = if vertical {
        (strip[1]..strip[3], (strip[0] + 2)..strip[2])
    } else {
        (strip[0]..strip[2], (strip[1] + 2)..strip[3])
    };
    let mut out = Vec::new();
    let mut start = None;
    let row_has = |a: u32| {
        across
            .clone()
            .filter(|&b| {
                if vertical {
                    differs(b, a)
                } else {
                    differs(a, b)
                }
            })
            .count()
            > 3
    };
    for a in along.clone().chain(std::iter::once(along.end)) {
        let has = a < along.end && row_has(a);
        match (has, start) {
            (true, None) => start = Some(a),
            (false, Some(s)) => {
                start = None;
                if a - s < 4 {
                    continue;
                }
                let hits: Vec<u32> = across
                    .clone()
                    .filter(|&b| {
                        (s..a)
                            .filter(|&c| {
                                if vertical {
                                    differs(b, c)
                                } else {
                                    differs(c, b)
                                }
                            })
                            .count()
                            > 2
                    })
                    .collect();
                // (A screen still changing can hold rows of scattered pixels without a column of them.)
                let (Some(&b0), Some(&last)) = (hits.first(), hits.last()) else {
                    continue;
                };
                let b1 = last + 1;
                out.push(if vertical {
                    [b0, s, b1, a]
                } else {
                    [s, b0, a, b1]
                });
            }
            _ => {}
        }
    }
    out
}

/// The ink box of the clock, which stands first at the start of the band: pixels of the band's first eighth, in its
/// middle half of rows (clear of the cutout's corners), that differ from the band by more than 24, (x0, y0, x1, y1).
fn clock_box(shot: &Shot, band_bottom: u32, band: [i32; 3]) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for y in (band_bottom / 4)..(band_bottom * 3 / 4) {
        for x in 0..(shot.width / 8) {
            if distance(shot.rgb(x, y), band) > 24 {
                let b = found.get_or_insert([x, y, x + 1, y + 1]);
                b[0] = b[0].min(x);
                b[1] = b[1].min(y);
                b[2] = b[2].max(x + 1);
                b[3] = b[3].max(y + 1);
            }
        }
    }
    found
}

/// The test's own app (for its toplevel), on the running shell's socket: the test process's own environment is not the
/// rig's.
fn test_app() -> App {
    App::new(AppOptions {
        app_id: "hyper-shell-rig-draws".into(),
        wayland_display: Some(common::rig_wayland_display()),
        disable_accessibility: true,
        ..AppOptions::default()
    })
    .expect("a connection to the rig's compositor")
}

/// The shell's own drawing checked against its own layout: every output has the frame and the wallpaper, a reserved
/// area, the dock's tiles along its strip and the panel's clock in its band on both screenshots, and the running
/// toplevel adds one tile to every dock.
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_shell_draws_its_frame_and_desktop() {
    let seen = capture();

    let mut problems = Vec::new();
    assert!(!seen.shots.is_empty(), "no outputs");
    for (output, desktop, running) in &seen.shots {
        for namespace in ["hyper-shell:frame", "hyper-shell:wallpaper"] {
            if !seen
                .layers
                .iter()
                .any(|layer| layer.0 == output.name && layer.2 == namespace)
            {
                problems.push(format!("{}: no {namespace} layer", output.name));
            }
        }
        if output.reserved.iter().all(|&edge| edge <= 0) {
            problems.push(format!(
                "{}: no reserved area: {:?}",
                output.name, output.reserved
            ));
        }
        let desktop_tiles = dock_tiles(output, desktop);
        let running_tiles = dock_tiles(output, running);
        if desktop_tiles.len() < APPS.len() {
            problems.push(format!(
                "{}: dock tiles {desktop_tiles:?}, at least {} wanted",
                output.name,
                APPS.len()
            ));
        }
        if running_tiles.len() != desktop_tiles.len() + 1 {
            problems.push(format!(
                "{}: the running toplevel did not add one tile: {desktop_tiles:?}, then {running_tiles:?}",
                output.name
            ));
        }
        for (phase, shot) in [("desktop", desktop), ("running", running)] {
            let (band_bottom, _) = regions(output, shot);
            // The band's colour right of the clock and the date (no notification icons stand after them here).
            let band = shot.rgb(shot.width * 3 / 8, band_bottom.saturating_sub(2));
            if clock_box(shot, band_bottom, band).is_none() {
                problems.push(format!(
                    "{} {phase}: no clock in the panel's band",
                    output.name
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "the shell's screen (screenshots in {}, layers {:?}):\n{}",
        Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("rig-draws")
            .display(),
        seen.layers,
        problems.join("\n")
    );
}

#[test]
fn regions_follow_the_reservations() {
    // HTK-1 of the rig: reserved [7, 24, 63, 7] at scale 1; HTK-2: [7, 16, 44, 7] at 1.5.
    let shot = |w, h| Shot {
        width: w,
        height: h,
        rgba: vec![0; (w * h * 4) as usize],
    };
    let one = Output {
        name: "HTK-1".into(),
        scale: 1.0,
        reserved: [7, 24, 63, 7],
    };
    assert_eq!(regions(&one, &shot(1280, 720)), (24, [1217, 24, 1280, 720]));
    let two = Output {
        name: "HTK-2".into(),
        scale: 1.5,
        reserved: [7, 16, 44, 7],
    };
    assert_eq!(
        regions(&two, &shot(1920, 1080)),
        (24, [1854, 24, 1920, 1080])
    );
    let bottom = Output {
        name: "P".into(),
        scale: 1.0,
        reserved: [7, 24, 7, 60],
    };
    assert_eq!(
        regions(&bottom, &shot(720, 1280)),
        (24, [0, 1220, 720, 1280])
    );
}

#[test]
fn tiles_are_found_along_the_strip() {
    // A 20 × 60 strip of band colour with two 12 × 10 tiles.
    let (w, h) = (20u32, 60u32);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let tile = (8..20).contains(&x) && ((10..20).contains(&y) || (30..40).contains(&y));
            rgba.extend_from_slice(if tile {
                &[99, 59, 72, 255]
            } else {
                &[33, 31, 36, 255]
            });
        }
    }
    let shot = Shot {
        width: w,
        height: h,
        rgba,
    };
    assert_eq!(
        tiles(&shot, [0, 0, w, h], true, [33, 31, 36]),
        [[8, 10, 20, 20], [8, 30, 20, 40]]
    );
}
