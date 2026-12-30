// hyper-shell, no QML counterpart: the tests of keyboard_panel.rs (KeyboardPanel.qml on a headless window). Expected
// values come from hyper-shell-logic's ports of the keyboard's JS (layouts, key_geometry, keyboard_size, more_keys,
// keyboard_state, pointer) and from KeyboardPanel.qml's code and constants.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hyper_shell_logic::keyboard::content_type::{self, Mode, PurposeOptions};
use hyper_shell_logic::keyboard::key_geometry::{self, Key, Keyboard as KeyGrid};
use hyper_shell_logic::keyboard::keyboard_size;
use hyper_shell_logic::keyboard::layouts::{self, ElementOptions};
use hyper_shell_logic::keyboard::more_keys;
use hyper_shell_logic::keyboard::pointer::{self, LONG_PRESS_MS};
use hypertk::core::geom::{Point as TkPoint, Size};
use hypertk::input::{DeviceClass, InputEvent, MotionAction, PointerCoords};
use hypertk::testing::HeadlessWindow;

use super::*;
use crate::context::{HeadlessOptions, ShellContext};
use crate::core::screen_profile::ScreenInfo;

const WIDTH: f64 = 720.0;
const HEIGHT: f64 = 300.0;
/// The panel's place in the window (room above for the headroom).
const TOP: f64 = 600.0;
const T0: f64 = 1_000_000.0;

struct Fixture {
    shell: Shell,
    window: HeadlessWindow,
    panel: Rc<KeyboardPanel>,
    actions: Rc<RefCell<Vec<KeyAction>>>,
}

