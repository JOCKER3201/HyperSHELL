// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/desktopKeys.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: a state is the `State` struct (Copy: "never changed in place" holds by value) with the modifiers' `Sticky`
// states behind `Modifier` (the JS object's keys "shift", "ctrl", "alt", "super", "fn" are `Modifier::code`); `to_json`
// writes the JS object as the keyboard's IPC state reports it.
//
// The tests are tst_keyboard_desktop's `modifiersLatchAndLock`, `capsLockAndLetters` and the `chords` cases of this
// file (tests/qml/tst_keyboard_desktop.qml).
//
// Owner (fleet 3): p4-keyboard-desktop (docs/SHELL-P4.md).

// The desktop keyboard's modifiers, as Onboard's latching and locking keys behave by default: a tap latches a
// modifier, which then holds for the next key only; a tap on the latched modifier locks it, and a third tap releases
// it (Onboard cycles through latched, locked and off). Caps Lock is a locking key: a tap turns it on, the next off.
// Fn is the layer key of the F keys and behaves as a modifier. States are plain objects, never changed in place: every
// function returns a new one.

use serde_json::{Map, Value};

/// A modifier of the desktop keyboard (`MODIFIERS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Modifier {
    Shift,
    Ctrl,
    Alt,
    Super,
    Fn,
}

impl Modifier {
    /// `MODIFIERS`, in their order.
    pub const ALL: [Modifier; 5] = [
        Modifier::Shift,
        Modifier::Ctrl,
        Modifier::Alt,
        Modifier::Super,
        Modifier::Fn,
    ];

    /// The key code (and the state's member name): "shift", "ctrl", "alt", "super", "fn".
    pub fn code(self) -> &'static str {
        match self {
            Modifier::Shift => "shift",
            Modifier::Ctrl => "ctrl",
            Modifier::Alt => "alt",
            Modifier::Super => "super",
            Modifier::Fn => "fn",
        }
    }

    /// The modifier of a key code.
    pub fn from_code(code: &str) -> Option<Modifier> {
        Modifier::ALL
            .into_iter()
            .find(|modifier| modifier.code() == code)
    }

    /// `RUNTIME_NAMES`: the virtual keyboard's name of the modifier ("Shift", "Control", "Alt", "Super"); Fn has none.
    pub fn runtime_name(self) -> Option<&'static str> {
        match self {
            Modifier::Shift => Some("Shift"),
            Modifier::Ctrl => Some("Control"),
            Modifier::Alt => Some("Alt"),
            Modifier::Super => Some("Super"),
            Modifier::Fn => None,
        }
    }

    fn index(self) -> usize {
        match self {
            Modifier::Shift => 0,
            Modifier::Ctrl => 1,
            Modifier::Alt => 2,
            Modifier::Super => 3,
            Modifier::Fn => 4,
        }
    }
}

/// `MODIFIERS`.
pub const MODIFIERS: [&str; 5] = ["shift", "ctrl", "alt", "super", "fn"];
/// `RUNTIME_NAMES`: the modifiers a chord holds, by the runtime's names (VirtualKeyboard.modifierNames()).
pub const RUNTIME_NAMES: [(&str, &str); 4] = [
    ("shift", "Shift"),
    ("ctrl", "Control"),
    ("alt", "Alt"),
    ("super", "Super"),
];

/// A modifier's state: "off", "latched" or "locked".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sticky {
    #[default]
    Off,
    Latched,
    Locked,
}

impl Sticky {
    /// "off", "latched" or "locked".
    pub fn as_str(self) -> &'static str {
        match self {
            Sticky::Off => "off",
            Sticky::Latched => "latched",
            Sticky::Locked => "locked",
        }
    }
}

/// The modifiers' states and Caps Lock (`{ shift, ctrl, alt, super, fn, caps }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct State {
    modifiers: [Sticky; 5],
    /// Caps Lock.
    pub caps: bool,
}

impl State {
    /// A modifier's state (`state[modifier]`).
    pub fn get(&self, modifier: Modifier) -> Sticky {
        self.modifiers[modifier.index()]
    }

    /// The state with one modifier set (tests' `Object.assign(create(), { shift: "latched" })`).
    pub fn with(mut self, modifier: Modifier, sticky: Sticky) -> State {
        self.modifiers[modifier.index()] = sticky;
        self
    }

    /// The state with Caps Lock set.
    pub fn with_caps(mut self, caps: bool) -> State {
        self.caps = caps;
        self
    }

    /// The JS object, members in `create()`'s order: `{"shift":"off","ctrl":"off","alt":"off","super":"off",
    /// "fn":"off","caps":false}`.
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        for modifier in Modifier::ALL {
            object.insert(
                modifier.code().to_owned(),
                Value::String(self.get(modifier).as_str().to_owned()),
            );
        }
        object.insert("caps".to_owned(), Value::Bool(self.caps));
        Value::Object(object)
    }
}

pub fn create() -> State {
    State::default()
}

pub fn is_modifier(code: &str) -> bool {
    Modifier::from_code(code).is_some()
}

pub fn active(state: &State, modifier: Modifier) -> bool {
    state.get(modifier) != Sticky::Off
}

// A tap on a modifier: off, latched, locked, off again.
pub fn tap_modifier(state: &State, modifier: Modifier) -> State {
    let next = match state.get(modifier) {
        Sticky::Off => Sticky::Latched,
        Sticky::Latched => Sticky::Locked,
        Sticky::Locked => Sticky::Off,
    };
    state.with(modifier, next)
}

pub fn tap_caps(state: &State) -> State {
    state.with_caps(!state.caps)
}

