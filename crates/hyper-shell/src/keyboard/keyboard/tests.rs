// hyper-shell, no QML counterpart: the tests of Keyboard.qml's port (docs/SHELL-P4.md, "Tests", p4-keyboard-core).
// Expected values come from Keyboard.qml, RuntimeBridge.qml, AtSpiBridge.qml, contentType.js and text-input-v3's
// numbers (purpose 8 password, 6 email; hint 0x200 multi-line, 0x4 auto-capitalization), never from running the code.

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::keyboard::content_type::{HINT_AUTO_CAPITALIZATION, HINT_MULTILINE};
use hypertk::core::geom::Size;
use hypertk::testing::HeadlessWindow;
use serde_json::Value;

use super::*;
use crate::context::{DevHooks, HeadlessOptions, ShellContext};
use crate::core::keyboard_state::ShellFieldCallbacks;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::services::input_method::InputMethod;
use crate::services::toplevels::Toplevel;

const TABLET: &str = r#"{"touch": true, "pointer": false, "keyboard": true, "tabletMode": true}"#;
const LAPTOP: &str = r#"{"touch": true, "pointer": true, "keyboard": true, "tabletMode": false}"#;
const DISPLAYS: &str = r#"{"HTK-1": {"diagonal": 6.5}, "HTK-2": {"diagonal": 13.3}}"#;
/// text-input-v3's content purposes.
const PURPOSE_NORMAL: i32 = 0;
const PURPOSE_EMAIL: i32 = 6;
const PURPOSE_PASSWORD: i32 = 8;

fn shell_with(input: &str, dev: bool) -> Shell {
    ShellContext::headless(HeadlessOptions {
        input: Some(input.to_owned()),
        displays: Some(DISPLAYS.to_owned()),
        screen_names: vec!["HTK-1".to_owned(), "HTK-2".to_owned()],
        hooks: DevHooks {
            dev,
            ..DevHooks::default()
        },
        ..HeadlessOptions::default()
    })
}

struct Fixture {
    shell: Shell,
    keyboard: Rc<Keyboard>,
    clock: Rc<std::cell::Cell<f64>>,
}

impl Fixture {
    fn im(&self) -> &Rc<InputMethod> {
        &self.shell.services.input_method
    }

    fn recorded(&self) -> Vec<String> {
        self.im().recorded()
    }

    fn advance(&self, ms: f64) {
        self.clock.set(self.clock.get() + ms);
    }

    fn origin(&self) -> Option<Origin> {
        self.keyboard
            .target
            .with(|target| target.as_ref().map(|target| target.origin))
    }

    fn key(&self) -> Option<String> {
        self.keyboard
            .target
            .with(|target| target.as_ref().map(|target| target.key.clone()))
    }
}

fn fixture_with(input: &str, dev: bool) -> Fixture {
    let shell = shell_with(input, dev);
    let keyboard = Keyboard::new(&shell).expect("the module");
    let clock = Rc::new(std::cell::Cell::new(1_000_000.0));
    {
        let clock = clock.clone();
        keyboard.set_clock(move || clock.get());
    }
    Fixture {
        shell,
        keyboard,
        clock,
    }
}

fn fixture() -> Fixture {
    fixture_with(TABLET, true)
}

/// A shell field's callbacks recording what reaches them.
fn field_callbacks(log: &Rc<RefCell<Vec<String>>>, auto_show: bool) -> ShellFieldCallbacks {
    let (insert, backspace, enter, key) = (log.clone(), log.clone(), log.clone(), log.clone());
    ShellFieldCallbacks {
        insert: Rc::new(move |text| insert.borrow_mut().push(format!("insert {text}"))),
        backspace: Rc::new(move || backspace.borrow_mut().push("backspace".to_owned())),
        enter: Rc::new(move || enter.borrow_mut().push("enter".to_owned())),
        key: Rc::new(move |name| key.borrow_mut().push(format!("key {name}"))),
        auto_show,
    }
}

#[test]
fn without_tablet_mode_the_runtime_is_not_loaded_and_nothing_shows() {
    let f = fixture_with(LAPTOP, true);
    assert!(!f.keyboard.runtime_wanted.get());
    assert!(f.keyboard.im.get().is_none());
    assert!(f.keyboard.atspi.get().is_none());
    assert_eq!(
        f.keyboard.ipc_fake("HTK-1", "normal"),
        r#"{"screen":"HTK-1","purpose":"normal"}"#
    );
    assert_eq!(f.origin(), Some(Origin::Fake));
    assert!(!f.keyboard.shown.get());
    let state = f.keyboard.describe();
    assert_eq!(state["available"]["inputMethodReason"], "not loaded");
    assert_eq!(state["inputMethod"], Value::Null);
    assert_eq!(state["accessible"], Value::Null);
    assert_eq!(state["tabletMode"], false);
}

#[test]
fn tablet_mode_loads_the_runtime_and_wants_the_seat() {
    let f = fixture();
    assert!(f.keyboard.runtime_wanted.get());
    let im = f
        .keyboard
        .im
        .get()
        .expect("the headless adapter is present");
    assert!(im.wanted.get());
    assert!(f.im().enabled.get());
    let atspi = f.keyboard.atspi.get().expect("the AT-SPI bridge");
    assert!(atspi.tracking_enabled.get());
    assert!(f.shell.services.accessible_focus.enabled.get());
    let state = f.keyboard.describe();
    assert_eq!(state["available"]["inputMethod"], true);
    assert_eq!(state["available"]["inputMethodReason"], "");
    assert_eq!(state["available"]["virtualKeyboard"], true);
    assert_eq!(state["available"]["atspi"], true);
}

