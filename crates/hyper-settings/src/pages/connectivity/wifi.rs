// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NetworkWifiTab.qml (the Wi-Fi switch, the available and the saved networks, the
//   network rows with their details, forgetting with a confirmation, the hidden network, the Enterprise security)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Wi-Fi page of docs/SETTINGS.md section 5.9 on hypertk-svc-network: DMS's rows over its own network service
// are rows over `NetworkState`; DMS's pinning (a list in DMS's own cache that only reorders its own list) and its device
// override (a choice among several adapters that nothing else in the shell follows) are not ported, and the page says so
// in docs/SETTINGS.md; DMS's Interface row is a row of the page and its Mode, BSSID, Channel and Rate rows are rows of
// the details; the details also show when the network was last used (GNOME's "Last used") and open for a saved network
// that is out of range, from the Known networks list; its QR code of a saved network is a button of the details dialog (`qr.rs`, from the stored password); the
// details open in a dialog (the overlay holds one) instead of expanding the row, and hold
// the facts (with the IPv6 address and the DNS servers) and a saved network's profile settings (metered, other
// users, IPv4 and IPv6, cloned address: `profile.rs`); the hidden network's dialog asks the security too (`form.rs`),
// Enterprise (802.1X) included, whose settings `enterprise.rs` asks and writes (a tap on an enterprise network without a
// profile opens the same form).
//
// Owner: settings-connectivity.

use std::collections::BTreeSet;
use std::rc::Rc;

use hypertk::{Memo, Prop};
use hypertk_dbus::Secret;
use hypertk_svc_network::{WifiMode, WifiNetwork, WifiSecurity};

use crate::controls::{ButtonStyle, Control, ControlKind, Kit};
use crate::frame::overlay::DialogButton;
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};

use super::enterprise::{enterprise_form, enterprise_request};
use super::form::{FormField, FormSpec, FormValue};
use super::list::{Act, ActHandler, RowData, RowList, Trail, TrailStyle};
use super::network::{DeviceConfig, NetView, NetworkState, SavedWifi, WifiView, ssid_id};
use super::profile::{self, Link};
use super::radios::RadiosState;
use super::support::{ItemControl, bool_source, form_async, state_of, while_showing};

/// The unavailable text of a page without a Wi-Fi adapter.
pub const NO_WIFI: &str = "No Wi-Fi adapter was found";

/// The signal icon of a strength (0 to 1), as DMS picks it (50 % and 25 %).
pub fn signal_icon(strength: f64) -> &'static str {
    let percent = strength * 100.0;
    if percent >= 50.0 {
        "wifi"
    } else if percent >= 25.0 {
        "wifi_2_bar"
    } else {
        "wifi_1_bar"
    }
}

/// A security type in words.
pub fn security_text(security: WifiSecurity) -> &'static str {
    match security {
        WifiSecurity::Open => "Open",
        WifiSecurity::Owe => "Enhanced Open",
        WifiSecurity::WpaPsk | WifiSecurity::WpaEap => "WPA",
        WifiSecurity::Wpa2Psk | WifiSecurity::Wpa2Eap => "WPA2",
        WifiSecurity::Sae => "WPA3",
        WifiSecurity::Wpa3SuiteB192 => "WPA3 Enterprise",
        WifiSecurity::StaticWep | WifiSecurity::DynamicWep => "WEP",
        WifiSecurity::Leap => "LEAP",
        WifiSecurity::Unknown => "Unknown",
    }
}

fn is_secured(security: WifiSecurity) -> bool {
    !matches!(security, WifiSecurity::Open | WifiSecurity::Owe)
}

/// The rows of the visible networks.
pub fn network_rows(wifi: &WifiView, pending: &BTreeSet<String>) -> Vec<RowData> {
    if wifi.radio_off {
        return vec![
            RowData::new(
                "off",
                "Wi-Fi is off",
                "Turn Wi-Fi on to see the networks around you",
            )
            .icon("wifi_off")
            .enabled(false),
        ];
    }
    if wifi.networks.is_empty() {
        return vec![
            RowData::new("none", "No networks found", "Scanning")
                .icon("wifi_find")
                .busy(true)
                .enabled(false),
        ];
    }
    wifi.networks
        .iter()
        .map(|network| network_row(network, pending))
        .collect()
}

