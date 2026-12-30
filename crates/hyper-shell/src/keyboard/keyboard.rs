// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/Keyboard.qml
// See LICENSES/Apache-2.0.txt.
//
// The on-screen keyboard, after AOSP's keyboard (LatinIME): one KeyboardWindow per screen and the controller that
// decides when it shows and what it types into. As Android shows its input method when a text field gets the focus and
// hides it when none has it (InputMethodManagerService), the keyboard shows by itself, in tablet mode only, when one of
// these has a text field focused, the first that holds naming the target:
//   shell        one of the shell's own fields (KeyboardState.shellField): typed through its callbacks;
//   inputMethod  a Wayland app's text input (zwp_text_input_v3, which reaches the shell as zwp_input_method_v2:
//                RuntimeBridge): text committed through the input method, named keys and the desktop keyboard's
//                shortcuts through the virtual keyboard;
//   atspi        a field in an app that reports to the accessibility bus (Xwayland apps: AtSpiBridge): everything
//                through the virtual keyboard (which reaches Xwayland too);
//   fake         with HYPER_SHELL_DEV=1, a field played by the IPC.
// It hides 300 ms after no field has the focus, when tablet mode ends, while the session is locked (the lock screen has
// its own keyboard), on its hide key, on KeyboardState's hide request (Android's back) and when an overlay opens on its
// screen (recents, the shade, the power menu). All apps keeps it: a keyboard that is out when all apps opens stays out
// and types into all apps' search; once all apps closes it goes back to the app's field, or hides when no field has
// the focus. After the hide key a tap into the focused field brings it back. The desktop keyboard's dock key docks it
// in the frame or makes it float on its screen (Settings.keyboardModes).
//
// PORT: the `Variants` of windows is an `Instantiator` over `hypertk::per_screen` (none headless); the `Loader`s of
// RuntimeBridge and AtSpiBridge make them once tablet mode first comes (`runtime_wanted`), as the QML loads the files;
// a target is the `Target` struct, its `content` hyper-shell-logic's `ContentType`, its `contentKey` the content's
// `Debug` text (`JSON.stringify(next.content)`: equal for equal content types); the IPC target registers in `new`,
// after the windows, and its functions are public methods. `pressModifiedKey`, `typeChord` and `warnNoModifiers` are in
// `shortcuts.rs` (the desktop keyboard's part), `toggleDock` there too. The `Binding`s to KeyboardState are bindings of
// its props set in `new`. `ToplevelManager.activeToplevelChanged` is the toplevels adapter's `active` changing.
// `Date.now()` is `core::now_ms()`. `console.warn`/`info` texts are the QML's. The `Binding`s to KeyboardState write
// at once and on every change, as QML's `Binding` element does (an assignment elsewhere, such as the frame's dev
// `inset`, does not remove them). `shownWindow` is found among the views the windows register (`add_view`; the tests
// register views on headless windows the same way), and `shown_view` gives that view without its window.
// Secrets (docs/SHELL-P4.md, "Secrets"): for a password field `typedText` and `typedSinceDone` stay empty and only
// the typed characters' UTF-8 lengths are kept (Backspace's fallback reads them); the fake field records a password's
// characters as one `•` each. A new field whose content type equals the last one still starts the panels afresh (the
// QML's new `panelContent` object): the views reset their panels (`fresh_field`).
//
// Owner: p4-keyboard-core (docs/SHELL-P4.md).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::geometry::Point;
use hyper_shell_logic::keyboard::content_type::{self, ContentType, PurposeOptions};
use hyper_shell_logic::keyboard::keyboard_size::Mode;
use hyper_shell_logic::keyboard::keyboard_state as key_state;
use hypertk::{
    Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Memo, Prop, Screen, Signal,
    Subscription, Timer,
};
use serde_json::{Map, Value, json};

use crate::context::Shell;
use crate::core::keyboard_state::{KeyboardMode, KeyboardTarget};
use crate::core::now_ms;
use crate::ipc::js_json;
use crate::keyboard::at_spi_bridge::AtSpiBridge;
use crate::keyboard::embedded_gesture;
use crate::keyboard::key_action::KeyAction;
use crate::keyboard::keyboard_window::{KeyboardView, KeyboardWindow};
use crate::keyboard::runtime_bridge::RuntimeBridge;
use crate::keyboard::shortcuts;
use crate::shell::Module;

/// The IPC target (`qs ipc call keyboard ...`).
pub const IPC_TARGET: &str = "keyboard";
/// `focusGraceMs` (FOCUS_GRACE_MS): the target may go for this long before the keyboard hides; also the AT-SPI
/// target's stale timer.
pub const FOCUS_GRACE_MS: u64 = 300;
/// A cursor move this long after the keyboard's own typing is a tap into the field.
pub const TYPED_QUIET_MS: f64 = 500.0;
/// `movePlay`'s interval (ms).
pub const MOVE_PLAY_MS: u64 = 10;
/// The answer of the dev functions without `HYPER_SHELL_DEV=1`.
pub const DEV_NEEDED: &str = "HYPER_SHELL_DEV=1 needed";
/// `console.info` when the runtime has no input method.
pub const NO_INPUT_METHOD: &str = "Keyboard: the runtime has no input method (InputMethod, VirtualKeyboard): only the shell's own fields get typed into";
/// `console.info` when the runtime has no AT-SPI focus tracking.
pub const NO_ATSPI: &str = "Keyboard: the runtime has no AT-SPI focus tracking (AccessibleFocus): fields of Xwayland apps are not followed";
/// `console.warn` when an AT-SPI field gets text without a virtual keyboard.
pub const NO_VIRTUAL_KEYBOARD: &str =
    "Keyboard: no virtual keyboard to type into the focused field";
/// What the fake field records for each character typed into a password (docs/SHELL-P4.md, "Secrets").
const MASK: char = '•';

/// `target.origin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Shell,
    InputMethod,
    Atspi,
    Fake,
}

impl Origin {
    /// "shell", "inputMethod", "atspi" or "fake".
    pub fn name(self) -> &'static str {
        match self {
            Origin::Shell => "shell",
            Origin::InputMethod => "inputMethod",
            Origin::Atspi => "atspi",
            Origin::Fake => "fake",
        }
    }
}

/// The field the keyboard follows (`rawTarget`'s and `target`'s objects).
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub origin: Origin,
    /// `shell:<id>`, `im:<session>`, `atspi:<session>:<objectKey>`, `fake:<session>`.
    pub key: String,
    pub content: ContentType,
    pub screen: String,
    /// `contentKey`: set by `apply_target` ("" in `raw_target`).
    pub content_key: String,
}

/// The fake field of the IPC (`fakeTarget`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeTarget {
    pub screen: String,
    /// A text-input-v3 purpose name.
    pub purpose: String,
}

/// A registered view (compared by identity).
#[derive(Clone)]
struct ViewRef(Rc<KeyboardView>);

impl PartialEq for ViewRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A screen's window, or none when it could not be made.
#[derive(Clone)]
struct KeyboardSlot(Option<Rc<KeyboardWindow>>);