#[test]
fn atspi_not_answering_yet_is_not_a_runtime_without_atspi() {
    // AtSpiBridge.qml's Loader fails only when the runtime has no AccessibleFocus type; the service's `available`
    // turns true only after the tracker registered, which is after tracking starts. A bridge made before that says
    // nothing about a missing runtime.
    let captured = crate::dialogs::dialogs::test_support::capture_logs();
    let f = fixture_with(LAPTOP, true);
    f.shell.services.accessible_focus.available.set(false);
    f.keyboard.runtime_wanted.set(true);
    assert!(f.keyboard.atspi.get().is_some());
    if captured {
        let lines: Vec<String> = crate::dialogs::dialogs::test_support::captured_logs()
            .into_iter()
            .filter(|line| line.contains(NO_ATSPI))
            .collect();
        assert!(lines.is_empty(), "{lines:?}");
    } else {
        println!("skipped: another logger is installed, the log lines are not seen");
    }
}

#[test]
fn a_runtime_without_accessible_focus_has_no_atspi_bridge() {
    // Keyboard.qml: `atspi: atspiLoader.status === Loader.Ready ? atspiLoader.item : null`; without the runtime's
    // AccessibleFocus type the loader fails, logs the info line, and `state` answers `"accessible": null`. The
    // bridge's `Binding` of `AccessibleFocus.enabled` and its `Connections` target nothing, so tracking never starts
    // and a focus the adapter reports makes no target.
    let captured = crate::dialogs::dialogs::test_support::capture_logs();
    let f = fixture_with(LAPTOP, true);
    f.shell.services.accessible_focus.present.set(false);
    f.keyboard.runtime_wanted.set(true);
    assert!(f.keyboard.im.get().is_some());
    assert!(f.keyboard.atspi.get().is_none());
    assert!(!f.shell.services.accessible_focus.enabled.get());
    let state = f.keyboard.describe();
    assert_eq!(state["accessible"], Value::Null);
    assert_eq!(state["available"]["atspi"], false);
    f.shell
        .services
        .accessible_focus
        .feed_focus(":1.4", "/f", "text", false, false, false);
    assert_ne!(f.origin(), Some(Origin::Atspi));
    if captured {
        let lines: Vec<String> = crate::dialogs::dialogs::test_support::captured_logs()
            .into_iter()
            .filter(|line| line.contains(NO_ATSPI))
            .collect();
        assert!(!lines.is_empty(), "the info line is logged");
    } else {
        println!("skipped: another logger is installed, the log lines are not seen");
    }
}

#[test]
fn targets_come_in_the_order_shell_input_method_atspi_fake() {
    let f = fixture();
    assert_eq!(f.origin(), None);
    f.keyboard.ipc_fake("HTK-2", "number");
    assert_eq!(f.origin(), Some(Origin::Fake));
    assert_eq!(f.key().as_deref(), Some("fake:1"));
    let focus = &f.shell.services.accessible_focus;
    focus.feed_focus(":1.5", "/obj/3", "entry", true, false, false);
    assert_eq!(f.origin(), Some(Origin::Atspi));
    assert_eq!(f.key().as_deref(), Some("atspi:1::1.5/obj/3"));
    f.im().feed_activate(0, PURPOSE_EMAIL, "", 0);
    assert_eq!(f.origin(), Some(Origin::InputMethod));
    assert_eq!(f.key().as_deref(), Some("im:1"));
    let target = f.keyboard.target.get().unwrap();
    assert_eq!(target.content.purpose, "email");
    // `imScreen`: the focused screen when it activated (HyperWM's focused monitor, else the first screen).
    assert_eq!(target.screen, "HTK-1");
    let log = Rc::new(RefCell::new(Vec::new()));
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-2", field_callbacks(&log, true));
    assert_eq!(f.origin(), Some(Origin::Shell));
    let target = f.keyboard.target.get().unwrap();
    assert_eq!(target.key, "shell:search");
    assert_eq!(target.screen, "HTK-2");
    assert_eq!(target.content.purpose, "normal");
    // Each one that goes leaves the next in line.
    f.shell.keyboard_state.blur_shell_field("search");
    assert_eq!(f.origin(), Some(Origin::InputMethod));
    f.im().feed_deactivate();
    assert_eq!(f.origin(), Some(Origin::Atspi));
    focus.feed_focus_lost();
    assert_eq!(f.origin(), Some(Origin::Fake));
    assert_eq!(f.keyboard.ipc_fake("", ""), "removed");
    // Nothing focused: the target stays through the grace time.
    assert_eq!(f.origin(), Some(Origin::Fake));
    assert!(f.keyboard.timers_running().0);
    f.keyboard.grace_elapsed();
    assert_eq!(f.origin(), None);
}

#[test]
fn the_fake_field_of_purpose_normal_capitalizes_and_is_multiline() {
    let f = fixture();
    f.keyboard.ipc_fake("HTK-1", "");
    let target = f.keyboard.target.get().unwrap();
    assert_eq!(target.content.purpose, "normal");
    assert!(target.content.multiline);
    assert!(target.content.auto_caps);
    assert!(f.keyboard.auto_caps_now.get());
    f.keyboard.ipc_fake("HTK-1", "url");
    let target = f.keyboard.target.get().unwrap();
    assert!(!target.content.multiline);
    assert!(!target.content.auto_caps);
}

#[test]
fn the_grace_time_keeps_the_keyboard_while_the_focus_hops() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    assert!(f.keyboard.shown.get());
    assert_eq!(f.keyboard.screen.get(), "HTK-1");
    f.im().feed_deactivate();
    // Kept: the grace timer runs, the keyboard still shows.
    assert!(f.keyboard.timers_running().0);
    assert!(f.keyboard.shown.get());
    // Another field within 300 ms: the timer stops, the new field (a new session) is the target.
    f.im().feed_activate(0, PURPOSE_EMAIL, "", 0);
    assert!(!f.keyboard.timers_running().0);
    assert_eq!(f.key().as_deref(), Some("im:2"));
    assert!(f.keyboard.shown.get());
    f.im().feed_deactivate();
    f.keyboard.grace_elapsed();
    assert!(f.keyboard.target.get().is_none());
    assert!(!f.keyboard.shown.get());
    assert_eq!(f.keyboard.screen.get(), "");
}

