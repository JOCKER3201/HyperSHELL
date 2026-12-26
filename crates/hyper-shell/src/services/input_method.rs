// hyper-shell, no QML counterpart: the input method and the virtual keyboard the on-screen keyboard types through
// (the runtime's `InputMethod` and `VirtualKeyboard` of Quickshell.Wayland that HyperDE's dux-qt-runtime patch adds:
// zwp_input_method_v2 and zwp_virtual_keyboard_v1, as Modules/Keyboard/RuntimeBridge.qml reads them), bound to
// hypertk-svc-wayland's input method and virtual keyboard (docs/SHELL-P4.md, "Service adapters").
//
// The interface has no Wayland types (HyperTK ARCHITECTURE.md section 2): the embedded backend (P7) implements the same
// adapter with calls into the compositor. Positions are byte offsets into `surrounding_text` as text-input-v3 gives
// them; the content hint and purpose are text-input-v3's numbers (`content_type::HINT_*`, `PURPOSES`). Named keys are
// the virtual keyboard's key names ("BackSpace", "Return", "Tab", "Left", "F5", "Page_Up", "space", ...), modifiers
// its names ("Shift", "Control", "Alt", "Super"). The seat's input method is bound only while `enabled` (tablet mode):
// outside it the seat is left to another input method (fcitx5, IBus).
//
// Bound to hypertk-svc-wayland's `InputMethod` and `VirtualKeyboard` on the app's connection, globals and seat. Both
// are made the first time `enabled` turns true (the virtual keyboard also at its first key) (the keyboard's runtime bridge binds it to tablet mode), so that a shell
// outside tablet mode never asks for the seat's input method; `enabled` starts false here (the runtime's object, which
// the QML touches only once its bridge is loaded, is not there before either). Until then the availability says
// "disabled" (or "protocol" without the compositor's global, "seat" without a seat). After each `done` the applied
// state goes into the props in one batch, then `activated`/`deactivated` and `done` are emitted; `serial` counts the
// dones, `cursor` is -1 without surrounding text. Requests while unavailable or inactive return false or do nothing
// (the services log their refusals; nothing typed is ever logged).
//
// Owner: shell-core (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hypertk::{App, Prop, Signal, Subscription};
use hypertk_svc_wayland::{
    Availability, ChangeCause, InputMethodEvent, Modifiers, NamedKey, VirtualKeyboard,
};

/// The compositor's globals the two services bind.
const INPUT_METHOD_MANAGER: &str = "zwp_input_method_manager_v2";
const VIRTUAL_KEYBOARD_MANAGER: &str = "zwp_virtual_keyboard_manager_v1";

/// A service of the backend: not asked for yet, made, or failed (the failure is in the availability props).
enum Slot<T> {
    Unmade,
    Made {
        service: T,
        _events: hypertk_svc_wayland::Subscription,
    },
    Failed,
}

impl<T: Clone> Slot<T> {
    fn get(&self) -> Option<T> {
        match self {
            Slot::Made { service, .. } => Some(service.clone()),
            Slot::Unmade | Slot::Failed => None,
        }
    }
}

/// What the adapter is bound to.
enum Backend {
    /// hypertk-svc-wayland on the app's connection.
    Service {
        app: App,
        /// The input method, made on the first `enabled`.
        input_method: RefCell<Slot<hypertk_svc_wayland::InputMethod>>,
        /// The virtual keyboard, made on the first `enabled` or the first key typed.
        virtual_keyboard: RefCell<Slot<VirtualKeyboard>>,
        /// `enabled` → `set_enabled`.
        _enabled: RefCell<Option<Subscription>>,
    },
    /// Tests: requests recorded, the client's state fed.
    Headless { recorded: RefCell<Vec<String>> },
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
    backend: Backend,
    /// The adapter itself, for the services' subscriptions.
    this: Weak<InputMethod>,
}

/// The reason of an unavailable input method the QML runtime gives before its object exists: no global (`"protocol"`),
/// no seat (`"seat"`), else not enabled (`"disabled"`).
fn reason_before_binding(app: &App) -> &'static str {
    if app.globals().find(INPUT_METHOD_MANAGER).is_none() {
        "protocol"
    } else if app.seat().wl_seat().is_none() {
        "seat"
    } else {
        "disabled"
    }
}

/// The virtual keyboard's reason before it exists: `"protocol"` without the global, `"seat"` without a seat, else none.
fn virtual_keyboard_reason_before_binding(app: &App) -> &'static str {
    if app.globals().find(VIRTUAL_KEYBOARD_MANAGER).is_none() {
        "protocol"
    } else if app.seat().wl_seat().is_none() {
        "seat"
    } else {
        ""
    }
}

