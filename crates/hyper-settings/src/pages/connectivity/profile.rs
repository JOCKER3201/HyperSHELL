// hyper-shell, no QML counterpart: the settings of a saved NetworkManager profile that GNOME Settings' connection
// details offer next to the facts (docs/SETTINGS.md section 5.9): metered connection, availability to other users,
// the IPv4 and IPv6 method with addresses and DNS servers, and the cloned hardware address. The values are read from
// and written to the profile's own settings (`connection.metered`, `connection.permissions`, `ipv4.*`, `ipv6.*`,
// `802-11-wireless.cloned-mac-address`, `802-3-ethernet.cloned-mac-address`; nm-settings-dbus(5)) through the shared
// network state; the Wi-Fi details dialog and the Wired page both show the rows. A wired profile also gets "Connect
// automatically" (`connection.autoconnect`; a Wi-Fi profile has it in its own details) and 802.1X security (the `802-1x`
// setting, asked with the form of `enterprise.rs`, worded for a cable).
//
// Owner: settings-connectivity.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::rc::Rc;

use hypertk::Memo;
use hypertk_dbus::zvariant::{OwnedValue, Value};
use hypertk_svc_network::ConnectionSettings;

use crate::controls::{ButtonStyle, Kit};
use crate::frame::overlay::DialogButton;
use crate::page::PageContext;

use super::enterprise::{dot1x_summary, enterprise_request, remove_dot1x, set_dot1x, wired_form};
#[cfg(test)]
use super::form::FieldKind;
use super::form::{FormField, FormSpec, FormValue};
use super::list::{Act, ActHandler, RowData, RowList, Trail, TrailStyle};
use super::network::NetworkState;
use super::support::form_async;

/// The kind of link a profile configures (it decides where the cloned address lives).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// An `802-11-wireless` profile.
    Wifi,
    /// An `802-3-ethernet` profile.
    Ethernet,
}

impl Link {
    /// The settings section of the link.
    fn section(self) -> &'static str {
        match self {
            Link::Wifi => "802-11-wireless",
            Link::Ethernet => "802-3-ethernet",
        }
    }
}

/// An IP family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// IPv4.
    V4,
    /// IPv6.
    V6,
}

impl Family {
    /// The settings section (`ipv4`, `ipv6`).
    pub fn section(self) -> &'static str {
        match self {
            Family::V4 => "ipv4",
            Family::V6 => "ipv6",
        }
    }

    /// The name shown to the user.
    pub fn name(self) -> &'static str {
        match self {
            Family::V4 => "IPv4",
            Family::V6 => "IPv6",
        }
    }

    /// The methods of the form's choice: NetworkManager's method and its label.
    pub fn methods(self) -> [(&'static str, &'static str); 4] {
        [
            (
                "auto",
                match self {
                    Family::V4 => "Automatic (DHCP)",
                    Family::V6 => "Automatic",
                },
            ),
            ("manual", "Manual"),
            ("link-local", "Link-local only"),
            ("disabled", "Disabled"),
        ]
    }
}

/// `connection.metered`: whether the connection is charged by the amount of data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metered {
    /// NetworkManager decides (`unknown`, and its guesses).
    Automatic,
    /// Metered.
    Yes,
    /// Not metered.
    No,
}

impl Metered {
    /// The value of `connection.metered` (`NMMetered`).
    pub fn value(self) -> i32 {
        match self {
            Metered::Automatic => 0,
            Metered::Yes => 1,
            Metered::No => 2,
        }
    }

    fn of(value: i32) -> Metered {
        match value {
            1 => Metered::Yes,
            2 => Metered::No,
            _ => Metered::Automatic,
        }
    }

    /// The label.
    pub fn label(self) -> &'static str {
        match self {
            Metered::Automatic => "Automatic",
            Metered::Yes => "Yes",
            Metered::No => "No",
        }
    }

    /// The choices of the form, in order.
    pub const ALL: [Metered; 3] = [Metered::Automatic, Metered::Yes, Metered::No];
}

