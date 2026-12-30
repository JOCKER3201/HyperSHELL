// hyper-shell, no QML counterpart: tests of the Wi-Fi page's rows and structure (docs/SETTINGS.md section 5.9): the
// rows are data, so they are tested from values written by hand; what NetworkManager does with the requests is tested
// with the shared state (`network/tests.rs`). Expected values come from DMS's NetworkWifiTab.qml (the icon thresholds
// 50 and 25 per cent, the " • " joined subtitle) and the contract.
//
// Owner: settings-connectivity.

use std::net::Ipv4Addr;

use hypertk_svc_network::{DeviceState, Ip4Address};

use super::*;
use crate::pages::connectivity::network::{NetView, SavedWifi, WifiView};

fn network(
    name: &str,
    strength: f64,
    security: WifiSecurity,
    connected: bool,
    known: bool,
) -> WifiNetwork {
    WifiNetwork {
        device: "/d/2".to_owned(),
        ssid: name.as_bytes().to_vec(),
        name: name.to_owned(),
        access_points: Vec::new(),
        strength,
        security,
        known,
        profiles: Vec::new(),
        connected,
        state_changing: false,
    }
}

fn wifi(networks: Vec<WifiNetwork>) -> WifiView {
    WifiView {
        device: "/d/2".to_owned(),
        interface: "wlan0".to_owned(),
        state: DeviceState::Activated,
        networks,
        ip4: vec![Ip4Address {
            address: Ipv4Addr::new(192, 168, 1, 23),
            prefix: 24,
        }],
        gateway: "192.168.1.1".to_owned(),
        hw_address: "02:00:00:00:00:02".to_owned(),
        bitrate: 300_000,
        radio_off: false,
    }
}

#[test]
fn the_signal_icon_changes_at_fifty_and_twenty_five_per_cent() {
    assert_eq!(signal_icon(1.0), "wifi");
    assert_eq!(signal_icon(0.5), "wifi");
    assert_eq!(signal_icon(0.49), "wifi_2_bar");
    assert_eq!(signal_icon(0.25), "wifi_2_bar");
    assert_eq!(signal_icon(0.24), "wifi_1_bar");
    assert_eq!(signal_icon(0.0), "wifi_1_bar");
}

#[test]
fn security_types_have_names() {
    assert_eq!(security_text(WifiSecurity::Open), "Open");
    assert_eq!(security_text(WifiSecurity::Wpa2Psk), "WPA2");
    assert_eq!(security_text(WifiSecurity::Sae), "WPA3");
    assert_eq!(security_text(WifiSecurity::StaticWep), "WEP");
    assert_eq!(security_text(WifiSecurity::Wpa2Eap), "WPA2");
    assert_eq!(
        security_text(WifiSecurity::Wpa3SuiteB192),
        "WPA3 Enterprise"
    );
    assert_eq!(security_text(WifiSecurity::Unknown), "Unknown");
}

#[test]
fn the_network_rows_say_connected_secured_saved_and_the_signal() {
    let view = wifi(vec![
        network("Home", 0.8, WifiSecurity::Wpa2Psk, true, true),
        network("Café", 0.6, WifiSecurity::Open, false, false),
        network("Corp", 0.3, WifiSecurity::Wpa2Psk, false, false),
        network("Shared", 0.2, WifiSecurity::Owe, false, true),
    ]);
    let rows = network_rows(&view, &BTreeSet::new());
    let hints: Vec<_> = rows.iter().map(|row| row.hint.as_str()).collect();
    assert_eq!(
        hints,
        [
            "Connected • Saved • 80 %",
            "Open • 60 %",
            "Secured • 30 %",
            "Open • Saved • 20 %"
        ]
    );
    let icons: Vec<_> = rows.iter().map(|row| row.icon.as_str()).collect();
    assert_eq!(icons, ["wifi", "wifi", "wifi_2_bar", "wifi_1_bar"]);
    assert!(rows[0].selected && !rows[1].selected);
    assert!(rows.iter().all(|row| row.clickable && !row.busy));
    assert_eq!(rows[0].key, ssid_id(b"Home"));
    assert!(matches!(
        rows[0].trailing[0],
        Trail::Icon { id: "details", .. }
    ));
}

