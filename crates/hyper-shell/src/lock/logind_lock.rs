// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/LogindLock.qml
// See LICENSES/Apache-2.0.txt.
//
// logind's side of locking: `loginctl lock-session` (and anything else that asks logind to lock this session, such as
// an idle daemon or a suspend hook) locks the shell, and the session's LockedHint tells others whether it is locked.
// logind's Unlock is ignored on purpose: only the password unlocks. It runs only in a logind session (XDG_SESSION_ID
// set); when logind is missing, nothing happens.
//
// PORT: the `gdbus` processes are the shell's logind adapter (`services::logind::LogindSession`, hypertk-svc-system's
// `Logind`): `GetSession` is its connection with the session id, `gdbus monitor` its `lock_requested` signal (the
// service follows logind's owner itself, so the 5 s restart of the monitor has no counterpart), `SetLockedHint` its
// `set_locked_hint`, published on every change of `locked_hint` and once the session is known (`session_path` set).
// `logind::session_path` and `logind::session_signal` (the parsers of gdbus' output, P0) are not used here: they stay
// in hyper-shell-logic with their tests.
//
// New (no QML counterpart, docs/SHELL-P4.md "logind"): the lock comes up before the system sleeps. While the shell's
// lock is not secure (`locked_hint` false) the adapter holds logind's sleep delay inhibitor (`hold_sleep_delay`);
// `PrepareForSleep(true)` emits `lock_requested`, and the inhibitor is released once the lock is secure, so the system
// sleeps with the lock up; after the unlock it is taken again. The inhibitor is asked for again when the adapter
// connects (the adapter holds nothing without a session).
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::{Prop, Signal, Subscription};

use crate::context::Shell;
use crate::services::logind::LogindSession;

