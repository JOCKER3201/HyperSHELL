// hyper-shell, no QML counterpart: rig tests of the home screen's drag and drop (Modules/Home, Core/DragController.qml)
// on the rig's first output: an app placed on the desktop is drawn at its cell, a finger's long press lifts it with its
// menu and drags it to another cell, onto another app it makes a folder; a desktop folder opens in the home overlay
// with the keyboard and is renamed through the dev hooks' keys and through hypertk-keyboard; an app lifted in all apps
// spring-loads the desktop over the drop target bar's desktop button and lands on a free cell; a drop on Remove
// removes; hypertk-pointer drags an icon to another cell and into a folder; a pointer's right click on a desktop icon
// opens its menu (docs/SHELL-P3.md, "Tests"). `home addToDesktop` (the owner's notes, entry 25), with the dev hooks
// off: the app on the first free cell of the screen's desktop (`home_grid::first_free_cell` of the cells `home state`
// reports), the focused screen for an empty output, and every refusal.
//
// Fingers are the module's dev IPC (`home press/longpress/move/release`, HYPER_SHELL_DEV=1): the rig has no
// touchscreen. Expected cells come from hyper-shell-logic (`density`, `profile`, `all_apps_layout`, `home_desktop`,
// `home_grid`: the verified port of the QML's JS) with the output as `hyperctl monitors -j` reports it; the model from
// `home state` and the settings' `home_items` (the state file). hypertk-pointer presses only the left button: the right click is
// this test's own `zwlr_virtual_pointer_v1` on the rig's display (HyperTK's protocol bindings, as hypertk-pointer uses
// them). Programs: `$HYPERTK_POINTER` and `$HYPERTK_KEYBOARD`, else HyperTK's target directory beside this workspace.
//
// Owner: p3-home; the owner's newest changes (`addToDesktop`): next-p3 (docs/NEXT-PORT.md).

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::app_drawer::all_apps_layout::DockEdge;
use hyper_shell_logic::core::density::{self, Input, Metrics};
use hyper_shell_logic::core::home_grid::{self, Layout};
use hyper_shell_logic::core::profile::{self, Bands, Edge, Inputs};
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::home::home_desktop::{self, GridInput, IconMetricsInput};
use hypertk::protocols::GlobalList;
use hypertk::protocols::wayland::{CcWlOutput, WL_OUTPUT_INTERFACE, WlPointerButtonState};
use hypertk::protocols::wlr_virtual_pointer_unstable_v1::{
    CcZwlrVirtualPointerManagerV1, CcZwlrVirtualPointerV1,
    ZWLR_VIRTUAL_POINTER_MANAGER_V1_INTERFACE,
};
use hypertk::wayland_client::Connection;
use serde_json::Value;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
const DESK: Inputs = Inputs {
    touch: false,
    pointer: true,
    keyboard: true,
    tablet_mode: false,
};

/// The fixture applications (no icon theme has them: letter tiles).
const APPS: [(&str, &str); 3] = [
    ("org.example.RigFiles", "Rig Files"),
    ("org.example.RigNotes", "Rig Notes"),
    ("org.example.RigTerminal", "Rig Terminal"),
];

/// The rig's first output as `hyperctl monitors -j` reports it, with what ScreenProfile.qml and DesktopGrid.qml
/// compute.
struct Screen {
    name: String,
    width: f64,
    height: f64,
    scale: f64,
    grid: Layout,
}

impl Screen {
    fn first() -> Screen {
        let monitor = common::monitors().into_iter().next().expect("a monitor");
        let number = |name: &str| monitor[name].as_f64().unwrap_or(0.0);
        let scale = number("scale").max(1.0);
        let (width, height) = (number("width") / scale, number("height") / scale);
        let metrics: Metrics = density::measure(&Input {
            mode_width: Some(number("width")),
            mode_height: Some(number("height")),
            mm_width: Some(number("physicalWidth")),
            mm_height: Some(number("physicalHeight")),
            logical_width: width,
            logical_height: height,
            scale: Some(scale),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        });
        let layout = profile::profile(&metrics, &DESK);
        let frame = profile::snap(layout.frame_thickness, metrics.scale);
        let bands = Bands {
            top: frame.max(layout.panel_height),
            bottom: frame,
            left: frame,
            right: frame,
        };
        let edge = profile::dock_edge(width, height, None);
        let dp = |value: f64| profile::snap(value * metrics.px_per_dp, metrics.scale);
        let dock = profile::dock_strip_thickness(layout.dock_thickness, frame);
        let work_area = profile::work_area(width, height, &bands, edge, dock, None);
        let drawer =
            profile::drawer_geometry(width, height, &bands, edge, dock, 1.0, metrics.scale, None)
                .drawer;
        let icons = home_desktop::icon_metrics(&IconMetricsInput {
            large_screen: layout.large_screen,
            touch_first: layout.touch_first,
            area_width: drawer.width,
            area_height: drawer.height,
            screen_width: width,
            screen_height: height,
            px_per_dp: Some(metrics.px_per_dp),
            dp: Some(&dp),
            dock_edge: if edge == Edge::Right {
                DockEdge::Right
            } else {
                DockEdge::Bottom
            },
        });
        let grid = home_desktop::grid(&GridInput {
            work_area,
            width_dp: metrics.width_dp,
            height_dp: metrics.height_dp,
            large_screen: layout.large_screen,
            touch_first: layout.touch_first,
            icon_size: icons.icon_size,
            label_line_height: Some(icons.label_line_height),
            dp: Some(&dp),
        });
        Screen {
            name: monitor["name"].as_str().unwrap_or_default().to_owned(),
            width,
            height,
            scale,
            grid,
        }
    }

