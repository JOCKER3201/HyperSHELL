// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NetworkStatusTab.qml (the Backend, Status and Primary rows and the "Preference" buttons:
//   Auto, Ethernet, Wi-Fi, Cellular)
//   core/internal/server/network/priority.go (what a preference writes into the profiles)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Network status page of docs/SETTINGS.md section 5.9 on hypertk-svc-network: the manager's primary
// connection (`PrimaryConnection`, `PrimaryConnectionType`) and its connectivity check, and DMS's connection
// preference. DMS keeps the preference in its own settings and writes it into every profile of a kind
// (`connection.autoconnect-priority` 100 and `ipv4.route-metric`/`ipv6.route-metric` 100 for the preferred kind, 10 and
// 300 for the others, none of them for Auto), then reapplies the active devices. This page does the same through
// NetworkManager's D-Bus API and keeps nothing of its own: the preference shown is the one the profiles say.
//
// Owner: settings-connectivity.

use std::rc::Rc;

use hypertk::Memo;
use hypertk_svc_network::{ConnectionSettings, Connectivity};

use crate::controls::ControlKind;
use crate::data::BoundValue;
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};

use super::network::{NetworkState, owned_i32, owned_i64};
use super::support::{state_of, string_source};

/// The kinds of connection DMS's preference chooses between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `802-3-ethernet`.
    Ethernet,
    /// `802-11-wireless` stations (a hotspot's access point profile is not a route to anywhere).
    Wifi,
    /// `gsm` and `cdma`.
    Cellular,
}

impl Kind {
    /// The kind of a profile, or `None` for one that no preference touches (VPNs, hotspots, bridges).
    pub fn of(settings: &ConnectionSettings) -> Option<Kind> {
        match settings.connection_type()?.as_str() {
            "802-3-ethernet" => Some(Kind::Ethernet),
            "802-11-wireless" if settings.wifi_mode().as_deref() != Some("ap") => Some(Kind::Wifi),
            "gsm" | "cdma" => Some(Kind::Cellular),
            _ => None,
        }
    }
}

/// Which kinds of device the machine has (DMS offers the preference when there are two or more).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Kinds {
    /// An Ethernet device.
    pub ethernet: bool,
    /// A Wi-Fi device.
    pub wifi: bool,
    /// A modem.
    pub cellular: bool,
}

impl Kinds {
    /// How many kinds there are.
    pub fn count(self) -> usize {
        usize::from(self.ethernet) + usize::from(self.wifi) + usize::from(self.cellular)
    }

    /// Whether `kind` is there.
    pub fn has(self, kind: Kind) -> bool {
        match kind {
            Kind::Ethernet => self.ethernet,
            Kind::Wifi => self.wifi,
            Kind::Cellular => self.cellular,
        }
    }
}

/// The preference DMS offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Preference {
    /// NetworkManager's own order (by device type).
    #[default]
    Auto,
    /// Ethernet first.
    Ethernet,
    /// Wi-Fi first.
    Wifi,
    /// Mobile broadband first.
    Cellular,
}

/// DMS's `autoconnect-priority` of the preferred kind.
pub const PRIORITY_PREFERRED: i32 = 100;
/// DMS's `autoconnect-priority` of the other kinds.
pub const PRIORITY_OTHER: i32 = 10;
/// DMS's route metric of the preferred kind.
pub const METRIC_PREFERRED: i64 = 100;
/// DMS's route metric of the other kinds.
pub const METRIC_OTHER: i64 = 300;
/// nm-settings: `route-metric` -1 lets NetworkManager choose by device type.
pub const METRIC_DEFAULT: i64 = -1;

