// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/pointer.js
// See LICENSES/Apache-2.0.txt.
// The tracker is LatinIME's (AOSP android17-qpr2-release, PointerTracker.java with TimerHandler.java and KeyDetector).
//
// PORT: the tracker is a `Tracker` struct changed in place; events are the `Event` enum carrying copies of the keys;
// `move_to` finds keys with `key_geometry::key_at` and `key_geometry::left_key` directly, where the JS is handed the
// two functions (it imports neither module).

use super::key_geometry::{self, Key, Keyboard};

// One finger on the keyboard: LatinIME's PointerTracker.java with its TimerHandler.java (long press, key repeat) and
// KeyDetector. A tracker is a plain object; down, move, up, cancel and tick return the events they cause:
//   { type: "press", key }          the finger is on a key (its preview shows, KeyboardState.onPressKey)
//   { type: "commit", key }         the key types (callListenerOnCodeInput)
//   { type: "release", key, withSliding }  the finger left the key (KeyboardState.onReleaseKey)
//   { type: "longPress", key }      the finger rested on a key with more keys or a long press code
//   { type: "cancel", key }         the key is dropped without typing
//   { type: "finishSliding" }       a finger that slid from a modifier key lifted (KeyboardState.onFinishSlidingInput)
// Keys are keyGeometry.js keys (with .spec from layouts.js); positions are pixels in the keyboard. While a more keys
// panel is open the panel's own finger handling (moreKeys.js) takes over; this tracker only stops.

// config_default_longpress_key_timeout.
pub const LONG_PRESS_MS: f64 = 300.0;
// config_longpress_shift_lock_timeout (KeyboardState's shift key).
pub const LONG_PRESS_SHIFT_LOCK_MS: f64 = 1200.0;
// config_key_repeat_start_timeout and config_key_repeat_interval.
pub const KEY_REPEAT_START_MS: f64 = 400.0;
pub const KEY_REPEAT_INTERVAL_MS: f64 = 50.0;
// config_key_hysteresis_distance.
pub const HYSTERESIS_DP: f64 = 8.0;
// config_more_keys_keyboard_slide_allowance (1.2 × config_more_keys_keyboard_key_height).
pub const MORE_KEYS_SLIDE_ALLOWANCE_DP: f64 = 63.36;
// config_key_preview_linger_timeout, config_key_preview_show_up_duration, config_key_preview_dismiss_duration.
pub const KEY_PREVIEW_LINGER_MS: f64 = 70.0;
pub const KEY_PREVIEW_SHOW_MS: f64 = 17.0;
pub const KEY_PREVIEW_DISMISS_MS: f64 = 53.0;
// config_ignore_alt_code_key_timeout.
pub const IGNORE_ALT_CODE_MS: f64 = 350.0;

/// What a finger does to the keyboard.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The finger is on a key.
    Press(Key),
    /// The key types; `repeat` for the key repeat's.
    Commit { key: Key, repeat: bool },
    /// The finger left the key.
    Release { key: Key, with_sliding: bool },
    /// The finger rested on a key with more keys or a long press code.
    LongPress(Key),
    /// The key is dropped without typing.
    Cancel(Key),
    /// A finger that slid from a modifier key lifted.
    FinishSliding,
}

impl Event {
    fn commit(key: &Key) -> Self {
        Self::Commit {
            key: key.clone(),
            repeat: false,
        }
    }
}

fn is_modifier_key(key: Option<&Key>) -> bool {
    key.is_some_and(|key| matches!(key.spec.code.as_str(), "shift" | "symbols" | "moreSymbols"))
}

fn has_long_press(key: &Key) -> bool {
    // A long press that would do nothing here (the space bar's input method picker) is no long press: the key types.
    !key.spec.more_keys.keys.is_empty()
        || key
            .spec
            .long_press_code
            .as_deref()
            .is_some_and(|code| !code.is_empty())
}

fn long_press_timeout(key: &Key) -> f64 {
    if key.spec.code == "shift" {
        LONG_PRESS_SHIFT_LOCK_MS
    } else {
        LONG_PRESS_MS
    }
}

/// The options of a tracker (LatinIME's key selection by dragging the finger is off by default).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Options {
    pub hysteresis_px: f64,
    pub key_selection_by_dragging_finger: bool,
}

