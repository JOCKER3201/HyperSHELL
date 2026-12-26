// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/Keyboard.qml (`warnNoModifiers`, `pressModifiedKey`, `typeChord`, `toggleDock`)
// See LICENSES/Apache-2.0.txt.
//
// The desktop keyboard's keys with modifiers and its shortcuts, through the virtual keyboard (the input method types no
// modifiers); the shell's own fields take the key without the modifiers and no shortcuts. A runtime without modifiers
// drops them, said once. The dock key docks the keyboard in the frame or makes it float on the screen it shows on,
// remembered per screen (Settings.keyboardModes).
//
// PORT: Keyboard.qml's functions of the desktop keyboard, in a file of their own taking the controller (its public
// props: `target`, `im`, `fake_keys`, `last_typed_at`, `modifiers_warned`, `shell()`, and `shown_view()` for
// `shownWindow`: its view holds the window's `screenName` and `framed`, and a headless test's view counts too); the
// warning's text is the QML's.
//
// Owner: p4-keyboard-desktop (docs/SHELL-P4.md).

use std::collections::BTreeMap;

use crate::keyboard::keyboard::{Keyboard, Origin};

/// The warning `warnNoModifiers` gives once.
pub const NO_MODIFIERS_WARNING: &str = "Keyboard: the runtime's virtual keyboard types no modifiers: shortcuts and modified keys are dropped";

/// `warnNoModifiers()`: logs `NO_MODIFIERS_WARNING` once (`modifiers_warned`).
pub fn warn_no_modifiers(keyboard: &Keyboard) {
    if keyboard.modifiers_warned.get_untracked() {
        return;
    }
    keyboard.modifiers_warned.set(true);
    log::warn!("{NO_MODIFIERS_WARNING}");
}