    fn icon_rect(&self, col: i32, row: i32) -> Rect {
        home_grid::icon_rect(&self.grid, col, row)
    }

    fn icon_center(&self, col: i32, row: i32) -> (f64, f64) {
        let center = home_grid::icon_center(&self.grid, col, row);
        (center.x, center.y)
    }
}

/// A directory of the test under `CARGO_TARGET_TMPDIR`, made empty.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("rig-home")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// The Vulkan drivers' manifests of the system's data directories (the fixture replaces `XDG_DATA_DIRS`).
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
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .collect();
        found.sort();
        files.extend(
            found
                .into_iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
    }
    files.join(":")
}

/// The shell with the fixture applications as its only ones and the dev hooks.
fn start(name: &str) -> common::RunningShell {
    let dir = scratch(name);
    let applications = dir.join("share").join("applications");
    std::fs::create_dir_all(&applications).expect("the applications directory");
    for (id, app_name) in APPS {
        // Never started by these tests; `true` keeps a launch harmless.
        let text = format!("[Desktop Entry]\nType=Application\nName={app_name}\nExec=true\n");
        std::fs::write(applications.join(format!("{id}.desktop")), text).expect("a desktop file");
    }
    let config = dir.join("etc");
    std::fs::create_dir_all(&config).expect("the configuration directory");
    let data = dir.join("share").to_string_lossy().into_owned();
    let config = config.to_string_lossy().into_owned();
    let drivers = vulkan_drivers();
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            // The modules these tests need: the desktop (Wallpaper), all apps and the home overlay; the frame and its
            // dock come with every shell.
            ("HYPER_SHELL_MODULES", "Wallpaper,AppDrawer,Home"),
            ("XDG_DATA_DIRS", &data),
            ("XDG_CONFIG_DIRS", &config),
            ("VK_DRIVER_FILES", &drivers),
        ],
        Duration::from_secs(30),
    );
    // The desktop entries are read after the shell starts: a probe item is named by its entry once they are.
    let screen = Screen::first();
    let probe = home(&["place", &screen.name, "org.example.RigFiles", "0", "0"]);
    assert!(
        wait_for(Duration::from_secs(10), || desktop_item(&screen, &probe)
            .is_some_and(|item| item["name"] == "Rig Files")),
        "the entries were not read"
    );
    assert_eq!(home(&["clear"]), "ok");
    shell
}

/// `hyper-shell ipc home ARGS`'s answer, without its newline.
fn home(args: &[&str]) -> String {
    let mut call = vec!["home"];
    call.extend_from_slice(args);
    let (code, answer) = common::ipc(&call);
    assert_eq!(code, 0, "ipc home {args:?}: {answer}");
    answer.trim_end_matches('\n').to_owned()
}

fn state() -> Value {
    serde_json::from_str(&home(&["state"])).expect("home state is JSON")
}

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

fn number(value: f64) -> String {
    format!("{value:.1}")
}

/// A desktop item of `home state` by id.
fn desktop_item(screen: &Screen, id: &str) -> Option<Value> {
    state()["desktop"][&screen.name]["items"]
        .as_array()?
        .iter()
        .find(|item| item["id"] == id)
        .cloned()
}

fn cell_of(screen: &Screen, id: &str) -> Option<(i64, i64)> {
    desktop_item(screen, id).map(|item| {
        (
            item["col"].as_i64().unwrap_or(-1),
            item["row"].as_i64().unwrap_or(-1),
        )
    })
}

fn rect_of(value: &Value) -> Rect {
    let field = |name: &str| value[name].as_f64().unwrap_or(0.0);
    Rect::new(field("x"), field("y"), field("width"), field("height"))
}

