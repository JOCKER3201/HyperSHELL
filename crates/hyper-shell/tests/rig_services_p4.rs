// hyper-shell, no QML counterpart: rig tests of fleet 3's shared wiring (docs/SHELL-P4.md sections 7 and 12): the shell
// starts with every module of this build (P1 to P5) and answers `hyper-shell ipc` for every target, in module order;
// the on-screen keyboard's input method and virtual keyboard reach a text client of the nested compositor.
//
// Owner: shell-core.

mod common;
mod p4_keyboard_support;

use std::thread::sleep;
use std::time::{Duration, Instant};

use p4_keyboard_support::{
    HINT_MULTILINE, PURPOSE_EMAIL, TextClient, TextEvent, keyboard, wait_for_state,
};
use serde_json::Value;

/// A mouse and a keyboard, no touchscreen, not in tablet mode.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// Every module of this build in the default order: the QML's (shell.qml's `allModules`), then the Rust shell's own
/// (docs/SHELL-P5.md section 13, R4).
const MODULES: [&str; 13] = [
    "Wallpaper",
    "Notifications",
    "Shade",
    "AppDrawer",
    "Home",
    "Recents",
    "Navigation",
    "Osd",
    "PowerMenu",
    "Lock",
    "Keyboard",
    "Idle",
    "Screensaver",
];

/// The IPC targets in registration order: `shell` and `frame` (docs/SHELL.md section 9), then the modules' (docs/SHELL.md
/// section 28, docs/SHELL-P3.md section 5, docs/SHELL-P4.md section 5, docs/SHELL-P5.md section 11); PowerMenu has none;
/// `dialogs` only with HYPER_SHELL_DEV=1.
const TARGETS: [&str; 13] = [
    "shell",
    "frame",
    "notifications",
    "shade",
    "appdrawer",
    "home",
    "recents",
    "navigation",
    "osd",
    "lock",
    "keyboard",
    "idle",
    "screensaver",
];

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

/// `ipc show`'s targets with their function lines, in order.
fn targets() -> Vec<(String, Vec<String>)> {
    let (code, text) = common::ipc(&["show"]);
    assert_eq!(code, 0, "ipc show: {text}");
    let mut targets: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("target ") {
            targets.push((name.to_owned(), Vec::new()));
        } else if let Some(function) = line.strip_prefix("  function ")
            && let Some((_, functions)) = targets.last_mut()
        {
            functions.push(function.to_owned());
        }
    }
    targets
}

/// A JSON answer.
fn json(answer: &str) -> Value {
    serde_json::from_str(answer.trim()).unwrap_or_else(|error| panic!("{answer:?}: {error}"))
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn the_shell_starts_with_every_module_and_answers_ipc_for_every_target() {
    let mut shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(60));
    assert!(
        wait_for(Duration::from_secs(30), || common::ipc(&[
            "shell", "version"
        ])
        .0 == 0),
        "the shell does not answer:\n{}",
        shell.log_text()
    );
    sleep(Duration::from_secs(2));
    assert!(
        shell.child.try_wait().unwrap().is_none(),
        "the shell keeps running:\n{}",
        shell.log_text()
    );
    let log = shell.log_text();
    assert!(!log.contains("panicked"), "{log}");
    for module in MODULES {
        assert!(
            !log.contains(&format!("no module {module}")),
            "{module} is not loaded:\n{log}"
        );
    }

    // Every target, in module order, each with its functions.
    let targets = targets();
    let names: Vec<&str> = targets.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, TARGETS, "{log}");
    for (name, functions) in &targets {
        assert!(!functions.is_empty(), "{name} lists no function");
    }

    // Each target answers a call (queries only: nothing changes the rig's state).
    assert_eq!(
        common::ipc(&["shell", "version"]),
        (0, "0.0.1\n".to_owned())
    );
    for (target, function) in [
        ("frame", "state"),
        ("shade", "status"),
        ("appdrawer", "state"),
        ("home", "state"),
        ("recents", "state"),
    ] {
        let (code, answer) = common::ipc(&[target, function]);
        assert_eq!(code, 0, "{target} {function}: {answer}");
        assert!(!answer.trim().is_empty(), "{target} {function} answers");
    }
    let (code, count) = common::ipc(&["notifications", "count"]);
    assert_eq!(code, 0);
    assert!(count.trim().parse::<i64>().is_ok(), "{count:?}");
    // The dev functions refuse without HYPER_SHELL_DEV=1 (both QML files' text, docs/SHELL-P4.md section 5).
    assert_eq!(
        common::ipc(&["navigation", "swipe", ""]).0,
        0,
        "navigation answers"
    );
    assert_eq!(
        common::ipc(&["lock", "isLocked"]),
        (0, "false\n".to_owned())
    );
    assert_eq!(
        common::ipc(&["lock", "showBouncer"]),
        (0, "HYPER_SHELL_DEV=1 needed\n".to_owned())
    );
    let (code, state) = common::ipc(&["keyboard", "state"]);
    assert_eq!(code, 0, "{state}");
    let state = json(&state);
    assert_eq!(state["shown"], Value::Bool(false), "{state}");
    assert_eq!(state["tabletMode"], Value::Bool(false), "{state}");
    assert_eq!(
        common::ipc(&["keyboard", "typed"]),
        (0, "HYPER_SHELL_DEV=1 needed\n".to_owned())
    );
    for target in ["idle", "screensaver"] {
        let (code, status) = common::ipc(&[target, "status"]);
        assert_eq!(code, 0, "{target} status: {status}");
        assert!(json(&status).is_object(), "{target} status: {status}");
    }
    // An unknown function is an error (exit code 1), the shell goes on.
    assert_eq!(common::ipc(&["keyboard", "nothing"]).0, 1);
    assert_eq!(common::ipc(&["shell", "version"]).0, 0);
    let log = shell.log_text();
    assert!(!log.contains("panicked"), "{log}");
}

