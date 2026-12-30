// hyper-shell, no QML counterpart: rig tests of quick settings (Modules/Shade/QuickSettingsContent.qml, QsPager.qml,
// QsTileGrid.qml, QsTile.qml, QsEditState.qml and the edit mode's IPC of Shade.qml) on the rig's first output: the edit
// mode through the dev IPC (`edit on`, a tile lifted by a held finger and dropped after its neighbour, `qsLayout`
// reflecting the move, `editAdd`, `editRemove`, `editReset`), the pages swiped (`swipePages`), and a tile's details
// opened by a click (`hypertk-pointer`) on a large tile's body; checked by the layout in the state file (`qsLayout`'s
// `saved`) and by pixels (docs/SHELL.md, "P2: tests").
//
// Where the tiles are comes from the shell itself, as the QML's dev player finds them: in the edit mode `editTap x y`
// answers what the press router hits (`tile <key>`), so the test probes the shade with it. In the split shade without a
// backlight, a sink or a player (the rig has none of them) quick settings show no sliders and no media card, so the
// tiles stand where they stand outside the edit mode too.
//
// Colours from `baseline.js` (dark, seed #6750A4, the default settings): the selected tile's outline is `primary`. The
// shell is the compositor of a rig of its own (tests/common); its windows are read from its `debug layers` listing.
//
// Run: cargo test --offline -p hyper-shell --test rig_quick_settings -- --ignored --test-threads=1, with
// HYPERTK_RIG_HYPERCTL set (every shell start is a rig of its own, tests/common).
//
// Owner: p2-quick-settings.

mod common;

use std::collections::BTreeMap;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The modules the tests need: the shade (and the wallpaper under it); the frame and its panel are always there.
const MODULES: &str = "Wallpaper, Shade";

/// What a page settle that only the screenshots advance means: the shell's window was rendered for each screenshot,
/// but the frames its window clock asks for while the 250 ms settle runs (`Host::schedule_frame`, then
/// `RenderOutcome::needs_frame`) produced no frame, so the pager's animation ticks once per screenshot and the first
/// screenshot still shows the old page. Which side drops the request is not pinned: HyperWM's frame scheduling on the
/// nested headless output, or HyperTK's embedded `frames_requested` bookkeeping (an output stays marked as requested
/// after `needs_frame` until `Shell::render` runs, and no further `schedule_frame` is sent for it meanwhile).
const NO_FRAMES: &str = "the shell's window was rendered only for the screenshots; its own frame requests \
(Host::schedule_frame / RenderOutcome::needs_frame) produced no frame, so the page's 250 ms settle advanced only when a \
second screenshot forced another render. The cause is in HyperWM's frame scheduling on the nested headless output or in \
HyperTK's embedded frames_requested bookkeeping (not yet pinned)";
/// The shade's namespace.
const SHADE: &str = "hyper-shell:shade";

/// A monitor of the rig.
#[derive(Clone, Debug)]
struct Monitor {
    name: String,
    width: f64,
    height: f64,
    scale: f64,
}

impl Monitor {
    fn logical(&self) -> (f64, f64) {
        (self.width / self.scale, self.height / self.scale)
    }
}

fn first_monitor() -> Monitor {
    let monitors = common::monitors();
    let m = monitors.first().expect("a monitor");
    Monitor {
        name: m["name"].as_str().unwrap_or_default().to_owned(),
        width: m["width"].as_f64().unwrap_or(0.0),
        height: m["height"].as_f64().unwrap_or(0.0),
        scale: m["scale"].as_f64().unwrap_or(1.0),
    }
}

/// A `#rrggbb` role of the baseline, dark, as 8-bit components.
fn baseline_dark(role: &str) -> [u8; 3] {
    let hex = baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, colours)| colours[0])
        .expect("a baseline role");
    let value = u32::from_str_radix(&hex[1..], 16).expect("a hex colour");
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

/// The largest difference of two colours' components.
fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0)
}

