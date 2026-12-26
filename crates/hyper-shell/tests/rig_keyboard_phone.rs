// hyper-shell, no QML counterpart: rig tests of LatinIME's keyboard (KeyboardPanel.qml with its keys, previews, more
// keys and symbols) in the shell on the rig's outputs (HTK-1 1280x720 at scale 1, HTK-2 1920x1080 at scale 1.5), typing
// into the keyboard module's fake field (docs/SHELL-P4.md, "Tests", p4-keyboard-phone).
//
// The shell runs with `HYPER_SHELL_DEV=1`, tablet mode in `HYPER_SHELL_INPUT` (the keyboards show) and the outputs'
// diagonals in `HYPER_SHELL_DISPLAYS`: HTK-1 a 6.5-inch phone (LatinIME's keyboard docked in the frame), HTK-2 an
// 8-inch tablet in the second test (LatinIME's keyboard floating, keyboardSize.js `mode`). Expected values: the text
// LatinIME's pages give for the taps (the shift key, LatinIME's Polish more keys of e, the symbols page),
// keyboardSize.js's placement for the diagonals, floating.js's remembered place. The floating keyboard's handle is
// dragged with `hypertk-pointer` (`$HYPERTK_POINTER`, else HyperTK's target directories, `common::hypertk_program`).
//
// Owner: p4-keyboard-phone.

mod common;

use std::collections::BTreeMap;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use hypertk::gvariant::Variant;
use serde_json::Value;

/// The input devices the shell is told it has: a touch screen in tablet mode.
const INPUT: &str = r#"{"touch":true,"pointer":false,"keyboard":true,"tabletMode":true}"#;
/// The rig's outputs as a 6.5-inch phone and a 13.3-inch laptop.
const DISPLAYS: &str = r#"{"HTK-1":{"diagonal":6.5},"HTK-2":{"diagonal":13.3}}"#;
/// HTK-2 as an 8-inch tablet (LatinIME's keyboard, floating).
const DISPLAYS_TABLET: &str = r#"{"HTK-1":{"diagonal":6.5},"HTK-2":{"diagonal":8}}"#;

fn start(displays: &str) -> common::RunningShell {
    common::start_shell(
        &[
            ("HYPER_SHELL_MODULES", "Keyboard"),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DISPLAYS", displays),
        ],
        Duration::from_secs(30),
    )
}

/// `hyper-shell ipc keyboard ARGS...`'s answer (exit code 0 asserted).
fn keyboard(args: &[&str]) -> String {
    let mut all = vec!["keyboard"];
    all.extend_from_slice(args);
    let (code, answer) = common::ipc(&all);
    assert_eq!(code, 0, "ipc {all:?}: {answer}");
    answer.trim_end().to_owned()
}

/// `keyboard state` as JSON.
fn state() -> Value {
    serde_json::from_str(&keyboard(&["state"])).expect("the keyboard's state as JSON")
}

/// Waits until the keyboard's state satisfies `done` (bounded).
fn wait_for(what: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let state = state();
        if done(&state) {
            return state;
        }
        assert!(Instant::now() < deadline, "{what}: {state}");
        sleep(Duration::from_millis(100));
    }
}

/// The keys' geometry from the state, in the output's logical pixels: (x, y, width, height).
fn geometry(state: &Value) -> (f64, f64, f64, f64) {
    let geometry = &state["geometry"];
    let number = |name: &str| {
        geometry[name]
            .as_f64()
            .unwrap_or_else(|| panic!("geometry.{name} in {state}"))
    };
    (number("x"), number("y"), number("width"), number("height"))
}

