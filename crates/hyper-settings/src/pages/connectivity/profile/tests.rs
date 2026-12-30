// hyper-shell, no QML counterpart: tests of the profile settings the connection details offer (docs/SETTINGS.md
// section 5.9): reading and writing `connection.metered`, `connection.permissions`, `ipv4` and `ipv6`, and the cloned
// hardware address. Expected values come from nm-settings-dbus(5) (key names, types, the deprecated keys NetworkManager
// ignores `address-data` and `dns-data` for), written by hand here.
//
// Owner: settings-connectivity.

use hypertk_dbus::zvariant::{OwnedValue, Value};

use super::*;

fn owned_value(value: Value<'static>) -> OwnedValue {
    OwnedValue::try_from(value).unwrap()
}

fn settings(entries: &[(&str, &str, OwnedValue)]) -> ConnectionSettings {
    let mut settings = ConnectionSettings::default();
    for (section, key, value) in entries {
        settings.set(section, key, value.try_clone().unwrap());
    }
    settings
}

fn address_list(entries: &[(&str, u32)]) -> OwnedValue {
    let list: Vec<HashMap<String, Value<'static>>> = entries
        .iter()
        .map(|(address, prefix)| {
            HashMap::from([
                ("address".to_owned(), Value::from((*address).to_owned())),
                ("prefix".to_owned(), Value::from(*prefix)),
            ])
        })
        .collect();
    owned_value(Value::from(list))
}

#[test]
fn a_profile_without_settings_reads_as_automatic_for_everyone() {
    let details = read(&ConnectionSettings::default(), Link::Ethernet);
    assert_eq!(details.metered, Metered::Automatic);
    assert!(details.all_users);
    assert_eq!(details.ipv4.method, "auto");
    assert_eq!(details.ipv6.method, "auto");
    assert!(details.ipv4.addresses.is_empty() && details.ipv4.dns.is_empty());
    assert_eq!(details.cloned_mac, "");
}

#[test]
fn the_settings_of_a_manual_profile_are_read() {
    let profile = settings(&[
        ("connection", "metered", owned_value(Value::from(1i32))),
        (
            "connection",
            "permissions",
            owned_value(Value::from(vec!["user:alice:".to_owned()])),
        ),
        (
            "ipv4",
            "method",
            owned_value(Value::from("manual".to_owned())),
        ),
        ("ipv4", "address-data", address_list(&[("10.0.0.7", 24)])),
        (
            "ipv4",
            "gateway",
            owned_value(Value::from("10.0.0.1".to_owned())),
        ),
        (
            "ipv4",
            "dns-data",
            owned_value(Value::from(vec!["9.9.9.9".to_owned()])),
        ),
        (
            "ipv6",
            "method",
            owned_value(Value::from("link-local".to_owned())),
        ),
        (
            "802-3-ethernet",
            "cloned-mac-address",
            owned_value(Value::from("random".to_owned())),
        ),
    ]);
    let details = read(&profile, Link::Ethernet);
    assert_eq!(details.metered, Metered::Yes);
    assert!(!details.all_users);
    assert_eq!(details.ipv4.method, "manual");
    assert_eq!(details.ipv4.addresses, [("10.0.0.7".to_owned(), 24)]);
    assert_eq!(details.ipv4.gateway, "10.0.0.1");
    assert_eq!(details.ipv4.dns, ["9.9.9.9"]);
    assert_eq!(details.ipv6.method, "link-local");
    assert_eq!(details.cloned_mac, "random");
    // The cloned address of a Wi-Fi profile lives in its own setting.
    assert_eq!(read(&profile, Link::Wifi).cloned_mac, "");
}

#[test]
fn the_deprecated_dns_keys_are_read_when_there_is_no_dns_data() {
    // `ipv4.dns` is `au` in network byte order: the address's bytes in memory order; `ipv6.dns` is `aay`.
    let v4 = u32::from_ne_bytes([1, 1, 1, 1]);
    let v6 = Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888).octets();
    let profile = settings(&[
        ("ipv4", "dns", owned_value(Value::from(vec![v4]))),
        ("ipv6", "dns", owned_value(Value::from(vec![v6.to_vec()]))),
    ]);
    let details = read(&profile, Link::Ethernet);
    assert_eq!(details.ipv4.dns, ["1.1.1.1"]);
    assert_eq!(details.ipv6.dns, ["2001:4860:4860::8888"]);
}