/// One family's configuration of a profile.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct IpConfig {
    /// `method`.
    pub method: String,
    /// The addresses and prefix lengths (`address-data`).
    pub addresses: Vec<(String, u32)>,
    /// `gateway` (`""`: none).
    pub gateway: String,
    /// The DNS servers set on the profile.
    pub dns: Vec<String>,
}

/// What a profile's rows show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileDetails {
    /// The link the profile configures.
    pub link: Link,
    /// `connection.metered`.
    pub metered: Metered,
    /// Every user may use it (`connection.permissions` empty).
    pub all_users: bool,
    /// `ipv4`.
    pub ipv4: IpConfig,
    /// `ipv6`.
    pub ipv6: IpConfig,
    /// The cloned hardware address setting (`""`: the device's own).
    pub cloned_mac: String,
    /// `connection.autoconnect`.
    pub autoconnect: bool,
    /// The EAP method and the identity of the profile's 802.1X setting (`None`: no 802.1X).
    pub dot1x: Option<(String, String)>,
}

// ---- reading ----------------------------------------------------------------------------------------------------

fn address_data(settings: &ConnectionSettings, section: &str) -> Vec<(String, u32)> {
    let Some(value) = settings
        .get(section, "address-data")
        .and_then(|value| value.try_clone().ok())
    else {
        return Vec::new();
    };
    let entries: Vec<HashMap<String, OwnedValue>> = value.try_into().unwrap_or_default();
    entries
        .into_iter()
        .filter_map(|mut entry| {
            let address = String::try_from(entry.remove("address")?).ok()?;
            let prefix = u32::try_from(entry.remove("prefix")?).ok()?;
            Some((address, prefix))
        })
        .collect()
}

fn dns_servers(settings: &ConnectionSettings, family: Family) -> Vec<String> {
    let section = family.section();
    if let Some(list) = settings.get_strings(section, "dns-data") {
        return list;
    }
    let Some(value) = settings
        .get(section, "dns")
        .and_then(|value| value.try_clone().ok())
    else {
        return Vec::new();
    };
    match family {
        Family::V4 => {
            let list: Vec<u32> = value.try_into().unwrap_or_default();
            list.into_iter()
                .map(|address| Ipv4Addr::from(address.to_ne_bytes()).to_string())
                .collect()
        }
        Family::V6 => {
            let list: Vec<Vec<u8>> = value.try_into().unwrap_or_default();
            list.into_iter()
                .filter_map(|bytes| <[u8; 16]>::try_from(bytes).ok())
                .map(|bytes| Ipv6Addr::from(bytes).to_string())
                .collect()
        }
    }
}

fn ip_config(settings: &ConnectionSettings, family: Family) -> IpConfig {
    let section = family.section();
    IpConfig {
        method: settings
            .get_str(section, "method")
            .unwrap_or_else(|| "auto".to_owned()),
        addresses: address_data(settings, section),
        gateway: settings.get_str(section, "gateway").unwrap_or_default(),
        dns: dns_servers(settings, family),
    }
}

/// What the rows show of a profile's settings.
pub fn read(settings: &ConnectionSettings, link: Link) -> ProfileDetails {
    let metered = settings
        .get("connection", "metered")
        .and_then(|value| value.downcast_ref::<i32>().ok())
        .map_or(Metered::Automatic, Metered::of);
    let all_users = settings
        .get_strings("connection", "permissions")
        .is_none_or(|list| list.is_empty());
    ProfileDetails {
        link,
        metered,
        all_users,
        ipv4: ip_config(settings, Family::V4),
        ipv6: ip_config(settings, Family::V6),
        cloned_mac: settings
            .get_str(link.section(), "cloned-mac-address")
            .unwrap_or_default(),
        autoconnect: settings.autoconnect(),
        dot1x: dot1x_summary(settings),
    }
}