fn network_row(network: &WifiNetwork, pending: &BTreeSet<String>) -> RowData {
    let id = ssid_id(&network.ssid);
    let connecting = pending.contains(&id) || network.state_changing;
    let mut parts = vec![
        if connecting {
            "Connecting…"
        } else if network.connected {
            "Connected"
        } else if is_secured(network.security) {
            "Secured"
        } else {
            "Open"
        }
        .to_owned(),
    ];
    if network.known {
        parts.push("Saved".to_owned());
    }
    parts.push(format!("{} %", (network.strength * 100.0).round()));
    let row = RowData::new(id, network.name.clone(), parts.join(" • "))
        .icon(signal_icon(network.strength))
        .selected(network.connected)
        .busy(connecting)
        .trail(Trail::Icon {
            id: "details",
            icon: "info",
            name: "Network details",
            enabled: true,
        });
    if !connecting || network.connected {
        row.clickable()
    } else {
        row
    }
}

/// The rows of the saved networks.
pub fn saved_rows(view: &NetView) -> Vec<RowData> {
    if view.saved.is_empty() {
        return vec![
            RowData::new(
                "none",
                "No saved networks",
                "Networks you connect to are kept here",
            )
            .icon("bookmark")
            .enabled(false),
        ];
    }
    view.saved
        .iter()
        .map(|saved| {
            let mut parts = vec![
                if saved.in_range {
                    "In range"
                } else {
                    "Out of range"
                }
                .to_owned(),
            ];
            if saved.autoconnect {
                parts.push("Connects automatically".to_owned());
            }
            RowData::new(ssid_id(&saved.ssid), saved.name.clone(), parts.join(" • "))
                .icon(if saved.in_range { "wifi" } else { "wifi_off" })
                .clickable()
                .trail(Trail::Icon {
                    id: "details",
                    icon: "info",
                    name: "Network details",
                    enabled: true,
                })
                .trail(Trail::Button {
                    id: "forget",
                    label: "Forget".to_owned(),
                    style: TrailStyle::Danger,
                    enabled: true,
                })
        })
        .collect()
}

/// One IPv4 address as `a.b.c.d/n`.
fn address_text(address: &hypertk_svc_network::Ip4Address) -> String {
    format!("{}/{}", address.address, address.prefix)
}

/// What an access point says about itself, for the details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApFacts {
    /// `Frequency` in MHz.
    pub frequency_mhz: u32,
    /// `HwAddress`: the BSSID.
    pub bssid: String,
    /// `Mode`.
    pub mode: WifiMode,
    /// `MaxBitrate` in kbit/s.
    pub max_rate_kbps: u32,
}

/// The Wi-Fi channel of a frequency (IEEE 802.11: 2.4 GHz channels are 5 MHz apart from 2407 MHz, channel 14 is
/// 2484 MHz; 5 GHz from 5000 MHz; 6 GHz from 5950 MHz), or `None` for a frequency that is on no channel.
pub fn channel_of(frequency_mhz: u32) -> Option<u32> {
    match frequency_mhz {
        2484 => Some(14),
        2412..=2472 => Some((frequency_mhz - 2407) / 5),
        5160..=5885 => Some((frequency_mhz - 5000) / 5),
        5955..=7115 => Some((frequency_mhz - 5950) / 5),
        _ => None,
    }
}

/// An access point's mode in words (`NM80211Mode`).
pub fn mode_text(mode: WifiMode) -> &'static str {
    match mode {
        WifiMode::Infrastructure => "Infrastructure",
        WifiMode::Adhoc => "Ad-hoc",
        WifiMode::AccessPoint => "Access point",
        WifiMode::Mesh => "Mesh",
        WifiMode::Unknown => "Unknown",
    }
}

