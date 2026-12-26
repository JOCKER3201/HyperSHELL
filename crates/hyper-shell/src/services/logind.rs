// hyper-shell, no QML counterpart: logind's session as the shell's lock reads it (Modules/Lock/LogindLock.qml ran
// `gdbus call --system ... Manager.GetSession $XDG_SESSION_ID`, `gdbus monitor` for the session's `Lock` signal and
// `Session.SetLockedHint`), bound to hypertk-svc-system's `Logind` on the system bus (docs/SHELL-P4.md, "Service
// adapters"); the idle policy reads it too (docs/SHELL-P5.md).
//
// Only in a logind session: with `XDG_SESSION_ID` set (`DevHooks::session_id`) the adapter connects with
// `Logind::connect(&system_bus, Some(session_id))`; without it, or without logind or the system bus, it has no backend
// and nothing happens (as LogindLock.qml: "when gdbus or logind is missing, nothing happens"). logind elogind both
// serve the interface (org.freedesktop.login1(5)).
//
// The lock comes up before the system sleeps (no QML counterpart: the QML shell left that to an outside idle daemon;
// the Rust shell owns the idle policy, docs/SHELL-P5.md): `hold_sleep_delay(true)` takes a logind delay inhibitor
// (`Inhibit("sleep", "hyper-shell", "The lock screen comes up before sleeping", "delay")`, org.freedesktop.login1(5)'s
// delay-lock pattern, as hypertk-svc-system.md describes it) and `false` releases it.
//
// Bound to `hypertk_svc_system::Logind`: `LogindEvent::{Lock, Unlock, PrepareForSleep}` become the signals,
// `SessionChanged` the hints, `Connection` `connected`; `set_locked_hint` and `set_idle_hint` are the session's methods
// (a value asked for before the session is known is sent once it is); the sleep delay is an `Inhibitor` kept until
// released (asked for again when logind comes back while it is wanted).
//
// Owner: shell-core (docs/SHELL-P4.md).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hypertk::{App, Prop, Signal};
use hypertk_dbus::Bus;
use hypertk_svc_system::{InhibitMode, InhibitWhat, Inhibitor, Logind, LogindEvent, Subscription};

use crate::context::DevHooks;

/// Who takes the sleep delay inhibitor, and why (org.freedesktop.login1(5)'s `Inhibit(what, who, why, mode)`).
const INHIBIT_WHO: &str = "hyper-shell";
const INHIBIT_WHY: &str = "The lock screen comes up before sleeping";

/// The session, once logind answered.
struct Session {
    logind: Logind,
    _events: Subscription,
}

/// What the adapter is bound to.
enum Backend {
    /// No logind session (no `XDG_SESSION_ID`, no system bus, no logind).
    None,
    /// logind's session on the system bus (`session` once connected).
    Service {
        session: RefCell<Option<Session>>,
        /// The hints asked for before the session was known, sent once it is.
        pending_locked_hint: Cell<Option<bool>>,
        pending_idle_hint: Cell<Option<bool>>,
        /// The sleep delay is wanted (`hold_sleep_delay`).
        delay_wanted: Cell<bool>,
        /// The inhibitor while held.
        inhibitor: RefCell<Option<Inhibitor>>,
        /// An `Inhibit` call is on its way.
        inhibiting: Cell<bool>,
    },
    /// Tests: requests recorded, signals fed.
    Headless { recorded: RefCell<Vec<String>> },
}

/// This process's logind session.
pub struct LogindSession {
    /// Connected to logind with a session.
    pub connected: Prop<bool>,
    /// The session's object path ("" while unknown).
    pub session_path: Prop<String>,
    /// The session's `Lock` signal (`loginctl lock-session`, an idle daemon, a suspend hook).
    pub lock_requested: Signal<()>,
    /// The session's `Unlock` signal (the lock ignores it on purpose: only the password unlocks).
    pub unlock_requested: Signal<()>,
    /// The manager's `PrepareForSleep`: true before suspending, false after resuming.
    pub prepare_for_sleep: Signal<bool>,
    /// The session's `IdleHint`.
    pub idle_hint: Prop<bool>,
    /// The session's `LockedHint` as logind reports it.
    pub locked_hint: Prop<bool>,
    /// The sleep delay inhibitor is held (`hold_sleep_delay`).
    pub sleep_delay_held: Prop<bool>,
    backend: Backend,
    /// The adapter itself, for the session's subscription and the calls in flight.
    this: Weak<LogindSession>,
}

