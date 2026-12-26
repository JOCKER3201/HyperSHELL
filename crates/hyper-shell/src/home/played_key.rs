// hyper-shell, no QML counterpart: the key presses the dev hooks play (`appdrawer key`, `home key`). The QML hands its
// `handleKey` a plain `{ key, modifiers: Qt.NoModifier, accepted: false }`; the Rust handlers (DrawerContent,
// HomeOverlay, and through them ItemMenu and FolderPanel) take HyperTK's `KeyEvent`, which names the focused surface.
//
// This file is final (docs/SHELL-P3.md, "Ownership"): written by the contract, used by p3-drawer-navigation and
// p3-home, edited by neither.

use std::time::Duration;

use hypertk::input::{KeyEvent, KeyState, Keysym, Modifiers};
use hypertk::wayland_client::Proxy;

/// The key names the dev hooks take, with their keysyms: the union of AppDrawer.qml's (`escape enter up down left right
/// tab menu`), Home.qml's (`escape enter up down left right tab`) and Recents.qml's (`left right tab backtab enter
/// delete escape`) `keyNames`. Each module accepts only its own names (anything else: `unknown key NAME`).
#[allow(
    dead_code,
    reason = "used by the IPC of AppDrawer and Home once p2-core wires P3's modules (docs/SHELL-P3.md)"
)]
pub const KEY_NAMES: [(&str, Keysym); 10] = [
    ("escape", Keysym::ESCAPE),
    ("enter", Keysym::RETURN),
    ("up", Keysym::UP),
    ("down", Keysym::DOWN),
    ("left", Keysym::LEFT),
    ("right", Keysym::RIGHT),
    ("tab", Keysym::TAB),
    ("backtab", Keysym::ISO_LEFT_TAB),
    ("menu", Keysym::MENU),
    ("delete", Keysym::DELETE),
];

/// The keysym of a dev hook's key name (`KEY_NAMES`), `None` for another name.
#[allow(
    dead_code,
    reason = "used by the IPC of AppDrawer and Home once p2-core wires P3's modules (docs/SHELL-P3.md)"
)]
pub fn keysym_of(name: &str) -> Option<Keysym> {
    KEY_NAMES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, keysym)| *keysym)
}

/// A press of `keysym` without modifiers and without text, on `surface` (the window's own `wl_surface`:
/// `Window::surface()`'s proxy), at `time` (the compositor's clock is unknown here; any time works, undo merging aside).
#[allow(
    dead_code,
    reason = "used by the IPC of AppDrawer and Home once p2-core wires P3's modules (docs/SHELL-P3.md)"
)]
pub fn played_key(surface: Proxy, keysym: Keysym, time: Duration) -> KeyEvent {
    KeyEvent {
        time,
        keycode: 0,
        state: KeyState::Pressed,
        modifiers: Modifiers::default(),
        keysym,
        text: None,
        composing: false,
        surface,
        serial: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dev_hooks_key_names_are_the_qml_ones() {
        // AppDrawer.qml, Home.qml and Recents.qml keyNames: Qt.Key_Escape, Qt.Key_Return, Qt.Key_Up, Qt.Key_Down,
        // Qt.Key_Left, Qt.Key_Right, Qt.Key_Tab, Qt.Key_Backtab, Qt.Key_Menu, Qt.Key_Delete.
        assert_eq!(keysym_of("escape"), Some(Keysym(0xff1b)));
        assert_eq!(keysym_of("enter"), Some(Keysym(0xff0d)));
        assert_eq!(keysym_of("up"), Some(Keysym(0xff52)));
        assert_eq!(keysym_of("down"), Some(Keysym(0xff54)));
        assert_eq!(keysym_of("left"), Some(Keysym(0xff51)));
        assert_eq!(keysym_of("right"), Some(Keysym(0xff53)));
        assert_eq!(keysym_of("tab"), Some(Keysym(0xff09)));
        assert_eq!(keysym_of("backtab"), Some(Keysym(0xfe20)));
        assert_eq!(keysym_of("menu"), Some(Keysym(0xff67)));
        assert_eq!(keysym_of("delete"), Some(Keysym(0xffff)));
        assert_eq!(keysym_of("Escape"), None);
        assert_eq!(keysym_of(""), None);
    }
}
