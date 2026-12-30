// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/RuntimeBridge.qml
// See LICENSES/Apache-2.0.txt.
//
// The runtime's input method and virtual keyboard (zwp_input_method_v2 and zwp_virtual_keyboard_v1) behind one object,
// so that the keyboard works without them: without them `present` is false and the keyboard types only into the
// shell's own fields.
//
// PORT: `Wl.InputMethod` and `Wl.VirtualKeyboard` are the shell's input method adapter (`services::input_method`,
// `shell.services.input_method`); `present` is its `present`; the `Binding` of `inputMethod.enabled` binds the
// adapter's `enabled` to `wanted`; the `Connections` are subscriptions to its `activated`, `deactivated` and `done`.
// `typeof virtualKeyboard.keyWithModifiers === "function"` is the adapter's `modifiers_available`. Keyboard.qml's
// `Loader` of this file is `RuntimeBridge::new` once tablet mode first comes (`runtime_wanted`).
//
// Owner: p4-keyboard-core (docs/SHELL-P4.md).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::embedded::contract::geometry::Rect;
use hypertk::{Memo, Prop, Signal, Subscription};

use crate::context::Shell;
use crate::services::input_method::InputMethod;

/// The input method and the virtual keyboard (`RuntimeBridge.qml`).
pub struct RuntimeBridge {
    /// `present`.
    pub present: Memo<bool>,
    /// `inputMethodAvailable`.
    pub input_method_available: Memo<bool>,
    /// `inputMethodReason` ("runtime" when not present).
    pub input_method_reason: Memo<String>,
    /// `active`.
    pub active: Memo<bool>,
    /// `contentHint`.
    pub content_hint: Memo<i32>,
    /// `contentPurpose`.
    pub content_purpose: Memo<i32>,
    /// `surroundingText`.
    pub surrounding_text: Memo<String>,
    /// `cursor`: a byte offset into `surrounding_text`, -1 when the client gives none.
    pub cursor: Memo<i64>,
    /// `textChangeCause`.
    pub text_change_cause: Memo<i32>,
    /// `serial`.
    pub serial: Memo<u32>,
    /// The screen the focused text field is on: the compositor says it when embedded (docs/SHELL-P7.md section 7.3),
    /// else empty (the keyboard then takes the focused screen).
    pub screen: Memo<String>,
    /// The focused text field's cursor rectangle in global logical coordinates, when the compositor says it.
    #[allow(
        dead_code,
        reason = "the field's place, which the embedded input method reports (docs/SHELL-P7.md section 7.3)"
    )]
    pub cursor_rect: Memo<Option<Rect>>,
    /// `virtualKeyboardAvailable`.
    pub virtual_keyboard_available: Memo<bool>,
    /// `virtualKeyboardReason` ("runtime" when not present).
    #[allow(
        dead_code,
        reason = "RuntimeBridge.qml's member, which Keyboard.qml does not read either"
    )]
    pub virtual_keyboard_reason: Memo<String>,
    /// `modifiersAvailable`.
    pub modifiers_available: Memo<bool>,
    /// `wanted`: the shell wants to be the seat's input method (tablet mode).
    pub wanted: Prop<bool>,
    /// `activated`.
    pub activated: Signal<()>,
    /// `deactivated`.
    pub deactivated: Signal<()>,
    /// `done`.
    pub done: Signal<()>,
    /// `changed(cursorMoved, causeOther)`: a done event that moved the cursor; `causeOther`: the client says the text
    /// changed by something other than the input method.
    pub changed: Signal<(bool, bool)>,
    /// `contentTypeChanged`: a done event with another content type than the last one.
    pub content_type_changed: Signal<()>,
    /// The adapter (`Wl.InputMethod` and `Wl.VirtualKeyboard`).
    adapter: Rc<InputMethod>,
    /// `lastCursor`.
    last_cursor: Cell<i64>,
    /// `lastContentType`: `"<hint>:<purpose>"`.
    last_content_type: RefCell<String>,
    /// The `Connections` to the adapter's signals.
    subscriptions: RefCell<Vec<Subscription>>,
}

/// The same bridge (the controller's `im`/`atspi` props compare by identity).
impl PartialEq for RuntimeBridge {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl RuntimeBridge {
    /// The bridge on `shell.services.input_method`.
    pub fn new(shell: &Shell) -> Rc<RuntimeBridge> {
        RuntimeBridge::on(&shell.services.input_method)
    }