#[test]
fn the_grace_timer_runs_out_on_the_loop() {
    use crate::core::nm_connections::test_support::{event_loop, run_for, run_until};
    let event_loop = event_loop();
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    f.im().feed_deactivate();
    // Still there well inside the 300 ms.
    run_for(&event_loop, std::time::Duration::from_millis(100));
    assert!(f.keyboard.target.get().is_some());
    run_until(
        &event_loop,
        std::time::Duration::from_secs(5),
        "the grace time",
        || f.keyboard.target.get().is_none(),
    );
}

#[test]
fn text_reaches_the_input_method_and_named_keys_the_virtual_keyboard() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "ab", 2);
    let before = f.recorded().len();
    f.keyboard.type_text("c");
    f.keyboard.press_key("BackSpace", &[]);
    f.keyboard.press_key("Return", &[]);
    f.keyboard.type_text("");
    assert_eq!(
        f.recorded()[before..],
        ["commit_string c", "key BackSpace", "key Return"]
    );
    // What was typed: "c", the BackSpace took it, the Return typed a newline.
    assert_eq!(f.keyboard.typed_text.get(), "\n");
    assert_eq!(f.keyboard.typed_since_done.get(), "\n");
    // A done event clears what was typed since the last one.
    f.im().feed_done(0, PURPOSE_NORMAL, "ab\n", 3, 0);
    assert_eq!(f.keyboard.typed_since_done.get(), "");
    assert_eq!(f.keyboard.typed_text.get(), "\n");
    assert_eq!(f.keyboard.last_typed_at.get(), 1_000_000.0);
}

#[test]
fn without_the_virtual_keyboard_backspace_deletes_the_last_character_through_the_input_method() {
    let f = fixture();
    f.im().virtual_keyboard_available.set(false);
    // "zażółć": ć is two bytes; the cursor at the end (10 bytes).
    f.im().feed_activate(0, PURPOSE_NORMAL, "zażółć", 10);
    let before = f.recorded().len();
    f.keyboard.press_key("BackSpace", &[]);
    assert_eq!(
        f.recorded()[before..],
        ["delete_surrounding_text 2 0", "commit"]
    );
    // Typed since the last done event counts after the reported text: "a" is one byte.
    f.im().feed_done(0, PURPOSE_NORMAL, "zażółć", 10, 0);
    f.keyboard.type_text("a");
    let before = f.recorded().len();
    f.keyboard.press_key("BackSpace", &[]);
    assert_eq!(
        f.recorded()[before..],
        ["delete_surrounding_text 1 0", "commit"]
    );
    // Without a cursor, what was typed into the field; at least one byte.
    f.im().feed_done(0, PURPOSE_NORMAL, "", -1, 0);
    let before = f.recorded().len();
    f.keyboard.press_key("BackSpace", &[]);
    assert_eq!(
        f.recorded()[before..],
        ["delete_surrounding_text 1 0", "commit"]
    );
    // Return types a newline only into a multi-line field; other keys do nothing.
    let before = f.recorded().len();
    f.keyboard.press_key("Return", &[]);
    f.keyboard.press_key("Left", &[]);
    assert_eq!(f.recorded().len(), before);
    f.im().feed_done(HINT_MULTILINE, PURPOSE_NORMAL, "", 0, 0);
    let before = f.recorded().len();
    f.keyboard.press_key("Return", &[]);
    assert_eq!(f.recorded()[before..], ["commit_string \n"]);
}

#[test]
fn without_the_input_method_text_goes_through_the_virtual_keyboard() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    let before = f.recorded().len();
    // The compositor took the input method: the raw target goes, the target stays through the grace time, and
    // `commitText` refuses, so the virtual keyboard types.
    f.im().available.set(false);
    assert_eq!(f.origin(), Some(Origin::InputMethod));
    f.keyboard.type_text("é");
    assert_eq!(f.recorded()[before..], ["type é"]);
}

#[test]
fn a_password_resets_the_keymap_after_each_character_and_keeps_no_text() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_PASSWORD, "", 0);
    let target = f.keyboard.target.get().unwrap();
    assert!(target.content.password);
    let before = f.recorded().len();
    f.keyboard.type_text("ż");
    f.keyboard.type_text("x");
    assert_eq!(
        f.recorded()[before..],
        [
            "commit_string ż",
            "reset_keymap",
            "commit_string x",
            "reset_keymap"
        ]
    );
    // Only the characters' lengths are kept.
    assert_eq!(f.keyboard.typed_text.get(), "");
    assert_eq!(f.keyboard.typed_since_done.get(), "");
    assert_eq!(f.keyboard.typed_lengths(), (vec![2, 1], vec![2, 1]));
    // Backspace's fallback reads them: the last character's 1 byte, then ż's 2.
    f.im().virtual_keyboard_available.set(false);
    let before = f.recorded().len();
    f.keyboard.press_key("BackSpace", &[]);
    f.keyboard.press_key("BackSpace", &[]);
    assert_eq!(
        f.recorded()[before..],
        [
            "delete_surrounding_text 1 0",
            "commit",
            "delete_surrounding_text 2 0",
            "commit"
        ]
    );
    assert_eq!(f.keyboard.typed_lengths(), (vec![], vec![]));
    // The state reports the surrounding text's length, never the text.
    f.im()
        .feed_done(0, PURPOSE_PASSWORD, "right-made-up", 13, 0);
    let state = f.keyboard.ipc_state();
    assert!(!state.contains("right-made-up"));
    assert_eq!(f.keyboard.describe()["inputMethod"]["textLength"], 13);
}