impl LogindSession {
    /// The session of `hooks.session_id` on the system bus (`DBUS_SYSTEM_BUS_ADDRESS` when set); no backend without
    /// a session id.
    pub fn connect(app: &App, hooks: &DevHooks) -> Rc<LogindSession> {
        let Some(session_id) = hooks.session_id.clone() else {
            return LogindSession::with_backend(Backend::None);
        };
        let adapter = LogindSession::service();
        let weak = Rc::downgrade(&adapter);
        app.event_loop()
            .spawn_local(async move {
                match Bus::system().await {
                    Ok(bus) => LogindSession::start(weak, &bus, &session_id).await,
                    Err(error) => log::warn!("logind: the system bus: {error}"),
                }
            })
            .detach();
        adapter
    }

    /// An adapter of the service backend that is not connected yet ([`LogindSession::start`] connects it).
    pub fn service() -> Rc<LogindSession> {
        LogindSession::with_backend(Backend::Service {
            session: RefCell::new(None),
            pending_locked_hint: Cell::new(None),
            pending_idle_hint: Cell::new(None),
            delay_wanted: Cell::new(false),
            inhibitor: RefCell::new(None),
            inhibiting: Cell::new(false),
        })
    }

    /// Connects the adapter behind `weak` to the session `session_id` of logind on `bus` (the system bus; tests: a
    /// private bus standing in for it).
    pub async fn start(weak: Weak<LogindSession>, bus: &Bus, session_id: &str) {
        let logind = match Logind::connect(bus, Some(session_id)).await {
            Ok(logind) => logind,
            Err(error) => {
                log::warn!("logind: session {session_id}: {error}");
                return;
            }
        };
        let Some(adapter) = weak.upgrade() else {
            return;
        };
        let Backend::Service {
            session,
            pending_locked_hint,
            pending_idle_hint,
            delay_wanted,
            ..
        } = &adapter.backend
        else {
            return;
        };
        let events = {
            let weak = weak.clone();
            logind.subscribe(move |event| {
                if let Some(adapter) = weak.upgrade() {
                    adapter.on_event(event);
                }
            })
        };
        *session.borrow_mut() = Some(Session {
            logind: logind.clone(),
            _events: events,
        });
        adapter.apply_session(&logind);
        adapter.connected.set(logind.is_connected());
        if let Some(locked) = pending_locked_hint.take() {
            adapter.set_locked_hint(locked);
        }
        if let Some(idle) = pending_idle_hint.take() {
            adapter.set_idle_hint(idle);
        }
        if delay_wanted.get() {
            adapter.take_sleep_delay();
        }
    }

    /// The session's properties into the props.
    fn apply_session(&self, logind: &Logind) {
        let info = logind.session();
        hypertk::batch(|| {
            self.session_path.set(info.path);
            self.idle_hint.set(info.idle_hint);
            self.locked_hint.set(info.locked_hint);
        });
    }

    /// An event of logind.
    fn on_event(&self, event: &LogindEvent) {
        match event {
            LogindEvent::Lock => self.lock_requested.emit(()),
            LogindEvent::Unlock => self.unlock_requested.emit(()),
            LogindEvent::PrepareForSleep(start) => self.prepare_for_sleep.emit(*start),
            LogindEvent::SessionChanged => {
                if let Some(logind) = self.logind() {
                    self.apply_session(&logind);
                }
            }
            LogindEvent::Connection(connected) => {
                if let Some(logind) = self.logind() {
                    self.apply_session(&logind);
                }
                self.connected.set(*connected);
                if let Backend::Service {
                    delay_wanted,
                    inhibitor,
                    ..
                } = &self.backend
                {
                    if !*connected {
                        // logind's restart closed its side of the lock: take it again when it is back.
                        inhibitor.borrow_mut().take();
                        self.sleep_delay_held.set(false);
                    } else if delay_wanted.get() {
                        self.take_sleep_delay();
                    }
                }
            }
            LogindEvent::PrepareForShutdown(_) | LogindEvent::CanChanged => {}
        }
    }

    /// The connected session's logind.
    fn logind(&self) -> Option<Logind> {
        match &self.backend {
            Backend::Service { session, .. } => session
                .borrow()
                .as_ref()
                .map(|session| session.logind.clone()),
            _ => None,
        }
    }

    /// Asks logind for the sleep delay inhibitor (once at a time); kept when it is still wanted on arrival.
    fn take_sleep_delay(&self) {
        let Backend::Service {
            inhibitor,
            inhibiting,
            ..
        } = &self.backend
        else {
            return;
        };
        if inhibitor.borrow().is_some() || inhibiting.get() {
            return;
        }
        let (Some(logind), Some(event_loop)) = (self.logind(), hypertk::core::EventLoop::current())
        else {
            return;
        };
        inhibiting.set(true);
        let weak = self.this.clone();
        event_loop
            .spawn_local(async move {
                let result = logind
                    .inhibit(
                        InhibitWhat::SLEEP,
                        INHIBIT_WHO,
                        INHIBIT_WHY,
                        InhibitMode::Delay,
                    )
                    .await;
                let Some(adapter) = weak.upgrade() else {
                    return;
                };
                let Backend::Service {
                    delay_wanted,
                    inhibitor,
                    inhibiting,
                    ..
                } = &adapter.backend
                else {
                    return;
                };
                inhibiting.set(false);
                match result {
                    Ok(lock) if delay_wanted.get() => {
                        *inhibitor.borrow_mut() = Some(lock);
                        adapter.sleep_delay_held.set(true);
                    }
                    // Released meanwhile: dropping it closes the descriptor.
                    Ok(lock) => drop(lock),
                    Err(error) => log::warn!("logind: the sleep delay inhibitor: {error}"),
                }
            })
            .detach();
    }

