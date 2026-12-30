// hyper-shell, no QML counterpart: the input method and the virtual keyboard the on-screen keyboard types through
// (the runtime's `InputMethod` and `VirtualKeyboard` of Quickshell.Wayland that HyperDE's dux-qt-runtime patch adds,
// as Modules/Keyboard/RuntimeBridge.qml reads them) (docs/SHELL-P4.md, "Service adapters").
//
// The interface has no Wayland types (HyperTK ARCHITECTURE.md section 2). Positions are byte offsets into
// `surrounding_text` as text-input-v3 gives them; the content hint and purpose are text-input-v3's numbers
// (`content_type::HINT_*`, `PURPOSES`). Named keys are the virtual keyboard's key names ("BackSpace", "Return", "Tab",
// "Left", "F5", "Page_Up", "space", ...), modifiers its names ("Shift", "Control", "Alt", "Super"). `serial` counts the
// dones, `cursor` is -1 without surrounding text. Nothing typed is ever logged.
//
// PORT: the shell runs inside HyperWM (docs/SHELL-P7.md section 7.3): `InputMethod::embedded(compositor)` follows
// `Compositor::text_input()` and the `TextInputChanged` events instead of a Wayland seat: the focused text field of a
// client becomes the props and signals (`activated`, `done`, `deactivated`), text goes through `text_input_commit`,
// `text_input_delete_surrounding` and `text_input_preedit`. Text typed with no focused text field of a client goes
// through HyperWM's virtual keyboard (`virtual_keyboard_type`, embed contract 1.9), a keyboard of the compositor's own
// whose keys reach any client (an Xwayland app, an app that never enables text input) and the shell's own fields; the
// named keys and shortcuts go through `virtual_keyboard_key` with the modifiers held. A compositor before 1.9
// (`NotSupported`) gets the earlier paths: the named keys through the classic dispatcher `sendshortcut MODS,KEY,`, and
// text with no focused field is dropped, the reason logged once ([`NO_TEXT_WITHOUT_FIELD`]). The calls go through the
// compositor's typed wrappers only, so a `NotSupported` answer is counted and logged once there; text a host cannot
// take is dropped (never logged). Headless (unit tests) every request is recorded and succeeds.
//
// Owner: shell-core (docs/SHELL-P4.md); the embedded implementation: shell-media (docs/SHELL-P7.md).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hypertk::embedded::contract::geometry::Rect;
use hypertk::embedded::contract::keyboard::HeldModifiers;
use hypertk::embedded::contract::text_input::{Preedit, TextInputState};
use hypertk::embedded::contract::{Event, HostError};
use hypertk::embedded::services::{Change, Compositor};
use hypertk::{Prop, Signal};

/// Why text typed with no focused text field goes nowhere (logged once per adapter).
pub const NO_TEXT_WITHOUT_FIELD: &str = "on-screen keyboard: text typed with no focused text field is dropped: the \
     compositor has no virtual keyboard (embed contract before 1.9)";

/// What the adapter is bound to.
enum Backend {
    /// Tests: requests recorded, the client's state fed.
    Headless { recorded: RefCell<Vec<String>> },
    /// Inside HyperWM: the compositor's text input (see `EmbeddedLink`).
    Embedded,
}

/// The compositor's text input followed by an embedded adapter (docs/SHELL-P7.md section 7.3).
struct EmbeddedLink {
    compositor: Compositor,
    /// The state of the focused field as last applied.
    last: RefCell<Option<TextInputState>>,
    /// The adapter edited the field (a commit or a deletion) and the next state of the field is its answer.
    own_edit: Cell<bool>,
    /// [`NO_TEXT_WITHOUT_FIELD`] was logged.
    told_no_field: Cell<bool>,
    /// The compositor's changes, followed while the adapter lives.
    _changes: RefCell<Option<hypertk::core::subscription::Subscription>>,
    /// The bell's `Event::BellSound` (`core::bell::follow`), set by `InputMethod::embedded` only.
    _bell: RefCell<Option<hypertk::core::subscription::Subscription>>,
}

