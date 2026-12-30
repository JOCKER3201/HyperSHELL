// hyper-shell, no QML counterpart: tests of the Wired page's rows (docs/SETTINGS.md section 5.9), from devices written
// by hand; the requests the switch sends are tested with the shared state (`network/tests.rs`).
//
// Owner: settings-connectivity.

use std::net::Ipv4Addr;

use hypertk_svc_network::Ip4Address;

use super::*;
use crate::pages::connectivity::list::RowData;

fn device(path: &str, interface: &str, state: DeviceState) -> WiredView {
    WiredView {
        path: path.to_owned(),
        interface: interface.to_owned(),
        state,
        speed: Some(1000),
        ip4: vec![Ip4Address {
            address: Ipv4Addr::new(10, 0, 0, 7),
            prefix: 24,
        }],
        gateway: "10.0.0.1".to_owned(),
        hw_address: "02:00:00:00:00:01".to_owned(),
        driver: "e1000e".to_owned(),
        profiles: Vec::new(),
        profile: None,
    }
}

#[test]
fn a_connected_device_shows_its_speed_and_addresses_under_its_switch() {
    let extra = DeviceConfig {
        ip6: vec!["fd00::2/64".to_owned()],
        dns: vec!["10.0.0.53".to_owned(), "10.0.0.54".to_owned()],
    };
    let mut connected = device("/d/1", "eth0", DeviceState::Activated);
    connected.profile = Some("/p/2".to_owned());
    let rows = card_rows(&connected, Some(&extra));
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "link:/d/1",
            "ip4:/d/1",
            "gateway:/d/1",
            "ip6:/d/1",
            "dns:/d/1",
            "hardware:/d/1",
            "driver:/d/1"
        ]
    );
    assert_eq!(rows[6].title, "Driver");
    assert_eq!(rows[6].hint, "e1000e");
    assert_eq!(rows[0].title, "Wired (eth0)");
    assert_eq!(rows[0].hint, "Connected • 1000 Mbit/s");
    assert!(rows[0].selected && !rows[0].busy);
    assert_eq!(
        rows[0].trailing,
        [
            Trail::Icon {
                id: "settings",
                icon: "settings",
                name: "Connection settings",
                enabled: true
            },
            Trail::Toggle {
                id: "link",
                on: true,
                enabled: true
            }
        ]
    );
    assert_eq!(rows[1].hint, "10.0.0.7/24");
    assert_eq!(rows[4].hint, "10.0.0.53, 10.0.0.54");
}

#[test]
fn a_disconnected_device_shows_its_switch_and_its_hardware_address_but_no_addresses() {
    let rows = card_rows(&device("/d/1", "eth0", DeviceState::Disconnected), None);
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["link:/d/1", "hardware:/d/1", "driver:/d/1"]);
    assert_eq!(rows[0].hint, "Not connected");
    assert_eq!(
        rows[0].trailing,
        [
            Trail::Icon {
                id: "settings",
                icon: "settings",
                name: "Connection settings",
                enabled: false
            },
            Trail::Toggle {
                id: "link",
                on: false,
                enabled: true
            }
        ],
        "no profile: the settings button is off"
    );
}

#[test]
fn a_device_coming_up_is_on_and_busy_and_one_without_a_cable_cannot_be_switched() {
    let toggle = |row: &RowData| row.trailing.last().cloned();
    let rows = card_rows(&device("/d/1", "eth0", DeviceState::IpConfig), None);
    assert!(rows[0].busy);
    assert_eq!(rows[0].hint, "Connecting");
    assert_eq!(
        toggle(&rows[0]),
        Some(Trail::Toggle {
            id: "link",
            on: true,
            enabled: true
        })
    );
    let rows = card_rows(&device("/d/1", "eth0", DeviceState::Unavailable), None);
    assert_eq!(rows[0].hint, "Unavailable");
    assert_eq!(
        toggle(&rows[0]),
        Some(Trail::Toggle {
            id: "link",
            on: false,
            enabled: false
        })
    );
}

#[test]
fn each_device_is_told_apart_by_its_interface() {
    let titles: Vec<String> = [
        device("/d/1", "eth0", DeviceState::Disconnected),
        device("/d/3", "enp3s0", DeviceState::Disconnected),
    ]
    .iter()
    .map(|device| card_rows(device, None)[0].title.clone())
    .collect();
    assert_eq!(titles, ["Wired (eth0)", "Wired (enp3s0)"]);
}

#[test]
fn the_summary_line_is_dmss() {
    // DMS's NetworkEthernetTab.qml: "No adapters", "%1 adapter, none connected" (one), "%1 adapters, none connected",
    // "%1 connected".
    assert_eq!(summary_text(&[]), "No adapters");
    let down = device("/d/1", "eth0", DeviceState::Disconnected);
    let up = device("/d/2", "eth1", DeviceState::Activated);
    assert_eq!(
        summary_text(std::slice::from_ref(&down)),
        "1 adapter, none connected"
    );
    assert_eq!(
        summary_text(&[down.clone(), down.clone()]),
        "2 adapters, none connected"
    );
    assert_eq!(summary_text(&[down.clone(), up.clone()]), "1 connected");
    assert_eq!(summary_text(&[up.clone(), up]), "2 connected");
}

#[test]
fn the_page_is_one_list() {
    let page = page();
    assert_eq!((page.id, page.category), ("network/wired", "network"));
    let ids: Vec<_> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["network/wired/devices", "network/wired/profiles"]);
    assert!(page.available.is_some());
}

fn profile(path: &str, name: &str, interface: &str, active: bool) -> WiredProfile {
    WiredProfile {
        path: path.to_owned(),
        uuid: format!("uuid-{name}"),
        name: name.to_owned(),
        interface: interface.to_owned(),
        active,
        autoconnect: true,
    }
}

#[test]
fn saved_profiles_are_rows_the_active_one_selected_the_others_tappable_and_each_removable() {
    let rows = profile_rows(&[
        profile("/p/2", "Office", "eth0", true),
        profile("/p/3", "Lab", "", false),
    ]);
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["/p/2", "/p/3"]);
    assert_eq!(rows[0].title, "Office");
    assert_eq!(rows[0].hint, "Active • eth0 • Connects automatically");
    assert_eq!(rows[1].hint, "Any adapter • Connects automatically");
    assert!(rows[0].selected && !rows[0].clickable);
    assert!(!rows[1].selected && rows[1].clickable);
    for row in &rows {
        assert_eq!(
            row.trailing,
            [
                Trail::Toggle {
                    id: "autoconnect",
                    on: true,
                    enabled: true
                },
                Trail::Icon {
                    id: "remove",
                    icon: "delete",
                    name: "Remove configuration",
                    enabled: true
                }
            ]
        );
    }
}

#[test]
fn without_saved_profiles_a_row_says_so() {
    let rows = profile_rows(&[]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "No saved configurations");
    assert!(!rows[0].enabled && rows[0].trailing.is_empty());
}

#[test]
fn a_profile_that_does_not_connect_by_itself_shows_its_switch_off_and_no_hint() {
    let mut manual = profile("/p/4", "Dock", "eth0", false);
    manual.autoconnect = false;
    let rows = profile_rows(&[manual]);
    assert_eq!(rows[0].hint, "eth0");
    assert_eq!(
        rows[0].trailing[0],
        Trail::Toggle {
            id: "autoconnect",
            on: false,
            enabled: true
        }
    );
}