impl Preference {
    /// The value of the row's choice.
    pub fn value(self) -> &'static str {
        match self {
            Preference::Auto => "auto",
            Preference::Ethernet => "ethernet",
            Preference::Wifi => "wifi",
            Preference::Cellular => "cellular",
        }
    }

    /// From the row's choice.
    pub fn from_value(value: &str) -> Preference {
        match value {
            "ethernet" => Preference::Ethernet,
            "wifi" => Preference::Wifi,
            "cellular" => Preference::Cellular,
            _ => Preference::Auto,
        }
    }

    /// The kind this preference puts first (`None`: Auto).
    pub fn kind(self) -> Option<Kind> {
        match self {
            Preference::Auto => None,
            Preference::Ethernet => Some(Kind::Ethernet),
            Preference::Wifi => Some(Kind::Wifi),
            Preference::Cellular => Some(Kind::Cellular),
        }
    }
}

/// What a profile's ranking keys say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranking {
    /// The profile's kind.
    pub kind: Kind,
    /// `connection.autoconnect-priority`.
    pub priority: i32,
    /// `ipv4.route-metric`.
    pub metric4: i64,
    /// `ipv6.route-metric`.
    pub metric6: i64,
}

impl Ranking {
    /// The ranking of a profile (`None` for a kind no preference touches).
    pub fn of(settings: &ConnectionSettings) -> Option<Ranking> {
        let kind = Kind::of(settings)?;
        let priority = settings
            .get("connection", "autoconnect-priority")
            .and_then(|value| value.downcast_ref::<i32>().ok())
            .unwrap_or(0);
        let metric = |section: &str| {
            settings
                .get(section, "route-metric")
                .and_then(|value| value.downcast_ref::<i64>().ok())
                .unwrap_or(METRIC_DEFAULT)
        };
        Some(Ranking {
            kind,
            priority,
            metric4: metric("ipv4"),
            metric6: metric("ipv6"),
        })
    }
}

/// The preference the profiles say: the kind whose profiles are at DMS's preferred ranking, when no other kind is.
pub fn preference_of(rankings: &[Ranking]) -> Preference {
    let preferred = |ranking: &Ranking| {
        ranking.priority == PRIORITY_PREFERRED
            && ranking.metric4 == METRIC_PREFERRED
            && ranking.metric6 == METRIC_PREFERRED
    };
    let mut found: Option<Kind> = None;
    for ranking in rankings.iter().filter(|ranking| preferred(ranking)) {
        match found {
            None => found = Some(ranking.kind),
            Some(kind) if kind == ranking.kind => {}
            // Two kinds at the top: nobody is preferred.
            Some(_) => return Preference::Auto,
        }
    }
    match found {
        Some(Kind::Ethernet) => Preference::Ethernet,
        Some(Kind::Wifi) => Preference::Wifi,
        Some(Kind::Cellular) => Preference::Cellular,
        None => Preference::Auto,
    }
}

/// Writes the ranking `preference` gives a profile of `kind` into its settings: DMS's priorities and metrics, or (Auto)
/// none, which is NetworkManager's own order. Returns whether anything changed.
pub fn apply_preference(
    settings: &mut ConnectionSettings,
    kind: Kind,
    preference: Preference,
) -> bool {
    let before = Ranking::of(settings);
    let (priority, metric) = match preference.kind() {
        None => (0, METRIC_DEFAULT),
        Some(first) if first == kind => (PRIORITY_PREFERRED, METRIC_PREFERRED),
        Some(_) => (PRIORITY_OTHER, METRIC_OTHER),
    };
    if priority == 0 {
        settings.remove("connection", "autoconnect-priority");
    } else {
        settings.set("connection", "autoconnect-priority", owned_i32(priority));
    }
    for section in ["ipv4", "ipv6"] {
        if metric == METRIC_DEFAULT {
            settings.remove(section, "route-metric");
        } else {
            settings.set(section, "route-metric", owned_i64(metric));
        }
    }
    Ranking::of(settings) != before
}