// After a key that is not a modifier: the latched modifiers let go, the locked ones stay.
pub fn after_key(state: &State) -> State {
    let mut next = *state;
    for modifier in Modifier::ALL {
        if next.get(modifier) == Sticky::Latched {
            next = next.with(modifier, Sticky::Off);
        }
    }
    next
}

// Letters in capitals: Shift or Caps Lock, not both (Shift with Caps Lock types small letters, as on a PC).
pub fn letters_upper(state: &State) -> bool {
    active(state, Modifier::Shift) != state.caps
}

// Whether a key goes as a chord: Control, Alt or Super held.
pub fn chording(state: &State) -> bool {
    active(state, Modifier::Ctrl) || active(state, Modifier::Alt) || active(state, Modifier::Super)
}

// The modifiers held for a key, by the runtime's names, in a fixed order: Shift, Control, Alt, Super.
pub fn held_modifiers(state: &State) -> Vec<&'static str> {
    [
        Modifier::Shift,
        Modifier::Ctrl,
        Modifier::Alt,
        Modifier::Super,
    ]
    .into_iter()
    .filter(|modifier| active(state, *modifier))
    .filter_map(Modifier::runtime_name)
    .collect()
}

#[cfg(test)]
mod tests {
    // tests/qml/tst_keyboard_desktop.qml: the tests that read desktopKeys.js.
    use super::{
        MODIFIERS, Modifier, RUNTIME_NAMES, Sticky, after_key, chording, create, held_modifiers,
        is_modifier, letters_upper, tap_caps, tap_modifier,
    };

    // Onboard's latching and locking keys: latched, locked, off; a latched modifier holds for one key.
    #[test]
    fn modifiers_latch_and_lock() {
        let mut state = create();
        state = tap_modifier(&state, Modifier::Ctrl);
        assert_eq!(state.get(Modifier::Ctrl), Sticky::Latched);
        state = tap_modifier(&state, Modifier::Ctrl);
        assert_eq!(state.get(Modifier::Ctrl), Sticky::Locked);
        state = tap_modifier(&state, Modifier::Ctrl);
        assert_eq!(state.get(Modifier::Ctrl), Sticky::Off);
        let created = create();
        let _ = tap_modifier(&created, Modifier::Shift);
        assert_eq!(
            created.get(Modifier::Shift),
            Sticky::Off,
            "states are never changed in place"
        );

        state = tap_modifier(&tap_modifier(&create(), Modifier::Shift), Modifier::Alt);
        state = tap_modifier(&tap_modifier(&state, Modifier::Super), Modifier::Super);
        assert_eq!(state.get(Modifier::Super), Sticky::Locked);
        state = after_key(&state);
        assert_eq!(state.get(Modifier::Shift), Sticky::Off);
        assert_eq!(state.get(Modifier::Alt), Sticky::Off);
        assert_eq!(
            state.get(Modifier::Super),
            Sticky::Locked,
            "a locked modifier stays"
        );
    }

    #[test]
    fn caps_lock_and_letters() {
        let mut state = tap_caps(&create());
        assert!(state.caps);
        assert!(letters_upper(&state));
        state = tap_modifier(&state, Modifier::Shift);
        assert!(!letters_upper(&state));
        assert!(state.caps, "a key leaves Caps Lock on");
        assert!(!tap_caps(&state).caps);
    }

    // test_chords: the cases of desktopKeys.js (the `chordText` cases are desktop_layout.rs's).
    #[test]
    fn chords() {
        assert!(
            !chording(&create().with(Modifier::Shift, Sticky::Latched)),
            "Shift alone types text"
        );
        assert!(chording(&create().with(Modifier::Ctrl, Sticky::Latched)));
        assert!(chording(&create().with(Modifier::Super, Sticky::Locked)));
        let state = create()
            .with(Modifier::Alt, Sticky::Latched)
            .with(Modifier::Shift, Sticky::Locked)
            .with(Modifier::Ctrl, Sticky::Latched)
            .with(Modifier::Fn, Sticky::Latched);
        assert_eq!(held_modifiers(&state), ["Shift", "Control", "Alt"]);
        assert!(held_modifiers(&create()).is_empty());
    }

    // Beyond the QML's tests, from desktopKeys.js's code: the codes, the runtime's names and the state's JSON.
    #[test]
    fn codes_names_and_json() {
        for (modifier, code) in Modifier::ALL.into_iter().zip(MODIFIERS) {
            assert_eq!(modifier.code(), code);
            assert_eq!(Modifier::from_code(code), Some(modifier));
            assert!(is_modifier(code));
            let runtime = RUNTIME_NAMES
                .iter()
                .find(|(name, _)| *name == code)
                .map(|(_, runtime)| *runtime);
            assert_eq!(modifier.runtime_name(), runtime);
        }
        assert!(!is_modifier("capslock"));
        assert!(!is_modifier("a"));
        assert_eq!(
            serde_json::to_string(&create().to_json()).unwrap(),
            r#"{"shift":"off","ctrl":"off","alt":"off","super":"off","fn":"off","caps":false}"#
        );
        let state = tap_caps(&tap_modifier(
            &tap_modifier(&create(), Modifier::Fn),
            Modifier::Fn,
        ));
        assert_eq!(
            serde_json::to_string(&state.to_json()).unwrap(),
            r#"{"shift":"off","ctrl":"off","alt":"off","super":"off","fn":"locked","caps":true}"#
        );
        // A key after Caps Lock leaves it on.
        assert!(after_key(&state).caps);
    }
}
