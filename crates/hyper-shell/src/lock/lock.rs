// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/Lock.qml
// See LICENSES/Apache-2.0.txt.
//
// The lock screen, Android's keyguard and bouncer on HyperWM's session lock (`Host::lock`, docs/SHELL-P7.md section
// 7.5): while locked, the compositor shows nothing of the session but the shell's lock windows on every screen
// (LockScreen). One screen, the focused one when locking or the last one touched, shows the lock screen and the
// bouncer; the others show a clock, as Android shows a clock on its other displays (KeyguardDisplayManager.java).
//
// It locks on ShellState's lock request (`hyper-shell ipc shell lock`, and the idle policy), on `hyper-shell ipc lock
// lock` and on logind's lock request (`loginctl lock-session`, LogindLock). It unlocks only after PAM accepted the
// password (AuthController, PamAuthenticator); there is no other way. If the shell dies while locked, the compositor
// keeps the session locked, and the restarted shell finds `LockState::Locked` in its snapshot and shows its lock screen
// at once, without a new user-visible lock: `SessionLock::lock` still calls `Host::lock` once, so that the compositor
// clears its owner-gone state (HyperTK's docs/EMBEDDED.md section 5.7).
//
// PORT: `WlSessionLock` + `WlSessionLockSurface` are `hypertk::SessionLock` on HyperTK's embedded backend (made when
// the lock is asked for, dropped after `unlock`) with `SessionLock::per_screen` filling every `LockWindow` with a
// `LockScreen`; `secure` is the lock's `is_locked`. `sessionLock.locked` is `compositor_held` (true from the request
// until the unlock, the end of the compositor's lock or a refused request; a headless context, which has no compositor,
// holds nothing but the flag). `PersistentProperties` (Quickshell's reload) and the QML's marker file have no
// counterpart: the compositor's lock state is the truth across a restart. The QML's `hyperctl -j locked` check, its
// check of HyperWM's lock-restore option and its lock watch are gone with the client: the compositor decides, and a
// lock the host refuses, or that ends without the shell's unlock, ends the shell's lock at once instead of being asked
// for again, so the lock screen is never shown without the compositor's lock (HyperTK's docs/EMBEDDED.md section 6.4).
// Caps Lock is read from the keyboard state the compositor routes to the shell
// (`Host::keyboard`, the locked Lock modifier) instead of `hyperctl -j devices`. The notifications come from the
// Notifications module's store, which this build always has (the QML loads LockNotificationSource.qml when that file
// exists). `Binding { target: ShellState; property: "locked" }` is a one-way binding of `ShellState::locked` set in
// `new`. `Keys` events reach `note_key` as keysym, text and Shift.
//
// Owner: p4-lock (docs/SHELL-P4.md); inside HyperWM: shell-lock.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::lock::auth_flow;
use hypertk::embedded::services::Compositor;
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
use crate::services::hyperde::HyperdeShell;
use crate::shell::Module;

/// The IPC target (`qs ipc call lock ...`).
pub const IPC_TARGET: &str = "lock";
/// `unlockDuration`: Android's canned unlock takes 300 ms (KeyguardUnlockAnimationController.kt,
/// UNLOCK_ANIMATION_DURATION_MS).
pub const UNLOCK_DURATION_MS: u64 = 300;
/// `capsRefresh`: after Caps Lock is pressed, the keyboard's state settles before it is read.
pub const CAPS_REFRESH_MS: u64 = 150;
/// The answer of the dev functions without `HYPER_SHELL_DEV=1` (Lock.qml's text).
pub const DEV_NEEDED: &str = "HYPER_SHELL_DEV=1 needed";
/// The keysym of Caps Lock (`Qt.Key_CapsLock`; xkbcommon's `XKB_KEY_Caps_Lock`).
pub const KEYSYM_CAPS_LOCK: u32 = 0xffe5;
/// The mask of the Lock modifier (Caps Lock) in the compositor's modifier state: xkbcommon gives the eight real
/// modifiers the indices 0 to 7 in the core order (Shift, Lock, Control, Mod1 to Mod5), so Lock is index 1.
pub const CAPS_LOCK_MASK: u32 = 1 << 1;