#[test]
fn a_manual_ip_configuration_is_written_with_the_current_keys_and_without_the_deprecated_ones() {
    let mut profile = settings(&[
        (
            "ipv4",
            "addresses",
            owned_value(Value::from(vec![vec![0u32, 0, 0]])),
        ),
        ("ipv4", "dns", owned_value(Value::from(vec![1u32]))),
        ("ipv4", "ignore-auto-dns", owned_value(Value::from(false))),
    ]);
    let config = IpConfig {
        method: "manual".to_owned(),
        addresses: vec![("192.168.7.9".to_owned(), 24)],
        gateway: "192.168.7.1".to_owned(),
        dns: vec!["8.8.8.8".to_owned(), "8.8.4.4".to_owned()],
    };
    set_ip(&mut profile, Family::V4, &config);
    assert_eq!(profile.get_str("ipv4", "method").as_deref(), Some("manual"));
    // NetworkManager ignores `address-data` and `dns-data` while `addresses` and `dns` are sent.
    assert!(profile.get("ipv4", "addresses").is_none());
    assert!(profile.get("ipv4", "dns").is_none());
    assert_eq!(profile.get_bool("ipv4", "ignore-auto-dns"), Some(true));
    assert_eq!(read(&profile, Link::Ethernet).ipv4, config);
}

#[test]
fn automatic_without_servers_clears_everything_and_lets_the_network_decide() {
    let mut profile = settings(&[]);
    set_ip(
        &mut profile,
        Family::V6,
        &IpConfig {
            method: "manual".to_owned(),
            addresses: vec![("fd00::5".to_owned(), 64)],
            gateway: "fd00::1".to_owned(),
            dns: vec!["fd00::53".to_owned()],
        },
    );
    set_ip(
        &mut profile,
        Family::V6,
        &IpConfig {
            method: "auto".to_owned(),
            ..IpConfig::default()
        },
    );
    let details = read(&profile, Link::Ethernet);
    assert_eq!(details.ipv6.method, "auto");
    assert!(details.ipv6.addresses.is_empty());
    assert!(details.ipv6.gateway.is_empty() && details.ipv6.dns.is_empty());
    assert!(profile.get("ipv6", "ignore-auto-dns").is_none());
}

#[test]
fn servers_on_an_automatic_profile_replace_the_announced_ones() {
    let mut profile = settings(&[]);
    let edit = IpEdit {
        method: 0,
        dns: "1.1.1.1, 9.9.9.9".to_owned(),
        ..IpEdit::default()
    };
    let config = parse_ip(Family::V4, &edit).unwrap();
    set_ip(&mut profile, Family::V4, &config);
    assert_eq!(profile.get_bool("ipv4", "ignore-auto-dns"), Some(true));
    assert_eq!(
        read(&profile, Link::Ethernet).ipv4.dns,
        ["1.1.1.1", "9.9.9.9"]
    );
}

#[test]
fn an_edit_is_checked_before_it_is_written() {
    let manual = |address: &str, prefix: &str, gateway: &str, dns: &str| IpEdit {
        method: 1,
        address: address.to_owned(),
        prefix: prefix.to_owned(),
        gateway: gateway.to_owned(),
        dns: dns.to_owned(),
    };
    let error = |family, edit: IpEdit| parse_ip(family, &edit).unwrap_err();
    assert_eq!(
        error(Family::V4, manual("", "24", "", "")),
        "Enter an IPv4 address."
    );
    assert_eq!(
        error(Family::V4, manual("10.0.0.300", "24", "", "")),
        "Enter an IPv4 address."
    );
    assert_eq!(
        error(Family::V6, manual("10.0.0.1", "64", "", "")),
        "Enter an IPv6 address."
    );
    assert_eq!(
        error(Family::V4, manual("10.0.0.7", "33", "", "")),
        "The prefix length is 1 to 32."
    );
    assert_eq!(
        error(Family::V6, manual("fd00::1", "129", "", "")),
        "The prefix length is 1 to 128."
    );
    assert_eq!(
        error(Family::V4, manual("10.0.0.7", "255.0.255.0", "", "")),
        "Enter the prefix length (1 to 32) or the netmask."
    );
    assert_eq!(
        error(Family::V4, manual("10.0.0.7", "24", "nonsense", "")),
        "The gateway is not an IPv4 address."
    );
    assert_eq!(
        error(Family::V4, manual("10.0.0.7", "24", "", "8.8.8.8 fd00::1")),
        "“fd00::1” is not an IPv4 address."
    );
    // A netmask is as good as a prefix length.
    let config = parse_ip(Family::V4, &manual("10.0.0.7", "255.255.255.0", "", "")).unwrap();
    assert_eq!(config.addresses, [("10.0.0.7".to_owned(), 24)]);
    // Link-local and disabled take no addresses and no servers, whatever was typed.
    let config = parse_ip(
        Family::V4,
        &IpEdit {
            method: 2,
            address: "10.0.0.7".to_owned(),
            dns: "not an address".to_owned(),
            ..IpEdit::default()
        },
    )
    .unwrap();
    assert_eq!(config.method, "link-local");
    assert!(config.addresses.is_empty() && config.dns.is_empty());
    assert!(
        parse_ip(
            Family::V4,
            &IpEdit {
                method: 9,
                ..IpEdit::default()
            }
        )
        .is_err()
    );
}