/// The seat's input method and the virtual keyboard.
pub struct InputMethod {
    /// `present`: a backend exists (the runtime has the types).
    pub present: Prop<bool>,
    /// `InputMethod.available`: the compositor gave the shell the seat's input method.
    pub available: Prop<bool>,
    /// `InputMethod.unavailableReason` ("" while available).
    pub unavailable_reason: Prop<String>,
    /// `InputMethod.enabled`: the shell wants to be the seat's input method; false gives the seat back.
    pub enabled: Prop<bool>,
    /// `active`: a text input of a client is focused and enabled (between `activate` and `deactivate`).
    pub active: Prop<bool>,
    /// `contentHint` (text-input-v3's bits).
    pub content_hint: Prop<i32>,
    /// `contentPurpose` (text-input-v3's number).
    pub content_purpose: Prop<i32>,
    /// `surroundingText`.
    pub surrounding_text: Prop<String>,
    /// `cursor`: a byte offset into `surrounding_text`, -1 when the client gives none.
    pub cursor: Prop<i64>,
    /// `textChangeCause`: 0 input method, 1 other.
    pub text_change_cause: Prop<i32>,
    /// `serial`: the number of done events so far.
    pub serial: Prop<u32>,
    /// `VirtualKeyboard.available`.
    pub virtual_keyboard_available: Prop<bool>,
    /// `VirtualKeyboard.unavailableReason` ("" while available).
    pub virtual_keyboard_reason: Prop<String>,
    /// The virtual keyboard types with modifiers (`keyWithModifiers`, `typeWithModifiers`).
    pub modifiers_available: Prop<bool>,
    /// `activated`.
    pub activated: Signal<()>,
    /// `deactivated`.
    pub deactivated: Signal<()>,
    /// `done`: after the client's state (surrounding text, cursor, content type, cause) was applied.
    pub done: Signal<()>,
    /// The screen the focused text field is on (`OutputInfo::name`; empty while unknown).
    pub screen: Prop<String>,
    /// The focused text field's cursor rectangle in global logical coordinates, when the client sends it (embedded).
    pub cursor_rect: Prop<Option<Rect>>,
    backend: Backend,
    /// The compositor's text input; set by [`InputMethod::embedded`] and, in tests, on a headless adapter.
    link: RefCell<Option<Rc<EmbeddedLink>>>,
}

impl InputMethod {
    /// The adapter on the compositor of the embedded app running on this thread (docs/SHELL-P7.md section 7.3);
    /// without one (never in the `hyper-shell` binary, which is HyperWM) a headless adapter, logged.
    pub fn connect() -> Rc<InputMethod> {
        match hypertk::embedded::current() {
            Some(context) => InputMethod::embedded(context.compositor()),
            None => {
                log::warn!("input method: the shell does not run inside HyperWM: no text input");
                InputMethod::headless()
            }
        }
    }

