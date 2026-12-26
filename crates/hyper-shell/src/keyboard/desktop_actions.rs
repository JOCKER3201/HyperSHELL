// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/KeyboardPanel.qml (the desktop keyboard's parts: `performDesktop`, and the desktop's branches of
//   `elementData`, `keyboard`, `previewable`, `refresh`, `reset` and the more key's commit)
// See LICENSES/Apache-2.0.txt.
//
// The desktop keyboard (style "desktop", desktopLayout.js after Onboard's Compact layout) in the panel: its modifiers
// latch and lock (desktopKeys.js), and its keys say what to do: with Control, Alt or Super held, text goes as a chord
// with the modifiers, and named keys carry every modifier held (Shift+Tab, Shift+Left); then the latched modifiers let
// go. LatinIME's pages and automatic capitals stay out of it.
//
// PORT: the panel (p4-keyboard-phone's `keyboard_panel.rs`) calls these functions where KeyboardPanel.qml branches on
// `desktop`; they are pure (state in, state and action out).
//
// Owner: p4-keyboard-desktop (docs/SHELL-P4.md).

use hyper_shell_logic::keyboard::desktop_keys::{self, Modifier, State};
use hyper_shell_logic::keyboard::desktop_layout::{self, ElementOptions, ROWS};
use hyper_shell_logic::keyboard::key_geometry::Paddings;
use hyper_shell_logic::keyboard::keyboard_size;
use hyper_shell_logic::keyboard::layouts::{ElementData, KeySpec};

use crate::keyboard::key_action::KeyAction;

/// `performDesktop(spec)`: the state after the key and what it does: a modifier taps (`tap_modifier`), Caps Lock taps
/// (`tap_caps`), "hide" and "dock" are their actions (the state unchanged); text is `Text`, or `Chord` with
/// `chord_text` while chording; "space" without chording is `Text(" ")`; a named key is `Key` with the held modifiers;
/// after text, space and named keys the latched modifiers let go (`after_key`).
pub fn perform(state: &State, spec: &KeySpec) -> (State, Option<KeyAction>) {
    let code = spec.code.as_str();
    if let Some(modifier) = Modifier::from_code(code) {
        return (desktop_keys::tap_modifier(state, modifier), None);
    }
    if code == "capslock" {
        return (desktop_keys::tap_caps(state), None);
    }
    if code == "hide" {
        return (*state, Some(KeyAction::Hide));
    }
    if code == "dock" {
        return (*state, Some(KeyAction::Dock));
    }
    let held = desktop_keys::held_modifiers(state);
    let chording = desktop_keys::chording(state);
    let action = if desktop_layout::is_text(code) {
        Some(if chording {
            KeyAction::Chord {
                text: desktop_layout::chord_text(spec, state),
                modifiers: held,
            }
        } else {
            KeyAction::Text(code.to_owned())
        })
    } else if code == "space" && !chording {
        Some(KeyAction::Text(" ".to_owned()))
    } else {
        desktop_layout::named_key(code).map(|name| KeyAction::Key {
            name: name.to_owned(),
            modifiers: held,
        })
    };
    (desktop_keys::after_key(state), action)
}

/// `elementData` for the desktop: `desktop_layout::element(state, { docked })`.
pub fn element(state: &State, docked: bool) -> ElementData {
    desktop_layout::element(state, &ElementOptions { docked })
}

/// The geometry's paddings for the desktop: `keyboard_size::desktop_paddings(keys_height, desktop_layout::ROWS)`.
pub fn paddings(keys_height: f64) -> Paddings {
    keyboard_size::desktop_paddings(keys_height, ROWS)
}

/// `previewable`'s code test for the desktop: `desktop_layout::is_text(code)`.
pub fn previewable_code(code: &str) -> bool {
    desktop_layout::is_text(code)
}

/// `refresh()` for the desktop: (`elementName`, `shiftName`) = (the element's name, the shift modifier's state name).
pub fn names(element: &ElementData, state: &State) -> (String, String) {
    (
        element.name.clone(),
        state.get(Modifier::Shift).as_str().to_owned(),
    )
}

/// The state after a more key was chosen on the desktop keyboard (`DesktopKeys.afterKey`).
pub fn after_more_key(state: &State) -> State {
    desktop_keys::after_key(state)
}

#[cfg(test)]
mod tests {
    // Expected values from KeyboardPanel.qml's `performDesktop`, `refresh` and the more key's commit, with desktopLayout.js
    // and desktopKeys.js.
    use hyper_shell_logic::keyboard::desktop_keys::{Modifier, State, Sticky, create};
    use hyper_shell_logic::keyboard::layouts::KeySpec;