#[test]
fn metered_and_permissions_are_set_and_removed() {
    let mut profile = settings(&[]);
    set_metered(&mut profile, Metered::Yes);
    assert_eq!(
        profile
            .get("connection", "metered")
            .and_then(|value| value.downcast_ref::<i32>().ok()),
        Some(1)
    );
    set_metered(&mut profile, Metered::No);
    assert_eq!(read(&profile, Link::Wifi).metered, Metered::No);
    set_metered(&mut profile, Metered::Automatic);
    assert!(profile.get("connection", "metered").is_none());
    set_all_users(&mut profile, false, "alice");
    assert_eq!(
        profile.get_strings("connection", "permissions"),
        Some(vec!["user:alice:".to_owned()])
    );
    assert!(!read(&profile, Link::Wifi).all_users);
    set_all_users(&mut profile, true, "alice");
    assert!(profile.get("connection", "permissions").is_none());
}

#[test]
fn the_cloned_address_is_a_keyword_or_an_address_in_the_links_own_setting() {
    assert_eq!(parse_mac(0, "ignored"), Ok(String::new()));
    assert_eq!(parse_mac(1, ""), Ok("random".to_owned()));
    assert_eq!(parse_mac(2, ""), Ok("stable".to_owned()));
    assert_eq!(
        parse_mac(3, " 02:aa:bb:cc:dd:0f "),
        Ok("02:AA:BB:CC:DD:0F".to_owned())
    );
    for bad in [
        "",
        "02:aa:bb:cc:dd",
        "02:aa:bb:cc:dd:0g",
        "02-aa-bb-cc-dd-0f",
    ] {
        assert!(parse_mac(3, bad).is_err(), "{bad}");
    }
    assert_eq!(mac_choice(""), (0, String::new()));
    assert_eq!(mac_choice("permanent"), (0, String::new()));
    assert_eq!(mac_choice("stable"), (2, String::new()));
    assert_eq!(
        mac_choice("02:AA:BB:CC:DD:0F"),
        (3, "02:AA:BB:CC:DD:0F".to_owned())
    );
    let mut profile = settings(&[]);
    set_cloned_mac(&mut profile, Link::Wifi, "random");
    assert_eq!(
        profile
            .get_str("802-11-wireless", "cloned-mac-address")
            .as_deref(),
        Some("random")
    );
    assert!(
        profile
            .get("802-3-ethernet", "cloned-mac-address")
            .is_none()
    );
    set_cloned_mac(&mut profile, Link::Wifi, "");
    assert!(
        profile
            .get("802-11-wireless", "cloned-mac-address")
            .is_none()
    );
}

#[test]
fn the_rows_say_what_the_profile_has_and_the_users_switch_needs_a_name() {
    let mut details = read(&ConnectionSettings::default(), Link::Ethernet);
    details.metered = Metered::Yes;
    details.ipv4 = IpConfig {
        method: "manual".to_owned(),
        addresses: vec![("10.0.0.7".to_owned(), 24)],
        gateway: "10.0.0.1".to_owned(),
        dns: vec!["9.9.9.9".to_owned()],
    };
    details.cloned_mac = "random".to_owned();
    let rows = profile_rows(&details, true);
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "autoconnect",
            "metered",
            "users",
            "ipv4",
            "ipv6",
            "mac",
            "dot1x"
        ],
        "a cable's profile also has its switch and 802.1X security"
    );
    let row = |key: &str| rows.iter().find(|row| row.key == key).expect("a row");
    assert_eq!(row("metered").hint, "Yes");
    assert_eq!(
        row("ipv4").hint,
        "Manual • 10.0.0.7/24 • gateway 10.0.0.1 • DNS 9.9.9.9"
    );
    assert_eq!(row("ipv6").hint, "Automatic");
    assert_eq!(row("mac").hint, "Random");
    assert_eq!(
        row("users").trailing,
        [Trail::Toggle {
            id: "users",
            on: true,
            enabled: true
        }]
    );
    // Without the user's name a profile cannot be limited to them: the switch is off and says why.
    let rows = profile_rows(&details, false);
    let users = rows.iter().find(|row| row.key == "users").unwrap();
    assert_eq!(users.hint, "The user's name is not known");
    assert!(matches!(
        users.trailing[0],
        Trail::Toggle { enabled: false, .. }
    ));
}

