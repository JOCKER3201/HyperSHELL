// hyper-shell, no QML counterpart: tests of the Network pages' state against a fake NetworkManager on a private bus
// standing in for the system bus (the fixture of docs/api/hypertk-svc-network.md section 6: `eth0` Ethernet activated,
// `wlan0` Wi-Fi activated and able to be an access point, the networks "Home" (saved, connected), "Café ☕" (open),
// "Old" (WEP), "Corp" (802.1X), "New3" (SAE), "Free" (OWE) and a hidden one, the VPN profiles "Work VPN" and "wg0", the
// hotspot profile "Hotspot_1234"). Expected values come from the interface descriptions the fake is written from
// (method and property names, argument types) and the fixture, never from the code under test.
//
// Owner: settings-connectivity.

use std::collections::HashMap;
use std::time::Duration;

use hypertk_dbus::testing::PrivateBus;
use hypertk_dbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::*;
use crate::pages::connectivity::fake_nm::{self as nm, FakeNm};
use crate::pages::connectivity::form::FormValue;
use crate::pages::connectivity::test_support::{
    Answer, FakeUi, event_loop, run_for, run_until, services,
};

struct Rig {
    event_loop: hypertk::core::EventLoop,
    _bus: PrivateBus,
    fake: FakeNm,
    ui: Rc<crate::pages::connectivity::test_support::FakeUi>,
    state: Rc<NetworkState>,
}

impl Rig {
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
    }

    fn calls(&self, member: &str) -> usize {
        self.fake.count(member)
    }
}

/// The state attached to the fake, once NetworkManager's devices are in; `None` (and "skipped") without dbus-daemon.
fn rig(tag: &str) -> Option<Rig> {
    let Some(bus) = PrivateBus::start(&crate::pages::connectivity::test_support::bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return None;
    };
    let fake = FakeNm::start(&bus);
    let event_loop = event_loop();
    let (services, _) = services(tag, &event_loop);
    let ui = FakeUi::new();
    let state = NetworkState::new(services, ui.clone());
    let system = event_loop
        .block_on(bus.connect())
        .expect("the loop")
        .expect("the private bus");
    let nm = NetworkManager::new(&system).expect("the service");
    state.attach(nm, Some(system));
    let rig = Rig {
        event_loop,
        _bus: bus,
        fake,
        ui,
        state,
    };
    rig.wait("NetworkManager's devices", || {
        rig.state.view.with(|view| {
            view.wifi
                .as_ref()
                .is_some_and(|wifi| wifi.networks.len() == 6)
                && view.wired.len() == 1
        })
    });
    Some(rig)
}

impl Rig {
    /// NetworkManager removes a deleted profile from its list and its objects; the fake only forgets the settings.
    fn profile_deleted(&self, n: u32) {
        let mut list = self
            .fake
            .path_list(nm::SETTINGS_PATH, nm::SETTINGS, "Connections");
        list.retain(|path| *path != nm::profile(n));
        self.fake.set_property(
            nm::SETTINGS_PATH,
            nm::SETTINGS,
            "Connections",
            nm::ao(&list),
        );
        self.fake.remove_object(&nm::profile(n));
    }

    /// NetworkManager announces an updated profile; the fake only stores the settings.
    fn profile_updated(&self, n: u32) {
        let settings = self
            .fake
            .profile_settings(&nm::profile(n))
            .expect("the profile");
        self.fake.update_profile(&nm::profile(n), settings);
    }
}

#[test]
fn ssid_ids_are_the_hex_of_the_bytes() {
    assert_eq!(ssid_id("Café ☕".as_bytes()), "436166c3a920e29895");
    assert_eq!(ssid_id(b""), "");
    assert_eq!(ssid_id(&[0, 255, 16]), "00ff10");
}

fn network(name: &str, strength: f64, connected: bool, known: bool) -> WifiNetwork {
    WifiNetwork {
        device: "/d".to_owned(),
        ssid: name.as_bytes().to_vec(),
        name: name.to_owned(),
        access_points: Vec::new(),
        strength,
        security: hypertk_svc_network::WifiSecurity::Wpa2Psk,
        known,
        profiles: Vec::new(),
        connected,
        state_changing: false,
    }
}

#[test]
fn networks_are_listed_connected_first_then_saved_then_by_signal() {
    let sorted = sorted_networks(vec![
        network("weak", 0.2, false, false),
        network("strong", 0.9, false, false),
        network("saved", 0.3, false, true),
        network("here", 0.1, true, true),
        network("", 1.0, false, false),
        network("also-strong", 0.9, false, false),
    ]);
    let names: Vec<_> = sorted.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["here", "saved", "also-strong", "strong", "weak"]);
}

#[test]
fn device_and_vpn_states_have_words() {
    assert_eq!(state_text(DeviceState::Activated), "Connected");
    assert_eq!(state_text(DeviceState::IpConfig), "Connecting");
    assert_eq!(state_text(DeviceState::Unavailable), "Unavailable");
    assert_eq!(state_text(DeviceState::Disconnected), "Not connected");
}

#[test]
fn the_view_is_what_networkmanager_reports() {
    let Some(rig) = rig("net-view") else { return };
    assert_eq!(rig.state.availability.get(), Availability::Available);
    let view = rig.state.view.get();
    assert!(view.manager.wireless_enabled && view.manager.wireless_hardware_enabled);
    let wifi = view.wifi.expect("a Wi-Fi device");
    assert_eq!(
        (wifi.interface.as_str(), wifi.state),
        ("wlan0", DeviceState::Activated)
    );
    assert_eq!(wifi.device, nm::device(2));
    let names: Vec<_> = wifi.networks.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["Home", "Café ☕", "Corp", "Old", "New3", "Free"]);
    assert!(wifi.networks[0].connected && wifi.networks[0].known);
    assert_eq!(wifi.ip4.len(), 1);
    assert_eq!(wifi.gateway, "192.168.1.1");
    assert_eq!(wifi.bitrate, 300_000);
    let wired = &view.wired[0];
    assert_eq!(
        (wired.interface.as_str(), wired.state, wired.speed),
        ("eth0", DeviceState::Activated, Some(1000))
    );
    assert_eq!(wired.profiles, [nm::profile(2)]);
    let vpns: Vec<_> = view
        .vpns
        .iter()
        .map(|p| (p.name.as_str(), p.connection_type.as_str()))
        .collect();
    assert_eq!(vpns, [("Work VPN", "vpn"), ("wg0", "wireguard")]);
    assert!(view.hotspot.supported && !view.hotspot.enabled);
    assert_eq!(view.hotspot.ssid, "Hotspot_1234");
    assert_eq!(
        view.saved.len(),
        1,
        "the hotspot's profile is not a saved network"
    );
    let home = &view.saved[0];
    assert_eq!(
        (home.name.as_str(), home.in_range, home.autoconnect),
        ("Home", true, true)
    );
    assert_eq!(home.path, nm::profile(1));
}

#[test]
fn the_wifi_radio_is_switched_through_the_manager() {
    let Some(rig) = rig("net-radio") else { return };
    rig.state.set_wifi_enabled(false);
    rig.wait("the switch", || {
        !rig.state.view.with(|v| v.manager.wireless_enabled)
    });
    let (interface, name, value): (String, String, OwnedValue) = rig.fake.calls_of("Set")[0].args();
    assert_eq!(
        (interface.as_str(), name.as_str()),
        ("org.freedesktop.NetworkManager", "WirelessEnabled")
    );
    assert!(!bool::try_from(value).unwrap());
}