/// When a profile was last used, in words: `timestamp` and `now` are seconds since the epoch (0: never used).
pub fn last_used_text(timestamp: u64, now: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let plural =
        |count: u64, unit: &str| format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" });
    if timestamp == 0 {
        return "Never".to_owned();
    }
    let age = now.saturating_sub(timestamp);
    if age < MINUTE {
        "Just now".to_owned()
    } else if age < HOUR {
        plural(age / MINUTE, "minute")
    } else if age < DAY {
        plural(age / HOUR, "hour")
    } else if age < 2 * DAY {
        "Yesterday".to_owned()
    } else if age < 30 * DAY {
        plural(age / DAY, "day")
    } else if age < 365 * DAY {
        plural(age / (30 * DAY), "month")
    } else {
        plural(age / (365 * DAY), "year")
    }
}

/// The seconds since the epoch now.
pub fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The rows of a network's details (the dialog's content). A network seen now gives its signal and what its access
/// point says; a saved one gives its profile's facts (when it was last used, its switch); a saved network out of range
/// has only the second kind.
pub fn detail_rows(
    wifi: &WifiView,
    network: Option<&WifiNetwork>,
    saved: Option<&SavedWifi>,
    ap: Option<&ApFacts>,
    config: &DeviceConfig,
    now: u64,
) -> Vec<RowData> {
    let info = |key: &str, title: &str, value: String| RowData::new(key, title, value);
    let mut rows = Vec::new();
    match network {
        Some(network) => {
            rows.push(info("status", "Status", {
                if network.connected {
                    "Connected".to_owned()
                } else if network.known {
                    "Saved".to_owned()
                } else {
                    "Not connected".to_owned()
                }
            }));
            rows.push(info(
                "signal",
                "Signal strength",
                format!("{} %", (network.strength * 100.0).round()),
            ));
            rows.push(info(
                "security",
                "Security",
                security_text(network.security).to_owned(),
            ));
        }
        None => {
            rows.push(info("status", "Status", "Saved • Out of range".to_owned()));
            if let Some(saved) = saved {
                rows.push(info(
                    "security",
                    "Security",
                    security_text(saved.security).to_owned(),
                ));
            }
        }
    }
    if let Some(ap) = ap {
        rows.push(info(
            "frequency",
            "Frequency",
            format!("{:.1} GHz", f64::from(ap.frequency_mhz) / 1000.0),
        ));
        if let Some(channel) = channel_of(ap.frequency_mhz) {
            rows.push(info("channel", "Channel", channel.to_string()));
        }
        if ap.max_rate_kbps > 0 {
            rows.push(info(
                "max-rate",
                "Rate",
                format!("{} Mbit/s", ap.max_rate_kbps / 1000),
            ));
        }
        rows.push(info("mode", "Mode", mode_text(ap.mode).to_owned()));
        if !ap.bssid.is_empty() {
            rows.push(info("bssid", "BSSID", ap.bssid.clone()));
        }
    }
    if network.is_some() && !wifi.interface.is_empty() {
        rows.push(info("interface", "Interface", wifi.interface.clone()));
    }
    if network.is_some_and(|network| network.connected) {
        if !wifi.ip4.is_empty() {
            rows.push(info(
                "address",
                "IP address",
                wifi.ip4
                    .iter()
                    .map(address_text)
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
        }
        if !wifi.gateway.is_empty() {
            rows.push(info("gateway", "Gateway", wifi.gateway.clone()));
        }
        if !config.ip6.is_empty() {
            rows.push(info("address6", "IPv6 address", config.ip6.join(", ")));
        }
        if !config.dns.is_empty() {
            rows.push(info("dns", "DNS", config.dns.join(", ")));
        }
        if !wifi.hw_address.is_empty() {
            rows.push(info(
                "hardware",
                "Hardware address",
                wifi.hw_address.clone(),
            ));
        }
        if wifi.bitrate > 0 {
            rows.push(info(
                "rate",
                "Link speed",
                format!("{} Mbit/s", wifi.bitrate / 1000),
            ));
        }
    }
    if let Some(saved) = saved {
        rows.push(info(
            "last-used",
            "Last used",
            last_used_text(saved.timestamp, now),
        ));
        rows.push(
            RowData::new("autoconnect", "Connect automatically", "").trail(Trail::Toggle {
                id: "autoconnect",
                on: saved.autoconnect,
                enabled: true,
            }),
        );
    }
    rows
}

// ---- the page ---------------------------------------------------------------------------------------------------

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || match state.availability.get() {
        Availability::Available => {
            if state.view.with(|view| view.wifi.is_some()) {
                Availability::Available
            } else {
                Availability::Unavailable(NO_WIFI.to_owned())
            }
        }
        unavailable => unavailable,
    })
}