    /// The bridge on an adapter.
    fn on(adapter: &Rc<InputMethod>) -> Rc<RuntimeBridge> {
        let memo = |prop: &Prop<bool>| {
            let (present, prop) = (adapter.present.clone(), prop.clone());
            Memo::new(move || present.get() && prop.get())
        };
        let present = adapter.present.read_only();
        let input_method_available = memo(&adapter.available);
        let input_method_reason = {
            let (present, reason) = (adapter.present.clone(), adapter.unavailable_reason.clone());
            Memo::new(move || {
                if present.get() {
                    reason.get()
                } else {
                    "runtime".to_owned()
                }
            })
        };
        let active = memo(&adapter.active);
        let content_hint = adapter.content_hint.read_only();
        let content_purpose = adapter.content_purpose.read_only();
        let surrounding_text = adapter.surrounding_text.read_only();
        let cursor = adapter.cursor.read_only();
        let text_change_cause = adapter.text_change_cause.read_only();
        let serial = adapter.serial.read_only();
        let screen = adapter.screen.read_only();
        let cursor_rect = adapter.cursor_rect.read_only();
        let virtual_keyboard_available = memo(&adapter.virtual_keyboard_available);
        let virtual_keyboard_reason = {
            let (present, reason) = (
                adapter.present.clone(),
                adapter.virtual_keyboard_reason.clone(),
            );
            Memo::new(move || {
                if present.get() {
                    reason.get()
                } else {
                    "runtime".to_owned()
                }
            })
        };
        // `virtualKeyboardAvailable && typeof virtualKeyboard.keyWithModifiers === "function"`.
        let modifiers_available = {
            let (available, modifiers) = (
                virtual_keyboard_available.clone(),
                adapter.modifiers_available.clone(),
            );
            Memo::new(move || available.get() && modifiers.get())
        };
        let wanted = Prop::new(true);
        let bridge = Rc::new(RuntimeBridge {
            present,
            input_method_available,
            input_method_reason,
            active,
            content_hint,
            content_purpose,
            surrounding_text,
            cursor,
            text_change_cause,
            serial,
            screen,
            cursor_rect,
            virtual_keyboard_available,
            virtual_keyboard_reason,
            modifiers_available,
            wanted: wanted.clone(),
            activated: Signal::new(),
            deactivated: Signal::new(),
            done: Signal::new(),
            changed: Signal::new(),
            content_type_changed: Signal::new(),
            adapter: adapter.clone(),
            last_cursor: Cell::new(-1),
            last_content_type: RefCell::new(String::new()),
            subscriptions: RefCell::new(Vec::new()),
        });
        // `Binding { target: inputMethod; when: present; property: "enabled"; value: wanted }`.
        if adapter.present.get_untracked() {
            adapter.enabled.bind(move || wanted.get());
        }
        let mut subscriptions = Vec::new();
        let weak = Rc::downgrade(&bridge);
        subscriptions.push(adapter.activated.connect(move |()| {
            if let Some(bridge) = weak.upgrade() {
                bridge.on_activated();
            }
        }));
        let weak = Rc::downgrade(&bridge);
        subscriptions.push(adapter.deactivated.connect(move |()| {
            if let Some(bridge) = weak.upgrade() {
                bridge.deactivated.emit(());
            }
        }));
        let weak = Rc::downgrade(&bridge);
        subscriptions.push(adapter.done.connect(move |()| {
            if let Some(bridge) = weak.upgrade() {
                bridge.on_done();
            }
        }));
        *bridge.subscriptions.borrow_mut() = subscriptions;
        bridge
    }

    /// `"<contentHint>:<contentPurpose>"`.
    fn content_type_text(&self) -> String {
        format!(
            "{}:{}",
            self.content_hint.get_untracked(),
            self.content_purpose.get_untracked()
        )
    }

    /// `onActivated`.
    fn on_activated(&self) {
        self.last_cursor.set(self.cursor.get_untracked());
        *self.last_content_type.borrow_mut() = self.content_type_text();
        self.activated.emit(());
    }