#[test]
fn scanning_runs_while_asked_and_stops_when_not() {
    let Some(rig) = rig("net-scan") else { return };
    assert!(!rig.state.scanning());
    rig.state.set_scanning(true);
    assert!(rig.state.scanning());
    rig.wait("the scan request", || rig.calls("RequestScan") == 1);
    assert_eq!(rig.fake.calls_of("RequestScan")[0].path, nm::device(2));
    rig.state.set_scanning(true);
    rig.state.set_scanning(false);
    assert!(!rig.state.scanning());
}

fn activation(call: &nm::Recorded) -> (String, String) {
    let (connection, device, _specific): (OwnedObjectPath, OwnedObjectPath, OwnedObjectPath) =
        call.args();
    (connection.to_string(), device.to_string())
}

#[test]
fn an_open_network_connects_without_a_question() {
    let Some(rig) = rig("net-open") else { return };
    rig.state.toggle_network(&ssid_id("Café ☕".as_bytes()));
    rig.wait("the new profile", || {
        rig.calls("AddAndActivateConnection") == 1
    });
    assert!(rig.ui.prompts.borrow().is_empty());
    let (settings, device, _ap): (nm::SettingsMap, OwnedObjectPath, OwnedObjectPath) =
        rig.fake.calls_of("AddAndActivateConnection")[0].args();
    assert_eq!(device.as_str(), nm::device(2));
    assert!(!settings.contains_key("802-11-wireless-security"));
    rig.wait("the end of the request", || {
        rig.state.pending.get().is_empty()
    });
}

#[test]
fn a_secured_network_asks_for_its_password_and_sends_it_to_networkmanager_only() {
    let Some(rig) = rig("net-secured") else {
        return;
    };
    rig.ui.answer(Some(vec![Answer::Secret("correct horse")]));
    rig.state.toggle_network(&ssid_id(b"New3"));
    rig.wait("the new profile", || {
        rig.calls("AddAndActivateConnection") == 1
    });
    let spec = rig.ui.prompts.borrow()[0].clone();
    assert!(spec.title.contains("New3"));
    assert!(spec.fields[0].secret && spec.fields[0].initial.is_empty());
    let (settings, _device, _ap): (nm::SettingsMap, OwnedObjectPath, OwnedObjectPath) =
        rig.fake.calls_of("AddAndActivateConnection")[0].args();
    let security = &settings["802-11-wireless-security"];
    assert_eq!(
        String::try_from(security["key-mgmt"].try_clone().unwrap()).unwrap(),
        "sae"
    );
    assert_eq!(
        String::try_from(security["psk"].try_clone().unwrap()).unwrap(),
        "correct horse"
    );
    assert!(rig.ui.toasts.borrow().is_empty());
}

#[test]
fn cancelling_the_password_dialog_connects_to_nothing() {
    let Some(rig) = rig("net-cancel") else { return };
    rig.ui.answer(None);
    rig.state.toggle_network(&ssid_id(b"Old"));
    rig.wait("the prompt", || !rig.ui.prompts.borrow().is_empty());
    crate::pages::connectivity::test_support::run_for(&rig.event_loop, Duration::from_millis(200));
    assert_eq!(
        rig.calls("AddAndActivateConnection") + rig.calls("ActivateConnection"),
        0
    );
}

#[test]
fn the_connected_network_is_disconnected_by_a_tap() {
    let Some(rig) = rig("net-disconnect") else {
        return;
    };
    rig.state.toggle_network(&ssid_id(b"Home"));
    rig.wait("the disconnect", || {
        rig.calls("Disconnect") + rig.calls("DeactivateConnection") == 1
    });
}

fn saved_wifi_profile(n: u32, ssid: &[u8], key_mgmt: &str) -> nm::SettingsMap {
    nm::settings(vec![
        (
            "connection",
            vec![
                ("id", nm::s(&String::from_utf8_lossy(ssid))),
                ("uuid", nm::s(&nm::uuid(n))),
                ("type", nm::s("802-11-wireless")),
                ("timestamp", nm::v(1_700_000_300u64)),
            ],
        ),
        ("802-11-wireless", vec![("ssid", nm::ay(ssid))]),
        (
            "802-11-wireless-security",
            vec![("key-mgmt", nm::s(key_mgmt))],
        ),
    ])
}

#[test]
fn a_saved_network_whose_secrets_are_missing_asks_again_once_and_retries_with_the_password() {
    let Some(rig) = rig("net-retry") else { return };
    rig.fake
        .add_profile(6, saved_wifi_profile(6, b"New3", "sae"));
    rig.wait("the saved profile", || {
        rig.state.view.with(|v| {
            v.wifi
                .as_ref()
                .is_some_and(|w| w.networks.iter().any(|n| n.name == "New3" && n.known))
        })
    });
    rig.ui.answer(Some(vec![Answer::Secret("new password")]));
    rig.state.toggle_network(&ssid_id(b"New3"));
    rig.wait("the activation of the profile", || {
        rig.calls("ActivateConnection") == 1
    });
    assert_eq!(
        activation(&rig.fake.calls_of("ActivateConnection")[0]).0,
        nm::profile(6)
    );
    assert!(
        rig.ui.prompts.borrow().is_empty(),
        "a saved network is activated without a question"
    );
    // NetworkManager says the activation failed for lack of secrets (NM_DEVICE_STATE_REASON_NO_SECRETS = 7).
    rig.fake.emit(
        &nm::device(2),
        nm::DEVICE,
        "StateChanged",
        &(120u32, 40u32, 7u32),
    );
    rig.wait("the second question", || {
        !rig.ui.prompts.borrow().is_empty()
    });
    assert!(rig.ui.prompts.borrow()[0].text.contains("did not accept"));
    rig.wait("the retry", || rig.calls("ActivateConnection") == 2);
    // The password is written into the profile first.
    assert_eq!(rig.calls("Update"), 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[0].args();
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "new password"
    );
}

#[test]
fn forgetting_deletes_the_profiles_of_the_network() {
    let Some(rig) = rig("net-forget") else { return };
    rig.state.forget_network(b"Home".to_vec());
    rig.wait("the deletion", || rig.calls("Delete") == 1);
    assert_eq!(rig.fake.calls_of("Delete")[0].path, nm::profile(1));
    rig.profile_deleted(1);
    rig.wait("the list", || rig.state.view.with(|v| v.saved.is_empty()));
}

#[test]
fn forgetting_a_saved_network_deletes_every_profile_of_its_name_whatever_device_they_are_bound_to()
{
    let Some(rig) = rig("net-forget-saved") else {
        return;
    };
    // A second profile of "Home", bound to another interface, and one of another network.
    let mut bound = saved_wifi_profile(7, b"Home", "wpa-psk");
    bound
        .get_mut("connection")
        .expect("the connection group")
        .insert("interface-name".to_owned(), nm::s("wlan7"));
    rig.fake.add_profile(7, bound);
    rig.fake
        .add_profile(8, saved_wifi_profile(8, b"Elsewhere", "wpa-psk"));
    rig.wait("the other profiles", || {
        rig.state.view.with(|v| v.saved.len() == 2)
    });
    rig.state.forget_saved(b"Home".to_vec());
    rig.wait("both deletions", || rig.calls("Delete") == 2);
    let mut deleted: Vec<_> = rig
        .fake
        .calls_of("Delete")
        .into_iter()
        .map(|call| call.path)
        .collect();
    deleted.sort();
    assert_eq!(deleted, [nm::profile(1), nm::profile(7)]);
}