    /// Without a compositor, for tests: `present`, available, the virtual keyboard with modifiers; every request is
    /// recorded (`recorded`) and succeeds; the client's side is fed with `feed_activate`, `feed_done`,
    /// `feed_deactivate`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn headless() -> Rc<InputMethod> {
        InputMethod::with_backend(
            Backend::Headless {
                recorded: RefCell::new(Vec::new()),
            },
            true,
        )
    }

    fn with_backend(backend: Backend, present: bool) -> Rc<InputMethod> {
        Rc::new(InputMethod {
            present: Prop::new(present),
            available: Prop::new(present),
            unavailable_reason: Prop::new(String::new()),
            enabled: Prop::new(true),
            active: Prop::new(false),
            content_hint: Prop::new(0),
            content_purpose: Prop::new(0),
            surrounding_text: Prop::new(String::new()),
            cursor: Prop::new(-1),
            text_change_cause: Prop::new(0),
            serial: Prop::new(0),
            screen: Prop::new(String::new()),
            cursor_rect: Prop::new(None),
            virtual_keyboard_available: Prop::new(present),
            virtual_keyboard_reason: Prop::new(String::new()),
            modifiers_available: Prop::new(present),
            activated: Signal::new(),
            deactivated: Signal::new(),
            done: Signal::new(),
            backend,
            link: RefCell::new(None),
        })
    }

    /// Headless: records a request and answers true; false embedded (the link takes the requests there).
    fn record(&self, entry: impl FnOnce() -> String) -> bool {
        match &self.backend {
            Backend::Headless { recorded } => {
                recorded.borrow_mut().push(entry());
                true
            }
            Backend::Embedded => false,
        }
    }

    /// `commitText(text)` followed by the input method's `commit`.
    pub fn commit_text(&self, text: &str) {
        match self.link() {
            Some(link) => link.commit_text(text),
            None => {
                self.record(|| format!("commit_string {text}"));
            }
        }
    }

    /// `deleteSurroundingText(before, after)` in bytes (applied with the next `commit`).
    pub fn delete_surrounding_text(&self, before: u32, after: u32) {
        match self.link() {
            Some(link) => link.delete_surrounding_text(before, after),
            None => {
                self.record(|| format!("delete_surrounding_text {before} {after}"));
            }
        }
    }

    /// `commit()`: the compositor's calls act at once, so there is nothing to commit inside HyperWM.
    pub fn commit(&self) {
        if self.link().is_none() {
            self.record(|| "commit".to_owned());
        }
    }

    /// `VirtualKeyboard.type(text)`: into the focused field; false without one ([`NO_TEXT_WITHOUT_FIELD`]).
    pub fn type_text(&self, text: &str) -> bool {
        match self.link() {
            Some(link) => link.type_text(text),
            None => self.record(|| format!("type {text}")),
        }
    }

    /// `VirtualKeyboard.key(name)`: a named key pressed and released; false when the compositor refuses it.
    pub fn key(&self, name: &str) -> bool {
        match self.link() {
            Some(link) => link.key(name, &[]),
            None => self.record(|| format!("key {name}")),
        }
    }

    /// `VirtualKeyboard.keyWithModifiers(name, modifiers)`: the key with the modifiers held; false without support.
    pub fn key_with_modifiers(&self, name: &str, modifiers: &[&str]) -> bool {
        match self.link() {
            Some(link) => link.key(name, modifiers),
            None => self.record(|| format!("key {}", chord(modifiers, name))),
        }
    }

    /// `VirtualKeyboard.typeWithModifiers(text, modifiers)`: a shortcut's character with the modifiers held; false
    /// without support.
    pub fn type_with_modifiers(&self, text: &str, modifiers: &[&str]) -> bool {
        match self.link() {
            Some(link) => link.type_with_modifiers(text, modifiers),
            None => self.record(|| format!("type {}", chord(modifiers, text))),
        }
    }

    /// `VirtualKeyboard.resetKeymap()`: the compositor's keys use its own keymap, so inside HyperWM no characters were
    /// added to one.
    pub fn reset_keymap(&self) {
        if self.link().is_none() {
            self.record(|| "reset_keymap".to_owned());
        }
    }

    /// The adapter inside HyperWM: the focused text field of a client from `Compositor::text_input()` and the
    /// `TextInputChanged` events, text and keys through the compositor's wrappers (docs/SHELL-P7.md section 7.3).
    pub fn embedded(compositor: &Compositor) -> Rc<InputMethod> {
        let adapter = InputMethod::with_backend(Backend::Embedded, true);
        adapter.enabled.set(false);
        adapter.follow(compositor);
        // The bell shares the adapter's lifetime: it is the embedded shell's first piece to follow the compositor.
        if let Some(link) = adapter.link() {
            *link._bell.borrow_mut() = Some(crate::core::bell::follow(compositor));
        }
        adapter
    }

    /// Follows `compositor`'s text input from now on: the adapter's requests go to it, and its field becomes the props.
    /// (`embedded` and, for the tests of the keyboard, a headless adapter.)
    pub(crate) fn follow(self: &Rc<Self>, compositor: &Compositor) {
        let link = Rc::new(EmbeddedLink {
            compositor: compositor.clone(),
            last: RefCell::new(None),
            own_edit: Cell::new(false),
            told_no_field: Cell::new(false),
            _changes: RefCell::new(None),
            _bell: RefCell::new(None),
        });
        self.available.set(true);
        self.unavailable_reason.set(String::new());
        self.virtual_keyboard_available.set(true);
        self.virtual_keyboard_reason.set(String::new());
        self.modifiers_available.set(true);
        *self.link.borrow_mut() = Some(link.clone());
        let weak = Rc::downgrade(self);
        let subscription = compositor.subscribe(move |change| {
            let relevant = match change {
                Change::Reset => true,
                Change::Event(Event::TextInputChanged(state)) => {
                    log::debug!(
                        "input method: TextInputChanged: {}",
                        describe_field(state.as_ref())
                    );
                    true
                }
                _ => false,
            };
            if relevant && let Some(adapter) = weak.upgrade() {
                adapter.apply_text_input();
            }
        });
        *link._changes.borrow_mut() = Some(subscription);
        self.apply_text_input();
    }

    /// The embedded link, while the adapter follows a compositor.
    fn link(&self) -> Option<Rc<EmbeddedLink>> {
        self.link.borrow().clone()
    }

    /// The compositor's text input into the props and signals: `activated` and `done` when a field gets the focus,
    /// `done` when its state changes, `deactivated` and `done` when it goes (another client's field: both in turn).
    fn apply_text_input(&self) {
        let Some(link) = self.link() else {
            return;
        };
        let next = link.compositor.text_input();
        let previous = link.last.borrow().clone();
        if previous == next {
            return;
        }
        log::debug!(
            "input method: the compositor's text input: {} (was {})",
            describe_field(next.as_ref()),
            describe_field(previous.as_ref())
        );
        *link.last.borrow_mut() = next.clone();
        let other_client = match (&previous, &next) {
            (Some(was), Some(now)) => was.window != now.window,
            _ => false,
        };
        if other_client {
            self.apply_field(&link, None, None);
            self.deactivated.emit(());
            self.done.emit(());
        }
        let was = previous.filter(|_| !other_client);
        self.apply_field(&link, was.as_ref(), next.as_ref());
        match (&was, &next) {
            (None, Some(_)) => self.activated.emit(()),
            (Some(_), None) => self.deactivated.emit(()),
            _ => {}
        }
        self.done.emit(());
    }

    /// The state of the field `now` (none: no field has the focus) into the props, in one batch; `was` is the state
    /// before, which decides the change's cause.
    fn apply_field(
        &self,
        link: &EmbeddedLink,
        was: Option<&TextInputState>,
        now: Option<&TextInputState>,
    ) {
        let serial = self.serial.get_untracked().wrapping_add(1);
        // A change the adapter's own edit made is the input method's (0); any other is the user's or the app's (1).
        let cause = if link.own_edit.replace(false) { 0 } else { 1 };
        let screen = now
            .and_then(|state| state.output)
            .and_then(|output| link.compositor.output(output))
            .map(|output| output.name)
            .unwrap_or_default();
        hypertk::batch(|| {
            self.active.set(now.is_some());
            match now {
                Some(state) => {
                    self.content_hint
                        .set(i32::try_from(state.hints.0).unwrap_or(i32::MAX));
                    self.content_purpose
                        .set(i32::try_from(state.purpose as u32).unwrap_or(i32::MAX));
                    match &state.surrounding {
                        Some(surrounding) => {
                            self.surrounding_text.set(surrounding.text.clone());
                            self.cursor.set(i64::from(surrounding.cursor));
                        }
                        None => {
                            self.surrounding_text.set(String::new());
                            self.cursor.set(-1);
                        }
                    }
                    if was.is_some() {
                        self.text_change_cause.set(cause);
                    }
                    self.cursor_rect.set(state.cursor_rect);
                }
                None => {
                    self.surrounding_text.set(String::new());
                    self.cursor.set(-1);
                    self.cursor_rect.set(None);
                }
            }
            self.screen.set(screen);
            self.serial.set(serial);
        });
    }

    /// Sets the preedit string of the focused field (`None` clears it): embedded only; the keyboard composes nothing
    /// today.
    #[allow(
        dead_code,
        reason = "the embedded input method's preedit request (docs/SHELL-P7.md section 7.3)"
    )]
    pub fn set_preedit(&self, text: Option<&str>) {
        if let Some(link) = self.link() {
            let preedit = text.filter(|text| !text.is_empty()).map(Preedit::new);
            if let Err(error) = link.compositor.text_input_preedit(preedit) {
                log::debug!("input method: preedit: {error}");
            }
        }
    }

    /// Headless: the requests, in order (`commit_string TEXT`, `delete_surrounding_text B A`, `commit`, `type TEXT`,
    /// `key NAME`, `key Shift+Control+NAME`, `type Control+c`, `reset_keymap`).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn recorded(&self) -> Vec<String> {
        match &self.backend {
            Backend::Headless { recorded } => recorded.borrow().clone(),
            Backend::Embedded => Vec::new(),
        }
    }

    /// Headless: a client's text input is activated with that state, then a done event (`activated`, then `done`).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_activate(&self, hint: i32, purpose: i32, text: &str, cursor: i64) {
        self.active.set(true);
        self.content_hint.set(hint);
        self.content_purpose.set(purpose);
        self.surrounding_text.set(text.to_owned());
        self.cursor.set(cursor);
        self.activated.emit(());
        self.serial.set(self.serial.get_untracked() + 1);
        self.done.emit(());
    }

    /// Headless: a done event with a new state (`cause` 1: the user moved the cursor).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_done(&self, hint: i32, purpose: i32, text: &str, cursor: i64, cause: i32) {
        self.content_hint.set(hint);
        self.content_purpose.set(purpose);
        self.surrounding_text.set(text.to_owned());
        self.cursor.set(cursor);
        self.text_change_cause.set(cause);
        self.serial.set(self.serial.get_untracked() + 1);
        self.done.emit(());
    }

    /// Headless: the text input is deactivated.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_deactivate(&self) {
        self.active.set(false);
        self.deactivated.emit(());
    }
}