#[test]
fn the_fake_password_field_records_masks() {
    let f = fixture();
    f.keyboard.ipc_fake("HTK-1", "password");
    f.keyboard.type_text("wrong-made-up");
    f.keyboard.press_key("BackSpace", &[]);
    let typed = f.keyboard.ipc_typed();
    assert_eq!(typed, r#"{"text":"•••••••••••••","keys":["BackSpace"]}"#);
    assert!(!typed.contains("wrong"));
    assert_eq!(f.keyboard.ipc_typed(), r#"{"text":"","keys":[]}"#);
}

#[test]
fn the_keymap_is_reset_when_the_target_changes_and_when_the_keyboard_hides() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    let before = f.recorded().len();
    // A new field (another content type): a new target.
    f.im().feed_done(0, PURPOSE_EMAIL, "", 0, 0);
    assert_eq!(f.key().as_deref(), Some("im:2"));
    assert!(f.recorded()[before..].contains(&"reset_keymap".to_owned()));
    let before = f.recorded().len();
    f.keyboard.hide("hideKey");
    assert_eq!(f.recorded()[before..], ["reset_keymap"]);
}

#[test]
fn atspi_fields_get_everything_through_the_virtual_keyboard() {
    let f = fixture();
    f.shell
        .services
        .accessible_focus
        .feed_focus(":1.9", "/t", "terminal", true, false, true);
    assert_eq!(f.origin(), Some(Origin::Atspi));
    let target = f.keyboard.target.get().unwrap();
    assert_eq!(target.content.purpose, "terminal");
    let before = f.recorded().len();
    f.keyboard.type_text("ls");
    f.keyboard.press_key("Return", &[]);
    assert_eq!(f.recorded()[before..], ["type ls", "key Return"]);
    // Without the virtual keyboard: warned, nothing sent.
    f.im().virtual_keyboard_available.set(false);
    let before = f.recorded().len();
    f.keyboard.type_text("x");
    f.keyboard.press_key("Tab", &[]);
    assert_eq!(f.recorded().len(), before);
}

#[test]
fn shell_fields_get_their_callbacks_and_fake_fields_record() {
    let f = fixture();
    let log = Rc::new(RefCell::new(Vec::new()));
    f.shell.keyboard_state.focus_shell_field(
        "field",
        "normal",
        "HTK-1",
        field_callbacks(&log, true),
    );
    f.keyboard.type_text("a");
    f.keyboard.press_key("BackSpace", &[]);
    f.keyboard.press_key("Return", &[]);
    f.keyboard.press_key("Left", &[]);
    assert_eq!(
        *log.borrow(),
        ["insert a", "backspace", "enter", "key Left"]
    );
    f.shell.keyboard_state.blur_shell_field("field");
    f.keyboard.grace_elapsed();
    f.keyboard.ipc_fake("HTK-1", "normal");
    f.keyboard.key_action(&KeyAction::Text("Hi".to_owned()));
    f.keyboard.key_action(&KeyAction::key("BackSpace"));
    f.keyboard.key_action(&KeyAction::key("Return"));
    assert_eq!(
        f.keyboard.ipc_typed(),
        r#"{"text":"Hi","keys":["BackSpace","Return"]}"#
    );
}

#[test]
fn a_shell_field_shows_the_keyboard_only_when_it_asks() {
    let f = fixture();
    let log = Rc::new(RefCell::new(Vec::new()));
    // All apps' search announces itself without asking (autoShow false): no keyboard.
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-1", field_callbacks(&log, false));
    assert_eq!(f.origin(), Some(Origin::Shell));
    assert!(!f.keyboard.shown.get());
    // A tap into it announces it again, asking: the keyboard comes.
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-1", field_callbacks(&log, true));
    assert!(f.keyboard.shell_requested.get());
    assert!(f.keyboard.shown.get());
    // The hide key; a new announcement brings it back.
    f.keyboard.key_action(&KeyAction::Hide);
    assert!(!f.keyboard.shown.get());
    assert!(!f.keyboard.shell_requested.get());
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-1", field_callbacks(&log, true));
    assert!(f.keyboard.shown.get());
    // The same field announced again without asking keeps it.
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-1", field_callbacks(&log, false));
    assert!(f.keyboard.shown.get());
    // Blurred: no request left.
    f.shell.keyboard_state.blur_shell_field("search");
    assert!(!f.keyboard.shell_requested.get());
}

#[test]
fn all_apps_search_takes_over_while_the_app_field_is_still_focused() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    assert!(f.keyboard.shown.get());
    // All apps opens over the app (its field keeps the input method) and its search announces itself.
    let log = Rc::new(RefCell::new(Vec::new()));
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-1", field_callbacks(&log, false));
    assert_eq!(f.origin(), Some(Origin::Shell));
    assert!(f.keyboard.shell_requested.get());
    assert!(f.keyboard.shown.get());
    f.keyboard.type_text("do");
    assert_eq!(*log.borrow(), ["insert do"]);
    // All apps closes: back to the app's field (its input method activates again).
    f.shell.keyboard_state.blur_shell_field("search");
    assert_eq!(f.origin(), Some(Origin::InputMethod));
    assert!(f.keyboard.shown.get());
    f.im().feed_deactivate();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    assert!(f.keyboard.shown.get());
    assert_eq!(f.key().as_deref(), Some("im:2"));
}