/// The runtime's name for a service that could not be made: `"protocol"` without the global, `"gone"` when the
/// connection failed, the error's text otherwise (logged).
fn reason_of_error(what: &str, error: &hypertk_svc_wayland::Error) -> String {
    match error {
        hypertk_svc_wayland::Error::Bind(_) => "protocol".to_owned(),
        hypertk_svc_wayland::Error::Gone => "gone".to_owned(),
        other => {
            log::warn!("input method: the {what} cannot be made: {other}");
            other.to_string()
        }
    }
}

impl InputMethod {
    /// The adapter on the app's connection (the services are made the first time `enabled` turns true).
    pub fn connect(app: &App) -> Rc<InputMethod> {
        let adapter = InputMethod::with_backend(
            Backend::Service {
                app: app.clone(),
                input_method: RefCell::new(Slot::Unmade),
                virtual_keyboard: RefCell::new(Slot::Unmade),
                _enabled: RefCell::new(None),
            },
            true,
        );
        // Not the seat's input method until asked (see the file's header).
        adapter.enabled.set(false);
        adapter.available.set(false);
        adapter
            .unavailable_reason
            .set(reason_before_binding(app).to_owned());
        let vk_reason = virtual_keyboard_reason_before_binding(app);
        adapter.virtual_keyboard_available.set(vk_reason.is_empty());
        adapter.virtual_keyboard_reason.set(vk_reason.to_owned());
        adapter.modifiers_available.set(vk_reason.is_empty());
        if let Backend::Service { _enabled, .. } = &adapter.backend {
            let weak = Rc::downgrade(&adapter);
            *_enabled.borrow_mut() = Some(adapter.enabled.on_change(move |enabled| {
                if let Some(adapter) = weak.upgrade() {
                    adapter.apply_enabled(*enabled);
                }
            }));
        }
        adapter
    }

    /// `enabled` changed: the services are made on the first `true`, then `set_enabled` follows it.
    fn apply_enabled(&self, enabled: bool) {
        if enabled {
            self.bind_input_method();
            self.bind_virtual_keyboard();
        }
        if let Some(input_method) = self.service_input_method() {
            input_method.set_enabled(enabled);
            self.apply_availability(input_method.availability());
        }
    }

    /// Makes the input method once (only while `enabled`: it asks for the seat's input method at once).
    fn bind_input_method(&self) {
        let Backend::Service {
            app, input_method, ..
        } = &self.backend
        else {
            return;
        };
        if !matches!(*input_method.borrow(), Slot::Unmade) {
            return;
        }
        let Some(seat) = app.seat().wl_seat() else {
            *input_method.borrow_mut() = Slot::Failed;
            return;
        };
        let made = hypertk_svc_wayland::InputMethod::new(&app.connection(), &app.globals(), &seat);
        *input_method.borrow_mut() = match made {
            Ok(service) => {
                self.apply_availability(service.availability());
                let weak = self.this.clone();
                let subscription = service.subscribe(move |event| {
                    if let Some(adapter) = weak.upgrade() {
                        adapter.on_input_method_event(event);
                    }
                });
                Slot::Made {
                    service,
                    _events: subscription,
                }
            }
            Err(error) => {
                self.available.set(false);
                self.unavailable_reason
                    .set(reason_of_error("input method", &error));
                Slot::Failed
            }
        };
    }

    /// Makes the virtual keyboard once.
    fn bind_virtual_keyboard(&self) {
        let Backend::Service {
            app,
            virtual_keyboard,
            ..
        } = &self.backend
        else {
            return;
        };
        if !matches!(*virtual_keyboard.borrow(), Slot::Unmade) {
            return;
        }
        let Some(seat) = app.seat().wl_seat() else {
            *virtual_keyboard.borrow_mut() = Slot::Failed;
            return;
        };
        let made = VirtualKeyboard::new(&app.connection(), &app.globals(), &seat);
        *virtual_keyboard.borrow_mut() = match made {
            Ok(service) => {
                self.apply_virtual_keyboard_availability(service.is_available());
                let weak = self.this.clone();
                let subscription = service.subscribe(move |available| {
                    if let Some(adapter) = weak.upgrade() {
                        adapter.apply_virtual_keyboard_availability(*available);
                    }
                });
                Slot::Made {
                    service,
                    _events: subscription,
                }
            }
            Err(error) => {
                self.virtual_keyboard_available.set(false);
                self.virtual_keyboard_reason
                    .set(reason_of_error("virtual keyboard", &error));
                self.modifiers_available.set(false);
                Slot::Failed
            }
        };
    }