impl EmbeddedLink {
    /// `text_input_commit`: the text into the focused field (a host that cannot take it drops it; the compositor's
    /// wrapper logged that once).
    fn commit_text(&self, text: &str) {
        match self.compositor.text_input_commit(text) {
            Ok(()) => self.own_edit.set(true),
            Err(error) => log::debug!("input method: a commit of {} bytes: {error}", text.len()),
        }
    }

    /// `text_input_delete_surrounding`: bytes around the cursor.
    fn delete_surrounding_text(&self, before: u32, after: u32) {
        match self.compositor.text_input_delete_surrounding(before, after) {
            Ok(()) => self.own_edit.set(true),
            Err(error) => {
                log::debug!("input method: delete_surrounding_text {before} {after}: {error}");
            }
        }
    }

    /// Whether a text field of a client has the focus.
    fn has_field(&self) -> bool {
        self.last.borrow().is_some()
    }

    /// `VirtualKeyboard.type(text)`: a focused text field of a client takes it as a commit; with none, HyperWM's
    /// virtual keyboard types it into whatever has the keyboard (contract 1.9: an Xwayland app, an app without text
    /// input, a field of the shell). A compositor without the virtual keyboard drops it ([`NO_TEXT_WITHOUT_FIELD`],
    /// logged once).
    fn type_text(&self, text: &str) -> bool {
        if self.has_field() {
            self.commit_text(text);
            return true;
        }
        match self.compositor.virtual_keyboard_type(text) {
            Ok(()) => true,
            Err(HostError::NotSupported(_)) => {
                if !self.told_no_field.replace(true) {
                    log::info!("{NO_TEXT_WITHOUT_FIELD}");
                }
                false
            }
            Err(error) => {
                log::debug!("input method: typing {} bytes: {error}", text.len());
                false
            }
        }
    }

