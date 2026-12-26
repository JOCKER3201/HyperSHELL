// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/desktopLayout.js
// See LICENSES/Apache-2.0.txt.
//
// The layout is modelled on the look and behaviour of Onboard's Compact layout (onboard-osk/onboard, under the GNU
// GPL), as the QML file says: none of Onboard's code, layout files, themes or icons is used, in the QML file or here.
//
// PORT: every key is a `layouts::KeySpec` (`width` a `Width::Percent`); `element` returns `layouts::ElementData`
// (`name`, `rows`, `key_width_percent`); its options are `ElementOptions`; the JS objects of names (NAMED_KEYS, LABELS,
// ICONS, SHIFTED_SYMBOLS, FN_KEYS) are tables of pairs with lookup functions. The modifiers' style "stickyLocked" is
// `layouts::Style::StickyLocked`.
//
// The private key builders `textKey`, `functionKey`, `stickyStyle`, `modifierKey`, `letterKey`, `symbolKey` and
// `navigationKey` are `text_key`, `function_key`, `sticky_style`, `modifier_key`, `letter_key`, `symbol_key` and
// `navigation_key`; `functionKey`'s `extra` (an object assigned over the key) is the caller changing the returned spec.
// The tests are tst_keyboard_desktop's that read this file (tests/qml/tst_keyboard_desktop.qml).
//
// Owner (fleet 3): p4-keyboard-desktop (docs/SHELL-P4.md).

// The desktop keyboard for screens of 10 inches and more (keyboardSize.js style), modelled on the look and behaviour
// of Onboard's Compact layout: a PC keyboard's five rows with the arrows in the bottom row, and a column on the right
// with the keyboard's own keys (Escape, Delete, Fn, docked or floating, hide). Every key is a layouts.js spec, its
// width in percent of the keyboard's width; the codes beyond text are named below (NAMED_KEYS, the modifiers of
// desktopKeys.js, "capslock", "dock" and "hide"). Letters keep LatinIME's Polish more keys on a long press, as Onboard
// opens a popup of alternatives there.

use super::desktop_keys::{self, Modifier, State, Sticky};
use super::layouts::{self, ElementData, Flags, KeySpec, Style, Width};

// The rows' width in key units: 15 for the keyboard, COLUMN_UNITS for the column on the right.
pub const KEYBOARD_UNITS: f64 = 15.0;
pub const COLUMN_UNITS: f64 = 1.25;
pub const UNITS: f64 = KEYBOARD_UNITS + COLUMN_UNITS;
pub const ROWS: usize = 5;

// The named keys a code types (a virtual keyboard key name, as the runtime's VirtualKeyboard knows them).
pub const NAMED_KEYS: [(&str, &str); 27] = [
    ("tab", "Tab"),
    ("enter", "Return"),
    ("delete", "BackSpace"),
    ("deleteForward", "Delete"),
    ("escape", "Escape"),
    ("space", "space"),
    ("left", "Left"),
    ("right", "Right"),
    ("up", "Up"),
    ("down", "Down"),
    ("home", "Home"),
    ("end", "End"),
    ("pageUp", "Page_Up"),
    ("pageDown", "Page_Down"),
    ("insert", "Insert"),
    ("f1", "F1"),
    ("f2", "F2"),
    ("f3", "F3"),
    ("f4", "F4"),
    ("f5", "F5"),
    ("f6", "F6"),
    ("f7", "F7"),
    ("f8", "F8"),
    ("f9", "F9"),
    ("f10", "F10"),
    ("f11", "F11"),
    ("f12", "F12"),
];

// The number row and the symbols at the ends of the letter rows, unshifted and with Shift (a US keyboard's).
pub const NUMBER_ROW: [&str; 13] = [
    "`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=",
];
pub const NUMBER_ROW_SHIFTED: [&str; 13] = [
    "~", "!", "@", "#", "$", "%", "^", "&", "*", "(", ")", "_", "+",
];
pub const SHIFTED_SYMBOLS: [(&str, &str); 8] = [
    ("[", "{"),
    ("]", "}"),
    ("\\", "|"),
    (";", ":"),
    ("'", "\""),
    (",", "<"),
    (".", ">"),
    ("/", "?"),
];
// The Fn layer's F keys on the number row, from 1 to =.
pub const FN_ROW: [&str; 12] = [
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
];
// The Fn layer's keys on the arrows and on Backspace.
pub const FN_KEYS: [(&str, &str); 5] = [
    ("left", "home"),
    ("right", "end"),
    ("up", "pageUp"),
    ("down", "pageDown"),
    ("delete", "deleteForward"),
];

