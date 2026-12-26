// hyper-shell, no QML counterpart: logind's actions for the power menu (Modules/PowerMenu/PowerMenu.qml ran `loginctl
// poweroff|reboot|suspend`) and power-profiles-daemon's active profile for the Battery Saver tile
// (Modules/Shade/Tiles/BatterySaverTile.qml: `PowerProfiles.profile`, and its dbus-send/busctl probe of the daemon),
// bound in P2 to hypertk-svc-system's logind and power profiles on the system bus (docs/SHELL.md, "Services").
//
// PORT: `loginctl VERB` becomes logind's `PowerOff`, `Reboot`, `Suspend` with `interactive` true (what loginctl sends
// on a terminal-less call is interactive too); the probe becomes `profiles_available`. hypertk-svc-system's `Logind`
// needs the session (`GetSessionByPID`); when it has none, the manager's method is called directly
// (`org.freedesktop.login1.Manager` on `/org/freedesktop/login1`, org.freedesktop.login1(5)): the power actions are
// the manager's, not the session's.
//
// Owner: p2-core.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hypertk::{App, Prop};
use hypertk_dbus::Bus;
use hypertk_svc_system::{Logind, PowerProfiles, Profile, Subscription};

/// `PowerProfile`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PowerProfile {
    PowerSaver,
    #[default]
    Balanced,
    Performance,
}

impl PowerProfile {
    /// power-profiles-daemon's name (`power-saver`, `balanced`, `performance`).
    pub fn name(self) -> &'static str {
        match self {
            PowerProfile::PowerSaver => "power-saver",
            PowerProfile::Balanced => "balanced",
            PowerProfile::Performance => "performance",
        }
    }
}

/// What logind does when the power menu asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    PowerOff,
    Reboot,
    Suspend,
}

impl PowerAction {
    /// loginctl's verb (`poweroff`, `reboot`, `suspend`): the recorded line and the log's name of the action.
    pub fn verb(self) -> &'static str {
        match self {
            PowerAction::PowerOff => "poweroff",
            PowerAction::Reboot => "reboot",
            PowerAction::Suspend => "suspend",
        }
    }

    fn to_service(self) -> hypertk_svc_system::PowerAction {
        match self {
            PowerAction::PowerOff => hypertk_svc_system::PowerAction::PowerOff,
            PowerAction::Reboot => hypertk_svc_system::PowerAction::Reboot,
            PowerAction::Suspend => hypertk_svc_system::PowerAction::Suspend,
        }
    }
}

/// What the adapter is bound to.
enum Backend {
    /// Tests: requests are recorded.
    Headless,
    /// The system bus, with power-profiles-daemon and (when it has the session) logind.
    System {
        bus: Option<Bus>,
        profiles: Option<(PowerProfiles, Subscription)>,
        logind: Option<Logind>,
    },
}

/// Power: logind's actions, the power profile. Without the system bus (or headless): actions recorded, no profiles.
pub struct Power {
    /// power-profiles-daemon answers (`org.freedesktop.UPower.PowerProfiles`, else `net.hadess.PowerProfiles`):
    /// BatterySaverTile's `daemonFound`.
    pub profiles_available: Prop<bool>,
    /// `PowerProfiles.profile` (`ActiveProfile`).
    pub profile: Prop<PowerProfile>,
    recorded: RefCell<Vec<String>>,
    backend: RefCell<Backend>,
}

impl Power {
    /// logind and power-profiles-daemon on the system bus.
    pub fn connect(app: &App) -> Rc<Power> {
        let power = Power::with_backend(Backend::System {
            bus: None,
            profiles: None,
            logind: None,
        });
        let weak = Rc::downgrade(&power);
        app.event_loop()
            .spawn_local(async move {
                match Bus::system().await {
                    Ok(bus) => Power::start(weak, &bus).await,
                    Err(error) => log::warn!("power: the system bus: {error}"),
                }
            })
            .detach();
        power
    }