    /// A named key, with modifiers held ([`EmbeddedLink::virtual_key`]). Backspace in a client's text field goes
    /// through HyperWM's virtual keyboard too, as the key every client takes alike (a selection, the character before
    /// the cursor, repeats): text-input-v1, which Chromium speaks, applies a `delete_surrounding_text` only together
    /// with a following `commit_string`, so a deletion through the input method did nothing at first and then deleted
    /// around the cursor with the next text typed. Without the virtual keyboard (a compositor before contract 1.9) it
    /// is declined there, for the caller's `delete_surrounding_text`.
    fn key(&self, name: &str, modifiers: &[&str]) -> bool {
        if name == "BackSpace" && modifiers.is_empty() && self.has_field() {
            let Ok(held) = held_modifiers(modifiers) else {
                return false;
            };
            return match self.compositor.virtual_keyboard_key(name, held) {
                Ok(()) => true,
                Err(HostError::NotSupported(_)) => false,
                Err(error) => {
                    log::debug!("input method: virtual key {name}: {error}");
                    false
                }
            };
        }
        self.virtual_key(name, modifiers)
    }

    /// `VirtualKeyboard.typeWithModifiers(text, modifiers)`: a shortcut's letter or digit with the modifiers held.
    fn type_with_modifiers(&self, text: &str, modifiers: &[&str]) -> bool {
        let mut chars = text.chars();
        let (Some(character), None) = (chars.next(), chars.next()) else {
            return false;
        };
        if !character.is_ascii_alphanumeric() {
            return false;
        }
        self.virtual_key(&character.to_ascii_lowercase().to_string(), modifiers)
    }

    /// The key named `name` (an XKB keysym name: the virtual keyboard's key names, a shortcut's letter or digit) with
    /// `modifiers` held: HyperWM's virtual keyboard (contract 1.9), which reaches whatever has the keyboard also
    /// without a physical keyboard; a compositor before it gets the classic `sendshortcut MODS,KEY,` (the focused
    /// window).
    fn virtual_key(&self, name: &str, modifiers: &[&str]) -> bool {
        let Ok(held) = held_modifiers(modifiers) else {
            return false;
        };
        match self.compositor.virtual_keyboard_key(name, held) {
            Ok(()) => true,
            Err(HostError::NotSupported(_)) => {
                let Ok(mods) = modifier_names(modifiers) else {
                    return false;
                };
                self.send_shortcut(&mods, name)
            }
            Err(error) => {
                log::debug!("input method: virtual key {name}: {error}");
                false
            }
        }
    }

    fn send_shortcut(&self, mods: &str, key: &str) -> bool {
        match self
            .compositor
            .dispatch("sendshortcut", &format!("{mods},{key},"))
        {
            Ok(_) => true,
            Err(error) => {
                log::debug!("input method: virtual key {key}: {error}");
                false
            }
        }
    }
}

/// A text field's state for the log: its window, output, purpose and hints, and the lengths of its surrounding text
/// and cursor position (nothing typed is ever logged).
fn describe_field(state: Option<&TextInputState>) -> String {
    let Some(state) = state else {
        return "no field".to_owned();
    };
    let window = state
        .window
        .map_or_else(|| "none".to_owned(), |window| format!("{:#x}", window.0));
    let output = state
        .output
        .map_or_else(|| "none".to_owned(), |output| output.0.to_string());
    let surrounding = state.surrounding.as_ref().map_or_else(
        || "none".to_owned(),
        |surrounding| format!("{} bytes", surrounding.text.len()),
    );
    format!(
        "field of window {window} on output {output}, purpose {}, hints {:#x}, surrounding text {surrounding}",
        state.purpose as u32, state.hints.0
    )
}

/// The virtual keyboard's modifiers (`Shift`, `Control`, `Alt`, `Super`) as the modifiers HyperWM's virtual keyboard
/// holds around a key (contract 1.9); `Err` for an unknown name.
fn held_modifiers(modifiers: &[&str]) -> Result<HeldModifiers, ()> {
    modifiers
        .iter()
        .try_fold(HeldModifiers::NONE, |held, name| match *name {
            "Shift" => Ok(held | HeldModifiers::SHIFT),
            "Control" => Ok(held | HeldModifiers::CONTROL),
            "Alt" => Ok(held | HeldModifiers::ALT),
            "Super" => Ok(held | HeldModifiers::LOGO),
            _ => Err(()),
        })
}

/// The classic dispatchers' names of the virtual keyboard's modifiers (`Shift`, `Control`, `Alt`, `Super`), space
/// separated.
fn modifier_names(modifiers: &[&str]) -> Result<String, ()> {
    let names = modifiers
        .iter()
        .map(|name| match *name {
            "Shift" => Ok("SHIFT"),
            "Control" => Ok("CTRL"),
            "Alt" => Ok("ALT"),
            "Super" => Ok("SUPER"),
            _ => Err(()),
        })
        .collect::<Result<Vec<_>, ()>>()?;
    Ok(names.join(" "))
}

/// `Shift+Control+name`: the modifiers in their order, then the key or text.
fn chord(modifiers: &[&str], last: &str) -> String {
    let mut parts: Vec<&str> = modifiers.to_vec();
    parts.push(last);
    parts.join("+")
}

