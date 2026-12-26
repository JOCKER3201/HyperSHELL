// hyper-shell, no QML counterpart: what a key of the on-screen keyboard does, the objects KeyboardPanel.qml's
// `keyAction` signal carries (Modules/Keyboard/KeyboardPanel.qml, its header comment):
//   { type: "text", text }              type a text (a character, a space, a more key's text)
//   { type: "key", name, modifiers }    press a named key ("BackSpace", "Return", and on the desktop keyboard "Tab",
//                                       "Left", "F5", ...) with the desktop keyboard's modifiers held (none on LatinIME's)
//   { type: "chord", text, modifiers }  the desktop keyboard: text with Control, Alt or Super held (a shortcut)
//   { type: "hide" }                    the hide key
//   { type: "dock" }                    the desktop keyboard's key that docks it or makes it float
//
// This file is final (docs/SHELL-P4.md, "Ownership"): the panel (p4-keyboard-phone), the desktop's actions
// (p4-keyboard-desktop), the controller (p4-keyboard-core) and the lock screen (p4-lock) share it.

/// A key's action (`keyAction(action)`).
#[allow(
    dead_code,
    reason = "P4: made by the panel and read by the controller once their builders wire them"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// `{ type: "text", text }`.
    Text(String),
    /// `{ type: "key", name, modifiers }`: `modifiers` the runtime's names of the modifiers held ("Shift", "Control",
    /// "Alt", "Super"), empty for none (the QML's absent `modifiers`).
    Key {
        name: String,
        modifiers: Vec<&'static str>,
    },
    /// `{ type: "chord", text, modifiers }`.
    Chord {
        text: String,
        modifiers: Vec<&'static str>,
    },
    /// `{ type: "hide" }`.
    Hide,
    /// `{ type: "dock" }`.
    Dock,
}

#[allow(
    dead_code,
    reason = "P4: made by the panel and read by the controller once their builders wire them"
)]
impl KeyAction {
    /// `{ type: "key", name }` without modifiers.
    pub fn key(name: &str) -> KeyAction {
        KeyAction::Key {
            name: name.to_owned(),
            modifiers: Vec::new(),
        }
    }

    /// The action's `type`: "text", "key", "chord", "hide" or "dock".
    pub fn kind(&self) -> &'static str {
        match self {
            KeyAction::Text(_) => "text",
            KeyAction::Key { .. } => "key",
            KeyAction::Chord { .. } => "chord",
            KeyAction::Hide => "hide",
            KeyAction::Dock => "dock",
        }
    }

    /// The modifiers it holds (`action.modifiers ?? []`).
    pub fn modifiers(&self) -> &[&'static str] {
        match self {
            KeyAction::Key { modifiers, .. } | KeyAction::Chord { modifiers, .. } => modifiers,
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::KeyAction;

    #[test]
    fn actions_name_their_type_and_modifiers() {
        assert_eq!(KeyAction::Text("a".into()).kind(), "text");
        assert_eq!(KeyAction::key("Return").kind(), "key");
        assert!(KeyAction::key("Return").modifiers().is_empty());
        let chord = KeyAction::Chord {
            text: "c".into(),
            modifiers: vec!["Control"],
        };
        assert_eq!(chord.kind(), "chord");
        assert_eq!(chord.modifiers(), ["Control"]);
        assert_eq!(KeyAction::Hide.kind(), "hide");
        assert_eq!(KeyAction::Dock.kind(), "dock");
        assert!(KeyAction::Dock.modifiers().is_empty());
    }
}
