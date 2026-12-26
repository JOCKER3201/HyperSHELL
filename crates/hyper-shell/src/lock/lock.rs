// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/Lock.qml
// See LICENSES/Apache-2.0.txt.
//
// The lock screen, Android's keyguard and bouncer on Wayland's session lock (ext-session-lock-v1): while locked, the
// compositor shows nothing of the session but a lock surface on every screen (LockScreen). One screen, the focused
// one when locking or the last one touched, shows the lock screen and the bouncer; the others show a clock, as Android
// shows a clock on its other displays (KeyguardDisplayManager.java).
//
// It locks on ShellState's lock request (`hyper-shell ipc shell lock`, and the idle policy), on `hyper-shell ipc lock
// lock` and on logind's lock request (`loginctl lock-session`, LogindLock). It unlocks only after PAM accepted the
// password (AuthController, PamAuthenticator); there is no other way. If the shell dies while locked, the compositor
// keeps the session locked. Coming back, the shell locks again before anything else, from a marker in the user's
// runtime directory, which Hyprland allows with misc:allow_session_lock_restore.
//
// PORT: `WlSessionLock` + `WlSessionLockSurface` are `hypertk::SessionLock` (made by `requestLock` when the compositor
// may lock, dropped after `unlock`) with `SessionLock::per_screen` filling every `LockWindow` with a `LockScreen`;
// `secure` is the lock's `is_locked`. `sessionLock.locked` is `session_held` (true from the request until the unlock,
// the compositor's `finished` or a failed request; a headless context holds nothing but the flag). `PersistentProperties`
// (Quickshell's reload) has no counterpart: the shell has no live reload (docs/SHELL.md, shell.rs), so only the marker
// file carries the lock across a restart. The `Process`es running `hyprctl -j locked`, `hyprctl -j getoption
// misc:allow_session_lock_restore` and `hyprctl -j devices` are requests to Hyprland's IPC (`HyprlandState::request`),
// or the stand-in program of `HYPER_SHELL_HYPRCTL` (`services::hyprland::run_stand_in`) when it is set; a request that
// fails is the QML's command that could not start (a stand-in that ran answers what it printed, as `onExited` with
// the collected text); a newer `-j devices` drops the answer of an older one (`running = false` kills it). The
// notifications come from the Notifications module's store, which this build always has (the QML loads
// LockNotificationSource.qml when that file exists). `Binding { target: ShellState; property: "locked" }` is a
// one-way binding of `ShellState::locked` set in `new`. `Keys` events reach `note_key` as keysym, text and Shift.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::lock::{auth_flow, lock_guard};
use hypertk::core::EventLoop;
use hypertk::{
    IpcHandler, IpcServer, IpcType, IpcValue, LockWindow, Memo, Prop, SessionLock, Signal,
    Subscription, Timer,
};

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::theme::Theme;
use crate::lock::auth_controller::AuthController;
use crate::lock::lock_notifications::LockNotification;
use crate::lock::lock_screen::LockScreen;
use crate::lock::logind_lock::LogindLock;
use crate::lock::pam_authenticator::PamAuthenticator;
use crate::services::hyprland::run_stand_in;
use crate::shell::Module;

/// The IPC target (`qs ipc call lock ...`).
pub const IPC_TARGET: &str = "lock";
/// `unlockDuration`: Android's canned unlock takes 300 ms (KeyguardUnlockAnimationController.kt,
/// UNLOCK_ANIMATION_DURATION_MS).
pub const UNLOCK_DURATION_MS: u64 = 300;
/// The marker in `$XDG_RUNTIME_DIR`: "1\n" while locked, "0\n" after the unlock.
pub const MARKER_FILE: &str = "hyper-shell-locked";
/// `lockWatch`: the lock is asked for again every 500 ms while it should be held and is not ...
pub const LOCK_WATCH_MS: u64 = 500;
/// ... and given up after this many attempts (ten seconds).
pub const LOCK_WATCH_ATTEMPTS: u32 = 20;
/// `capsRefresh`: after Caps Lock is pressed, the keyboard's state settles before it is read.
pub const CAPS_REFRESH_MS: u64 = 150;
/// The answer of the dev functions without `HYPER_SHELL_DEV=1` (Lock.qml's text).
pub const DEV_NEEDED: &str = "HYPER_SHELL_DEV=1 needed";
/// The keysym of Caps Lock (`Qt.Key_CapsLock`; xkbcommon's `XKB_KEY_Caps_Lock`).
pub const KEYSYM_CAPS_LOCK: u32 = 0xffe5;

/// The warning when Hyprland would refuse the lock (Lock.qml's text).
const RESTORE_WARNING: &str = "Lock: the session is locked already, and Hyprland lets no other lock take over without misc:allow_session_lock_restore";
/// The warning when the watch gives up (Lock.qml's text).
const WATCH_WARNING: &str = "Lock: the compositor did not lock the session";