#[test]
fn autoconnect_is_written_into_the_profile() {
    let Some(rig) = rig("net-auto") else { return };
    rig.state.set_autoconnect(nm::profile(1), false);
    rig.wait("the update", || rig.calls("Update") == 1);
    let settings = rig
        .fake
        .profile_settings(&nm::profile(1))
        .expect("the profile");
    assert!(!bool::try_from(settings["connection"]["autoconnect"].try_clone().unwrap()).unwrap());
    // The rest of the profile is kept.
    assert_eq!(
        String::try_from(settings["connection"]["id"].try_clone().unwrap()).unwrap(),
        "Home"
    );
    rig.profile_updated(1);
    rig.wait("the view", || {
        rig.state
            .view
            .with(|v| v.saved.first().is_some_and(|s| !s.autoconnect))
    });
}

#[test]
fn a_hidden_network_is_a_new_profile_with_hidden_set_and_is_activated() {
    let Some(rig) = rig("net-hidden") else { return };
    rig.state.connect_hidden(
        "Secret Net".to_owned(),
        WifiSecurity::Wpa2Psk,
        Some(Secret::copy_from("hunter22hunter")),
    );
    rig.wait("the activation", || rig.calls("ActivateConnection") == 1);
    assert_eq!(rig.calls("AddConnection"), 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[0].args();
    assert!(bool::try_from(settings["802-11-wireless"]["hidden"].try_clone().unwrap()).unwrap());
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"Secret Net");
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "hunter22hunter"
    );
    let (profile, device) = activation(&rig.fake.calls_of("ActivateConnection")[0]);
    assert_eq!(device, nm::device(2));
    assert_eq!(profile, nm::profile(101), "the profile the fake made");
    // An open network has no password.
    rig.state
        .connect_hidden("Open Net".to_owned(), WifiSecurity::Open, None);
    rig.wait("the second activation", || {
        rig.calls("ActivateConnection") == 2
    });
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[1].args();
    assert!(!settings.contains_key("802-11-wireless-security"));
}

/// The `AddConnection` call's settings of the `n`th one.
fn added(rig: &Rig, n: usize) -> nm::SettingsMap {
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[n].args();
    settings
}

fn text_of(settings: &nm::SettingsMap, section: &str, key: &str) -> Option<String> {
    settings
        .get(section)?
        .get(key)
        .and_then(|value| value.downcast_ref::<&str>().ok().map(str::to_owned))
}

#[test]
fn a_hidden_network_is_made_with_the_security_the_user_chose() {
    let Some(rig) = rig("net-hidden-security") else {
        return;
    };
    // WPA3 personal: key management `sae` with its password (the old code made every secret network WPA2).
    rig.state.connect_hidden(
        "Sae Net".to_owned(),
        WifiSecurity::Sae,
        Some(Secret::copy_from("correct horse")),
    );
    rig.wait("the first", || rig.calls("ActivateConnection") == 1);
    let settings = added(&rig, 0);
    assert_eq!(
        text_of(&settings, "802-11-wireless-security", "key-mgmt").as_deref(),
        Some("sae")
    );
    assert_eq!(
        text_of(&settings, "802-11-wireless-security", "psk").as_deref(),
        Some("correct horse")
    );
    // WEP: `none` key management with the key in `wep-key0`.
    rig.state.connect_hidden(
        "Wep Net".to_owned(),
        WifiSecurity::StaticWep,
        Some(Secret::copy_from("abcde")),
    );
    rig.wait("the second", || rig.calls("ActivateConnection") == 2);
    let settings = added(&rig, 1);
    assert_eq!(
        text_of(&settings, "802-11-wireless-security", "key-mgmt").as_deref(),
        Some("none")
    );
    assert_eq!(
        text_of(&settings, "802-11-wireless-security", "wep-key0").as_deref(),
        Some("abcde")
    );
    // Enhanced Open: `owe` and no password.
    rig.state
        .connect_hidden("Owe Net".to_owned(), WifiSecurity::Owe, None);
    rig.wait("the third", || rig.calls("ActivateConnection") == 3);
    let settings = added(&rig, 2);
    assert_eq!(
        text_of(&settings, "802-11-wireless-security", "key-mgmt").as_deref(),
        Some("owe")
    );
    assert!(!settings["802-11-wireless-security"].contains_key("psk"));
    for index in 0..3 {
        assert!(
            bool::try_from(
                added(&rig, index)["802-11-wireless"]["hidden"]
                    .try_clone()
                    .unwrap()
            )
            .unwrap(),
            "profile {index} is hidden"
        );
    }
    assert!(rig.ui.toasts.borrow().is_empty());
}

#[test]
fn a_hidden_network_that_needs_a_password_refuses_to_go_without_one() {
    let Some(rig) = rig("net-hidden-nopassword") else {
        return;
    };
    rig.state
        .connect_hidden("Sae Net".to_owned(), WifiSecurity::Sae, None);
    rig.wait("the message", || rig.ui.last_toast().is_some());
    assert!(
        rig.ui
            .last_toast()
            .unwrap()
            .starts_with("Could not connect to the hidden network")
    );
    assert_eq!(rig.calls("AddConnection"), 0, "nothing was saved");
}

#[test]
fn the_wired_page_edits_the_active_profile_and_a_disconnected_device_its_latest() {
    let Some(rig) = rig("net-best-profile") else {
        return;
    };
    // A newer profile of eth0 that is not active.
    let newer = nm::settings(vec![(
        "connection",
        vec![
            ("id", nm::s("Newer")),
            ("uuid", nm::s(&nm::uuid(60))),
            ("type", nm::s("802-3-ethernet")),
            ("timestamp", nm::v(1_800_000_000u64)),
        ],
    )]);
    rig.fake.add_profile(6, newer);
    rig.fake.set_property(
        &nm::device(1),
        nm::DEVICE,
        "AvailableConnections",
        nm::ao(&[nm::profile(2), nm::profile(6)]),
    );
    rig.wait("both profiles", || {
        rig.state
            .view
            .with(|view| view.wired[0].profiles.len() == 2)
    });
    assert_eq!(
        rig.state.view.with(|view| view.wired[0].profile.clone()),
        Some(nm::profile(2)),
        "the active connection's profile, not the newer one"
    );
    // Disconnected: the most recently used.
    rig.fake
        .set_property(&nm::device(1), nm::DEVICE, "ActiveConnection", nm::op("/"));
    rig.wait("no active connection", || {
        rig.state
            .view
            .with(|view| view.wired[0].profile == Some(nm::profile(6)))
    });
}