// ---- editing ----------------------------------------------------------------------------------------------------

/// Sets `connection.metered`.
pub fn set_metered(settings: &mut ConnectionSettings, metered: Metered) {
    match metered {
        Metered::Automatic => settings.remove("connection", "metered"),
        other => settings.set("connection", "metered", owned(Value::from(other.value()))),
    }
}

/// Makes the profile available to every user, or to `user` only (`connection.permissions` is `user:NAME:`).
pub fn set_all_users(settings: &mut ConnectionSettings, all_users: bool, user: &str) {
    if all_users {
        settings.remove("connection", "permissions");
    } else {
        settings.set(
            "connection",
            "permissions",
            owned(Value::from(vec![format!("user:{user}:")])),
        );
    }
}

fn owned(value: Value<'static>) -> OwnedValue {
    OwnedValue::try_from(value).expect("a value without file descriptors")
}

/// The text of what the user typed for one family (the form's answers).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct IpEdit {
    /// The index into [`Family::methods`].
    pub method: usize,
    /// The address (Manual).
    pub address: String,
    /// The prefix length, or for IPv4 the netmask (Manual).
    pub prefix: String,
    /// The gateway (Manual; `""`: none).
    pub gateway: String,
    /// DNS servers separated by commas or spaces (`""`: the automatic ones).
    pub dns: String,
}

fn parse_prefix(family: Family, text: &str) -> Result<u32, String> {
    let text = text.trim();
    let max = match family {
        Family::V4 => 32,
        Family::V6 => 128,
    };
    if let Ok(prefix) = text.parse::<u32>() {
        return if (1..=max).contains(&prefix) {
            Ok(prefix)
        } else {
            Err(format!("The prefix length is 1 to {max}."))
        };
    }
    if family == Family::V4
        && let Ok(mask) = text.parse::<Ipv4Addr>()
    {
        let bits = u32::from(mask);
        // A netmask is ones followed by zeros.
        if bits != 0 && bits.leading_ones() + bits.trailing_zeros() == 32 {
            return Ok(bits.leading_ones());
        }
    }
    Err(match family {
        Family::V4 => "Enter the prefix length (1 to 32) or the netmask.".to_owned(),
        Family::V6 => "Enter the prefix length (1 to 128).".to_owned(),
    })
}

fn valid_address(family: Family, text: &str) -> bool {
    match family {
        Family::V4 => text.parse::<Ipv4Addr>().is_ok(),
        Family::V6 => text.parse::<Ipv6Addr>().is_ok(),
    }
}

/// The DNS servers of a text, each checked against the family.
fn parse_dns(family: Family, text: &str) -> Result<Vec<String>, String> {
    text.split([',', ' ', ';'])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            if valid_address(family, entry) {
                Ok(entry.to_owned())
            } else {
                Err(format!("“{entry}” is not an {} address.", family.name()))
            }
        })
        .collect()
}

/// Checks an edit and turns it into a configuration, or says what is wrong.
pub fn parse_ip(family: Family, edit: &IpEdit) -> Result<IpConfig, String> {
    let (method, _) = family
        .methods()
        .get(edit.method)
        .copied()
        .ok_or_else(|| "Choose a method.".to_owned())?;
    let mut config = IpConfig {
        method: method.to_owned(),
        ..IpConfig::default()
    };
    match method {
        "manual" => {
            let address = edit.address.trim();
            if !valid_address(family, address) {
                return Err(format!("Enter an {} address.", family.name()));
            }
            let prefix = parse_prefix(family, &edit.prefix)?;
            config.addresses.push((address.to_owned(), prefix));
            let gateway = edit.gateway.trim();
            if !gateway.is_empty() {
                if !valid_address(family, gateway) {
                    return Err(format!("The gateway is not an {} address.", family.name()));
                }
                config.gateway = gateway.to_owned();
            }
            config.dns = parse_dns(family, &edit.dns)?;
        }
        "auto" => config.dns = parse_dns(family, &edit.dns)?,
        _ => {}
    }
    Ok(config)
}

