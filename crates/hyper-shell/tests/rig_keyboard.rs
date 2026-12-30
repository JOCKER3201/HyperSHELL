// hyper-shell, no QML counterpart: rig tests of the on-screen keyboard's controller and windows (Modules/Keyboard:
// Keyboard.qml, KeyboardWindow.qml, RuntimeBridge.qml) against the rig's HyperWM with the fixture text client of
// `p4_keyboard_support` (docs/SHELL-P4.md, "Tests", p4-keyboard-core): the keyboard shows for a focused text field and
// types into it through the input method, docks in the frame's bottom band (the work area moves above it) or floats,
// hides when the field loses the focus, and stays out while all apps types into its search.
//
// Expected values: the styles, places and insets from keyboardSize.js (hyper-shell-logic's `keyboard_size`) with the
// output's metrics as ScreenProfile.qml measures them (`density`, `profile`) for the diagonals of `DISPLAYS`; the
// texts from the IPC functions of Keyboard.qml; what the client receives from the protocols (text-input-v3's
// commit_string and delete_surrounding_text, wl_keyboard's keys: BackSpace is keysym 0xff08); the settings from the
// schema (keyboard-modes `a{ss}`, keyboard-positions `a{s(dd)}`).
//
// Owner: p4-keyboard-core.

mod common;
mod p4_keyboard_support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::time::Duration;

use hypertk::gvariant::{FromVariant, Variant};
use p4_keyboard_support::{
    HINT_MULTILINE, LAPTOP, Output, PHONE, PURPOSE_EMAIL, PURPOSE_NORMAL, TextClient, TextEvent,
    keyboard, keyboard_state, start_shell, wait_for_state,
};
use serde_json::Value;

/// `XKB_KEY_BackSpace`.
const KEYSYM_BACKSPACE: u32 = 0xff08;
const WAIT: Duration = Duration::from_secs(20);

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// The keyboard shows on `output` for the input method's field.
fn shown_for_field(state: &Value, output: &str) -> bool {
    state["shown"] == true
        && state["screen"] == output
        && state["target"]["origin"] == "inputMethod"
        && state["target"]["screen"] == output
}

/// `hypertk-toplevel` in the rig (a window without a text field), stopped by its PID on drop.
struct PlainWindow(Child);