/// The fake field's record of a key or a chord: `held.concat([last]).join("+")`.
fn fake_record(held: &[&'static str], last: &str) -> String {
    held.iter()
        .copied()
        .chain(std::iter::once(last))
        .collect::<Vec<_>>()
        .join("+")
}

/// `pressModifiedKey(name, held)`: shell fields get BackSpace, Return or the key without modifiers; the input method's
/// and AT-SPI's targets `RuntimeBridge::key_with_modifiers` (false or no bridge: `warn_no_modifiers`); the fake field
/// records `held.concat([name]).join("+")`; `last_typed_at` is now.
pub fn press_modified_key(keyboard: &Keyboard, name: &str, held: &[&'static str]) {
    // The QML reads `target.origin` without a guard: `pressKey`, its only caller, returns first without a target.
    let Some(target) = keyboard.target.get_untracked() else {
        return;
    };
    match target.origin {
        Origin::Shell => {
            if let Some(field) = keyboard.shell().keyboard_state.shell_field.get_untracked() {
                let callbacks = field.callbacks;
                match name {
                    "BackSpace" => (callbacks.backspace)(),
                    "Return" => (callbacks.enter)(),
                    _ => (callbacks.key)(name),
                }
            }
        }
        Origin::InputMethod | Origin::Atspi => {
            let pressed = keyboard
                .im
                .get_untracked()
                .is_some_and(|im| im.key_with_modifiers(name, held));
            if !pressed {
                warn_no_modifiers(keyboard);
            }
        }
        Origin::Fake => {
            let record = fake_record(held, name);
            keyboard.fake_keys.update(|keys| keys.push(record));
        }
    }
    keyboard.last_typed_at.set(keyboard.now());
}

/// `typeChord(text, held)`: nothing without a target or for "" and for shell fields; the input method's and AT-SPI's
/// targets `RuntimeBridge::type_with_modifiers` (false or no bridge: `warn_no_modifiers`); the fake field records
/// `held.concat([text]).join("+")`; `last_typed_at` is now.
pub fn type_chord(keyboard: &Keyboard, text: &str, held: &[&'static str]) {
    let Some(target) = keyboard.target.get_untracked() else {
        return;
    };
    if text.is_empty() {
        return;
    }
    match target.origin {
        Origin::Shell => {}
        Origin::InputMethod | Origin::Atspi => {
            let typed = keyboard
                .im
                .get_untracked()
                .is_some_and(|im| im.type_with_modifiers(text, held));
            if !typed {
                warn_no_modifiers(keyboard);
            }
        }
        Origin::Fake => {
            let record = fake_record(held, text);
            keyboard.fake_keys.update(|keys| keys.push(record));
        }
    }
    keyboard.last_typed_at.set(keyboard.now());
}

/// `toggleDock()`: on the shown window's screen, `Settings.keyboard_modes[screen]` becomes "floating" when it is framed,
/// else "docked" (a new map, as the QML assigns a new object).
pub fn toggle_dock(keyboard: &Keyboard) {
    // `shownWindow`'s `screenName` and `framed` are its view's (`Keyboard::shown_view`, a headless view too).
    let Some(view) = keyboard.shown_view() else {
        return;
    };
    let settings = &keyboard.shell().settings;
    let all = toggled_modes(
        settings.keyboard_modes.get_untracked(),
        &view.screen_name,
        view.framed.get_untracked(),
    );
    settings.keyboard_modes.set(all);
}

/// `toggleDock`'s new modes: `all[screen] = framed ? "floating" : "docked"`.
fn toggled_modes(
    mut all: BTreeMap<String, String>,
    screen: &str,
    framed: bool,
) -> BTreeMap<String, String> {
    let mode = if framed { "floating" } else { "docked" };
    all.insert(screen.to_owned(), mode.to_owned());
    all
}

#[cfg(test)]
mod tests {
    // Expected values from Keyboard.qml's `warnNoModifiers`, `pressModifiedKey`, `typeChord` and `toggleDock`, and the
    // input method adapter's recorded requests (docs/SHELL-P4.md, "Tests").
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::{
        NO_MODIFIERS_WARNING, press_modified_key, toggle_dock, toggled_modes, type_chord,
        warn_no_modifiers,
    };
    use crate::context::{DevHooks, HeadlessOptions, Shell, ShellContext};
    use crate::core::keyboard_state::ShellFieldCallbacks;
    use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
    use crate::dialogs::dialogs::test_support::{capture_logs, captured_logs};
    use crate::keyboard::keyboard::{Keyboard, Origin};
    use crate::keyboard::keyboard_window::KeyboardView;

    /// A convertible in tablet mode, so that the keyboard follows fields.
    const TABLET: &str =
        r#"{"touch": true, "pointer": false, "keyboard": true, "tabletMode": true}"#;
    const SCREEN: &str = "HTK-1";

    /// A headless shell of one 13.3-inch screen (the desktop keyboard's) with the dev functions.
    fn shell() -> Shell {
        ShellContext::headless(HeadlessOptions {
            input: Some(TABLET.to_owned()),
            displays: Some(format!(r#"{{"{SCREEN}": {{"diagonal": 13.3}}}}"#)),
            screen_names: vec![SCREEN.to_owned()],
            hooks: DevHooks {
                dev: true,
                ..DevHooks::default()
            },
            ..HeadlessOptions::default()
        })
    }

    fn keyboard(shell: &Shell) -> Rc<Keyboard> {
        Keyboard::new(shell).expect("a headless keyboard")
    }

    fn origin(keyboard: &Keyboard) -> Option<Origin> {
        keyboard.target.get().map(|target| target.origin)
    }

    /// The keyboard following a Wayland app's text input (the input method's target).
    fn input_method_target(shell: &Shell) -> Rc<Keyboard> {
        let keyboard = keyboard(shell);
        shell.services.input_method.feed_activate(0, 0, "", 0);
        assert_eq!(origin(&keyboard), Some(Origin::InputMethod));
        assert!(keyboard.im.get().is_some(), "tablet mode makes the bridge");
        keyboard
    }

    #[test]
    fn the_input_method_target_gets_keys_and_chords_through_the_virtual_keyboard() {
        let shell = shell();
        let keyboard = input_method_target(&shell);
        let before = shell.services.input_method.recorded().len();
        press_modified_key(&keyboard, "Left", &["Shift"]);
        type_chord(&keyboard, "c", &["Control"]);
        press_modified_key(&keyboard, "Tab", &["Shift", "Alt"]);
        type_chord(&keyboard, "X", &["Shift", "Control"]);
        type_chord(&keyboard, "", &["Control"]);
        assert_eq!(
            shell.services.input_method.recorded()[before..],
            [
                "key Shift+Left",
                "type Control+c",
                "key Shift+Alt+Tab",
                "type Shift+Control+X"
            ]
        );
        assert!(!keyboard.modifiers_warned.get());
        assert!(keyboard.last_typed_at.get() > 0.0);
        assert!(keyboard.fake_keys.get().is_empty());
    }

    #[test]
    fn the_atspi_target_gets_them_through_the_virtual_keyboard_too() {
        let shell = shell();
        let keyboard = input_method_target(&shell);
        let mut target = keyboard.target.get().expect("a target");
        target.origin = Origin::Atspi;
        keyboard.target.set(Some(target));
        let before = shell.services.input_method.recorded().len();
        press_modified_key(&keyboard, "F5", &["Control"]);
        type_chord(&keyboard, "l", &["Super"]);
        assert_eq!(
            shell.services.input_method.recorded()[before..],
            ["key Control+F5", "type Super+l"]
        );
        assert!(!keyboard.modifiers_warned.get());
    }

    #[test]
    fn the_fake_field_records_keys_and_chords() {
        let shell = shell();
        let keyboard = keyboard(&shell);
        keyboard.ipc_fake(SCREEN, "normal");
        assert_eq!(origin(&keyboard), Some(Origin::Fake));
        let before = shell.services.input_method.recorded().len();
        press_modified_key(&keyboard, "x", &["Shift", "Control"]);
        type_chord(&keyboard, "c", &["Control"]);
        press_modified_key(&keyboard, "Home", &[]);
        type_chord(&keyboard, "", &["Control"]);
        assert_eq!(
            keyboard.fake_keys.get(),
            ["Shift+Control+x", "Control+c", "Home"]
        );
        // Nothing reaches the input method (a target change may reset the keymap before).
        assert_eq!(shell.services.input_method.recorded().len(), before);
        assert!(keyboard.last_typed_at.get() > 0.0);
    }

    #[test]
    fn shell_fields_get_the_bare_key_and_no_chords() {
        let shell = shell();
        let calls = Rc::new(RefCell::new(Vec::<String>::new()));
        let record = |prefix: &'static str| {
            let calls = calls.clone();
            move |text: &str| calls.borrow_mut().push(format!("{prefix} {text}"))
        };
        let callbacks = ShellFieldCallbacks {
            insert: Rc::new(record("insert")),
            backspace: {
                let calls = calls.clone();
                Rc::new(move || calls.borrow_mut().push("backspace".into()))
            },
            enter: {
                let calls = calls.clone();
                Rc::new(move || calls.borrow_mut().push("enter".into()))
            },
            key: Rc::new(record("key")),
            auto_show: true,
        };
        let keyboard = keyboard(&shell);
        shell
            .keyboard_state
            .focus_shell_field("search", "", SCREEN, callbacks);
        assert_eq!(origin(&keyboard), Some(Origin::Shell));
        let before = shell.services.input_method.recorded().len();
        press_modified_key(&keyboard, "Left", &["Shift"]);
        press_modified_key(&keyboard, "BackSpace", &["Control"]);
        press_modified_key(&keyboard, "Return", &["Shift"]);
        type_chord(&keyboard, "c", &["Control"]);
        assert_eq!(*calls.borrow(), ["key Left", "backspace", "enter"]);
        assert_eq!(shell.services.input_method.recorded().len(), before);
        assert!(keyboard.fake_keys.get().is_empty());
        assert!(!keyboard.modifiers_warned.get());
        // A shortcut on a shell field types nothing but still counts as typing (`lastTypedAt`).
        keyboard.last_typed_at.set(0.0);
        type_chord(&keyboard, "c", &["Control"]);
        assert!(keyboard.last_typed_at.get() > 0.0);
    }

    #[test]
    fn nothing_without_a_target() {
        let shell = shell();
        let keyboard = keyboard(&shell);
        assert_eq!(origin(&keyboard), None);
        press_modified_key(&keyboard, "Left", &["Shift"]);
        type_chord(&keyboard, "c", &["Control"]);
        assert!(keyboard.fake_keys.get().is_empty());
        assert!(shell.services.input_method.recorded().is_empty());
        assert_eq!(keyboard.last_typed_at.get(), 0.0);
        assert!(!keyboard.modifiers_warned.get());
    }

    #[test]
    fn without_modifiers_the_warning_comes_once() {
        let captured = capture_logs();
        let shell = shell();
        shell.services.input_method.modifiers_available.set(false);
        let keyboard = input_method_target(&shell);
        let before = shell.services.input_method.recorded().len();
        press_modified_key(&keyboard, "Left", &["Shift"]);
        assert!(keyboard.modifiers_warned.get());
        type_chord(&keyboard, "c", &["Control"]);
        press_modified_key(&keyboard, "Tab", &["Shift"]);
        warn_no_modifiers(&keyboard);
        assert_eq!(shell.services.input_method.recorded().len(), before);
        if captured {
            let warnings: Vec<String> = captured_logs()
                .into_iter()
                .filter(|line| line.contains(NO_MODIFIERS_WARNING))
                .collect();
            assert_eq!(warnings.len(), 1, "{warnings:?}");
            assert!(warnings[0].starts_with("WARN "), "{warnings:?}");
        } else {
            println!("skipped: another logger is installed, the log lines are not seen");
        }
    }

    #[test]
    fn the_dock_key_flips_the_shown_screens_mode() {
        let modes = BTreeMap::from([("DP-2".to_owned(), "floating".to_owned())]);
        let docked = toggled_modes(modes.clone(), "DP-1", true);
        assert_eq!(docked.get("DP-1").map(String::as_str), Some("floating"));
        assert_eq!(docked.get("DP-2").map(String::as_str), Some("floating"));
        let floating = toggled_modes(modes, "DP-2", false);
        assert_eq!(floating.get("DP-2").map(String::as_str), Some("docked"));
        assert_eq!(floating.len(), 1);

        let shell = shell();
        let keyboard = keyboard(&shell);
        // Hidden: no shown window, nothing changes.
        toggle_dock(&keyboard);
        assert!(shell.settings.keyboard_modes.get().is_empty());
        // The desktop keyboard shown on its screen's view: docked by default, the dock key makes it float, then dock.
        let (width, height) = (1366.0, 768.0);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, width, height, 1.0));
        let window = HeadlessWindow::new(Size::new(width as f32, height as f32));
        let view = KeyboardView::new(&shell, &keyboard, profile, &window.content_item());
        window.frame(Duration::from_millis(1000));
        keyboard.ipc_fake(SCREEN, "normal");
        assert!(keyboard.shown_view().is_some());
        assert!(view.framed.get());
        toggle_dock(&keyboard);
        assert_eq!(
            shell.settings.keyboard_modes.get(),
            BTreeMap::from([(SCREEN.to_owned(), "floating".to_owned())])
        );
        assert!(!view.framed.get());
        toggle_dock(&keyboard);
        assert_eq!(
            shell.settings.keyboard_modes.get(),
            BTreeMap::from([(SCREEN.to_owned(), "docked".to_owned())])
        );
        assert!(view.framed.get());
    }
}
