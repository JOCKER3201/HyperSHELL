// Ported from hyper-shell (Apache-2.0):
//   Core/NmConnections.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: native: NetworkManager's connection profiles and active connections over D-Bus (hypertk-svc-network, through
// the `Network` adapter's service), mapped to `nmcli_output::Connection` as `nmcli -t -f
// NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP connection show` lists them (`connection_summaries`: nmcli's columns and
// order); NetworkManager's changes (`Network::revision`) refresh the list, the timers stay as the QML's (3 s watched,
// 1 s hurried). Fallback (docs/SHELL.md, "Native replacements"): with `HYPER_SHELL_NMCLI` set, or while NetworkManager
// does not answer on the system bus, the QML's nmcli listing through hypertk-svc-desktop's processes. Neither runs
// before the `Network` adapter knows whether NetworkManager is there (`Network::settled`). `watched` and `hurried` are
// set by Hotspot and VpnConnections (`set_watched`, `set_hurried`) instead of read from them (they are made after this
// singleton).
//
// Owner: p2-core.

pub(crate) mod commands;
#[cfg(test)]
pub(crate) mod test_support;

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::nmcli_output::{self, Connection};
use hypertk::{Memo, Prop, Subscription, Timer};
use hypertk_svc_network::NetworkManager;

use crate::context::Shell;
use crate::services::network::Network;

/// Where the profiles come from at a moment.
pub(crate) enum NmBackend {
    /// NetworkManager over D-Bus.
    Native(NetworkManager),
    /// The nmcli program (`HYPER_SHELL_NMCLI`, or `nmcli` without NetworkManager on the bus).
    Nmcli(String),
    /// Not known yet whether NetworkManager is there: nothing is read.
    Unsettled,
}

/// NetworkManager's connection profiles, read once for everything that needs them (the VPN profiles of
/// core/vpn_connections.rs, the hotspot profile of core/hotspot.rs).
pub struct NmConnections {
    /// `program`: `HYPER_SHELL_NMCLI`, else `nmcli` (the fallback's program).
    pub program: String,
    /// `list`: `[{name, uuid, type, active, state, timestamp}]`.
    pub list: Prop<Vec<Connection>>,
    /// `known`: a listing has come back at all.
    pub known: Prop<bool>,
    /// `watched`: `VpnConnections.watched || Hotspot.watched`.
    pub watched: Memo<bool>,
    /// `hurried`: `VpnConnections.connecting || Hotspot.activating` (read every second).
    #[allow(
        dead_code,
        reason = "NmConnections.qml's member, read by the timer's binding and the tests"
    )]
    pub hurried: Memo<bool>,
    watchers: Prop<BTreeSet<String>>,
    hurriers: Prop<BTreeSet<String>>,
    network: Rc<Network>,
    /// `HYPER_SHELL_NMCLI` is set: always the QML's path.
    stand_in: bool,
    /// The lister runs (`lister.running`).
    running: Cell<bool>,
    /// `pending`: read once more after the read under way.
    pending: Cell<bool>,
    timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<NmConnections>,
}

impl NmConnections {
    /// The singleton (`ShellContext::nm_connections`); reads once at once (`Component.onCompleted: refresh()`).
    pub fn new(shell: &Shell) -> Rc<NmConnections> {
        NmConnections::with(shell.services.network.clone(), shell.hooks.nmcli.clone())
    }