    /// The virtual keyboard's availability into its props (its types have modifiers whenever it types).
    fn apply_virtual_keyboard_availability(&self, available: bool) {
        self.virtual_keyboard_available.set(available);
        self.virtual_keyboard_reason.set(if available {
            String::new()
        } else {
            "gone".to_owned()
        });
        self.modifiers_available.set(available);
    }

    /// The service's input method, once made.
    fn service_input_method(&self) -> Option<hypertk_svc_wayland::InputMethod> {
        match &self.backend {
            Backend::Service { input_method, .. } => input_method.borrow().get(),
            Backend::Headless { .. } => None,
        }
    }

    /// The service's virtual keyboard while it types, made on first use when it is not yet.
    fn service_virtual_keyboard(&self) -> Option<VirtualKeyboard> {
        self.bind_virtual_keyboard();
        match &self.backend {
            Backend::Service {
                virtual_keyboard, ..
            } => virtual_keyboard
                .borrow()
                .get()
                .filter(VirtualKeyboard::is_available),
            Backend::Headless { .. } => None,
        }
    }

    /// The availability into `available` and `unavailable_reason`.
    fn apply_availability(&self, availability: Availability) {
        match availability {
            Availability::Available => {
                self.available.set(true);
                self.unavailable_reason.set(String::new());
            }
            Availability::Unavailable(reason) => {
                self.available.set(false);
                self.unavailable_reason.set(reason.as_str().to_owned());
            }
        }
    }

    /// An event of the service: the availability, or the state after a `done` in one batch and then the signals.
    fn on_input_method_event(&self, event: &InputMethodEvent) {
        let Some(input_method) = self.service_input_method() else {
            return;
        };
        match event {
            InputMethodEvent::Availability(availability) => self.apply_availability(*availability),
            // The service applies the state before it sends `Activated`, `Deactivated` and `Done` (in that order, for
            // one `done`): the props follow at the first of them, so that handlers of `activated` read the new state.
            InputMethodEvent::Activated => {
                self.apply_state(&input_method);
                self.activated.emit(());
            }
            InputMethodEvent::Deactivated => {
                self.apply_state(&input_method);
                self.deactivated.emit(());
            }
            InputMethodEvent::Done(_) => {
                self.apply_state(&input_method);
                self.done.emit(());
            }
        }
    }