/// One finger on the keyboard.
#[derive(Debug, Clone, PartialEq)]
pub struct Tracker {
    pub hysteresis_px: f64,
    pub dragging_allowed_by_setting: bool,
    pub down: bool,
    pub key: Option<Key>,
    pub x: f64,
    pub y: f64,
    pub down_at: f64,
    pub key_at: f64,
    pub allow_dragging: bool,
    pub in_dragging: bool,
    pub sliding_from_modifier: bool,
    pub cancelled: bool,
    pub long_pressed: bool,
    pub repeating: bool,
    pub next_repeat_at: f64,
    pub more_keys: bool,
}

// options: { hysteresisPx, keySelectionByDraggingFinger } (LatinIME's setting of the same name is off by default).
pub fn create(options: Options) -> Tracker {
    Tracker {
        hysteresis_px: options.hysteresis_px,
        dragging_allowed_by_setting: options.key_selection_by_dragging_finger,
        down: false,
        key: None,
        x: 0.0,
        y: 0.0,
        down_at: 0.0,
        key_at: 0.0,
        allow_dragging: false,
        in_dragging: false,
        sliding_from_modifier: false,
        cancelled: false,
        long_pressed: false,
        repeating: false,
        next_repeat_at: 0.0,
        more_keys: false,
    }
}

fn press_key(tracker: &mut Tracker, key: Option<&Key>, t: f64, events: &mut Vec<Event>) {
    tracker.key = key.cloned();
    tracker.key_at = t;
    tracker.long_pressed = false;
    tracker.repeating = false;
    let Some(key) = key else {
        return;
    };
    events.push(Event::Press(key.clone()));
    // startRepeatKey: a repeatable key types at once, then repeats.
    if key.spec.flags.repeatable && !tracker.in_dragging {
        tracker.repeating = true;
        tracker.next_repeat_at = t + KEY_REPEAT_START_MS;
        events.push(Event::commit(key));
    }
}

pub fn down(tracker: &mut Tracker, key: Option<&Key>, x: f64, y: f64, t: f64) -> Vec<Event> {
    let mut events = Vec::new();
    tracker.down = true;
    tracker.x = x;
    tracker.y = y;
    tracker.down_at = t;
    tracker.cancelled = false;
    tracker.in_dragging = false;
    tracker.sliding_from_modifier = false;
    tracker.more_keys = false;
    // onDownEventInternal: dragging to another key is allowed by the setting or from a modifier key.
    tracker.allow_dragging = tracker.dragging_allowed_by_setting || is_modifier_key(key);
    press_key(tracker, key, t, &mut events);
    events
}

// keyboard: a keyGeometry.js layout, to find the key under the finger.
pub fn move_to(tracker: &mut Tracker, keyboard: &Keyboard, x: f64, y: f64, t: f64) -> Vec<Event> {
    let mut events = Vec::new();
    if !tracker.down || tracker.more_keys {
        return events;
    }
    tracker.x = x;
    tracker.y = y;
    if tracker.cancelled {
        return events;
    }
    let old_key = tracker.key.clone();
    if old_key.is_some()
        && !key_geometry::left_key(keyboard, old_key.as_ref(), x, y, tracker.hysteresis_px)
    {
        return events;
    }
    let new_key = key_geometry::key_at(keyboard, x, y, tracker.hysteresis_px);
    let same = match (new_key, old_key.as_ref()) {
        (None, None) => true,
        (Some(new_key), Some(old_key)) => new_key.id == old_key.id && new_key.row == old_key.row,
        _ => false,
    };
    if same {
        return events;
    }
    if let Some(old_key) = &old_key {
        // processDraggingFingerOutFromOldKey.
        events.push(Event::Release {
            key: old_key.clone(),
            with_sliding: true,
        });
        tracker.repeating = false;
        // startKeySelectionByDraggingFinger.
        if !tracker.in_dragging {
            tracker.sliding_from_modifier = is_modifier_key(Some(old_key));
            tracker.in_dragging = true;
        }
    }
    if tracker.allow_dragging {
        // processDraggingFingerInToNewKey.
        press_key(tracker, new_key, t, &mut events);
    } else {
        // cancelTrackingForAction: the finger slid off a key it may not slide from; nothing types.
        tracker.key = None;
        tracker.cancelled = true;
        if let Some(old_key) = old_key {
            events.push(Event::Cancel(old_key));
        }
    }
    events
}

pub fn up(tracker: &mut Tracker, _x: f64, _y: f64, _t: f64) -> Vec<Event> {
    let mut events = Vec::new();
    if !tracker.down {
        return events;
    }
    tracker.down = false;
    if tracker.more_keys || tracker.cancelled {
        tracker.key = None;
        return events;
    }
    let Some(key) = tracker.key.take() else {
        return events;
    };
    // onUpEventInternal: a repeated key has typed already, and a long press that did its own action (the shift key's
    // caps lock, a key without more keys) types nothing more.
    // detectAndSendKey: the code, then the release (never with sliding here).
    if !tracker.repeating && !tracker.long_pressed {
        events.push(Event::commit(&key));
    }
    tracker.repeating = false;
    events.push(Event::Release {
        key,
        with_sliding: false,
    });
    if tracker.in_dragging && tracker.sliding_from_modifier {
        events.push(Event::FinishSliding);
    }
    events
}