    /// `onDone`.
    fn on_done(&self) {
        let cursor = self.cursor.get_untracked();
        let moved = cursor != self.last_cursor.get();
        let content_type = self.content_type_text();
        let other_field =
            self.active.get_untracked() && content_type != *self.last_content_type.borrow();
        self.last_cursor.set(cursor);
        *self.last_content_type.borrow_mut() = content_type;
        self.done.emit(());
        if other_field {
            self.content_type_changed.emit(());
        }
        if moved {
            self.changed
                .emit((true, self.text_change_cause.get_untracked() == 1));
        }
    }

    /// `commitText(text)`: false unless available and active.
    pub fn commit_text(&self, text: &str) -> bool {
        if !self.input_method_available.get_untracked() || !self.active.get_untracked() {
            return false;
        }
        self.adapter.commit_text(text);
        true
    }

    /// `deleteBefore(bytes)`: one character's bytes before the cursor, through delete_surrounding_text and a commit.
    pub fn delete_before(&self, bytes: usize) -> bool {
        if !self.input_method_available.get_untracked()
            || !self.active.get_untracked()
            || bytes == 0
        {
            return false;
        }
        self.adapter
            .delete_surrounding_text(u32::try_from(bytes).unwrap_or(u32::MAX), 0);
        self.adapter.commit();
        true
    }

    /// `type(text)`.
    pub fn type_text(&self, text: &str) -> bool {
        self.virtual_keyboard_available.get_untracked() && self.adapter.type_text(text)
    }

    /// `key(name)`.
    pub fn key(&self, name: &str) -> bool {
        self.virtual_keyboard_available.get_untracked() && self.adapter.key(name)
    }

    /// `keyWithModifiers(name, modifiers)`: false without the runtime's support.
    pub fn key_with_modifiers(&self, name: &str, modifiers: &[&str]) -> bool {
        self.modifiers_available.get_untracked() && self.adapter.key_with_modifiers(name, modifiers)
    }

    /// `typeWithModifiers(text, modifiers)`: false without the runtime's support.
    pub fn type_with_modifiers(&self, text: &str, modifiers: &[&str]) -> bool {
        self.modifiers_available.get_untracked()
            && self.adapter.type_with_modifiers(text, modifiers)
    }

    /// `resetKeymap()`.
    pub fn reset_keymap(&self) {
        if self.virtual_keyboard_available.get_untracked() {
            self.adapter.reset_keymap();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// The bridge's signals, recorded.
    fn record(bridge: &RuntimeBridge) -> (Rc<RefCell<Vec<String>>>, Vec<Subscription>) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut subscriptions = Vec::new();
        let push = |log: &Rc<RefCell<Vec<String>>>, text: &'static str| {
            let log = log.clone();
            move |_: &()| log.borrow_mut().push(text.to_owned())
        };
        subscriptions.push(bridge.activated.connect(push(&log, "activated")));
        subscriptions.push(bridge.deactivated.connect(push(&log, "deactivated")));
        subscriptions.push(bridge.done.connect(push(&log, "done")));
        subscriptions.push(
            bridge
                .content_type_changed
                .connect(push(&log, "contentTypeChanged")),
        );
        let changed = log.clone();
        subscriptions.push(bridge.changed.connect(move |(moved, other)| {
            changed
                .borrow_mut()
                .push(format!("changed {moved} {other}"))
        }));
        (log, subscriptions)
    }

    #[test]
    fn the_props_follow_the_adapter() {
        let adapter = InputMethod::headless();
        let bridge = RuntimeBridge::on(&adapter);
        assert!(bridge.present.get());
        assert!(bridge.input_method_available.get());
        assert_eq!(bridge.input_method_reason.get(), "");
        assert!(!bridge.active.get());
        assert_eq!(bridge.cursor.get(), -1);
        assert!(bridge.virtual_keyboard_available.get());
        assert!(bridge.modifiers_available.get());
        // purpose 6 (email), hint 0x200 (lowercase): text-input-v3's numbers.
        adapter.feed_activate(0x200, 6, "héllo", 6);
        assert!(bridge.active.get());
        assert_eq!(bridge.content_hint.get(), 0x200);
        assert_eq!(bridge.content_purpose.get(), 6);
        assert_eq!(bridge.surrounding_text.get(), "héllo");
        assert_eq!(bridge.cursor.get(), 6);
        assert_eq!(bridge.serial.get(), 1);
        adapter.available.set(false);
        adapter.unavailable_reason.set("taken".to_owned());
        assert!(!bridge.input_method_available.get());
        assert_eq!(bridge.input_method_reason.get(), "taken");
        adapter.virtual_keyboard_available.set(false);
        assert!(!bridge.modifiers_available.get());
    }