#[test]
fn all_apps_search_takes_over_after_the_app_field_went() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    // The app's field loses the input method first (all apps took the keyboard), within the grace time the search
    // announces itself.
    f.im().feed_deactivate();
    assert!(f.keyboard.shown.get());
    let log = Rc::new(RefCell::new(Vec::new()));
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-1", field_callbacks(&log, false));
    assert_eq!(f.origin(), Some(Origin::Shell));
    assert!(f.keyboard.shown.get());
    // All apps closes and no field has the focus: it hides after the grace time.
    f.shell.keyboard_state.blur_shell_field("search");
    assert!(!f.keyboard.shown.get());
    f.keyboard.grace_elapsed();
    assert!(f.keyboard.target.get().is_none());
}

#[test]
fn a_keyboard_that_was_in_stays_in_for_all_apps() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    f.keyboard.hide("hideKey");
    let log = Rc::new(RefCell::new(Vec::new()));
    f.shell
        .keyboard_state
        .focus_shell_field("search", "", "HTK-1", field_callbacks(&log, false));
    assert!(!f.keyboard.shown.get());
    assert!(!f.keyboard.shell_requested.get());
}

#[test]
fn it_hides_on_its_key_on_back_and_for_overlays_on_its_screen() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    assert!(f.keyboard.shown.get());
    f.shell.keyboard_state.request_hide("back");
    assert!(!f.keyboard.shown.get());
    assert!(f.keyboard.hidden_by_user.get());
    f.keyboard.bring_back();
    assert!(f.keyboard.shown.get());
    // An overlay on another screen: nothing; on its screen: hidden.
    f.shell.shell_state.recents_screen.set("HTK-2".to_owned());
    assert!(f.keyboard.shown.get());
    f.shell.shell_state.shade_screen.set("HTK-1".to_owned());
    assert!(!f.keyboard.shown.get());
    f.keyboard.bring_back();
    f.shell
        .shell_state
        .power_menu_screen
        .set("HTK-1".to_owned());
    assert!(!f.keyboard.shown.get());
    f.keyboard.bring_back();
    // Closing an overlay (screen "") does nothing.
    f.shell.shell_state.power_menu_screen.set(String::new());
    assert!(f.keyboard.shown.get());
}

#[test]
fn the_lock_hides_it() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    assert!(f.keyboard.shown.get());
    f.shell.shell_state.locked.set(true);
    assert!(!f.keyboard.shown.get());
    assert!(!f.keyboard.hidden_by_user.get());
    f.shell.shell_state.locked.set(false);
    assert!(f.keyboard.shown.get());
}

#[test]
fn a_cursor_move_brings_it_back_unless_it_follows_the_keyboards_own_typing() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    f.keyboard.type_text("a");
    f.im().feed_done(0, PURPOSE_NORMAL, "a", 1, 0);
    f.keyboard.hide("hideKey");
    // The input method's own typing moved the cursor right after: still hidden.
    f.advance(100.0);
    f.im().feed_done(0, PURPOSE_NORMAL, "a", 0, 0);
    assert!(f.keyboard.hidden_by_user.get());
    // The user moved it (cause other): back.
    f.im().feed_done(0, PURPOSE_NORMAL, "a", 1, 1);
    assert!(!f.keyboard.hidden_by_user.get());
    // After 500 ms of quiet any cursor move is a tap.
    f.keyboard.hide("hideKey");
    f.advance(TYPED_QUIET_MS + 1.0);
    f.im().feed_done(0, PURPOSE_NORMAL, "a", 0, 0);
    assert!(!f.keyboard.hidden_by_user.get());
    // A done without a cursor move brings nothing back.
    f.keyboard.hide("hideKey");
    f.im().feed_done(0, PURPOSE_NORMAL, "a", 0, 1);
    assert!(f.keyboard.hidden_by_user.get());
    // Another field (content type) brings it back.
    f.im().feed_done(0, PURPOSE_EMAIL, "a", 0, 0);
    assert!(!f.keyboard.hidden_by_user.get());
}

#[test]
fn a_shortcut_counts_as_the_keyboards_own_typing_on_the_controllers_clock() {
    // pressModifiedKey and typeChord set lastTypedAt to Date.now(), the same clock onChanged reads: a cursor move right
    // after a shortcut is the shortcut's, one after 500 ms of quiet is a tap into the field.
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_NORMAL, "ab", 2);
    f.keyboard.press_key("Left", &["Shift"]);
    f.keyboard.hide("hideKey");
    f.advance(100.0);
    f.im().feed_done(0, PURPOSE_NORMAL, "ab", 1, 0);
    assert!(
        f.keyboard.hidden_by_user.get(),
        "the shortcut moved the cursor"
    );
    f.keyboard.key_action(&KeyAction::Chord {
        text: "a".to_owned(),
        modifiers: vec!["Control"],
    });
    f.advance(TYPED_QUIET_MS + 1.0);
    f.im().feed_done(0, PURPOSE_NORMAL, "ab", 0, 0);
    assert!(
        !f.keyboard.hidden_by_user.get(),
        "after 500 ms of quiet a cursor move is a tap"
    );
}

#[test]
fn an_atspi_caret_move_or_a_new_focus_brings_it_back() {
    let f = fixture();
    let focus = &f.shell.services.accessible_focus;
    focus.feed_focus(":1.2", "/a", "text", true, false, false);
    f.keyboard.type_text("x");
    f.keyboard.hide("hideKey");
    f.advance(100.0);
    focus.feed_caret_moved();
    assert!(f.keyboard.hidden_by_user.get());
    f.advance(TYPED_QUIET_MS);
    focus.feed_caret_moved();
    assert!(!f.keyboard.hidden_by_user.get());
    f.keyboard.hide("hideKey");
    focus.feed_focus(":1.2", "/b", "text", true, false, false);
    assert!(!f.keyboard.hidden_by_user.get());
    assert_eq!(f.key().as_deref(), Some("atspi:2::1.2/b"));
    // A focus on something not editable leaves it hidden.
    f.keyboard.hide("hideKey");
    focus.feed_focus(":1.2", "/c", "pushButton", false, false, false);
    assert!(f.keyboard.hidden_by_user.get());
}