#[test]
fn a_network_being_connected_shows_it_and_cannot_be_tapped_again() {
    let mut connecting = network("Café", 0.6, WifiSecurity::Open, false, false);
    let view = wifi(vec![
        connecting.clone(),
        network("Home", 0.8, WifiSecurity::Wpa2Psk, true, true),
    ]);
    let pending = BTreeSet::from([ssid_id("Café".as_bytes())]);
    let rows = network_rows(&view, &pending);
    assert_eq!(rows[0].hint, "Connecting… • 60 %");
    assert!(rows[0].busy && !rows[0].clickable);
    // The service's own "state changing" counts too.
    connecting.state_changing = true;
    let rows = network_rows(&wifi(vec![connecting]), &BTreeSet::new());
    assert!(rows[0].busy && !rows[0].clickable);
    // A connected network that is being left stays tappable.
    let mut leaving = network("Home", 0.8, WifiSecurity::Wpa2Psk, true, true);
    leaving.state_changing = true;
    assert!(network_rows(&wifi(vec![leaving]), &BTreeSet::new())[0].clickable);
}

#[test]
fn with_the_radio_off_or_nothing_visible_one_disabled_row_explains() {
    let mut view = wifi(vec![network(
        "Home",
        0.8,
        WifiSecurity::Wpa2Psk,
        true,
        true,
    )]);
    view.radio_off = true;
    let rows = network_rows(&view, &BTreeSet::new());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Wi-Fi is off");
    assert!(!rows[0].enabled && !rows[0].clickable);
    let rows = network_rows(&wifi(Vec::new()), &BTreeSet::new());
    assert_eq!(rows[0].title, "No networks found");
    assert!(rows[0].busy && !rows[0].enabled);
}

/// A fixed "now" for the details (seconds since the epoch).
const NOW: u64 = 1_800_000_000;

fn ap_facts() -> ApFacts {
    ApFacts {
        frequency_mhz: 2437,
        bssid: "02:00:00:00:10:01".to_owned(),
        mode: WifiMode::Infrastructure,
        max_rate_kbps: 144_000,
    }
}

fn saved(name: &str, in_range: bool, autoconnect: bool) -> SavedWifi {
    SavedWifi {
        path: format!("/p/{name}"),
        uuid: name.to_owned(),
        name: name.to_owned(),
        ssid: name.as_bytes().to_vec(),
        autoconnect,
        in_range,
        security: WifiSecurity::Wpa2Psk,
        timestamp: 0,
    }
}

#[test]
fn saved_networks_are_listed_with_range_and_autoconnect_and_a_forget_button() {
    let view = NetView {
        saved: vec![saved("Home", true, true), saved("Old flat", false, false)],
        ..NetView::default()
    };
    let rows = saved_rows(&view);
    assert_eq!(rows[0].hint, "In range • Connects automatically");
    assert_eq!(rows[1].hint, "Out of range");
    assert_eq!(rows[0].icon, "wifi");
    assert_eq!(rows[1].icon, "wifi_off");
    assert!(matches!(
        &rows[0].trailing[1],
        Trail::Button {
            id: "forget",
            style: TrailStyle::Danger,
            ..
        }
    ));
    let empty = saved_rows(&NetView::default());
    assert_eq!(empty.len(), 1);
    assert!(!empty[0].enabled);
}

