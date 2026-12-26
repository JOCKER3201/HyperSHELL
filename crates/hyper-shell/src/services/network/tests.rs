// hyper-shell, no QML counterpart: the tests of the Network adapter: headless requests, and against the fake
// NetworkManager (HyperTK's test fake with docs/api/hypertk-svc-network.md section 6's fixture, on a private bus standing
// in for the system bus). Expected values from that fixture and the interface descriptions: devices D1 `eth0`
// (Ethernet, activated) and D2 `wlan0` (Wi-Fi, activated, AP capable); D2's access points grouped by SSID ("Home" twice:
// the strongest is 80; "Café ☕" open; "Old" WEP; "Corp" 802.1X; "New3" SAE; "Free" OWE; the hidden one left out); the
// saved profile S1 for "Home"; `WirelessEnabled` true.

use std::time::Duration;

use super::*;
use crate::core::nm_connections::test_support::{event_loop, run_until};
use crate::services::fakes::nm::{self, FakeNm};
use crate::services::fakes::private_bus;

#[test]
fn network_ids_are_the_ssid_bytes_in_hex() {
    assert_eq!(ssid_id("Café ☕".as_bytes()), "436166c3a920e29895");
    assert_eq!(ssid_of("436166c3a920e29895").unwrap(), "Café ☕".as_bytes());
    assert_eq!(ssid_of("abc"), None);
    assert_eq!(ssid_of("zz"), None);
}

#[test]
fn a_headless_adapter_records_its_requests() {
    let network = Network::headless();
    assert!(network.settled.get());
    assert!(network.service().is_none());
    network.set_wifi_enabled(false);
    network.set_scanner_enabled("/d/2", true);
    network.connect_network("/d/2", "486f6d65");
    network.connect_network_with_psk("/d/2", "4e657733", Secret::copy_from("correct horse"));
    network.disconnect_network("/d/2", "486f6d65");
    let recorded = network.recorded();
    assert_eq!(
        recorded,
        [
            "wifi-enabled false",
            "scanner /d/2 true",
            "connect /d/2 486f6d65",
            "connect-psk /d/2 4e657733",
            "disconnect /d/2 486f6d65"
        ]
    );
    assert!(!recorded.iter().any(|line| line.contains("correct horse")));
}

#[test]
fn security_types_map_as_the_qml_reads_them() {
    use hypertk_svc_network::WifiSecurity as Service;
    assert_eq!(
        WifiSecurity::from_service(Service::Open),
        WifiSecurity::Open
    );
    assert_eq!(WifiSecurity::from_service(Service::Owe), WifiSecurity::Owe);
    assert_eq!(
        WifiSecurity::from_service(Service::StaticWep),
        WifiSecurity::Wep
    );
    assert_eq!(
        WifiSecurity::from_service(Service::Sae),
        WifiSecurity::Wpa3Sae
    );
    for enterprise in [
        Service::Wpa2Eap,
        Service::WpaEap,
        Service::Wpa3SuiteB192,
        Service::DynamicWep,
        Service::Leap,
    ] {
        assert_eq!(
            WifiSecurity::from_service(enterprise),
            WifiSecurity::Enterprise
        );
    }
}

/// The adapter bound to the fake on `bus`, once NetworkManager's devices are in.
pub(crate) fn bound(
    event_loop: &hypertk::core::EventLoop,
    bus: &hypertk_dbus::testing::PrivateBus,
) -> Rc<Network> {
    let network = Network::with_backend(Backend::Pending);
    let system = event_loop
        .block_on(bus.connect())
        .expect("the loop")
        .expect("the private bus");
    let service = NetworkManager::new(&system).expect("the service");
    Network::bind(&network, service);
    run_until(
        event_loop,
        Duration::from_secs(20),
        "NetworkManager's devices",
        || {
            network.devices.get().len() == 2
                && network
                    .wifi_device()
                    .is_some_and(|device| device.networks.len() == 6)
        },
    );
    network
}