#[test]
fn the_atspi_target_goes_stale_when_another_window_takes_the_focus() {
    let f = fixture();
    let focus = &f.shell.services.accessible_focus;
    focus.feed_focus(":1.2", "/a", "entry", true, false, false);
    assert_eq!(f.origin(), Some(Origin::Atspi));
    f.shell.services.toplevels.active.set(Some(Toplevel::new(
        7,
        "app",
        "App",
        true,
        vec!["HTK-1".to_owned()],
        || {},
    )));
    assert!(f.keyboard.timers_running().1);
    f.keyboard.stale_elapsed();
    assert!(f.keyboard.atspi_stale.get());
    assert!(f.keyboard.raw_target.get().is_none());
    assert_eq!(f.keyboard.describe()["accessible"]["stale"], true);
    // A focus event makes it fresh again and stops the timer.
    focus.feed_focus(":1.2", "/a", "entry", true, false, false);
    assert!(!f.keyboard.atspi_stale.get());
    assert_eq!(f.origin(), Some(Origin::Atspi));
    // Toplevel changes while another origin is the target start nothing.
    f.im().feed_activate(0, PURPOSE_NORMAL, "", 0);
    f.shell.services.toplevels.active.set(None);
    assert!(!f.keyboard.timers_running().1);
}

#[test]
fn keyboard_state_follows_the_screen_and_the_target() {
    let f = fixture();
    let state = &f.shell.keyboard_state;
    assert_eq!(state.screen.get(), "");
    assert!(state.target.get().is_none());
    f.im().feed_activate(HINT_MULTILINE, PURPOSE_NORMAL, "", 0);
    assert_eq!(state.screen.get(), "HTK-1");
    assert_eq!(
        state.target.get(),
        Some(KeyboardTarget {
            origin: "inputMethod".to_owned(),
            purpose: "normal".to_owned(),
            multiline: true,
            screen: "HTK-1".to_owned(),
        })
    );
    // An assignment elsewhere (the frame's dev `inset`) does not end the binding.
    state.ipc_inset("HTK-2", 100.0);
    f.keyboard.hide("ipc");
    assert_eq!(state.screen.get(), "");
}

#[test]
fn automatic_capitals_follow_the_text_before_the_cursor() {
    let f = fixture();
    f.im()
        .feed_activate(HINT_AUTO_CAPITALIZATION, PURPOSE_NORMAL, "", 0);
    assert!(f.keyboard.auto_caps_now.get());
    f.keyboard.type_text("a");
    assert!(!f.keyboard.auto_caps_now.get());
    f.keyboard.type_text(". ");
    assert!(f.keyboard.auto_caps_now.get());
    // The client's text before the cursor counts, with what was typed since its last done.
    f.im()
        .feed_done(HINT_AUTO_CAPITALIZATION, PURPOSE_NORMAL, "Hello", 5, 0);
    assert!(!f.keyboard.auto_caps_now.get());
    f.im()
        .feed_done(HINT_AUTO_CAPITALIZATION, PURPOSE_NORMAL, "Hello. ", 7, 0);
    assert!(f.keyboard.auto_caps_now.get());
    // Not for a field without auto-capitalization.
    f.im().feed_done(0, PURPOSE_NORMAL, "", 0, 0);
    assert!(!f.keyboard.auto_caps_now.get());
}

#[test]
fn describe_has_the_qml_members_in_order() {
    let f = fixture();
    f.im().feed_activate(0, PURPOSE_EMAIL, "héllo", 6);
    let state = f.keyboard.ipc_state();
    let value: serde_json::Map<String, Value> = serde_json::from_str(&state).unwrap();
    let names: Vec<&str> = value.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "shown",
            "screen",
            "mode",
            "style",
            "modifiers",
            "target",
            "hiddenByUser",
            "tabletMode",
            "element",
            "shift",
            "autoCaps",
            "geometry",
            "keys",
            "moreKeys",
            "frameInset",
            "inputMethod",
            "accessible",
            "available"
        ]
    );
    // No window in a headless controller: the window's members are KeyboardState's or empty.
    assert_eq!(
        state,
        concat!(
            r#"{"shown":true,"screen":"HTK-1","mode":"floating","style":"","modifiers":null,"#,
            r#""target":{"origin":"inputMethod","purpose":"email","multiline":false,"screen":"HTK-1"},"#,
            r#""hiddenByUser":false,"tabletMode":true,"element":"","shift":"","autoCaps":false,"geometry":null,"#,
            r#""keys":[],"moreKeys":[],"frameInset":0,"#,
            r#""inputMethod":{"active":true,"contentHint":0,"contentPurpose":6,"cursor":6,"textLength":5,"serial":1},"#,
            r#""accessible":{"editableFocused":false,"role":"","password":false,"stale":false},"#,
            r#""available":{"inputMethod":true,"inputMethodReason":"","virtualKeyboard":true,"atspi":true}}"#
        )
    );
}