/// logind's side of the lock (`LogindLock.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct LogindLock {
    /// `lockedHint`: whether the shell's lock is up, published as the session's LockedHint.
    pub locked_hint: Prop<bool>,
    /// `sessionId`: `XDG_SESSION_ID` ("" when unset).
    pub session_id: String,
    /// `enabled`: `session_id` is not empty.
    pub enabled: bool,
    /// `lockRequested`: the session's `Lock`, and (new) logind's `PrepareForSleep(true)`.
    pub lock_requested: Signal<()>,
    logind: Rc<LogindSession>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl LogindLock {
    /// Follows `shell.services.logind`: its `lock_requested` and `prepare_for_sleep(true)` emit `lock_requested`;
    /// `locked_hint` is published, and the sleep delay is held while it is false.
    pub fn new(shell: &Shell) -> Rc<LogindLock> {
        let session_id = shell.hooks.session_id.clone().unwrap_or_default();
        let logind = shell.services.logind.clone();
        let lock = Rc::new(LogindLock {
            locked_hint: Prop::new(false),
            enabled: !session_id.is_empty(),
            session_id,
            lock_requested: Signal::new(),
            logind: logind.clone(),
            subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        {
            let requested = lock.lock_requested.clone();
            subscriptions.push(logind.lock_requested.connect(move |_| requested.emit(())));
        }
        {
            let requested = lock.lock_requested.clone();
            subscriptions.push(logind.prepare_for_sleep.connect(move |&start| {
                if start {
                    requested.emit(());
                }
            }));
        }
        {
            let weak = Rc::downgrade(&lock);
            subscriptions.push(lock.locked_hint.on_change(move |_| {
                if let Some(lock) = weak.upgrade() {
                    lock.publish_hint();
                    lock.hold_sleep_delay();
                }
            }));
        }
        {
            // `onSessionPathChanged`: the session became known.
            let weak = Rc::downgrade(&lock);
            subscriptions.push(logind.session_path.on_change(move |path| {
                if let Some(lock) = weak.upgrade()
                    && !path.is_empty()
                {
                    lock.publish_hint();
                }
            }));
        }
        {
            let weak = Rc::downgrade(&lock);
            subscriptions.push(logind.connected.on_change(move |&connected| {
                if let Some(lock) = weak.upgrade()
                    && connected
                {
                    lock.hold_sleep_delay();
                }
            }));
        }
        *lock.subscriptions.borrow_mut() = subscriptions;
        if !logind.session_path.get_untracked().is_empty() {
            lock.publish_hint();
        }
        lock.hold_sleep_delay();
        lock
    }

    /// `publishHint()`: `SetLockedHint(lockedHint)` once the session is known.
    fn publish_hint(&self) {
        if self.logind.session_path.get_untracked().is_empty() {
            return;
        }
        self.logind
            .set_locked_hint(self.locked_hint.get_untracked());
    }

    /// The sleep delay is held while the lock is not up.
    fn hold_sleep_delay(&self) {
        self.logind
            .hold_sleep_delay(!self.locked_hint.get_untracked());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};

    const SESSION_PATH: &str = "/org/freedesktop/login1/session/_3c7";

    fn shell(session_id: Option<&str>) -> Shell {
        ShellContext::headless(HeadlessOptions {
            hooks: DevHooks {
                session_id: session_id.map(str::to_owned),
                ..DevHooks::default()
            },
            ..HeadlessOptions::default()
        })
    }

    fn count(lock: &LogindLock) -> Rc<Cell<u32>> {
        let requests = Rc::new(Cell::new(0));
        let counter = requests.clone();
        lock.lock_requested
            .connect(move |_| counter.set(counter.get() + 1))
            .detach();
        requests
    }

    #[test]
    fn the_session_id_enables_it() {
        let lock = LogindLock::new(&shell(Some("c7")));
        assert_eq!(lock.session_id, "c7");
        assert!(lock.enabled);
        let lock = LogindLock::new(&shell(None));
        assert_eq!(lock.session_id, "");
        assert!(!lock.enabled);
    }

    #[test]
    fn lock_and_prepare_for_sleep_request_the_lock_and_unlock_does_nothing() {
        let shell = shell(Some("c7"));
        let lock = LogindLock::new(&shell);
        let requests = count(&lock);
        let logind = &shell.services.logind;
        logind.feed_lock();
        assert_eq!(requests.get(), 1);
        logind.feed_unlock();
        assert_eq!(requests.get(), 1);
        logind.feed_prepare_for_sleep(true);
        assert_eq!(requests.get(), 2);
        logind.feed_prepare_for_sleep(false);
        assert_eq!(requests.get(), 2);
    }

    #[test]
    fn the_hint_is_published_once_the_session_is_known_and_on_every_change() {
        let shell = shell(Some("c7"));
        let logind = shell.services.logind.clone();
        let lock = LogindLock::new(&shell);
        // The session is not known yet: no hint, the sleep delay held (the lock is not up).
        assert_eq!(logind.recorded(), ["SleepDelay true"]);
        lock.locked_hint.set(true);
        assert_eq!(logind.recorded(), ["SleepDelay true", "SleepDelay false"]);
        lock.locked_hint.set(false);
        logind.session_path.set(SESSION_PATH.to_owned());
        assert_eq!(
            logind.recorded(),
            [
                "SleepDelay true",
                "SleepDelay false",
                "SleepDelay true",
                "SetLockedHint false"
            ]
        );
        lock.locked_hint.set(true);
        lock.locked_hint.set(false);
        assert_eq!(
            logind.recorded()[4..],
            [
                "SetLockedHint true",
                "SleepDelay false",
                "SetLockedHint false",
                "SleepDelay true"
            ]
        );
    }

    #[test]
    fn a_known_session_gets_the_hint_at_once() {
        let shell = shell(Some("c7"));
        let logind = shell.services.logind.clone();
        logind.session_path.set(SESSION_PATH.to_owned());
        let lock = LogindLock::new(&shell);
        assert_eq!(
            logind.recorded(),
            ["SetLockedHint false", "SleepDelay true"]
        );
        drop(lock);
    }

    #[test]
    fn the_sleep_delay_is_held_while_the_lock_is_not_up() {
        let shell = shell(Some("c7"));
        let logind = shell.services.logind.clone();
        let lock = LogindLock::new(&shell);
        assert!(logind.sleep_delay_held.get());
        // PrepareForSleep(true): the lock is asked for; the delay stays until the lock is secure.
        let requests = count(&lock);
        logind.feed_prepare_for_sleep(true);
        assert_eq!(requests.get(), 1);
        assert!(logind.sleep_delay_held.get());
        lock.locked_hint.set(true);
        assert!(!logind.sleep_delay_held.get());
        // After the unlock it is taken again.
        lock.locked_hint.set(false);
        assert!(logind.sleep_delay_held.get());
        // Connecting asks again (nothing changes while it is held already).
        let before = logind.recorded().len();
        logind.connected.set(true);
        assert_eq!(logind.recorded().len(), before);
    }
}
