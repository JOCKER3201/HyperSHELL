// hyper-shell, no QML counterpart: the Rust shell next to the QML shell in the same rig, compared on screen.
//
// Both shells run one after the other in the rig (1280x720 at scale 1 and 1920x1080 at scale 1.5) with the same
// private layout: no settings.json, an empty dconf database, the rig's bus as the system bus, three fixture
// applications as the only desktop entries (`XDG_DATA_DIRS`), no system mimeapps.list, P1's modules only
// (`HYPER_SHELL_MODULES=Wallpaper`), a pointer and a keyboard (`HYPER_SHELL_INPUT`); each is screenshot on every output
// once complete and settled (see `settled`), as it starts (the desktop) and with a toplevel of the test running (an app id without a desktop
// entry). The QML shell is the reference: `qs -p <QML tree>` (`$HYPERTK_QML_SHELL`, else `hyper-shell` beside this
// workspace; `qs` from `$HYPERTK_RIG_QS`, else `PATH`). `cargo xtask compare` takes the same screenshots into
// `target/compare/` for a look.
//
// What must match, from the measurements of the first comparison (docs/SHELL.md, "Comparison with the QML shell"):
//
// - the layer surfaces (namespace, level, position, size) and every output's reserved area: exactly;
// - every pixel outside the panel's band and the dock's strip (the wallpaper, the frame's bands, corners and
//   shadows, the toplevel): within 2/255 (the wallpaper's dither is ±0.5/255 in each);
// - inside them, every pixel away from an edge (no contrast above 24/255 within 2 px): within 2/255;
// - the dock's tiles and buttons (found as runs of rows that differ from the band along the strip): the same
//   rectangles, within 1 px (antialiased circles);
// - text, which the two renderers draw differently (Qt Quick's distance-field glyphs against HyperTK's coverage
//   rasteriser; Qt rounds the font's line metrics): the clock's ink box within 1 device px at its start, top and
//   end; each letter tile's glyph as high as the QML's within 1 device px and its centroid within 1.5 px; its ink
//   within 0.95 to 1.05 times the QML's (both draw Google Sans Flex at wght 400 where Panel.qml and AppIcon.qml ask
//   `Font.Medium`: the QML runtime shows its default instance, and the owner chose that look; measured 1.00 to 1.01).
//
// The screenshots stay under `CARGO_TARGET_TMPDIR/rig-compare/`.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hypertk::core::geom::{Color, Size};
use hypertk::{App, AppOptions, ToplevelOptions, ToplevelWindow};

/// The input devices both shells are told they have.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// P1's modules.
const MODULES: &str = "Wallpaper";
/// The running toplevel's app id (no desktop entry has it).
const RUNNING: &str = "org.example.RigRunning";
/// The fixture applications (as `cargo xtask compare` and `rig_wallpaper_dock` have them).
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
/// A local contrast above this (max − min of the brightest channel within 2 px) marks an edge.
const EDGE: i32 = 24;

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

    fn brightness(&self, x: u32, y: u32) -> i32 {
        self.rgb(x, y).into_iter().max().unwrap_or(0)
    }

    fn luminance(&self, x: u32, y: u32) -> f64 {
        let [r, g, b] = self.rgb(x, y);
        f64::from(r + g + b) / 3.0
    }

    /// max − min of the brightest channel within 2 px of (x, y).
    fn contrast(&self, x: u32, y: u32) -> i32 {
        let (mut low, mut high) = (i32::MAX, i32::MIN);
        for yy in y.saturating_sub(2)..=(y + 2).min(self.height - 1) {
            for xx in x.saturating_sub(2)..=(x + 2).min(self.width - 1) {
                let v = self.brightness(xx, yy);
                low = low.min(v);
                high = high.max(v);
            }
        }
        high - low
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

/// One output as `hyprctl monitors -j` reports it.
#[derive(Clone, Debug)]
struct Output {
    name: String,
    scale: f64,
    reserved: [i32; 4],
}

/// What one shell showed.
struct Capture {
    /// Per output: (desktop, running).
    shots: Vec<(Output, Shot, Shot)>,
    /// (output, level, namespace, x, y, w, h), sorted.
    layers: Vec<(String, u32, String, i32, i32, i32, i32)>,
    /// The minute (since the epoch) the desktop screenshots show, when it did not change while they were taken.
    minute: Option<u64>,
}

fn epoch_minute() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / 60)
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

/// How long a complete screen must stay unchanged to count as settled (as `cargo xtask compare` waits).
const SETTLE_WINDOW: Duration = Duration::from_secs(3);
/// How long a shell gets to reach its complete, settled state.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(60);

