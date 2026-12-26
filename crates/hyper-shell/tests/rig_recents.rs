// hyper-shell, no QML counterpart: rig tests of the overview (Modules/Recents) with live thumbnails: two fixture
// clients (`hypertk-toplevel --animate --color`) on one workspace, the overview opened with `ipc shell recents`, each
// window's colour inside its miniature on the screenshot and the pictures changing between two shots (live), a swipe
// up on the desk (`recents drag`) closing both windows, a desk made with `recents add right` and opened by a click of
// `hypertk-pointer`, and Escape (`recents key escape`) returning to the desk (docs/SHELL-P3.md section 15).
//
// Expected geometry: the layout from `recents state` (the tiles at scroll 0 in the window, the scroll), the window
// from `hyprctl layers -j` (the overview's layer surface over the area windows get), the clients from `hyprctl clients
// -j`, scaled by the tile's scale (tile width over the area's width), as DeskTile.qml places a window's miniature
// (recentsLayout.js `miniature`). `hypertk-toplevel` is `$HYPERTK_TOPLEVEL`, else HyperTK's target directory beside
// this workspace; `hypertk-pointer` likewise (`$HYPERTK_POINTER`).
//
// Owner: p3-recents.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The fixture windows: app id, title, colour.
const WINDOWS: [(&str, &str, [u8; 3]); 2] = [
    (
        "org.example.RigRecentsRed",
        "Rig Recents Red",
        [0xe0, 0x20, 0x30],
    ),
    (
        "org.example.RigRecentsGreen",
        "Rig Recents Green",
        [0x20, 0xc0, 0x50],
    ),
];

/// `hyprctl -j ARGS` in the rig, as JSON.
fn hyprctl(args: &[&str]) -> Value {
    let output = Command::new("hyprctl")
        .arg("-j")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl in the rig");
    assert!(output.status.success(), "hyprctl {args:?} failed");
    serde_json::from_slice(&output.stdout).expect("hyprctl's JSON")
}

/// A program of HyperTK's demo crate: `$<variable>`, else HyperTK's target directory beside this workspace.
fn hypertk_program(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../hypertk/target");
    let candidates = [
        target.join("debug").join(name),
        target.join("release").join(name),
    ];
    candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "{} missing: build it in HyperTK (cargo build -p hypertk-demo --bins) or set {variable}",
                candidates[0].display()
            )
        })
}

/// The variables of the rig a Wayland client needs.
fn client_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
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