/// The lock screen module (`Lock.qml`): the session lock with a `LockScreen` on every screen while locked, the
/// password check, logind's side, the marker file, the IPC target `lock`. On a headless context it never asks the
/// compositor for a lock (there is none): `locked` and the bouncer's state still follow `lock()`, `show_bouncer`,
/// `hide_bouncer` and the controller, so that the screens' contents can be tested on headless windows.
pub struct Lock {
    /// `locked`: the session is locked or being locked.
    pub locked: Prop<bool>,
    /// `secure`: the compositor confirmed that every screen is covered (`SessionLock::is_locked`).
    pub secure: Memo<bool>,
    /// `activeScreen`: the output that shows the lock screen and the bouncer.
    pub active_screen: Prop<String>,
    /// `bouncerShown`.
    pub bouncer_shown: Prop<bool>,
    /// `unlocking`: the password was right; the lock goes after the unlock animation.
    pub unlocking: Prop<bool>,
    /// `capsLock`: from Hyprland's device list and from typed letters.
    pub caps_lock: Prop<bool>,
    /// `auth`: the password check behind the bouncer.
    pub auth: Rc<AuthController>,
    /// `dev`: `HYPER_SHELL_DEV=1`.
    pub dev: bool,
    /// `notifications`: what the lock screen shows, newest first.
    pub notifications: Memo<Vec<LockNotification>>,
    /// `keyboardTapRequested(id)`: with `HYPER_SHELL_DEV=1`, a tap played on a key of the active screen's on-screen
    /// keyboard.
    pub keyboard_tap_requested: Signal<String>,
    shell: Shell,
    /// The lock surfaces' contents while locked (one per screen).
    screens: RefCell<Vec<Rc<LockScreen>>>,
    /// The IPC target, held while the module lives.
    ipc_handler: RefCell<Option<IpcHandler>>,
    inner: Inner,
}

/// What Lock.qml keeps in its children.
struct Inner {
    /// `secure`'s value: `SessionLock::is_locked` of the held lock.
    secure: Prop<bool>,
    /// `sessionLock.locked`: the lock is held (asked for, or locked).
    session_held: Prop<bool>,
    /// The compositor's lock while held (with an app).
    session_lock: RefCell<Option<SessionLock>>,
    /// Its `is_locked`, `locked` and `finished` subscriptions.
    session_subscriptions: RefCell<Vec<Subscription>>,
    /// How often the lock was asked of the compositor (`sessionLock.locked = true`; tests).
    lock_requests: Cell<u32>,
    /// `lockCheck.running`, `restoreCheck.running`.
    lock_check_running: Cell<bool>,
    restore_check_running: Cell<bool>,
    /// The generation of the latest `-j devices` request.
    devices_generation: Cell<u64>,
    /// `lockWatch.attempts`.
    watch_attempts: Cell<u32>,
    unlock_timer: Timer,
    lock_watch: Timer,
    caps_refresh: Timer,
    /// `marker.path`.
    marker: Option<PathBuf>,
    logind: Rc<LogindLock>,
    subscriptions: RefCell<Vec<Subscription>>,
    /// The `Rc` the module lives in.
    this: Weak<Lock>,
}

