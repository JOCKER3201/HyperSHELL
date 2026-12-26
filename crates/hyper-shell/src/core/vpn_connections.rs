// Ported from hyper-shell (Apache-2.0):
//   Core/VpnConnections.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: native: `ActivateConnection`/`DeactivateConnection` of the profile through NetworkManager's D-Bus API
// (hypertk-svc-network's `connect_vpn`, `disconnect_vpn`); the profiles from core/nm_connections.rs. Fallback
// (docs/SHELL.md, "Native replacements"): with `HYPER_SHELL_NMCLI` set, or without NetworkManager on the bus, the QML's
// `nmcli connection up|down uuid`. The QML's header says the shell has no secret agent: this shell has one
// (services/agents.rs), so a profile whose secrets are not stored asks for them in the secrets dialog. NetworkManager
// answers `ActivateConnection` once the activation has started (nmcli's `up` waits for its end): the connect is then
// over and the listing's `activating` carries the "Connecting…" state. `watched` and `connecting` reach NmConnections
// through `set_watched` and `set_hurried`.
//
// Owner: p2-core.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::nmcli_output::{self, Summary, SummaryKind, VpnProfile};
use hypertk::{Memo, Prop, Subscription};

use crate::context::Shell;
use crate::core::nm_connections::commands::{self, Command};
use crate::core::nm_connections::{NmBackend, NmConnections};

/// NetworkManager's VPN profiles (VPN plugins and WireGuard), for the VPN tile and its details.
pub struct VpnConnections {
    /// `program`.
    #[allow(dead_code, reason = "VpnConnections.qml's member: no tile reads it")]
    pub program: String,
    /// `profiles`: `nmcliOutput.vpnProfiles(NmConnections.list)`.
    pub profiles: Memo<Vec<VpnProfile>>,
    /// `pendingUuid`: the profile a connect started here is bringing up, "" for none.
    pub pending_uuid: Prop<String>,
    /// `stopping`: the profiles being taken down.
    pub stopping: Prop<Vec<String>>,
    /// `summary`.
    pub summary: Memo<Summary>,
    /// `connected`.
    pub connected: Memo<bool>,
    /// `connecting`.
    pub connecting: Memo<bool>,
    /// `busy`.
    #[allow(
        dead_code,
        reason = "VpnConnections.qml's member: no tile reads it; the tests do"
    )]
    pub busy: Memo<bool>,
    /// `lastUuid`: the profile the last change through the shell brought up.
    pub last_uuid: Prop<String>,
    /// `lastError`.
    pub last_error: Prop<String>,
    /// `watched`: set by the tile.
    pub watched: Prop<bool>,
    nm: Rc<NmConnections>,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<VpnConnections>,
}

impl VpnConnections {
    /// The singleton (`ShellContext::vpn_connections`).
    pub fn new(shell: &Shell) -> Rc<VpnConnections> {
        VpnConnections::with(shell.nm_connections())
    }