    /// The service's applied state into the props, in one batch.
    fn apply_state(&self, input_method: &hypertk_svc_wayland::InputMethod) {
        {
            {
                let state = input_method.state();
                hypertk::batch(|| {
                    self.active.set(state.active);
                    self.content_hint
                        .set(i32::try_from(state.content_hint.0).unwrap_or(i32::MAX));
                    self.content_purpose
                        .set(i32::try_from(state.content_purpose.0).unwrap_or(i32::MAX));
                    match &state.surrounding_text {
                        Some(surrounding) => {
                            self.surrounding_text.set(surrounding.text.clone());
                            self.cursor.set(i64::from(surrounding.cursor));
                        }
                        None => {
                            self.surrounding_text.set(String::new());
                            self.cursor.set(-1);
                        }
                    }
                    self.text_change_cause.set(match state.text_change_cause {
                        ChangeCause::InputMethod => 0,
                        ChangeCause::Other => 1,
                    });
                    self.serial.set(state.serial);
                });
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
        Rc::new_cyclic(|this| InputMethod {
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
            virtual_keyboard_available: Prop::new(present),
            virtual_keyboard_reason: Prop::new(String::new()),
            modifiers_available: Prop::new(present),
            activated: Signal::new(),
            deactivated: Signal::new(),
            done: Signal::new(),
            backend,
            this: this.clone(),
        })
    }

    /// Headless: records a request; `None` for the service backend (the caller sends it).
    fn record(&self, entry: impl FnOnce() -> String) -> Option<bool> {
        match &self.backend {
            Backend::Headless { recorded } => {
                recorded.borrow_mut().push(entry());
                Some(true)
            }
            Backend::Service { .. } => None,
        }
    }

    /// `commitText(text)` followed by the input method's `commit`.
    pub fn commit_text(&self, text: &str) {
        if self.record(|| format!("commit_string {text}")).is_none()
            && let Some(input_method) = self.service_input_method()
            && let Err(error) = input_method.commit_text(text)
        {
            log::debug!("input method: a commit of {} bytes: {error}", text.len());
        }
    }

    /// `deleteSurroundingText(before, after)` in bytes (applied with the next `commit`).
    pub fn delete_surrounding_text(&self, before: u32, after: u32) {
        if self
            .record(|| format!("delete_surrounding_text {before} {after}"))
            .is_none()
            && let Some(input_method) = self.service_input_method()
            && let Err(error) = input_method.delete_surrounding_text(before, after)
        {
            log::debug!("input method: delete_surrounding_text {before} {after}: {error}");
        }
    }

    /// `commit()`.
    pub fn commit(&self) {
        if self.record(|| "commit".to_owned()).is_none()
            && let Some(input_method) = self.service_input_method()
            && let Err(error) = input_method.commit()
        {
            log::debug!("input method: commit: {error}");
        }
    }

    /// `VirtualKeyboard.type(text)`: the characters through the virtual keyboard's keymap; false without it.
    pub fn type_text(&self, text: &str) -> bool {
        if let Some(recorded) = self.record(|| format!("type {text}")) {
            return recorded;
        }
        self.service_virtual_keyboard()
            .is_some_and(|keyboard| sent("type", keyboard.type_text(text)))
    }

    /// `VirtualKeyboard.key(name)`: a named key pressed and released; false without the virtual keyboard or for an
    /// unknown name.
    pub fn key(&self, name: &str) -> bool {
        if let Some(recorded) = self.record(|| format!("key {name}")) {
            return recorded;
        }
        let Some(key) = NamedKey::from_name(name) else {
            return false;
        };
        self.service_virtual_keyboard()
            .is_some_and(|keyboard| sent("key", keyboard.key(key)))
    }

    /// `VirtualKeyboard.keyWithModifiers(name, modifiers)`: the modifiers set right before the key and cleared right
    /// after (no modifier key is pressed); false without support.
    pub fn key_with_modifiers(&self, name: &str, modifiers: &[&str]) -> bool {
        if let Some(recorded) = self.record(|| format!("key {}", chord(modifiers, name))) {
            return recorded;
        }
        let (Some(key), Ok(modifiers)) =
            (NamedKey::from_name(name), Modifiers::from_names(modifiers))
        else {
            return false;
        };
        self.service_virtual_keyboard().is_some_and(|keyboard| {
            sent(
                "key with modifiers",
                keyboard.key_with_modifiers(key, modifiers),
            )
        })
    }

    /// `VirtualKeyboard.typeWithModifiers(text, modifiers)`: a shortcut's characters with the modifiers held; false
    /// without support.
    pub fn type_with_modifiers(&self, text: &str, modifiers: &[&str]) -> bool {
        if let Some(recorded) = self.record(|| format!("type {}", chord(modifiers, text))) {
            return recorded;
        }
        let Ok(modifiers) = Modifiers::from_names(modifiers) else {
            return false;
        };
        self.service_virtual_keyboard().is_some_and(|keyboard| {
            sent(
                "type with modifiers",
                keyboard.type_with_modifiers(text, modifiers),
            )
        })
    }

    /// `VirtualKeyboard.resetKeymap()`: takes the characters typed so far out of the virtual keyboard's keymap.
    pub fn reset_keymap(&self) {
        if self.record(|| "reset_keymap".to_owned()).is_none()
            && let Some(keyboard) = self.service_virtual_keyboard()
        {
            keyboard.reset_keymap();
        }
    }

    /// Headless: the requests, in order (`commit_string TEXT`, `delete_surrounding_text B A`, `commit`, `type TEXT`,
    /// `key NAME`, `key Shift+Control+NAME`, `type Control+c`, `reset_keymap`).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn recorded(&self) -> Vec<String> {
        match &self.backend {
            Backend::Headless { recorded } => recorded.borrow().clone(),
            Backend::Service { .. } => Vec::new(),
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

/// Whether a virtual keyboard request went out (its failure logged without the text).
fn sent(what: &str, result: Result<(), hypertk_svc_wayland::Error>) -> bool {
    match result {
        Ok(()) => true,
        Err(error) => {
            log::debug!("input method: virtual keyboard {what}: {error}");
            false
        }
    }
}

/// `Shift+Control+name`: the modifiers in their order, then the key or text.
fn chord(modifiers: &[&str], last: &str) -> String {
    let mut parts: Vec<&str> = modifiers.to_vec();
    parts.push(last);
    parts.join("+")
}