/// The screenshots of every output once the shell is complete and settled: every output shows the frame and the
/// wallpaper, every dock shows at least `min_tiles` tiles (the fixture applications, and the running one), and the
/// layer list, the reserved areas and every screenshot stayed unchanged for [`SETTLE_WINDOW`]. Two equal screenshots
/// a moment apart are not enough: the QML shell can show its dock without the applications, and a smaller frame,
/// for longer than that while it starts.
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

/// Runs one shell (`qml` or `rust`), takes its screenshots and layers, and ends it.
fn capture(app: &App, kind: &str) -> Capture {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("rig-compare")
        .join(kind);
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
    let shell: Box<dyn std::any::Any> = if kind == "qml" {
        Box::new(common::start_qml_shell(
            &dir,
            &env,
            &["hyper-shell:frame", "hyper-shell:wallpaper"],
            Duration::from_secs(60),
        ))
    } else {
        Box::new(common::start_shell_in(&dir, &env, Duration::from_secs(60)))
    };
    // Complete: the three fixture applications in every dock (and later the running toplevel).
    let before = epoch_minute();
    let (outputs, desktop) = settled(app, APPS.len());
    let minute = (epoch_minute() == before).then_some(before);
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
    Capture {
        shots,
        layers,
        minute,
    }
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

fn inside(rect: [u32; 4], x: u32, y: u32) -> bool {
    x >= rect[0] && x < rect[2] && y >= rect[1] && y < rect[3]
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

/// The glyph inside a tile: how much brighter than the tile's fill (its centre's first rows) its pixels are, as (ink,
/// height, centroid x, centroid y). The height is the sum over rows of each row's brightest pixel, in units of the
/// glyph's brightest pixel: a glyph's rows count the same whether it sits on whole pixels or straddles them.
fn glyph(shot: &Shot, tile: [u32; 4]) -> (f64, f64, f64, f64) {
    let inset = ((tile[2] - tile[0]) / 6).max(2);
    let fill = shot.luminance((tile[0] + tile[2]) / 2, tile[1] + 3);
    let (mut ink, mut sx, mut sy) = (0.0, 0.0, 0.0);
    let mut rows = Vec::new();
    for y in tile[1] + inset..tile[3] - inset {
        let mut row: f64 = 0.0;
        for x in tile[0] + inset..tile[2] - inset {
            let v = (shot.luminance(x, y) - fill).max(0.0);
            row = row.max(v);
            ink += v;
            sx += v * f64::from(x);
            sy += v * f64::from(y);
        }
        rows.push(row);
    }
    let brightest = rows.iter().copied().fold(0.0, f64::max);
    let height = if brightest > 0.0 {
        rows.iter().sum::<f64>() / brightest
    } else {
        0.0
    };
    if ink == 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    (ink, height, sx / ink, sy / ink)
}

/// The ink box of the clock: pixels of the band's start brighter than the band by more than 24, (x0, y0, x1, y1).
fn clock_box(shot: &Shot, band_bottom: u32, band: [i32; 3]) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for y in 0..band_bottom {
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

fn test_app() -> App {
    App::new(AppOptions {
        app_id: "hyper-shell-rig-compare".into(),
        disable_accessibility: true,
        ..AppOptions::default()
    })
    .expect("a connection to the rig's compositor")
}

/// The differences of one output's pair of screenshots, as text (empty: they match).
fn compare_output(
    output: &Output,
    phase: &str,
    qml: &Shot,
    rust: &Shot,
    same_minute: bool,
) -> Vec<String> {
    let mut problems = Vec::new();
    let name = format!("{} {phase}", output.name);
    if (qml.width, qml.height) != (rust.width, rust.height) {
        problems.push(format!("{name}: sizes differ"));
        return problems;
    }
    let (band_bottom, strip) = regions(output, qml);
    let band_rect = [0, 0, qml.width, band_bottom];
    let (mut worst_outside, mut worst_smooth, mut outside_count) = (0, 0, 0);
    for y in 0..qml.height {
        for x in 0..qml.width {
            let d = distance(qml.rgb(x, y), rust.rgb(x, y));
            if d <= 2 {
                continue;
            }
            if !inside(band_rect, x, y) && !inside(strip, x, y) {
                worst_outside = worst_outside.max(d);
                outside_count += 1;
            } else if qml.contrast(x, y).max(rust.contrast(x, y)) <= EDGE {
                worst_smooth = worst_smooth.max(d);
            }
        }
    }
    if outside_count > 0 {
        problems.push(format!(
            "{name}: {outside_count} pixels outside the panel and the dock differ (up to {worst_outside}/255)"
        ));
    }
    if worst_smooth > 0 {
        problems.push(format!(
            "{name}: smooth pixels of the panel or the dock differ by up to {worst_smooth}/255"
        ));
    }

    // The band's colour: just below the clock's row, at the panel's middle.
    let band = qml.rgb(qml.width / 2, band_bottom.saturating_sub(2));
    let vertical = output.reserved[2] >= output.reserved[3];
    let qml_tiles = tiles(qml, strip, vertical, band);
    let rust_tiles = tiles(rust, strip, vertical, band);
    // The same tiles, within 1 px (the circles' antialiased rims).
    let same_tiles = qml_tiles.len() == rust_tiles.len()
        && qml_tiles
            .iter()
            .zip(&rust_tiles)
            .all(|(q, r)| (0..4).all(|k| q[k].abs_diff(r[k]) <= 1));
    if !same_tiles {
        problems.push(format!(
            "{name}: dock tiles differ: QML {qml_tiles:?}, Rust {rust_tiles:?}"
        ));
    } else {
        for tile in &qml_tiles {
            let fill = qml.rgb((tile[0] + tile[2]) / 2, tile[1] + 3);
            // Letter tiles (tertiaryContainer): the text glyphs.
            if distance(fill, rust.rgb((tile[0] + tile[2]) / 2, tile[1] + 3)) > 2 {
                problems.push(format!("{name}: tile {tile:?} fills differ"));
                continue;
            }
            let (qi, qh, qx, qy) = glyph(qml, *tile);
            let (ri, rh, rx, ry) = glyph(rust, *tile);
            eprintln!(
                "{name}: tile {tile:?}: glyph ink {:.2}x the QML's, height {qh:.1}/{rh:.1}, centroid ({qx:.2}, {qy:.2}) / ({rx:.2}, {ry:.2})",
                if qi > 0.0 { ri / qi } else { 0.0 }
            );
            if qi == 0.0 || ri == 0.0 {
                if (qi == 0.0) != (ri == 0.0) {
                    problems.push(format!("{name}: tile {tile:?}: a glyph in one shell only"));
                }
                continue;
            }
            if (qh - rh).abs() > 1.0 {
                problems.push(format!(
                    "{name}: tile {tile:?}: glyph height {rh:.1} px, the QML's {qh:.1} px"
                ));
            }
            if (qx - rx).abs() > 1.5 || (qy - ry).abs() > 1.5 {
                problems.push(format!(
                    "{name}: tile {tile:?}: glyph centroid ({rx:.2}, {ry:.2}), the QML's ({qx:.2}, {qy:.2})"
                ));
            }
            if !(0.95..=1.05).contains(&(ri / qi)) {
                problems.push(format!(
                    "{name}: tile {tile:?}: glyph ink {:.2} times the QML's",
                    ri / qi
                ));
            }
        }
    }

    match (
        clock_box(qml, band_bottom, band),
        clock_box(rust, band_bottom, band),
    ) {
        (Some(q), Some(r)) => {
            eprintln!("{name}: clock ink box QML {q:?}, Rust {r:?}");
            // The end only when both show the same minute (the digits' widths differ).
            let ok = q[0].abs_diff(r[0]) <= 1
                && q[1].abs_diff(r[1]) <= 1
                && (!same_minute || q[2].abs_diff(r[2]) <= 1);
            if !ok {
                problems.push(format!("{name}: clock ink box {r:?}, the QML's {q:?}"));
            }
        }
        (q, r) => problems.push(format!("{name}: clock QML {q:?}, Rust {r:?}")),
    }
    problems
}

#[test]
#[ignore = "needs the rig and the QML shell (qs, the QML tree beside this workspace or $HYPERTK_QML_SHELL)"]
fn the_rust_shell_draws_what_the_qml_shell_draws() {
    let app = test_app();
    let qml = capture(&app, "qml");
    let rust = capture(&app, "rust");

    let mut problems = Vec::new();
    if qml.layers != rust.layers {
        problems.push(format!(
            "layer surfaces differ:\n  QML  {:?}\n  Rust {:?}",
            qml.layers, rust.layers
        ));
    }
    assert!(
        qml.layers
            .iter()
            .any(|layer| layer.2 == "hyper-shell:frame"),
        "no frame: {:?}",
        qml.layers
    );
    for ((qo, qd, qr), (ro, rd, rr)) in qml.shots.iter().zip(&rust.shots) {
        assert_eq!(qo.name, ro.name);
        if qo.reserved != ro.reserved {
            problems.push(format!(
                "{}: reserved {:?}, the QML's {:?}",
                qo.name, ro.reserved, qo.reserved
            ));
        }
        let same_minute = qml.minute.is_some() && qml.minute == rust.minute;
        problems.extend(compare_output(qo, "desktop", qd, rd, same_minute));
        // The running phase came later: only the start and top of the clock count.
        problems.extend(compare_output(qo, "running", qr, rr, false));
    }
    assert!(
        problems.is_empty(),
        "the Rust shell differs from the QML shell (screenshots in {}):\n{}",
        Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("rig-compare")
            .display(),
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