/// A touchscreen in tablet mode: the keyboards show.
const TABLET: &str = r#"{"touch":true,"pointer":false,"keyboard":true,"tabletMode":true}"#;
/// `XKB_KEY_a`.
const KEYSYM_A: u32 = 0x61;
/// The real modifier Control's bit in a keymap's modifier mask (Shift, Lock, Control, ...).
const CONTROL_MASK: u32 = 1 << 2;

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn the_input_method_and_the_virtual_keyboard_reach_a_text_client() {
    // The desktop keyboard on the output new windows open on (HTK-1, focused at the rig's start), so that the client
    // needs no move: HTK-1 as a 13.3-inch screen.
    let _shell = common::start_shell(
        &[
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_INPUT", TABLET),
            (
                "HYPER_SHELL_DISPLAYS",
                r#"{"HTK-1":{"diagonal":13.3},"HTK-2":{"diagonal":13.3}}"#,
            ),
            ("HYPER_SHELL_MODULES", "Keyboard"),
        ],
        Duration::from_secs(60),
    );
    let wait = Duration::from_secs(20);
    let client = TextClient::open(
        "hyper-shell-rig-text-services",
        HINT_MULTILINE,
        PURPOSE_EMAIL,
        "a@b",
    );
    // The input method's state after the client's done (text-input-v3: content type, surrounding text, cursor).
    let state = wait_for_state(Some(&client), "the input method active", wait, |state| {
        state["inputMethod"]["active"] == true && state["style"] == "desktop"
    });
    assert_eq!(state["available"]["inputMethod"], true, "{state}");
    assert_eq!(state["available"]["inputMethodReason"], "", "{state}");
    assert_eq!(state["available"]["virtualKeyboard"], true, "{state}");
    let method = &state["inputMethod"];
    assert_eq!(method["contentHint"], HINT_MULTILINE, "{state}");
    assert_eq!(method["contentPurpose"], PURPOSE_EMAIL, "{state}");
    assert_eq!(method["textLength"], 3, "{state}");
    assert_eq!(method["cursor"], 3, "{state}");
    assert!(
        method["serial"].as_u64().is_some_and(|serial| serial >= 1),
        "{state}"
    );
    // Text through the input method's commit_string.
    client.clear();
    assert_eq!(keyboard(&["tap", "b"]), "ok");
    assert!(
        client.wait_for(wait, || client.commits() == ["b"]),
        "the client received {:?}",
        client.events.borrow()
    );
    // A shortcut through the virtual keyboard: Control latched, then a; the key arrives with Control held.
    client.clear();
    assert_eq!(keyboard(&["tap", "ctrl"]), "ok");
    assert_eq!(keyboard(&["tap", "a"]), "ok");
    let controlled_a = |events: &[TextEvent]| {
        events.iter().any(|event| {
            matches!(
                event,
                TextEvent::Key {
                    keysym: KEYSYM_A,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers & CONTROL_MASK != 0
            )
        })
    };
    assert!(
        client.wait_for(wait, || controlled_a(&client.events.borrow())),
        "the client received {:?}",
        client.events.borrow()
    );
    client.close();
}