pub fn cancel(tracker: &mut Tracker) -> Vec<Event> {
    let mut events = Vec::new();
    if tracker.down
        && !tracker.more_keys
        && let Some(key) = &tracker.key
    {
        events.push(Event::Cancel(key.clone()));
    }
    tracker.down = false;
    tracker.key = None;
    tracker.cancelled = true;
    tracker.repeating = false;
    events
}

// The panel took the finger: the tracker stops.
pub fn hand_over_to_more_keys(tracker: &mut Tracker) {
    tracker.more_keys = true;
    tracker.repeating = false;
}

// Timers, every few ms while the finger is down: the long press (once) and the key repeat.
pub fn tick(tracker: &mut Tracker, t: f64) -> Vec<Event> {
    let mut events = Vec::new();
    if !tracker.down || tracker.cancelled || tracker.more_keys {
        return events;
    }
    let Some(key) = tracker.key.clone() else {
        return events;
    };
    if tracker.repeating {
        while t >= tracker.next_repeat_at {
            events.push(Event::Commit {
                key: key.clone(),
                repeat: true,
            });
            tracker.next_repeat_at += KEY_REPEAT_INTERVAL_MS;
        }
        return events;
    }
    if !tracker.long_pressed
        && has_long_press(&key)
        && t - tracker.key_at >= long_press_timeout(&key)
    {
        tracker.long_pressed = true;
        events.push(Event::LongPress(key));
    }
    events
}

#[cfg(test)]
mod tests {
    use super as pointer;
    use super::{Event, Options, Tracker};
    use crate::keyboard::content_type::Mode;
    use crate::keyboard::key_geometry::{self, Key, Keyboard, Paddings};
    use crate::keyboard::layouts::{self, ElementOptions};

    fn keyboard() -> Keyboard {
        key_geometry::layout(
            &layouts::element("alphabet", Mode::Text, &ElementOptions::default()),
            1000.0,
            400.0,
            &Paddings::default(),
        )
    }

    fn key(keyboard: &Keyboard, id: &str) -> Key {
        key_geometry::key_by_id(keyboard, id).unwrap().clone()
    }

    fn types(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .map(|event| match event {
                Event::Press(key) => format!("press:{}", key.id),
                Event::Commit { key, .. } => format!("commit:{}", key.id),
                Event::Release { key, .. } => format!("release:{}", key.id),
                Event::LongPress(key) => format!("longPress:{}", key.id),
                Event::Cancel(key) => format!("cancel:{}", key.id),
                Event::FinishSliding => "finishSliding".to_string(),
            })
            .collect()
    }

    fn at(keyboard: &Keyboard, id: &str) -> (f64, f64) {
        let k = key(keyboard, id);
        (k.x + k.width / 2.0, k.y + k.height / 2.0)
    }

    fn tracker() -> Tracker {
        pointer::create(Options {
            hysteresis_px: 8.0,
            ..Options::default()
        })
    }

