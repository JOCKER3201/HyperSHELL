// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/AtSpiBridge.qml
// See LICENSES/Apache-2.0.txt.
//
// The runtime's AT-SPI focus tracking: which text field has the focus in another application, from the accessibility
// bus (Xwayland apps, and any app that reports there), behind one object so that the keyboard works without it.
//
// PORT: `AccessibleFocus` is the shell's accessible focus adapter (`services::accessible_focus`,
// `shell.services.accessible_focus`); the `Binding` of `AccessibleFocus.enabled` binds the adapter's `enabled` to
// `tracking_enabled`; `objectKey` is `sender` followed by `object_path`.
//
// Owner: p4-keyboard-core (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::{Memo, Prop, Signal, Subscription};

use crate::context::Shell;
use crate::services::accessible_focus::AccessibleFocus;

/// The AT-SPI focus (`AtSpiBridge.qml`).
pub struct AtSpiBridge {
    /// `trackingEnabled`: tracking runs only while the keyboard could show (tablet mode).
    pub tracking_enabled: Prop<bool>,
    /// `available`.
    pub available: Memo<bool>,
    /// `editableFocused`.
    pub editable_focused: Memo<bool>,
    /// `role`.
    pub role: Memo<String>,
    /// `password`.
    pub password: Memo<bool>,
    /// `multiline`.
    pub multiline: Memo<bool>,
    /// `objectKey`.
    pub object_key: Memo<String>,
    /// `focusMoved`.
    pub focus_moved: Signal<()>,
    /// `caretMoved`.
    pub caret_moved: Signal<()>,
    /// `focusLost`.
    #[allow(
        dead_code,
        reason = "AtSpiBridge.qml's signal, which Keyboard.qml does not connect to either"
    )]
    pub focus_lost: Signal<()>,
    /// The `Connections` to the adapter's signals.
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// The same bridge (the controller's `im`/`atspi` props compare by identity).
impl PartialEq for AtSpiBridge {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl AtSpiBridge {
    /// The bridge on `shell.services.accessible_focus`.
    pub fn new(shell: &Shell) -> Rc<AtSpiBridge> {
        AtSpiBridge::on(&shell.services.accessible_focus)
    }

    /// The bridge on an adapter.
    fn on(adapter: &Rc<AccessibleFocus>) -> Rc<AtSpiBridge> {
        let tracking_enabled = Prop::new(false);
        {
            let tracking_enabled = tracking_enabled.clone();
            adapter.enabled.bind(move || tracking_enabled.get());
        }
        let object_key = {
            let (sender, path) = (adapter.sender.clone(), adapter.object_path.clone());
            Memo::new(move || format!("{}{}", sender.get(), path.get()))
        };
        let focus_moved = Signal::new();
        let caret_moved = Signal::new();
        let focus_lost = Signal::new();
        let forward = |from: &Signal<()>, to: &Signal<()>| {
            let to = to.clone();
            from.connect(move |()| to.emit(()))
        };
        let subscriptions = vec![
            forward(&adapter.focus_changed, &focus_moved),
            forward(&adapter.caret_moved, &caret_moved),
            forward(&adapter.focus_lost, &focus_lost),
        ];
        Rc::new(AtSpiBridge {
            tracking_enabled,
            available: adapter.available.read_only(),
            editable_focused: adapter.editable_focused.read_only(),
            role: adapter.role.read_only(),
            password: adapter.password.read_only(),
            multiline: adapter.multiline.read_only(),
            object_key,
            focus_moved,
            caret_moved,
            focus_lost,
            _subscriptions: RefCell::new(subscriptions),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn the_props_follow_the_adapter() {
        let adapter = AccessibleFocus::headless();
        let bridge = AtSpiBridge::on(&adapter);
        assert!(bridge.available.get());
        assert!(!bridge.editable_focused.get());
        assert_eq!(bridge.object_key.get(), "");
        adapter.feed_focus(
            ":1.42",
            "/org/a11y/atspi/accessible/7",
            "entry",
            true,
            false,
            false,
        );
        assert!(bridge.editable_focused.get());
        assert_eq!(bridge.role.get(), "entry");
        assert!(!bridge.password.get());
        assert!(!bridge.multiline.get());
        // `${AccessibleFocus.sender}${AccessibleFocus.objectPath}`.
        assert_eq!(bridge.object_key.get(), ":1.42/org/a11y/atspi/accessible/7");
        adapter.feed_focus(":1.43", "/p", "passwordText", true, true, false);
        assert!(bridge.password.get());
        assert_eq!(bridge.object_key.get(), ":1.43/p");
        adapter.feed_focus_lost();
        assert!(!bridge.editable_focused.get());
    }

    #[test]
    fn tracking_follows_tracking_enabled() {
        let adapter = AccessibleFocus::headless();
        let bridge = AtSpiBridge::on(&adapter);
        assert!(!adapter.enabled.get());
        bridge.tracking_enabled.set(true);
        assert!(adapter.enabled.get());
        bridge.tracking_enabled.set(false);
        assert!(!adapter.enabled.get());
    }

    #[test]
    fn the_signals_are_forwarded() {
        let adapter = AccessibleFocus::headless();
        let bridge = AtSpiBridge::on(&adapter);
        let log = Rc::new(RefCell::new(Vec::new()));
        let push = |text: &'static str| {
            let log = log.clone();
            move |_: &()| log.borrow_mut().push(text)
        };
        let _subscriptions = [
            bridge.focus_moved.connect(push("focusMoved")),
            bridge.caret_moved.connect(push("caretMoved")),
            bridge.focus_lost.connect(push("focusLost")),
        ];
        adapter.feed_focus(":1.2", "/a", "text", true, false, true);
        adapter.feed_caret_moved();
        adapter.feed_focus_lost();
        assert_eq!(*log.borrow(), ["focusMoved", "caretMoved", "focusLost"]);
    }

    #[test]
    fn without_a_bus_it_is_not_available() {
        let adapter = AccessibleFocus::headless();
        adapter.available.set(false);
        let bridge = AtSpiBridge::on(&adapter);
        assert!(!bridge.available.get());
    }
}