fn radios_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let available = state_of::<RadiosState>(page).available();
    Memo::new(move || {
        if available.get() {
            Availability::Available
        } else {
            Availability::Unavailable("This device has no radios to switch off".to_owned())
        }
    })
}

/// The Wi-Fi switch cannot turn the radio on while a hardware switch holds it off.
fn radio_availability(page: &Rc<PageContext>) -> Memo<Availability> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        if state
            .view
            .with(|view| view.manager.wireless_hardware_enabled)
        {
            Availability::Available
        } else {
            Availability::Unavailable(
                "Wi-Fi is switched off by a hardware switch on this device".to_owned(),
            )
        }
    })
}

fn airplane(page: &Rc<PageContext>) -> Option<crate::data::BoundValue> {
    let radios = state_of::<RadiosState>(page);
    let on = radios.airplane_mode();
    let available = radios.available();
    let write = radios.clone();
    Some(bool_source(
        "network/wifi/airplane",
        move || on.get(),
        move || available.get(),
        move |on| write.write(on),
    ))
}

fn wifi_switch(page: &Rc<PageContext>) -> Option<crate::data::BoundValue> {
    let state = state_of::<NetworkState>(page);
    let (read, writable, write) = (state.clone(), state.clone(), state);
    Some(bool_source(
        "network/wifi/radio",
        move || read.view.with(|view| view.manager.wireless_enabled),
        move || {
            writable
                .view
                .with(|view| view.manager.wireless_hardware_enabled)
        },
        move |on| {
            write.set_wifi_enabled(on);
            Ok(())
        },
    ))
}

/// The name of the Wi-Fi adapter the page uses (DMS's Interface row).
fn interface_text(page: &Rc<PageContext>) -> Memo<String> {
    let state = state_of::<NetworkState>(page);
    Memo::new(move || {
        state.view.with(|view| {
            view.wifi
                .as_ref()
                .map_or_else(|| "-".to_owned(), |wifi| wifi.interface.clone())
        })
    })
}

fn build_networks(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<NetworkState>(page);
    let rows = {
        let state = state.clone();
        Memo::new(move || {
            let pending = state.pending.get();
            state.view.with(|view| {
                view.wifi
                    .as_ref()
                    .map_or_else(Vec::new, |wifi| network_rows(wifi, &pending))
            })
        })
    };
    let act: ActHandler = {
        let (state, page) = (state.clone(), Rc::downgrade(page));
        Rc::new(move |key, act| match act {
            Act::Tap => state.toggle_network(key),
            Act::Button("details") => {
                if let Some(page) = page.upgrade() {
                    open_details(&page, &state, key);
                }
            }
            _ => {}
        })
    };
    let item = RowList::build(&Kit::new(page), rows, act);
    // Scan while the page shows (docs/SETTINGS.md section 5.9).
    {
        let shown = state.clone();
        let radios = state_of::<RadiosState>(page);
        while_showing(&item, move |showing| {
            shown.set_scanning(showing);
            if showing {
                // A hardware key may have changed the radios meanwhile.
                radios.refresh();
            }
        });
        let scan = state.clone();
        item.scope().on_drop(move || scan.set_scanning(false));
    }
    ItemControl::list(page, item)
}

fn build_known(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<NetworkState>(page);
    let rows = {
        let state = state.clone();
        Memo::new(move || state.view.with(saved_rows))
    };
    let act: ActHandler = {
        let (state, page) = (state.clone(), Rc::downgrade(page));
        Rc::new(move |key, act| {
            if matches!(act, Act::Tap | Act::Button("details")) {
                if let Some(page) = page.upgrade() {
                    open_details(&page, &state, key);
                }
                return;
            }
            if act != Act::Button("forget") {
                return;
            }
            let saved = state
                .view
                .with(|view| view.saved.iter().find(|s| ssid_id(&s.ssid) == key).cloned());
            let Some(saved) = saved else { return };
            let confirmed = state.clone();
            state.ui().confirm(
                "Forget network",
                &format!("Forget “{}”? Its saved password is deleted.", saved.name),
                "Forget",
                true,
                Box::new(move || confirmed.forget_saved(saved.ssid.clone())),
            );
        })
    };
    let item = RowList::build(&Kit::new(page), rows, act);
    ItemControl::list(page, item)
}