    #[test]
    fn tap() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let p = at(&keyboard, "a");
        assert_eq!(
            types(&pointer::down(
                &mut tracker,
                Some(&key(&keyboard, "a")),
                p.0,
                p.1,
                0.0
            )),
            ["press:a"]
        );
        assert_eq!(
            types(&pointer::up(&mut tracker, p.0, p.1, 80.0)),
            ["commit:a", "release:a"]
        );
    }

    #[test]
    fn small_move_stays_on_key() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let p = at(&keyboard, "a");
        let a = key(&keyboard, "a");
        pointer::down(&mut tracker, Some(&a), p.0, p.1, 0.0);
        // Within the hysteresis beyond the key's edge.
        assert_eq!(
            pointer::move_to(&mut tracker, &keyboard, a.x + a.width + 5.0, p.1, 30.0).len(),
            0
        );
        assert_eq!(
            types(&pointer::up(&mut tracker, p.0, p.1, 80.0)),
            ["commit:a", "release:a"]
        );
    }

    #[test]
    fn slide_off_a_letter_types_nothing() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let a = at(&keyboard, "a");
        let s = at(&keyboard, "s");
        pointer::down(&mut tracker, Some(&key(&keyboard, "a")), a.0, a.1, 0.0);
        assert_eq!(
            types(&pointer::move_to(&mut tracker, &keyboard, s.0, s.1, 40.0)),
            ["release:a", "cancel:a"]
        );
        assert_eq!(pointer::up(&mut tracker, s.0, s.1, 80.0).len(), 0);
    }

    #[test]
    fn slide_from_modifier_types_key_under_finger() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let shift = at(&keyboard, "shift");
        let z = at(&keyboard, "z");
        pointer::down(
            &mut tracker,
            Some(&key(&keyboard, "shift")),
            shift.0,
            shift.1,
            0.0,
        );
        assert_eq!(
            types(&pointer::move_to(&mut tracker, &keyboard, z.0, z.1, 40.0)),
            ["release:shift", "press:z"]
        );
        assert_eq!(
            types(&pointer::up(&mut tracker, z.0, z.1, 80.0)),
            ["commit:z", "release:z", "finishSliding"]
        );
    }

    #[test]
    fn long_press() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let a = at(&keyboard, "a");
        pointer::down(&mut tracker, Some(&key(&keyboard, "a")), a.0, a.1, 0.0);
        assert_eq!(
            pointer::tick(&mut tracker, pointer::LONG_PRESS_MS - 10.0).len(),
            0
        );
        assert_eq!(
            types(&pointer::tick(&mut tracker, pointer::LONG_PRESS_MS)),
            ["longPress:a"]
        );
        assert_eq!(
            pointer::tick(&mut tracker, pointer::LONG_PRESS_MS + 100.0).len(),
            0
        );
        pointer::hand_over_to_more_keys(&mut tracker);
        assert_eq!(pointer::up(&mut tracker, a.0, a.1, 600.0).len(), 0);
        // No more keys, no long press: d types on release however long it was held.
        let mut plain = self::tracker();
        let d = at(&keyboard, "d");
        pointer::down(&mut plain, Some(&key(&keyboard, "d")), d.0, d.1, 0.0);
        assert_eq!(pointer::tick(&mut plain, 2000.0).len(), 0);
        assert_eq!(
            types(&pointer::up(&mut plain, d.0, d.1, 2100.0)),
            ["commit:d", "release:d"]
        );
        // The space bar's long press would do nothing here: it types.
        let mut space = self::tracker();
        let sp = at(&keyboard, "space");
        pointer::down(&mut space, Some(&key(&keyboard, "space")), sp.0, sp.1, 0.0);
        assert_eq!(pointer::tick(&mut space, 1000.0).len(), 0);
        assert_eq!(
            types(&pointer::up(&mut space, sp.0, sp.1, 1100.0)),
            ["commit:space", "release:space"]
        );
    }

    #[test]
    fn shift_long_press_timeout() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let p = at(&keyboard, "shift");
        pointer::down(&mut tracker, Some(&key(&keyboard, "shift")), p.0, p.1, 0.0);
        assert_eq!(pointer::tick(&mut tracker, 1000.0).len(), 0);
        assert_eq!(
            types(&pointer::tick(
                &mut tracker,
                pointer::LONG_PRESS_SHIFT_LOCK_MS
            )),
            ["longPress:shift"]
        );
        assert_eq!(
            types(&pointer::up(&mut tracker, p.0, p.1, 1300.0)),
            ["release:shift"]
        );
    }

    #[test]
    fn delete_repeats() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let p = at(&keyboard, "delete");
        assert_eq!(
            types(&pointer::down(
                &mut tracker,
                Some(&key(&keyboard, "delete")),
                p.0,
                p.1,
                0.0
            )),
            ["press:delete", "commit:delete"]
        );
        assert_eq!(pointer::tick(&mut tracker, 399.0).len(), 0);
        assert_eq!(
            types(&pointer::tick(&mut tracker, 400.0)),
            ["commit:delete"]
        );
        assert_eq!(
            types(&pointer::tick(&mut tracker, 500.0)),
            ["commit:delete", "commit:delete"]
        );
        assert_eq!(
            types(&pointer::up(&mut tracker, p.0, p.1, 520.0)),
            ["release:delete"]
        );
    }

    #[test]
    fn cancel() {
        let keyboard = keyboard();
        let mut tracker = tracker();
        let p = at(&keyboard, "a");
        pointer::down(&mut tracker, Some(&key(&keyboard, "a")), p.0, p.1, 0.0);
        assert_eq!(types(&pointer::cancel(&mut tracker)), ["cancel:a"]);
        assert_eq!(pointer::up(&mut tracker, p.0, p.1, 50.0).len(), 0);
    }
}