    /// The singleton on a `Network` adapter, with `HYPER_SHELL_NMCLI`'s value (tests).
    pub(crate) fn with(network: Rc<Network>, nmcli: Option<String>) -> Rc<NmConnections> {
        let watchers: Prop<BTreeSet<String>> = Prop::new(BTreeSet::new());
        let hurriers: Prop<BTreeSet<String>> = Prop::new(BTreeSet::new());
        let watched = {
            let watchers = watchers.clone();
            Memo::new(move || watchers.with(|set| !set.is_empty()))
        };
        let hurried = {
            let hurriers = hurriers.clone();
            Memo::new(move || hurriers.with(|set| !set.is_empty()))
        };
        let timer = Timer::new();
        timer.repeat.set(true);
        {
            let hurried = hurried.clone();
            timer
                .interval
                .bind(move || Duration::from_millis(if hurried.get() { 1000 } else { 3000 }));
        }
        {
            let (watched, hurried) = (watched.clone(), hurried.clone());
            timer.running.bind(move || watched.get() || hurried.get());
        }
        let this = Rc::new_cyclic(|this: &Weak<NmConnections>| NmConnections {
            program: nmcli.clone().unwrap_or_else(|| "nmcli".to_owned()),
            list: Prop::new(Vec::new()),
            known: Prop::new(false),
            watched,
            hurried,
            watchers,
            hurriers,
            network,
            stand_in: nmcli.is_some(),
            running: Cell::new(false),
            pending: Cell::new(false),
            timer,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.timer.triggered.connect(move |()| {
                if let Some(this) = weak.upgrade() {
                    this.refresh();
                }
            }));
        }
        {
            // `onWatchedChanged: if (watched) refresh()`.
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.watched.on_change(move |&watched| {
                if watched && let Some(this) = weak.upgrade() {
                    this.refresh();
                }
            }));
        }
        {
            // NetworkManager's changes, and the moment its presence becomes known.
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.network.revision.on_change(move |_| {
                if let Some(this) = weak.upgrade()
                    && matches!(this.backend(), NmBackend::Native(_))
                {
                    this.refresh();
                }
            }));
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.network.settled.on_change(move |&settled| {
                if settled && let Some(this) = weak.upgrade() {
                    this.refresh();
                }
            }));
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.network.available.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.refresh();
                }
            }));
        }
        *this.subscriptions.borrow_mut() = subscriptions;
        this.refresh();
        this
    }

    /// Where the profiles come from now (Hotspot and VpnConnections act through the same).
    pub(crate) fn backend(&self) -> NmBackend {
        if self.stand_in {
            return NmBackend::Nmcli(self.program.clone());
        }
        match self.network.service() {
            Some(service) => NmBackend::Native(service),
            None if self.network.settled.get_untracked() => NmBackend::Nmcli(self.program.clone()),
            None => NmBackend::Unsettled,
        }
    }

    /// The `Network` adapter this reads.
    pub(crate) fn network(&self) -> &Rc<Network> {
        &self.network
    }

    /// `refresh()`: reads now, or once more after the read under way.
    pub fn refresh(&self) {
        match self.backend() {
            NmBackend::Unsettled => {}
            NmBackend::Native(service) => {
                let list = native_list(&service);
                hypertk::batch(|| {
                    self.list.set(list);
                    self.known.set(true);
                });
            }
            NmBackend::Nmcli(program) => {
                if self.running.get() {
                    self.pending.set(true);
                    return;
                }
                self.running.set(true);
                let weak = self.this.clone();
                let started = commands::run(
                    commands::Command::new(commands::guarded(nmcli_output::list_command(&program))),
                    move |finished| {
                        let Some(this) = weak.upgrade() else {
                            return;
                        };
                        hypertk::batch(|| {
                            this.list
                                .set(nmcli_output::connections(&finished.stdout_text()));
                            this.known.set(true);
                        });
                        this.running.set(false);
                        if this.pending.replace(false) {
                            this.refresh();
                        }
                    },
                );
                if let Err(error) = started {
                    log::debug!("quick settings: nmcli: {error}");
                    self.running.set(false);
                }
            }
        }
    }

    /// Who watches (`"vpn"`, `"hotspot"`): `watched` is true while any does.
    pub fn set_watched(&self, who: &str, on: bool) {
        set_member(&self.watchers, who, on);
    }

    /// Who hurries (`"vpn"` while connecting, `"hotspot"` while activating): `hurried` is true while any does.
    pub fn set_hurried(&self, who: &str, on: bool) {
        set_member(&self.hurriers, who, on);
    }
}

/// Adds or removes `who` (a change only when membership changes).
fn set_member(set: &Prop<BTreeSet<String>>, who: &str, on: bool) {
    let present = set.with(|members| members.contains(who));
    if present == on {
        return;
    }
    set.update(|members| {
        if on {
            members.insert(who.to_owned());
        } else {
            members.remove(who);
        }
    });
}

/// NetworkManager's profiles as nmcli's listing gives them.
pub(crate) fn native_list(service: &NetworkManager) -> Vec<Connection> {
    service
        .connection_summaries()
        .into_iter()
        .map(|summary| Connection {
            name: summary.name,
            uuid: summary.uuid,
            kind: summary.connection_type,
            active: summary.active,
            state: summary.state.nmcli_text().to_owned(),
            timestamp: summary.timestamp as f64,
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