/// The primary connection's kind in words, as DMS's Status row says it ("Ethernet", "Wi-Fi", "Cellular",
/// "Disconnected"); other types are named by what NetworkManager calls them.
pub fn status_text(primary_type: &str) -> String {
    match primary_type {
        "" => "Disconnected".to_owned(),
        "802-3-ethernet" => "Ethernet".to_owned(),
        "802-11-wireless" => "Wi-Fi".to_owned(),
        "gsm" | "cdma" => "Cellular".to_owned(),
        "bluetooth" => "Bluetooth".to_owned(),
        "vpn" | "wireguard" => "VPN".to_owned(),
        other => other.to_owned(),
    }
}

/// NetworkManager's connectivity check in words.
pub fn connectivity_text(connectivity: Connectivity) -> &'static str {
    match connectivity {
        Connectivity::Full => "Internet reachable",
        Connectivity::Limited => "Limited: a network without the internet",
        Connectivity::Portal => "A sign-in page is in the way",
        Connectivity::None => "No network",
        Connectivity::Unknown => "Not checked",
    }
}

// ---- the page ---------------------------------------------------------------------------------------------------

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    state_of::<NetworkState>(page).availability.read_only()
}

fn backend(_: &Rc<PageContext>) -> Memo<String> {
    Memo::new(|| "NetworkManager".to_owned())
}

fn status(page: &Rc<PageContext>) -> Memo<String> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || state.view.with(|view| status_text(&view.primary_type)))
}

fn connectivity(page: &Rc<PageContext>) -> Memo<String> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        state
            .view
            .with(|view| connectivity_text(view.manager.connectivity).to_owned())
    })
}

fn primary(page: &Rc<PageContext>) -> Memo<String> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        state.view.with(|view| {
            if view.primary_name.is_empty() {
                "-".to_owned()
            } else {
                view.primary_name.clone()
            }
        })
    })
}

fn preference(page: &Rc<PageContext>) -> Option<BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(string_source(
        "network/status/preference",
        false,
        move || read.view.with(|view| view.preference.value().to_owned()),
        move || writable.view.with(|view| view.kinds.count() >= 2),
        move |value| {
            write.set_preference(Preference::from_value(&value));
            Ok(())
        },
    ))
}

/// DMS offers the preference when the machine has two kinds of connection.
fn preference_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        if state.view.with(|view| view.kinds.count() >= 2) {
            Availability::Available
        } else {
            Availability::Unavailable(
                "This device has only one kind of network adapter, so there is nothing to prefer"
                    .to_owned(),
            )
        }
    })
}

/// The Network status page (docs/SETTINGS.md section 5.9).
pub fn page() -> PageSpec {
    PageSpec::new("network/status", "network", "Status", "network_check")
        .hint("Primary connection, connection preference")
        .keywords(&[
            "primary connection",
            "internet",
            "connectivity",
            "online",
            "route metric",
            "prefer ethernet",
            "prefer wi-fi",
        ])
        .available(availability)
        .section(SectionSpec::untitled(vec![
            RowSpec::info("network/status/backend", "Backend", backend).icon("settings_ethernet"),
            RowSpec::info("network/status/status", "Status", status).icon("network_check"),
            RowSpec::info("network/status/connectivity", "Connectivity", connectivity)
                .icon("public")
                .keywords(&["internet", "captive portal"]),
            RowSpec::info("network/status/primary", "Primary", primary)
                .icon("lan")
                .summary("The connection the default route uses"),
            RowSpec::source("network/status/preference", "Preference", preference)
                .icon("swap_vert")
                .summary(
                    "Which kind of connection goes first when several are up: it sets the priority and route metric of the saved connections",
                )
                .control(ControlKind::button_group(&[
                    ("auto", "Auto"),
                    ("ethernet", "Ethernet"),
                    ("wifi", "Wi-Fi"),
                    ("cellular", "Cellular"),
                ]))
                .keywords(&["priority", "metric", "route", "prefer"])
                .available(preference_availability),
        ]))
}

#[cfg(test)]
mod tests;