/// `keyboard-positions` in the shell's dconf database, read through a fresh client (one that maps the database as it
/// is now): output → (x, y) in dp.
fn remembered_positions(shell: &common::RunningShell) -> BTreeMap<String, (f64, f64)> {
    let Some(Variant::Array(_, entries)) =
        common::dconf_client(&shell.dir).read("/org/hyperde/shell/keyboard-positions")
    else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .filter_map(|entry| match entry {
            Variant::DictEntry(key, value) => match (key.as_ref(), value.as_ref()) {
                (Variant::String(output), Variant::Tuple(items)) => match items.as_slice() {
                    [Variant::Double(x), Variant::Double(y)] => Some((output.clone(), (*x, *y))),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn tap(id: &str) {
    assert_eq!(keyboard(&["tap", id]), "ok", "tap {id}");
}

/// The share of pixels that differ between two screenshots of the same size inside a rect of device pixels.
fn changed_share(a: &[u8], b: &[u8], width: u32, rect: (u32, u32, u32, u32)) -> f64 {
    let (x0, y0, w, h) = rect;
    let mut changed = 0_u64;
    let mut total = 0_u64;
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let index = ((y * width + x) * 4) as usize;
            total += 1;
            if a[index..index + 3] != b[index..index + 3] {
                changed += 1;
            }
        }
    }
    changed as f64 / total.max(1) as f64
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell --test rig_keyboard_phone -- --ignored --test-threads=1"]
fn the_phone_keyboard_types_letters_more_keys_and_symbols() {
    let shell = start(DISPLAYS);
    let (width, height, empty) = common::screenshot("HTK-1");

    let answer = keyboard(&["fake", "HTK-1", "normal"]);
    assert_eq!(answer, r#"{"screen":"HTK-1","purpose":"normal"}"#);
    let shown = wait_for("the keyboard shows on HTK-1", |state| {
        state["shown"] == Value::Bool(true)
            && state["screen"] == "HTK-1"
            && state["geometry"].is_object()
    });
    assert_eq!(
        shown["style"], "android",
        "LatinIME's keyboard on a 6.5-inch screen"
    );
    assert_eq!(
        shown["mode"], "frame",
        "docked in the frame on 7 inches and less"
    );
    let ids: Vec<&str> = shown["keys"]
        .as_array()
        .expect("the keys")
        .iter()
        .filter_map(|key| key["id"].as_str())
        .collect();
    for id in [
        "q", "a", "z", "shift", "delete", "symbols", "space", "enter", "hide", "e",
    ] {
        assert!(ids.contains(&id), "LatinIME's alphabet has {id}: {ids:?}");
    }
    let e = shown["keys"]
        .as_array()
        .and_then(|keys| keys.iter().find(|key| key["id"] == "e"))
        .expect("e");
    // The empty "normal" field starts on the automatically shifted alphabet (asserted below on the same state), whose
    // more keys layouts.js upper-cases (`letterKey`: `shifted ? more.map(upper) : more`, as LatinIME shifts them).
    assert_eq!(shown["element"], "alphabetAutomaticShifted");
    assert_eq!(e["moreKeys"][0], "Ę", "LatinIME's Polish more keys of E");

    // The keys are drawn: the keys' area differs from the empty frame.
    sleep(Duration::from_millis(500));
    let (shot_width, shot_height, keys) = common::screenshot("HTK-1");
    assert_eq!((shot_width, shot_height), (width, height));
    let (x, y, w, h) = geometry(&shown);
    let rect = (
        x.max(0.0) as u32,
        y.max(0.0) as u32,
        (w as u32).min(width.saturating_sub(x.max(0.0) as u32)),
        (h as u32).min(height.saturating_sub(y.max(0.0) as u32)),
    );
    let share = changed_share(&empty, &keys, width, rect);
    assert!(share > 0.2, "the keys' area changed by {share}");

    // The fake "normal" field capitalises automatically (Keyboard.qml: autoCapitalization for "normal"), so the
    // empty field starts on the automatically shifted alphabet.
    assert_eq!(shown["element"], "alphabetAutomaticShifted");
    let _ = keyboard(&["typed"]);
    tap("a");
    assert_eq!(state()["element"], "alphabet");
    tap("space");
    assert_eq!(keyboard(&["longpress", "e", "1"]), "ok");
    // The panel opens after LONG_PRESS_MS and the release follows 60 ms later.
    sleep(Duration::from_millis(800));
    tap("symbols");
    assert_eq!(state()["element"], "symbols");
    tap("1");
    let typed: Value = serde_json::from_str(&keyboard(&["typed"])).expect("typed's JSON");
    assert_eq!(typed["text"], "A ę1", "{typed}");
    // ABC, then the shift key: one capital.
    tap("symbols");
    assert_eq!(state()["element"], "alphabet");
    tap("shift");
    assert_eq!(state()["element"], "alphabetManualShifted");
    tap("b");
    tap("c");
    let typed: Value = serde_json::from_str(&keyboard(&["typed"])).expect("typed's JSON");
    assert_eq!(typed["text"], "Bc", "{typed}");
    assert!(shell.child.id() > 0);
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell --test rig_keyboard_phone -- --ignored --test-threads=1"]
fn the_floating_phone_keyboard_moves_by_its_handle_and_remembers_its_place() {
    let shell = start(DISPLAYS_TABLET);
    assert_eq!(
        keyboard(&["fake", "HTK-2", "normal"]),
        r#"{"screen":"HTK-2","purpose":"normal"}"#
    );
    let shown = wait_for("the keyboard shows on HTK-2", |state| {
        state["shown"] == Value::Bool(true)
            && state["screen"] == "HTK-2"
            && state["geometry"].is_object()
    });
    assert_eq!(
        shown["style"], "android",
        "LatinIME's keyboard under 10 inches"
    );
    assert_eq!(shown["mode"], "floating", "floating on more than 7 inches");
    assert_eq!(shown["frameInset"], 0, "a floating keyboard takes no inset");
    let (x, y, w, h) = geometry(&shown);

    // The handle is the bar under the keys (FloatingHandle, HANDLE_HEIGHT_DP high): drag it up and to the left.
    let monitor = common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"] == "HTK-2")
        .expect("HTK-2");
    let scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let logical = |name: &str| (monitor[name].as_f64().unwrap_or(0.0) / scale).round();
    let (from_x, from_y) = ((x + w / 2.0).round(), (y + h + 6.0).round());
    let (to_x, to_y) = (from_x - 200.0, from_y - 150.0);
    let status = Command::new(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ))
    .args(["--output", "HTK-2", "--extent"])
    .args([logical("width").to_string(), logical("height").to_string()])
    .args(["wait", "300", "move"])
    .args([from_x.to_string(), from_y.to_string()])
    .args(["wait", "300", "drag"])
    .args([
        from_x.to_string(),
        from_y.to_string(),
        to_x.to_string(),
        to_y.to_string(),
    ])
    .args(["600", "wait", "500"])
    .status()
    .expect("hypertk-pointer runs");
    assert!(status.success(), "hypertk-pointer: {status}");

    let moved = wait_for("the keyboard moved", |state| {
        state["geometry"].is_object() && (geometry(state).0 - x).abs() > 100.0
    });
    let (moved_x, moved_y, _, _) = geometry(&moved);
    assert!((moved_x - (x - 200.0)).abs() <= 2.0, "x {x} → {moved_x}");
    assert!((moved_y - (y - 150.0)).abs() <= 2.0, "y {y} → {moved_y}");

    // Remembered in keyboard-positions (dp from the work area's corner) for HTK-2 when the handle lets go
    // (KeyboardWindow.qml: `onReleased: win.moveTo(...)`). The place above is the drag's place already (`place:
    // dragging ? dragPlace : restingPlace`), so the release may still be on its way. Each poll reads through a fresh
    // dconf client: a client maps the database once and sees the service's later writes only after `dispatch`, so a
    // client made before the write would keep reading the old database. A drag that ended without its release (the
    // handle's `onCanceled`) puts the keyboard back on its resting place: then no place is remembered and the test
    // says so at once.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let positions = remembered_positions(&shell);
        if let Some(&(dp_x, dp_y)) = positions.get("HTK-2") {
            assert!(dp_x.is_finite() && dp_y.is_finite(), "{positions:?}");
            break;
        }
        let now = state();
        assert!(
            !now["geometry"].is_object() || (geometry(&now).0 - x).abs() > 100.0,
            "the drag was canceled, the keyboard is back at x {x}: {now}"
        );
        assert!(
            Instant::now() < deadline,
            "keyboard-positions without HTK-2: {positions:?}, the keyboard: {now}"
        );
        sleep(Duration::from_millis(100));
    }
    // Resting on the remembered place: where the drag let go.
    let resting = state();
    let (rest_x, rest_y, _, _) = geometry(&resting);
    assert!((rest_x - moved_x).abs() <= 1.0, "x {moved_x} → {rest_x}");
    assert!((rest_y - moved_y).abs() <= 1.0, "y {moved_y} → {rest_y}");
    // A key still types after the move (a capital: the empty field capitalises automatically).
    let _ = keyboard(&["typed"]);
    tap("q");
    let typed: Value = serde_json::from_str(&keyboard(&["typed"])).expect("typed's JSON");
    assert_eq!(typed["text"], "Q");
}