/// What the first access point of a visible network says.
fn ap_facts(state: &NetworkState, network: &WifiNetwork) -> Option<ApFacts> {
    let nm = state.manager()?;
    network
        .access_points
        .iter()
        .filter_map(|path| nm.access_point(path))
        .map(|ap| ApFacts {
            frequency_mhz: ap.frequency,
            bssid: ap.bssid,
            mode: ap.mode,
            max_rate_kbps: ap.max_bitrate,
        })
        .next()
}

/// Opens the details dialog of the network `id`: a network that is visible now, a saved one (also out of range), or
/// both.
fn open_details(page: &Rc<PageContext>, state: &Rc<NetworkState>, id: &str) {
    let Some(wifi) = state.view.with(|view| view.wifi.clone()) else {
        return;
    };
    let visible = wifi
        .networks
        .iter()
        .find(|network| ssid_id(&network.ssid) == id)
        .cloned();
    let saved = state.view.with(|view| {
        view.saved
            .iter()
            .find(|saved| ssid_id(&saved.ssid) == id)
            .cloned()
    });
    let name = match (&visible, &saved) {
        (Some(network), _) => network.name.clone(),
        (None, Some(saved)) => saved.name.clone(),
        (None, None) => return,
    };
    let config: Prop<DeviceConfig> = Prop::new(DeviceConfig::default());
    if visible.as_ref().is_some_and(|network| network.connected) {
        let (state, device, config) = (state.clone(), wifi.device.clone(), config.clone());
        page.services.spawn(async move {
            let found = state.device_config(&device).await;
            config.set(found);
        });
    }
    let ap = visible
        .as_ref()
        .and_then(|network| ap_facts(state, network));
    let rows = {
        let (state, id, config) = (state.clone(), id.to_owned(), config.clone());
        Memo::new(move || {
            let config = config.get();
            // The saved profile's settings are read from the service's cache: they follow its refreshes.
            state.revision.get();
            state.view.with(|view| {
                let Some(wifi) = &view.wifi else {
                    return Vec::new();
                };
                let network = wifi.networks.iter().find(|n| ssid_id(&n.ssid) == id);
                let saved = view.saved.iter().find(|s| ssid_id(&s.ssid) == id);
                if network.is_none() && saved.is_none() {
                    return Vec::new();
                }
                let mut rows =
                    detail_rows(wifi, network, saved, ap.as_ref(), &config, now_seconds());
                // The saved profile's own settings: metered, users, IP methods, cloned address.
                if let Some(saved) = saved
                    && let Some(details) = profile::details_of(
                        &state,
                        &profile::Target {
                            path: saved.path.clone(),
                            link: Link::Wifi,
                        },
                    )
                {
                    rows.extend(profile::profile_rows(&details, state.user().is_some()));
                }
                rows
            })
        })
    };
    let act: ActHandler = {
        let (state, id, page) = (state.clone(), id.to_owned(), Rc::downgrade(page));
        Rc::new(move |key, act| {
            let path = state.view.with(|view| {
                view.saved
                    .iter()
                    .find(|saved| ssid_id(&saved.ssid) == id)
                    .map(|saved| saved.path.clone())
            });
            let Some(path) = path else { return };
            if let ("autoconnect", Act::Toggle(_, on)) = (key, &act) {
                state.set_autoconnect(path, *on);
                return;
            }
            let Some(page) = page.upgrade() else { return };
            let reopen: Rc<dyn Fn()> = {
                let (weak, state, id) = (Rc::downgrade(&page), state.clone(), id.clone());
                Rc::new(move || {
                    if let Some(page) = weak.upgrade() {
                        open_details(&page, &state, &id);
                    }
                })
            };
            profile::on_act(
                &page,
                &state,
                &profile::Target {
                    path,
                    link: Link::Wifi,
                },
                key,
                act,
                reopen,
            );
        })
    };
    let content = RowList::build(&Kit::new(page), rows, act);
    let mut buttons = Vec::new();
    // A saved network's join code (a code another device scans), made from the stored password on request.
    let enterprise = match (&visible, &saved) {
        (Some(network), _) => network.security.is_enterprise(),
        (None, Some(saved)) => saved.security.is_enterprise(),
        (None, None) => false,
    };
    if let Some(path) = saved
        .as_ref()
        .map(|saved| saved.path.clone())
        .filter(|_| !enterprise)
    {
        let (state, services, weak, name) = (
            state.clone(),
            page.services.clone(),
            Rc::downgrade(page),
            name.clone(),
        );
        buttons.push(DialogButton {
            label: "Show QR code".to_owned(),
            style: ButtonStyle::Text,
            on_click: Rc::new(move || {
                // The details dialog closes after this click: the code's dialog opens on the next turn of the loop.
                let (state, path, weak, name) =
                    (state.clone(), path.clone(), weak.clone(), name.clone());
                services.spawn(async move {
                    match state.saved_join_code(&path).await {
                        Ok(Some(payload)) => {
                            if let Some(page) = weak.upgrade() {
                                super::hotspot::open_code_dialog(&page, &name, &payload);
                            }
                        }
                        Ok(None) => state
                            .ui()
                            .toast("A code cannot describe this kind of network."),
                        Err(message) => state
                            .ui()
                            .toast(&format!("Could not make the code: {message}")),
                    }
                });
            }),
        });
    }
    let known = saved.is_some() || visible.as_ref().is_some_and(|n| n.known || n.connected);
    if known {
        let ssid = match (&visible, &saved) {
            (Some(network), _) => network.ssid.clone(),
            (None, Some(saved)) => saved.ssid.clone(),
            (None, None) => Vec::new(),
        };
        let in_range = visible.is_some();
        let (state, services, name) = (state.clone(), page.services.clone(), name.clone());
        buttons.push(DialogButton {
            label: "Forget".to_owned(),
            style: ButtonStyle::Danger,
            on_click: Rc::new(move || {
                // The details dialog closes after this click: ask on the next turn of the loop.
                let (state, name, ssid) = (state.clone(), name.clone(), ssid.clone());
                services.spawn(async move {
                    let confirmed = state.clone();
                    state.ui().confirm(
                        "Forget network",
                        &format!("Forget “{name}”? Its saved password is deleted."),
                        "Forget",
                        true,
                        Box::new(move || {
                            if in_range {
                                confirmed.forget_network(ssid);
                            } else {
                                confirmed.forget_saved(ssid);
                            }
                        }),
                    );
                });
            }),
        });
    }
    buttons.push(DialogButton {
        label: "Close".to_owned(),
        style: ButtonStyle::Text,
        on_click: Rc::new(|| {}),
    });
    page.overlay.dialog(&name, content, buttons);
}