    use super::{after_more_key, element, names, paddings, perform, previewable_code};
    use crate::keyboard::key_action::KeyAction;

    /// The key with `id` as the panel shows it for `state`.
    fn key(state: &State, id: &str) -> KeySpec {
        element(state, true)
            .rows
            .into_iter()
            .flatten()
            .find(|spec| spec.id == id)
            .unwrap_or_else(|| panic!("no key {id}"))
    }

    /// Taps the key `id`: the panel's state after it and the action.
    fn tap(state: &State, id: &str) -> (State, Option<KeyAction>) {
        perform(state, &key(state, id))
    }

    fn text(text: &str) -> Option<KeyAction> {
        Some(KeyAction::Text(text.to_owned()))
    }

    #[test]
    fn a_letter_types_its_text() {
        let (state, action) = tap(&create(), "a");
        assert_eq!(action, text("a"));
        assert_eq!(state, create());
        // A more key's text (KeyboardPanel.qml commits it as text, then `afterKey`).
        let more = &key(&create(), "a").more_keys.keys[0];
        assert_eq!(more.code, "ą");
    }

    #[test]
    fn a_symbol_with_shift() {
        let (state, action) = tap(&create(), "shift");
        assert_eq!(action, None);
        assert_eq!(state.get(Modifier::Shift), Sticky::Latched);
        let (state, action) = tap(&state, "1");
        assert_eq!(action, text("!"));
        assert_eq!(
            state.get(Modifier::Shift),
            Sticky::Off,
            "a latched Shift lets go"
        );
        let (_, action) = tap(&state, "1");
        assert_eq!(action, text("1"));
        // The right Shift is the same modifier.
        let (state, _) = tap(&create(), "shiftRight");
        assert_eq!(tap(&state, "/").1, text("?"));
    }

    #[test]
    fn a_chord_with_control_latched_then_let_go() {
        let (state, action) = tap(&create(), "ctrl");
        assert_eq!(action, None);
        assert_eq!(state.get(Modifier::Ctrl), Sticky::Latched);
        let (state, action) = tap(&state, "c");
        assert_eq!(
            action,
            Some(KeyAction::Chord {
                text: "c".into(),
                modifiers: vec!["Control"]
            })
        );
        assert_eq!(state.get(Modifier::Ctrl), Sticky::Off);
        assert_eq!(tap(&state, "c").1, text("c"));
        // Control with Shift: the capital letter, both modifiers; Caps Lock does not change a shortcut.
        let state = create()
            .with(Modifier::Ctrl, Sticky::Latched)
            .with(Modifier::Shift, Sticky::Latched);
        assert_eq!(
            tap(&state, "x").1,
            Some(KeyAction::Chord {
                text: "X".into(),
                modifiers: vec!["Shift", "Control"]
            })
        );
        let state = create()
            .with(Modifier::Ctrl, Sticky::Latched)
            .with_caps(true);
        assert_eq!(
            tap(&state, "v").1,
            Some(KeyAction::Chord {
                text: "v".into(),
                modifiers: vec!["Control"]
            })
        );
        // The space with Control is the named key.
        let state = create().with(Modifier::Ctrl, Sticky::Latched);
        let (after, action) = tap(&state, "space");
        assert_eq!(
            action,
            Some(KeyAction::Key {
                name: "space".into(),
                modifiers: vec!["Control"]
            })
        );
        assert_eq!(after, create());
        assert_eq!(tap(&create(), "space").1, text(" "));
    }

    #[test]
    fn shift_tab() {
        let (state, _) = tap(&create(), "shift");
        let (state, action) = tap(&state, "tab");
        assert_eq!(
            action,
            Some(KeyAction::Key {
                name: "Tab".into(),
                modifiers: vec!["Shift"]
            })
        );
        assert_eq!(state, create());
        assert_eq!(tap(&state, "tab").1, Some(KeyAction::key("Tab")));
        assert_eq!(tap(&create(), "enter").1, Some(KeyAction::key("Return")));
        assert_eq!(tap(&create(), "escape").1, Some(KeyAction::key("Escape")));
        assert_eq!(
            tap(&create(), "delete").1,
            Some(KeyAction::key("BackSpace"))
        );
        assert_eq!(
            tap(&create(), "deleteForward").1,
            Some(KeyAction::key("Delete"))
        );
    }