#[test]
fn the_details_of_the_connected_network_include_its_addresses() {
    let home = network("Home", 0.8, WifiSecurity::Wpa2Psk, true, true);
    let view = wifi(vec![home.clone()]);
    let saved = saved("Home", true, true);
    let rows = detail_rows(
        &view,
        Some(&home),
        Some(&saved),
        Some(&ap_facts()),
        &DeviceConfig {
            ip6: vec!["fe80::1/64".to_owned()],
            dns: vec!["192.168.1.53".to_owned()],
        },
        NOW,
    );
    let get = |key: &str| {
        rows.iter()
            .find(|row| row.key == key)
            .map(|row| row.hint.as_str())
    };
    assert_eq!(get("status"), Some("Connected"));
    assert_eq!(get("signal"), Some("80 %"));
    assert_eq!(get("security"), Some("WPA2"));
    assert_eq!(get("frequency"), Some("2.4 GHz"));
    assert_eq!(get("address"), Some("192.168.1.23/24"));
    assert_eq!(get("gateway"), Some("192.168.1.1"));
    assert_eq!(get("dns"), Some("192.168.1.53"));
    assert_eq!(get("hardware"), Some("02:00:00:00:00:02"));
    assert_eq!(get("rate"), Some("300 Mbit/s"));
    let auto = rows.last().unwrap();
    assert_eq!(auto.key, "autoconnect");
    assert_eq!(
        auto.trailing,
        [Trail::Toggle {
            id: "autoconnect",
            on: true,
            enabled: true
        }]
    );
}

#[test]
fn the_details_of_another_network_have_no_addresses_and_no_autoconnect_without_a_profile() {
    let cafe = network("Café", 0.6, WifiSecurity::Open, false, false);
    let view = wifi(vec![cafe.clone()]);
    let rows = detail_rows(
        &view,
        Some(&cafe),
        None,
        None,
        &DeviceConfig::default(),
        NOW,
    );
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["status", "signal", "security", "interface"]);
    assert_eq!(rows[0].hint, "Not connected");
    let known = network("Old", 0.5, WifiSecurity::Wpa2Psk, false, true);
    assert_eq!(
        detail_rows(
            &wifi(vec![known.clone()]),
            Some(&known),
            None,
            None,
            &DeviceConfig::default(),
            NOW
        )[0]
        .hint,
        "Saved"
    );
}

#[test]
fn the_page_has_the_sections_and_rows_of_the_contract() {
    let page = page();
    assert_eq!(
        (page.id, page.category, page.title),
        ("network/wifi", "network", "Wi-Fi")
    );
    assert!(page.available.is_some());
    let titles: Vec<_> = page.sections.iter().map(|section| section.title).collect();
    assert_eq!(
        titles,
        [None, None, Some("Visible networks"), Some("Known networks")]
    );
    // Airplane mode is DMS's toggle card (contract 5.9), alone in its card.
    assert!(page.sections[0].toggle_card);
    assert_eq!(page.sections[0].rows.len(), 1);
    assert!(!page.sections[1].toggle_card);
    let ids: Vec<_> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "network/wifi/airplane",
            "network/wifi/radio",
            "network/wifi/interface",
            "network/wifi/networks",
            "network/wifi/hidden",
            "network/wifi/known"
        ]
    );
    assert!(
        page.row("network/wifi/airplane")
            .unwrap()
            .available
            .is_some(),
        "no radios: the row says so"
    );
    assert!(matches!(
        page.row("network/wifi/hidden").unwrap().kind,
        crate::page::RowKind::Action { .. }
    ));
}

#[test]
fn a_network_seen_now_shows_what_its_access_point_says_like_dmss_rows() {
    // DMS's NetworkWifiTab shows Frequency, Channel, Rate, Mode and BSSID of the network and the adapter's Interface.
    let home = network("Home", 0.8, WifiSecurity::Wpa2Psk, true, true);
    let rows = detail_rows(
        &wifi(vec![home.clone()]),
        Some(&home),
        None,
        Some(&ap_facts()),
        &DeviceConfig::default(),
        NOW,
    );
    let get = |key: &str| {
        rows.iter()
            .find(|row| row.key == key)
            .map(|row| (row.title.as_str(), row.hint.as_str()))
    };
    assert_eq!(get("frequency"), Some(("Frequency", "2.4 GHz")));
    assert_eq!(get("channel"), Some(("Channel", "6")));
    assert_eq!(get("max-rate"), Some(("Rate", "144 Mbit/s")));
    assert_eq!(get("mode"), Some(("Mode", "Infrastructure")));
    assert_eq!(get("bssid"), Some(("BSSID", "02:00:00:00:10:01")));
    assert_eq!(get("interface"), Some(("Interface", "wlan0")));
}