pub const LABELS: [(&str, &str); 11] = [
    ("escape", "Esc"),
    ("deleteForward", "Del"),
    ("home", "Home"),
    ("end", "End"),
    ("pageUp", "PgUp"),
    ("pageDown", "PgDn"),
    ("insert", "Ins"),
    ("ctrl", "Ctrl"),
    ("alt", "Alt"),
    ("super", "Super"),
    ("fn", "Fn"),
];
pub const ICONS: [(&str, &str); 10] = [
    ("tab", "keyboard_tab"),
    ("enter", "keyboard_return"),
    ("delete", "backspace"),
    ("capslock", "keyboard_capslock"),
    ("shift", "shift"),
    ("left", "keyboard_arrow_left"),
    ("right", "keyboard_arrow_right"),
    ("up", "keyboard_arrow_up"),
    ("down", "keyboard_arrow_down"),
    ("hide", "keyboard_hide"),
];
// Keys that repeat while held.
pub const REPEATABLE: [&str; 8] = [
    "delete",
    "deleteForward",
    "left",
    "right",
    "up",
    "down",
    "pageUp",
    "pageDown",
];

/// The value of `key` in a table of pairs (a JS object's member).
fn lookup(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

pub fn percent(units: f64) -> f64 {
    units / UNITS * 100.0
}

// Whether a code types text: one character.
pub fn is_text(code: &str) -> bool {
    code.chars().count() == 1
}

// Whether a code is one of the named keys.
pub fn is_named(code: &str) -> bool {
    named_key(code).is_some()
}

/// `NAMED_KEYS[code]`: the virtual keyboard's key name of a code.
pub fn named_key(code: &str) -> Option<&'static str> {
    lookup(&NAMED_KEYS, code)
}

/// `element`'s options: `{ docked }`: the dock key's icon makes a docked keyboard float, a floating one dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ElementOptions {
    pub docked: bool,
}

fn text_key(id: &str, label: &str, units: f64, more_keys: &[&str]) -> KeySpec {
    KeySpec {
        id: id.to_owned(),
        label: label.to_owned(),
        code: label.to_owned(),
        icon: None,
        icon_filled: false,
        hint: String::new(),
        popup_hint: None,
        more_keys: layouts::parse_more_keys(more_keys),
        width: Width::Percent(percent(units)),
        x: None,
        style: Style::Normal,
        flags: Flags::default(),
        long_press_code: None,
        spacer: false,
        large: false,
    }
}