impl Lock {
    /// The module: binds `ShellState::locked`, follows `ShellState::lock_requested` and logind (`LogindLock`), reads
    /// the marker (a "1" locks at once), registers the IPC target `lock` on `shell.ipc` when there is one.
    pub fn new(shell: &Shell) -> Result<Rc<Lock>, hypertk::Error> {
        let authenticator = PamAuthenticator::new(shell);
        let auth = AuthController::new(authenticator);
        let logind = LogindLock::new(shell);
        let notifications = crate::lock::lock_notification_source::lock_notifications(shell);
        let secure = Prop::new(false);
        let marker = shell
            .hooks
            .runtime_dir
            .as_ref()
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| dir.join(MARKER_FILE));
        let lock = Rc::new_cyclic(|this: &Weak<Lock>| {
            let unlock_timer = Timer::with_interval(Duration::from_millis(UNLOCK_DURATION_MS));
            {
                let this = this.clone();
                unlock_timer
                    .triggered
                    .connect(move |_| {
                        if let Some(lock) = this.upgrade() {
                            lock.on_unlock_timer();
                        }
                    })
                    .detach();
            }
            let lock_watch = Timer::with_interval(Duration::from_millis(LOCK_WATCH_MS));
            lock_watch.repeat.set(true);
            {
                let this = this.clone();
                lock_watch
                    .triggered
                    .connect(move |_| {
                        if let Some(lock) = this.upgrade() {
                            lock.on_watch();
                        }
                    })
                    .detach();
            }
            let caps_refresh = Timer::with_interval(Duration::from_millis(CAPS_REFRESH_MS));
            {
                let this = this.clone();
                caps_refresh
                    .triggered
                    .connect(move |_| {
                        if let Some(lock) = this.upgrade() {
                            lock.refresh_caps_lock();
                        }
                    })
                    .detach();
            }
            Lock {
                locked: Prop::new(false),
                secure: secure.read_only(),
                active_screen: Prop::new(String::new()),
                bouncer_shown: Prop::new(false),
                unlocking: Prop::new(false),
                caps_lock: Prop::new(false),
                auth,
                dev: shell.hooks.dev,
                notifications,
                keyboard_tap_requested: Signal::new(),
                shell: shell.clone(),
                screens: RefCell::new(Vec::new()),
                ipc_handler: RefCell::new(None),
                inner: Inner {
                    secure,
                    session_held: Prop::new(false),
                    session_lock: RefCell::new(None),
                    session_subscriptions: RefCell::new(Vec::new()),
                    lock_requests: Cell::new(0),
                    lock_check_running: Cell::new(false),
                    restore_check_running: Cell::new(false),
                    devices_generation: Cell::new(0),
                    watch_attempts: Cell::new(0),
                    unlock_timer,
                    lock_watch,
                    caps_refresh,
                    marker,
                    logind,
                    subscriptions: RefCell::new(Vec::new()),
                    this: this.clone(),
                },
            }
        });
        lock.wire();
        if let Some(server) = &shell.ipc {
            let handler = lock.register_ipc(server);
            *lock.ipc_handler.borrow_mut() = Some(handler);
        }
        // `Component.onCompleted`: a marker "1" locks at once.
        let marked = lock
            .inner
            .marker
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .is_some_and(|text| text.trim() == "1");
        if marked {
            lock.lock();
        }
        Ok(lock)
    }

    /// The bindings and connections of Lock.qml.
    fn wire(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        // `lockWatch.running: root.locked && !root.unlocking && !sessionLock.locked`.
        {
            let (locked, unlocking, held) = (
                self.locked.clone(),
                self.unlocking.clone(),
                self.inner.session_held.clone(),
            );
            self.inner
                .lock_watch
                .running
                .bind(move || locked.get() && !unlocking.get() && !held.get());
        }
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.inner.lock_watch.running.on_change(move |&running| {
                if let Some(lock) = weak.upgrade()
                    && !running
                {
                    lock.inner.watch_attempts.set(0);
                }
            }));
        }
        // `AuthController { onUnlocked }`.
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.auth.unlocked.connect(move |_| {
                let Some(lock) = weak.upgrade() else {
                    return;
                };
                if !lock.locked.get_untracked() {
                    return;
                }
                lock.unlocking.set(true);
                lock.inner.unlock_timer.restart();
            }));
        }
        // `Connections { target: ShellState; onLockRequested }`.
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.shell.shell_state.lock_requested.connect(move |_| {
                if let Some(lock) = weak.upgrade() {
                    lock.lock();
                }
            }));
        }
        // `LogindLock { lockedHint: root.locked && root.secure; onLockRequested: root.lock() }`.
        {
            let (locked, secure) = (self.locked.clone(), self.secure.clone());
            self.inner
                .logind
                .locked_hint
                .bind(move || locked.get() && secure.get());
        }
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.inner.logind.lock_requested.connect(move |_| {
                if let Some(lock) = weak.upgrade() {
                    lock.lock();
                }
            }));
        }
        // `Binding { target: ShellState; property: "locked"; value: root.locked }`.
        {
            let locked = self.locked.clone();
            self.shell.shell_state.locked.bind(move || locked.get());
        }
        *self.inner.subscriptions.borrow_mut() = subscriptions;
    }

    /// The event loop the stand-in programs run on.
    fn event_loop(&self) -> Option<EventLoop> {
        self.shell
            .app
            .as_ref()
            .map(hypertk::App::event_loop)
            .or_else(EventLoop::current)
    }

    /// `hyprctl ARGS` as the QML runs it: the stand-in program, else the request to Hyprland's IPC.
    fn hyprctl(
        &self,
        args: &[&str],
        command: &str,
        done: impl FnOnce(std::io::Result<String>) + 'static,
    ) {
        match &self.shell.hooks.hyprctl {
            Some(program) => run_stand_in(self.event_loop().as_ref(), program, args, done),
            None => self.shell.services.hyprland.request(command, done),
        }
    }

    /// `lock()`: during the unlock animation it keeps the session locked; else closes the shell's overlays, resets
    /// the controller and the bouncer, makes the focused screen active, writes the marker and asks for the lock.
    pub fn lock(&self) {
        if self.unlocking.get_untracked() {
            // A lock request during the unlock animation keeps the session locked.
            self.inner.unlock_timer.stop();
            self.unlocking.set(false);
            self.auth.reset();
            self.bouncer_shown.set(false);
            return;
        }
        if self.locked.get_untracked() {
            return;
        }
        self.shell.shell_state.close_all();
        self.auth.reset();
        self.bouncer_shown.set(false);
        self.caps_lock.set(false);
        self.active_screen
            .set(self.shell.shell_state.focused_screen());
        self.locked.set(true);
        self.write_marker(true);
        self.request_lock();
    }

    /// `requestLock()`: asks Hyprland whether a lock would be denied before asking for it (lock_guard).
    fn request_lock(&self) {
        if self.inner.session_held.get_untracked()
            || self.inner.lock_check_running.get()
            || self.inner.restore_check_running.get()
        {
            return;
        }
        self.inner.lock_check_running.set(true);
        let weak = self.this();
        self.hyprctl(&["-j", "locked"], "j/locked", move |reply| {
            if let Some(lock) = weak.upgrade() {
                lock.on_lock_check(reply);
            }
        });
    }

    /// A weak handle of this module (for the requests' callbacks).
    fn this(&self) -> Weak<Lock> {
        self.inner.this.clone()
    }

    /// `lockCheck.onExited` (an answer), or `onRunningChanged` without one (the command could not start).
    fn on_lock_check(&self, reply: std::io::Result<String>) {
        self.inner.lock_check_running.set(false);
        let may_lock = self.locked.get_untracked() && !self.unlocking.get_untracked();
        match reply {
            Ok(text) => {
                if lock_guard::session_locked(&text) == Some(true) {
                    self.request_restore_check();
                } else if may_lock {
                    self.hold_session_lock(true);
                }
            }
            // hyprctl could not start: nothing is known, so the lock is asked for anyway, as for a compositor other
            // than Hyprland. Waiting for an answer that never comes would leave the session open.
            Err(_) => {
                if may_lock && !self.inner.session_held.get_untracked() {
                    self.hold_session_lock(true);
                }
            }
        }
    }

    /// `restoreCheck.running = true`.
    fn request_restore_check(&self) {
        self.inner.restore_check_running.set(true);
        let weak = self.this();
        self.hyprctl(
            &["-j", "getoption", "misc:allow_session_lock_restore"],
            "j/getoption misc:allow_session_lock_restore",
            move |reply| {
                if let Some(lock) = weak.upgrade() {
                    lock.on_restore_check(reply);
                }
            },
        );
    }

    /// `restoreCheck.onExited` (a command that could not start never exits).
    fn on_restore_check(&self, reply: std::io::Result<String>) {
        self.inner.restore_check_running.set(false);
        let Ok(text) = reply else {
            return;
        };
        if !self.locked.get_untracked() || self.unlocking.get_untracked() {
            return;
        }
        if lock_guard::may_request(Some(true), lock_guard::restore_allowed(&text)) {
            self.hold_session_lock(true);
        } else if self.inner.watch_attempts.get() == 0 {
            log::warn!("{RESTORE_WARNING}");
        }
    }

    /// `sessionLock.locked = held`: true asks the compositor for the lock and fills every screen; false unlocks.
    fn hold_session_lock(&self, held: bool) {
        if !held {
            self.inner.session_subscriptions.borrow_mut().clear();
            let session_lock = self.inner.session_lock.borrow_mut().take();
            if let Some(session_lock) = session_lock {
                session_lock.unlock();
            }
            self.screens.borrow_mut().clear();
            self.inner.secure.set(false);
            self.inner.session_held.set(false);
            return;
        }
        if self.inner.session_held.get_untracked() {
            return;
        }
        self.inner
            .lock_requests
            .set(self.inner.lock_requests.get() + 1);
        self.inner.session_held.set(true);
        let Some(app) = self.shell.app.as_ref() else {
            return;
        };
        match SessionLock::lock(app) {
            Ok(session_lock) => self.adopt_session_lock(session_lock),
            Err(error) => {
                log::warn!("Lock: {error}");
                self.inner.session_held.set(false);
            }
        }
    }

    /// Follows a new compositor lock: `secure`, the end it may take (`finished`), and a `LockScreen` on every screen.
    fn adopt_session_lock(&self, session_lock: SessionLock) {
        let mut subscriptions = Vec::new();
        {
            let secure = self.inner.secure.clone();
            let is_locked = session_lock.is_locked();
            secure.set(is_locked.get_untracked());
            subscriptions.push(is_locked.on_change(move |&locked| secure.set(locked)));
        }
        {
            // `finished`: refused, or the lock ended without unlock: it is dropped, and the watch asks again.
            let weak = self.this();
            subscriptions.push(session_lock.finished().connect(move |_| {
                if let Some(lock) = weak.upgrade() {
                    lock.inner.session_subscriptions.borrow_mut().clear();
                    lock.inner.session_lock.borrow_mut().take();
                    lock.screens.borrow_mut().clear();
                    lock.inner.secure.set(false);
                    lock.inner.session_held.set(false);
                }
            }));
        }
        *self.inner.session_subscriptions.borrow_mut() = subscriptions;
        *self.inner.session_lock.borrow_mut() = Some(session_lock.clone());
        let weak = self.this();
        session_lock.per_screen(move |window| {
            if let Some(lock) = weak.upgrade() {
                lock.fill_window(window);
            }
        });
    }

    /// `WlSessionLockSurface`: the window's colour and a `LockScreen` filling it.
    fn fill_window(self: &Rc<Self>, window: &LockWindow) {
        // Opaque to the eye, so the compositor's own colour never shows through, yet with an alpha channel: 8 bits
        // per colour like the shell's other windows.
        {
            let theme = self.shell.theme.clone();
            window.window().color().bind(move || {
                Theme::with_alpha(theme.surface_container_lowest.get(), 254.0 / 255.0)
            });
        }
        let profile =
            ScreenProfile::new(&self.shell, ScreenInfo::from_screen(&window.lock_screen()));
        let screen = LockScreen::new(&self.shell, self, profile, &window.window().content_item());
        screen.item.force_active_focus();
        {
            let (weak, screen) = (Rc::downgrade(self), Rc::downgrade(&screen));
            window
                .window()
                .closed()
                .connect(move |_| {
                    if let (Some(lock), Some(screen)) = (weak.upgrade(), screen.upgrade()) {
                        lock.screens
                            .borrow_mut()
                            .retain(|other| !Rc::ptr_eq(other, &screen));
                    }
                })
                .detach();
        }
        let names = self.shell.screen_names.get_untracked();
        let order = |screen: &LockScreen| {
            names
                .iter()
                .position(|name| *name == screen.screen_name)
                .unwrap_or(usize::MAX)
        };
        let mut screens = self.screens.borrow_mut();
        screens.push(screen);
        screens.sort_by_key(|screen| order(screen));
    }

    /// `writeMarker(isLocked)`.
    fn write_marker(&self, locked: bool) {
        if let Some(path) = &self.inner.marker
            && let Err(error) = std::fs::write(path, if locked { "1\n" } else { "0\n" })
        {
            log::debug!("{}: {error}", path.display());
        }
    }

    /// `unlockTimer.onTriggered`.
    fn on_unlock_timer(&self) {
        // Only the controller's unlocked() starts this timer, and it emits that only after PAM's success.
        if !self.unlocking.get_untracked() {
            return;
        }
        // Overlays asked for while locked (a gesture, IPC) were opened unseen under the lock: they do not come up all
        // at once with the unlock.
        self.shell.shell_state.close_all();
        self.hold_session_lock(false);
        self.unlocking.set(false);
        self.bouncer_shown.set(false);
        self.locked.set(false);
        self.write_marker(false);
        self.auth.reset();
    }

    /// `lockWatch.onTriggered`.
    fn on_watch(&self) {
        let attempts = self.inner.watch_attempts.get() + 1;
        self.inner.watch_attempts.set(attempts);
        if attempts > LOCK_WATCH_ATTEMPTS {
            log::warn!("{WATCH_WARNING}");
            self.locked.set(false);
            self.bouncer_shown.set(false);
            self.write_marker(false);
            self.auth.reset();
            return;
        }
        self.request_lock();
    }

    /// `showBouncer(screen)`: while locked and not unlocking; a non-empty screen becomes the active one; Caps Lock is
    /// read again when the bouncer comes.
    pub fn show_bouncer(&self, screen: &str) {
        if !self.locked.get_untracked() || self.unlocking.get_untracked() {
            return;
        }
        if !screen.is_empty() {
            self.active_screen.set(screen.to_owned());
        }
        if !self.bouncer_shown.get_untracked() {
            self.bouncer_shown.set(true);
            self.refresh_caps_lock();
        }
    }

    /// `hideBouncer()`: not while unlocking; cancels the attempt and clears the field.
    pub fn hide_bouncer(&self) {
        if self.unlocking.get_untracked() {
            return;
        }
        self.bouncer_shown.set(false);
        self.auth.cancel();
    }

    /// `noteKey(event)`: a key typed on the lock screen or into the bouncer: Caps Lock toggles `caps_lock` and reads
    /// the devices 150 ms later; a letter tells Caps Lock's state (`auth_flow::caps_lock_from_key`). `keysym` is the
    /// key's keysym, `text` its text ("" for none), `shift` whether Shift is held.
    pub fn note_key(&self, keysym: u32, text: &str, shift: bool) {
        if keysym == KEYSYM_CAPS_LOCK {
            self.caps_lock.set(!self.caps_lock.get_untracked());
            self.inner.caps_refresh.restart();
            return;
        }
        if let Some(caps) = auth_flow::caps_lock_from_key(text, shift) {
            self.caps_lock.set(caps);
        }
    }

    /// `refreshCapsLock()`: reads Caps Lock from Hyprland's device list (`-j devices`,
    /// `auth_flow::caps_lock_from_devices`).
    pub fn refresh_caps_lock(&self) {
        let generation = self.inner.devices_generation.get() + 1;
        self.inner.devices_generation.set(generation);
        let weak = self.this();
        self.hyprctl(&["-j", "devices"], "j/devices", move |reply| {
            let Some(lock) = weak.upgrade() else {
                return;
            };
            if lock.inner.devices_generation.get() != generation {
                return;
            }
            if let Ok(text) = reply
                && let Some(caps) = auth_flow::caps_lock_from_devices(&text)
            {
                lock.caps_lock.set(caps);
            }
        });
    }

    /// The contents of the lock surfaces while locked, in the screens' order (tests, the IPC's played taps).
    #[allow(
        dead_code,
        reason = "the module's interface (docs/SHELL-P4.md), read by its tests"
    )]
    pub fn screens(&self) -> Vec<Rc<LockScreen>> {
        self.screens.borrow().clone()
    }

    /// IPC `isLocked(): bool`.
    pub fn is_locked(&self) -> bool {
        self.locked.get_untracked()
    }

    /// IPC `showBouncer(): string`: without dev `HYPER_SHELL_DEV=1 needed`; not locked `not locked`; else shows the
    /// bouncer on the active screen, `ok`.
    pub fn ipc_show_bouncer(&self) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        if !self.locked.get_untracked() {
            return "not locked".to_owned();
        }
        self.show_bouncer(&self.active_screen.get_untracked());
        "ok".to_owned()
    }

    /// IPC `tapKey(id: string): string`: without dev `HYPER_SHELL_DEV=1 needed`; without a bouncer shown `no bouncer`;
    /// else emits `keyboard_tap_requested(id)`, `ok`.
    pub fn ipc_tap_key(&self, id: &str) -> String {
        if !self.dev {
            return DEV_NEEDED.to_owned();
        }
        if !self.locked.get_untracked() || !self.bouncer_shown.get_untracked() {
            return "no bouncer".to_owned();
        }
        self.keyboard_tap_requested.emit(id.to_owned());
        "ok".to_owned()
    }

    /// Registers the IPC target `lock` (`lock(): void`, `isLocked(): bool`, `showBouncer(): string`,
    /// `tapKey(id: string): string`) on `server`; `new` keeps the handler.
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        {
            let weak = Rc::downgrade(self);
            handler.function("lock", &[], IpcType::Void, move |_| {
                if let Some(lock) = weak.upgrade() {
                    lock.lock();
                }
                IpcValue::Void
            });
        }
        {
            let weak = Rc::downgrade(self);
            handler.function("isLocked", &[], IpcType::Bool, move |_| {
                IpcValue::Bool(weak.upgrade().is_some_and(|lock| lock.is_locked()))
            });
        }
        {
            let weak = Rc::downgrade(self);
            handler.function("showBouncer", &[], IpcType::String, move |_| {
                match weak.upgrade() {
                    Some(lock) => IpcValue::String(lock.ipc_show_bouncer()),
                    None => IpcValue::Void,
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            handler.function(
                "tapKey",
                &[("id", IpcType::String)],
                IpcType::String,
                move |args| {
                    let id = match args.first() {
                        Some(IpcValue::String(id)) => id.clone(),
                        _ => String::new(),
                    };
                    match weak.upgrade() {
                        Some(lock) => IpcValue::String(lock.ipc_tap_key(&id)),
                        None => IpcValue::Void,
                    }
                },
            );
        }
        handler
    }
}

impl Module for Lock {
    /// Shutdown: the lock surfaces close with the shell; a session that is locked stays locked (the protocol's rule:
    /// the compositor keeps it locked when the client goes), and the marker stays "1".
    fn close(&self) {
        self.screens.borrow_mut().clear();
        self.ipc_handler.borrow_mut().take();
    }
}

/// What the unit tests of the lock's files share.
#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fresh directory of a test: `<target>/tmp/hyper-shell/lock-<name>-...` (cargo gives unit tests no
    /// `CARGO_TARGET_TMPDIR`; the target directory is `CARGO_TARGET_DIR` when set at build time, relative ones taken
    /// from the workspace's root, else the workspace's `target`).
    pub(crate) fn test_dir(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = option_env!("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir));
        let dir = target.join("tmp/hyper-shell").join(format!(
            "lock-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test's directory");
        dir
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Instant;

    use hypertk::core::testing::ShortTempDir;
    use hypertk_dbus::Secret;

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};
    use crate::ipc::testing::call;
    use crate::services::hyprland::PendingRequest;
    use crate::services::pam::{PamMessage, PamOutcome};

    struct Fixture {
        shell: Shell,
        lock: Rc<Lock>,
        runtime: PathBuf,
        /// Requests of the headless Hyprland adapter not answered yet (every singleton's, in order).
        pending: RefCell<Vec<PendingRequest>>,
    }

    impl Fixture {
        fn marker(&self) -> Option<String> {
            std::fs::read_to_string(self.runtime.join(MARKER_FILE)).ok()
        }

        /// Takes the requests the adapter got since the last call into `pending`.
        fn collect(&self) {
            self.pending
                .borrow_mut()
                .extend(self.shell.services.hyprland.take_requests());
        }

        /// The commands waiting for an answer.
        fn commands(&self) -> Vec<String> {
            self.collect();
            self.pending
                .borrow()
                .iter()
                .map(|request| request.command.clone())
                .collect()
        }

        /// Answers the oldest request of `command`; false when there is none.
        fn answer(&self, command: &str, reply: std::io::Result<&str>) -> bool {
            self.collect();
            let request = {
                let mut pending = self.pending.borrow_mut();
                let Some(at) = pending
                    .iter()
                    .position(|request| request.command == command)
                else {
                    return false;
                };
                pending.remove(at)
            };
            request.answer(reply.map(str::to_owned));
            true
        }
    }

    fn fixture_with(dev: bool, marker: Option<&str>) -> Fixture {
        let runtime = testing::test_dir("runtime");
        if let Some(text) = marker {
            std::fs::write(runtime.join(MARKER_FILE), text).unwrap();
        }
        let shell = ShellContext::headless(HeadlessOptions {
            hooks: DevHooks {
                dev,
                runtime_dir: Some(runtime.clone()),
                ..DevHooks::default()
            },
            screen_names: vec!["HTK-1".into(), "HTK-2".into()],
            ..HeadlessOptions::default()
        });
        let lock = Lock::new(&shell).unwrap();
        Fixture {
            shell,
            lock,
            runtime,
            pending: RefCell::new(Vec::new()),
        }
    }

    fn fixture() -> Fixture {
        fixture_with(false, None)
    }

    fn run_until(event_loop: &EventLoop, timeout: Duration, done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + timeout;
        while !done() {
            if Instant::now() >= end {
                return false;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(2)))
                .expect("the loop dispatches");
        }
        true
    }

    fn run_for(event_loop: &EventLoop, duration: Duration) {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            event_loop
                .dispatch(Some(Duration::from_millis(2)))
                .expect("the loop dispatches");
        }
    }

    #[test]
    fn lock_closes_the_overlays_picks_the_focused_screen_and_writes_the_marker() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        let state = &f.shell.shell_state;
        assert!(!state.locked.get());
        assert_eq!(f.marker(), None);
        state.shade_screen.set("HTK-1".into());
        state.power_menu_screen.set("HTK-1".into());
        f.shell
            .services
            .hyprland
            .focused_monitor
            .set(Some("HTK-2".into()));
        f.lock.caps_lock.set(true);
        f.lock.lock();
        assert!(f.lock.locked.get());
        assert!(f.lock.is_locked());
        assert!(state.locked.get(), "ShellState.locked follows");
        assert_eq!(state.shade_screen.get(), "");
        assert_eq!(state.power_menu_screen.get(), "");
        assert_eq!(f.lock.active_screen.get(), "HTK-2");
        assert!(!f.lock.caps_lock.get());
        assert!(!f.lock.bouncer_shown.get());
        assert_eq!(f.marker().as_deref(), Some("1\n"));
        // Hyprland is asked first; a second lock asks nothing more.
        assert!(f.commands().contains(&"j/locked".to_owned()));
        f.lock.lock();
        assert_eq!(f.commands().iter().filter(|c| *c == "j/locked").count(), 1);
        assert!(!f.lock.secure.get());
    }

    #[test]
    fn a_marker_locks_at_once() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture_with(false, Some("1\n"));
        assert!(f.lock.locked.get());
        assert!(f.commands().contains(&"j/locked".to_owned()));
        let f = fixture_with(false, Some("0\n"));
        assert!(!f.lock.locked.get());
        // Without a runtime directory there is no marker.
        let shell = ShellContext::headless(HeadlessOptions::default());
        let lock = Lock::new(&shell).unwrap();
        lock.lock();
        assert!(lock.locked.get());
    }

    #[test]
    fn the_guard_asks_hyprland_first() {
        let _event_loop = EventLoop::new().unwrap();
        // Not locked: the lock is asked for.
        let f = fixture();
        f.lock.lock();
        assert!(f.answer("j/locked", Ok(r#"{"locked": false}"#)));
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
        assert!(f.lock.inner.session_held.get());
        // Locked already, restore allowed: asked for.
        let f = fixture();
        f.lock.lock();
        assert!(f.answer("j/locked", Ok(r#"{"locked": true}"#)));
        assert_eq!(f.lock.inner.lock_requests.get(), 0);
        assert!(f.answer(
            "j/getoption misc:allow_session_lock_restore",
            Ok(r#"{"option": "misc:allow_session_lock_restore", "int": 1, "set": true}"#)
        ));
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
        // Locked already, no restore: not asked (the warning).
        let f = fixture();
        f.lock.lock();
        assert!(f.answer("j/locked", Ok(r#"{"locked": true}"#)));
        assert!(f.answer(
            "j/getoption misc:allow_session_lock_restore",
            Ok(r#"{"option": "misc:allow_session_lock_restore", "bool": false, "set": true}"#)
        ));
        assert_eq!(f.lock.inner.lock_requests.get(), 0);
        assert!(!f.lock.inner.session_held.get());
        assert!(f.lock.locked.get());
        // Not Hyprland's answer: asked for, as for another compositor.
        let f = fixture();
        f.lock.lock();
        assert!(f.answer("j/locked", Ok("")));
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
        // The request failed (hyprctl could not start): asked for anyway.
        let f = fixture();
        f.lock.lock();
        assert!(f.answer(
            "j/locked",
            Err(std::io::Error::from(std::io::ErrorKind::NotConnected))
        ));
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
    }

    #[test]
    fn the_watch_gives_up_after_20_attempts() {
        let event_loop = EventLoop::new().unwrap();
        let f = fixture();
        assert_eq!(
            f.lock.inner.lock_watch.interval.get(),
            Duration::from_millis(LOCK_WATCH_MS)
        );
        assert!(f.lock.inner.lock_watch.repeat.get());
        // The watch at a faster pace; Hyprland refuses every time (locked, no restore).
        f.lock
            .inner
            .lock_watch
            .interval
            .set(Duration::from_millis(3));
        f.lock.lock();
        assert!(f.lock.inner.lock_watch.running.get());
        let answers = Rc::new(Cell::new(0));
        let gave_up = run_until(&event_loop, Duration::from_secs(10), || {
            if f.answer("j/locked", Ok(r#"{"locked": true}"#)) {
                answers.set(answers.get() + 1);
            }
            f.answer(
                "j/getoption misc:allow_session_lock_restore",
                Ok(r#"{"bool": false}"#),
            );
            !f.lock.locked.get()
        });
        assert!(gave_up);
        // The first request and one per attempt (20 attempts; the 21st gives up).
        assert_eq!(answers.get(), 1 + LOCK_WATCH_ATTEMPTS);
        assert!(!f.lock.bouncer_shown.get());
        assert_eq!(f.marker().as_deref(), Some("0\n"));
        assert!(!f.lock.inner.lock_watch.running.get());
        assert_eq!(f.lock.inner.watch_attempts.get(), 0);
        // Unanswered requests: the watch gives up the same way.
        f.lock.lock();
        assert!(run_until(&event_loop, Duration::from_secs(10), || !f
            .lock
            .locked
            .get()));
        // A held lock stops the watch.
        f.lock.lock();
        f.answer("j/locked", Ok(r#"{"locked": false}"#));
        assert!(f.lock.inner.session_held.get());
        assert!(!f.lock.inner.lock_watch.running.get());
        run_for(&event_loop, Duration::from_millis(100));
        assert!(f.lock.locked.get());
    }

    /// Unlocks through the controller with the headless PAM: the password answers the prompt, PAM says success.
    fn unlock_with_pam(f: &Fixture) {
        let pam = &f.shell.services.pam;
        f.lock.show_bouncer("");
        f.lock.auth.type_text("right-made-up");
        assert!(f.lock.auth.submit());
        pam.feed_message(PamMessage {
            text: "Password: ".into(),
            is_error: false,
            response_required: true,
        });
        let responses: Vec<Secret> = pam.take_responses();
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].expose(), "right-made-up");
        pam.feed_completed(PamOutcome::Success);
    }

    #[test]
    fn the_password_unlocks_after_300_ms() {
        let event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.lock.lock();
        f.answer("j/locked", Ok(r#"{"locked": false}"#));
        assert!(f.lock.inner.session_held.get());
        unlock_with_pam(&f);
        assert!(f.lock.unlocking.get());
        assert!(f.lock.locked.get());
        // Overlays opened unseen under the lock are closed with the unlock.
        f.shell.shell_state.shade_screen.set("HTK-1".into());
        assert_eq!(
            f.lock.inner.unlock_timer.interval.get(),
            Duration::from_millis(UNLOCK_DURATION_MS)
        );
        run_for(&event_loop, Duration::from_millis(200));
        assert!(f.lock.locked.get());
        assert!(run_until(&event_loop, Duration::from_millis(500), || !f
            .lock
            .locked
            .get()));
        assert!(!f.lock.unlocking.get());
        assert!(!f.lock.bouncer_shown.get());
        assert!(!f.shell.shell_state.locked.get());
        assert_eq!(f.shell.shell_state.shade_screen.get(), "");
        assert!(!f.lock.inner.session_held.get());
        assert_eq!(f.marker().as_deref(), Some("0\n"));
        assert_eq!(f.lock.auth.state.get(), auth_flow::State::Idle);
        // A stray unlocked outside a lock does nothing.
        f.lock.auth.unlocked.emit(());
        assert!(!f.lock.unlocking.get());
    }

    #[test]
    fn a_lock_during_the_unlock_keeps_it_locked() {
        let event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.lock.lock();
        f.answer("j/locked", Ok(r#"{"locked": false}"#));
        unlock_with_pam(&f);
        assert!(f.lock.unlocking.get());
        f.shell.shell_state.lock_requested.emit(());
        assert!(!f.lock.unlocking.get());
        assert!(!f.lock.bouncer_shown.get());
        run_for(&event_loop, Duration::from_millis(450));
        assert!(f.lock.locked.get());
        assert!(f.lock.inner.session_held.get());
        assert_eq!(f.marker().as_deref(), Some("1\n"));
        // logind's Lock locks too.
        let f = fixture();
        f.shell.services.logind.feed_lock();
        assert!(f.lock.locked.get());
        let f = fixture();
        f.shell.services.logind.feed_prepare_for_sleep(true);
        assert!(f.lock.locked.get());
    }

    #[test]
    fn the_locked_hint_follows_locked_and_secure() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        let logind = &f.shell.services.logind;
        logind
            .session_path
            .set("/org/freedesktop/login1/session/_3c7".into());
        f.lock.lock();
        f.answer("j/locked", Ok(r#"{"locked": false}"#));
        // Held, not yet secure: no hint, the sleep delay held.
        assert!(logind.sleep_delay_held.get());
        assert!(!logind.recorded().contains(&"SetLockedHint true".to_owned()));
        // The compositor's `locked`.
        f.lock.inner.secure.set(true);
        assert!(f.lock.secure.get());
        assert!(logind.recorded().contains(&"SetLockedHint true".to_owned()));
        assert!(!logind.sleep_delay_held.get());
    }

    #[test]
    fn caps_lock_from_keys_and_from_the_devices() {
        let event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.lock.lock();
        // Letters tell it.
        f.lock.note_key(0x41, "A", false);
        assert!(f.lock.caps_lock.get());
        f.lock.note_key(0x61, "a", false);
        assert!(!f.lock.caps_lock.get());
        f.lock.note_key(0x61, "a", true);
        assert!(f.lock.caps_lock.get());
        f.lock.note_key(0x31, "1", false);
        assert!(f.lock.caps_lock.get());
        // The bouncer reads the devices.
        f.lock.show_bouncer("HTK-1");
        assert_eq!(f.lock.active_screen.get(), "HTK-1");
        assert!(f.lock.bouncer_shown.get());
        assert!(f.answer(
            "j/devices",
            Ok(r#"{"keyboards": [{"name": "a", "capsLock": true, "main": false}, {"name": "b", "capsLock": false, "main": true}]}"#)
        ));
        assert!(!f.lock.caps_lock.get());
        // Caps Lock toggles it and reads the devices 150 ms later.
        f.lock.note_key(KEYSYM_CAPS_LOCK, "", false);
        assert!(f.lock.caps_lock.get());
        assert!(!f.commands().contains(&"j/devices".to_owned()));
        assert!(run_until(&event_loop, Duration::from_millis(400), || f
            .commands()
            .contains(&"j/devices".to_owned())));
        assert!(f.answer("j/devices", Ok(r#"{"keyboards": [{"capsLock": false}]}"#)));
        assert!(!f.lock.caps_lock.get());
        // An older answer than the latest request is dropped; an answer that tells nothing changes nothing.
        f.lock.refresh_caps_lock();
        f.lock.refresh_caps_lock();
        assert!(f.answer("j/devices", Ok(r#"{"keyboards": [{"capsLock": true}]}"#)));
        assert!(!f.lock.caps_lock.get());
        assert!(f.answer("j/devices", Ok("{}")));
        assert!(!f.lock.caps_lock.get());
    }

    #[test]
    fn the_bouncer_comes_and_goes_with_the_lock() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        // Not locked: no bouncer.
        f.lock.show_bouncer("HTK-1");
        assert!(!f.lock.bouncer_shown.get());
        f.lock.lock();
        f.lock.show_bouncer("");
        assert!(f.lock.bouncer_shown.get());
        f.lock.auth.type_text("wrong-made-up");
        f.lock.hide_bouncer();
        assert!(!f.lock.bouncer_shown.get());
        assert_eq!(f.lock.auth.input_length.get(), 0);
    }

    #[test]
    fn the_ipc_functions_answer_as_the_qml() {
        let event_loop = EventLoop::new().unwrap();
        let dir = ShortTempDir::new("hslock").unwrap();
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
        let path = server.path();
        // Without HYPER_SHELL_DEV=1.
        let f = fixture();
        let handler = f.lock.register_ipc(&server);
        let info = server.targets();
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].target, IPC_TARGET);
        let names: Vec<String> = info[0]
            .functions
            .iter()
            .map(|function| format!("{}: {}", function.name, function.returns.name()))
            .collect();
        assert_eq!(
            names,
            [
                "lock: void",
                "isLocked: bool",
                "showBouncer: string",
                "tapKey: string"
            ]
        );
        assert_eq!(
            call(&event_loop, &path, "lock", "isLocked", &[]),
            Ok(IpcValue::Bool(false))
        );
        assert_eq!(
            call(&event_loop, &path, "lock", "showBouncer", &[]),
            Ok(IpcValue::String(DEV_NEEDED.into()))
        );
        assert_eq!(
            call(&event_loop, &path, "lock", "tapKey", &["a"]),
            Ok(IpcValue::String(DEV_NEEDED.into()))
        );
        assert_eq!(
            call(&event_loop, &path, "lock", "lock", &[]),
            Ok(IpcValue::Void)
        );
        assert_eq!(
            call(&event_loop, &path, "lock", "isLocked", &[]),
            Ok(IpcValue::Bool(true))
        );
        drop(handler);
        // With HYPER_SHELL_DEV=1.
        let f = fixture_with(true, None);
        let _handler = f.lock.register_ipc(&server);
        let taps = Rc::new(RefCell::new(Vec::new()));
        {
            let taps = taps.clone();
            f.lock
                .keyboard_tap_requested
                .connect(move |id| taps.borrow_mut().push(id.clone()))
                .detach();
        }
        assert_eq!(
            call(&event_loop, &path, "lock", "showBouncer", &[]),
            Ok(IpcValue::String("not locked".into()))
        );
        assert_eq!(
            call(&event_loop, &path, "lock", "tapKey", &["a"]),
            Ok(IpcValue::String("no bouncer".into()))
        );
        f.lock.lock();
        assert_eq!(
            call(&event_loop, &path, "lock", "tapKey", &["a"]),
            Ok(IpcValue::String("no bouncer".into()))
        );
        assert_eq!(
            call(&event_loop, &path, "lock", "showBouncer", &[]),
            Ok(IpcValue::String("ok".into()))
        );
        assert!(f.lock.bouncer_shown.get());
        assert_eq!(
            call(&event_loop, &path, "lock", "tapKey", &["a"]),
            Ok(IpcValue::String("ok".into()))
        );
        assert_eq!(*taps.borrow(), ["a"]);
    }

    #[test]
    fn close_keeps_the_marker() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.lock.lock();
        f.lock.close();
        assert!(f.lock.screens().is_empty());
        assert_eq!(f.marker().as_deref(), Some("1\n"));
    }
}