/// The security choices of the hidden-network dialog, in the dialog's order: a hidden network does not announce its
/// security, so the user says it. Enterprise (802.1X) leads to a second dialog for the EAP settings.
pub const HIDDEN_SECURITY: [(&str, WifiSecurity); 6] = [
    ("None", WifiSecurity::Open),
    ("WPA & WPA2 Personal", WifiSecurity::Wpa2Psk),
    ("WPA3 Personal", WifiSecurity::Sae),
    ("WEP", WifiSecurity::StaticWep),
    ("Enhanced Open", WifiSecurity::Owe),
    ("WPA & WPA2 Enterprise", WifiSecurity::Wpa2Eap),
];

/// The choices that take a password (WPA2, WPA3, WEP).
const HIDDEN_WITH_PASSWORD: [usize; 3] = [1, 2, 3];

/// The "Connect to a hidden network" dialog: the name, the security (WPA2 Personal first selected: the common case)
/// and, for the securities that take one, the password.
pub fn hidden_form() -> FormSpec {
    let options: Vec<&str> = HIDDEN_SECURITY.iter().map(|(label, _)| *label).collect();
    FormSpec {
        title: "Connect to a hidden network".to_owned(),
        text: "Enter the network's name and choose how it is secured.".to_owned(),
        fields: vec![
            FormField::text("Network name", "", ""),
            FormField::choice("Security", &options, 1),
            FormField::secret("Password").shown_for(1, &HIDDEN_WITH_PASSWORD),
        ],
        accept: "Connect".to_owned(),
    }
}