    /// Binds the adapter behind `weak` to the services of `bus` (tests: a private bus standing in for the system bus).
    pub async fn start(weak: Weak<Power>, bus: &Bus) {
        let profiles = match PowerProfiles::new(bus) {
            Ok(profiles) => Some(profiles),
            Err(error) => {
                log::warn!("power: {error}");
                None
            }
        };
        let logind = match Logind::connect(bus, None).await {
            Ok(logind) => Some(logind),
            Err(error) => {
                log::debug!("power: logind without a session: {error}");
                None
            }
        };
        let Some(power) = weak.upgrade() else {
            return;
        };
        let profiles = profiles.map(|profiles| {
            let weak = Rc::downgrade(&power);
            let subscription = profiles.subscribe(move |_change| {
                if let Some(power) = weak.upgrade() {
                    power.sync();
                }
            });
            (profiles, subscription)
        });
        *power.backend.borrow_mut() = Backend::System {
            bus: Some(bus.clone()),
            profiles,
            logind,
        };
        power.sync();
    }

    /// Without backend: tests set the props and read `recorded`.
    pub fn headless() -> Rc<Power> {
        Power::with_backend(Backend::Headless)
    }

    fn with_backend(backend: Backend) -> Rc<Power> {
        Rc::new(Power {
            profiles_available: Prop::new(false),
            profile: Prop::new(PowerProfile::Balanced),
            recorded: RefCell::new(Vec::new()),
            backend: RefCell::new(backend),
        })
    }

    /// power-profiles-daemon's state into the props.
    fn sync(&self) {
        let (available, profile) = match &*self.backend.borrow() {
            Backend::System {
                profiles: Some((profiles, _)),
                ..
            } => (
                profiles.is_available(),
                match profiles.active() {
                    Some(Profile::PowerSaver) => PowerProfile::PowerSaver,
                    Some(Profile::Performance) => PowerProfile::Performance,
                    _ => PowerProfile::Balanced,
                },
            ),
            Backend::System { .. } => (false, PowerProfile::Balanced),
            Backend::Headless => return,
        };
        hypertk::batch(|| {
            self.profiles_available.set(available);
            self.profile.set(profile);
        });
    }

    /// Records a request of a headless adapter; `false` when the adapter has a backend.
    fn record(&self, line: impl FnOnce() -> String) -> bool {
        if matches!(*self.backend.borrow(), Backend::Headless) {
            self.recorded.borrow_mut().push(line());
            return true;
        }
        false
    }

    /// `PowerProfiles.profile = profile`. Headless: records `profile <name>`.
    pub fn set_profile(&self, profile: PowerProfile) {
        if self.record(|| format!("profile {}", profile.name())) {
            return;
        }
        let profiles = match &*self.backend.borrow() {
            Backend::System {
                profiles: Some((profiles, _)),
                ..
            } => profiles.clone(),
            _ => {
                log::debug!("power: no power-profiles-daemon");
                return;
            }
        };
        let wanted = Profile::parse(profile.name());
        crate::services::network::spawn_logged("power", async move {
            profiles.set_active(&wanted).await
        });
    }

    /// logind's `PowerOff`/`Reboot`/`Suspend` (interactive); a refusal is logged (`power menu: {action} failed:
    /// {error}`). Headless: records `poweroff`, `reboot`, `suspend`.
    pub fn run(&self, action: PowerAction) {
        if self.record(|| action.verb().to_owned()) {
            return;
        }
        let (bus, logind) = match &*self.backend.borrow() {
            Backend::System { bus, logind, .. } => (bus.clone(), logind.clone()),
            Backend::Headless => return,
        };
        let Some(bus) = bus else {
            log::warn!(
                "power menu: {} failed: the system bus is not connected",
                action.verb()
            );
            return;
        };
        let future = async move {
            match logind {
                Some(logind) => logind.power(action.to_service(), true).await,
                None => bus
                    .call(
                        hypertk_svc_system::logind::LOGIN1_NAME,
                        hypertk_svc_system::logind::LOGIN1_PATH,
                        "org.freedesktop.login1.Manager",
                        action.to_service().method(),
                        &(true,),
                    )
                    .await
                    .map(drop),
            }
        };
        match hypertk::core::EventLoop::current() {
            Some(event_loop) => event_loop
                .spawn_local(async move {
                    if let Err(error) = future.await {
                        log::warn!("power menu: {} failed: {error}", action.verb());
                    }
                })
                .detach(),
            None => log::warn!("power menu: {} failed: no event loop", action.verb()),
        }
    }

    /// Headless: the requests made, one line each, oldest first (taken).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

#[cfg(test)]
mod tests;