/// Writes a configuration into the profile's `ipv4` or `ipv6` setting (the deprecated `addresses` and `dns` keys are
/// removed: NetworkManager ignores `address-data` and `dns-data` while they are present).
pub fn set_ip(settings: &mut ConnectionSettings, family: Family, config: &IpConfig) {
    let section = family.section();
    settings.set(section, "method", owned(Value::from(config.method.clone())));
    for key in ["addresses", "address-data", "gateway", "dns", "dns-data"] {
        settings.remove(section, key);
    }
    settings.remove(section, "ignore-auto-dns");
    if !config.addresses.is_empty() {
        let list: Vec<HashMap<String, Value<'static>>> = config
            .addresses
            .iter()
            .map(|(address, prefix)| {
                HashMap::from([
                    ("address".to_owned(), Value::from(address.clone())),
                    ("prefix".to_owned(), Value::from(*prefix)),
                ])
            })
            .collect();
        settings.set(section, "address-data", owned(Value::from(list)));
    }
    if !config.gateway.is_empty() {
        settings.set(
            section,
            "gateway",
            owned(Value::from(config.gateway.clone())),
        );
    }
    if !config.dns.is_empty() {
        settings.set(section, "dns-data", owned(Value::from(config.dns.clone())));
        // Servers given by the user replace the ones the network announces.
        settings.set(section, "ignore-auto-dns", owned(Value::from(true)));
    }
}

/// The values of a cloned-address choice: 0 the device's own, 1 random, 2 stable, 3 a given address.
pub const MAC_CHOICES: [&str; 4] = ["Device's own", "Random", "Stable for this network", "Given"];

/// The index of the cloned-address choice a stored value stands for, and the address text for "Given".
pub fn mac_choice(stored: &str) -> (usize, String) {
    match stored {
        "" | "preserve" | "permanent" => (0, String::new()),
        "random" => (1, String::new()),
        "stable" => (2, String::new()),
        other => (3, other.to_owned()),
    }
}

/// Checks a cloned-address choice and returns the value to store (`""`: remove the setting).
pub fn parse_mac(choice: usize, address: &str) -> Result<String, String> {
    match choice {
        0 => Ok(String::new()),
        1 => Ok("random".to_owned()),
        2 => Ok("stable".to_owned()),
        _ => {
            let address = address.trim();
            let groups: Vec<&str> = address.split(':').collect();
            if groups.len() == 6
                && groups
                    .iter()
                    .all(|group| group.len() == 2 && group.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                Ok(address.to_ascii_uppercase())
            } else {
                Err(
                    "Enter the address as six pairs of hex digits, like 02:00:00:00:00:01."
                        .to_owned(),
                )
            }
        }
    }
}

/// Writes the cloned hardware address (`""`: the device's own).
pub fn set_cloned_mac(settings: &mut ConnectionSettings, link: Link, value: &str) {
    if value.is_empty() {
        settings.remove(link.section(), "cloned-mac-address");
    } else {
        settings.set(
            link.section(),
            "cloned-mac-address",
            owned(Value::from(value.to_owned())),
        );
    }
}

// ---- the rows and their dialogs --------------------------------------------------------------------------------

fn ip_hint(family: Family, config: &IpConfig) -> String {
    let label = family
        .methods()
        .iter()
        .find(|(method, _)| *method == config.method)
        .map_or(config.method.as_str(), |(_, label)| *label);
    let mut parts = vec![label.to_owned()];
    if let Some((address, prefix)) = config.addresses.first() {
        parts.push(format!("{address}/{prefix}"));
    }
    if !config.gateway.is_empty() {
        parts.push(format!("gateway {}", config.gateway));
    }
    if !config.dns.is_empty() {
        parts.push(format!("DNS {}", config.dns.join(", ")));
    }
    parts.join(" • ")
}