    #[test]
    fn wanted_drives_the_adapters_enabled() {
        let adapter = InputMethod::headless();
        let bridge = RuntimeBridge::on(&adapter);
        assert!(adapter.enabled.get());
        bridge.wanted.set(false);
        assert!(!adapter.enabled.get());
        bridge.wanted.set(true);
        assert!(adapter.enabled.get());
    }

    #[test]
    fn done_events_tell_cursor_moves_and_other_fields() {
        let adapter = InputMethod::headless();
        let bridge = RuntimeBridge::on(&adapter);
        let (log, _subscriptions) = record(&bridge);
        // Activation records the cursor and the content type before `activated`; its done moved nothing.
        adapter.feed_activate(0, 0, "ab", 2);
        assert_eq!(*log.borrow(), ["activated", "done"]);
        log.borrow_mut().clear();
        // The input method's own typing moved the cursor (cause 0).
        adapter.feed_done(0, 0, "abc", 3, 0);
        assert_eq!(*log.borrow(), ["done", "changed true false"]);
        log.borrow_mut().clear();
        // The user moved the cursor (text_change_cause other = 1).
        adapter.feed_done(0, 0, "abc", 1, 1);
        assert_eq!(*log.borrow(), ["done", "changed true true"]);
        log.borrow_mut().clear();
        // Same cursor, another content type: another field.
        adapter.feed_done(0, 8, "abc", 1, 0);
        assert_eq!(*log.borrow(), ["done", "contentTypeChanged"]);
        log.borrow_mut().clear();
        // Inactive: a new content type is no other field.
        adapter.feed_deactivate();
        adapter.feed_done(0, 2, "", -1, 0);
        assert_eq!(*log.borrow(), ["deactivated", "done", "changed true false"]);
    }

    #[test]
    fn requests_go_through_only_when_available() {
        let adapter = InputMethod::headless();
        let bridge = RuntimeBridge::on(&adapter);
        // Not active: nothing committed or deleted.
        assert!(!bridge.commit_text("a"));
        assert!(!bridge.delete_before(1));
        adapter.feed_activate(0, 0, "", 0);
        assert!(bridge.commit_text("a"));
        assert!(!bridge.delete_before(0));
        assert!(bridge.delete_before(2));
        assert!(bridge.type_text("b"));
        assert!(bridge.key("Return"));
        assert!(bridge.key_with_modifiers("Left", &["Shift"]));
        assert!(bridge.type_with_modifiers("c", &["Control"]));
        bridge.reset_keymap();
        assert_eq!(
            adapter.recorded(),
            [
                "commit_string a",
                "delete_surrounding_text 2 0",
                "commit",
                "type b",
                "key Return",
                "key Shift+Left",
                "type Control+c",
                "reset_keymap",
            ]
        );
        // Without modifiers, or without the virtual keyboard: false, nothing sent.
        adapter.modifiers_available.set(false);
        assert!(!bridge.key_with_modifiers("Left", &["Shift"]));
        assert!(!bridge.type_with_modifiers("c", &["Control"]));
        adapter.virtual_keyboard_available.set(false);
        assert!(!bridge.type_text("b"));
        assert!(!bridge.key("Return"));
        bridge.reset_keymap();
        assert_eq!(adapter.recorded().len(), 8);
    }

    #[test]
    fn a_runtime_without_the_types_answers_false() {
        let app_less = InputMethod::headless();
        // `connect` without a backend is not present; built here the same way through the props.
        app_less.present.set(false);
        let bridge = RuntimeBridge::on(&app_less);
        assert!(!bridge.present.get());
        assert!(!bridge.input_method_available.get());
        assert_eq!(bridge.input_method_reason.get(), "runtime");
        assert_eq!(bridge.virtual_keyboard_reason.get(), "runtime");
        assert!(!bridge.virtual_keyboard_available.get());
        assert!(!bridge.modifiers_available.get());
        assert!(!bridge.commit_text("a"));
        assert!(!bridge.type_text("a"));
        assert!(!bridge.key("Return"));
        assert!(app_less.recorded().is_empty());
    }
}