impl PlainWindow {
    fn open(app_id: &str) -> PlainWindow {
        let program: PathBuf = common::hypertk_program("hypertk-toplevel", "HYPERTK_TOPLEVEL");
        // In the running shell's rig (its client environment: the test process has no display of its own).
        let child = common::rig_command(program)
            .args(["--app-id", app_id, "--seconds", "120"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("hypertk-toplevel starts");
        PlainWindow(child)
    }
}

impl Drop for PlainWindow {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `keyboard_modes` and `keyboard_positions` in the shell's state file.
fn modes(shell: &common::RunningShell) -> BTreeMap<String, String> {
    common::shell_setting(&shell.dir, "/org/hyperde/shell/keyboard-modes")
        .and_then(|value| BTreeMap::<String, String>::from_variant(&value))
        .unwrap_or_default()
}

fn positions(shell: &common::RunningShell) -> BTreeMap<String, (f64, f64)> {
    let Some(Variant::Array(_, entries)) =
        common::shell_setting(&shell.dir, "/org/hyperde/shell/keyboard-positions")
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

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_phone_keyboard_comes_for_a_focused_field_docks_and_types_into_it() {
    let _shell = start_shell("Keyboard");
    let before = common::reserved(PHONE)[3];
    let client = TextClient::open("hyper-shell-rig-text-phone", 0, PURPOSE_NORMAL, "");
    client.move_to(PHONE);
    let state = wait_for_state(Some(&client), "the keyboard on HTK-1", WAIT, |state| {
        shown_for_field(state, PHONE)
    });
    assert_eq!(state["style"], "android");
    assert_eq!(state["mode"], "frame");
    assert_eq!(state["hiddenByUser"], false);
    assert_eq!(state["tabletMode"], true);
    assert_eq!(state["available"]["inputMethod"], true);
    assert_eq!(state["inputMethod"]["active"], true);
    assert_eq!(state["inputMethod"]["contentPurpose"], 0);
    let output = Output::of(PHONE, 6.5);
    let inset = state["frameInset"].as_f64().expect("a frame inset");
    assert!(
        close(inset, output.android_inset()),
        "frameInset {inset}, keyboardSize.frameInsetPx {}",
        output.android_inset()
    );
    // The keyboard's window over the frame's bottom band, the reserved area at the bottom grown to hold it.
    assert!(client.wait_for(WAIT, || common::reserved(PHONE)[3] as f64 >= inset.floor()));
    assert!(common::reserved(PHONE)[3] > before);
    assert!(
        common::layers()
            .iter()
            .any(|layer| layer.output == PHONE && layer.namespace == "hyper-shell:keyboard")
    );
    // Typing: text through the input method.
    client.clear();
    assert_eq!(keyboard(&["tap", "h"]), "ok");
    assert_eq!(keyboard(&["tap", "i"]), "ok");
    assert!(
        client.wait_for(WAIT, || client.commits() == ["h", "i"]),
        "the client received {:?}",
        client.events.borrow()
    );
    // Backspace: the virtual keyboard's BackSpace, or delete_surrounding_text without it.
    assert_eq!(keyboard(&["tap", "delete"]), "ok");
    assert!(
        client.wait_for(WAIT, || {
            client.events.borrow().iter().any(|event| {
                matches!(event, TextEvent::DeleteSurroundingText(1, 0))
                    || matches!(
                        event,
                        TextEvent::Key {
                            keysym: KEYSYM_BACKSPACE,
                            pressed: true,
                            ..
                        }
                    )
            })
        }),
        "the client received {:?}",
        client.events.borrow()
    );
    client.close();
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_keyboard_hides_when_the_field_loses_the_focus_and_after_its_hide() {
    let _shell = start_shell("Keyboard");
    let client = TextClient::open(
        "hyper-shell-rig-text-focus",
        HINT_MULTILINE,
        PURPOSE_EMAIL,
        "a@b",
    );
    client.move_to(PHONE);
    let state = wait_for_state(Some(&client), "the keyboard", WAIT, |state| {
        shown_for_field(state, PHONE)
    });
    assert_eq!(state["target"]["purpose"], "email");
    assert_eq!(state["target"]["multiline"], true);
    assert_eq!(state["inputMethod"]["textLength"], 3);
    // The hide key's way (`keyboard hide`): hidden by the user, the field still the target.
    let (code, _) = common::ipc(&["keyboard", "hide"]);
    assert_eq!(code, 0);
    let state = wait_for_state(Some(&client), "the keyboard hidden", WAIT, |state| {
        state["shown"] == false
    });
    assert_eq!(state["hiddenByUser"], true);
    assert_eq!(state["target"]["origin"], "inputMethod");
    assert_eq!(keyboard(&["toggle", PHONE]), "shown");
    // Another window takes the focus: the field's text input leaves, the keyboard goes after the grace time.
    let _plain = PlainWindow::open("hyper-shell-rig-plain-focus");
    let state = wait_for_state(Some(&client), "no target", WAIT, |state| {
        state["target"].is_null()
    });
    assert_eq!(state["shown"], false);
    assert_eq!(state["screen"], "");
    assert_eq!(state["frameInset"], 0);
    assert!(client.events.borrow().contains(&TextEvent::Leave));
    // Back to the field: shown again.
    client.move_to(PHONE);
    wait_for_state(Some(&client), "the keyboard back", WAIT, |state| {
        shown_for_field(state, PHONE)
    });
    // The client closes: hidden after the grace time.
    client.close();
    let state = wait_for_state(None, "the keyboard gone", WAIT, |state| {
        state["target"].is_null()
    });
    assert_eq!(state["shown"], false);
    assert_eq!(keyboard(&["toggle", PHONE]), "no field has the focus");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_desktop_keyboard_docks_and_floats_by_its_dock_key() {
    let shell = start_shell("Keyboard");
    let client = TextClient::open("hyper-shell-rig-text-laptop", 0, PURPOSE_NORMAL, "");
    client.move_to(LAPTOP);
    let state = wait_for_state(Some(&client), "the keyboard on HTK-2", WAIT, |state| {
        shown_for_field(state, LAPTOP)
    });
    assert_eq!(state["style"], "desktop");
    assert_eq!(state["mode"], "frame");
    assert!(state["modifiers"].is_object());
    let output = Output::of(LAPTOP, 13.3);
    let inset = state["frameInset"].as_f64().expect("a frame inset");
    assert!(
        close(inset, output.desktop_inset()),
        "frameInset {inset}, keyboardSize.desktopFrameInsetPx {}",
        output.desktop_inset()
    );
    assert!(client.wait_for(WAIT, || common::reserved(LAPTOP)[3] as f64 >= inset.floor()));
    // Docked: `place` refuses.
    assert_eq!(keyboard(&["place", "10", "10"]), "in the frame");
    // The dock key makes it float on this screen, remembered in keyboard-modes.
    assert_eq!(keyboard(&["tap", "dock"]), "ok");
    let state = wait_for_state(Some(&client), "the floating keyboard", WAIT, |state| {
        state["mode"] == "floating" && state["shown"] == true
    });
    assert_eq!(state["frameInset"], 0);
    assert!(
        client.wait_for(WAIT, || modes(&shell).get(LAPTOP).map(String::as_str)
            == Some("floating"))
    );
    // `place` moves it: the top-left corner clamped into the work area, remembered in keyboard-positions.
    let answer: Value =
        serde_json::from_str(&keyboard(&["place", "-5000", "-5000"])).expect("a place");
    let state = keyboard_state();
    let geometry = &state["geometry"];
    assert!(answer["x"].as_f64().is_some() && answer["y"].as_f64().is_some());
    // The keys stand in the card at its padding: their origin is right of and below the place.
    assert!(geometry["x"].as_f64().unwrap() >= answer["x"].as_f64().unwrap());
    assert!(geometry["y"].as_f64().unwrap() >= answer["y"].as_f64().unwrap());
    assert!(
        client.wait_for(WAIT, || positions(&shell).contains_key(LAPTOP)),
        "keyboard-positions: {:?}",
        common::shell_setting(&shell.dir, "/org/hyperde/shell/keyboard-positions")
    );
    // Docked again.
    assert_eq!(keyboard(&["tap", "dock"]), "ok");
    let state = wait_for_state(Some(&client), "the docked keyboard", WAIT, |state| {
        state["mode"] == "frame"
    });
    assert!(close(
        state["frameInset"].as_f64().unwrap(),
        output.desktop_inset()
    ));
    assert!(
        client.wait_for(WAIT, || modes(&shell).get(LAPTOP).map(String::as_str)
            == Some("docked"))
    );
    client.close();
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_keyboard_stays_out_while_all_apps_types_into_its_search() {
    let _shell = start_shell("AppDrawer,Keyboard");
    let client = TextClient::open("hyper-shell-rig-text-drawer", 0, PURPOSE_NORMAL, "");
    client.move_to(PHONE);
    wait_for_state(Some(&client), "the keyboard", WAIT, |state| {
        shown_for_field(state, PHONE)
    });
    client.clear();
    // All apps opens over the app on that screen: its search takes over, the keyboard stays out.
    let (code, _) = common::ipc(&["appdrawer", "toggle", PHONE]);
    assert_eq!(code, 0);
    let state = wait_for_state(
        Some(&client),
        "all apps' search as the target",
        WAIT,
        |state| state["target"]["origin"] == "shell",
    );
    assert_eq!(state["shown"], true);
    assert_eq!(state["screen"], PHONE);
    assert_eq!(keyboard(&["tap", "d"]), "ok");
    assert_eq!(keyboard(&["tap", "o"]), "ok");
    // The keys went to the search, not to the app.
    client.dispatch_for(Duration::from_millis(500));
    assert!(
        client.commits().is_empty(),
        "the app received {:?}",
        client.events.borrow()
    );
    // All apps closes: back to the app's field.
    let (code, _) = common::ipc(&["appdrawer", "toggle", PHONE]);
    assert_eq!(code, 0);
    wait_for_state(Some(&client), "the app's field again", WAIT, |state| {
        shown_for_field(state, PHONE)
    });
    client.close();
}