/// The rows of a profile's settings. `can_restrict`: whether the user's name is known (a profile can be limited to
/// the user only then), else the "other users" switch is off and says why.
pub fn profile_rows(details: &ProfileDetails, can_restrict: bool) -> Vec<RowData> {
    let edit = |id: &'static str| Trail::Button {
        id,
        label: "Change…".to_owned(),
        style: TrailStyle::Tonal,
        enabled: true,
    };
    let mut rows = Vec::new();
    // A Wi-Fi profile's switch is in its network's details, next to the facts.
    if details.link == Link::Ethernet {
        rows.push(
            RowData::new("autoconnect", "Connect automatically", "")
                .icon("autorenew")
                .trail(Trail::Toggle {
                    id: "autoconnect",
                    on: details.autoconnect,
                    enabled: true,
                }),
        );
    }
    rows.extend([
        RowData::new("metered", "Metered connection", details.metered.label())
            .icon("data_usage")
            .trail(edit("metered")),
        RowData::new(
            "users",
            "Available to other users",
            if can_restrict {
                ""
            } else {
                "The user's name is not known"
            },
        )
        .icon("group")
        .enabled(can_restrict || details.all_users)
        .trail(Trail::Toggle {
            id: "users",
            on: details.all_users,
            enabled: can_restrict,
        }),
        RowData::new("ipv4", "IPv4", ip_hint(Family::V4, &details.ipv4))
            .icon("lan")
            .trail(edit("ipv4")),
        RowData::new("ipv6", "IPv6", ip_hint(Family::V6, &details.ipv6))
            .icon("lan")
            .trail(edit("ipv6")),
        RowData::new(
            "mac",
            "Cloned hardware address",
            match mac_choice(&details.cloned_mac) {
                (0, _) => MAC_CHOICES[0].to_owned(),
                (3, address) => address,
                (choice, _) => MAC_CHOICES[choice].to_owned(),
            },
        )
        .icon("badge")
        .trail(edit("mac")),
    ]);
    // 802.1X is a cable's own: a Wi-Fi network's is part of its security, asked when it is joined.
    if details.link == Link::Ethernet {
        let mut row = RowData::new("dot1x", "802.1X security", dot1x_hint(details))
            .icon("verified_user")
            .trail(edit("dot1x"));
        if details.dot1x.is_some() {
            row = row.trail(Trail::Button {
                id: "dot1x-off",
                label: "Turn off".to_owned(),
                style: TrailStyle::Danger,
                enabled: true,
            });
        }
        rows.push(row);
    }
    rows
}

/// The hint of the 802.1X row: "Off", or the EAP method and the identity.
pub fn dot1x_hint(details: &ProfileDetails) -> String {
    match &details.dot1x {
        None => "Off".to_owned(),
        Some((eap, identity)) => {
            let method = match eap.as_str() {
                "peap" => "PEAP",
                "ttls" => "TTLS",
                "tls" => "TLS",
                other => other,
            };
            if identity.is_empty() {
                method.to_owned()
            } else {
                format!("{method} • {identity}")
            }
        }
    }
}

/// The form of one family's settings.
pub fn ip_form(family: Family, current: &IpConfig) -> FormSpec {
    let methods = family.methods();
    let labels: Vec<&str> = methods.iter().map(|(_, label)| *label).collect();
    let selected = methods
        .iter()
        .position(|(method, _)| *method == current.method)
        .unwrap_or(0);
    let (address, prefix) = current.addresses.first().cloned().unwrap_or_default();
    let prefix = if prefix == 0 {
        String::new()
    } else {
        prefix.to_string()
    };
    FormSpec {
        title: format!("{} settings", family.name()),
        text: String::new(),
        fields: vec![
            FormField::choice("Method", &labels, selected),
            FormField::text("Address", &address, "").shown_for(0, &[1]),
            FormField::text(
                match family {
                    Family::V4 => "Prefix length or netmask",
                    Family::V6 => "Prefix length",
                },
                &prefix,
                "",
            )
            .shown_for(0, &[1]),
            FormField::text("Gateway", &current.gateway, "").shown_for(0, &[1]),
            FormField::text(
                "DNS servers",
                &current.dns.join(", "),
                "Empty: the network's own",
            )
            .shown_for(0, &[0, 1]),
        ],
        accept: "Save".to_owned(),
    }
}