impl PartialEq for KeyboardSlot {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl hypertk::Dispose for KeyboardSlot {
    fn dispose(&self) {
        if let Some(window) = &self.0 {
            window.close();
        }
    }
}

/// `movePlay`'s properties.
#[derive(Clone, Copy, Default)]
struct MovePlay {
    from: Point,
    to: Point,
    started: f64,
    duration: f64,
}

/// For a password field: the UTF-8 lengths of the characters typed since it got the focus and since the last done
/// event (the text itself is never kept).
#[derive(Default)]
struct TypedLengths {
    all: Vec<usize>,
    since_done: Vec<usize>,
}

/// The on-screen keyboard's controller (`Keyboard.qml`): a `KeyboardWindow` on every screen, the target, the IPC
/// target `keyboard`. On a headless context it makes no windows; the controller works (targets, typing, hiding) and is
/// tested so.
pub struct Keyboard {
    /// `dev`: `HYPER_SHELL_DEV=1`.
    pub dev: bool,
    /// `runtimeWanted`: set once tablet mode is on, never reset (the runtime's types are made the first time).
    pub runtime_wanted: Prop<bool>,
    /// `im` while present (RuntimeBridge, made when `runtime_wanted` first turns true).
    pub im: Prop<Option<Rc<RuntimeBridge>>>,
    /// `atspi` (AtSpiBridge, made with `im`).
    pub atspi: Prop<Option<Rc<AtSpiBridge>>>,
    /// `fakeTarget`.
    pub fake_target: Prop<Option<FakeTarget>>,
    /// `fakeSession`.
    pub fake_session: Prop<u32>,
    /// `fakeText`: what was typed into the fake field since the last `typed`.
    pub fake_text: Prop<String>,
    /// `fakeKeys`: the named keys and chords pressed on the fake field ("BackSpace", "Control+c", ...).
    pub fake_keys: Prop<Vec<String>>,
    /// `imScreen`.
    pub im_screen: Prop<String>,
    /// `imSession`.
    pub im_session: Prop<u32>,
    /// `atspiScreen`.
    pub atspi_screen: Prop<String>,
    /// `atspiSession`.
    pub atspi_session: Prop<u32>,
    /// `atspiStale`.
    pub atspi_stale: Prop<bool>,
    /// `hiddenByUser`.
    pub hidden_by_user: Prop<bool>,
    /// `shellRequested`: a shell field asked to show the keyboard (a tap into it).
    pub shell_requested: Prop<bool>,
    /// `typedText`: typed into the target since it got the focus.
    pub typed_text: Prop<String>,
    /// `typedSinceDone`: typed since the input method's last done event.
    pub typed_since_done: Prop<String>,
    /// `lastTypedAt` (ms since the epoch).
    pub last_typed_at: Prop<f64>,
    /// `modifiersWarned`: the warning about a runtime without modifiers was given.
    pub modifiers_warned: Prop<bool>,
    /// `rawTarget`.
    pub raw_target: Memo<Option<Target>>,
    /// `target`: kept through the grace time.
    pub target: Prop<Option<Target>>,
    /// `panelContent`: a new value for every new field.
    pub panel_content: Prop<ContentType>,
    /// `shown`.
    pub shown: Memo<bool>,
    /// `screen`: where it shows ("" while hidden).
    pub screen: Memo<String>,
    /// `autoCapsNow`.
    pub auto_caps_now: Memo<bool>,
    shell: Shell,
    /// The windows (one per screen; none headless).
    windows: RefCell<Option<Instantiator<KeyboardSlot, Screen>>>,
    /// The views of the windows (and the tests' headless views), in the order they were made.
    views: Prop<Vec<ViewRef>>,
    /// `shownWindow`'s view.
    shown_view_memo: Memo<Option<ViewRef>>,
    /// `KeyboardState.mode`'s binding: the shown window's mode (`when: root.shownWindow !== null`).
    bound_mode: Memo<Option<KeyboardMode>>,
    /// The bridge once made (`imLoader.item`), present or not.
    im_bridge: RefCell<Option<Rc<RuntimeBridge>>>,
    /// A new field with the same content type: the panels start afresh.
    fresh_field: Signal<()>,
    /// Each registered view's connection to `fresh_field`, dropped when the view leaves (`remove_view`).
    view_subscriptions: RefCell<Vec<(*const KeyboardView, Subscription)>>,
    /// A password's typed characters' lengths.
    typed_lengths: RefCell<TypedLengths>,
    grace_timer: Timer,
    stale_timer: Timer,
    move_play: Timer,
    move_play_state: Cell<MovePlay>,
    /// The `Connections` and the handlers of the props.
    subscriptions: RefCell<Vec<Subscription>>,
    /// `Date.now()` (tests set their own clock).
    now: RefCell<Rc<dyn Fn() -> f64>>,
    /// The IPC target, held while the module lives.
    ipc_handler: RefCell<Option<IpcHandler>>,
}

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// A JS number as a JSON value.
fn number(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// `KeyboardState.mode`'s value for a placement.
fn keyboard_mode(mode: Mode) -> KeyboardMode {
    match mode {
        Mode::Frame => KeyboardMode::Frame,
        Mode::Floating => KeyboardMode::Floating,
    }
}

impl Keyboard {
    /// The module: the windows, the bindings to KeyboardState, the reactions to the input method, AT-SPI, the shell's
    /// fields, the overlays and the toplevels, the IPC target `keyboard` on `shell.ipc` when there is one.
    pub fn new(shell: &Shell) -> Result<Rc<Keyboard>, hypertk::Error> {
        let keyboard = Keyboard::controller(shell);
        if let Some(app) = &shell.app {
            let (creator, weak) = (shell.clone(), Rc::downgrade(&keyboard));
            let windows = hypertk::per_screen(app, move |screen| {
                let Some(keyboard) = weak.upgrade() else {
                    return KeyboardSlot(None);
                };
                match KeyboardWindow::new(&creator, &keyboard, screen) {
                    Ok(window) => KeyboardSlot(Some(window)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        KeyboardSlot(None)
                    }
                }
            });
            *keyboard.windows.borrow_mut() = Some(windows);
        }
        if let Some(server) = &shell.ipc {
            let handler = keyboard.register_ipc(server);
            *keyboard.ipc_handler.borrow_mut() = Some(handler);
        }
        embedded_gesture::register(&keyboard);
        Ok(keyboard)
    }

    /// The controller without windows or IPC: its props, memos, timers and reactions.
    fn controller(shell: &Shell) -> Rc<Keyboard> {
        let normal = content_type::from_purpose_name("normal", PurposeOptions::default());
        let state = shell.keyboard_state.clone();
        let shell_state = shell.shell_state.clone();
        let tablet_mode = shell.inputs.tablet_mode.clone();
        let im: Prop<Option<Rc<RuntimeBridge>>> = Prop::new(None);
        let atspi: Prop<Option<Rc<AtSpiBridge>>> = Prop::new(None);
        let fake_target: Prop<Option<FakeTarget>> = Prop::new(None);
        let fake_session = Prop::new(0_u32);
        let im_screen = Prop::new(String::new());
        let im_session = Prop::new(0_u32);
        let atspi_screen = Prop::new(String::new());
        let atspi_session = Prop::new(0_u32);
        let atspi_stale = Prop::new(false);
        let hidden_by_user = Prop::new(false);
        let shell_requested = Prop::new(false);
        let typed_text = Prop::new(String::new());
        let typed_since_done = Prop::new(String::new());
        let target: Prop<Option<Target>> = Prop::new(None);

        let raw_target = cloned!(state, shell_state, im, atspi, fake_target, fake_session, im_screen, im_session,
            atspi_screen, atspi_session, atspi_stale => Memo::new(move || {
            let or_focused = |screen: String| {
                if screen.is_empty() { shell_state.focused_screen() } else { screen }
            };
            if let Some(field) = state.shell_field.get() {
                return Some(Target {
                    origin: Origin::Shell,
                    key: format!("shell:{}", field.id),
                    content: content_type::from_purpose_name(&field.purpose, PurposeOptions::default()),
                    screen: or_focused(field.screen),
                    content_key: String::new(),
                });
            }
            if let Some(im) = im.get()
                && im.input_method_available.get()
                && im.active.get()
            {
                return Some(Target {
                    origin: Origin::InputMethod,
                    key: format!("im:{}", im_session.get()),
                    content: content_type::from_text_input(im.content_hint.get(), im.content_purpose.get()),
                    screen: or_focused(im_screen.get()),
                    content_key: String::new(),
                });
            }
            if let Some(atspi) = atspi.get()
                && atspi.available.get()
                && atspi.editable_focused.get()
                && !atspi_stale.get()
            {
                return Some(Target {
                    origin: Origin::Atspi,
                    key: format!("atspi:{}:{}", atspi_session.get(), atspi.object_key.get()),
                    content: content_type::from_accessible(
                        &atspi.role.get(),
                        atspi.password.get(),
                        atspi.multiline.get(),
                    ),
                    screen: or_focused(atspi_screen.get()),
                    content_key: String::new(),
                });
            }
            if let Some(fake) = fake_target.get() {
                let normal = fake.purpose == "normal";
                return Some(Target {
                    origin: Origin::Fake,
                    key: format!("fake:{}", fake_session.get()),
                    content: content_type::from_purpose_name(
                        &fake.purpose,
                        PurposeOptions {
                            auto_capitalization: normal,
                            multiline: normal,
                            ..PurposeOptions::default()
                        },
                    ),
                    screen: fake.screen,
                    content_key: String::new(),
                });
            }
            None
        }));
        let shown = cloned!(tablet_mode, target, shell_state, hidden_by_user, shell_requested => Memo::new(move || {
            tablet_mode.get()
                && target.with(|target| {
                    target.as_ref().is_some_and(|target| {
                        target.origin != Origin::Shell || shell_requested.get()
                    })
                })
                && !shell_state.locked.get()
                && !hidden_by_user.get()
        }));
        let screen = cloned!(shown, target => Memo::new(move || {
            if shown.get() {
                target.with(|target| target.as_ref().map(|target| target.screen.clone()).unwrap_or_default())
            } else {
                String::new()
            }
        }));
        let auto_caps_now = cloned!(target, typed_text, typed_since_done, im => Memo::new(move || {
            let Some(target) = target.get() else {
                return false;
            };
            if !target.content.auto_caps {
                return false;
            }
            let mut before = typed_text.get();
            if target.origin == Origin::InputMethod
                && let Some(im) = im.get()
                && im.cursor.get() >= 0
            {
                before = content_type::text_before_byte_offset(&im.surrounding_text.get(), im.cursor.get())
                    + &typed_since_done.get();
            }
            key_state::auto_caps_for(&before, true)
        }));
        let views: Prop<Vec<ViewRef>> = Prop::new(Vec::new());
        let shown_view_memo = cloned!(views, shown, screen => Memo::new(move || {
            if !shown.get() {
                return None;
            }
            let screen = screen.get();
            views.with(|views| views.iter().find(|view| view.0.screen_name == screen).cloned())
        }));

        let bound_mode = cloned!(shown_view_memo => Memo::new(move || {
            shown_view_memo.with(|view| view.as_ref().map(|view| keyboard_mode(view.0.mode.get())))
        }));

        let grace_timer = Timer::with_interval(Duration::from_millis(FOCUS_GRACE_MS));
        let stale_timer = Timer::with_interval(Duration::from_millis(FOCUS_GRACE_MS));
        let move_play = Timer::with_interval(Duration::from_millis(MOVE_PLAY_MS));
        move_play.repeat.set(true);

        let keyboard = Rc::new(Keyboard {
            dev: shell.hooks.dev,
            runtime_wanted: Prop::new(false),
            im,
            atspi,
            fake_target,
            fake_session,
            fake_text: Prop::new(String::new()),
            fake_keys: Prop::new(Vec::new()),
            im_screen,
            im_session,
            atspi_screen,
            atspi_session,
            atspi_stale,
            hidden_by_user,
            shell_requested,
            typed_text,
            typed_since_done,
            last_typed_at: Prop::new(0.0),
            modifiers_warned: Prop::new(false),
            raw_target,
            target,
            panel_content: Prop::new(normal),
            shown,
            screen,
            auto_caps_now,
            shell: shell.clone(),
            windows: RefCell::new(None),
            views,
            shown_view_memo,
            bound_mode,
            im_bridge: RefCell::new(None),
            fresh_field: Signal::new(),
            view_subscriptions: RefCell::new(Vec::new()),
            typed_lengths: RefCell::new(TypedLengths::default()),
            grace_timer,
            stale_timer,
            move_play,
            move_play_state: Cell::new(MovePlay::default()),
            subscriptions: RefCell::new(Vec::new()),
            now: RefCell::new(Rc::new(now_ms)),
            ipc_handler: RefCell::new(None),
        });
        keyboard.connect();
        keyboard
    }

    /// The handlers: the timers, `onTargetChanged`, `onShownChanged`, `onRawTargetChanged`, the `Binding`s, the
    /// `Connections` to KeyboardState, ShellState and the toplevels.
    fn connect(self: &Rc<Self>) {
        let shell = self.shell.clone();
        let mut subscriptions = Vec::new();
        let on = |weak: &Weak<Keyboard>, f: fn(&Rc<Keyboard>)| {
            let weak = weak.clone();
            move || {
                if let Some(keyboard) = weak.upgrade() {
                    f(&keyboard);
                }
            }
        };
        let weak = Rc::downgrade(self);

        // graceTimer: the target goes once no field came back.
        let grace = on(&weak, |keyboard| {
            if keyboard.raw_target.get_untracked().is_none() {
                keyboard.apply_target(None);
            }
        });
        subscriptions.push(self.grace_timer.triggered.connect(move |()| grace()));
        // staleTimer.
        let stale = on(&weak, |keyboard| keyboard.atspi_stale.set(true));
        subscriptions.push(self.stale_timer.triggered.connect(move |()| stale()));
        // movePlay.
        let step = on(&weak, |keyboard| keyboard.move_play_step());
        subscriptions.push(self.move_play.triggered.connect(move |()| step()));

        // onTargetChanged: im?.resetKeymap().
        let reset = on(&weak, |keyboard| keyboard.reset_keymap());
        subscriptions.push(self.target.on_change(move |_| reset()));
        // onShownChanged.
        let weak_shown = weak.clone();
        subscriptions.push(self.shown.on_change(move |shown| {
            if !shown && let Some(keyboard) = weak_shown.upgrade() {
                keyboard.reset_keymap();
            }
        }));
        // onRawTargetChanged.
        let weak_raw = weak.clone();
        subscriptions.push(self.raw_target.on_change(move |raw| {
            let Some(keyboard) = weak_raw.upgrade() else {
                return;
            };
            if let Some(raw) = raw {
                keyboard.grace_timer.stop();
                keyboard.apply_target(Some(raw.clone()));
            } else if keyboard.target.get_untracked().is_some() {
                keyboard.grace_timer.restart();
            }
        }));

        // `Binding { target: root; when: Inputs.tabletMode; property: "runtimeWanted"; value: true }`, and the loaders
        // that follow `runtimeWanted`.
        let weak_tablet = weak.clone();
        let tablet_mode = shell.inputs.tablet_mode.clone();
        subscriptions.push(tablet_mode.on_change(move |on| {
            if *on && let Some(keyboard) = weak_tablet.upgrade() {
                keyboard.runtime_wanted.set(true);
            }
        }));
        let weak_wanted = weak.clone();
        subscriptions.push(self.runtime_wanted.on_change(move |wanted| {
            if *wanted && let Some(keyboard) = weak_wanted.upgrade() {
                keyboard.load_runtime();
            }
        }));
        if tablet_mode.get_untracked() {
            self.runtime_wanted.set(true);
        }

        // Connections { target: KeyboardState }.
        let state = shell.keyboard_state.clone();
        let weak_field = weak.clone();
        subscriptions.push(state.shell_field.on_change(move |_| {
            if let Some(keyboard) = weak_field.upgrade() {
                keyboard.shell_field_changed();
            }
        }));
        let weak_hide = weak.clone();
        subscriptions.push(state.hide_requested.connect(move |reason| {
            if let Some(keyboard) = weak_hide.upgrade() {
                keyboard.hide(reason);
            }
        }));

        // Connections { target: ShellState }: an overlay opening on the keyboard's screen.
        let shell_state = shell.shell_state.clone();
        for prop in [
            &shell_state.recents_screen,
            &shell_state.shade_screen,
            &shell_state.power_menu_screen,
        ] {
            let weak = weak.clone();
            subscriptions.push(prop.on_change(move |screen| {
                if let Some(keyboard) = weak.upgrade() {
                    keyboard.overlay_opened(screen);
                }
            }));
        }

        // Connections { target: ToplevelManager }: an app without accessibility took the focus.
        let weak_active = weak.clone();
        subscriptions.push(shell.services.toplevels.active.on_change(move |_| {
            if let Some(keyboard) = weak_active.upgrade()
                && keyboard
                    .target
                    .with(|target| target.as_ref().is_some_and(|t| t.origin == Origin::Atspi))
            {
                keyboard.stale_timer.restart();
            }
        }));

        // The `Binding`s to KeyboardState (written now and on every change).
        let screen_of = {
            let state = state.clone();
            move |screen: &String| state.screen.set(screen.clone())
        };
        screen_of(&self.screen.get_untracked());
        subscriptions.push(self.screen.on_change(screen_of));
        let mode_now = self.bound_mode.clone();
        let mode_of = {
            let state = state.clone();
            move |mode: &Option<KeyboardMode>| {
                if let Some(mode) = mode {
                    state.mode.set(*mode);
                }
            }
        };
        mode_of(&mode_now.get_untracked());
        subscriptions.push(mode_now.on_change(mode_of));
        let target_of = {
            let state = state.clone();
            move |target: &Option<Target>| {
                state
                    .target
                    .set(target.as_ref().map(|target| KeyboardTarget {
                        origin: target.origin.name().to_owned(),
                        purpose: target.content.purpose.to_owned(),
                        multiline: target.content.multiline,
                        screen: target.screen.clone(),
                    }));
            }
        };
        target_of(&self.target.get_untracked());
        subscriptions.push(self.target.on_change(target_of));

        self.subscriptions.borrow_mut().extend(subscriptions);
    }

    /// The loaders of RuntimeBridge and AtSpiBridge (`active: root.runtimeWanted`), their `Binding`s and
    /// `Connections`; made once.
    fn load_runtime(self: &Rc<Self>) {
        if self.im_bridge.borrow().is_some() {
            return;
        }
        let tablet_mode = self.shell.inputs.tablet_mode.clone();
        let bridge = RuntimeBridge::new(&self.shell);
        if !bridge.present.get_untracked() {
            log::info!("{NO_INPUT_METHOD}");
        }
        bridge
            .wanted
            .bind(cloned!(tablet_mode => move || tablet_mode.get()));
        *self.im_bridge.borrow_mut() = Some(bridge.clone());
        {
            let bridge = bridge.clone();
            self.im
                .bind(move || bridge.present.get().then(|| bridge.clone()));
        }
        let weak = Rc::downgrade(self);
        let mut subscriptions = Vec::new();
        subscriptions.push(bridge.activated.connect(cloned!(weak => move |()| {
            if let Some(keyboard) = weak.upgrade() && keyboard.im.get_untracked().is_some() {
                // Embedded, the compositor says which output the field is on; otherwise it is the focused one.
                let field_screen = keyboard.im.get_untracked().map(|bridge| bridge.screen.get_untracked());
                keyboard.im_screen.set(match field_screen {
                    Some(screen) if !screen.is_empty() => screen,
                    _ => keyboard.shell.shell_state.focused_screen(),
                });
                keyboard.im_session.set(keyboard.im_session.get_untracked() + 1);
                keyboard.hidden_by_user.set(false);
            }
        })));
        subscriptions.push(bridge.done.connect(cloned!(weak => move |()| {
            if let Some(keyboard) = weak.upgrade() && keyboard.im.get_untracked().is_some() {
                keyboard.typed_since_done.set(String::new());
                keyboard.typed_lengths.borrow_mut().since_done.clear();
            }
        })));
        subscriptions.push(bridge.content_type_changed.connect(cloned!(weak => move |()| {
            if let Some(keyboard) = weak.upgrade() && keyboard.im.get_untracked().is_some() {
                keyboard.im_session.set(keyboard.im_session.get_untracked() + 1);
                keyboard.hidden_by_user.set(false);
            }
        })));
        // A tap into the focused field moves its cursor; the cursor moving after the keyboard's own typing is not one.
        subscriptions.push(bridge.changed.connect(cloned!(weak => move |&(moved, other)| {
            if let Some(keyboard) = weak.upgrade()
                && keyboard.im.get_untracked().is_some()
                && moved
                && (other || keyboard.now() - keyboard.last_typed_at.get_untracked() > TYPED_QUIET_MS)
            {
                keyboard.hidden_by_user.set(false);
            }
        })));

        // `atspiLoader`'s `Loader.Error`: the runtime has no `AccessibleFocus` at all, so no bridge is made and `atspi`
        // stays null (with its `Binding` and `Connections`, which target it). The adapter's `available` is not that:
        // it turns true only once the tracker registered with the accessibility bus, after tracking starts.
        if !self.shell.services.accessible_focus.present.get_untracked() {
            log::info!("{NO_ATSPI}");
            self.subscriptions.borrow_mut().extend(subscriptions);
            return;
        }
        let atspi = AtSpiBridge::new(&self.shell);
        atspi
            .tracking_enabled
            .bind(cloned!(tablet_mode => move || tablet_mode.get()));
        subscriptions.push(atspi.focus_moved.connect(cloned!(weak => move |()| {
            let Some(keyboard) = weak.upgrade() else {
                return;
            };
            keyboard.atspi_screen.set(keyboard.shell.shell_state.focused_screen());
            keyboard.atspi_session.set(keyboard.atspi_session.get_untracked() + 1);
            keyboard.atspi_stale.set(false);
            keyboard.stale_timer.stop();
            if keyboard
                .atspi
                .get_untracked()
                .is_some_and(|atspi| atspi.editable_focused.get_untracked())
            {
                keyboard.hidden_by_user.set(false);
            }
        })));
        subscriptions.push(atspi.caret_moved.connect(cloned!(weak => move |()| {
            if let Some(keyboard) = weak.upgrade()
                && keyboard.now() - keyboard.last_typed_at.get_untracked() > TYPED_QUIET_MS
            {
                keyboard.hidden_by_user.set(false);
            }
        })));
        self.subscriptions.borrow_mut().extend(subscriptions);
        self.atspi.set(Some(atspi));
    }

    /// `onShellFieldChanged`.
    fn shell_field_changed(&self) {
        let Some(field) = self.shell.keyboard_state.shell_field.get_untracked() else {
            self.shell_requested.set(false);
            return;
        };
        if !field.callbacks.auto_show {
            let key = format!("shell:{}", field.id);
            if self
                .target
                .with(|target| target.as_ref().map(|target| target.key.as_str()) != Some(&key))
            {
                self.shell_requested.set(false);
            }
            return;
        }
        self.shell_requested.set(true);
        self.hidden_by_user.set(false);
    }

    /// `im?.resetKeymap()`.
    fn reset_keymap(&self) {
        if let Some(im) = self.im.get_untracked() {
            im.reset_keymap();
        }
    }

    /// `Date.now()` (the controller's clock, which the tests replace; `shortcuts.rs` reads it too).
    pub(crate) fn now(&self) -> f64 {
        let now = self.now.borrow().clone();
        now()
    }

    /// The shell's context (for `shortcuts.rs`).
    pub fn shell(&self) -> &Shell {
        &self.shell
    }

    /// `shownWindow`: the window of the screen it shows on.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P4.md): the controller and shortcuts.rs read the view"
    )]
    pub fn shown_window(&self) -> Option<Rc<KeyboardWindow>> {
        let view = self.shown_view()?;
        self.windows()
            .into_iter()
            .find(|window| Rc::ptr_eq(&window.view, &view))
    }