#[test]
fn the_ipc_answers() {
    let f = fixture();
    assert_eq!(f.keyboard.ipc_toggle("HTK-1"), "no field has the focus");
    f.keyboard.ipc_fake("HTK-1", "normal");
    assert_eq!(f.keyboard.ipc_toggle(""), "hidden");
    assert!(f.keyboard.hidden_by_user.get());
    assert_eq!(f.keyboard.ipc_toggle(""), "shown");
    f.keyboard.ipc_hide();
    assert!(!f.keyboard.shown.get());
    // Without a window, the played fingers and keys answer "hidden"; the fake field's text is there.
    f.keyboard.bring_back();
    assert_eq!(f.keyboard.ipc_press(10.0, 10.0), "hidden");
    assert_eq!(f.keyboard.ipc_move(10.0, 10.0, 100), "hidden");
    assert_eq!(f.keyboard.ipc_release(), "hidden");
    assert_eq!(f.keyboard.ipc_cancel(), "hidden");
    assert_eq!(f.keyboard.ipc_tap("a"), "hidden");
    assert_eq!(f.keyboard.ipc_longpress("e", 1), "hidden");
    assert_eq!(f.keyboard.ipc_place(0.0, 0.0), "hidden");
    assert_eq!(f.keyboard.ipc_typed(), r#"{"text":"","keys":[]}"#);
    // A new fake field: a new session, its text and keys cleared.
    f.keyboard.type_text("q");
    assert_eq!(
        f.keyboard.ipc_fake("HTK-2", "pin"),
        r#"{"screen":"HTK-2","purpose":"pin"}"#
    );
    assert_eq!(f.key().as_deref(), Some("fake:2"));
    assert_eq!(f.keyboard.ipc_typed(), r#"{"text":"","keys":[]}"#);
}

#[test]
fn the_ipc_target_lists_the_qml_functions_in_their_order() {
    // Keyboard.qml's IpcHandler declares toggle, hide, state, fake, typed, press, move, release, cancel, tap, longpress,
    // place, in that order (`ipc show` lists them so).
    let _event_loop = hypertk::core::EventLoop::current()
        .unwrap_or_else(|| hypertk::core::EventLoop::new().unwrap());
    let dir = hypertk::core::testing::ShortTempDir::new("hskbipc").unwrap();
    let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
    let f = fixture();
    let _handler = f.keyboard.register_ipc(&server);
    let info = server.targets();
    assert_eq!(info.len(), 1);
    assert_eq!(info[0].target, IPC_TARGET);
    let functions: Vec<String> = info[0]
        .functions
        .iter()
        .map(|function| {
            let params: Vec<String> = function
                .params
                .iter()
                .map(|(name, ty)| format!("{name}: {}", ty.name()))
                .collect();
            format!(
                "{}({}): {}",
                function.name,
                params.join(", "),
                function.returns.name()
            )
        })
        .collect();
    assert_eq!(
        functions,
        [
            "toggle(output: string): string",
            "hide(): void",
            "state(): string",
            "fake(output: string, purpose: string): string",
            "typed(): string",
            "press(x: real, y: real): string",
            "move(x: real, y: real, ms: int): string",
            "release(): string",
            "cancel(): string",
            "tap(id: string): string",
            "longpress(id: string, pick: int): string",
            "place(x: real, y: real): string",
        ]
    );
}

#[test]
fn the_dev_functions_need_hyper_shell_dev() {
    let f = fixture_with(TABLET, false);
    for answer in [
        f.keyboard.ipc_fake("HTK-1", "normal"),
        f.keyboard.ipc_typed(),
        f.keyboard.ipc_press(0.0, 0.0),
        f.keyboard.ipc_move(0.0, 0.0, 10),
        f.keyboard.ipc_release(),
        f.keyboard.ipc_cancel(),
        f.keyboard.ipc_tap("a"),
        f.keyboard.ipc_longpress("a", 0),
        f.keyboard.ipc_place(0.0, 0.0),
    ] {
        assert_eq!(answer, DEV_NEEDED);
    }
    assert!(f.keyboard.fake_target.get().is_none());
    // toggle, hide and state are not dev functions.
    assert_eq!(f.keyboard.ipc_toggle(""), "no field has the focus");
    assert!(f.keyboard.ipc_state().starts_with(r#"{"shown":false"#));
}

// The controller with its views (KeyboardPanel is p4-keyboard-phone's: these pass once it landed).

struct ViewFixture {
    f: Fixture,
    _windows: Vec<HeadlessWindow>,
    views: Vec<Rc<KeyboardView>>,
}

fn view_fixture() -> ViewFixture {
    let f = fixture();
    let mut windows = Vec::new();
    let mut views = Vec::new();
    for (name, width, height) in [("HTK-1", 720.0, 1280.0), ("HTK-2", 1366.0, 768.0)] {
        let profile = ScreenProfile::new(&f.shell, ScreenInfo::fixed(name, width, height, 1.0));
        let window = HeadlessWindow::new(Size::new(width as f32, height as f32));
        views.push(KeyboardView::new(
            &f.shell,
            &f.keyboard,
            profile,
            &window.content_item(),
        ));
        windows.push(window);
    }
    ViewFixture {
        f,
        _windows: windows,
        views,
    }
}

#[test]
fn a_closed_view_leaves_nothing_behind_in_the_controller() {
    // Screens come and go (Variants over Quickshell.screens): a window's view that closed keeps no connection of the
    // controller, so that a screen plugged in and out again and again leaks nothing.
    let v = view_fixture();
    for _ in 0..3 {
        let profile =
            ScreenProfile::new(&v.f.shell, ScreenInfo::fixed("HTK-3", 720.0, 1280.0, 1.0));
        let window = HeadlessWindow::new(Size::new(720.0, 1280.0));
        let view = KeyboardView::new(&v.f.shell, &v.f.keyboard, profile, &window.content_item());
        assert_eq!(v.f.keyboard.views.with(Vec::len), 3);
        view.close();
        assert_eq!(v.f.keyboard.views.with(Vec::len), 2);
        assert_eq!(
            Rc::weak_count(&view),
            0,
            "nothing of the controller still points at the closed view"
        );
    }
    // The open views still start afresh for a new field.
    v.f.keyboard.ipc_fake("HTK-1", "normal");
    v.f.keyboard.ipc_fake("HTK-1", "normal");
}

#[test]
fn the_shown_view_is_the_target_screens() {
    let v = view_fixture();
    assert!(v.f.keyboard.shown_view().is_none());
    assert!(v.f.keyboard.shown_window().is_none());
    v.f.keyboard.ipc_fake("HTK-2", "normal");
    let shown = v.f.keyboard.shown_view().expect("HTK-2's view");
    assert!(Rc::ptr_eq(&shown, &v.views[1]));
    assert_eq!(v.f.shell.keyboard_state.mode.get(), KeyboardMode::Frame);
    let state = v.f.keyboard.describe();
    assert_eq!(state["style"], "desktop");
    assert_eq!(state["mode"], "frame");
    assert_eq!(state["frameInset"], v.views[1].inset_px.get());
    // Floating on that screen: KeyboardState's mode follows.
    let mut modes = std::collections::BTreeMap::new();
    modes.insert("HTK-2".to_owned(), "floating".to_owned());
    v.f.shell.settings.keyboard_modes.set(modes);
    assert_eq!(v.f.shell.keyboard_state.mode.get(), KeyboardMode::Floating);
    // The phone: LatinIME's keyboard in the frame.
    v.f.keyboard.ipc_fake("HTK-1", "normal");
    let state = v.f.keyboard.describe();
    assert_eq!(state["style"], "android");
    assert_eq!(state["mode"], "frame");
    assert_eq!(v.f.shell.keyboard_state.mode.get(), KeyboardMode::Frame);
}

#[test]
fn panel_points_are_relative_to_the_keys_origin() {
    let v = view_fixture();
    v.f.keyboard.ipc_fake("HTK-1", "normal");
    let origin = v.views[0].keys_origin();
    assert_eq!(
        v.f.keyboard.panel_point(origin.x + 5.0, origin.y + 7.0),
        Some(Point::new(5.0, 7.0))
    );
    assert_eq!(v.f.keyboard.ipc_place(0.0, 0.0), "in the frame");
}

#[test]
fn place_moves_the_floating_keyboard_and_answers_the_clamped_place() {
    let v = view_fixture();
    let mut modes = std::collections::BTreeMap::new();
    modes.insert("HTK-2".to_owned(), "floating".to_owned());
    v.f.shell.settings.keyboard_modes.set(modes);
    v.f.keyboard.ipc_fake("HTK-2", "normal");
    let view = &v.views[1];
    let area = view.work_area_rect.get();
    // Far outside: clamped to the work area's top-left corner.
    assert_eq!(
        v.f.keyboard.ipc_place(-500.0, -500.0),
        format!(
            r#"{{"x":{},"y":{}}}"#,
            hyper_shell_logic::js::number_to_string(area.x),
            hyper_shell_logic::js::number_to_string(area.y)
        )
    );
    assert!(
        v.f.shell
            .settings
            .keyboard_positions
            .get()
            .contains_key("HTK-2")
    );
}

#[test]
fn a_new_field_with_the_same_content_type_starts_the_panels_afresh() {
    let v = view_fixture();
    v.f.keyboard.ipc_fake("HTK-1", "normal");
    let panel = v.views[0].panel.clone();
    // The fake field of purpose normal capitalizes: the keys start shifted (LatinIME's automatic shift).
    let fresh = panel.element_name.get();
    assert_eq!(fresh, "alphabetAutomaticShifted");
    panel.element_name.set("symbols".to_owned());
    // A new fake field of the same purpose: equal content, a new field, the panel reset.
    v.f.keyboard.ipc_fake("HTK-1", "normal");
    assert_eq!(panel.element_name.get(), fresh);
}

// Embedded (docs/SHELL-P7.md section 7.3): the compositor's text input in place of the seat's input method.
#[test]
fn an_embedded_text_field_shows_the_keyboard_on_its_output_and_takes_text_and_backspace() {
    use hypertk::embedded::contract::text_input::{SurroundingText, TextInputState};
    use hypertk::embedded::contract::{Event, OutputId, Snapshot, WindowId};

    use crate::services::input_method::testing::{compositor, output};

    let f = fixture();
    let mut snapshot = Snapshot::default();
    snapshot.outputs = vec![
        output(1, "HTK-1", 0.0, 0.0, 1280.0, 720.0),
        output(2, "HTK-2", 1280.0, 0.0, 1920.0, 1080.0),
    ];
    let (host, compositor) = compositor(snapshot);
    f.im().follow(&compositor);
    assert_eq!(f.origin(), None);

    let mut field = TextInputState::default();
    field.window = Some(WindowId(1));
    field.output = Some(OutputId(2));
    let mut surrounding = SurroundingText::default();
    surrounding.text = "ab".to_owned();
    surrounding.cursor = 2;
    surrounding.anchor = 2;
    field.surrounding = Some(surrounding);
    compositor.handle_event(&Event::TextInputChanged(Some(field)));
    // The field's output places the keyboard (not the focused screen, HTK-1).
    assert_eq!(f.origin(), Some(Origin::InputMethod));
    assert_eq!(f.keyboard.target.get().unwrap().screen, "HTK-2");
    assert!(f.keyboard.shown.get());
    assert_eq!(f.keyboard.screen.get(), "HTK-2");

    // Text is committed, Backspace deletes the character before the cursor (and what was typed since).
    f.keyboard.type_text("c");
    f.keyboard.press_key("BackSpace", &[]);
    assert_eq!(
        host.calls(),
        ["text_input_commit c", "text_input_delete_surrounding 1 0"]
    );
    // A named key without a typed effect on the field goes through the virtual-key path.
    f.keyboard.press_key("Tab", &[]);
    assert_eq!(
        host.calls().last().map(String::as_str),
        Some("dispatch sendshortcut ,Tab,")
    );

    // The field goes: the keyboard hides after the grace time.
    compositor.handle_event(&Event::TextInputChanged(None));
    f.keyboard.grace_elapsed();
    assert_eq!(f.origin(), None);
    assert!(!f.keyboard.shown.get());
}