/// Whether a code is an F key's (`/^f\d+$/`).
fn is_f_key(code: &str) -> bool {
    code.strip_prefix('f')
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

// A key that does something other than typing text: its label or icon from LABELS and ICONS, a style, and the code.
fn function_key(id: &str, code: &str, units: f64) -> KeySpec {
    let label = match lookup(&LABELS, code) {
        Some(label) => label.to_owned(),
        None if is_f_key(code) => code.to_uppercase(),
        None => String::new(),
    };
    KeySpec {
        id: id.to_owned(),
        label,
        code: code.to_owned(),
        icon: lookup(&ICONS, code).map(str::to_owned),
        icon_filled: false,
        hint: String::new(),
        popup_hint: None,
        more_keys: layouts::parse_more_keys(&[]),
        width: Width::Percent(percent(units)),
        x: None,
        style: Style::Functional,
        flags: Flags {
            no_preview: true,
            repeatable: REPEATABLE.contains(&code),
            ..Flags::default()
        },
        long_press_code: None,
        spacer: false,
        large: false,
    }
}

// A modifier's style by its state: off, latched (Onboard's latched key) or locked.
fn sticky_style(modifier_state: Sticky) -> Style {
    match modifier_state {
        Sticky::Locked => Style::StickyLocked,
        Sticky::Latched => Style::StickyOn,
        Sticky::Off => Style::StickyOff,
    }
}

fn modifier_key(id: &str, modifier: Modifier, units: f64, state: &State) -> KeySpec {
    KeySpec {
        style: sticky_style(state.get(modifier)),
        ..function_key(id, modifier.code(), units)
    }
}

// A letter with Polish more keys, in the case the state gives.
fn letter_key(letter: &str, state: &State) -> KeySpec {
    let upper = desktop_keys::letters_upper(state);
    let more: Vec<String> = layouts::more_keys_pl(letter)
        .unwrap_or(&[])
        .iter()
        .map(|text| {
            if upper {
                layouts::upper(text)
            } else {
                (*text).to_owned()
            }
        })
        .collect();
    let more: Vec<&str> = more.iter().map(String::as_str).collect();
    let label = if upper {
        layouts::upper(letter)
    } else {
        letter.to_owned()
    };
    text_key(letter, &label, 1.0, &more)
}

// A symbol key: its unshifted character as the id, the shifted one while Shift is on.
fn symbol_key(base: &str, shifted: &str, units: f64, state: &State) -> KeySpec {
    let label = if desktop_keys::active(state, Modifier::Shift) {
        shifted
    } else {
        base
    };
    text_key(base, label, units, &[])
}

// A key of the arrows or Backspace, which the Fn layer turns into another named key.
fn navigation_key(id: &str, code: &str, units: f64, state: &State) -> KeySpec {
    let fn_layer = desktop_keys::active(state, Modifier::Fn);
    let code = if fn_layer {
        lookup(&FN_KEYS, code).unwrap_or(code)
    } else {
        code
    };
    function_key(id, code, units)
}

// The rows for a state (desktopKeys.js) and options ({ docked: the dock key's icon makes a docked keyboard float, a
// floating one dock }): { name, rows, keyWidthPercent }.
pub fn element(state: &State, options: &ElementOptions) -> ElementData {
    let fn_layer = desktop_keys::active(state, Modifier::Fn);
    let shift = desktop_keys::active(state, Modifier::Shift);
    let letters = |text: &str| -> Vec<KeySpec> {
        text.chars()
            .map(|letter| letter_key(letter.encode_utf8(&mut [0; 4]), state))
            .collect()
    };

    let mut number_row = Vec::with_capacity(NUMBER_ROW.len() + 2);
    for i in 0..NUMBER_ROW.len() {
        if fn_layer && i > 0 {
            number_row.push(function_key(NUMBER_ROW[i], FN_ROW[i - 1], 1.0));
        } else {
            let label = if shift {
                NUMBER_ROW_SHIFTED[i]
            } else {
                NUMBER_ROW[i]
            };
            number_row.push(text_key(NUMBER_ROW[i], label, 1.0, &[]));
        }
    }

    let symbol = |base: &str, units: f64| -> KeySpec {
        let shifted = lookup(&SHIFTED_SYMBOLS, base).unwrap_or(base);
        symbol_key(base, shifted, units, state)
    };
    let caps_style = if state.caps {
        Style::StickyLocked
    } else {
        Style::StickyOff
    };

    let mut row0 = number_row;
    row0.push(navigation_key("delete", "delete", 2.0, state));
    row0.push(function_key("escape", "escape", COLUMN_UNITS));

    let mut row1 = vec![function_key("tab", "tab", 1.5)];
    row1.extend(letters("qwertyuiop"));
    row1.extend([
        symbol("[", 1.0),
        symbol("]", 1.0),
        symbol("\\", 1.5),
        function_key("deleteForward", "deleteForward", COLUMN_UNITS),
    ]);

    let mut row2 = vec![KeySpec {
        style: caps_style,
        ..function_key("capslock", "capslock", 1.75)
    }];
    row2.extend(letters("asdfghjkl"));
    row2.extend([
        symbol(";", 1.0),
        symbol("'", 1.0),
        KeySpec {
            style: Style::Action,
            ..function_key("enter", "enter", 2.25)
        },
        modifier_key("fn", Modifier::Fn, COLUMN_UNITS, state),
    ]);

    let mut row3 = vec![modifier_key("shift", Modifier::Shift, 2.25, state)];
    row3.extend(letters("zxcvbnm"));
    row3.extend([
        symbol(",", 1.0),
        symbol(".", 1.0),
        symbol("/", 1.0),
        modifier_key("shiftRight", Modifier::Shift, 2.75, state),
        KeySpec {
            icon: Some(
                if options.docked {
                    "picture_in_picture"
                } else {
                    "dock_to_bottom"
                }
                .to_owned(),
            ),
            ..function_key("dock", "dock", COLUMN_UNITS)
        },
    ]);

    let row4 = vec![
        modifier_key("ctrl", Modifier::Ctrl, 1.5, state),
        modifier_key("super", Modifier::Super, 1.25, state),
        modifier_key("alt", Modifier::Alt, 1.25, state),
        KeySpec {
            code: "space".to_owned(),
            label: String::new(),
            flags: Flags {
                no_preview: true,
                ..Flags::default()
            },
            ..text_key("space", " ", 6.0, &[])
        },
        modifier_key("ctrlRight", Modifier::Ctrl, 1.0, state),
        navigation_key("left", "left", 1.0, state),
        navigation_key("right", "right", 1.0, state),
        navigation_key("up", "up", 1.0, state),
        navigation_key("down", "down", 1.0, state),
        function_key("hide", "hide", COLUMN_UNITS),
    ];

    let name = if fn_layer {
        "desktopFn"
    } else if shift {
        "desktopShifted"
    } else if state.caps {
        "desktopCaps"
    } else {
        "desktop"
    };
    ElementData {
        name: name.to_owned(),
        rows: vec![row0, row1, row2, row3, row4],
        key_width_percent: percent(1.0),
    }
}

// The text a key types with the state (its label), or the named key it presses; for a chord with Control, Alt or
// Super, a letter in the case Shift alone gives (Caps Lock does not change a shortcut).
pub fn chord_text(spec: &KeySpec, state: &State) -> String {
    let text = spec.code.as_str();
    if !is_text(text) {
        return text.to_owned();
    }
    let lower = text.to_lowercase();
    if lower != text.to_uppercase() {
        return if desktop_keys::active(state, Modifier::Shift) {
            layouts::upper(&lower)
        } else {
            lower
        };
    }
    text.to_owned()
}

#[cfg(test)]
mod tests {
    // tests/qml/tst_keyboard_desktop.qml: the tests that read desktopLayout.js.
    use super::{ElementOptions, ROWS, chord_text, element, is_named, is_text, named_key};
    use crate::keyboard::desktop_keys::{Modifier, State, Sticky, create};
    use crate::keyboard::layouts::{ElementData, KeySpec, Style, Width};
    use crate::test_util::assert_fuzzy;

    fn key<'a>(element: &'a ElementData, id: &str) -> Option<&'a KeySpec> {
        element.rows.iter().flatten().find(|spec| spec.id == id)
    }

    fn spec<'a>(element: &'a ElementData, id: &str) -> &'a KeySpec {
        key(element, id).unwrap_or_else(|| panic!("no key {id}"))
    }

    fn width(spec: &KeySpec) -> f64 {
        match spec.width {
            Width::Percent(percent) => percent,
            Width::FillRight => panic!("{} fills the row", spec.id),
        }
    }

    fn with(modifier: Modifier, sticky: Sticky) -> State {
        create().with(modifier, sticky)
    }

    fn opts() -> ElementOptions {
        ElementOptions::default()
    }

    #[test]
    fn rows_fill_the_width() {
        let states = [
            create(),
            with(Modifier::Shift, Sticky::Latched),
            create().with_caps(true),
            with(Modifier::Fn, Sticky::Locked),
        ];
        for state in states {
            let element = element(&state, &ElementOptions { docked: true });
            assert_eq!(element.rows.len(), ROWS);
            for (r, row) in element.rows.iter().enumerate() {
                let total: f64 = row.iter().map(width).sum();
                assert!(
                    (total - 100.0).abs() <= 1e-9,
                    "{} row {r}: {total}",
                    element.name
                );
            }
        }
    }

    #[test]
    fn a_pc_keyboards_keys() {
        let element = element(&create(), &opts());
        for id in [
            "escape",
            "tab",
            "capslock",
            "shift",
            "shiftRight",
            "ctrl",
            "ctrlRight",
            "super",
            "alt",
            "space",
            "enter",
            "delete",
            "deleteForward",
            "left",
            "right",
            "up",
            "down",
            "fn",
            "dock",
            "hide",
            "`",
            "1",
            "0",
            "-",
            "=",
            "[",
            "]",
            "\\",
            ";",
            "'",
            ",",
            ".",
            "/",
        ] {
            assert!(key(&element, id).is_some(), "{id}");
        }
        for letter in 'a'..='z' {
            assert!(key(&element, &letter.to_string()).is_some(), "{letter}");
        }
        // The column on the right, top to bottom: Escape, Delete, Fn, dock, hide.
        let column: Vec<&str> = element
            .rows
            .iter()
            .map(|row| row.last().unwrap().id.as_str())
            .collect();
        assert_eq!(column, ["escape", "deleteForward", "fn", "dock", "hide"]);
        // The arrows in the bottom row, as on Onboard: left, right, up, down.
        let arrows: Vec<&str> = element.rows[4][5..9]
            .iter()
            .map(|spec| spec.id.as_str())
            .collect();
        assert_eq!(arrows, ["left", "right", "up", "down"]);
        assert_eq!(spec(&element, "enter").style, Style::Action);
    }

    #[test]
    fn shift_and_caps_lock() {
        let base = element(&create(), &opts());
        assert_eq!(spec(&base, "a").code, "a");
        assert_eq!(spec(&base, "1").code, "1");
        let shifted = element(&with(Modifier::Shift, Sticky::Latched), &opts());
        assert_eq!(spec(&shifted, "a").code, "A");
        assert_eq!(spec(&shifted, "1").code, "!");
        assert_eq!(spec(&shifted, "/").code, "?");
        assert_eq!(spec(&shifted, "shift").style, Style::StickyOn);
        assert_eq!(spec(&shifted, "shiftRight").style, Style::StickyOn);
        let caps = element(&create().with_caps(true), &opts());
        assert_eq!(spec(&caps, "a").code, "A");
        assert_eq!(spec(&caps, "1").code, "1", "Caps Lock leaves the digits");
        assert_eq!(spec(&caps, "capslock").style, Style::StickyLocked);
        let both = element(
            &with(Modifier::Shift, Sticky::Locked).with_caps(true),
            &opts(),
        );
        assert_eq!(
            spec(&both, "a").code,
            "a",
            "Shift with Caps Lock types small letters"
        );
        assert_eq!(spec(&both, "1").code, "!");
        assert_eq!(spec(&both, "shift").style, Style::StickyLocked);
    }

    #[test]
    fn fn_layer() {
        let fn_element = element(&with(Modifier::Fn, Sticky::Latched), &opts());
        assert_eq!(fn_element.name, "desktopFn");
        let number_row: Vec<&str> = fn_element.rows[0][1..13]
            .iter()
            .map(|spec| spec.code.as_str())
            .collect();
        assert_eq!(
            number_row,
            [
                "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"
            ]
        );
        assert_eq!(fn_element.rows[0][1].label, "F1");
        assert_eq!(spec(&fn_element, "left").code, "home");
        assert_eq!(spec(&fn_element, "right").code, "end");
        assert_eq!(spec(&fn_element, "up").code, "pageUp");
        assert_eq!(spec(&fn_element, "down").code, "pageDown");
        assert_eq!(spec(&fn_element, "delete").code, "deleteForward");
        assert_eq!(spec(&fn_element, "fn").style, Style::StickyOn);
        for code in ["f1", "f12", "home", "pageDown", "deleteForward"] {
            assert!(is_named(code), "{code}");
        }
    }

    #[test]
    fn dock_key_shows_what_it_does() {
        let docked = element(&create(), &ElementOptions { docked: true });
        assert_eq!(
            spec(&docked, "dock").icon.as_deref(),
            Some("picture_in_picture")
        );
        let floating = element(&create(), &ElementOptions { docked: false });
        assert_eq!(
            spec(&floating, "dock").icon.as_deref(),
            Some("dock_to_bottom")
        );
    }

    #[test]
    fn polish_letters_on_long_press() {
        let base = element(&create(), &opts());
        assert_eq!(spec(&base, "a").more_keys.keys[0].code, "ą");
        let z: Vec<&str> = spec(&base, "z").more_keys.keys[..2]
            .iter()
            .map(|more| more.code.as_str())
            .collect();
        assert_eq!(z, ["ż", "ź"]);
        let caps = element(&create().with_caps(true), &opts());
        assert_eq!(spec(&caps, "a").more_keys.keys[0].code, "Ą");
        assert_eq!(spec(&base, "q").more_keys.keys.len(), 0);
    }

    #[test]
    fn text_and_named_keys() {
        assert!(is_text("a"));
        assert!(is_text("ą"));
        assert!(!is_text("tab"));
        assert!(!is_text("space"));
        assert_eq!(named_key("enter"), Some("Return"));
        assert_eq!(named_key("delete"), Some("BackSpace"));
        assert_eq!(named_key("pageUp"), Some("Page_Up"));
        assert_eq!(named_key("f5"), Some("F5"));
        let base = element(&create(), &opts());
        assert!(spec(&base, "delete").flags.repeatable);
        assert!(spec(&base, "left").flags.repeatable);
        assert!(!spec(&base, "enter").flags.repeatable);
    }

    // test_chords: the `chordText` cases.
    #[test]
    fn chords_chord_text() {
        let code = |code: &str| KeySpec {
            code: code.to_owned(),
            ..element(&create(), &opts()).rows[0][0].clone()
        };
        // The letter of a shortcut: the case Shift gives, whatever Caps Lock says.
        assert_eq!(
            chord_text(
                &code("C"),
                &with(Modifier::Ctrl, Sticky::Latched).with_caps(true)
            ),
            "c"
        );
        assert_eq!(
            chord_text(
                &code("c"),
                &with(Modifier::Ctrl, Sticky::Latched).with(Modifier::Shift, Sticky::Latched)
            ),
            "C"
        );
        assert_eq!(
            chord_text(&code("1"), &with(Modifier::Ctrl, Sticky::Latched)),
            "1"
        );
    }

    // Beyond the QML's tests, from desktopLayout.js's code: labels, icons and flags of the function keys, the space
    // key, the elements' names and the key width.
    #[test]
    fn function_keys_labels_icons_and_flags() {
        let base = element(&create(), &opts());
        assert_eq!(base.name, "desktop");
        assert_fuzzy(base.key_width_percent, 100.0 / 16.25, 1e-12);
        let escape = spec(&base, "escape");
        assert_eq!(
            (escape.label.as_str(), escape.icon.as_deref()),
            ("Esc", None)
        );
        assert_eq!(escape.style, Style::Functional);
        assert!(escape.flags.no_preview && !escape.flags.repeatable);
        let tab = spec(&base, "tab");
        assert_eq!(
            (tab.label.as_str(), tab.icon.as_deref()),
            ("", Some("keyboard_tab"))
        );
        assert_eq!(spec(&base, "ctrl").label, "Ctrl");
        assert_eq!(spec(&base, "ctrl").style, Style::StickyOff);
        assert_eq!(spec(&base, "hide").icon.as_deref(), Some("keyboard_hide"));
        assert_eq!(spec(&base, "dock").label, "");
        let space = spec(&base, "space");
        assert_eq!((space.code.as_str(), space.label.as_str()), ("space", ""));
        assert_eq!(space.style, Style::Normal);
        assert!(space.flags.no_preview);
        assert_fuzzy(width(space), 6.0 / 16.25 * 100.0, 1e-12);
        let a = spec(&base, "a");
        assert_eq!((a.style, a.flags.no_preview), (Style::Normal, false));
        assert_eq!(
            element(&with(Modifier::Shift, Sticky::Latched), &opts()).name,
            "desktopShifted"
        );
        assert_eq!(
            element(&create().with_caps(true), &opts()).name,
            "desktopCaps"
        );
        let fn_shift = with(Modifier::Fn, Sticky::Latched).with(Modifier::Shift, Sticky::Latched);
        assert_eq!(element(&fn_shift, &opts()).name, "desktopFn");
        // The Fn layer keeps the backtick key and labels the F keys.
        let fn_element = element(&with(Modifier::Fn, Sticky::Latched), &opts());
        assert_eq!(fn_element.rows[0][0].code, "`");
        assert_eq!(spec(&fn_element, "=").label, "F12");
        assert_eq!(spec(&fn_element, "left").label, "Home");
        assert_eq!(spec(&fn_element, "left").icon, None);
        assert!(
            !spec(&fn_element, "left").flags.repeatable,
            "Home does not repeat"
        );
        assert!(
            spec(&fn_element, "down").flags.repeatable,
            "Page Down repeats"
        );
    }
}