    /// The singleton on a `NmConnections` (tests).
    pub(crate) fn with(nm: Rc<NmConnections>) -> Rc<VpnConnections> {
        let profiles = {
            let list = nm.list.clone();
            Memo::new(move || list.with(|list| nmcli_output::vpn_profiles(list)))
        };
        let pending_uuid = Prop::new(String::new());
        let stopping: Prop<Vec<String>> = Prop::new(Vec::new());
        let summary = {
            let (pending, profiles) = (pending_uuid.clone(), profiles.clone());
            Memo::new(move || {
                let pending = pending.with(|pending| !pending.is_empty());
                profiles.with(|profiles| {
                    if pending && !profiles.iter().any(|profile| profile.activating) {
                        Summary {
                            kind: SummaryKind::Connecting,
                            name: String::new(),
                            more: 0,
                        }
                    } else {
                        nmcli_output::summary(profiles)
                    }
                })
            })
        };
        let connected = {
            let profiles = profiles.clone();
            Memo::new(move || {
                profiles.with(|profiles| profiles.iter().any(|profile| profile.active))
            })
        };
        let connecting = {
            let (pending, profiles) = (pending_uuid.clone(), profiles.clone());
            Memo::new(move || {
                pending.with(|pending| !pending.is_empty())
                    || profiles.with(|profiles| profiles.iter().any(|profile| profile.activating))
            })
        };
        let busy = {
            let (pending, stopping) = (pending_uuid.clone(), stopping.clone());
            Memo::new(move || {
                pending.with(|pending| !pending.is_empty())
                    || stopping.with(|stopping| !stopping.is_empty())
            })
        };
        let this = Rc::new_cyclic(|this: &Weak<VpnConnections>| VpnConnections {
            program: nm.program.clone(),
            profiles,
            pending_uuid,
            stopping,
            summary,
            connected,
            connecting,
            busy,
            last_uuid: Prop::new(String::new()),
            last_error: Prop::new(String::new()),
            watched: Prop::new(false),
            nm,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        let mut subscriptions = Vec::new();
        {
            // `onProfilesChanged`: the active profile is the last one used.
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.profiles.on_change(move |profiles| {
                if let Some(this) = weak.upgrade()
                    && let Some(up) = profiles.iter().find(|profile| profile.active)
                {
                    this.last_uuid.set(up.uuid.clone());
                }
            }));
        }
        {
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.watched.on_change(move |&watched| {
                if let Some(this) = weak.upgrade() {
                    this.nm.set_watched("vpn", watched);
                }
            }));
        }
        {
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.connecting.on_change(move |&connecting| {
                if let Some(this) = weak.upgrade() {
                    this.nm.set_hurried("vpn", connecting);
                }
            }));
        }
        *this.subscriptions.borrow_mut() = subscriptions;
        this
    }

    /// `refresh()`.
    pub fn refresh(&self) {
        self.nm.refresh();
    }

    /// `fail(what, error)`.
    fn fail(&self, what: &str, error: &str) {
        self.last_error.set(error.to_owned());
        log::warn!("quick settings: the VPN could not {what}: {error}");
    }

    /// `profile(uuid)`.
    pub fn profile(&self, uuid: &str) -> Option<VpnProfile> {
        self.profiles.with(|profiles| {
            profiles
                .iter()
                .find(|profile| profile.uuid == uuid)
                .cloned()
        })
    }

    /// `connect(uuid)`.
    pub fn connect(&self, uuid: &str) {
        if !self.pending_uuid.get_untracked().is_empty()
            || self
                .stopping
                .with(|stopping| stopping.iter().any(|known| known == uuid))
        {
            return;
        }
        hypertk::batch(|| {
            self.last_error.set(String::new());
            self.last_uuid.set(uuid.to_owned());
            self.pending_uuid.set(uuid.to_owned());
        });
        self.run_action("connect", uuid);
    }

    /// `disconnect(uuid)`.
    pub fn disconnect(&self, uuid: &str) {
        if self
            .stopping
            .with(|stopping| stopping.iter().any(|known| known == uuid))
        {
            return;
        }
        hypertk::batch(|| {
            self.last_error.set(String::new());
            self.stopping
                .update(|stopping| stopping.push(uuid.to_owned()));
        });
        self.run_action("disconnect", uuid);
    }

    /// `toggleProfile(uuid)`: a profile's row in the details.
    pub fn toggle_profile(&self, uuid: &str) {
        if self
            .stopping
            .with(|stopping| stopping.iter().any(|known| known == uuid))
        {
            return;
        }
        let profile = self.profile(uuid);
        if self.pending_uuid.get_untracked() == uuid
            || profile.is_some_and(|profile| profile.active || profile.activating)
        {
            self.disconnect(uuid);
        } else {
            self.connect(uuid);
        }
    }

    /// `toggle()`: the tile (DMS's toggleVpn without a profile).
    pub fn toggle(&self) {
        if self.stopping.with(|stopping| !stopping.is_empty()) {
            return;
        }
        let mut up: Vec<String> = self.profiles.with(|profiles| {
            profiles
                .iter()
                .filter(|profile| profile.active || profile.activating)
                .map(|profile| profile.uuid.clone())
                .collect()
        });
        let pending = self.pending_uuid.get_untracked();
        if !pending.is_empty() && !up.contains(&pending) {
            up.push(pending);
        }
        if !up.is_empty() {
            for uuid in up {
                self.disconnect(&uuid);
            }
            return;
        }
        let last = self.last_uuid.get_untracked();
        let target = if self.profile(&last).is_some() {
            last
        } else {
            self.profiles
                .with(|profiles| nmcli_output::last_used(profiles))
        };
        if !target.is_empty() {
            self.connect(&target);
        }
    }

    /// `runAction(command, what, uuid)`: the action, then the listing read at once.
    fn run_action(&self, what: &'static str, uuid: &str) {
        match self.nm.backend() {
            NmBackend::Unsettled => self.ended(
                what,
                uuid,
                Err("NetworkManager is not known yet".to_owned()),
            ),
            NmBackend::Native(service) => match hypertk::core::EventLoop::current() {
                Some(event_loop) => {
                    let weak = self.this.clone();
                    let uuid = uuid.to_owned();
                    event_loop
                        .spawn_local(async move {
                            let result = if what == "connect" {
                                service.connect_vpn(&uuid).await.map(drop)
                            } else {
                                service.disconnect_vpn(&uuid).await
                            };
                            if let Some(this) = weak.upgrade() {
                                this.ended(what, &uuid, result.map_err(|error| error.to_string()));
                            }
                        })
                        .detach();
                }
                None => self.ended(what, uuid, Err("no event loop".to_owned())),
            },
            NmBackend::Nmcli(program) => {
                let argv = if what == "connect" {
                    nmcli_output::up_command(&program, uuid)
                } else {
                    nmcli_output::down_command(&program, uuid)
                };
                let weak = self.this.clone();
                let owned = uuid.to_owned();
                let started = commands::run(Command::new(argv), move |finished| {
                    if let Some(this) = weak.upgrade() {
                        let result = if finished.code == 0 {
                            Ok(())
                        } else {
                            let said = finished.stderr_text().trim().to_owned();
                            Err(if said.is_empty() {
                                format!("exit status {}", finished.code)
                            } else {
                                said
                            })
                        };
                        this.ended(what, &owned, result);
                    }
                });
                if let Err(error) = started {
                    self.ended(what, uuid, Err(error.to_string()));
                }
            }
        }
        // NetworkManager shows an activation at once: read it now rather than at the next poll.
        self.refresh();
    }

    /// The action process's `onExited`.
    fn ended(&self, what: &str, uuid: &str, result: Result<(), String>) {
        // A connect that a disconnect cancelled fails without it being an error.
        let cancelled = what == "connect"
            && (self.pending_uuid.get_untracked() != uuid
                || self
                    .stopping
                    .with(|stopping| stopping.iter().any(|known| known == uuid)));
        hypertk::batch(|| {
            if what == "connect" && self.pending_uuid.get_untracked() == uuid {
                self.pending_uuid.set(String::new());
            }
            if what == "disconnect" {
                self.stopping
                    .update(|stopping| stopping.retain(|known| known != uuid));
                // A connect cancelled by this disconnect is over.
                if self.pending_uuid.get_untracked() == uuid {
                    self.pending_uuid.set(String::new());
                }
            }
        });
        if let Err(error) = result
            && !cancelled
        {
            self.fail(what, &error);
        }
        self.refresh();
    }
}

#[cfg(test)]
mod tests;