/// The settings' `home_items` (the model's JSON text, a key of the state file).
fn home_items_setting(shell: &common::RunningShell) -> String {
    common::shell_setting(&shell.dir, "home_items")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A pixel of a screenshot at a point of the output (logical px).
fn pixel_at(shot: &(u32, u32, Vec<u8>), scale: f64, x: f64, y: f64) -> [u8; 3] {
    let (width, height, data) = shot;
    let px = ((x * scale) as u32).min(width - 1);
    let py = ((y * scale) as u32).min(height - 1);
    let i = ((py * width + px) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
}

/// How much a square of `size` around (x, y) varies from its corner pixel: a drawn icon differs from the plain
/// wallpaper around it.
fn varies(shot: &(u32, u32, Vec<u8>), scale: f64, rect: &Rect) -> u8 {
    let reference = pixel_at(shot, scale, rect.x + 1.0, rect.y + 1.0);
    let mut most = 0;
    for step in 1..8 {
        let t = f64::from(step) / 8.0;
        for (x, y) in [
            (rect.x + rect.width * t, rect.y + rect.height / 2.0),
            (rect.x + rect.width / 2.0, rect.y + rect.height * t),
        ] {
            let pixel = pixel_at(shot, scale, x, y);
            let difference = pixel
                .iter()
                .zip(reference)
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap_or(0);
            most = most.max(difference);
        }
    }
    most
}

/// A HyperTK demo program: `$variable`, else HyperTK's target directory beside this workspace.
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
        .unwrap_or_else(|| panic!("{name} missing: build it in HyperTK (cargo build -p hypertk-demo --bins) or set {variable}"))
}

/// `hypertk-pointer --output NAME --extent W H STEPS...`.
fn pointer(screen: &Screen, steps: &[String]) {
    let status = crate::common::rig_command(hypertk_program("hypertk-pointer", "HYPERTK_POINTER"))
        .args(["--output", &screen.name, "--extent"])
        .args([
            screen.width.round().to_string(),
            screen.height.round().to_string(),
        ])
        .args(steps)
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// A pointer's drag from one point to another over `ms` (the left button held), the pointer settled first.
fn pointer_drag(screen: &Screen, from: (f64, f64), to: (f64, f64), ms: u64) {
    let steps: Vec<String> = [
        "wait",
        "300",
        "move",
        &from.0.round().to_string(),
        &from.1.round().to_string(),
        "wait",
        "300",
        "drag",
        &from.0.round().to_string(),
        &from.1.round().to_string(),
        &to.0.round().to_string(),
        &to.1.round().to_string(),
        &ms.to_string(),
        "wait",
        "1000",
    ]
    .iter()
    .map(|step| (*step).to_owned())
    .collect();
    pointer(screen, &steps);
}

/// `BTN_RIGHT` of linux/input-event-codes.h.
const BTN_RIGHT: u32 = 0x111;

/// A right click at `at` (the output's logical px) with a virtual pointer on the rig's display, made on the output as
/// hypertk-pointer makes its own: moved there and settled, then the right button pressed, `held` run, and the button
/// released.
fn pointer_right_click(screen: &Screen, at: (f64, f64), held: impl FnOnce()) {
    // The rig's display as an absolute path (the test process itself has no WAYLAND_DISPLAY or XDG_RUNTIME_DIR).
    let display = common::rig_wayland_display();
    let conn = Connection::connect(Some(&display))
        .unwrap_or_else(|error| panic!("the rig's display {display}: {error}"));
    let globals = GlobalList::new(&conn).expect("the globals");
    let manager = CcZwlrVirtualPointerManagerV1::new(
        globals
            .bind(&ZWLR_VIRTUAL_POINTER_MANAGER_V1_INTERFACE, 1..=2)
            .expect("zwlr_virtual_pointer_manager_v1"),
    );
    let mut outputs = Vec::new();
    for info in globals.find_all("wl_output") {
        let proxy = globals
            .bind_global(&info, &WL_OUTPUT_INTERFACE, 4..=4)
            .expect("wl_output v4");
        let output = CcWlOutput::new(proxy);
        let name: Rc<RefCell<Option<String>>> = Rc::default();
        let slot = name.clone();
        output.set_name(move |_, n| *slot.borrow_mut() = Some(n.to_owned()));
        outputs.push((output, name));
    }
    conn.roundtrip().expect("roundtrip");
    let output = outputs
        .iter()
        .find(|(_, name)| name.borrow().as_deref() == Some(screen.name.as_str()))
        .map(|(output, _)| output.clone())
        .unwrap_or_else(|| panic!("no output named {}", screen.name));
    let pointer = CcZwlrVirtualPointerV1::new(
        manager
            .send_create_virtual_pointer_with_output(None, Some(&output))
            .expect("create_virtual_pointer_with_output"),
    );
    let start = Instant::now();
    let time = || start.elapsed().as_millis() as u32;
    let extent = (screen.width.round() as u32, screen.height.round() as u32);
    let motion = |x: f64, y: f64| {
        pointer.send_motion_absolute(
            time(),
            x.round() as u32,
            y.round() as u32,
            extent.0,
            extent.1,
        );
        pointer.send_frame();
        conn.roundtrip().expect("roundtrip");
    };
    // The rig has no pointer of its own: HyperWM gives the seat a pointer with this virtual pointer's first event,
    // and the shell binds it and is entered only then, so that first motion does not reach the shell; nor does a
    // second one to the same place (the cursor is already there). A first motion beside the point, then the point.
    sleep(Duration::from_millis(300));
    motion(at.0 + 8.0, at.1 + 8.0);
    sleep(Duration::from_millis(300));
    motion(at.0, at.1);
    sleep(Duration::from_millis(300));
    pointer.send_button(time(), BTN_RIGHT, WlPointerButtonState::PRESSED);
    pointer.send_frame();
    conn.roundtrip().expect("roundtrip");
    sleep(Duration::from_millis(30));
    held();
    pointer.send_button(time(), BTN_RIGHT, WlPointerButtonState::RELEASED);
    pointer.send_frame();
    conn.roundtrip().expect("roundtrip");
    sleep(Duration::from_millis(300));
    pointer.send_destroy();
    manager.send_destroy();
    conn.roundtrip().expect("roundtrip");
}

/// `hypertk-keyboard STEPS...` into the focused surface.
fn keyboard(steps: &[&str]) {
    let status =
        crate::common::rig_command(hypertk_program("hypertk-keyboard", "HYPERTK_KEYBOARD"))
            .args(steps)
            .status()
            .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_placed_app_is_drawn_at_its_cell_and_a_finger_drags_it_to_another() {
    let _shell = start("placed");
    let screen = Screen::first();
    let id = home(&["place", &screen.name, "org.example.RigFiles", "1", "1"]);
    assert_ne!(id, "not placed");
    assert!(wait_for(Duration::from_secs(5), || cell_of(&screen, &id)
        == Some((1, 1))));
    let item = desktop_item(&screen, &id).expect("on the desktop");
    assert_eq!(item["name"], "Rig Files");
    let expected = screen.icon_rect(1, 1);
    let drawn = rect_of(&item["rect"]);
    assert!(
        (drawn.x - expected.x).abs() < 0.1
            && (drawn.y - expected.y).abs() < 0.1
            && (drawn.width - expected.width).abs() < 0.1,
        "the cell: {drawn:?} vs {expected:?}"
    );
    // Its letter tile is drawn there; an empty cell beside it shows the plain wallpaper.
    sleep(Duration::from_millis(500));
    let shot = common::screenshot(&screen.name);
    assert!(
        varies(&shot, screen.scale, &expected) > 40,
        "the icon is drawn at its cell"
    );
    assert!(
        varies(&shot, screen.scale, &screen.icon_rect(4, 3)) < 40,
        "an empty cell is plain"
    );
    // A finger's long press lifts it with its menu.
    let from = screen.icon_center(1, 1);
    home(&["longpress", &screen.name, &number(from.0), &number(from.1)]);
    sleep(Duration::from_millis(450));
    let lifted = state();
    assert_eq!(lifted["drag"]["phase"], "preDrag");
    assert_eq!(lifted["menu"]["title"], "Rig Files");
    assert_eq!(lifted["menu"]["actions"][0], "Remove from desktop");
    // Moved to another cell, it lands there.
    let to = screen.icon_center(3, 2);
    home(&["move", &number(to.0), &number(to.1), "200"]);
    sleep(Duration::from_millis(400));
    assert_eq!(state()["menu"], Value::Null, "the drag closed the menu");
    let result: Value = serde_json::from_str(&home(&["release"])).expect("the drop's result");
    assert_eq!(result["action"], "placed");
    assert!(wait_for(Duration::from_secs(5), || cell_of(&screen, &id)
        == Some((3, 2))));
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn an_app_dropped_on_another_makes_a_folder_renamed_with_the_keyboard() {
    let shell = start("folder");
    let screen = Screen::first();
    let a = home(&["place", &screen.name, "org.example.RigFiles", "0", "1"]);
    let b = home(&["place", &screen.name, "org.example.RigNotes", "2", "1"]);
    assert!(wait_for(Duration::from_secs(5), || cell_of(&screen, &b)
        == Some((2, 1))));
    let from = screen.icon_center(0, 1);
    let to = screen.icon_center(2, 1);
    home(&["longpress", &screen.name, &number(from.0), &number(from.1)]);
    sleep(Duration::from_millis(450));
    home(&["move", &number(to.0), &number(to.1), "300"]);
    sleep(Duration::from_millis(500));
    // The ring of the app that takes the drop as a folder.
    assert_eq!(state()["drag"]["acceptingItem"], b.as_str());
    let result: Value = serde_json::from_str(&home(&["release"])).expect("the drop's result");
    assert_eq!(result["action"], "folderCreated");
    let folders = state()["folders"].clone();
    let (folder, value) = folders
        .as_object()
        .and_then(|folders| folders.iter().next())
        .map(|(id, value)| (id.clone(), value.clone()))
        .expect("a folder");
    assert_eq!(value["items"], serde_json::json!([a, b]));
    assert_eq!(value["container"], "desktop");
    // Opened, the home overlay maps with the panel and takes the keyboard.
    assert_eq!(home(&["folder", &screen.name, &folder]), "desktop");
    assert!(wait_for(Duration::from_secs(5), || common::layers()
        .iter()
        .any(|layer| layer.output == screen.name
            && layer.namespace == "hyper-shell:home"
            && layer.level == 3)));
    let open = state()["openFolder"].clone();
    assert_eq!(open["folderId"], folder.as_str());
    let panel = rect_of(&open["panelRect"]);
    assert!(panel.width > 0.0 && panel.height > 0.0);
    sleep(Duration::from_millis(600));
    let shot = common::screenshot(&screen.name);
    assert!(
        varies(&shot, screen.scale, &panel) > 20,
        "the panel is drawn"
    );
    // The dev hooks' keys: Tab to the name, type, Enter. The rig's seat has no keyboard of its own, and a window has
    // active focus only while it has the seat's keyboard: a virtual keyboard stays in the seat meanwhile.
    let mut seat_keyboard =
        crate::common::rig_command(hypertk_program("hypertk-keyboard", "HYPERTK_KEYBOARD"))
            .args(["wait", "8000"])
            .spawn()
            .expect("hypertk-keyboard");
    sleep(Duration::from_millis(800));
    assert_eq!(home(&["key", "tab"]), "ok");
    assert!(
        wait_for(Duration::from_secs(3), || home(&["type", ""]) == "ok"),
        "the name field took the keyboard: {:?}; the overlays' keyboard: {}; HyperWM's active window: {}",
        home(&["type", ""]),
        state()["keyboard"],
        common::hyperctl(&["-j", "activewindow"]).trim()
    );
    assert_eq!(home(&["type", "Games"]), "ok");
    assert_eq!(home(&["key", "enter"]), "ok");
    let _ = seat_keyboard.kill();
    let _ = seat_keyboard.wait();
    let name = || {
        state()["folders"][&folder]["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    assert!(
        wait_for(Duration::from_secs(3), || name().ends_with("Games")),
        "{}",
        name()
    );
    // hypertk-keyboard: the overlay has the keyboard exclusively.
    home(&["closeFolder"]);
    assert_eq!(home(&["folder", &screen.name, &folder]), "desktop");
    sleep(Duration::from_millis(500));
    keyboard(&[
        "wait", "300", "key", "Tab", "wait", "100", "key", "ctrl+a", "type", "Work", "key",
        "Return", "wait", "300",
    ]);
    assert!(
        wait_for(Duration::from_secs(5), || name() == "Work"),
        "{}",
        name()
    );
    assert!(
        wait_for(Duration::from_secs(5), || home_items_setting(&shell)
            .contains("\"Work\"")),
        "the settings: {}",
        home_items_setting(&shell)
    );
}

/// Finds an all apps cell by long-pressing down the drawer's grid until an app other than `exclude` lifts; its point,
/// or what the presses met when none lifts (the drawer's state, every press that lifted something or left the drag
/// out of idle, the excluded app's presses with the menu after them, and how many presses met each surface).
fn lift_from_all_apps(screen: &Screen, exclude: &str) -> Result<(f64, f64), String> {
    let mut seen: Vec<String> = Vec::new();
    let mut surfaces: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let progress = {
        let (code, answer) = common::ipc(&["appdrawer", "state"]);
        assert_eq!(code, 0);
        answer
    };
    assert!(
        progress.contains("\"state\":\"open\""),
        "all apps is open: {progress}"
    );
    let step = screen.grid.icon_size;
    let mut y = 0.0;
    while y < screen.height {
        let mut x = 0.0;
        while x < screen.width {
            let surface = home(&["press", &screen.name, &number(x), &number(y)]);
            *surfaces.entry(surface.clone()).or_default() += 1;
            if surface == "drawer" {
                sleep(Duration::from_millis(450));
                let drag = state()["drag"].clone();
                if drag["phase"] == "preDrag" && drag["source"]["container"] == "allApps" {
                    if drag["item"]["app"] != exclude {
                        return Ok((x, y));
                    }
                    // The excluded app: let go in place; its menu stays up and takes the next press, so it closes.
                    home(&["cancel"]);
                    let escape = common::ipc(&["appdrawer", "key", "escape"]).1;
                    if seen.len() < 40 {
                        seen.push(format!(
                            "({x}, {y}) the excluded {exclude}, then escape {:?}, the menu {}, the drag {}",
                            escape.trim(),
                            state()["menu"],
                            state()["drag"]["phase"]
                        ));
                    }
                    x += step;
                    continue;
                }
                if drag["phase"] != "idle" && seen.len() < 40 {
                    seen.push(format!(
                        "({x}, {y}) {} from {} of {}",
                        drag["phase"], drag["source"]["container"], drag["item"]["app"]
                    ));
                }
            }
            home(&["cancel"]);
            x += step;
        }
        y += step;
    }
    Err(format!(
        "the drawer: {}; the presses met {surfaces:?}; the drags: {seen:?}; the menu: {}",
        common::ipc(&["appdrawer", "state"]).1.trim(),
        state()["menu"]
    ))
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn an_app_from_all_apps_spring_loads_the_desktop_and_lands_on_a_free_cell() {
    let _shell = start("all-apps");
    let screen = Screen::first();
    let open = || {
        let (code, _) = common::ipc(&["shell", "drawer"]);
        assert_eq!(code, 0);
        assert!(wait_for(Duration::from_secs(5), || common::ipc(&[
            "appdrawer",
            "state"
        ])
        .1
        .contains("\"state\":\"open\"")));
    };
    let carry = |target: (f64, f64), exclude: &str| -> Value {
        let at = lift_from_all_apps(&screen, exclude)
            .unwrap_or_else(|met| panic!("an app lifts in all apps: {met}"));
        // Past 16 dp to a drag, then over the bar's desktop button for 600 ms (SPRING_LOAD_HOVER_MS 500).
        home(&["move", &number(at.0 + 40.0), &number(at.1 + 40.0), "100"]);
        sleep(Duration::from_millis(300));
        let bar = state()["dropBar"].clone();
        let desktop = bar["buttons"]
            .as_array()
            .and_then(|buttons| buttons.iter().find(|button| button["name"] == "desktop"))
            .map(|button| rect_of(&button["rect"]))
            .expect("the desktop button");
        home(&[
            "move",
            &number(desktop.x + desktop.width / 2.0),
            &number(desktop.y + desktop.height / 2.0),
            "100",
        ]);
        // All apps closes from the hover on (500 ms), and once it is closed the desktop shows.
        assert!(
            wait_for(Duration::from_secs(5), || state()["drag"]["desktopVisible"]
                == true),
            "the desktop shows: {}",
            common::ipc(&["appdrawer", "state"]).1
        );
        assert!(
            !common::ipc(&["appdrawer", "state"])
                .1
                .contains("\"state\":\"open\""),
            "all apps closed"
        );
        home(&["move", &number(target.0), &number(target.1), "200"]);
        sleep(Duration::from_millis(400));
        serde_json::from_str(&home(&["release"])).expect("the drop's result")
    };
    open();
    let first = carry(screen.icon_center(1, 2), "");
    assert_eq!(first["action"], "placed");
    let placed = first["itemId"].as_str().unwrap_or_default().to_owned();
    assert!(wait_for(Duration::from_secs(5), || cell_of(
        &screen, &placed
    ) == Some((1, 2))));
    sleep(Duration::from_millis(800));
    open();
    // Another app (an app does not fold onto an item of the same app).
    let app = desktop_item(&screen, &placed)
        .map(|item| item["app"].as_str().unwrap_or_default().to_owned())
        .unwrap_or_default();
    let second = carry(screen.icon_center(1, 2), &app);
    assert_eq!(
        second["action"], "folderCreated",
        "dropped on the first, a folder"
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_drop_on_remove_removes() {
    let _shell = start("remove");
    let screen = Screen::first();
    let id = home(&["place", &screen.name, "org.example.RigTerminal", "2", "2"]);
    assert!(wait_for(Duration::from_secs(5), || cell_of(&screen, &id)
        == Some((2, 2))));
    let from = screen.icon_center(2, 2);
    home(&["longpress", &screen.name, &number(from.0), &number(from.1)]);
    sleep(Duration::from_millis(450));
    home(&[
        "move",
        &number(from.0 + 30.0),
        &number(from.1 + 30.0),
        "100",
    ]);
    sleep(Duration::from_millis(300));
    let remove = state()["dropBar"]["buttons"]
        .as_array()
        .and_then(|buttons| buttons.iter().find(|button| button["name"] == "remove"))
        .map(|button| rect_of(&button["rect"]))
        .expect("the Remove button");
    let result: Value =
        serde_json::from_str(&finger_drag_from_here(&remove)).expect("the drop's result");
    assert_eq!(result["action"], "removed");
    assert!(wait_for(Duration::from_secs(5), || desktop_item(
        &screen, &id
    )
    .is_none()));
}

/// Moves the finger that is down onto `rect`'s centre and lets go there.
fn finger_drag_from_here(rect: &Rect) -> String {
    home(&[
        "move",
        &number(rect.x + rect.width / 2.0),
        &number(rect.y + rect.height / 2.0),
        "150",
    ]);
    sleep(Duration::from_millis(400));
    home(&["release"])
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_pointer_drags_an_icon_to_another_cell_and_into_a_folder() {
    let shell = start("pointer");
    let screen = Screen::first();
    let files = home(&["place", &screen.name, "org.example.RigFiles", "0", "0"]);
    let a = home(&["place", &screen.name, "org.example.RigNotes", "3", "0"]);
    let b = home(&["place", &screen.name, "org.example.RigTerminal", "4", "0"]);
    assert!(wait_for(Duration::from_secs(5), || cell_of(&screen, &b)
        == Some((4, 0))));
    // A pointer pressing an icon and moving past the slop lifts it at once (no menu) and drops it on a free cell.
    pointer_drag(
        &screen,
        screen.icon_center(0, 0),
        screen.icon_center(2, 2),
        400,
    );
    assert!(
        wait_for(Duration::from_secs(5), || cell_of(&screen, &files)
            == Some((2, 2))),
        "moved: {:?}",
        cell_of(&screen, &files)
    );
    sleep(Duration::from_millis(800));
    let shot = common::screenshot(&screen.name);
    assert!(
        varies(&shot, screen.scale, &screen.icon_rect(2, 2)) > 40,
        "drawn at its new cell"
    );
    assert!(
        varies(&shot, screen.scale, &screen.icon_rect(0, 0)) < 40,
        "its old cell is empty"
    );
    // Onto another app: a folder of the two.
    pointer_drag(
        &screen,
        screen.icon_center(3, 0),
        screen.icon_center(4, 0),
        400,
    );
    let folder = || {
        state()["folders"].as_object().and_then(|folders| {
            folders
                .iter()
                .next()
                .map(|(id, value)| (id.clone(), value.clone()))
        })
    };
    assert!(
        wait_for(Duration::from_secs(5), || folder().is_some()),
        "no folder"
    );
    let (folder_id, value) = folder().unwrap();
    assert_eq!(value["items"], serde_json::json!([a, b]));
    // Then the moved icon into that folder: the folder ring takes it.
    pointer_drag(
        &screen,
        screen.icon_center(2, 2),
        screen.icon_center(4, 0),
        400,
    );
    assert!(wait_for(Duration::from_secs(5), || {
        state()["folders"][&folder_id]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == files.as_str()))
    }));
    assert!(home_items_setting(&shell).contains(&format!("\"{files}\"")));
    assert!(
        desktop_item(&screen, &files).is_none(),
        "in the folder, off the desktop"
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_pointer_s_right_click_on_a_desktop_icon_opens_its_menu() {
    let _shell = start("right-click");
    let screen = Screen::first();
    let id = home(&["place", &screen.name, "org.example.RigNotes", "2", "1"]);
    assert_ne!(id, "not placed");
    assert!(wait_for(Duration::from_secs(5), || cell_of(&screen, &id)
        == Some((2, 1))));
    assert_eq!(state()["menu"], Value::Null, "no menu before the click");
    // Wallpaper.qml's pointerPress: the right button on an icon lifts it with its popup (beginItemDrag(x, y, false,
    // true)); released in place, the drag ends and the popup stays.
    pointer_right_click(&screen, screen.icon_center(2, 1), || {
        // Held: lifted from the desktop with its popup.
        assert!(
            wait_for(Duration::from_secs(3), || state()["drag"]["phase"]
                == "preDrag"),
            "lifted: {}",
            state()["drag"]
        );
        let held = state();
        assert_eq!(held["drag"]["item"]["id"], id.as_str());
        assert_eq!(held["drag"]["source"]["container"], "desktop");
        assert_eq!(held["menu"]["title"], "Rig Notes");
    });
    assert!(
        wait_for(Duration::from_secs(5), || state()["menu"]["title"]
            == "Rig Notes"),
        "the menu: {}",
        state()["menu"]
    );
    let opened = state();
    assert_eq!(opened["menu"]["screen"], screen.name.as_str());
    assert_eq!(opened["menu"]["actions"][0], "Remove from desktop");
    assert!(
        wait_for(Duration::from_secs(5), || state()["drag"]["phase"]
            == "idle"),
        "released in place: {}",
        state()["drag"]
    );
    assert_eq!(state()["menu"]["title"], "Rig Notes", "the menu stays up");
    assert_eq!(
        cell_of(&screen, &id),
        Some((2, 1)),
        "the icon stays in its cell"
    );
    // Drawn on the screen.
    let card = rect_of(&opened["menu"]["rect"]);
    assert!(card.width > 0.0 && card.height > 0.0, "{card:?}");
    sleep(Duration::from_millis(600));
    let shot = common::screenshot(&screen.name);
    assert!(
        varies(&shot, screen.scale, &card) > 20,
        "the menu's card is drawn"
    );
}

/// The shell with the fixture applications as its only ones, the dev hooks off.
fn start_without_dev(name: &str) -> common::RunningShell {
    let dir = scratch(name);
    let applications = dir.join("share").join("applications");
    std::fs::create_dir_all(&applications).expect("the applications directory");
    for (id, app_name) in APPS {
        let text = format!("[Desktop Entry]\nType=Application\nName={app_name}\nExec=true\n");
        std::fs::write(applications.join(format!("{id}.desktop")), text).expect("a desktop file");
    }
    let config = dir.join("etc");
    std::fs::create_dir_all(&config).expect("the configuration directory");
    let data = dir.join("share").to_string_lossy().into_owned();
    let config = config.to_string_lossy().into_owned();
    let drivers = vulkan_drivers();
    common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", "Wallpaper,AppDrawer,Home"),
            ("XDG_DATA_DIRS", &data),
            ("XDG_CONFIG_DIRS", &config),
            ("VK_DRIVER_FILES", &drivers),
        ],
        Duration::from_secs(30),
    )
}

/// The desktop's cells of the screen as `home state` reports them.
fn placements(screen: &Screen) -> Vec<home_grid::Placement> {
    state()["desktop"][&screen.name]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| home_grid::Placement {
            item: item["id"].as_str().unwrap_or_default().to_owned(),
            col: item["col"].as_i64().unwrap_or(-1) as i32,
            row: item["row"].as_i64().unwrap_or(-1) as i32,
            kind: None,
            app: None,
        })
        .collect()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn add_to_desktop_puts_an_app_on_the_first_free_cell_without_the_dev_hooks() {
    let _shell = start_without_dev("add-to-desktop");
    let screen = Screen::first();
    assert_eq!(
        home(&["place", &screen.name, "org.example.RigFiles", "0", "0"]),
        "HYPER_SHELL_DEV is not set"
    );
    // The desktop entries are read after the shell starts: the caller asks again while the app is unknown.
    let first = home_grid::first_free_cell(
        &placements(&screen),
        screen.grid.columns,
        screen.grid.rows,
        None,
    )
    .expect("an empty desktop has room");
    let mut answer = String::new();
    assert!(
        wait_for(Duration::from_secs(10), || {
            answer = home(&["addToDesktop", &screen.name, "org.example.RigNotes"]);
            answer != "unknown app org.example.RigNotes"
                && answer != "the settings are not read yet"
        }),
        "the entries were not read: {answer}"
    );
    assert_eq!(answer, "placed");
    let notes = || {
        state()["desktop"][&screen.name]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item["name"] == "Rig Notes")
            .cloned()
    };
    assert!(wait_for(Duration::from_secs(5), || notes().is_some()));
    let item = notes().expect("on the desktop");
    assert_eq!(
        (item["col"].as_i64(), item["row"].as_i64()),
        (Some(i64::from(first.col)), Some(i64::from(first.row)))
    );
    assert_eq!(
        home(&["addToDesktop", &screen.name, "org.example.RigNotes"]),
        "already on the desktop"
    );
    // The focused screen for an empty output: the next free cell.
    let next = home_grid::first_free_cell(
        &placements(&screen),
        screen.grid.columns,
        screen.grid.rows,
        None,
    )
    .expect("room for another");
    assert_eq!(
        home(&["addToDesktop", "", "org.example.RigTerminal"]),
        "placed"
    );
    assert!(wait_for(Duration::from_secs(5), || {
        state()["desktop"][&screen.name]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|item| {
                item["name"] == "Rig Terminal"
                    && item["col"].as_i64() == Some(i64::from(next.col))
                    && item["row"].as_i64() == Some(i64::from(next.row))
            })
    }));
    assert_eq!(
        home(&["addToDesktop", "NOPE-1", "org.example.RigFiles"]),
        "no screen NOPE-1"
    );
    assert_eq!(
        home(&["addToDesktop", &screen.name, "org.example.Nope"]),
        "unknown app org.example.Nope"
    );
}