#[test]
fn a_profile_is_changed_by_reading_editing_and_saving_its_settings() {
    let Some(rig) = rig("net-edit-profile") else {
        return;
    };
    rig.state.edit_profile(nm::profile(2), |settings| {
        crate::pages::connectivity::profile::set_metered(
            settings,
            crate::pages::connectivity::profile::Metered::Yes,
        );
    });
    rig.wait("the update", || rig.calls("Update") == 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[0].args();
    assert_eq!(rig.fake.calls_of("Update")[0].path, nm::profile(2));
    assert_eq!(
        settings["connection"]["metered"].downcast_ref::<i32>().ok(),
        Some(1)
    );
    // What the profile had stays.
    assert_eq!(
        text_of(&settings, "connection", "id").as_deref(),
        Some("Wired connection 1")
    );
    assert!(rig.ui.toasts.borrow().is_empty());
    assert_eq!(
        rig.state.user().as_deref(),
        Some("user"),
        "the headless services' user"
    );
}

#[test]
fn ipv6_name_servers_are_sixteen_bytes_each() {
    let value = |list: Vec<Vec<u8>>| {
        OwnedValue::try_from(Value::from(list)).expect("an array of byte arrays")
    };
    let google = [
        0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88,
    ];
    assert_eq!(
        ipv6_nameservers(value(vec![google.to_vec(), vec![1, 2, 3]])),
        ["2001:4860:4860::8888"],
        "a short entry is not an address"
    );
    assert!(ipv6_nameservers(value(Vec::new())).is_empty());
}

#[test]
fn the_ip_configuration_of_a_device_adds_the_ipv6_address_and_both_name_server_families() {
    let Some(rig) = rig("net-device-config") else {
        return;
    };
    let ip6 = "/org/freedesktop/NetworkManager/IP6Config/1";
    let address: HashMap<String, OwnedValue> = HashMap::from([
        ("address".to_owned(), nm::s("fd00::23")),
        ("prefix".to_owned(), nm::v(64u32)),
    ]);
    let dns6 = vec![vec![0xfdu8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x53]];
    rig.fake.add_object(
        ip6,
        std::collections::BTreeMap::from([(
            "org.freedesktop.NetworkManager.IP6Config".to_owned(),
            nm::props(vec![
                (
                    "AddressData",
                    OwnedValue::try_from(Value::new(vec![address])).unwrap(),
                ),
                (
                    "Nameservers",
                    OwnedValue::try_from(Value::from(dns6)).unwrap(),
                ),
            ]),
        )]),
    );
    rig.fake
        .set_property(&nm::device(2), nm::DEVICE, "Ip6Config", nm::op(ip6));
    let dns4: Vec<HashMap<String, OwnedValue>> = vec![HashMap::from([(
        "address".to_owned(),
        nm::s("192.168.1.53"),
    )])];
    rig.fake.set_property(
        &nm::ip4(1),
        nm::IP4,
        "NameserverData",
        OwnedValue::try_from(Value::new(dns4)).unwrap(),
    );
    let config = rig
        .event_loop
        .block_on(rig.state.device_config(&nm::device(2)))
        .expect("the loop");
    assert_eq!(config.ip6, ["fd00::23/64"]);
    assert_eq!(config.dns, ["192.168.1.53", "fd00::53"]);
}

#[test]
fn a_wired_device_is_switched_by_its_most_recent_profile() {
    let Some(rig) = rig("net-wired") else { return };
    rig.state.set_wired(&nm::device(1), false);
    rig.wait("the disconnect", || rig.calls("Disconnect") == 1);
    assert_eq!(rig.fake.calls_of("Disconnect")[0].path, nm::device(1));
    rig.state.set_wired(&nm::device(1), true);
    rig.wait("the activation", || rig.calls("ActivateConnection") == 1);
    assert_eq!(
        activation(&rig.fake.calls_of("ActivateConnection")[0]),
        (nm::profile(2), nm::device(1))
    );
}

#[test]
fn a_wired_device_without_a_profile_says_so() {
    let Some(rig) = rig("net-wired-none") else {
        return;
    };
    rig.fake.set_property(
        &nm::device(1),
        nm::DEVICE,
        "AvailableConnections",
        nm::ao(&[]),
    );
    rig.wait("the empty list", || {
        rig.state.view.with(|v| v.wired[0].profiles.is_empty())
    });
    rig.state.set_wired(&nm::device(1), true);
    assert!(
        rig.ui
            .last_toast()
            .unwrap()
            .contains("no connection profile")
    );
    assert_eq!(rig.calls("ActivateConnection"), 0);
}

#[test]
fn vpn_profiles_are_switched_by_uuid() {
    let Some(rig) = rig("net-vpn") else { return };
    rig.state.set_vpn(nm::uuid(3), true);
    rig.wait("the activation", || rig.calls("ActivateConnection") == 1);
    assert_eq!(
        rig.fake.calls_of("ActivateConnection")[0]
            .args::<(OwnedObjectPath, OwnedObjectPath, OwnedObjectPath)>()
            .0
            .as_str(),
        nm::profile(3)
    );
    rig.fake.add_active(3, 3, 2, None, true);
    rig.wait("the active VPN", || {
        rig.state.view.with(|v| v.vpns[0].is_active())
    });
    rig.state.set_vpn(nm::uuid(3), false);
    rig.wait("the deactivation", || {
        rig.calls("DeactivateConnection") == 1
    });
}

#[test]
fn the_hotspot_starts_from_its_profile_and_takes_its_password_and_name() {
    let Some(rig) = rig("net-hotspot") else {
        return;
    };
    rig.ui.accept(true);
    rig.state.hotspot_toggle(true);
    rig.wait("the start", || rig.calls("ActivateConnection") == 1);
    assert_eq!(
        activation(&rig.fake.calls_of("ActivateConnection")[0]),
        (nm::profile(5), nm::device(2))
    );
    // A short password is refused before it reaches NetworkManager.
    let refused = rig.state.hotspot_set_password(Secret::copy_from("short"));
    assert!(matches!(refused, Err(StoreError::Invalid(_))));
    assert_eq!(rig.calls("Update"), 0);
    rig.state
        .hotspot_set_password(Secret::copy_from("a-better-password"))
        .expect("valid");
    rig.wait("the update", || rig.calls("Update") == 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[0].args();
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "a-better-password"
    );
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"Hotspot_1234", "the name stays");
}

#[test]
fn starting_the_hotspot_asks_first_while_wifi_is_connected_and_starts_nothing_unless_accepted() {
    let Some(rig) = rig("net-hotspot-ask") else {
        return;
    };
    // The fixture's Wi-Fi device is connected to "Home".
    rig.state.hotspot_toggle(true);
    assert_eq!(rig.ui.confirms.borrow().len(), 1);
    let (title, text) = rig.ui.confirms.borrow()[0].clone();
    assert_eq!(title, "Start hotspot?");
    assert!(text.contains("Wi-Fi from “Home”"), "{text}");
    run_for(&rig.event_loop, Duration::from_millis(300));
    assert_eq!(
        rig.calls("ActivateConnection"),
        0,
        "declined: nothing starts"
    );
    // Stopping never asks.
    rig.state.hotspot_toggle(false);
    assert_eq!(rig.ui.confirms.borrow().len(), 1);
    // Accepted: the hotspot's profile is activated on the Wi-Fi device.
    rig.ui.accept(true);
    rig.state.hotspot_toggle(true);
    rig.wait("the start", || rig.calls("ActivateConnection") == 1);
    assert_eq!(
        activation(&rig.fake.calls_of("ActivateConnection")[0]),
        (nm::profile(5), nm::device(2))
    );
}

#[test]
fn renaming_the_hotspot_keeps_its_saved_password() {
    let Some(rig) = rig("net-hotspot-rename") else {
        return;
    };
    rig.state
        .hotspot_set_name("Renamed".to_owned())
        .expect("valid");
    rig.wait("the update", || rig.calls("Update") == 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[0].args();
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"Renamed");
    // The fixture's saved passphrase, read back through GetSecrets.
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "secretpass"
    );
    assert_eq!(rig.calls("GetSecrets"), 1);
    assert!(matches!(
        rig.state.hotspot_set_name(String::new()),
        Err(StoreError::Invalid(_))
    ));
}