/// The warning when the compositor's lock did not come or ended without the shell's unlock (Lock.qml's text).
const LOCK_WARNING: &str = "Lock: the compositor did not lock the session";

/// The lock screen module (`Lock.qml`): the compositor's session lock with a `LockScreen` on every screen while locked,
/// the password check, logind's side, the IPC target `lock`. On a headless context it never asks the compositor for a
/// lock (there is none): `locked` and the bouncer's state still follow `lock()`, `show_bouncer`,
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
    /// `capsLock`: from the compositor's keyboard state and from typed letters.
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
    /// The shell's D-Bus services for HyperDE (`org.hyperde.Shell`, docs/SHELL-P7.md section 8), served while the
    /// module lives: the screen shield asks this module to lock, the end-session dialog is the shell's.
    hyperde: RefCell<Option<Rc<HyperdeShell>>>,
    inner: Inner,
}

/// What Lock.qml keeps in its children.
struct Inner {
    /// `secure`'s value: `SessionLock::is_locked` of the held lock.
    secure: Prop<bool>,
    /// `sessionLock.locked`: the compositor's lock is held (asked for, or locked).
    compositor_held: Prop<bool>,
    /// The compositor's lock while held (with an app).
    compositor_lock: RefCell<Option<SessionLock>>,
    /// Its `is_locked`, `locked` and `finished` subscriptions.
    compositor_subscriptions: RefCell<Vec<Subscription>>,
    /// How often the lock was asked of the compositor (`sessionLock.locked = true`; tests).
    lock_requests: Cell<u32>,
    /// The compositor, whose lock state a restarted shell finds (`None`: headless).
    compositor: Option<Compositor>,
    unlock_timer: Timer,
    caps_refresh: Timer,
    logind: Rc<LogindLock>,
    subscriptions: RefCell<Vec<Subscription>>,
    /// The `Rc` the module lives in.
    this: Weak<Lock>,
}

impl Lock {
    /// The module: binds `ShellState::locked`, follows `ShellState::lock_requested` and logind (`LogindLock`), shows
    /// the lock screen at once when the compositor is locked already, registers the IPC target `lock` on `shell.ipc`
    /// when there is one.
    pub fn new(shell: &Shell) -> Result<Rc<Lock>, hypertk::Error> {
        let compositor = hypertk::embedded::current().map(|context| context.compositor().clone());
        Lock::with_compositor(shell, compositor)
    }