#[test]
fn channels_follow_ieee_802_11_numbering() {
    // IEEE 802.11-2020 17.3.8.3.2 (2.4 GHz: 2407 + 5n MHz, channel 14 at 2484 MHz), 19.3.15 (5 GHz: 5000 + 5n MHz), and
    // the 6 GHz band of 802.11ax (5950 + 5n MHz).
    assert_eq!(channel_of(2412), Some(1));
    assert_eq!(channel_of(2472), Some(13));
    assert_eq!(channel_of(2484), Some(14));
    assert_eq!(channel_of(5180), Some(36));
    assert_eq!(channel_of(5825), Some(165));
    assert_eq!(channel_of(5955), Some(1));
    assert_eq!(channel_of(5935), None);
    assert_eq!(channel_of(900), None);
}

#[test]
fn the_modes_of_an_access_point_have_names() {
    assert_eq!(mode_text(WifiMode::Infrastructure), "Infrastructure");
    assert_eq!(mode_text(WifiMode::Adhoc), "Ad-hoc");
    assert_eq!(mode_text(WifiMode::AccessPoint), "Access point");
    assert_eq!(mode_text(WifiMode::Mesh), "Mesh");
    assert_eq!(mode_text(WifiMode::Unknown), "Unknown");
}

#[test]
fn last_used_is_said_in_the_units_a_person_counts_in() {
    let ago = |seconds: u64| last_used_text(NOW - seconds, NOW);
    assert_eq!(last_used_text(0, NOW), "Never");
    assert_eq!(ago(5), "Just now");
    assert_eq!(ago(60), "1 minute ago");
    assert_eq!(ago(59 * 60), "59 minutes ago");
    assert_eq!(ago(3600), "1 hour ago");
    assert_eq!(ago(5 * 3600), "5 hours ago");
    assert_eq!(ago(30 * 3600), "Yesterday");
    assert_eq!(ago(3 * 86_400), "3 days ago");
    assert_eq!(ago(45 * 86_400), "1 month ago");
    assert_eq!(ago(200 * 86_400), "6 months ago");
    assert_eq!(ago(800 * 86_400), "2 years ago");
    // A clock that went back never says a negative age.
    assert_eq!(last_used_text(NOW + 100, NOW), "Just now");
}

#[test]
fn the_details_of_a_saved_network_say_when_it_was_last_used() {
    let home = network("Home", 0.8, WifiSecurity::Wpa2Psk, false, true);
    let mut profile = saved("Home", true, true);
    profile.timestamp = NOW - 3 * 86_400;
    let rows = detail_rows(
        &wifi(vec![home.clone()]),
        Some(&home),
        Some(&profile),
        None,
        &DeviceConfig::default(),
        NOW,
    );
    let last = rows
        .iter()
        .find(|row| row.key == "last-used")
        .expect("the row");
    assert_eq!(
        (last.title.as_str(), last.hint.as_str()),
        ("Last used", "3 days ago")
    );
    // A network that has no profile has no such row.
    let rows = detail_rows(
        &wifi(vec![home.clone()]),
        Some(&home),
        None,
        None,
        &DeviceConfig::default(),
        NOW,
    );
    assert!(rows.iter().all(|row| row.key != "last-used"));
}

#[test]
fn a_saved_network_out_of_range_has_details_too_without_the_signal() {
    let mut old = saved("Old flat", false, false);
    old.security = WifiSecurity::Open;
    old.timestamp = NOW - 400 * 86_400;
    let rows = detail_rows(
        &wifi(Vec::new()),
        None,
        Some(&old),
        None,
        &DeviceConfig::default(),
        NOW,
    );
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["status", "security", "last-used", "autoconnect"]);
    assert_eq!(rows[0].hint, "Saved • Out of range");
    assert_eq!(rows[1].hint, "Open");
    assert_eq!(rows[2].hint, "1 year ago");
}