#[test]
fn renaming_a_hotspot_whose_password_networkmanager_does_not_keep_asks_for_it_and_writes_nothing() {
    let Some(rig) = rig("net-hotspot-rename-nosecret") else {
        return;
    };
    rig.fake.set_secrets(
        &nm::profile(5),
        "802-11-wireless-security",
        nm::settings(vec![("802-11-wireless-security", vec![])]),
    );
    rig.state
        .hotspot_set_name("Renamed".to_owned())
        .expect("valid");
    rig.wait("the question", || !rig.ui.toasts.borrow().is_empty());
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("Enter the hotspot's password again to rename it.")
    );
    assert_eq!(rig.calls("Update"), 0, "no profile with an empty password");
}

#[test]
fn the_hotspot_band_is_a_profile_setting() {
    let Some(rig) = rig("net-hotspot-band") else {
        return;
    };
    rig.state.set_hotspot_band("a");
    rig.wait("the update", || rig.calls("Update") == 1);
    let settings = rig
        .fake
        .profile_settings(&nm::profile(5))
        .expect("the profile");
    assert_eq!(
        String::try_from(settings["802-11-wireless"]["band"].try_clone().unwrap()).unwrap(),
        "a"
    );
    rig.profile_updated(5);
    rig.wait("the view", || {
        rig.state.view.with(|v| v.hotspot_band == "a")
    });
    rig.state.set_hotspot_band("");
    rig.wait("the second update", || rig.calls("Update") == 2);
    // The fake records a call a moment before it stores the settings.
    rig.wait("automatic removes the key", || {
        rig.fake
            .profile_settings(&nm::profile(5))
            .is_some_and(|settings| !settings["802-11-wireless"].contains_key("band"))
    });
}

#[test]
fn a_hotspot_without_a_profile_is_made_from_the_typed_name_and_password() {
    let Some(rig) = rig("net-hotspot-new") else {
        return;
    };
    let nm_service = rig.state.manager().expect("the service");
    let hotspot_profile = nm::profile(5);
    rig.state.run("delete the profile", async move {
        nm_service.delete_connection(&hotspot_profile).await
    });
    rig.wait("the Delete call", || rig.calls("Delete") == 1);
    rig.profile_deleted(5);
    rig.wait("the deletion", || {
        rig.state.view.with(|v| v.hotspot.profile.is_none())
    });
    // Nothing typed: the switch says what is missing and starts nothing.
    rig.state.hotspot_toggle(true);
    rig.wait("the message", || !rig.ui.toasts.borrow().is_empty());
    assert!(rig.ui.last_toast().unwrap().contains("network name"));
    assert_eq!(rig.calls("ActivateConnection"), 0);
    // The name alone is kept; the password completes the pair and makes the profile.
    rig.state
        .hotspot_set_name("My Spot".to_owned())
        .expect("valid");
    assert_eq!(rig.calls("AddConnection"), 0);
    rig.state
        .hotspot_set_password(Secret::copy_from("password123"))
        .expect("valid");
    rig.wait("the profile", || rig.calls("AddConnection") == 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[0].args();
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"My Spot");
    assert_eq!(
        String::try_from(settings["802-11-wireless"]["mode"].try_clone().unwrap()).unwrap(),
        "ap"
    );
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "password123"
    );
}

#[test]
fn the_ip_configuration_the_model_leaves_out_is_read_from_the_manager() {
    let Some(rig) = rig("net-config") else { return };
    let dns: HashMap<String, OwnedValue> =
        HashMap::from([("address".to_owned(), nm::s("192.168.1.53"))]);
    rig.fake.set_property(
        &nm::ip4(1),
        nm::IP4,
        "NameserverData",
        OwnedValue::try_from(Value::new(vec![dns])).unwrap(),
    );
    let six: HashMap<String, OwnedValue> = HashMap::from([
        ("address".to_owned(), nm::s("fd00::2")),
        ("prefix".to_owned(), nm::v(64u32)),
    ]);
    let ip6 = format!("{}/IP6Config/1", nm::NM);
    rig.fake.add_object(
        &ip6,
        std::collections::BTreeMap::from([(
            "org.freedesktop.NetworkManager.IP6Config".to_owned(),
            nm::props(vec![(
                "AddressData",
                OwnedValue::try_from(Value::new(vec![six])).unwrap(),
            )]),
        )]),
    );
    rig.fake
        .set_property(&nm::device(2), nm::DEVICE, "Ip6Config", nm::op(&ip6));
    let config = rig
        .event_loop
        .block_on(rig.state.device_config(&nm::device(2)))
        .expect("the loop");
    assert_eq!(config.dns, ["192.168.1.53"]);
    assert_eq!(config.ip6, ["fd00::2/64"]);
    // A device without configuration objects has none.
    let none = rig
        .event_loop
        .block_on(rig.state.device_config(&nm::device(1)))
        .expect("the loop");
    assert_eq!(none, DeviceConfig::default());
}

#[test]
fn networkmanager_leaving_makes_the_pages_unavailable() {
    let Some(rig) = rig("net-leave") else { return };
    rig.fake.release_name();
    rig.wait("the unavailable state", || {
        rig.state.availability.get() == Availability::Unavailable(NO_NETWORK_MANAGER.to_owned())
    });
    assert!(rig.state.view.get().wifi.is_none());
}

#[test]
fn a_failed_request_ends_in_a_message_not_a_panic() {
    let Some(rig) = rig("net-fail") else { return };
    rig.state.set_vpn("no-such-uuid".to_owned(), true);
    rig.wait("the message", || !rig.ui.toasts.borrow().is_empty());
    assert!(
        rig.ui
            .last_toast()
            .unwrap()
            .starts_with("Could not connect the VPN")
    );
}

// ---- profiles: VPN delete and import, enterprise Wi-Fi, saved wired profiles ------------------------------------------

/// The fixture's profiles hold only what the fake was given; a second Ethernet profile bound to `eth0`.
fn lab_profile() -> nm::SettingsMap {
    nm::settings(vec![(
        "connection",
        vec![
            ("id", nm::s("Lab")),
            ("uuid", nm::s(&nm::uuid(6))),
            ("type", nm::s("802-3-ethernet")),
            ("interface-name", nm::s("eth0")),
        ],
    )])
}

/// A WireGuard file with the example keys of the WireGuard quick start, written under the target directory.
fn wireguard_file(name: &str) -> String {
    let dir = crate::testing::tmp_dir("wg-import");
    let path = dir.join(name);
    std::fs::write(
        &path,
        "[Interface]\nPrivateKey = YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=\nAddress = 10.0.0.2/32\n\
         [Peer]\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 0.0.0.0/0\n\
         Endpoint = vpn.example.org:51820\n",
    )
    .expect("the file");
    path.display().to_string()
}

#[test]
fn a_vpn_profile_is_deleted_by_uuid_and_leaves_the_list() {
    let Some(rig) = rig("net-vpn-delete") else {
        return;
    };
    rig.state.delete_vpn(&nm::uuid(3));
    rig.wait("the deletion", || rig.calls("Delete") == 1);
    assert_eq!(rig.fake.calls_of("Delete")[0].path, nm::profile(3));
    rig.profile_deleted(3);
    rig.wait("the list", || {
        rig.state
            .view
            .with(|v| v.vpns.iter().map(|p| p.name.as_str()).eq(["wg0"]))
    });
    // An unknown uuid asks NetworkManager for nothing.
    rig.state.delete_vpn("no-such-uuid");
    run_for(&rig.event_loop, Duration::from_millis(200));
    assert_eq!(rig.calls("Delete"), 1);
    assert!(rig.ui.toasts.borrow().is_empty());
}