/// What the hidden-network dialog asks for.
pub struct HiddenRequest {
    /// The network's name.
    pub name: String,
    /// The chosen security.
    pub security: WifiSecurity,
    /// The password of a security that takes one.
    pub password: Option<Secret>,
}

/// The dialog's answers (name, security, password) as a request, or the sentence that says what is missing.
pub fn hidden_request(answers: Vec<FormValue>) -> Result<HiddenRequest, &'static str> {
    let mut answers = answers.into_iter();
    let name = answers
        .next()
        .map(|answer| answer.text().trim().to_owned())
        .unwrap_or_default();
    let choice = answers.next().map_or(0, |answer| answer.choice());
    let password = answers.next().and_then(FormValue::into_secret);
    if name.is_empty() {
        return Err("Enter the name of the network.");
    }
    let (_, security) = HIDDEN_SECURITY
        .get(choice)
        .copied()
        .unwrap_or(HIDDEN_SECURITY[0]);
    if security.needs_password() && password.is_none() {
        return Err("Enter the password of the network.");
    }
    Ok(HiddenRequest {
        name,
        security,
        password: if security.needs_password() {
            password
        } else {
            None
        },
    })
}

/// The "Connect to a hidden network" action.
fn hidden_network(page: &Rc<PageContext>) {
    let state = state_of::<NetworkState>(page);
    let ui = state.ui().clone();
    page.services.spawn(async move {
        let Some(answers) = form_async(&*ui, hidden_form()).await else {
            return;
        };
        match hidden_request(answers) {
            Ok(request) if request.security.is_enterprise() => {
                // The EAP settings come from a second dialog.
                let Some(answers) = form_async(&*ui, enterprise_form(&request.name)).await else {
                    return;
                };
                match enterprise_request(request.name.into_bytes(), false, answers) {
                    Ok(request) => state.connect_hidden_enterprise(request),
                    Err(message) => ui.toast(&message),
                }
            }
            Ok(request) => state.connect_hidden(request.name, request.security, request.password),
            Err(message) => ui.toast(message),
        }
    });
}

/// The Wi-Fi page (docs/SETTINGS.md section 5.9).
pub fn page() -> PageSpec {
    PageSpec::new("network/wifi", "network", "Wi-Fi", "wifi")
        .hint("Networks, airplane mode")
        .keywords(&[
            "wireless",
            "wlan",
            "wi-fi",
            "ssid",
            "airplane",
            "flight",
            "radio",
            "hidden network",
            "forget",
            "password",
        ])
        .available(availability)
        // DMS's toggle card (docs/SETTINGS.md section 5.9): the switch heads its own card.
        .section(
            SectionSpec::untitled(vec![
                RowSpec::source("network/wifi/airplane", "Airplane mode", airplane)
                    .icon("flight")
                    .summary("Turns every radio off")
                    .control(ControlKind::TOGGLE)
                    .keywords(&["flight mode", "rfkill", "bluetooth"])
                    .available(radios_availability),
            ])
            .toggle_card(),
        )
        .section(SectionSpec::untitled(vec![
            RowSpec::source("network/wifi/radio", "Wi-Fi", wifi_switch)
                .icon("wifi")
                .control(ControlKind::TOGGLE)
                .available(radio_availability),
            RowSpec::info("network/wifi/interface", "Interface", interface_text)
                .icon("router")
                .keywords(&["adapter", "wlan0", "device"]),
        ]))
        .section(SectionSpec::new(
            "Visible networks",
            vec![
                RowSpec::custom("network/wifi/networks", "", &[], build_networks),
                RowSpec::action(
                    "network/wifi/hidden",
                    "Hidden network",
                    "Connect…",
                    hidden_network,
                )
                .icon("wifi_find")
                .summary("Connect to a network that does not announce its name")
                .keywords(&["hidden", "ssid"]),
            ],
        ))
        .section(SectionSpec::new(
            "Known networks",
            vec![RowSpec::custom("network/wifi/known", "", &[], build_known)],
        ))
}

#[cfg(test)]
mod tests;