/// A fixture window, killed by its PID on drop.
struct Client(Child);

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_client(app_id: &str, title: &str, color: [u8; 3]) -> Client {
    let color = format!("{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
    let child = Command::new(hypertk_program("hypertk-toplevel", "HYPERTK_TOPLEVEL"))
        .args([
            "--app-id",
            app_id,
            "--title",
            title,
            "--color",
            &color,
            "--animate",
            "--shm",
        ])
        .args(["--size", "640x400", "--seconds", "120"])
        .env_clear()
        .envs(client_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("hypertk-toplevel starts");
    Client(child)
}

/// The rig's clients of a class.
fn clients_of(class: &str) -> Vec<Value> {
    hyprctl(&["clients"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|client| client["class"].as_str() == Some(class))
        .collect()
}

fn wait_for(what: &str, timeout: Duration, done: impl Fn() -> bool) {
    let deadline = Instant::now() + timeout;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        sleep(Duration::from_millis(100));
    }
}

/// `recents state` as JSON (None while closed).
fn state() -> Option<Value> {
    let (code, text) = common::ipc(&["recents", "state"]);
    assert_eq!(code, 0, "recents state: {text}");
    let text = text.trim();
    if text == "closed" {
        return None;
    }
    Some(
        serde_json::from_str(text)
            .unwrap_or_else(|error| panic!("recents state {text:?}: {error}")),
    )
}

fn open_phase() -> bool {
    state().is_some_and(|state| state["phase"] == "open")
}

/// The overview's layer surface on an output.
fn recents_layer(output: &str) -> Option<common::LayerInfo> {
    common::layers()
        .into_iter()
        .find(|layer| layer.output == output && layer.namespace == "hyper-shell:recents")
}

/// A monitor of `hyprctl monitors -j` by name.
fn monitor(name: &str) -> Value {
    hyprctl(&["monitors"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .find(|monitor| monitor["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("no monitor {name}"))
}

/// The overview window's origin in its output (logical px): the layer surface's place (global) less the monitor's.
fn window_origin(layer: &common::LayerInfo, monitor: &Value) -> (f64, f64) {
    (
        f64::from(layer.x) - monitor["x"].as_f64().unwrap_or(0.0),
        f64::from(layer.y) - monitor["y"].as_f64().unwrap_or(0.0),
    )
}

/// Tile `index` of `recents state` in its output's logical px: (x, y, width, height).
fn tile_on_output(state: &Value, origin: (f64, f64), index: usize) -> (f64, f64, f64, f64) {
    let tile = &state["tiles"][index];
    let scroll = state["scroll"].as_f64().unwrap_or(0.0);
    let n = |i: usize| tile[i].as_f64().unwrap_or(0.0);
    (n(0) + scroll + origin.0, n(1) + origin.1, n(2), n(3))
}

/// The share of pixels of `color` (each channel within 48) on a grid inside a rect of the output (logical px).
fn share_of(
    shot: &(u32, u32, Vec<u8>),
    scale: f64,
    rect: (f64, f64, f64, f64),
    color: [u8; 3],
) -> f64 {
    let (width, height, pixels) = shot;
    let (x, y, w, h) = rect;
    let (mut hits, mut total) = (0, 0);
    for i in 1..10 {
        for j in 1..10 {
            let px = ((x + w * f64::from(i) / 10.0) * scale) as u32;
            let py = ((y + h * f64::from(j) / 10.0) * scale) as u32;
            if px >= *width || py >= *height {
                continue;
            }
            let at = ((py * width + px) * 4) as usize;
            total += 1;
            if (0..3).all(|c| pixels[at + c].abs_diff(color[c]) <= 48) {
                hits += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        f64::from(hits) / f64::from(total)
    }
}

/// The pixels of a rect of the output (logical px), for comparing two shots.
fn region(shot: &(u32, u32, Vec<u8>), scale: f64, rect: (f64, f64, f64, f64)) -> Vec<u8> {
    let (width, height, pixels) = shot;
    let (x, y, w, h) = rect;
    let mut out = Vec::new();
    let (x0, y0) = ((x * scale) as u32, (y * scale) as u32);
    let (x1, y1) = (((x + w) * scale) as u32, ((y + h) * scale) as u32);
    for py in y0..y1.min(*height) {
        for px in x0..x1.min(*width) {
            let at = ((py * width + px) * 4) as usize;
            out.extend_from_slice(&pixels[at..at + 4]);
        }
    }
    out
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn recents_shows_live_thumbnails_closes_a_desk_and_opens_a_new_one() {
    // Hyprland's default tiling, whatever earlier tests left (a phone-sized output's monocle rule hides all windows but
    // one, and their miniatures with them).
    common::reset_hyprland();
    let _shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", "Wallpaper,Recents"),
        ],
        Duration::from_secs(30),
    );
    assert_eq!(state(), None, "closed at the start");
    let clients: Vec<Client> = WINDOWS
        .iter()
        .map(|(app_id, title, color)| {
            let client = start_client(app_id, title, *color);
            wait_for(&format!("{app_id} to map"), Duration::from_secs(20), || {
                !clients_of(app_id).is_empty()
            });
            client
        })
        .collect();
    let infos: Vec<Value> = WINDOWS
        .iter()
        .map(|(app_id, _, _)| clients_of(app_id).remove(0))
        .collect();
    let workspace = infos[0]["workspace"]["id"].as_i64().expect("a workspace");
    assert_eq!(
        infos[1]["workspace"]["id"].as_i64(),
        Some(workspace),
        "both on one workspace"
    );
    let monitors = hyprctl(&["monitors"]);
    let output = monitors
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|m| m["activeWorkspace"]["id"].as_i64() == Some(workspace))
        })
        .and_then(|m| m["name"].as_str())
        .expect("the windows' monitor")
        .to_owned();
    let monitor = monitor(&output);
    let scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let (mx, my) = (
        monitor["x"].as_f64().unwrap_or(0.0),
        monitor["y"].as_f64().unwrap_or(0.0),
    );

    // Opened by `ipc shell recents` on the focused screen (the windows' one: they opened there).
    assert_eq!(common::ipc(&["shell", "recents"]).0, 0);
    wait_for("the overview to open", Duration::from_secs(10), open_phase);
    let layer = recents_layer(&output).expect("hyper-shell:recents maps on the windows' output");
    assert_eq!(layer.level, 3, "the overlay layer");
    let opened = state().expect("open");
    assert_eq!(opened["screen"], output.as_str());
    let desks = opened["desks"].as_array().expect("desks").clone();
    let index = desks
        .iter()
        .position(|desk| desk["key"] == format!("workspace:{workspace}").as_str())
        .expect("the windows' desk");
    let titles: Vec<&str> = desks[index]["windows"]
        .as_array()
        .expect("windows")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for (_, title, _) in WINDOWS {
        assert!(titles.contains(&title), "{title} in {titles:?}");
    }

    // Each window's colour inside its miniature, live: the pictures change between two shots.
    let origin = window_origin(&layer, &monitor);
    let tile = tile_on_output(&opened, origin, index);
    let tile_scale = tile.2 / f64::from(layer.w);
    // A window's miniature in the output (recentsLayout.js `miniature`).
    let whole = |info: &Value| {
        let at = |i: usize| info["at"][i].as_f64().unwrap_or(0.0);
        let size = |i: usize| info["size"][i].as_f64().unwrap_or(0.0);
        // In the area windows get: at - the monitor's origin - the area's origin.
        let x = at(0) - mx - origin.0;
        let y = at(1) - my - origin.1;
        (
            tile.0 + x * tile_scale,
            tile.1 + y * tile_scale,
            size(0) * tile_scale,
            size(1) * tile_scale,
        )
    };
    // Its lower part: below the header (30 dp) and the desk's chip, away from the moving square (y 16 to 64).
    let miniature = |info: &Value| {
        let (x, y, w, h) = whole(info);
        (x, y + h * 0.4, w, h * 0.6)
    };
    let mut seen = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut first = None;
    while !seen && Instant::now() < deadline {
        sleep(Duration::from_millis(300));
        let shot = common::screenshot(&output);
        seen = WINDOWS
            .iter()
            .zip(&infos)
            .all(|((_, _, color), info)| share_of(&shot, scale, miniature(info), *color) > 0.4);
        first = Some(shot);
    }
    assert!(seen, "each window's colour shows inside its miniature");
    sleep(Duration::from_millis(400));
    let second = common::screenshot(&output);
    let first = first.expect("a shot");
    // The white square moves 8 px every 50 ms in the windows' upper part.
    let changed = infos
        .iter()
        .any(|info| region(&first, scale, whole(info)) != region(&second, scale, whole(info)));
    assert!(changed, "the pictures are live");

    // A swipe up on the desk closes both windows (Hyprland's close request).
    let (cx, cy) = (
        tile.0 + tile.2 / 2.0 - origin.0,
        tile.1 + tile.3 / 2.0 - origin.1,
    );
    let (code, answer) = common::ipc(&[
        "recents",
        "drag",
        &cx.to_string(),
        &cy.to_string(),
        "0",
        &(-(tile.3 + 200.0)).to_string(),
        "160",
    ]);
    assert_eq!((code, answer.trim()), (0, "ok"));
    wait_for("both windows to close", Duration::from_secs(10), || {
        WINDOWS
            .iter()
            .all(|(app_id, _, _)| clients_of(app_id).is_empty())
    });
    drop(clients);
    // The last desk gone, the overview goes.
    wait_for("the overview to close", Duration::from_secs(10), || {
        state().is_none()
    });

    // A desk made with the right add-desk button, opened by a click on it.
    assert_eq!(common::ipc(&["shell", "recents"]).0, 0);
    wait_for(
        "the overview to open again",
        Duration::from_secs(10),
        open_phase,
    );
    let (code, answer) = common::ipc(&["recents", "add", "right"]);
    assert_eq!((code, answer.trim()), (0, "ok"));
    wait_for("the new desk", Duration::from_secs(5), || {
        state().is_some_and(|s| {
            s["desks"]
                .as_array()
                .is_some_and(|d| d.iter().any(|desk| desk["key"] == "new:1"))
        })
    });
    // Its spring-in settles.
    sleep(Duration::from_millis(1200));
    let reopened = state().expect("open");
    let layer = recents_layer(&output).expect("mapped");
    let desks = reopened["desks"].as_array().expect("desks").clone();
    let index = desks
        .iter()
        .position(|desk| desk["key"] == "new:1")
        .expect("new:1");
    let id: i64 = desks[index]["name"]
        .as_str()
        .unwrap_or("0")
        .parse()
        .expect("a number");
    assert_ne!(id, workspace);
    let origin = window_origin(&layer, &monitor);
    let tile = tile_on_output(&reopened, origin, index);
    // The new desk is the row's first, at the right: it may stand partly beyond the window's edge (the row moved a
    // page as it came). The middle of its part in the window.
    let right = (tile.0 + tile.2).min(origin.0 + f64::from(layer.w));
    let left = tile.0.max(origin.0);
    assert!(right - left > 40.0, "the new desk shows: {tile:?}");
    let (x, y) = ((left + right) / 2.0, tile.1 + tile.3 / 2.0);
    let logical = (
        monitor["width"].as_f64().unwrap_or(0.0) / scale,
        monitor["height"].as_f64().unwrap_or(0.0) / scale,
    );
    let status = Command::new(hypertk_program("hypertk-pointer", "HYPERTK_POINTER"))
        .args(["--output", &output, "--extent"])
        .args([logical.0.round().to_string(), logical.1.round().to_string()])
        .args([
            "wait",
            "300",
            "move",
            &x.round().to_string(),
            &y.round().to_string(),
        ])
        .args(["wait", "100", "click", "wait", "300"])
        .env_clear()
        .envs(client_env())
        .stdin(Stdio::null())
        .status()
        .expect("hypertk-pointer runs");
    assert!(status.success());
    wait_for("the new desk's workspace", Duration::from_secs(10), || {
        hyprctl(&["activeworkspace"])["id"].as_i64() == Some(id)
    });
    wait_for(
        "the overview to close after the launch",
        Duration::from_secs(10),
        || state().is_none(),
    );

    // Escape returns to the desk.
    assert_eq!(common::ipc(&["shell", "recents"]).0, 0);
    wait_for(
        "the overview to open once more",
        Duration::from_secs(10),
        open_phase,
    );
    let (code, answer) = common::ipc(&["recents", "key", "escape"]);
    assert_eq!((code, answer.trim()), (0, "ok"));
    wait_for(
        "Escape to close the overview",
        Duration::from_secs(10),
        || state().is_none() && recents_layer(&output).is_none(),
    );
    assert_eq!(
        hyprctl(&["activeworkspace"])["id"].as_i64(),
        Some(id),
        "back on the desk"
    );
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn a_tap_on_a_window_in_the_overview_activates_it() {
    // Hyprland's default tiling, whatever earlier tests left (a phone-sized output's monocle rule hides all windows but
    // one, and their miniatures with them).
    common::reset_hyprland();
    let _shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", "Wallpaper,Recents"),
        ],
        Duration::from_secs(30),
    );
    let _clients: Vec<Client> = WINDOWS
        .iter()
        .map(|(app_id, title, color)| {
            let client = start_client(app_id, title, *color);
            wait_for(&format!("{app_id} to map"), Duration::from_secs(20), || {
                !clients_of(app_id).is_empty()
            });
            client
        })
        .collect();
    // The last one opened has the focus; the tap goes to the first.
    let (first_class, first_title, _) = WINDOWS[0];
    let first = clients_of(first_class).remove(0);
    let workspace = first["workspace"]["id"].as_i64().expect("a workspace");
    wait_for(
        "the second window to take the focus",
        Duration::from_secs(10),
        || hyprctl(&["activewindow"])["class"].as_str() == Some(WINDOWS[1].0),
    );
    let output = hyprctl(&["monitors"])
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|m| m["activeWorkspace"]["id"].as_i64() == Some(workspace))
                .cloned()
        })
        .and_then(|m| m["name"].as_str().map(str::to_owned))
        .expect("the windows' monitor");
    let monitor = monitor(&output);
    assert_eq!(common::ipc(&["shell", "recents"]).0, 0);
    wait_for("the overview to open", Duration::from_secs(10), open_phase);
    let opened = state().expect("open");
    let titles = |desk: &Value| -> Vec<String> {
        desk["windows"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|w| w.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let index = opened["desks"]
        .as_array()
        .expect("desks")
        .iter()
        .position(|desk| titles(desk).iter().any(|title| title == first_title))
        .expect("the windows' desk");
    let layer = recents_layer(&output).expect("mapped");
    let origin = window_origin(&layer, &monitor);
    let tile = tile_on_output(&opened, origin, index);
    let tile_scale = tile.2 / f64::from(layer.w);
    // The middle of the first window's miniature, in the window's coordinates.
    let at = |i: usize| first["at"][i].as_f64().unwrap_or(0.0);
    let size = |i: usize| first["size"][i].as_f64().unwrap_or(0.0);
    let mx = monitor["x"].as_f64().unwrap_or(0.0);
    let my = monitor["y"].as_f64().unwrap_or(0.0);
    let x = tile.0 - origin.0 + (at(0) - mx - origin.0 + size(0) / 2.0) * tile_scale;
    let y = tile.1 - origin.1 + (at(1) - my - origin.1 + size(1) / 2.0) * tile_scale;
    // A played finger's tap (no movement).
    let (code, answer) = common::ipc(&[
        "recents",
        "drag",
        &x.to_string(),
        &y.to_string(),
        "0",
        "0",
        "80",
    ]);
    assert_eq!((code, answer.trim()), (0, "ok"));
    wait_for("the overview to close", Duration::from_secs(10), || {
        state().is_none() && recents_layer(&output).is_none()
    });
    wait_for(
        "the tapped window to be focused",
        Duration::from_secs(10),
        || hyprctl(&["activewindow"])["class"].as_str() == Some(first_class),
    );
    assert_eq!(
        hyprctl(&["activeworkspace"])["id"].as_i64(),
        Some(workspace)
    );
}