#[test]
fn a_wireguard_file_is_imported_as_a_profile_that_is_not_switched_on() {
    let Some(rig) = rig("net-wg-import") else {
        return;
    };
    let file = wireguard_file("office.conf");
    // The name defaults to the file's name without its extension.
    rig.state.import_wireguard(file.clone(), String::new());
    rig.wait("the new profile", || rig.calls("AddConnection") == 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[0].args();
    let text = |setting: &str, key: &str| {
        String::try_from(settings[setting][key].try_clone().unwrap()).unwrap()
    };
    assert_eq!(text("connection", "type"), "wireguard");
    assert_eq!(text("connection", "id"), "office");
    assert_eq!(text("connection", "interface-name"), "office");
    assert!(!bool::try_from(settings["connection"]["autoconnect"].try_clone().unwrap()).unwrap());
    assert_eq!(
        text("wireguard", "private-key"),
        "YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk="
    );
    rig.wait("the message", || !rig.ui.toasts.borrow().is_empty());
    assert!(
        rig.ui
            .last_toast()
            .unwrap()
            .starts_with("Imported “office”")
    );
    // Nothing was switched on.
    assert_eq!(rig.calls("ActivateConnection"), 0);
    // A name the user typed wins.
    rig.state.import_wireguard(file, "wg-work".to_owned());
    rig.wait("the second profile", || rig.calls("AddConnection") == 2);
    let (second,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[1].args();
    assert_eq!(
        String::try_from(second["connection"]["id"].try_clone().unwrap()).unwrap(),
        "wg-work"
    );
}

#[test]
fn an_import_that_cannot_work_says_why_and_adds_nothing() {
    let Some(rig) = rig("net-wg-fail") else {
        return;
    };
    let toasts = || rig.ui.toasts.borrow().len();
    rig.state.import_wireguard(String::new(), String::new());
    rig.wait("the first message", || toasts() == 1);
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("Could not import the VPN: Enter the path of the configuration file.")
    );
    rig.state
        .import_wireguard("/nonexistent/wg9.conf".to_owned(), String::new());
    rig.wait("the second message", || toasts() == 2);
    assert!(
        rig.ui
            .last_toast()
            .unwrap()
            .contains("/nonexistent/wg9.conf")
    );
    // Not a WireGuard file.
    let dir = crate::testing::tmp_dir("wg-bad");
    let bad = dir.join("bad.conf");
    std::fs::write(&bad, "hello\n").unwrap();
    rig.state
        .import_wireguard(bad.display().to_string(), String::new());
    rig.wait("the third message", || toasts() == 3);
    assert!(rig.ui.last_toast().unwrap().contains("not a setting"));
    // The fixture has a tunnel called wg0 already.
    let same = wireguard_file("wg0.conf");
    rig.state.import_wireguard(same, String::new());
    rig.wait("the fourth message", || toasts() == 4);
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("Could not import the VPN: A VPN named “wg0” exists already.")
    );
    assert_eq!(rig.calls("AddConnection"), 0);
}

/// The answers of the enterprise form for PEAP with MSCHAPv2.
fn peap_answers() -> Vec<Answer> {
    vec![
        Answer::Choice(0),
        Answer::Choice(0),
        Answer::Choice(0),
        Answer::Text("alice@corp.example"),
        Answer::Text(""),
        Answer::Secret("s3cret"),
        Answer::Text(""),
        Answer::Text(""),
        Answer::Text(""),
        Answer::Text(""),
        Answer::Secret(""),
    ]
}

#[test]
fn an_enterprise_network_without_a_profile_asks_for_its_802_1x_settings_and_connects() {
    let Some(rig) = rig("net-eap") else { return };
    rig.ui.answer(Some(peap_answers()));
    rig.state.toggle_network(&ssid_id(b"Corp"));
    rig.wait("the activation", || rig.calls("ActivateConnection") == 1);
    assert!(rig.ui.toasts.borrow().is_empty(), "no refusal any more");
    assert_eq!(rig.ui.forms.borrow()[0].title, "Connect to Corp");
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[0].args();
    let text = |setting: &str, key: &str| {
        String::try_from(settings[setting][key].try_clone().unwrap()).unwrap()
    };
    assert_eq!(text("connection", "type"), "802-11-wireless");
    assert_eq!(text("802-11-wireless-security", "key-mgmt"), "wpa-eap");
    assert_eq!(text("802-1x", "identity"), "alice@corp.example");
    assert_eq!(text("802-1x", "password"), "s3cret");
    assert_eq!(text("802-1x", "phase2-auth"), "mschapv2");
    let eap = Vec::<String>::try_from(settings["802-1x"]["eap"].try_clone().unwrap()).unwrap();
    assert_eq!(eap, ["peap"]);
    assert!(bool::try_from(settings["802-1x"]["system-ca-certs"].try_clone().unwrap()).unwrap());
    let (profile, device) = activation(&rig.fake.calls_of("ActivateConnection")[0]);
    assert_eq!(
        (profile.as_str(), device.as_str()),
        (nm::profile(101).as_str(), nm::device(2).as_str())
    );
    rig.wait("the end of the request", || {
        rig.state.pending.get().is_empty()
    });
}

#[test]
fn cancelling_or_botching_the_enterprise_form_connects_nothing() {
    let Some(rig) = rig("net-eap-cancel") else {
        return;
    };
    rig.ui.answer(None);
    rig.state.toggle_network(&ssid_id(b"Corp"));
    run_for(&rig.event_loop, Duration::from_millis(300));
    assert_eq!(rig.calls("AddConnection"), 0);
    assert!(rig.ui.toasts.borrow().is_empty());
    // No identity: the form's own sentence, nothing sent.
    let mut missing = peap_answers();
    missing[3] = Answer::Text("");
    rig.ui.answer(Some(missing));
    rig.state.toggle_network(&ssid_id(b"Corp"));
    rig.wait("the message", || !rig.ui.toasts.borrow().is_empty());
    assert_eq!(rig.ui.last_toast().as_deref(), Some("Enter your identity."));
    assert_eq!(rig.calls("AddConnection"), 0);
    assert_eq!(rig.calls("ActivateConnection"), 0);
}