#[test]
fn devices_networks_and_requests_against_networkmanager() {
    let Some(bus) = private_bus("network") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = FakeNm::start(&bus);
    let event_loop = event_loop();
    let network = bound(&event_loop, &bus);
    assert!(network.available.get() && network.settled.get());
    assert!(network.wifi_enabled.get());
    assert!(network.wifi_present.get());
    assert!(network.wired_connected.get());
    assert_eq!(network.wifi_strength.get(), Some(0.8));
    let devices = network.devices.get();
    assert_eq!(
        (
            devices[0].interface.as_str(),
            devices[0].kind,
            devices[0].connected
        ),
        ("eth0", DeviceType::Wired, true)
    );
    let wifi = network.wifi_device().unwrap();
    assert_eq!(wifi.id, nm::device(2));
    assert_eq!(wifi.interface, "wlan0");
    assert!(wifi.ap_capable && wifi.connected && !wifi.scanner_enabled);
    let names: Vec<&str> = wifi
        .networks
        .iter()
        .map(|network| network.name.as_str())
        .collect();
    assert_eq!(names, ["Home", "Café ☕", "Old", "Corp", "New3", "Free"]);
    let home = &wifi.networks[0];
    assert_eq!(home.id, ssid_id(b"Home"));
    assert!(home.connected && home.known && !home.state_changing);
    assert_eq!(home.signal_strength, 0.8);
    assert_eq!(home.security, WifiSecurity::Wpa2Psk);
    let securities: Vec<WifiSecurity> = wifi
        .networks
        .iter()
        .map(|network| network.security)
        .collect();
    assert_eq!(
        securities,
        [
            WifiSecurity::Wpa2Psk,
            WifiSecurity::Open,
            WifiSecurity::Wep,
            WifiSecurity::Enterprise,
            WifiSecurity::Wpa3Sae,
            WifiSecurity::Owe
        ]
    );
    assert!(!wifi.networks[1].known && !wifi.networks[1].connected);
    assert_eq!(network.wifi_network().unwrap().name, "Home");
    assert_eq!(network.wired_device().unwrap().interface, "eth0");
    // Scanning while enabled: RequestScan at once.
    network.set_scanner_enabled(&wifi.id, true);
    assert!(network.wifi_device().unwrap().scanner_enabled);
    run_until(&event_loop, Duration::from_secs(10), "the scan", || {
        fake.count("RequestScan") >= 1
    });
    network.set_scanner_enabled(&wifi.id, false);
    assert!(!network.wifi_device().unwrap().scanner_enabled);
    // Wi-Fi off writes WirelessEnabled.
    network.set_wifi_enabled(false);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "WirelessEnabled",
        || !network.wifi_enabled.get(),
    );
    let set = fake.calls_of("Set");
    let (interface, name, value): (String, String, hypertk_dbus::zvariant::OwnedValue) =
        set[0].args();
    assert_eq!(
        (interface.as_str(), name.as_str()),
        ("org.freedesktop.NetworkManager", "WirelessEnabled")
    );
    assert!(!bool::try_from(value).unwrap());
    // A known network: its profile on the device and the strongest access point.
    network.connect_network(&wifi.id, &ssid_id(b"Home"));
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the activation",
        || fake.count("ActivateConnection") == 1,
    );
    let activation = &fake.calls_of("ActivateConnection")[0];
    let (profile, device, access_point): (
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = activation.args();
    assert_eq!(
        (profile.as_str(), device.as_str(), access_point.as_str()),
        (
            nm::profile(1).as_str(),
            nm::device(2).as_str(),
            nm::ap(1).as_str()
        )
    );
    // A new network with a passphrase: the PSK only in the settings of AddAndActivateConnection.
    network.connect_network_with_psk(
        &wifi.id,
        &ssid_id(b"New3"),
        Secret::copy_from("correct horse"),
    );
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the new profile",
        || fake.count("AddAndActivateConnection") == 1,
    );
    let added = &fake.calls_of("AddAndActivateConnection")[0];
    let (settings, _device, _ap): (
        nm::SettingsMap,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = added.args();
    let security = &settings["802-11-wireless-security"];
    assert_eq!(
        String::try_from(security["key-mgmt"].try_clone().unwrap()).unwrap(),
        "sae"
    );
    assert_eq!(
        String::try_from(security["psk"].try_clone().unwrap()).unwrap(),
        "correct horse"
    );
    // The only calls with settings are the activation of the new profile's.
    assert_eq!(fake.count("Update") + fake.count("AddConnection"), 0);
    // Disconnecting the connected network disconnects the device.
    network.disconnect_network(&wifi.id, &ssid_id(b"Home"));
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the disconnect",
        || fake.count("Disconnect") == 1,
    );
    assert_eq!(fake.calls_of("Disconnect")[0].path, nm::device(2));
    assert!(network.recorded().is_empty());
    // NetworkManager leaves: no devices, not available.
    fake.release_name();
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "NetworkManager's leaving",
        || !network.available.get(),
    );
    assert!(network.devices.get().is_empty());
    assert!(!network.wifi_present.get() && !network.wired_connected.get());
    assert!(network.service().is_none());
}