/// A pixel of a screenshot at a point of the output (logical px).
fn pixel_at(shot: &(u32, u32, Vec<u8>), scale: f64, x: f64, y: f64) -> [u8; 3] {
    let (width, height, data) = shot;
    let px = ((x * scale) as u32).min(width - 1);
    let py = ((y * scale) as u32).min(height - 1);
    let i = ((py * width + px) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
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

/// `hyper-shell ipc shade ARGS...`'s answer without its newline.
fn shade(args: &[&str]) -> String {
    let mut full = vec!["shade"];
    full.extend_from_slice(args);
    let (code, out) = common::ipc(&full);
    assert_eq!(code, 0, "ipc shade {args:?}: {out}");
    out.trim_end_matches('\n').to_owned()
}

/// `qsLayout` as JSON.
fn qs_layout() -> Value {
    serde_json::from_str(&shade(&["qsLayout"])).expect("qsLayout is JSON")
}

/// The keys of `qsLayout`'s `saved` layout.
fn saved_keys() -> Vec<String> {
    qs_layout()["saved"]["tiles"]
        .as_array()
        .map(|tiles| {
            tiles
                .iter()
                .filter_map(|tile| tile["key"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The keys of `qsLayout`'s `shown` list.
fn shown_keys() -> Vec<String> {
    qs_layout()["shown"]
        .as_array()
        .map(|keys| {
            keys.iter()
                .filter_map(|key| key.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The shade's layer surface on an output, when mapped.
fn shade_layer(output: &str) -> Option<common::LayerInfo> {
    common::layers()
        .into_iter()
        .find(|layer| layer.output == output && layer.namespace == SHADE)
}

/// A left click at a point of an output (logical px) with `hypertk-pointer`.
fn click(monitor: &Monitor, (x, y): (f64, f64)) {
    let (width, height) = monitor.logical();
    let status = crate::common::rig_command(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ))
    .args(["--output", &monitor.name, "--extent"])
    .args([width.round().to_string(), height.round().to_string()])
    .args(["wait", "300", "move"])
    .args([x.round().to_string(), y.round().to_string()])
    .args(["wait", "300", "click", "wait", "800"])
    .status()
    .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// A box of the output (logical px).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Box2 {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Box2 {
    fn center(&self) -> (f64, f64) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }
}

/// `editTap x y`'s key when it hits a tile.
fn tile_at(x: f64, y: f64) -> Option<String> {
    let answer = shade(&["editTap", &format!("{x}"), &format!("{y}")]);
    answer.strip_prefix("tile ").map(str::to_owned)
}

/// The tiles of the first row of the page shown, probed with `editTap` in the edit mode: each key's box (logical px,
/// to within the probe's steps).
fn first_row(layer: &common::LayerInfo) -> BTreeMap<String, Box2> {
    let (left, top) = (f64::from(layer.x), f64::from(layer.y));
    let (right, bottom) = (left + f64::from(layer.w), top + f64::from(layer.h));
    // Down the left side of the layer to the first tile.
    let x = left + 40.0;
    let mut y = top + 4.0;
    let mut found = None;
    while y < bottom {
        if let Some(key) = tile_at(x, y) {
            found = Some((key, y));
            break;
        }
        y += 4.0;
    }
    let (_, row_top) = found.expect("a tile in the shade");
    // The row's middle: below its top by a quarter of a tile at least.
    let mut row_bottom = row_top;
    while row_bottom < bottom && tile_at(x, row_bottom + 2.0).is_some() {
        row_bottom += 2.0;
    }
    let middle = (row_top + row_bottom) / 2.0;
    let mut boxes: BTreeMap<String, Box2> = BTreeMap::new();
    let mut probe = left;
    while probe < right {
        if let Some(key) = tile_at(probe, middle) {
            let entry = boxes.entry(key).or_insert(Box2 {
                left: probe,
                top: row_top,
                right: probe,
                bottom: row_bottom,
            });
            entry.right = probe;
        }
        probe += 3.0;
    }
    boxes
}

/// Opens quick settings on the monitor, waits for the layer and returns it.
fn open_quick_settings(monitor: &Monitor) -> common::LayerInfo {
    assert_eq!(shade(&["openOn", &monitor.name, "quickSettings"]), "");
    assert!(wait_for(Duration::from_secs(5), || shade_layer(
        &monitor.name
    )
    .is_some()));
    sleep(Duration::from_millis(900));
    shade_layer(&monitor.name).expect("the shade's layer")
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_edit_mode_moves_adds_removes_and_resets() {
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", MODULES),
        ],
        Duration::from_secs(30),
    );
    let monitor = first_monitor();
    let layer = open_quick_settings(&monitor);
    assert_eq!(shade(&["edit", "on"]), format!("editing {}", monitor.name));
    assert!(
        shade(&["qsState"]).starts_with("editing 1/"),
        "{}",
        shade(&["qsState"])
    );
    // Nothing saved yet: the default layout, Internet and Bluetooth first, both large.
    let layout = qs_layout();
    assert_eq!(layout["saved"], serde_json::json!({}));
    let shown = shown_keys();
    let order: Vec<&str> = shown.iter().map(String::as_str).take(2).collect();
    assert_eq!(order, ["internet", "bt"], "{layout}");

    let row = first_row(&layer);
    let internet = *row
        .get("internet")
        .expect("the Internet tile in the first row");
    let bt = *row.get("bt").expect("the Bluetooth tile in the first row");
    assert!(internet.right < bt.left, "{internet:?} {bt:?}");

    // A held finger lifts Internet (375 ms); dropped on Bluetooth's end half it goes after it.
    let (from_x, from_y) = internet.center();
    assert_eq!(
        shade(&["editPress", &format!("{from_x}"), &format!("{from_y}")]),
        "tile internet"
    );
    sleep(Duration::from_millis(600));
    assert!(
        shade(&["qsState"]).contains("move:internet"),
        "{}",
        shade(&["qsState"])
    );
    let to_x = bt.right - 4.0;
    assert_eq!(
        shade(&["editMove", &format!("{to_x}"), &format!("{from_y}"), "300"]),
        "moving"
    );
    sleep(Duration::from_millis(600));
    assert_eq!(shade(&["editRelease"]), "released");
    sleep(Duration::from_millis(600));
    let saved = saved_keys();
    assert_eq!(&saved[..2], ["bt", "internet"], "{saved:?}");
    assert!(
        shade(&["qsState"]).contains(" internet -"),
        "the dragged tile is selected"
    );
    // By pixels: the selected tile's outline (primary, 4 dp outside the tile) is now around Bluetooth's old place, at
    // its end edge, and gone from Internet's old start edge.
    let primary = baseline_dark("primary");
    let shot = common::screenshot(&monitor.name);
    let near = |x: f64, y: f64| {
        (-4..=4).any(|dx| {
            distance(
                pixel_at(&shot, monitor.scale, x + f64::from(dx), y),
                primary,
            ) <= 8
        })
    };
    let (_, middle) = internet.center();
    // The probed right edges stop short of the tiles' ends: `editTap` selects the tile it hits, and the selected
    // tile's resize handle (24 dp wide, centred on its end edge) answers `handle`, not `tile`. So the outline's end is
    // looked for in the 24 px past Bluetooth's probed end: the last primary pixel of the row there.
    let outline_end = (0..=24)
        .rev()
        .map(|dx| bt.right + f64::from(dx))
        .find(|&x| distance(pixel_at(&shot, monitor.scale, x, middle), primary) <= 8);
    assert!(
        outline_end.is_some_and(|x| x > bt.right),
        "the outline after the move: {outline_end:?} past {}",
        bt.right
    );
    assert!(
        !near(internet.left - 4.0, middle),
        "no outline at the old place"
    );

    // editAdd, editRemove, with a library tile the rig always offers: Disk usage (the mount table and statvfs; the
    // rig's system bus has no NetworkManager, so no VPN profile offers the VPN tile).
    assert!(
        qs_layout()["library"].to_string().contains("\"diskusage\""),
        "{}",
        qs_layout()
    );
    assert_eq!(shade(&["editAdd", "diskusage"]), "added");
    assert_eq!(shade(&["editAdd", "diskusage"]), "not added");
    assert_eq!(saved_keys().last().map(String::as_str), Some("diskusage"));
    assert_eq!(shade(&["editRemove", "diskusage"]), "removed");
    assert!(!saved_keys().contains(&"diskusage".to_owned()));
    assert_eq!(shade(&["editRemove", "diskusage"]), "not removed");
    // editResize, editSelect.
    assert_eq!(shade(&["editResize", "bt", "small"]), "resized");
    assert_eq!(qs_layout()["saved"]["tiles"][0]["size"], "small");
    assert_eq!(shade(&["editSelect", "bt"]), "bt");
    // editReset: the default tiles again (nothing saved).
    assert_eq!(shade(&["editReset"]), "reset");
    assert_eq!(qs_layout()["saved"], serde_json::json!({}));
    assert_eq!(shade(&["editReset"]), "reset");
    let order = shown_keys();
    assert_eq!(&order[..2], ["internet", "bt"]);
    assert_eq!(shade(&["edit", "off"]), "idle");
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_pages_swipe_and_a_click_opens_details() {
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", MODULES),
        ],
        Duration::from_secs(30),
    );
    let monitor = first_monitor();
    let layer = open_quick_settings(&monitor);
    // Every tile of the library placed, every tile large: more than one page (the rig's services offer a dozen
    // tiles or so; two columns each fill more rows than a page holds).
    let library = qs_layout()["library"].clone();
    for group in library.as_array().into_iter().flatten() {
        for key in group["keys"].as_array().into_iter().flatten() {
            assert_eq!(
                shade(&["editAdd", key.as_str().unwrap_or_default()]),
                "added"
            );
        }
    }
    for key in shown_keys() {
        assert_eq!(shade(&["editResize", &key, "large"]), "resized");
    }
    sleep(Duration::from_millis(600));
    let pages = shade(&["pages"]);
    let count: usize = pages
        .split('/')
        .nth(1)
        .and_then(|n| n.parse().ok())
        .expect("pages answers current/count");
    assert!(count >= 2, "{pages}");
    assert_eq!(pages, format!("1/{count}"));
    // The first row's tiles as the edit mode's probe finds them.
    assert_eq!(shade(&["edit", "on"]), format!("editing {}", monitor.name));
    let row = first_row(&layer);
    assert_eq!(shade(&["edit", "off"]), "idle");
    let internet = *row.get("internet").expect("Internet in the first row");
    sleep(Duration::from_millis(400));
    let before = common::screenshot(&monitor.name);

    // A swipe to the left by more than a fifth of the pages' width: the next page.
    assert_eq!(shade(&["swipePages", "-600", "300"]), "swiping");
    assert!(
        wait_for(Duration::from_secs(3), || shade(&["pages"])
            == format!("2/{count}")),
        "{}",
        shade(&["pages"])
    );
    sleep(Duration::from_millis(500));
    let after = common::screenshot(&monitor.name);
    // By pixels: Internet's tile is no longer where it was (another page's tiles, or none, are there).
    let (cx, cy) = internet.center();
    let samples: Vec<(f64, f64)> = (0..8)
        .map(|i| {
            (
                internet.left + (internet.right - internet.left) * (f64::from(i) + 0.5) / 8.0,
                cy,
            )
        })
        .collect();
    let changed = samples
        .iter()
        .filter(|(x, y)| {
            distance(
                pixel_at(&before, monitor.scale, *x, *y),
                pixel_at(&after, monitor.scale, *x, *y),
            ) > 8
        })
        .count();
    assert!(changed >= 2, "the page changed under ({cx}, {cy})");
    // Back to the first page by the IPC: Internet's tile is where it was.
    assert_eq!(shade(&["page", "1"]), format!("1/{count}"));
    sleep(Duration::from_millis(600));
    let changed_in = |shot: &(u32, u32, Vec<u8>)| {
        samples
            .iter()
            .filter(|(x, y)| {
                distance(
                    pixel_at(&before, monitor.scale, *x, *y),
                    pixel_at(shot, monitor.scale, *x, *y),
                ) > 8
            })
            .count()
    };
    let back = common::screenshot(&monitor.name);
    if changed_in(&back) >= 2 {
        // Not page 1 yet: a second screenshot tells a settle that got no frames from a page that is not drawn.
        sleep(Duration::from_millis(400));
        let again = common::screenshot(&monitor.name);
        assert!(
            changed_in(&again) >= 2,
            "{NO_FRAMES} (page 1 under ({cx}, {cy}))"
        );
        panic!("page 1 is not under ({cx}, {cy}) after `page 1`");
    }

    // A click on the large Internet tile's body (right of its icon target): its details, "wifi".
    click(&monitor, (internet.right - 12.0, cy));
    assert!(
        wait_for(Duration::from_secs(3), || shade(&["status"])
            .ends_with(" wifi")),
        "{}\n{}",
        shade(&["status"]),
        shell.log_text()
    );
    sleep(Duration::from_millis(500));
    let details = common::screenshot(&monitor.name);
    let changed = samples
        .iter()
        .filter(|(x, y)| {
            distance(
                pixel_at(&before, monitor.scale, *x, *y),
                pixel_at(&details, monitor.scale, *x, *y),
            ) > 8
        })
        .count();
    assert!(changed >= 2, "the details took the tiles' place");
    assert_eq!(shade(&["details", ""]), "");
    assert!(wait_for(Duration::from_secs(3), || shade(&["status"])
        .ends_with(" -")));
    assert_eq!(shade(&["editReset"]), "reset");
    assert!(
        !shell.log_text().contains("panicked"),
        "{}",
        shell.log_text()
    );
}