#[test]
fn a_hidden_enterprise_network_is_a_new_hidden_profile_with_802_1x() {
    let Some(rig) = rig("net-eap-hidden") else {
        return;
    };
    let answers = crate::pages::connectivity::enterprise::enterprise_request(
        b"Secret Corp".to_vec(),
        false,
        vec![
            FormValue::Choice(1),
            FormValue::Choice(0),
            FormValue::Choice(1),
            FormValue::Text("bob".to_owned()),
            FormValue::Text(String::new()),
            FormValue::Secret(Secret::copy_from("pw")),
            FormValue::Text(String::new()),
            FormValue::Text(String::new()),
            FormValue::Text(String::new()),
            FormValue::Text(String::new()),
            FormValue::Secret(Secret::empty()),
        ],
    )
    .expect("a complete request");
    rig.state.connect_hidden_enterprise(answers);
    rig.wait("the activation", || rig.calls("ActivateConnection") == 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("AddConnection")[0].args();
    assert!(bool::try_from(settings["802-11-wireless"]["hidden"].try_clone().unwrap()).unwrap());
    let eap = Vec::<String>::try_from(settings["802-1x"]["eap"].try_clone().unwrap()).unwrap();
    assert_eq!(eap, ["ttls"]);
    assert_eq!(
        String::try_from(settings["802-1x"]["phase2-auth"].try_clone().unwrap()).unwrap(),
        "mschapv2",
        "TTLS's second inner method"
    );
}

#[test]
fn the_view_lists_the_saved_wired_profiles_and_the_devices_driver() {
    let Some(rig) = rig("net-wired-profiles") else {
        return;
    };
    let view = rig.state.view.get();
    assert_eq!(view.wired[0].driver, "e1000e");
    let names: Vec<_> = view
        .wired_profiles
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["Wired connection 1"]);
    assert!(
        view.wired_profiles[0].active,
        "the fixture's active connection uses it"
    );
    rig.fake.add_profile(6, lab_profile());
    rig.wait("the second profile", || {
        rig.state.view.with(|v| v.wired_profiles.len() == 2)
    });
    let view = rig.state.view.get();
    let names: Vec<_> = view
        .wired_profiles
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["Lab", "Wired connection 1"],
        "by name; the Wi-Fi and VPN profiles are not listed"
    );
    assert_eq!(view.wired_profiles[0].interface, "eth0");
    assert!(!view.wired_profiles[0].active);
}

#[test]
fn a_saved_wired_profile_is_activated_on_its_device_and_can_be_removed() {
    let Some(rig) = rig("net-wired-switch") else {
        return;
    };
    rig.fake.add_profile(6, lab_profile());
    rig.wait("the second profile", || {
        rig.state.view.with(|v| v.wired_profiles.len() == 2)
    });
    rig.state.activate_wired_profile(&nm::profile(6));
    rig.wait("the activation", || rig.calls("ActivateConnection") == 1);
    assert_eq!(
        activation(&rig.fake.calls_of("ActivateConnection")[0]),
        (nm::profile(6), nm::device(1)),
        "the profile bound to eth0 goes to eth0"
    );
    rig.state
        .delete_profile(nm::profile(6), "remove the configuration");
    rig.wait("the deletion", || rig.calls("Delete") == 1);
    assert_eq!(rig.fake.calls_of("Delete")[0].path, nm::profile(6));
    rig.profile_deleted(6);
    rig.wait("the list", || {
        rig.state.view.with(|v| v.wired_profiles.len() == 1)
    });
}

// ---- the hotspot's channel, its open mode and its join code -------------------------------------------------------

#[test]
fn a_channel_belongs_to_a_band_and_is_saved_in_the_hotspot_profile() {
    let Some(rig) = rig("net-hotspot-channel") else {
        return;
    };
    // No band yet: a channel is refused with the reason, and NetworkManager hears of nothing.
    let error = rig.state.set_hotspot_channel(6).unwrap_err();
    assert!(error.to_string().contains("Choose a band first"), "{error}");
    assert_eq!(rig.calls("Update"), 0);
    rig.state.set_hotspot_band("bg");
    rig.wait("the band", || rig.calls("Update") == 1);
    rig.profile_updated(5);
    rig.wait("the view", || {
        rig.state.view.with(|v| v.hotspot_band == "bg")
    });
    // A 5 GHz channel on the 2.4 GHz band is refused; a 2.4 GHz one is saved as `channel` (`u`).
    let error = rig.state.set_hotspot_channel(40).unwrap_err();
    assert!(
        error.to_string().contains("not on the 2.4 GHz band"),
        "{error}"
    );
    rig.state
        .set_hotspot_channel(6)
        .expect("channel 6 is on 2.4 GHz");
    rig.wait("the channel", || rig.calls("Update") == 2);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[1].args();
    assert_eq!(
        u32::try_from(settings["802-11-wireless"]["channel"].try_clone().unwrap()).unwrap(),
        6
    );
    assert_eq!(
        text_of(&settings, "802-11-wireless", "band").as_deref(),
        Some("bg")
    );
    rig.profile_updated(5);
    rig.wait("the view", || {
        rig.state.view.with(|v| v.hotspot_channel == 6)
    });
    // Another band takes a channel that is not on it along: NetworkManager refuses a channel without its band.
    rig.state.set_hotspot_band("a");
    rig.wait("the new band", || rig.calls("Update") == 3);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[2].args();
    assert_eq!(
        text_of(&settings, "802-11-wireless", "band").as_deref(),
        Some("a")
    );
    assert!(!settings["802-11-wireless"].contains_key("channel"));
    // Automatic (0) removes the channel too.
    rig.profile_updated(5);
    rig.wait("the 5 GHz band", || {
        rig.state.view.with(|v| v.hotspot_band == "a")
    });
    rig.state.set_hotspot_channel(44).expect("44 is on 5 GHz");
    rig.wait("channel 44", || rig.calls("Update") == 4);
    rig.profile_updated(5);
    rig.state.set_hotspot_channel(0).expect("automatic");
    rig.wait("automatic", || rig.calls("Update") == 5);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[4].args();
    assert!(!settings["802-11-wireless"].contains_key("channel"));
    assert!(
        channel_fits("a", 36)
            && channel_fits("bg", 14)
            && !channel_fits("bg", 36)
            && !channel_fits("", 1)
    );
}