/// The edit a form's answers make.
pub fn ip_edit(answers: &[FormValue]) -> IpEdit {
    let text = |index: usize| {
        answers
            .get(index)
            .map(|answer| answer.text().to_owned())
            .unwrap_or_default()
    };
    IpEdit {
        method: answers.first().map_or(0, FormValue::choice),
        address: text(1),
        prefix: text(2),
        gateway: text(3),
        dns: text(4),
    }
}

fn metered_form(current: Metered) -> FormSpec {
    let labels: Vec<&str> = Metered::ALL.iter().map(|metered| metered.label()).collect();
    let selected = Metered::ALL
        .iter()
        .position(|metered| *metered == current)
        .unwrap_or(0);
    FormSpec {
        title: "Metered connection".to_owned(),
        text: "A metered connection is charged by the amount of data. Applications can use less of it. Automatic \
               lets NetworkManager decide."
            .to_owned(),
        fields: vec![FormField::choice("Metered", &labels, selected)],
        accept: "Save".to_owned(),
    }
}

fn mac_form(stored: &str) -> FormSpec {
    let (choice, address) = mac_choice(stored);
    FormSpec {
        title: "Cloned hardware address".to_owned(),
        text: "The address this device presents to the network instead of its own.".to_owned(),
        fields: vec![
            FormField::choice("Address", &MAC_CHOICES, choice),
            FormField::text("Hardware address", &address, "02:00:00:00:00:01").shown_for(0, &[3]),
        ],
        accept: "Save".to_owned(),
    }
}

/// What a profile dialog edits.
#[derive(Clone)]
pub struct Target {
    /// The profile's object path.
    pub path: String,
    /// The link it configures.
    pub link: Link,
}

/// The details of the profile at `target`, as NetworkManager reports them now.
pub fn details_of(state: &NetworkState, target: &Target) -> Option<ProfileDetails> {
    let nm = state.manager()?;
    let connection = nm.connection(&target.path)?;
    Some(read(&connection.settings, target.link))
}

/// The rows of `target`'s settings, following the state (empty when the profile is gone).
pub fn rows_memo(state: &Rc<NetworkState>, target: &Target) -> Memo<Vec<RowData>> {
    let (state, target) = (state.clone(), target.clone());
    Memo::new(move || {
        // A refresh of the state re-reads the profile.
        state.revision.get();
        let can_restrict = state.user().is_some();
        details_of(&state, &target)
            .map(|details| profile_rows(&details, can_restrict))
            .unwrap_or_default()
    })
}