    /// The module on a compositor given (`None`: headless); tests pass one over a recording host.
    pub(crate) fn with_compositor(
        shell: &Shell,
        compositor: Option<Compositor>,
    ) -> Result<Rc<Lock>, hypertk::Error> {
        let authenticator = PamAuthenticator::new(shell);
        let auth = AuthController::new(authenticator);
        let logind = LogindLock::new(shell);
        let notifications = crate::lock::lock_notification_source::lock_notifications(shell);
        let secure = Prop::new(false);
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
                hyperde: RefCell::new(None),
                inner: Inner {
                    secure,
                    compositor_held: Prop::new(false),
                    compositor_lock: RefCell::new(None),
                    compositor_subscriptions: RefCell::new(Vec::new()),
                    lock_requests: Cell::new(0),
                    compositor,
                    unlock_timer,
                    caps_refresh,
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
        // HyperDE reaches the lock and the idle policy over D-Bus (in a headless context there is no bus to serve on).
        *lock.hyperde.borrow_mut() = HyperdeShell::serve_session(shell);
        // `Component.onCompleted`: the compositor's own state says whether the session is locked (a restarted shell
        // finds it in its snapshot): then the lock screen shows without a new lock.
        let locked_already = lock
            .inner
            .compositor
            .as_ref()
            .is_some_and(|compositor| compositor.lock_state().is_locked());
        if locked_already {
            lock.lock();
        }
        Ok(lock)
    }

    /// The bindings and connections of Lock.qml.
    fn wire(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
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

    /// `lock()`: during the unlock animation it keeps the session locked; else closes the shell's overlays, resets
    /// the controller and the bouncer, makes the focused screen active and asks the compositor for the lock.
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
        self.hold_compositor_lock(true);
    }

    /// A weak handle of this module (for the callbacks).
    fn this(&self) -> Weak<Lock> {
        self.inner.this.clone()
    }

    /// `sessionLock.locked = held`: true asks the compositor for the lock (`Host::lock` through `SessionLock::lock`) and
    /// fills every screen; false unlocks. Headless (no app) only the flag is held.
    fn hold_compositor_lock(&self, held: bool) {
        if !held {
            self.inner.compositor_subscriptions.borrow_mut().clear();
            let compositor_lock = self.inner.compositor_lock.borrow_mut().take();
            if let Some(compositor_lock) = compositor_lock {
                compositor_lock.unlock();
            }
            self.screens.borrow_mut().clear();
            self.inner.secure.set(false);
            self.inner.compositor_held.set(false);
            return;
        }
        if self.inner.compositor_held.get_untracked() {
            return;
        }
        self.inner
            .lock_requests
            .set(self.inner.lock_requests.get() + 1);
        self.inner.compositor_held.set(true);
        let Some(app) = self.shell.app.as_ref() else {
            return;
        };
        match SessionLock::lock(app) {
            Ok(compositor_lock) => self.adopt_compositor_lock(compositor_lock),
            Err(error) => self.lock_refused(&error),
        }
    }

    /// `SessionLock::lock` failed (`Host::lock` did): the held lock is let go of, and the shell's lock ends with it, so
    /// that no lock screen is faked.
    fn lock_refused(&self, error: &dyn std::fmt::Display) {
        log::warn!("Lock: {error}");
        self.inner.compositor_held.set(false);
        self.give_up();
    }

    /// The compositor's lock is over without the shell's unlock (`SessionLock::finished`): it is dropped, and the
    /// shell's lock ends too.
    fn compositor_lock_ended(&self) {
        self.inner.compositor_subscriptions.borrow_mut().clear();
        self.inner.compositor_lock.borrow_mut().take();
        self.screens.borrow_mut().clear();
        self.inner.secure.set(false);
        self.inner.compositor_held.set(false);
        self.give_up();
    }

    /// The compositor did not lock, or its lock ended without the shell's unlock. The shell's lock ends too: no lock
    /// screen stands without the compositor's lock, and nothing asks again.
    fn give_up(&self) {
        if !self.locked.get_untracked() || self.unlocking.get_untracked() {
            return;
        }
        log::warn!("{LOCK_WARNING}");
        self.locked.set(false);
        self.bouncer_shown.set(false);
        self.auth.reset();
    }

    /// Follows a new compositor lock: `secure`, the end it may take (`finished`), and a `LockScreen` on every screen.
    fn adopt_compositor_lock(&self, compositor_lock: SessionLock) {
        let mut subscriptions = Vec::new();
        {
            let secure = self.inner.secure.clone();
            let is_locked = compositor_lock.is_locked();
            secure.set(is_locked.get_untracked());
            subscriptions.push(is_locked.on_change(move |&locked| secure.set(locked)));
        }
        {
            // `finished`: refused, or the lock ended without unlock: the shell's lock ends too.
            let weak = self.this();
            subscriptions.push(compositor_lock.finished().connect(move |_| {
                if let Some(lock) = weak.upgrade() {
                    lock.compositor_lock_ended();
                }
            }));
        }
        *self.inner.compositor_subscriptions.borrow_mut() = subscriptions;
        *self.inner.compositor_lock.borrow_mut() = Some(compositor_lock.clone());
        let weak = self.this();
        compositor_lock.per_screen(move |window| {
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

    /// `unlockTimer.onTriggered`.
    fn on_unlock_timer(&self) {
        // Only the controller's unlocked() starts this timer, and it emits that only after PAM's success.
        if !self.unlocking.get_untracked() {
            return;
        }
        // Overlays asked for while locked (a gesture, IPC) were opened unseen under the lock: they do not come up all
        // at once with the unlock.
        self.shell.shell_state.close_all();
        self.hold_compositor_lock(false);
        self.unlocking.set(false);
        self.bouncer_shown.set(false);
        self.locked.set(false);
        self.auth.reset();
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
    /// the compositor's keyboard state 150 ms later; a letter tells Caps Lock's state (`auth_flow::caps_lock_from_key`). `keysym` is the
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

    /// `refreshCapsLock()`: reads Caps Lock from the keyboard state the compositor routes to the shell (`Host::keyboard`,
    /// [`caps_lock_from_modifiers`]); headless, or while the compositor reports no keyboard, nothing changes.
    pub fn refresh_caps_lock(&self) {
        let keyboard = self
            .inner
            .compositor
            .as_ref()
            .and_then(Compositor::keyboard);
        if let Some(keyboard) = keyboard {
            self.caps_lock
                .set(caps_lock_from_modifiers(keyboard.modifiers.locked));
        }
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
    /// Shutdown: the lock surfaces close with the shell; a session that is locked stays locked (the compositor keeps
    /// it locked when the shell goes, and a restarted shell finds it in its snapshot).
    fn close(&self) {
        self.screens.borrow_mut().clear();
        self.ipc_handler.borrow_mut().take();
        self.hyperde.borrow_mut().take();
    }
}

/// Caps Lock from the compositor's locked modifiers: the Lock modifier ([`CAPS_LOCK_MASK`]).
pub fn caps_lock_from_modifiers(locked: u32) -> bool {
    locked & CAPS_LOCK_MASK != 0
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

    use hypertk::core::EventLoop;
    use hypertk::core::testing::ShortTempDir;
    use hypertk_dbus::Secret;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::idle::recording_host::RecordingHost;
    use crate::ipc::testing::call;
    use crate::services::pam::{PamMessage, PamOutcome};

    struct Fixture {
        shell: Shell,
        lock: Rc<Lock>,
    }

    impl Fixture {
        /// The requests the shell sent to the headless HyperWM adapter (the lock sends none).
        fn hyperwm_requests(&self) -> Vec<String> {
            self.shell
                .services
                .hyperwm
                .take_requests()
                .into_iter()
                .map(|request| request.command.clone())
                .collect()
        }
    }

    /// The module on a recording host's compositor (docs/SHELL-P7.md section 7.5), on a headless context with two
    /// screens; `dev`: `HYPER_SHELL_DEV=1`.
    fn fixture_on(host: &Rc<RecordingHost>, dev: bool) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            hooks: crate::context::DevHooks {
                dev,
                ..crate::context::DevHooks::default()
            },
            screen_names: vec!["HTK-1".into(), "HTK-2".into()],
            ..HeadlessOptions::default()
        });
        let lock = Lock::with_compositor(&shell, Some(host.compositor())).unwrap();
        Fixture { shell, lock }
    }

    fn fixture() -> Fixture {
        fixture_on(&RecordingHost::new(), false)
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
    fn lock_closes_the_overlays_picks_the_focused_screen_and_asks_the_compositor_once() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        let state = &f.shell.shell_state;
        assert!(!state.locked.get());
        state.shade_screen.set("HTK-1".into());
        state.power_menu_screen.set("HTK-1".into());
        f.shell
            .services
            .hyperwm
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
        // The compositor is asked; a second lock asks nothing more.
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
        f.lock.lock();
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
        assert!(!f.lock.secure.get());
    }

    #[test]
    fn headless_the_lock_holds_only_its_flag() {
        let _event_loop = EventLoop::new().unwrap();
        let shell = ShellContext::headless(HeadlessOptions::default());
        let lock = Lock::new(&shell).unwrap();
        assert!(!lock.locked.get());
        lock.lock();
        assert!(lock.locked.get());
        assert!(lock.inner.compositor_held.get());
        assert!(!lock.secure.get());
        assert!(lock.screens().is_empty());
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
        assert!(f.lock.inner.compositor_held.get());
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
        assert!(!f.lock.inner.compositor_held.get());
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
        unlock_with_pam(&f);
        assert!(f.lock.unlocking.get());
        f.shell.shell_state.lock_requested.emit(());
        assert!(!f.lock.unlocking.get());
        assert!(!f.lock.bouncer_shown.get());
        run_for(&event_loop, Duration::from_millis(450));
        assert!(f.lock.locked.get());
        assert!(f.lock.inner.compositor_held.get());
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
        // Held, not yet secure: no hint, the sleep delay held.
        assert!(logind.sleep_delay_held.get());
        assert!(!logind.recorded().contains(&"SetLockedHint true".to_owned()));
        // The compositor's `locked`.
        f.lock.inner.secure.set(true);
        assert!(f.lock.secure.get());
        assert!(logind.recorded().contains(&"SetLockedHint true".to_owned()));
        assert!(!logind.sleep_delay_held.get());
    }

    /// A host whose keyboard has these locked modifiers.
    /// A host that answers nothing itself: the compositor's keyboard state is its model's (the snapshot, then
    /// `Event::KeyboardChanged`).
    struct KeyboardHost;

    impl hypertk::embedded::contract::Host for KeyboardHost {}

    /// The keyboard state with these locked modifiers.
    fn keyboard_locked(locked: u32) -> hypertk::embedded::contract::keyboard::KeyboardState {
        let mut keyboard = hypertk::embedded::contract::keyboard::KeyboardState::default();
        keyboard.modifiers.locked = locked;
        keyboard
    }

    #[test]
    fn caps_lock_from_keys_and_from_the_compositors_keyboard() {
        let event_loop = EventLoop::new().unwrap();
        // The Lock modifier is the second real modifier (Shift 0x1, Lock 0x2, Control 0x4).
        assert!(caps_lock_from_modifiers(0x2));
        assert!(caps_lock_from_modifiers(0x2 | 0x10));
        assert!(!caps_lock_from_modifiers(0x10), "Mod2 (Num Lock) alone");
        assert!(!caps_lock_from_modifiers(0));
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["HTK-1".into()],
            ..HeadlessOptions::default()
        });
        let mut snapshot = hypertk::embedded::contract::Snapshot::default();
        snapshot.keyboard = Some(keyboard_locked(0x2));
        let compositor = Compositor::new(
            Rc::new(KeyboardHost) as Rc<dyn hypertk::embedded::contract::Host>,
            snapshot,
        );
        let lock = Lock::with_compositor(&shell, Some(compositor.clone())).unwrap();
        lock.lock();
        // Letters tell it.
        lock.note_key(0x41, "A", false);
        assert!(lock.caps_lock.get());
        lock.note_key(0x61, "a", false);
        assert!(!lock.caps_lock.get());
        lock.note_key(0x61, "a", true);
        assert!(lock.caps_lock.get());
        lock.note_key(0x31, "1", false);
        assert!(lock.caps_lock.get());
        lock.caps_lock.set(false);
        // The bouncer reads the compositor's keyboard: Lock is locked.
        lock.show_bouncer("HTK-1");
        assert_eq!(lock.active_screen.get(), "HTK-1");
        assert!(lock.bouncer_shown.get());
        assert!(lock.caps_lock.get());
        // Caps Lock toggles it and reads the keyboard 150 ms later.
        lock.note_key(KEYSYM_CAPS_LOCK, "", false);
        assert!(!lock.caps_lock.get(), "toggled at once");
        assert!(run_until(&event_loop, Duration::from_millis(400), || lock
            .caps_lock
            .get()));
        compositor.handle_event(&hypertk::embedded::contract::Event::KeyboardChanged(
            keyboard_locked(0),
        ));
        lock.refresh_caps_lock();
        assert!(!lock.caps_lock.get());
        // A compositor that reports no keyboard (the recording host's) changes nothing.
        let f = fixture();
        f.lock.lock();
        f.lock.caps_lock.set(true);
        f.lock.refresh_caps_lock();
        assert!(f.lock.caps_lock.get());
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
        let f = fixture_on(&RecordingHost::new(), true);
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
    fn close_clears_the_lock_screens_and_keeps_the_compositor_locked() {
        let _event_loop = EventLoop::new().unwrap();
        let host = RecordingHost::new();
        let f = fixture_on(&host, false);
        f.lock.lock();
        f.lock.close();
        assert!(f.lock.screens().is_empty());
        // Nothing unlocks the compositor on the way out.
        assert!(
            !host
                .calls()
                .contains(&crate::idle::recording_host::Call::Unlock)
        );
        assert!(f.lock.locked.get());
    }

    #[test]
    fn embedded_the_lock_is_asked_of_the_compositor_without_asking_hyperwm() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        assert!(!f.lock.locked.get());
        f.lock.lock();
        assert!(f.lock.locked.get());
        assert!(f.shell.shell_state.locked.get());
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
        assert!(f.lock.inner.compositor_held.get());
        // No `-j locked`: there is no IPC to ask.
        assert!(f.hyperwm_requests().is_empty());
        // Not secure until the compositor says so.
        assert!(!f.lock.secure.get());
    }

    #[test]
    fn embedded_a_locked_snapshot_shows_the_lock_without_locking_again() {
        let _event_loop = EventLoop::new().unwrap();
        let host = RecordingHost::new();
        host.set_locked(true);
        let f = fixture_on(&host, false);
        assert!(f.lock.locked.get());
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
        assert!(f.hyperwm_requests().is_empty());
        // The lock screen is shown from the snapshot.
        assert!(f.lock.inner.compositor_held.get());
    }

    #[test]
    fn embedded_an_unlocked_snapshot_does_not_lock() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        assert!(!f.lock.locked.get());
        assert_eq!(f.lock.inner.lock_requests.get(), 0);
    }

