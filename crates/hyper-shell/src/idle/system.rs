// hyper-shell, no QML counterpart: what the idle policy reads from and asks of the system over D-Bus: UPower's
// `OnBattery` (the power source that picks the timeouts), logind's manager property `BlockInhibited` (`idle` closes the
// policy's gate, `sleep` holds a suspend back until it goes away, as DankMaterialShell's IdleService retries it; MIT,
// LICENSES/MIT-DankMaterialShell.txt), logind's suspend methods and the session's `IdleHint`
// (org.freedesktop.login1(5); elogind has the same interface).
//
// Owner: idle-policy.

use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hypertk::Prop;
use hypertk_dbus::{Bus, PropertyCache};
use hypertk_svc_system::{Logind, UPower};

use super::settings::SuspendAction;

/// logind's bus name, manager object and interface.
const LOGIN1_NAME: &str = "org.freedesktop.login1";
const LOGIN1_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

/// The system side of the idle policy. Without a system bus (or headless) nothing is on battery, nothing blocks, and
/// requests are recorded.
pub struct IdleSystem {
    /// UPower's `OnBattery`; false without UPower.
    pub on_battery: Prop<bool>,
    /// logind's `BlockInhibited` contains `idle`.
    pub idle_blocked: Prop<bool>,
    /// logind's `BlockInhibited` contains `sleep`.
    pub sleep_blocked: Prop<bool>,
    backend: Backend,
}

enum Backend {
    /// Tests: requests recorded as `suspend <nick>`, `idle-hint true|false`.
    Headless(RefCell<Vec<String>>),
    /// The system bus: hypertk-svc-system's `UPower` and `Logind` (with the session given to `connect`, when set),
    /// and a property cache of `org.freedesktop.login1.Manager` for `BlockInhibited`.
    System(Rc<SystemLink>),
}

/// The system bus and what follows it, once the bus answered.
struct SystemLink {
    session: Option<String>,
    bus: RefCell<Option<Bus>>,
    /// logind for the session (only with a session).
    logind: RefCell<Option<Logind>>,
    /// UPower, the manager's property cache and their subscriptions.
    keep: RefCell<Vec<Box<dyn Any>>>,
}