fn fixture() -> Fixture {
    let shell = ShellContext::headless(HeadlessOptions {
        displays: Some(r#"{"HEADLESS-1": {"diagonal": 6.5}}"#.into()),
        input: Some(
            r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": true}"#.into(),
        ),
        ..HeadlessOptions::default()
    });
    let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", WIDTH, 1280.0, 1.0));
    let window = HeadlessWindow::new(Size::new(WIDTH as f32, 1280.0));
    let panel = KeyboardPanel::new(&shell, profile, &window.content_item());
    panel.item.y.set(TOP as f32);
    panel.item.width.set(WIDTH as f32);
    panel.item.height.set(HEIGHT as f32);
    panel.clock.set(Some(T0));
    let actions = Rc::new(RefCell::new(Vec::new()));
    {
        let actions = actions.clone();
        panel
            .key_action
            .connect(move |action| actions.borrow_mut().push(action.clone()))
            .detach();
    }
    window.frame(Duration::from_millis(16));
    Fixture {
        shell,
        window,
        panel,
        actions,
    }
}

impl Fixture {
    fn at(&self, ms: f64) {
        self.panel.clock.set(Some(T0 + ms));
    }

    fn taken(&self) -> Vec<KeyAction> {
        std::mem::take(&mut *self.actions.borrow_mut())
    }

    /// The keys of `element` as key_geometry lays them out for this panel (the expected layout).
    fn expected(&self, element: &str) -> KeyGrid {
        let data = layouts::element(element, Mode::Text, &ElementOptions::default());
        key_geometry::layout(
            &data,
            WIDTH,
            HEIGHT,
            &keyboard_size::paddings(WIDTH, HEIGHT),
        )
    }

    fn key(&self, element: &str, id: &str) -> Key {
        key_geometry::key_by_id(&self.expected(element), id)
            .unwrap_or_else(|| panic!("{element} has {id}"))
            .clone()
    }

    fn center(&self, element: &str, id: &str) -> (f64, f64) {
        let key = self.key(element, id);
        (key.x + key.width / 2.0, key.y + key.height / 2.0)
    }

    /// A tap of a finger on the key `id` of `element`.
    fn tap(&self, finger: &str, element: &str, id: &str) {
        let (x, y) = self.center(element, id);
        self.panel.finger_pressed(finger, x, y);
        self.panel.finger_released(finger, x, y);
    }
}

fn text(text: &str) -> KeyAction {
    KeyAction::Text(text.to_owned())
}

#[test]
fn a_tap_types_its_key_and_previews_it() {
    let f = fixture();
    assert_eq!(f.panel.element_name.get(), "alphabet");
    let (x, y) = f.center("alphabet", "q");
    f.panel.finger_pressed("1", x, y);
    assert!(f.panel.finger_down.get());
    assert!(f.panel.pressed_keys.get().contains("0:q"));
    assert!(
        f.panel
            .key_items
            .borrow()
            .iter()
            .any(|key| key.key.get().id == "q" && key.pressed.get())
    );
    assert!(f.panel.preview.shown.get());
    assert_eq!(
        f.panel.preview.key.get().map(|key| key.id),
        Some("q".to_owned())
    );
    assert!(f.taken().is_empty(), "LatinIME types on the release");
    f.panel.finger_released("1", x, y);
    assert_eq!(f.taken(), vec![text("q")]);
    assert!(!f.panel.finger_down.get());
    assert!(f.panel.pressed_keys.get().is_empty());
    assert!(f.panel.linger_timer.running.get(), "the preview lingers");
    assert!(f.panel.preview.shown.get());
    assert!(
        !f.panel.tick_timer.running.get(),
        "no finger: the tick stops"
    );
}

#[test]
fn every_finger_press_cancels_hyperwms_long_press() {
    let f = fixture();
    f.tap("1", "alphabet", "q");
    f.panel.play_press(10.0, 10.0);
    f.panel.play_cancel();
    assert_eq!(
        f.shell.services.hyperwm.dispatched(),
        vec![
            CANCEL_LONG_PRESS_DISPATCH.to_owned(),
            CANCEL_LONG_PRESS_DISPATCH.to_owned()
        ]
    );
}

#[test]
fn keys_without_preview_show_none() {
    let f = fixture();
    let (x, y) = f.center("alphabet", "space");
    f.panel.finger_pressed("1", x, y);
    assert!(!f.panel.preview.shown.get());
    f.panel.finger_released("1", x, y);
    assert_eq!(f.taken(), vec![text(" ")]);
    // A content type without previews (`contentType.previews === false`: the number and phone pages) shows none.
    f.panel.content_type.set(content_type::ContentType {
        previews: false,
        ..content_type::from_purpose_name("normal", PurposeOptions::default())
    });
    let (x, y) = f.center("alphabet", "q");
    f.panel.finger_pressed("1", x, y);
    assert!(!f.panel.preview.shown.get());
    f.panel.finger_released("1", x, y);
}

#[test]
fn a_finger_swiping_along_the_space_bar_moves_the_cursor() {
    let f = fixture();
    let (start, step) = (
        f.panel.space_swipe_start_px.get(),
        f.panel.space_swipe_step_px.get(),
    );
    let (x, y) = f.center("alphabet", "space");
    // Less than the start: still the space when the finger lifts.
    f.panel.finger_pressed("1", x, y);
    f.panel.finger_moved("1", x + start - 1.0, y);
    assert!(f.taken().is_empty());
    f.panel.finger_released("1", x + start - 1.0, y);
    assert_eq!(f.taken(), vec![text(" ")]);

    // Past the start: the space bar lets go and the cursor moves a step per `step` of the way, from where the finger
    // went down; no space when it lifts.
    f.panel.finger_pressed("1", x, y);
    f.panel.finger_moved("1", x + start, y);
    assert_eq!(f.taken(), vec![KeyAction::key("Right")]);
    assert!(
        f.panel.pressed_keys.get().is_empty(),
        "the space bar let go"
    );
    f.panel.finger_moved("1", x + start + 2.0 * step, y);
    assert_eq!(f.taken(), vec![KeyAction::key("Right"); 2]);
    // Back left of where it went down: four steps from the three taken.
    f.panel.finger_moved("1", x - 1.5 * step, y);
    assert_eq!(f.taken(), vec![KeyAction::key("Left"); 4]);
    f.panel.finger_released("1", x - 1.5 * step, y);
    assert!(f.taken().is_empty(), "no space after a swipe");

    // The next tap types its space again.
    f.tap("1", "alphabet", "space");
    assert_eq!(f.taken(), vec![text(" ")]);
}

#[test]
fn named_keys_and_hide() {
    let f = fixture();
    f.tap("1", "alphabet", "enter");
    f.tap("1", "alphabet", "hide");
    assert_eq!(f.taken(), vec![KeyAction::key("Return"), KeyAction::Hide]);
    // Delete repeats: it types on the press, then every KEY_REPEAT_INTERVAL_MS after KEY_REPEAT_START_MS.
    let (x, y) = f.center("alphabet", "delete");
    f.panel.finger_pressed("1", x, y);
    assert_eq!(f.taken(), vec![KeyAction::key("BackSpace")]);
    f.at(pointer::KEY_REPEAT_START_MS + pointer::KEY_REPEAT_INTERVAL_MS);
    f.panel.tick();
    assert_eq!(
        f.taken(),
        vec![KeyAction::key("BackSpace"), KeyAction::key("BackSpace")]
    );
    f.panel.finger_released("1", x, y);
    assert!(f.taken().is_empty(), "a repeated key typed already");
}

#[test]
fn a_finger_sliding_off_a_key_types_nothing() {
    let f = fixture();
    let (x, y) = f.center("alphabet", "q");
    let (to_x, to_y) = f.center("alphabet", "w");
    f.panel.finger_pressed("1", x, y);
    f.panel.finger_moved("1", to_x, to_y);
    assert!(f.panel.pressed_keys.get().is_empty());
    assert!(
        !f.panel.preview.shown.get(),
        "the cancelled key's preview goes"
    );
    f.panel.finger_released("1", to_x, to_y);
    assert!(f.taken().is_empty());
    // Within the hysteresis distance the key stays pressed.
    let key = f.key("alphabet", "q");
    f.panel.finger_pressed("1", x, y);
    f.panel
        .finger_moved("1", key.x + key.width + f.panel.profile.dp(7.0), y);
    f.panel.finger_released("1", x, y);
    assert_eq!(f.taken(), vec![text("q")]);
}

#[test]
fn a_long_press_opens_the_more_keys_and_types_the_chosen_one() {
    let f = fixture();
    let key = f.key("alphabet", "e");
    let (x, y) = f.center("alphabet", "e");
    f.panel.finger_pressed("1", x, y);
    f.at(LONG_PRESS_MS - 10.0);
    f.panel.tick();
    assert!(f.panel.more_panel.get().is_none());
    f.at(LONG_PRESS_MS);
    f.panel.tick();
    let expected = more_keys::panel(
        &Rect::new(key.x, key.y, key.width, key.height),
        &key.spec.more_keys,
        WIDTH,
        WIDTH * 10.0 / 100.0,
        f.expected("alphabet").row_pitch,
        f.panel.profile.px_per_dp.get(),
        None,
    );
    assert_eq!(f.panel.more_panel.get(), Some(expected.clone()));
    assert_eq!(
        f.panel.more_keys_rect.get(),
        Rect::new(expected.x, expected.y, expected.width, expected.height)
    );
    assert!(f.panel.more_keys_panel.item.visible.get());
    assert_eq!(
        f.panel.more_selected.get(),
        expected.default_index as i64,
        "the finger is on the default key"
    );
    assert!(!f.panel.preview.shown.get());
    assert!(f.panel.pressed_keys.get().is_empty());
    // ę, è, é, ê, ë, ė, ē and the digit 3 (LatinIME's Polish table).
    let labels: Vec<&str> = expected.keys.iter().map(|key| key.label.as_str()).collect();
    assert_eq!(labels, ["ę", "è", "é", "ê", "ë", "ė", "ē", "3"]);
    let third = &expected.keys[2];
    let (to_x, to_y) = (
        expected.x + third.x + third.width / 2.0,
        expected.y + third.y + third.height / 2.0,
    );
    f.panel.finger_moved("1", to_x, to_y);
    assert_eq!(f.panel.more_selected.get(), 2);
    f.panel.finger_released("1", to_x, to_y);
    assert_eq!(f.taken(), vec![text("é")]);
    assert!(f.panel.more_panel.get().is_none());
    assert_eq!(f.panel.more_selected.get(), -1);
    assert_eq!(f.panel.more_keys_rect.get(), Rect::new(0.0, 0.0, 0.0, 0.0));
    assert!(!f.panel.finger_down.get());
}

#[test]
fn lifting_away_from_the_panel_or_another_finger_types_nothing() {
    let f = fixture();
    let (x, y) = f.center("alphabet", "a");
    f.panel.finger_pressed("1", x, y);
    f.at(LONG_PRESS_MS);
    f.panel.tick();
    assert!(f.panel.more_panel.get().is_some());
    // Far below the panel: beyond the slide allowance.
    f.panel.finger_moved("1", x, HEIGHT);
    assert_eq!(f.panel.more_selected.get(), -1);
    f.panel.finger_released("1", x, HEIGHT);
    assert!(f.taken().is_empty());

    f.panel.finger_pressed("1", x, y);
    f.at(2.0 * LONG_PRESS_MS);
    f.panel.tick();
    assert!(f.panel.more_panel.get().is_some());
    // Another finger dismisses the panel; neither types.
    f.panel.finger_pressed("2", 10.0, 10.0);
    assert!(f.panel.more_panel.get().is_none());
    f.panel.finger_released("2", 10.0, 10.0);
    f.panel.finger_released("1", x, y);
    assert!(f.taken().is_empty());
}

#[test]
fn a_newer_finger_lifting_releases_the_older_one_first() {
    let f = fixture();
    let (ax, ay) = f.center("alphabet", "a");
    let (sx, sy) = f.center("alphabet", "s");
    f.panel.finger_pressed("1", ax, ay);
    f.panel.finger_pressed("2", sx, sy);
    assert_eq!(f.panel.finger_order.get(), ["1", "2"]);
    f.panel.finger_released("2", sx, sy);
    assert_eq!(f.taken(), vec![text("a"), text("s")]);
    // The older finger stays down, ignored.
    f.panel.finger_released("1", ax, ay);
    assert!(f.taken().is_empty());
    assert!(!f.panel.finger_down.get());
}

#[test]
fn shift_taps_double_taps_and_long_presses() {
    let f = fixture();
    f.tap("1", "alphabet", "shift");
    assert_eq!(f.panel.element_name.get(), "alphabetManualShifted");
    assert_eq!(f.panel.shift_name.get(), "manual");
    assert!(
        f.panel
            .key_items
            .borrow()
            .iter()
            .any(|key| key.key.get().spec.label == "A")
    );
    f.at(1000.0);
    f.tap("1", "alphabetManualShifted", "a");
    assert_eq!(f.taken(), vec![text("A")]);
    assert_eq!(f.panel.element_name.get(), "alphabet");
    assert_eq!(f.panel.shift_name.get(), "none");

    // A second tap within DOUBLE_TAP_SHIFT_MS locks.
    f.at(2000.0);
    f.tap("1", "alphabet", "shift");
    f.at(2100.0);
    f.tap("1", "alphabetManualShifted", "shift");
    assert_eq!(f.panel.element_name.get(), "alphabetShiftLocked");
    assert_eq!(f.panel.shift_name.get(), "locked");
    f.at(3000.0);
    f.tap("1", "alphabetShiftLocked", "b");
    f.tap("1", "alphabetShiftLocked", "c");
    assert_eq!(f.taken(), vec![text("B"), text("C")]);
    assert_eq!(f.panel.element_name.get(), "alphabetShiftLocked");
    f.at(4000.0);
    f.tap("1", "alphabetShiftLocked", "shift");
    assert_eq!(f.panel.element_name.get(), "alphabet");

    // Held for LONG_PRESS_SHIFT_LOCK_MS: caps lock (its long press code), and the release keeps it.
    let (x, y) = f.center("alphabet", "shift");
    f.at(5000.0);
    f.panel.finger_pressed("1", x, y);
    f.at(5000.0 + pointer::LONG_PRESS_SHIFT_LOCK_MS);
    f.panel.tick();
    assert_eq!(f.panel.element_name.get(), "alphabetShiftLocked");
    f.panel.finger_released("1", x, y);
    assert_eq!(f.panel.element_name.get(), "alphabetShiftLocked");
    assert!(f.taken().is_empty());
}

#[test]
fn the_symbols_pages() {
    let f = fixture();
    f.tap("1", "alphabet", "symbols");
    assert_eq!(f.panel.element_name.get(), "symbols");
    assert_eq!(f.panel.keyboard.get(), f.expected("symbols"));
    f.tap("1", "symbols", "1");
    assert_eq!(f.panel.element_name.get(), "symbols");
    // A symbol, then a space: back to the alphabet.
    f.tap("1", "symbols", "space");
    assert_eq!(f.panel.element_name.get(), "alphabet");
    assert_eq!(f.taken(), vec![text("1"), text(" ")]);
    // The symbols page's shift key: the second page and back; ABC: the alphabet.
    f.tap("1", "alphabet", "symbols");
    f.tap("1", "symbols", "moreSymbols");
    assert_eq!(f.panel.element_name.get(), "symbolsShifted");
    assert_eq!(f.panel.keyboard.get(), f.expected("symbolsShifted"));
    f.tap("1", "symbolsShifted", "moreSymbols");
    assert_eq!(f.panel.element_name.get(), "symbols");
    f.tap("1", "symbols", "symbols");
    assert_eq!(f.panel.element_name.get(), "alphabet");
    assert!(f.taken().is_empty(), "page keys type nothing");

    // ?123 held and the finger slid to a symbol (a modifier may be slid from): the symbol, then the alphabet.
    let (x, y) = f.center("alphabet", "symbols");
    f.panel.finger_pressed("1", x, y);
    assert_eq!(f.panel.element_name.get(), "symbols");
    let (to_x, to_y) = f.center("symbols", "2");
    f.panel.finger_moved("1", to_x, to_y);
    f.panel.finger_released("1", to_x, to_y);
    assert_eq!(f.taken(), vec![text("2")]);
    assert_eq!(f.panel.element_name.get(), "alphabet");
}

#[test]
fn automatic_capitals() {
    let f = fixture();
    f.panel.auto_caps.set(true);
    assert_eq!(f.panel.element_name.get(), "alphabetAutomaticShifted");
    assert_eq!(f.panel.shift_name.get(), "automatic");
    f.panel.auto_caps.set(false);
    assert_eq!(f.panel.element_name.get(), "alphabet");
    // A new field starts shifted when its text wants a capital.
    f.panel.auto_caps.set(true);
    f.panel.content_type.set(content_type::from_purpose_name(
        "email",
        PurposeOptions::default(),
    ));
    assert_eq!(f.panel.element_name.get(), "alphabetAutomaticShifted");
    f.tap("1", "alphabetAutomaticShifted", "h");
    assert_eq!(f.taken(), vec![text("H")]);
    // While a finger is down the shift waits (onAutoCapsChanged).
    let (x, y) = f.center("alphabet", "q");
    f.panel.finger_pressed("1", x, y);
    let before = f.panel.element_name.get();
    f.panel.auto_caps.set(false);
    f.panel.auto_caps.set(true);
    assert_eq!(f.panel.element_name.get(), before);
    f.panel.finger_released("1", x, y);
}

#[test]
fn content_types_choose_the_page() {
    let f = fixture();
    f.panel.content_type.set(content_type::from_purpose_name(
        "phone",
        PurposeOptions::default(),
    ));
    assert_eq!(f.panel.element_name.get(), "phone");
    f.panel.content_type.set(content_type::from_purpose_name(
        "pin",
        PurposeOptions::default(),
    ));
    assert_eq!(f.panel.element_name.get(), "number");
    let data = layouts::element(
        "number",
        Mode::Number,
        &ElementOptions {
            pin: true,
            ..ElementOptions::default()
        },
    );
    assert_eq!(
        f.panel.keyboard.get(),
        key_geometry::layout(
            &data,
            WIDTH,
            HEIGHT,
            &keyboard_size::paddings(WIDTH, HEIGHT)
        )
    );
    // `normalKeyWidth` follows the page's key width (PHONE_KEY_WIDTH).
    assert_eq!(
        f.panel.normal_key_width.get(),
        WIDTH * layouts::PHONE_KEY_WIDTH / 100.0
    );
}

#[test]
fn geometry_headroom_and_described_keys() {
    let f = fixture();
    let expected = f.expected("alphabet");
    assert_eq!(f.panel.keyboard.get(), expected);
    assert_eq!(f.panel.keys_height.get(), HEIGHT);
    let dp = |value: f64| f.panel.profile.dp(value);
    assert_eq!(
        f.panel.headroom.get(),
        ((dp(80.0) - dp(8.0)).max(2.0 * expected.row_pitch) + dp(4.0)).ceil()
    );
    assert_eq!(f.panel.touch_area.y.get(), -f.panel.headroom.get() as f32);
    assert_eq!(
        f.panel.touch_area.height.get(),
        (HEIGHT + f.panel.headroom.get()) as f32
    );

    let described = f.panel.describe_keys();
    let keys: Vec<&Key> = expected.rows.iter().flat_map(|row| &row.keys).collect();
    assert_eq!(described.len(), keys.len());
    assert_eq!(f.panel.key_items.borrow().len(), keys.len());
    for (described, key) in described.iter().zip(keys) {
        assert_eq!(described.id, key.id);
        assert_eq!(described.label, key.spec.label);
        assert_eq!(described.code, key.spec.code);
        assert_eq!(
            (described.x, described.y, described.width, described.height),
            (key.x, key.y, key.width, key.height)
        );
        let more: Vec<String> = key
            .spec
            .more_keys
            .keys
            .iter()
            .map(|more| more.label.clone())
            .collect();
        assert_eq!(described.more_keys, more);
    }
    let q = f.key("alphabet", "q");
    assert_eq!(
        f.panel.key_center("q"),
        Some(Point::new(q.x + q.width / 2.0, q.y + q.height / 2.0))
    );
    assert_eq!(f.panel.key_center("nope"), None);

    // The bottom inset shortens the keys; the gesture handle shows in it.
    f.panel.bottom_inset.set(24.0);
    assert_eq!(f.panel.keys_height.get(), HEIGHT - 24.0);
    assert!(!f.panel.gesture_handle.visible.get());
    f.panel.show_gesture_handle.set(true);
    assert!(f.panel.gesture_handle.visible.get());
    assert_eq!(f.panel.gesture_handle.width.get(), dp(108.0) as f32);
    assert_eq!(
        f.panel.gesture_handle.y.get(),
        (HEIGHT - 12.0 - dp(4.0) / 2.0) as f32
    );
    assert_eq!(
        f.panel.background.color.get(),
        f.shell.theme.surface_container.get()
    );
}

#[test]
fn tap_key_and_long_press_key() {
    let f = fixture();
    assert!(f.panel.tap_key("q"));
    assert!(!f.panel.tap_key("nope"));
    assert_eq!(f.taken(), vec![text("q")]);

    assert!(f.panel.long_press_key("e", 1));
    assert!(f.panel.long_press_play.running.get());
    assert_eq!(
        f.panel.long_press_play.interval.get(),
        Duration::from_millis(LONG_PRESS_MS as u64 + 60)
    );
    f.at(LONG_PRESS_MS + 60.0);
    f.panel.long_press_played();
    assert_eq!(f.taken(), vec![text("ę")]);
    assert!(f.panel.more_panel.get().is_none());

    // pick 0: lifted where it was pressed, on the default key.
    assert!(f.panel.long_press_key("e", 0));
    f.at(2.0 * (LONG_PRESS_MS + 60.0));
    f.panel.long_press_played();
    assert_eq!(f.taken(), vec![text("ę")]);
    assert!(!f.panel.long_press_key("nope", 1));
}

#[test]
fn the_long_press_timer_lifts_by_itself() {
    let f = fixture();
    f.panel.clock.set(None);
    assert!(f.panel.long_press_key("e", 8));
    let event_loop = hypertk::core::EventLoop::current().expect("the window's loop");
    let start = std::time::Instant::now();
    while f.actions.borrow().is_empty() && start.elapsed() < Duration::from_secs(5) {
        event_loop
            .dispatch(Some(Duration::from_millis(20)))
            .expect("dispatch");
    }
    assert!(start.elapsed() >= Duration::from_millis(LONG_PRESS_MS as u64 + 60));
    assert_eq!(
        f.taken(),
        vec![text("3")],
        "the eighth more key of e is its digit"
    );
}

#[test]
fn played_fingers() {
    let f = fixture();
    let (x, y) = f.center("alphabet", "q");
    let (to_x, to_y) = f.center("alphabet", "w");
    f.panel.play_press(x, y);
    assert_eq!(f.panel.played_at.get(), Point::new(x, y));
    f.panel.play_move(to_x, to_y);
    assert_eq!(f.panel.played_at.get(), Point::new(to_x, to_y));
    f.panel.play_release();
    assert!(f.taken().is_empty(), "slid off q");
    f.panel.play_press(x, y);
    f.panel.play_release();
    assert_eq!(f.taken(), vec![text("q")]);
    f.panel.play_press(x, y);
    f.panel.play_cancel();
    assert!(f.taken().is_empty());
    assert!(!f.panel.finger_down.get());
}

#[test]
fn reset_cancels_fingers_and_the_panel() {
    let f = fixture();
    f.tap("1", "alphabet", "shift");
    let (x, y) = f.center("alphabetManualShifted", "e");
    f.panel.finger_pressed("1", x, y);
    f.at(LONG_PRESS_MS);
    f.panel.tick();
    assert!(f.panel.more_panel.get().is_some());
    f.panel.reset();
    assert!(f.panel.more_panel.get().is_none());
    assert!(!f.panel.finger_down.get());
    assert_eq!(f.panel.element_name.get(), "alphabet");
    f.panel.finger_released("1", x, y);
    assert!(f.taken().is_empty());
}

/// A touch event of several fingers, in window coordinates.
fn touch(f: &Fixture, action: MotionAction, index: usize, points: &[(i32, f64, f64)], ms: u64) {
    let mut event = f.window.motion_event(
        MotionAction::Move,
        DeviceClass::TouchScreen,
        TkPoint::new(0.0, 0.0),
        None,
        Duration::from_millis(ms),
    );
    event.action = action;
    event.action_index = index;
    event.pointers = points
        .iter()
        .map(|&(id, x, y)| PointerCoords {
            id,
            position: TkPoint::new(x as f32, (y + TOP) as f32),
            pressure: 1.0,
            ..PointerCoords::default()
        })
        .collect();
    f.window.input(&InputEvent::Motion(event));
}

#[test]
fn the_touch_area_follows_every_finger() {
    let f = fixture();
    f.panel.clock.set(None);
    let (ax, ay) = f.center("alphabet", "a");
    let (sx, sy) = f.center("alphabet", "s");
    touch(&f, MotionAction::Down, 0, &[(3, ax, ay)], 100);
    assert_eq!(f.panel.finger_order.get(), ["3"]);
    touch(
        &f,
        MotionAction::PointerDown,
        1,
        &[(3, ax, ay), (5, sx, sy)],
        110,
    );
    assert_eq!(f.panel.finger_order.get(), ["3", "5"]);
    touch(
        &f,
        MotionAction::PointerUp,
        1,
        &[(3, ax, ay), (5, sx, sy)],
        120,
    );
    assert_eq!(f.taken(), vec![text("a"), text("s")]);
    touch(&f, MotionAction::Up, 0, &[(3, ax, ay)], 130);
    assert!(f.taken().is_empty());
    assert!(!f.panel.finger_down.get());

    // A point in the headroom reaches the panel above its keys.
    // (Farther than the hysteresis distance above the first row: no key.)
    let above = -2.0 * f.panel.hysteresis_px.get();
    assert!(-above < f.panel.headroom.get());
    touch(&f, MotionAction::Down, 0, &[(1, ax, above)], 200);
    assert_eq!(
        f.panel.trackers.borrow().get("1").map(|tracker| tracker.y),
        Some(above)
    );
    touch(&f, MotionAction::Up, 0, &[(1, ax, above)], 210);
    assert!(f.taken().is_empty());

    // A mouse's left button types; its right button does not reach the keys.
    let (qx, qy) = f.center("alphabet", "q");
    let at = TkPoint::new(qx as f32, (qy + TOP) as f32);
    f.window.mouse(
        MotionAction::Down,
        Button::Primary,
        at,
        Duration::from_millis(300),
    );
    f.window.mouse(
        MotionAction::Up,
        Button::Primary,
        at,
        Duration::from_millis(310),
    );
    assert_eq!(f.taken(), vec![text("q")]);
    f.window.mouse(
        MotionAction::Down,
        Button::Secondary,
        at,
        Duration::from_millis(400),
    );
    f.window.mouse(
        MotionAction::Up,
        Button::Secondary,
        at,
        Duration::from_millis(410),
    );
    assert!(f.taken().is_empty());
}

#[test]
fn the_touch_area_takes_at_most_ten_fingers() {
    // KeyboardPanel.qml's `MultiPointTouchArea { maximumTouchPoints: 10 }`: a point beyond the tenth is ignored for
    // its whole life, also after one of the ten lifts.
    let f = fixture();
    f.panel.clock.set(None);
    let (ax, ay) = f.center("alphabet", "a");
    let mut points: Vec<(i32, f64, f64)> = vec![(0, ax, ay)];
    touch(&f, MotionAction::Down, 0, &points, 100);
    for id in 1..=10 {
        points.push((id, ax, ay));
        touch(
            &f,
            MotionAction::PointerDown,
            id as usize,
            &points,
            100 + id as u64,
        );
    }
    let ten: Vec<String> = (0..10).map(|id| id.to_string()).collect();
    assert_eq!(f.panel.finger_order.get(), ten);
    assert!(!f.panel.trackers.borrow().contains_key("10"));
    // The eleventh moves: nothing reaches the panel.
    points[10].1 += 5.0;
    touch(&f, MotionAction::Move, 0, &points, 120);
    assert!(!f.panel.trackers.borrow().contains_key("10"));
    // A slot frees up while the eleventh stays down: it stays ignored.
    touch(&f, MotionAction::PointerUp, 9, &points, 130);
    points.remove(9);
    assert_eq!(f.panel.finger_order.get(), ten[..9].to_vec());
    points[9].1 += 5.0;
    touch(&f, MotionAction::Move, 0, &points, 140);
    assert!(!f.panel.trackers.borrow().contains_key("10"));
    touch(&f, MotionAction::PointerUp, 9, &points, 150);
    points.pop();
    assert_eq!(f.panel.finger_order.get(), ten[..9].to_vec());
    // The next new point takes the free slot.
    points.push((11, ax, ay));
    touch(&f, MotionAction::PointerDown, 9, &points, 160);
    assert!(f.panel.trackers.borrow().contains_key("11"));
}

/// The desktop keyboard's keys for `state` as key_geometry lays them out for this panel.
fn desktop_grid(state: &DesktopState, docked: bool) -> KeyGrid {
    use hyper_shell_logic::keyboard::desktop_layout;
    let data = desktop_layout::element(state, &desktop_layout::ElementOptions { docked });
    key_geometry::layout(
        &data,
        WIDTH,
        HEIGHT,
        &keyboard_size::desktop_paddings(HEIGHT, desktop_layout::ROWS),
    )
}

#[test]
fn the_desktop_style_goes_through_desktop_actions() {
    use hyper_shell_logic::keyboard::desktop_keys::{Modifier, Sticky};
    let f = fixture();
    let tap_desktop = |id: &str| {
        let grid = desktop_grid(&f.panel.desktop_state.get(), f.panel.docked.get());
        let key = key_geometry::key_by_id(&grid, id)
            .unwrap_or_else(|| panic!("the desktop keyboard has {id}"));
        let (x, y) = (key.x + key.width / 2.0, key.y + key.height / 2.0);
        f.panel.finger_pressed("1", x, y);
        f.panel.finger_released("1", x, y);
    };
    f.panel.style.set(KeyboardStyle::Desktop);
    assert!(f.panel.desktop.get());
    assert_eq!(f.panel.element_name.get(), "desktop");
    assert_eq!(f.panel.shift_name.get(), "off");
    assert_eq!(
        f.panel.keyboard.get(),
        desktop_grid(&desktop_keys::create(), false)
    );

    tap_desktop("a");
    assert_eq!(f.taken(), vec![text("a")]);
    // Control latched: the letter goes as a chord, then Control lets go.
    tap_desktop("ctrl");
    assert_eq!(
        f.panel.desktop_state.get().get(Modifier::Ctrl),
        Sticky::Latched
    );
    tap_desktop("c");
    assert_eq!(
        f.taken(),
        vec![KeyAction::Chord {
            text: "c".to_owned(),
            modifiers: vec!["Control"]
        }]
    );
    assert_eq!(f.panel.desktop_state.get().get(Modifier::Ctrl), Sticky::Off);
    // Shift latched: the shifted page, its name in `shiftName`; a named key carries it.
    tap_desktop("shift");
    assert_eq!(f.panel.shift_name.get(), "latched");
    assert_eq!(f.panel.element_name.get(), "desktopShifted");
    tap_desktop("left");
    assert_eq!(
        f.taken(),
        vec![KeyAction::Key {
            name: "Left".to_owned(),
            modifiers: vec!["Shift"]
        }]
    );
    assert_eq!(f.panel.shift_name.get(), "off");
    tap_desktop("dock");
    tap_desktop("hide");
    assert_eq!(f.taken(), vec![KeyAction::Dock, KeyAction::Hide]);

    // A finger may slide to the right key before it lifts (keySelectionByDraggingFinger).
    let grid = desktop_grid(&f.panel.desktop_state.get(), false);
    let a = key_geometry::key_by_id(&grid, "a").expect("a");
    let s = key_geometry::key_by_id(&grid, "s").expect("s");
    f.panel
        .finger_pressed("1", a.x + a.width / 2.0, a.y + a.height / 2.0);
    f.panel
        .finger_moved("1", s.x + s.width / 2.0, s.y + s.height / 2.0);
    f.panel
        .finger_released("1", s.x + s.width / 2.0, s.y + s.height / 2.0);
    assert_eq!(f.taken(), vec![text("s")]);

    // A more key lets the latched modifiers go (`after_more_key`).
    tap_desktop("shift");
    let grid = desktop_grid(&f.panel.desktop_state.get(), false);
    let e = key_geometry::key_by_id(&grid, "e").expect("e");
    assert!(!e.spec.more_keys.keys.is_empty(), "the Polish more keys");
    let (x, y) = (e.x + e.width / 2.0, e.y + e.height / 2.0);
    f.at(10_000.0);
    f.panel.finger_pressed("1", x, y);
    f.at(10_000.0 + LONG_PRESS_MS);
    f.panel.tick();
    let panel = f.panel.more_panel.get().expect("the more keys");
    f.panel.finger_released("1", x, y);
    assert_eq!(f.taken(), vec![text(&panel.keys[panel.default_index].code)]);
    assert_eq!(
        f.panel.desktop_state.get().get(Modifier::Shift),
        Sticky::Off
    );

    // Back to LatinIME's keyboard: a reset to the alphabet.
    f.panel.style.set(KeyboardStyle::Android);
    assert_eq!(f.panel.element_name.get(), "alphabet");
    assert_eq!(f.panel.keyboard.get(), f.expected("alphabet"));
}