    #[test]
    fn fn_left_is_home() {
        let (state, _) = tap(&create(), "fn");
        assert_eq!(state.get(Modifier::Fn), Sticky::Latched);
        let (state, action) = tap(&state, "left");
        assert_eq!(
            action,
            Some(KeyAction::key("Home")),
            "Fn holds no runtime modifier"
        );
        assert_eq!(state.get(Modifier::Fn), Sticky::Off);
        assert_eq!(tap(&state, "left").1, Some(KeyAction::key("Left")));
        let fn_locked = create().with(Modifier::Fn, Sticky::Locked);
        assert_eq!(tap(&fn_locked, "1").1, Some(KeyAction::key("F1")));
        assert_eq!(tap(&fn_locked, "delete").1, Some(KeyAction::key("Delete")));
        let (state, action) = tap(&fn_locked, "down");
        assert_eq!(action, Some(KeyAction::key("Page_Down")));
        assert_eq!(state.get(Modifier::Fn), Sticky::Locked);
    }

    #[test]
    fn caps_lock() {
        let (state, action) = tap(&create(), "capslock");
        assert_eq!(action, None);
        assert!(state.caps);
        let (state, action) = tap(&state, "a");
        assert_eq!(action, text("A"));
        assert!(state.caps, "a key leaves Caps Lock on");
        assert_eq!(tap(&state, "1").1, text("1"));
        let (state, _) = tap(&state, "capslock");
        assert!(!state.caps);
    }

    #[test]
    fn a_locked_super_stays() {
        let (state, _) = tap(&create(), "super");
        let (state, _) = tap(&state, "super");
        assert_eq!(state.get(Modifier::Super), Sticky::Locked);
        let (state, action) = tap(&state, "e");
        assert_eq!(
            action,
            Some(KeyAction::Chord {
                text: "e".into(),
                modifiers: vec!["Super"]
            })
        );
        assert_eq!(state.get(Modifier::Super), Sticky::Locked);
        let (state, action) = tap(&state, "right");
        assert_eq!(
            action,
            Some(KeyAction::Key {
                name: "Right".into(),
                modifiers: vec!["Super"]
            })
        );
        let (state, _) = tap(&state, "super");
        assert_eq!(
            state.get(Modifier::Super),
            Sticky::Off,
            "a third tap releases it"
        );
    }

    #[test]
    fn hide_and_dock_keep_the_state() {
        let latched = create().with(Modifier::Ctrl, Sticky::Latched);
        assert_eq!(tap(&latched, "hide"), (latched, Some(KeyAction::Hide)));
        assert_eq!(tap(&latched, "dock"), (latched, Some(KeyAction::Dock)));
    }

    #[test]
    fn names_follow_the_element_and_shift() {
        let state = create();
        assert_eq!(
            names(&element(&state, true), &state),
            ("desktop".into(), "off".into())
        );
        let state = create().with(Modifier::Shift, Sticky::Locked);
        assert_eq!(
            names(&element(&state, false), &state),
            ("desktopShifted".into(), "locked".into())
        );
        let state = create()
            .with(Modifier::Fn, Sticky::Latched)
            .with(Modifier::Shift, Sticky::Latched);
        assert_eq!(
            names(&element(&state, true), &state),
            ("desktopFn".into(), "latched".into())
        );
        let state = create().with_caps(true);
        assert_eq!(
            names(&element(&state, true), &state),
            ("desktopCaps".into(), "off".into())
        );
    }

    #[test]
    fn after_a_more_key() {
        let state = create()
            .with(Modifier::Shift, Sticky::Latched)
            .with(Modifier::Alt, Sticky::Locked)
            .with_caps(true);
        let after = after_more_key(&state);
        assert_eq!(after.get(Modifier::Shift), Sticky::Off);
        assert_eq!(after.get(Modifier::Alt), Sticky::Locked);
        assert!(after.caps);
    }

    #[test]
    fn element_paddings_and_previews() {
        let docked = element(&create(), true);
        let dock = docked.rows[3].last().unwrap();
        assert_eq!(dock.icon.as_deref(), Some("picture_in_picture"));
        let floating = element(&create(), false);
        assert_eq!(
            floating.rows[3].last().unwrap().icon.as_deref(),
            Some("dock_to_bottom")
        );
        // keyboardSize.js desktopPaddings(225, 5): the 13-inch test's values.
        let paddings = paddings(225.0);
        assert_eq!(paddings.top_padding, 0.0);
        assert_eq!(paddings.bottom_padding, 0.0);
        assert!((paddings.vertical_gap - 4.5).abs() < 1e-9);
        assert!((paddings.horizontal_gap - 4.5).abs() < 1e-9);
        assert!(previewable_code("a"));
        assert!(previewable_code("ą"));
        assert!(!previewable_code("space"));
        assert!(!previewable_code("enter"));
    }
}