impl IdleSystem {
    /// Follows UPower and logind on `system` (`Bus::system()`, which honours `DBUS_SYSTEM_BUS_ADDRESS`; the tests pass
    /// a private daemon with fakes), with logind's `session` for `SetIdleHint` (`shell.hooks.session_id`, which
    /// `DevHooks` reads from `XDG_SESSION_ID`; `None`: no session, no idle hint). Services that are absent or appear
    /// later are followed as hypertk-svc-system does.
    #[allow(
        dead_code,
        reason = "the contract's constructor on a bus at hand; the shell reaches the system bus asynchronously \
                  (`connect_system`), the tests call this"
    )]
    pub fn connect(system: Bus, session: Option<&str>) -> Rc<IdleSystem> {
        let this = IdleSystem::unbound(session);
        this.bind(&system);
        this
    }

    /// [`IdleSystem::connect`] on `Bus::system()`, once it answers (the policy's client backend; without a system
    /// bus, logged, it stays on AC with nothing blocked).
    pub(crate) fn connect_system(session: Option<&str>) -> Rc<IdleSystem> {
        let this = IdleSystem::unbound(session);
        let weak = Rc::downgrade(&this);
        hypertk::core::spawn_local(async move {
            match Bus::system().await {
                Ok(bus) => {
                    if let Some(this) = weak.upgrade() {
                        this.bind(&bus);
                    }
                }
                Err(error) => log::warn!("idle: the system bus: {error}"),
            }
        })
        .detach();
        this
    }

    fn unbound(session: Option<&str>) -> Rc<IdleSystem> {
        Rc::new(IdleSystem {
            on_battery: Prop::new(false),
            idle_blocked: Prop::new(false),
            sleep_blocked: Prop::new(false),
            backend: Backend::System(Rc::new(SystemLink {
                session: session.map(str::to_owned),
                bus: RefCell::new(None),
                logind: RefCell::new(None),
                keep: RefCell::new(Vec::new()),
            })),
        })
    }

    /// Follows UPower and logind's manager on `bus`, and connects logind's session when there is one.
    fn bind(&self, bus: &Bus) {
        let Backend::System(link) = &self.backend else {
            return;
        };
        *link.bus.borrow_mut() = Some(bus.clone());
        let mut keep: Vec<Box<dyn Any>> = Vec::new();
        match UPower::new(bus) {
            Ok(upower) => {
                let on_battery = self.on_battery.clone();
                let reader = upower.clone();
                let subscription = upower.subscribe(move |_| on_battery.set(reader.on_battery()));
                self.on_battery.set(upower.on_battery());
                keep.push(Box::new((upower, subscription)));
            }
            Err(error) => log::warn!("idle: UPower: {error}"),
        }
        match PropertyCache::new(bus, LOGIN1_NAME, LOGIN1_PATH, MANAGER) {
            Ok(cache) => {
                let (idle, sleep) = (self.idle_blocked.clone(), self.sleep_blocked.clone());
                let reader = cache.clone();
                let apply = move || {
                    let block = reader
                        .get_as::<String>("BlockInhibited")
                        .unwrap_or_default();
                    hypertk::batch(|| {
                        idle.set(blocks(&block, "idle"));
                        sleep.set(blocks(&block, "sleep"));
                    });
                };
                apply();
                let subscription = cache.subscribe(move |_| apply());
                keep.push(Box::new((cache, subscription)));
            }
            Err(error) => log::warn!("idle: logind's manager: {error}"),
        }
        *link.keep.borrow_mut() = keep;
        if let Some(session) = link.session.clone() {
            let weak: Weak<SystemLink> = Rc::downgrade(link);
            let bus = bus.clone();
            hypertk::core::spawn_local(async move {
                match Logind::connect(&bus, Some(&session)).await {
                    Ok(logind) => {
                        if let Some(link) = weak.upgrade() {
                            *link.logind.borrow_mut() = Some(logind);
                        }
                    }
                    Err(error) => log::debug!("idle: logind's session {session}: {error}"),
                }
            })
            .detach();
        }
    }

    /// Without a bus: on AC, nothing blocked; requests recorded.
    pub fn headless() -> Rc<IdleSystem> {
        Rc::new(IdleSystem {
            on_battery: Prop::new(false),
            idle_blocked: Prop::new(false),
            sleep_blocked: Prop::new(false),
            backend: Backend::Headless(RefCell::new(Vec::new())),
        })
    }

    /// logind's method of `action`, non-interactive; a failure is logged (`idle: {nick} failed: {error}`).
    pub fn suspend(&self, action: SuspendAction) {
        let link = match &self.backend {
            Backend::Headless(recorded) => {
                recorded
                    .borrow_mut()
                    .push(format!("suspend {}", action.nick()));
                return;
            }
            Backend::System(link) => link,
        };
        let logind = link.logind.borrow().clone();
        let bus = link.bus.borrow().clone();
        let nick = action.nick();
        hypertk::core::spawn_local(async move {
            let result = match (logind, bus) {
                (Some(logind), _) => logind.power(action.to_logind(), false).await,
                (None, Some(bus)) => bus
                    .call(
                        LOGIN1_NAME,
                        LOGIN1_PATH,
                        MANAGER,
                        action.to_logind().method(),
                        &(false,),
                    )
                    .await
                    .map(drop),
                (None, None) => {
                    log::warn!("idle: {nick} failed: no system bus");
                    return;
                }
            };
            if let Err(error) = result {
                log::warn!("idle: {nick} failed: {error}");
            }
        })
        .detach();
    }

    /// The session's `SetIdleHint` (only in a logind session); a failure is logged at debug level.
    pub fn set_idle_hint(&self, idle: bool) {
        let link = match &self.backend {
            Backend::Headless(recorded) => {
                recorded.borrow_mut().push(format!("idle-hint {idle}"));
                return;
            }
            Backend::System(link) => link,
        };
        let Some(logind) = link.logind.borrow().clone() else {
            log::debug!("idle: no logind session for the idle hint");
            return;
        };
        hypertk::core::spawn_local(async move {
            if let Err(error) = logind.set_idle_hint(idle).await {
                log::debug!("idle: SetIdleHint({idle}) failed: {error}");
            }
        })
        .detach();
    }

    /// Headless: the requests made, oldest first (taken).
    #[allow(dead_code, reason = "a headless system's record, read by the tests")]
    pub fn take_recorded(&self) -> Vec<String> {
        match &self.backend {
            Backend::Headless(recorded) => std::mem::take(&mut *recorded.borrow_mut()),
            Backend::System(_) => Vec::new(),
        }
    }

    /// Whether logind's session is connected (tests).
    #[cfg(test)]
    fn has_logind(&self) -> bool {
        match &self.backend {
            Backend::System(link) => link.logind.borrow().is_some(),
            Backend::Headless(_) => false,
        }
    }
}

/// Whether logind's `BlockInhibited` (a colon-separated list such as `"sleep:idle"`) contains `what`.
pub fn blocks(block_inhibited: &str, what: &str) -> bool {
    block_inhibited.split(':').any(|item| item == what)
}

#[cfg(test)]
mod tests;