#[test]
fn an_open_hotspot_has_no_security_setting_keeps_its_name_changes_and_can_be_protected_again() {
    let Some(rig) = rig("net-hotspot-open") else {
        return;
    };
    assert!(
        !rig.state.view.with(|v| v.hotspot_open),
        "the fixture's hotspot has a password"
    );
    rig.state.set_hotspot_open(true);
    rig.wait("the update", || rig.calls("Update") == 1);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[0].args();
    assert!(
        !settings.contains_key("802-11-wireless-security"),
        "{settings:?}"
    );
    assert_eq!(
        text_of(&settings, "connection", "id").as_deref(),
        Some("Hotspot")
    );
    rig.profile_updated(5);
    rig.wait("the view", || rig.state.view.with(|v| v.hotspot_open));
    // Renaming an open network needs no password: the name alone changes.
    rig.state.hotspot_set_name("Cafe Guest".to_owned()).unwrap();
    rig.wait("the rename", || rig.calls("Update") == 2);
    let (renamed,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[1].args();
    let ssid: Vec<u8> = renamed["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"Cafe Guest");
    assert!(!renamed.contains_key("802-11-wireless-security"));
    assert!(rig.ui.toasts.borrow().is_empty());
    rig.profile_updated(5);
    // Protecting it again asks for a password and saves it with the name.
    rig.ui.answer(Some(vec![Answer::Secret("long-enough-pw")]));
    rig.state.set_hotspot_open(false);
    rig.wait("the password", || rig.calls("Update") == 3);
    let (protected,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[2].args();
    assert_eq!(
        text_of(&protected, "802-11-wireless-security", "key-mgmt").as_deref(),
        Some("wpa-psk")
    );
    assert_eq!(
        text_of(&protected, "802-11-wireless-security", "psk").as_deref(),
        Some("long-enough-pw")
    );
    assert_eq!(rig.ui.prompts.borrow()[0].title, "Protect the hotspot");
    // A password that is too short is refused with the sentence, not sent.
    rig.profile_updated(5);
    rig.ui.answer(Some(vec![Answer::Secret("short")]));
    rig.state.set_hotspot_open(false);
    rig.wait("the message", || !rig.ui.toasts.borrow().is_empty());
    assert_eq!(rig.calls("Update"), 3);
}

#[test]
fn the_join_codes_hold_the_stored_passwords_in_the_wifi_format() {
    let Some(rig) = rig("net-join-code") else {
        return;
    };
    // The hotspot: its name and the password NetworkManager keeps (the fixture's).
    let hotspot = rig
        .event_loop
        .block_on(rig.state.hotspot_join_code())
        .expect("the loop")
        .expect("no error")
        .expect("a profile");
    assert_eq!(hotspot.0, "Hotspot_1234");
    assert_eq!(hotspot.1, "WIFI:T:WPA;S:Hotspot_1234;P:secretpass;;");
    // A profile that holds no password says so; an unknown one has no code.
    let missing = rig
        .event_loop
        .block_on(rig.state.saved_join_code(&nm::profile(1)))
        .expect("the loop");
    assert_eq!(
        missing,
        Err("NetworkManager does not keep this network's password.".to_owned())
    );
    let none = rig
        .event_loop
        .block_on(rig.state.saved_join_code("/no/such/profile"))
        .expect("the loop");
    assert_eq!(none, Ok(None));
    // A saved network: the profile's key management says how it is secured, the secrets give the password.
    rig.fake.set_secrets(
        &nm::profile(1),
        "802-11-wireless-security",
        nm::settings(vec![(
            "802-11-wireless-security",
            vec![("psk", nm::s("home;pass"))],
        )]),
    );
    let home = rig
        .event_loop
        .block_on(rig.state.saved_join_code(&nm::profile(1)))
        .expect("the loop")
        .expect("no error");
    assert_eq!(home.as_deref(), Some(r"WIFI:T:WPA;S:Home;P:home\;pass;;"));
    // An open hotspot has an open code.
    rig.state.set_hotspot_open(true);
    rig.wait("the update", || rig.calls("Update") == 1);
    rig.profile_updated(5);
    rig.wait("the view", || rig.state.view.with(|v| v.hotspot_open));
    let open = rig
        .event_loop
        .block_on(rig.state.hotspot_join_code())
        .expect("the loop")
        .expect("no error")
        .expect("a profile");
    assert_eq!(open.1, "WIFI:T:nopass;S:Hotspot_1234;;");
}

#[test]
fn a_password_right_after_a_rename_keeps_the_new_name() {
    let Some(rig) = rig("net-hotspot-rename-password") else {
        return;
    };
    // NetworkManager has not announced the rename when the password comes (the fake never does).
    rig.state.hotspot_set_name("Fresh Name".to_owned()).unwrap();
    rig.wait("the rename", || rig.calls("Update") == 1);
    rig.state
        .hotspot_set_password(Secret::copy_from("another-password"))
        .unwrap();
    rig.wait("the password", || rig.calls("Update") == 2);
    let (settings,): (nm::SettingsMap,) = rig.fake.calls_of("Update")[1].args();
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        ssid, b"Fresh Name",
        "the second write did not undo the first"
    );
    assert_eq!(
        text_of(&settings, "802-11-wireless-security", "psk").as_deref(),
        Some("another-password")
    );
}

// ---- the primary connection and the connection preference ---------------------------------------------------------

fn wired_ranking_of(rig: &Rig, n: u32) -> Option<crate::pages::connectivity::status::Ranking> {
    let settings = rig.fake.profile_settings(&nm::profile(n))?;
    crate::pages::connectivity::status::Ranking::of(&ConnectionSettings::from_map(settings))
}

#[test]
fn the_view_names_the_primary_connection_and_the_kinds_of_adapter() {
    let Some(rig) = rig("net-primary") else {
        return;
    };
    let view = rig.state.view.get();
    // The fixture: the cable is the primary connection (`PrimaryConnection` is the second active connection).
    assert_eq!(view.primary_type, "802-3-ethernet");
    assert_eq!(view.primary_name, "Wired connection 1");
    assert_eq!(
        view.manager.connectivity,
        hypertk_svc_network::Connectivity::Full
    );
    assert!(view.kinds.ethernet && view.kinds.wifi && !view.kinds.cellular);
    assert_eq!(
        view.preference,
        crate::pages::connectivity::status::Preference::Auto
    );
    // Nothing primary: the status says disconnected.
    rig.fake
        .set_property(nm::NM, nm::MANAGER, "PrimaryConnection", nm::op("/"));
    rig.fake
        .set_property(nm::NM, nm::MANAGER, "PrimaryConnectionType", nm::s(""));
    rig.wait("no primary connection", || {
        rig.state
            .view
            .with(|v| v.primary_name.is_empty() && v.primary_type.is_empty())
    });
}

#[test]
fn preferring_wifi_ranks_the_profiles_by_kind_and_reapplies_the_devices_that_are_up() {
    use crate::pages::connectivity::status::{Kind, Preference, Ranking};
    let Some(rig) = rig("net-prefer") else { return };
    rig.state.set_preference(Preference::Wifi);
    // The Wi-Fi profile (1) and the cable's (2) are written; the VPNs (3, 4) and the hotspot (5) are not.
    rig.wait("the two updates", || rig.calls("Update") == 2);
    let updated: Vec<String> = rig
        .fake
        .calls_of("Update")
        .iter()
        .map(|call| call.path.clone())
        .collect();
    assert!(
        updated.contains(&nm::profile(1)) && updated.contains(&nm::profile(2)),
        "{updated:?}"
    );
    let wifi = wired_ranking_of(&rig, 1).expect("a Wi-Fi profile");
    assert_eq!(
        wifi,
        Ranking {
            kind: Kind::Wifi,
            priority: 100,
            metric4: 100,
            metric6: 100
        }
    );
    let cable = wired_ranking_of(&rig, 2).expect("the cable's profile");
    assert_eq!(
        cable,
        Ranking {
            kind: Kind::Ethernet,
            priority: 10,
            metric4: 300,
            metric6: 300
        }
    );
    let vpn = rig.fake.profile_settings(&nm::profile(3)).unwrap();
    assert!(!vpn["connection"].contains_key("autoconnect-priority"));
    let hotspot = rig.fake.profile_settings(&nm::profile(5)).unwrap();
    assert!(!hotspot["connection"].contains_key("autoconnect-priority"));
    // NetworkManager announces the updated profiles: the view follows with the preference.
    rig.profile_updated(1);
    rig.profile_updated(2);
    rig.wait("the preference", || {
        rig.state.view.with(|v| v.preference == Preference::Wifi)
    });
    // Auto takes the ranking away again.
    rig.state.set_preference(Preference::Auto);
    rig.wait("the other two updates", || rig.calls("Update") == 4);
    assert_eq!(
        wired_ranking_of(&rig, 1).map(|r| (r.priority, r.metric4, r.metric6)),
        Some((0, -1, -1))
    );
    assert!(
        rig.ui.toasts.borrow().is_empty(),
        "{:?}",
        rig.ui.toasts.borrow()
    );
}

#[test]
fn a_kind_without_an_adapter_cannot_be_preferred() {
    use crate::pages::connectivity::status::Preference;
    let Some(rig) = rig("net-prefer-cellular") else {
        return;
    };
    rig.state.set_preference(Preference::Cellular);
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("This device has no mobile broadband modem.")
    );
    run_for(&rig.event_loop, Duration::from_millis(200));
    assert_eq!(rig.calls("Update"), 0, "no profile was touched");
}