    #[test]
    fn embedded_a_lock_the_compositor_does_not_take_ends_the_shells_lock() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.lock.lock();
        f.lock.show_bouncer("HTK-1");
        assert!(f.lock.bouncer_shown.get());
        // `SessionLock::lock` failed, or the lock ended on its own: nothing is shown without the compositor's lock.
        f.lock.give_up();
        assert!(!f.lock.locked.get());
        assert!(!f.shell.shell_state.locked.get());
        assert!(!f.lock.bouncer_shown.get());
        // And nothing asks again.
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
    }

    #[test]
    fn embedded_a_refused_lock_leaves_no_lock_screen() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.lock.lock();
        f.lock.show_bouncer("HTK-1");
        assert!(f.lock.locked.get());
        // The `Err` arm of `hold_compositor_lock`: `Host::lock` failed.
        f.lock.lock_refused(&"the compositor refused the lock");
        assert!(!f.lock.locked.get());
        assert!(!f.shell.shell_state.locked.get());
        assert!(!f.lock.bouncer_shown.get());
        assert!(!f.lock.secure.get());
        assert!(!f.lock.inner.compositor_held.get());
        assert_eq!(f.lock.inner.lock_requests.get(), 1);
    }

    /// The shell and the lock module the embedded start made, once it has run.
    type Started = Rc<RefCell<Option<(Shell, Rc<Lock>)>>>;

    /// The lock module on an app of HyperTK's embedded backend registered with `host`: what `Lock::lock` asks of the
    /// compositor goes through `SessionLock::lock` and `Host::lock`, as in HyperWM. The shell and the module are in
    /// `slot` once the registration has run `start`.
    fn embedded_app(host: &Rc<RecordingHost>) -> (hypertk::embedded::EmbeddedShell, Started) {
        use hypertk::embedded::contract::{Host, Shell as _};
        use hypertk::embedded::{EmbeddedOptions, EmbeddedShell, StartFn};

        let slot = Rc::new(RefCell::new(None));
        let start: StartFn = {
            let slot = slot.clone();
            Rc::new(move |app, context| {
                let mut shell = ShellContext::headless(HeadlessOptions {
                    screen_names: vec!["HTK-1".into()],
                    ..HeadlessOptions::default()
                });
                // The only handle: the context gets the embedded app, which the headless one has not.
                Rc::get_mut(&mut shell)
                    .expect("a headless context nobody else holds")
                    .app = Some(app.clone());
                let lock = Lock::with_compositor(&shell, Some(context.compositor().clone()))?;
                *slot.borrow_mut() = Some((shell, lock));
                Ok(Box::new(()))
            })
        };
        let options = EmbeddedOptions::new("lock-test", hypertk::app::AppOptions::default());
        let mut registered = EmbeddedShell::new(options, start);
        registered.registered(host.clone() as Rc<dyn Host>, host.snapshot());
        (registered, slot)
    }

    #[test]
    fn embedded_app_a_first_lock_and_a_locked_snapshot_each_ask_the_host_once() {
        use crate::idle::recording_host::Call;

        let locks = |host: &RecordingHost| {
            host.calls()
                .iter()
                .filter(|call| **call == Call::Lock)
                .count()
        };
        // A first lock: `Lock::lock` reaches `Host::lock` through `SessionLock::lock`. (The embedded app owns the
        // thread's event loop, so each registration ends before the next begins.)
        {
            let host = RecordingHost::new();
            let (registered, slot) = embedded_app(&host);
            let (shell, lock) = slot.borrow_mut().take().expect("the shell started");
            assert!(!lock.locked.get());
            assert!(host.calls().is_empty());
            lock.lock();
            assert!(lock.locked.get());
            assert_eq!(locks(&host), 1);
            drop((shell, lock));
            drop(registered);
        }
        // A restart that finds the compositor locked: the lock screen is shown and `SessionLock::lock` still tells
        // the host once, so it clears its owner-gone state (docs/EMBEDDED.md section 5.7).
        {
            let host = RecordingHost::new();
            host.set_locked(true);
            let (registered, slot) = embedded_app(&host);
            let (shell, lock) = slot.borrow_mut().take().expect("the shell started");
            assert!(lock.locked.get());
            assert!(lock.inner.compositor_held.get());
            assert_eq!(locks(&host), 1);
            drop((shell, lock));
            drop(registered);
        }
    }

    #[test]
    fn embedded_app_a_lock_the_host_refuses_leaves_no_lock_screen() {
        let host = RecordingHost::new();
        host.make_unsupported("lock");
        let (registered, slot) = embedded_app(&host);
        let (shell, lock) = slot.borrow_mut().take().expect("the shell started");
        lock.lock();
        // `SessionLock::lock` failed on `Host::lock`: the shell's lock ended with it and nothing is shown.
        assert!(!lock.locked.get());
        assert!(!shell.shell_state.locked.get());
        assert!(!lock.bouncer_shown.get());
        assert!(!lock.secure.get());
        assert!(!lock.inner.compositor_held.get());
        assert!(lock.screens().is_empty());
        assert!(host.calls().is_empty());
        drop((shell, lock));
        drop(registered);
    }

    #[test]
    fn embedded_a_lock_that_ends_without_the_unlock_ends_the_shells_lock() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.lock.lock();
        f.lock.show_bouncer("HTK-1");
        // The `finished` path of `adopt_compositor_lock`.
        f.lock.compositor_lock_ended();
        assert!(!f.lock.locked.get());
        assert!(!f.shell.shell_state.locked.get());
        assert!(!f.lock.bouncer_shown.get());
        assert!(!f.lock.secure.get());
        assert!(!f.lock.inner.compositor_held.get());
    }
}