/// Handles an action on one of [`profile_rows`]; `reopen` shows the dialog again after a sub-dialog.
pub fn on_act(
    page: &Rc<PageContext>,
    state: &Rc<NetworkState>,
    target: &Target,
    key: &str,
    act: Act,
    reopen: Rc<dyn Fn()>,
) {
    let Some(details) = details_of(state, target) else {
        return;
    };
    let (state, target) = (state.clone(), target.clone());
    match (key, act) {
        ("users", Act::Toggle(_, on)) => {
            let Some(user) = state.user() else { return };
            state.edit_profile(target.path, move |settings| {
                set_all_users(settings, on, &user);
            });
        }
        ("autoconnect", Act::Toggle(_, on)) => state.set_autoconnect(target.path, on),
        ("dot1x", Act::Button("dot1x-off")) => {
            state.edit_profile(target.path, remove_dot1x);
        }
        ("dot1x", Act::Button(_)) => {
            let name = state
                .manager()
                .and_then(|nm| nm.connection(&target.path))
                .map_or_else(String::new, |connection| connection.id());
            run_form(
                page,
                &state,
                wired_form(&name),
                reopen,
                move |state, answers| match enterprise_request(Vec::new(), false, answers) {
                    Ok(request) => state.edit_profile(target.path, move |settings| {
                        set_dot1x(settings, &request);
                    }),
                    Err(message) => state.ui().toast(&message),
                },
            );
        }
        ("metered", Act::Button(_)) => {
            let spec = metered_form(details.metered);
            run_form(page, &state, spec, reopen, move |state, answers| {
                let metered = Metered::ALL
                    .get(answers.first().map_or(0, FormValue::choice))
                    .copied()
                    .unwrap_or(Metered::Automatic);
                state.edit_profile(target.path, move |settings| {
                    set_metered(settings, metered);
                });
            });
        }
        ("ipv4" | "ipv6", Act::Button(_)) => {
            let family = if key == "ipv4" {
                Family::V4
            } else {
                Family::V6
            };
            let current = match family {
                Family::V4 => &details.ipv4,
                Family::V6 => &details.ipv6,
            };
            let spec = ip_form(family, current);
            run_form(
                page,
                &state,
                spec,
                reopen,
                move |state, answers| match parse_ip(family, &ip_edit(&answers)) {
                    Ok(config) => state.edit_profile(target.path, move |settings| {
                        set_ip(settings, family, &config);
                    }),
                    Err(message) => state.ui().toast(&message),
                },
            );
        }
        ("mac", Act::Button(_)) => {
            let spec = mac_form(&details.cloned_mac);
            run_form(page, &state, spec, reopen, move |state, answers| {
                let choice = answers.first().map_or(0, FormValue::choice);
                let address = answers.get(1).map(FormValue::text).unwrap_or_default();
                match parse_mac(choice, address) {
                    Ok(value) => {
                        let link = target.link;
                        state.edit_profile(target.path, move |settings| {
                            set_cloned_mac(settings, link, &value);
                        });
                    }
                    Err(message) => state.ui().toast(&message),
                }
            });
        }
        _ => {}
    }
}

/// Asks `spec` on the next turn of the loop (the dialog the click came from closes first), hands the answers to
/// `apply`, then shows the profile dialog again.
fn run_form(
    page: &Rc<PageContext>,
    state: &Rc<NetworkState>,
    spec: FormSpec,
    reopen: Rc<dyn Fn()>,
    apply: impl FnOnce(&Rc<NetworkState>, Vec<FormValue>) + 'static,
) {
    let state = state.clone();
    page.services.spawn(async move {
        let ui = state.ui().clone();
        if let Some(answers) = form_async(&*ui, spec).await {
            apply(&state, answers);
        }
        reopen();
    });
}

/// Opens the dialog of a profile's settings under `title`.
pub fn open_dialog(page: &Rc<PageContext>, state: &Rc<NetworkState>, title: &str, target: Target) {
    let weak = Rc::downgrade(page);
    let reopen: Rc<dyn Fn()> = {
        let (weak, state, title, target) = (
            weak.clone(),
            state.clone(),
            title.to_owned(),
            target.clone(),
        );
        Rc::new(move || {
            if let Some(page) = weak.upgrade() {
                open_dialog(&page, &state, &title, target.clone());
            }
        })
    };
    let act: ActHandler = {
        let (weak, state, target, reopen) = (weak, state.clone(), target.clone(), reopen.clone());
        Rc::new(move |key, act| {
            if let Some(page) = weak.upgrade() {
                on_act(&page, &state, &target, key, act, reopen.clone());
            }
        })
    };
    let content = RowList::build(&Kit::new(page), rows_memo(state, &target), act);
    page.overlay.dialog(
        title,
        content,
        vec![DialogButton {
            label: "Close".to_owned(),
            style: ButtonStyle::Text,
            on_click: Rc::new(|| {}),
        }],
    );
}

#[cfg(test)]
mod tests;
