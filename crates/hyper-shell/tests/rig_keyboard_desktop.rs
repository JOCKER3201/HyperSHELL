// hyper-shell, no QML counterpart: rig tests of the desktop keyboard (docs/SHELL-P4.md, "Tests", p4-keyboard-desktop):
// on the rig's 13.3-inch output the keyboard is the desktop one (Modules/Keyboard/desktopLayout.js after Onboard's
// Compact layout), and its keys reach the fixture text client: a latched Control with a letter is a shortcut (the
// virtual keyboard's modifiers request around the key), a latched Shift with an arrow a modified named key, Fn turns
// the arrows into Home and End, a latched Shift gives one capital, and Enter is Return on its PC key.
//
// Expected values: the key actions of KeyboardPanel.qml's `performDesktop` and Keyboard.qml's `pressKey`,
// `pressModifiedKey`, `typeText` and `typeChord`; the keycodes of linux/input-event-codes.h (KEY_A 30, KEY_B 48,
// KEY_ENTER 28, KEY_HOME 102, KEY_LEFT 105) where hypertk-svc-wayland's keymap puts the named keys and a shortcut's
// characters (NEXT-CHANGES entries 14 and 17, docs/api/hypertk-svc-wayland.md section 9.4); the keysyms of
// xkbcommon-keysyms.h (a 0x61, Home 0xff50, Left 0xff51, Return 0xff0d); the modifier masks of that keymap (Shift 1,
// Control 4).
//
// Owner: p4-keyboard-desktop.

mod common;
mod p4_keyboard_support;

use std::time::Duration;

use p4_keyboard_support::{
    LAPTOP, PURPOSE_NORMAL, TextClient, keyboard, start_shell, wait_for_state,
};
use serde_json::Value;

const KEY_A: u32 = 30;
const KEY_ENTER: u32 = 28;
const KEY_HOME: u32 = 102;
const KEY_LEFT: u32 = 105;
const XK_A_SMALL: u32 = 0x61;
const XK_HOME: u32 = 0xff50;
const XK_LEFT: u32 = 0xff51;
const XK_RETURN: u32 = 0xff0d;
const SHIFT_MASK: u32 = 1;
const CONTROL_MASK: u32 = 4;

const WAIT: Duration = Duration::from_secs(10);

/// A modifier's state in the keyboard's IPC state (`modifiers`: desktopKeys.js's state, or null).
fn modifier(state: &Value, name: &str) -> String {
    state["modifiers"][name].as_str().unwrap_or("").to_owned()
}

/// `keyboard tap ID` answers "ok".
fn tap(id: &str) {
    assert_eq!(keyboard(&["tap", id]), "ok", "tap {id}");
}

/// The key presses the client received since its last `clear` once `count` of them arrived.
fn presses(client: &TextClient, count: usize, what: &str) -> Vec<(u32, u32, u32)> {
    assert!(
        client.wait_for(WAIT, || client.key_presses().len() >= count),
        "{what}: the client received {:?}",
        client.events.borrow()
    );
    // A moment more: nothing else may follow.
    client.dispatch_for(Duration::from_millis(300));
    client.key_presses()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_desktop_keyboard_types_text_shortcuts_and_modified_keys_into_a_client() {
    let _shell = start_shell("Keyboard");
    let client = TextClient::open("hyper-shell-test-desktop-keys", 0, PURPOSE_NORMAL, "");
    client.move_to(LAPTOP);
    let state = wait_for_state(
        Some(&client),
        "the desktop keyboard for the client on the 13.3-inch output",
        Duration::from_secs(20),
        |state| {
            state["shown"] == Value::Bool(true)
                && state["screen"] == LAPTOP
                && state["target"]["origin"] == "inputMethod"
        },
    );
    assert_eq!(state["style"], "desktop", "{state}");
    assert_eq!(state["mode"], "frame", "docked by default: {state}");
    assert_eq!(state["element"], "desktop", "{state}");
    assert_eq!(modifier(&state, "ctrl"), "off", "{state}");
    assert_eq!(state["available"]["virtualKeyboard"], true, "{state}");
    client.dispatch_for(Duration::from_millis(300));
    client.clear();

    // Control latched, then a: the shortcut Control+a on KEY_A; Control lets go.
    tap("ctrl");
    let state = wait_for_state(Some(&client), "Control latched", WAIT, |state| {
        modifier(state, "ctrl") == "latched"
    });
    assert_eq!(state["element"], "desktop");
    tap("a");
    let keys = presses(&client, 1, "Control+a");
    assert_eq!(keys.len(), 1, "{keys:?}");
    let (keycode, keysym, modifiers) = keys[0];
    assert_eq!((keycode, keysym), (KEY_A, XK_A_SMALL), "{keys:?}");
    assert_eq!(modifiers & CONTROL_MASK, CONTROL_MASK, "{keys:?}");
    assert_eq!(modifiers & SHIFT_MASK, 0, "{keys:?}");
    assert!(client.commits().is_empty(), "a shortcut commits no text");
    wait_for_state(Some(&client), "Control let go", WAIT, |state| {
        modifier(state, "ctrl") == "off"
    });
    client.clear();

    // Shift latched, then Left: Left with Shift.
    tap("shift");
    wait_for_state(Some(&client), "Shift latched", WAIT, |state| {
        modifier(state, "shift") == "latched" && state["element"] == "desktopShifted"
    });
    tap("left");
    let keys = presses(&client, 1, "Shift+Left");
    assert_eq!(keys.len(), 1, "{keys:?}");
    let (keycode, keysym, modifiers) = keys[0];
    assert_eq!((keycode, keysym), (KEY_LEFT, XK_LEFT), "{keys:?}");
    assert_eq!(modifiers & SHIFT_MASK, SHIFT_MASK, "{keys:?}");
    assert_eq!(
        modifiers & CONTROL_MASK,
        0,
        "Control was cleared after the shortcut: {keys:?}"
    );
    wait_for_state(Some(&client), "Shift let go", WAIT, |state| {
        modifier(state, "shift") == "off"
    });
    client.clear();

    // Fn latched, then Left: Home, without modifiers (Fn is the keyboard's own layer).
    tap("fn");
    wait_for_state(Some(&client), "the Fn layer", WAIT, |state| {
        modifier(state, "fn") == "latched" && state["element"] == "desktopFn"
    });
    tap("left");
    let keys = presses(&client, 1, "Fn+Left");
    assert_eq!(keys, [(KEY_HOME, XK_HOME, 0)], "{keys:?}");
    wait_for_state(Some(&client), "Fn let go", WAIT, |state| {
        modifier(state, "fn") == "off" && state["element"] == "desktop"
    });
    client.clear();

    // Letters after a latched Shift: one capital, then small ones (text through the input method).
    tap("shift");
    wait_for_state(Some(&client), "Shift latched", WAIT, |state| {
        modifier(state, "shift") == "latched"
    });
    tap("a");
    tap("b");
    assert!(
        client.wait_for(WAIT, || client.commits().len() >= 2),
        "the letters: {:?}",
        client.events.borrow()
    );
    client.dispatch_for(Duration::from_millis(300));
    assert_eq!(client.commits(), ["A", "b"]);
    assert!(
        client.key_presses().is_empty(),
        "text goes as commit strings"
    );
    client.clear();

    // Enter: Return on its PC key (xkb keycode 36), no modifiers.
    tap("enter");
    let keys = presses(&client, 1, "Enter");
    assert_eq!(keys, [(KEY_ENTER, XK_RETURN, 0)], "{keys:?}");
    assert_eq!(KEY_ENTER + 8, 36);

    client.close();
}