#[test]
fn saved_rows_open_the_details_by_a_tap_and_an_info_button() {
    let view = NetView {
        saved: vec![saved("Old flat", false, false)],
        ..NetView::default()
    };
    let rows = saved_rows(&view);
    assert!(rows[0].clickable);
    assert!(matches!(
        rows[0].trailing[0],
        Trail::Icon { id: "details", .. }
    ));
}

// ---- the hidden network's dialog ---------------------------------------------------------------------------------

use crate::pages::connectivity::form::FieldKind;

#[test]
fn the_hidden_network_dialog_asks_the_name_the_security_and_the_password() {
    let form = hidden_form();
    let labels: Vec<_> = form
        .fields
        .iter()
        .map(|field| field.label.as_str())
        .collect();
    assert_eq!(labels, ["Network name", "Security", "Password"]);
    let FieldKind::Choice { options, initial } = &form.fields[1].kind else {
        panic!("the security is a choice");
    };
    assert_eq!(
        options,
        &[
            "None",
            "WPA & WPA2 Personal",
            "WPA3 Personal",
            "WEP",
            "Enhanced Open",
            "WPA & WPA2 Enterprise"
        ]
    );
    assert_eq!(*initial, 1, "WPA2 Personal is the common case");
    assert_eq!(
        form.fields[2].shown_for,
        Some((1, vec![1, 2, 3])),
        "a password for WPA2, WPA3 and WEP only"
    );
    assert_eq!(form.accept, "Connect");
}

fn answers(name: &str, choice: usize, password: &str) -> Vec<FormValue> {
    vec![
        FormValue::Text(name.to_owned()),
        FormValue::Choice(choice),
        FormValue::Secret(Secret::copy_from(password)),
    ]
}

#[test]
fn every_choice_of_the_dialog_is_one_security() {
    let securities: Vec<_> = (0..6)
        .map(|choice| {
            let password = if matches!(choice, 0 | 4 | 5) {
                ""
            } else {
                "a-password"
            };
            hidden_request(answers("Net", choice, password))
                .ok()
                .map(|request| request.security)
        })
        .collect();
    assert_eq!(
        securities,
        [
            Some(WifiSecurity::Open),
            Some(WifiSecurity::Wpa2Psk),
            Some(WifiSecurity::Sae),
            Some(WifiSecurity::StaticWep),
            Some(WifiSecurity::Owe),
            Some(WifiSecurity::Wpa2Eap)
        ]
    );
    // Enterprise takes no password in this dialog: a second dialog asks the 802.1X settings.
    let request = hidden_request(answers("Net", 5, "typed-but-not-used")).unwrap();
    assert!(request.security.is_enterprise() && request.password.is_none());
}

#[test]
fn the_hidden_request_is_trimmed_and_checked() {
    let request = hidden_request(answers("  Net  ", 2, "pw-of-the-net"))
        .ok()
        .unwrap();
    assert_eq!(request.name, "Net");
    assert_eq!(request.password.unwrap().expose(), "pw-of-the-net");
    assert_eq!(
        hidden_request(answers("   ", 1, "pw")).err(),
        Some("Enter the name of the network.")
    );
    assert_eq!(
        hidden_request(answers("Net", 1, "")).err(),
        Some("Enter the password of the network.")
    );
    assert_eq!(
        hidden_request(answers("Net", 3, "")).err(),
        Some("Enter the password of the network.")
    );
    // An open or Enhanced Open network takes no password: a typed one (before the choice changed) is dropped.
    let request = hidden_request(answers("Net", 0, "left over")).ok().unwrap();
    assert!(request.password.is_none());
    let request = hidden_request(answers("Net", 4, "left over")).ok().unwrap();
    assert!(request.password.is_none());
}