/// A recording host and compositor service for the tests of the embedded adapter and of the modules that read the
/// compositor (the keyboard, the rotation, the desktop's gestures).
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use hypertk::embedded::contract::dispatch::{DispatchOutcome, DispatchResult};
    use hypertk::embedded::contract::keyboard::HeldModifiers;
    use hypertk::embedded::contract::output::OutputInfo;
    use hypertk::embedded::contract::text_input::Preedit;
    use hypertk::embedded::contract::{Host, HostError, OutputId, Snapshot};
    use hypertk::embedded::services::Compositor;

    /// A host that records the calls the shell makes and answers `NotSupported` on request.
    #[derive(Default)]
    pub(crate) struct RecordingHost {
        calls: RefCell<Vec<String>>,
        /// Every call answers `NotSupported` (dispatchers an error) while set.
        pub(crate) unsupported: Cell<bool>,
        /// The host has contract 1.9's virtual keyboard (recorded); without it those calls answer `NotSupported`
        /// unrecorded, as a host before 1.9 does.
        pub(crate) virtual_keyboard: Cell<bool>,
    }

    impl RecordingHost {
        /// The calls so far, as `method args`.
        pub(crate) fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }

        fn answer(&self, method: &'static str) -> Result<(), HostError> {
            if self.unsupported.get() {
                Err(HostError::NotSupported(method))
            } else {
                Ok(())
            }
        }
    }

    impl Host for RecordingHost {
        fn dispatch(&self, dispatcher: &str, argument: &str) -> DispatchResult {
            self.record(format!("dispatch {dispatcher} {argument}"));
            if self.unsupported.get() {
                Err("dispatchers are not supported".into())
            } else {
                Ok(DispatchOutcome::new())
            }
        }

        fn text_input_commit(&self, text: &str) -> Result<(), HostError> {
            self.record(format!("text_input_commit {text}"));
            self.answer("text_input_commit")
        }

        fn text_input_preedit(&self, preedit: Option<Preedit>) -> Result<(), HostError> {
            self.record(format!(
                "text_input_preedit {}",
                preedit.map_or_else(|| "-".to_owned(), |preedit| preedit.text)
            ));
            self.answer("text_input_preedit")
        }

        fn text_input_delete_surrounding(&self, before: u32, after: u32) -> Result<(), HostError> {
            self.record(format!("text_input_delete_surrounding {before} {after}"));
            self.answer("text_input_delete_surrounding")
        }

        fn virtual_keyboard_type(&self, text: &str) -> Result<(), HostError> {
            if !self.virtual_keyboard.get() {
                return Err(HostError::NotSupported("virtual_keyboard_type"));
            }
            self.record(format!("virtual_keyboard_type {text}"));
            self.answer("virtual_keyboard_type")
        }

        fn virtual_keyboard_key(
            &self,
            keysym: &str,
            modifiers: HeldModifiers,
        ) -> Result<(), HostError> {
            if !self.virtual_keyboard.get() {
                return Err(HostError::NotSupported("virtual_keyboard_key"));
            }
            let held: Vec<&str> = [
                (HeldModifiers::SHIFT, "shift"),
                (HeldModifiers::CONTROL, "control"),
                (HeldModifiers::ALT, "alt"),
                (HeldModifiers::LOGO, "logo"),
            ]
            .into_iter()
            .filter(|(flag, _)| modifiers.contains(*flag))
            .map(|(_, name)| name)
            .collect();
            self.record(format!(
                "virtual_keyboard_key {keysym} [{}]",
                held.join(" ")
            ));
            self.answer("virtual_keyboard_key")
        }

        fn set_rotation_lock(&self, locked: bool) -> Result<(), HostError> {
            self.record(format!("set_rotation_lock {locked}"));
            self.answer("set_rotation_lock")
        }
    }

    /// An output the snapshot lists: id, name, position and logical size.
    pub(crate) fn output(
        id: i64,
        name: &str,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> OutputInfo {
        let mut output = OutputInfo::default();
        output.id = OutputId(id);
        output.name = name.to_owned();
        output.position.x = x;
        output.position.y = y;
        output.logical_size.width = width;
        output.logical_size.height = height;
        output
    }

    /// A compositor service over a recording host, starting from `snapshot`.
    pub(crate) fn compositor(snapshot: Snapshot) -> (Rc<RecordingHost>, Compositor) {
        let host = Rc::new(RecordingHost::default());
        let compositor = Compositor::new(host.clone(), snapshot);
        (host, compositor)
    }

    /// A snapshot with two outputs, `HTK-1` (id 1) and `HTK-2` (id 2, to its right).
    pub(crate) fn two_outputs() -> Snapshot {
        let mut snapshot = Snapshot::default();
        snapshot.outputs = vec![
            output(1, "HTK-1", 0.0, 0.0, 1280.0, 720.0),
            output(2, "HTK-2", 1280.0, 0.0, 1920.0, 1080.0),
        ];
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use hypertk::embedded::contract::text_input::{
        ContentHints, ContentPurpose, SurroundingText, TextInputState,
    };
    use hypertk::embedded::contract::{Event, OutputId, WindowId};

    use super::testing::{RecordingHost, compositor, two_outputs};
    use super::*;

    /// The adapter's signals, recorded.
    fn record(
        adapter: &InputMethod,
    ) -> (Rc<RefCell<Vec<&'static str>>>, Vec<hypertk::Subscription>) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let push = |name: &'static str| {
            let log = log.clone();
            move |_: &()| log.borrow_mut().push(name)
        };
        let subscriptions = vec![
            adapter.activated.connect(push("activated")),
            adapter.deactivated.connect(push("deactivated")),
            adapter.done.connect(push("done")),
        ];
        (log, subscriptions)
    }

    fn field(window: u64, text: &str, cursor: u32) -> TextInputState {
        let mut state = TextInputState::default();
        state.window = Some(WindowId(window));
        state.purpose = ContentPurpose::Email;
        state.hints = ContentHints::AUTO_CAPITALIZATION;
        let mut surrounding = SurroundingText::default();
        surrounding.text = text.to_owned();
        surrounding.cursor = cursor;
        surrounding.anchor = cursor;
        state.surrounding = Some(surrounding);
        state.output = Some(OutputId(2));
        state
    }

    #[test]
    fn the_logged_field_names_its_window_and_output_but_never_its_text() {
        let line = describe_field(Some(&field(0x2a, "secret words", 6)));
        assert_eq!(
            line,
            format!(
                "field of window 0x2a on output 2, purpose 6, hints {:#x}, surrounding text 12 bytes",
                ContentHints::AUTO_CAPITALIZATION.0
            )
        );
        assert!(!line.contains("secret"));
        assert_eq!(describe_field(None), "no field");
    }

    fn focus(compositor: &Compositor, state: Option<TextInputState>) {
        compositor.handle_event(&Event::TextInputChanged(state));
    }

    fn adapter() -> (Rc<RecordingHost>, Compositor, Rc<InputMethod>) {
        let (host, compositor) = compositor(two_outputs());
        let adapter = InputMethod::embedded(&compositor);
        (host, compositor, adapter)
    }

    #[test]
    fn the_focused_text_field_becomes_the_props_and_signals_of_the_seats_input_method() {
        let (_host, compositor, adapter) = adapter();
        let (log, _subscriptions) = record(&adapter);
        assert!(adapter.present.get() && adapter.available.get());
        assert!(!adapter.active.get());

        focus(&compositor, Some(field(7, "hello", 5)));
        assert!(adapter.active.get());
        // text-input-v3's numbers: email is purpose 6, auto-capitalization hint 4.
        assert_eq!(adapter.content_purpose.get(), 6);
        assert_eq!(adapter.content_hint.get(), 4);
        assert_eq!(adapter.surrounding_text.get(), "hello");
        assert_eq!(adapter.cursor.get(), 5);
        assert_eq!(adapter.serial.get(), 1);
        // The output the field is on places the keyboard.
        assert_eq!(adapter.screen.get(), "HTK-2");
        assert_eq!(*log.borrow(), ["activated", "done"]);

        // The text changed by the user: a done, no activation, cause "other".
        focus(&compositor, Some(field(7, "hello w", 7)));
        assert_eq!(*log.borrow(), ["activated", "done", "done"]);
        assert_eq!(adapter.serial.get(), 2);
        assert_eq!(adapter.text_change_cause.get(), 1);
        assert_eq!(adapter.cursor.get(), 7);

        // Another client's field: the first deactivates, then the new one activates.
        log.borrow_mut().clear();
        focus(&compositor, Some(field(8, "", 0)));
        assert_eq!(*log.borrow(), ["deactivated", "done", "activated", "done"]);
        assert!(adapter.active.get());

        // No field: deactivated.
        log.borrow_mut().clear();
        focus(&compositor, None);
        assert_eq!(*log.borrow(), ["deactivated", "done"]);
        assert!(!adapter.active.get());
        assert_eq!(adapter.cursor.get(), -1);
        assert_eq!(adapter.screen.get(), "");

        // The same state again changes nothing.
        log.borrow_mut().clear();
        focus(&compositor, None);
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn a_field_the_compositor_already_has_when_the_adapter_starts_is_active_at_once() {
        let mut snapshot = two_outputs();
        snapshot.text_input = Some(field(3, "abc", 3));
        let (_host, compositor) = compositor(snapshot);
        let adapter = InputMethod::embedded(&compositor);
        assert!(adapter.active.get());
        assert_eq!(adapter.surrounding_text.get(), "abc");
        assert_eq!(adapter.screen.get(), "HTK-2");
    }

    #[test]
    fn text_deletions_and_preedit_go_through_the_compositors_wrappers() {
        let (host, compositor, adapter) = adapter();
        focus(&compositor, Some(field(7, "ab", 2)));
        adapter.commit_text("é");
        adapter.delete_surrounding_text(1, 0);
        // The host's calls act at once: there is nothing to commit.
        adapter.commit();
        adapter.set_preedit(Some("ka"));
        adapter.set_preedit(None);
        assert_eq!(
            host.calls(),
            [
                "text_input_commit é",
                "text_input_delete_surrounding 1 0",
                "text_input_preedit ka",
                "text_input_preedit -",
            ]
        );

        // The next state after the adapter's own edit is its answer: cause 0 (the input method).
        focus(&compositor, Some(field(7, "abé", 4)));
        assert_eq!(adapter.text_change_cause.get(), 0);
        focus(&compositor, Some(field(7, "abé!", 5)));
        assert_eq!(adapter.text_change_cause.get(), 1);
    }

    #[test]
    fn with_the_virtual_keyboard_text_and_keys_reach_any_app() {
        let (host, compositor, adapter) = adapter();
        host.virtual_keyboard.set(true);
        // No text field of a client: the text and the keys go through HyperWM's virtual keyboard (contract 1.9), so
        // that an app without text input (an Xwayland app) gets them too.
        assert!(adapter.type_text("zaż"));
        assert!(adapter.key("Return"));
        assert!(adapter.key("BackSpace"));
        assert!(adapter.key_with_modifiers("Left", &["Control", "Shift"]));
        assert!(adapter.type_with_modifiers("A", &["Control"]));
        assert!(adapter.key_with_modifiers("Tab", &["Alt", "Super"]));
        // An unknown modifier and a shortcut of something other than a letter or digit are refused.
        assert!(!adapter.key_with_modifiers("a", &["Hyper"]));
        assert!(!adapter.type_with_modifiers("é", &["Control"]));
        // A focused field takes the text as before, and Backspace as the key, as any client takes it.
        focus(&compositor, Some(field(7, "ab", 2)));
        assert!(adapter.type_text("c"));
        assert!(adapter.key("BackSpace"));
        assert_eq!(
            host.calls(),
            [
                "virtual_keyboard_type zaż",
                "virtual_keyboard_key Return []",
                "virtual_keyboard_key BackSpace []",
                "virtual_keyboard_key Left [shift control]",
                "virtual_keyboard_key a [control]",
                "virtual_keyboard_key Tab [alt logo]",
                "text_input_commit c",
                "virtual_keyboard_key BackSpace []",
            ]
        );
        assert_eq!(compositor.not_supported_count("virtual_keyboard_type"), 0);
    }

    #[test]
    fn named_keys_without_a_field_go_through_the_virtual_key_path() {
        // A compositor before contract 1.9 (no virtual keyboard): the classic `sendshortcut`.
        let (host, _compositor, adapter) = adapter();
        assert!(adapter.key("Tab"));
        assert!(adapter.key("BackSpace"));
        assert!(adapter.key_with_modifiers("Left", &["Control", "Shift"]));
        assert!(adapter.type_with_modifiers("C", &["Control"]));
        // Text has no key path without a field, and an unknown modifier is refused.
        assert!(!adapter.type_text("x"));
        assert!(!adapter.key_with_modifiers("a", &["Hyper"]));
        assert!(!adapter.type_with_modifiers("é", &["Control"]));
        adapter.reset_keymap();
        assert_eq!(
            host.calls(),
            [
                "dispatch sendshortcut ,Tab,",
                "dispatch sendshortcut ,BackSpace,",
                "dispatch sendshortcut CTRL SHIFT,Left,",
                "dispatch sendshortcut CTRL,c,",
            ]
        );
    }

    #[test]
    fn text_without_a_field_is_refused_and_the_missing_call_logged_once() {
        use crate::dialogs::dialogs::test_support::{capture_logs, captured_logs};
        let captured = capture_logs();
        let (host, _compositor, adapter) = adapter();
        assert!(!adapter.type_text("x"));
        assert!(!adapter.type_text("y"));
        assert!(host.calls().is_empty(), "nothing typed goes anywhere");
        if captured {
            let lines: Vec<String> = captured_logs()
                .into_iter()
                .filter(|line| line.contains(NO_TEXT_WITHOUT_FIELD))
                .collect();
            assert_eq!(lines.len(), 1, "{lines:?}");
        } else {
            println!("skipped: another logger is installed, the log lines are not seen");
        }
    }

    #[test]
    fn a_field_takes_text_and_backspace_through_the_input_path() {
        let (host, compositor, adapter) = adapter();
        focus(&compositor, Some(field(7, "ab", 2)));
        assert!(adapter.type_text("c"));
        // Without the virtual keyboard Backspace is declined, so that the caller deletes through
        // `delete_surrounding_text`.
        assert!(!adapter.key("BackSpace"));
        assert!(adapter.key("Return"));
        assert_eq!(
            host.calls(),
            ["text_input_commit c", "dispatch sendshortcut ,Return,"]
        );
    }

    #[test]
    fn a_host_without_text_input_drops_the_text_and_counts_it_once() {
        let (host, compositor, adapter) = adapter();
        host.unsupported.set(true);
        focus(&compositor, Some(field(7, "", 0)));
        adapter.commit_text("secret");
        adapter.commit_text("more");
        adapter.delete_surrounding_text(1, 0);
        assert_eq!(compositor.not_supported_count("text_input_commit"), 2);
        assert_eq!(
            compositor.not_supported_count("text_input_delete_surrounding"),
            1
        );
        // The keys: the dispatcher's error is a plain refusal.
        assert!(!adapter.key("Tab"));
        // A refused commit is no edit of ours.
        focus(&compositor, Some(field(7, "x", 1)));
        assert_eq!(adapter.text_change_cause.get(), 1);
    }
}