#[test]
fn a_wifi_profile_has_neither_the_cables_switch_nor_802_1x_rows() {
    // The Wi-Fi details have their own "Connect automatically" row, and a Wi-Fi network's 802.1X is part of its security.
    let details = read(&ConnectionSettings::default(), Link::Wifi);
    let keys: Vec<_> = profile_rows(&details, true)
        .into_iter()
        .map(|row| row.key)
        .collect();
    assert_eq!(keys, ["metered", "users", "ipv4", "ipv6", "mac"]);
}

#[test]
fn a_cables_connect_automatically_switch_follows_the_profile() {
    // nm-settings-dbus(5): `connection.autoconnect` is true when absent.
    let default = read(&ConnectionSettings::default(), Link::Ethernet);
    assert!(default.autoconnect);
    let mut off = ConnectionSettings::default();
    off.set("connection", "autoconnect", owned_value(Value::from(false)));
    let details = read(&off, Link::Ethernet);
    assert!(!details.autoconnect);
    let rows = profile_rows(&details, true);
    assert_eq!(
        rows[0].trailing,
        [Trail::Toggle {
            id: "autoconnect",
            on: false,
            enabled: true
        }]
    );
}

#[test]
fn the_802_1x_row_says_off_or_the_method_and_the_identity_and_offers_to_turn_it_off() {
    let off = read(&ConnectionSettings::default(), Link::Ethernet);
    assert_eq!(off.dot1x, None);
    let rows = profile_rows(&off, true);
    let row = rows.iter().find(|row| row.key == "dot1x").unwrap();
    assert_eq!(
        (row.title.as_str(), row.hint.as_str()),
        ("802.1X security", "Off")
    );
    assert_eq!(row.trailing.len(), 1, "nothing to turn off");
    // nm-settings-dbus(5): `802-1x.eap` is an array of method names, `identity` a string.
    let mut on = ConnectionSettings::default();
    on.set(
        "802-1x",
        "eap",
        owned_value(Value::from(vec!["peap".to_owned()])),
    );
    on.set(
        "802-1x",
        "identity",
        owned_value(Value::from("alice@example.org".to_owned())),
    );
    let details = read(&on, Link::Ethernet);
    assert_eq!(
        details.dot1x,
        Some(("peap".to_owned(), "alice@example.org".to_owned()))
    );
    let rows = profile_rows(&details, true);
    let row = rows.iter().find(|row| row.key == "dot1x").unwrap();
    assert_eq!(row.hint, "PEAP • alice@example.org");
    assert!(matches!(
        row.trailing[1],
        Trail::Button {
            id: "dot1x-off",
            style: TrailStyle::Danger,
            ..
        }
    ));
}

#[test]
fn the_ip_form_shows_the_addresses_only_for_manual_and_the_servers_for_manual_and_automatic() {
    let form = ip_form(Family::V4, &IpConfig::default());
    let labels: Vec<_> = form.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Method",
            "Address",
            "Prefix length or netmask",
            "Gateway",
            "DNS servers"
        ]
    );
    assert_eq!(form.fields[1].shown_for, Some((0, vec![1])));
    assert_eq!(form.fields[4].shown_for, Some((0, vec![0, 1])));
    assert_eq!(
        ip_form(Family::V6, &IpConfig::default()).fields[2].label,
        "Prefix length"
    );
    // The form starts on the profile's own method and values.
    let current = IpConfig {
        method: "manual".to_owned(),
        addresses: vec![("10.0.0.7".to_owned(), 24)],
        gateway: "10.0.0.1".to_owned(),
        dns: vec!["9.9.9.9".to_owned(), "1.1.1.1".to_owned()],
    };
    let form = ip_form(Family::V4, &current);
    assert!(matches!(
        form.fields[0].kind,
        FieldKind::Choice { initial: 1, .. }
    ));
    assert!(
        matches!(&form.fields[1].kind, FieldKind::Text { initial, .. } if initial == "10.0.0.7")
    );
    assert!(matches!(&form.fields[2].kind, FieldKind::Text { initial, .. } if initial == "24"));
    assert!(
        matches!(&form.fields[4].kind, FieldKind::Text { initial, .. } if initial == "9.9.9.9, 1.1.1.1")
    );
}