    /// `shownWindow`'s view (the window's content): what the controller reads of `shownWindow` (`mode`, `style`,
    /// `framed`, `screenName`, `panel`, `keysOrigin()`, `moveTo()`); a headless test's views count too.
    pub fn shown_view(&self) -> Option<Rc<KeyboardView>> {
        self.shown_view_memo.get_untracked().map(|view| view.0)
    }

    /// The windows, in the screens' order (tests).
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P4.md): read by `shown_window` and the tests"
    )]
    pub fn windows(&self) -> Vec<Rc<KeyboardWindow>> {
        self.windows
            .borrow()
            .as_ref()
            .map(|windows| {
                windows
                    .objects()
                    .into_iter()
                    .filter_map(|slot| slot.0)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A view made for this controller (its window's, or a test's on a headless window).
    pub(crate) fn add_view(&self, view: &Rc<KeyboardView>) {
        let weak = Rc::downgrade(view);
        // The panels start afresh for a new field whose content type equals the last one's.
        let subscription = self.fresh_field.connect(move |()| {
            if let Some(view) = weak.upgrade() {
                view.panel.reset();
            }
        });
        self.view_subscriptions
            .borrow_mut()
            .push((Rc::as_ptr(view), subscription));
        let view = ViewRef(view.clone());
        self.views.update(|views| views.push(view));
    }

    /// A view's window closed.
    pub(crate) fn remove_view(&self, view: &KeyboardView) {
        let gone: Vec<Subscription> = {
            let mut all = self.view_subscriptions.borrow_mut();
            let (gone, kept) = std::mem::take(&mut *all)
                .into_iter()
                .partition(|(known, _)| std::ptr::eq(*known, view));
            *all = kept;
            gone.into_iter()
                .map(|(_, subscription)| subscription)
                .collect()
        };
        drop(gone);
        if self
            .views
            .with(|views| views.iter().any(|known| std::ptr::eq(&*known.0, view)))
        {
            self.views
                .update(|views| views.retain(|known| !std::ptr::eq(&*known.0, view)));
        }
    }

    /// The current target's content wants no text kept (a password).
    fn password_target(&self) -> bool {
        self.target.with(|target| {
            target
                .as_ref()
                .is_some_and(|target| target.content.password)
        })
    }

    /// `applyTarget(next)`: a new field starts afresh (typed text cleared, a new `panel_content`); all apps' search taking
    /// over from a field the keyboard was out for keeps it out (`shell_requested`); `None` clears the target.
    pub fn apply_target(&self, next: Option<Target>) {
        let old = self.target.get_untracked();
        let was_shown = self.shown.get_untracked();
        let Some(mut next) = next else {
            self.target.set(None);
            self.clear_typed();
            return;
        };
        let content_key = format!("{:?}", next.content);
        if let Some(old) = &old
            && old.key == next.key
            && old.content_key == content_key
            && old.screen == next.screen
        {
            return;
        }
        next.content_key = content_key;
        let new_field = old
            .as_ref()
            .is_none_or(|old| old.key != next.key || old.content_key != next.content_key);
        if new_field {
            self.clear_typed();
            if self.panel_content.get_untracked() == next.content {
                // `Object.assign({}, next.content)`: a new object even for an equal content type.
                self.fresh_field.emit(());
            } else {
                self.panel_content.set(next.content.clone());
            }
        }
        // All apps' search (a shell field announced without asking for the keyboard) takes over from a field the
        // keyboard was out for: the keyboard stays out and types into the search.
        if was_shown
            && next.origin == Origin::Shell
            && old.as_ref().is_none_or(|old| old.origin != Origin::Shell)
        {
            self.shell_requested.set(true);
        }
        self.target.set(Some(next));
    }

    /// `typedText = ""; typedSinceDone = ""` (and a password's lengths).
    fn clear_typed(&self) {
        self.typed_text.set(String::new());
        self.typed_since_done.set(String::new());
        *self.typed_lengths.borrow_mut() = TypedLengths::default();
    }

    /// `hide(reason)`: "hideKey", "back", "overlay", "lock", "ipc".
    pub fn hide(&self, reason: &str) {
        // The QML takes the reason and does not use it either.
        let _ = reason;
        self.hidden_by_user.set(true);
        self.shell_requested.set(false);
    }

    /// `bringBack()`: the user asked for the keyboard (a tap into the field, the IPC's toggle).
    pub fn bring_back(&self) {
        self.hidden_by_user.set(false);
    }

    /// `noteTyped(text)`.
    pub fn note_typed(&self, text: &str) {
        if self.password_target() {
            let mut lengths = self.typed_lengths.borrow_mut();
            for character in text.chars() {
                lengths.all.push(character.len_utf8());
                lengths.since_done.push(character.len_utf8());
            }
        } else {
            self.typed_text.update(|typed| typed.push_str(text));
            self.typed_since_done.update(|typed| typed.push_str(text));
        }
        self.last_typed_at.set(self.now());
    }

    /// `dropLastTyped()`.
    pub fn drop_last_typed(&self) {
        if self.password_target() {
            let mut lengths = self.typed_lengths.borrow_mut();
            lengths.all.pop();
            lengths.since_done.pop();
        } else {
            self.typed_text.update(|typed| {
                typed.pop();
            });
            self.typed_since_done.update(|typed| {
                typed.pop();
            });
        }
        self.last_typed_at.set(self.now());
    }

    /// `typeText(text)`: into the target by its origin; a password's characters leave the virtual keyboard's keymap at
    /// once.
    pub fn type_text(&self, text: &str) {
        let Some(target) = self.target.get_untracked() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        match target.origin {
            Origin::Shell => {
                if let Some(field) = self.shell.keyboard_state.shell_field.get_untracked() {
                    (field.callbacks.insert)(text);
                }
            }
            Origin::InputMethod => {
                if let Some(im) = self.im.get_untracked()
                    && !im.commit_text(text)
                {
                    im.type_text(text);
                }
            }
            Origin::Atspi => {
                if let Some(im) = self.im.get_untracked()
                    && !im.type_text(text)
                {
                    log::warn!("{NO_VIRTUAL_KEYBOARD}");
                }
            }
            Origin::Fake => {
                if target.content.password {
                    let masked: String = text.chars().map(|_| MASK).collect();
                    self.fake_text.update(|typed| typed.push_str(&masked));
                } else {
                    self.fake_text.update(|typed| typed.push_str(text));
                }
            }
        }
        // The virtual keyboard types a character through a keymap holding it, and the compositor hands that keymap to
        // every client: a password's characters leave it as soon as the field has read them.
        if target.content.password {
            self.reset_keymap();
        }
        self.note_typed(text);
    }

    /// The bytes one Backspace deletes through the input method: the last character before the cursor (what the app
    /// reported and what was typed since its last done event), else of what was typed into the field.
    fn backspace_bytes(&self, im: &RuntimeBridge) -> usize {
        let cursor = im.cursor.get_untracked();
        let bytes = if self.password_target() {
            let lengths = self.typed_lengths.borrow();
            if cursor >= 0 {
                match lengths.since_done.last() {
                    Some(bytes) => *bytes,
                    None => {
                        content_type::last_character_bytes(&content_type::text_before_byte_offset(
                            &im.surrounding_text.get_untracked(),
                            cursor,
                        ))
                    }
                }
            } else {
                lengths.all.last().copied().unwrap_or(0)
            }
        } else {
            let before = if cursor >= 0 {
                content_type::text_before_byte_offset(&im.surrounding_text.get_untracked(), cursor)
                    + &self.typed_since_done.get_untracked()
            } else {
                self.typed_text.get_untracked()
            };
            content_type::last_character_bytes(&before)
        };
        bytes.max(1)
    }

    /// `pressKey(name, modifiers)`: a named key; with modifiers `shortcuts::press_modified_key`.
    pub fn press_key(&self, name: &str, modifiers: &[&'static str]) {
        let Some(target) = self.target.get_untracked() else {
            return;
        };
        if !modifiers.is_empty() {
            shortcuts::press_modified_key(self, name, modifiers);
            return;
        }
        match target.origin {
            Origin::Shell => {
                if let Some(field) = self.shell.keyboard_state.shell_field.get_untracked() {
                    match name {
                        "BackSpace" => (field.callbacks.backspace)(),
                        "Return" => (field.callbacks.enter)(),
                        _ => (field.callbacks.key)(name),
                    }
                }
            }
            Origin::InputMethod => {
                if let Some(im) = self.im.get_untracked()
                    && !im.key(name)
                {
                    // Without the virtual keyboard: Backspace deletes the character before the cursor, Enter in a
                    // multi-line field types a newline; nothing else is possible through the input method.
                    if name == "BackSpace" {
                        im.delete_before(self.backspace_bytes(&im));
                    } else if name == "Return" && target.content.multiline {
                        im.commit_text("\n");
                    }
                }
            }
            Origin::Atspi => {
                if let Some(im) = self.im.get_untracked()
                    && !im.key(name)
                {
                    log::warn!("Keyboard: no virtual keyboard to press {name}");
                }
            }
            Origin::Fake => {
                self.fake_keys.update(|keys| keys.push(name.to_owned()));
            }
        }
        if name == "BackSpace" {
            self.drop_last_typed();
        } else if name == "Return" {
            self.note_typed("\n");
        }
    }

    /// `keyAction(action)`: Text → `type_text`, Key → `press_key`, Chord → `shortcuts::type_chord`, Hide →
    /// `hide("hideKey")`, Dock → `shortcuts::toggle_dock`.
    pub fn key_action(&self, action: &KeyAction) {
        match action {
            KeyAction::Text(text) => self.type_text(text),
            KeyAction::Key { name, modifiers } => self.press_key(name, modifiers),
            KeyAction::Chord { text, modifiers } => shortcuts::type_chord(self, text, modifiers),
            KeyAction::Hide => self.hide("hideKey"),
            KeyAction::Dock => shortcuts::toggle_dock(self),
        }
    }

    /// `overlayOpened(screen)`: hides when an overlay opens on the keyboard's screen.
    pub fn overlay_opened(&self, screen: &str) {
        if !screen.is_empty() && screen == self.screen.get_untracked() {
            self.hide("overlay");
        }
    }

    /// `movePlay.onTriggered`.
    fn move_play_step(&self) {
        let Some(view) = self.shown_view() else {
            self.move_play.stop();
            return;
        };
        let play = self.move_play_state.get();
        let t = if play.duration > 0.0 {
            1.0_f64.min((self.now() - play.started) / play.duration)
        } else {
            1.0
        };
        view.panel.play_move(
            play.from.x + (play.to.x - play.from.x) * t,
            play.from.y + (play.to.y - play.from.y) * t,
        );
        if t >= 1.0 {
            self.move_play.stop();
        }
    }

    /// `panelPoint(x, y)`: a point of the screen in the shown panel's coordinates; `None` while hidden.
    pub fn panel_point(&self, x: f64, y: f64) -> Option<Point> {
        let view = self.shown_view()?;
        let origin = view.keys_origin();
        Some(Point::new(x - origin.x, y - origin.y))
    }

    /// `describe()`: the IPC's state object, members in the QML's order (`shown`, `screen`, `mode`, `style`,
    /// `modifiers`, `target`, `hiddenByUser`, `tabletMode`, `element`, `shift`, `autoCaps`, `geometry`, `keys`,
    /// `moreKeys`, `frameInset`, `inputMethod`, `accessible`, `available`); never the surrounding text itself (its
    /// length only).
    pub fn describe(&self) -> Value {
        let state = &self.shell.keyboard_state;
        let view = self.shown_view();
        let panel = view.as_ref().map(|view| view.panel.clone());
        let origin = view
            .as_ref()
            .map_or(Point::new(0.0, 0.0), |view| view.keys_origin());
        let mut object = Map::new();
        object.insert("shown".into(), Value::Bool(self.shown.get_untracked()));
        object.insert("screen".into(), Value::String(self.screen.get_untracked()));
        object.insert(
            "mode".into(),
            Value::String(match &view {
                Some(view) => view.mode.get_untracked().as_str().to_owned(),
                None => state.mode.get_untracked().name().to_owned(),
            }),
        );
        object.insert(
            "style".into(),
            Value::String(
                view.as_ref()
                    .map(|view| view.style.get_untracked().as_str().to_owned())
                    .unwrap_or_default(),
            ),
        );
        object.insert(
            "modifiers".into(),
            match &panel {
                Some(panel) if panel.desktop.get_untracked() => {
                    panel.desktop_state.get_untracked().to_json()
                }
                _ => Value::Null,
            },
        );
        object.insert(
            "target".into(),
            state.target.get_untracked().map_or(Value::Null, |target| {
                json!({
                    "origin": target.origin,
                    "purpose": target.purpose,
                    "multiline": target.multiline,
                    "screen": target.screen,
                })
            }),
        );
        object.insert(
            "hiddenByUser".into(),
            Value::Bool(self.hidden_by_user.get_untracked()),
        );
        object.insert(
            "tabletMode".into(),
            Value::Bool(self.shell.inputs.tablet_mode.get_untracked()),
        );
        object.insert(
            "element".into(),
            Value::String(
                panel
                    .as_ref()
                    .map(|panel| panel.element_name.get_untracked())
                    .unwrap_or_default(),
            ),
        );
        object.insert(
            "shift".into(),
            Value::String(
                panel
                    .as_ref()
                    .map(|panel| panel.shift_name.get_untracked())
                    .unwrap_or_default(),
            ),
        );
        object.insert(
            "autoCaps".into(),
            Value::Bool(self.auto_caps_now.get_untracked()),
        );
        object.insert(
            "geometry".into(),
            match &panel {
                Some(panel) => {
                    let mut geometry = Map::new();
                    geometry.insert("x".into(), number(origin.x));
                    geometry.insert("y".into(), number(origin.y));
                    geometry.insert(
                        "width".into(),
                        number(f64::from(panel.item.width.get_untracked())),
                    );
                    geometry.insert("height".into(), number(panel.keys_height.get_untracked()));
                    Value::Object(geometry)
                }
                None => Value::Null,
            },
        );
        object.insert(
            "keys".into(),
            Value::Array(
                panel
                    .as_ref()
                    .map(|panel| {
                        panel
                            .describe_keys()
                            .into_iter()
                            .map(|key| {
                                let mut entry = Map::new();
                                entry.insert("id".into(), Value::String(key.id));
                                entry.insert("label".into(), Value::String(key.label));
                                entry.insert("code".into(), Value::String(key.code));
                                entry.insert("x".into(), number(key.x + origin.x));
                                entry.insert("y".into(), number(key.y + origin.y));
                                entry.insert("width".into(), number(key.width));
                                entry.insert("height".into(), number(key.height));
                                entry.insert(
                                    "moreKeys".into(),
                                    Value::Array(
                                        key.more_keys.into_iter().map(Value::String).collect(),
                                    ),
                                );
                                Value::Object(entry)
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
        );
        object.insert(
            "moreKeys".into(),
            Value::Array(
                panel
                    .as_ref()
                    .and_then(|panel| panel.more_panel.get_untracked())
                    .map(|more| {
                        more.keys
                            .iter()
                            .map(|key| Value::String(key.label.clone()))
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
        );
        object.insert(
            "frameInset".into(),
            number(state.frame_inset(&self.screen.get_untracked())),
        );
        let im = self.im.get_untracked();
        object.insert(
            "inputMethod".into(),
            match &im {
                Some(im) => {
                    let mut entry = Map::new();
                    entry.insert("active".into(), Value::Bool(im.active.get_untracked()));
                    entry.insert("contentHint".into(), json!(im.content_hint.get_untracked()));
                    entry.insert(
                        "contentPurpose".into(),
                        json!(im.content_purpose.get_untracked()),
                    );
                    entry.insert("cursor".into(), json!(im.cursor.get_untracked()));
                    // `surroundingText.length`: UTF-16 code units, as JavaScript counts them.
                    entry.insert(
                        "textLength".into(),
                        json!(im.surrounding_text.with(|text| text.encode_utf16().count())),
                    );
                    entry.insert("serial".into(), json!(im.serial.get_untracked()));
                    Value::Object(entry)
                }
                None => Value::Null,
            },
        );
        let atspi = self.atspi.get_untracked();
        object.insert(
            "accessible".into(),
            match &atspi {
                Some(atspi) => {
                    let mut entry = Map::new();
                    entry.insert(
                        "editableFocused".into(),
                        Value::Bool(atspi.editable_focused.get_untracked()),
                    );
                    entry.insert("role".into(), Value::String(atspi.role.get_untracked()));
                    entry.insert(
                        "password".into(),
                        Value::Bool(atspi.password.get_untracked()),
                    );
                    entry.insert(
                        "stale".into(),
                        Value::Bool(self.atspi_stale.get_untracked()),
                    );
                    Value::Object(entry)
                }
                None => Value::Null,
            },
        );
        let mut available = Map::new();
        available.insert(
            "inputMethod".into(),
            Value::Bool(
                im.as_ref()
                    .is_some_and(|im| im.input_method_available.get_untracked()),
            ),
        );
        available.insert(
            "inputMethodReason".into(),
            Value::String(match &im {
                Some(im) => im.input_method_reason.get_untracked(),
                None if self.im_bridge.borrow().is_none() => "not loaded".to_owned(),
                None => "runtime".to_owned(),
            }),
        );
        available.insert(
            "virtualKeyboard".into(),
            Value::Bool(
                im.as_ref()
                    .is_some_and(|im| im.virtual_keyboard_available.get_untracked()),
            ),
        );
        available.insert(
            "atspi".into(),
            Value::Bool(
                atspi
                    .as_ref()
                    .is_some_and(|atspi| atspi.available.get_untracked()),
            ),
        );
        object.insert("available".into(), Value::Object(available));
        Value::Object(object)
    }

    /// IPC `toggle(output: string): string`: hides when shown, else brings it back and asks for it; answers `shown`,
    /// `hidden` or `no field has the focus`.
    pub fn ipc_toggle(&self, output: &str) -> String {
        // The QML takes the output and does not use it either.
        let _ = output;
        if self.shown.get_untracked() {
            self.hide("ipc");
        } else {
            self.bring_back();
            self.shell_requested.set(true);
        }
        if self.shown.get_untracked() {
            "shown".to_owned()
        } else if self.target.get_untracked().is_some() {
            "hidden".to_owned()
        } else {
            "no field has the focus".to_owned()
        }
    }

    /// IPC `hide(): void`.
    pub fn ipc_hide(&self) {
        self.hide("ipc");
    }

    /// IPC `state(): string`: `ipc::js_json(&describe())`.
    pub fn ipc_state(&self) -> String {
        js_json(&self.describe())
    }

    /// IPC `fake(output: string, purpose: string): string` (dev): an empty output removes the fake field (`removed`);
    /// else a new fake field, answering `JSON.stringify(fakeTarget)`.
    pub fn ipc_fake(&self, output: &str, purpose: &str) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        if output.is_empty() {
            self.fake_target.set(None);
            return "removed".to_owned();
        }
        self.fake_session.set(self.fake_session.get_untracked() + 1);
        self.fake_text.set(String::new());
        self.fake_keys.set(Vec::new());
        let fake = FakeTarget {
            screen: output.to_owned(),
            purpose: if purpose.is_empty() {
                "normal".to_owned()
            } else {
                purpose.to_owned()
            },
        };
        self.fake_target.set(Some(fake.clone()));
        self.bring_back();
        js_json(&json!({"screen": fake.screen, "purpose": fake.purpose}))
    }

    /// IPC `typed(): string` (dev): `{"text": ..., "keys": [...]}` since the last call.
    pub fn ipc_typed(&self) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        let result = json!({
            "text": self.fake_text.get_untracked(),
            "keys": self.fake_keys.get_untracked(),
        });
        self.fake_text.set(String::new());
        self.fake_keys.set(Vec::new());
        js_json(&result)
    }

    /// IPC `press(x: real, y: real): string` (dev): one finger at the output's logical pixels; `hidden` or `ok`.
    pub fn ipc_press(&self, x: f64, y: f64) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        let (Some(at), Some(view)) = (self.panel_point(x, y), self.shown_view()) else {
            return "hidden".to_owned();
        };
        view.panel.play_press(at.x, at.y);
        "ok".to_owned()
    }

    /// IPC `move(x: real, y: real, ms: int): string` (dev): the played finger moves there over `ms` (10 ms steps).
    pub fn ipc_move(&self, x: f64, y: f64, ms: i64) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        let (Some(at), Some(view)) = (self.panel_point(x, y), self.shown_view()) else {
            return "hidden".to_owned();
        };
        self.move_play_state.set(MovePlay {
            from: view.panel.played_at.get_untracked(),
            to: at,
            started: self.now(),
            duration: ms as f64,
        });
        self.move_play.restart();
        "ok".to_owned()
    }

    /// IPC `release(): string` (dev).
    pub fn ipc_release(&self) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        self.move_play.stop();
        let Some(view) = self.shown_view() else {
            return "hidden".to_owned();
        };
        view.panel.play_release();
        "ok".to_owned()
    }

    /// IPC `cancel(): string` (dev).
    pub fn ipc_cancel(&self) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        self.move_play.stop();
        let Some(view) = self.shown_view() else {
            return "hidden".to_owned();
        };
        view.panel.play_cancel();
        "ok".to_owned()
    }

    /// IPC `tap(id: string): string` (dev): `hidden`, `ok` or `no such key`.
    pub fn ipc_tap(&self, id: &str) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        let Some(view) = self.shown_view() else {
            return "hidden".to_owned();
        };
        if view.panel.tap_key(id) {
            "ok".to_owned()
        } else {
            "no such key".to_owned()
        }
    }

    /// IPC `longpress(id: string, pick: int): string` (dev).
    pub fn ipc_longpress(&self, id: &str, pick: i64) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        let Some(view) = self.shown_view() else {
            return "hidden".to_owned();
        };
        if view.panel.long_press_key(id, pick) {
            "ok".to_owned()
        } else {
            "no such key".to_owned()
        }
    }

    /// IPC `place(x: real, y: real): string` (dev): `hidden`, `in the frame`, or the clamped place as JSON.
    pub fn ipc_place(&self, x: f64, y: f64) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        let Some(view) = self.shown_view() else {
            return "hidden".to_owned();
        };
        if view.framed.get_untracked() {
            return "in the frame".to_owned();
        }
        let place = view.move_to(x, y);
        let mut object = Map::new();
        object.insert("x".into(), number(place.x));
        object.insert("y".into(), number(place.y));
        js_json(&Value::Object(object))
    }

    /// Registers the IPC target `keyboard` (the functions above) on `server`; `new` keeps the handler.
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        fn string(args: &[IpcValue], index: usize) -> String {
            match args.get(index) {
                Some(IpcValue::String(text)) => text.clone(),
                _ => String::new(),
            }
        }
        fn real(args: &[IpcValue], index: usize) -> f64 {
            match args.get(index) {
                Some(IpcValue::Real(value)) => *value,
                Some(IpcValue::Int(value)) => *value as f64,
                _ => 0.0,
            }
        }
        fn int(args: &[IpcValue], index: usize) -> i64 {
            match args.get(index) {
                Some(IpcValue::Int(value)) => *value,
                Some(IpcValue::Real(value)) => *value as i64,
                _ => 0,
            }
        }
        type Answer = fn(&Keyboard, &[IpcValue]) -> String;
        type Function = (&'static str, &'static [(&'static str, IpcType)], Answer);
        // In the QML IpcHandler's order (`ipc show` lists them so).
        let functions: [Function; 12] = [
            (
                "toggle",
                &[("output", IpcType::String)],
                |keyboard, args| keyboard.ipc_toggle(&string(args, 0)),
            ),
            ("hide", &[], |keyboard, _| {
                keyboard.ipc_hide();
                String::new()
            }),
            ("state", &[], |keyboard, _| keyboard.ipc_state()),
            (
                "fake",
                &[("output", IpcType::String), ("purpose", IpcType::String)],
                |keyboard, args| keyboard.ipc_fake(&string(args, 0), &string(args, 1)),
            ),
            ("typed", &[], |keyboard, _| keyboard.ipc_typed()),
            (
                "press",
                &[("x", IpcType::Real), ("y", IpcType::Real)],
                |keyboard, args| keyboard.ipc_press(real(args, 0), real(args, 1)),
            ),
            (
                "move",
                &[
                    ("x", IpcType::Real),
                    ("y", IpcType::Real),
                    ("ms", IpcType::Int),
                ],
                |keyboard, args| keyboard.ipc_move(real(args, 0), real(args, 1), int(args, 2)),
            ),
            ("release", &[], |keyboard, _| keyboard.ipc_release()),
            ("cancel", &[], |keyboard, _| keyboard.ipc_cancel()),
            ("tap", &[("id", IpcType::String)], |keyboard, args| {
                keyboard.ipc_tap(&string(args, 0))
            }),
            (
                "longpress",
                &[("id", IpcType::String), ("pick", IpcType::Int)],
                |keyboard, args| keyboard.ipc_longpress(&string(args, 0), int(args, 1)),
            ),
            (
                "place",
                &[("x", IpcType::Real), ("y", IpcType::Real)],
                |keyboard, args| keyboard.ipc_place(real(args, 0), real(args, 1)),
            ),
        ];
        for (name, params, answer) in functions {
            let weak = Rc::downgrade(self);
            let void = name == "hide";
            handler.function(
                name,
                params,
                if void { IpcType::Void } else { IpcType::String },
                move |args| match weak.upgrade() {
                    Some(keyboard) => {
                        let text = answer(&keyboard, args);
                        if void {
                            IpcValue::Void
                        } else {
                            IpcValue::String(text)
                        }
                    }
                    None => IpcValue::Void,
                },
            );
        }
        handler
    }

    /// Replaces `Date.now()` (tests).
    #[cfg(test)]
    pub(crate) fn set_clock(&self, now: impl Fn() -> f64 + 'static) {
        *self.now.borrow_mut() = Rc::new(now);
    }

    /// The grace timer ran out (tests: without waiting on the loop).
    #[cfg(test)]
    pub(crate) fn grace_elapsed(&self) {
        if self.grace_timer.running.get_untracked() {
            self.grace_timer.stop();
            if self.raw_target.get_untracked().is_none() {
                self.apply_target(None);
            }
        }
    }

    /// The stale timer ran out (tests).
    #[cfg(test)]
    pub(crate) fn stale_elapsed(&self) {
        if self.stale_timer.running.get_untracked() {
            self.stale_timer.stop();
            self.atspi_stale.set(true);
        }
    }

    /// Whether the grace and the stale timers run (tests).
    #[cfg(test)]
    pub(crate) fn timers_running(&self) -> (bool, bool) {
        (
            self.grace_timer.running.get_untracked(),
            self.stale_timer.running.get_untracked(),
        )
    }

    /// A password's typed lengths (tests).
    #[cfg(test)]
    fn typed_lengths(&self) -> (Vec<usize>, Vec<usize>) {
        let lengths = self.typed_lengths.borrow();
        (lengths.all.clone(), lengths.since_done.clone())
    }
}

impl Module for Keyboard {
    /// Closes the windows (they publish no inset and no rect any more).
    fn close(&self) {
        let windows = self.windows.borrow_mut().take();
        drop(windows);
        self.move_play.stop();
        self.grace_timer.stop();
        self.stale_timer.stop();
        self.ipc_handler.borrow_mut().take();
    }
}

#[cfg(test)]
mod tests;