    /// Without logind, for tests: `set_locked_hint`/`set_idle_hint` are recorded, signals fed with `feed_*`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn headless() -> Rc<LogindSession> {
        LogindSession::with_backend(Backend::Headless {
            recorded: RefCell::new(Vec::new()),
        })
    }

    fn with_backend(backend: Backend) -> Rc<LogindSession> {
        Rc::new_cyclic(|this| LogindSession {
            connected: Prop::new(false),
            session_path: Prop::new(String::new()),
            lock_requested: Signal::new(),
            unlock_requested: Signal::new(),
            prepare_for_sleep: Signal::new(),
            idle_hint: Prop::new(false),
            locked_hint: Prop::new(false),
            sleep_delay_held: Prop::new(false),
            backend,
            this: this.clone(),
        })
    }

    /// `Session.SetLockedHint(locked)`; nothing without a session.
    pub fn set_locked_hint(&self, locked: bool) {
        match &self.backend {
            Backend::Headless { recorded } => recorded
                .borrow_mut()
                .push(format!("SetLockedHint {locked}")),
            Backend::Service {
                pending_locked_hint,
                ..
            } => match self.logind() {
                Some(logind) => spawn_call("SetLockedHint", async move {
                    logind.set_locked_hint(locked).await
                }),
                None => pending_locked_hint.set(Some(locked)),
            },
            Backend::None => {}
        }
    }

    /// `Session.SetIdleHint(idle)`; nothing without a session.
    pub fn set_idle_hint(&self, idle: bool) {
        match &self.backend {
            Backend::Headless { recorded } => {
                recorded.borrow_mut().push(format!("SetIdleHint {idle}"))
            }
            Backend::Service {
                pending_idle_hint, ..
            } => match self.logind() {
                Some(logind) => {
                    spawn_call(
                        "SetIdleHint",
                        async move { logind.set_idle_hint(idle).await },
                    )
                }
                None => pending_idle_hint.set(Some(idle)),
            },
            Backend::None => {}
        }
    }

    /// Takes (`true`) or releases (`false`) the delay inhibitor of sleep; nothing when it already is so. Without a
    /// session nothing is held (`sleep_delay_held` stays false).
    pub fn hold_sleep_delay(&self, held: bool) {
        match &self.backend {
            Backend::Headless { recorded } => {
                if self.sleep_delay_held.get_untracked() == held {
                    return;
                }
                recorded.borrow_mut().push(format!("SleepDelay {held}"));
                self.sleep_delay_held.set(held);
            }
            Backend::Service {
                delay_wanted,
                inhibitor,
                ..
            } => {
                if delay_wanted.get() == held {
                    return;
                }
                delay_wanted.set(held);
                if held {
                    self.take_sleep_delay();
                } else {
                    // Dropping the inhibitor closes its descriptor, which releases the lock.
                    inhibitor.borrow_mut().take();
                    self.sleep_delay_held.set(false);
                }
            }
            Backend::None => {}
        }
    }

    /// Headless: the requests, in order (`SetLockedHint true`, `SetIdleHint false`, `SleepDelay true`, ...).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn recorded(&self) -> Vec<String> {
        match &self.backend {
            Backend::Headless { recorded } => recorded.borrow().clone(),
            _ => Vec::new(),
        }
    }

    /// Headless: logind sends the session's `Lock`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_lock(&self) {
        self.lock_requested.emit(());
    }

    /// Headless: logind sends the session's `Unlock`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_unlock(&self) {
        self.unlock_requested.emit(());
    }

    /// Headless: logind sends `PrepareForSleep(start)`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_prepare_for_sleep(&self, start: bool) {
        self.prepare_for_sleep.emit(start);
    }
}

/// Runs a session call on the loop; its failure is logged.
fn spawn_call(
    what: &'static str,
    call: impl std::future::Future<Output = Result<(), hypertk_dbus::Error>> + 'static,
) {
    match hypertk::core::EventLoop::current() {
        Some(event_loop) => event_loop
            .spawn_local(async move {
                if let Err(error) = call.await {
                    log::warn!("logind: {what}: {error}");
                }
            })
            .detach(),
        None => log::debug!("logind: {what}: no event loop"),
    }
}

#[cfg(test)]
mod tests;
