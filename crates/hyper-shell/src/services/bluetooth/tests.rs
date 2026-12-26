// hyper-shell, no QML counterpart: the tests of the Bluetooth adapter: headless requests, and against the fake BlueZ
// (HyperTK's test fake with docs/api/hypertk-svc-bluetooth.md section 6's fixture, on a private bus standing in for the
// system bus). Expected values from that fixture and BlueZ's doc/org.bluez.*.rst: `hci0` (alias "host", powered, not
// discovering) is the default adapter (the first by path); its devices in path order: 01 "Headphones" (connected,
// paired, bonded, trusted, `audio-headset`, Battery1 70 %), 02 "AA-BB-CC-DD-EE-02", 03 "Keyboard K380" (paired).

use std::time::Duration;

use super::*;
use crate::core::nm_connections::test_support::{event_loop, run_until};
use crate::services::fakes::bluez::{self, FakeBluez};
use crate::services::fakes::private_bus;

#[test]
fn a_headless_adapter_records_its_requests() {
    let bluetooth = Bluetooth::headless();
    bluetooth.set_enabled(true);
    bluetooth.set_discovering(false);
    bluetooth.connect_device("/org/bluez/hci0/dev_01");
    bluetooth.disconnect_device("/org/bluez/hci0/dev_01");
    bluetooth.pair_device("/org/bluez/hci0/dev_02");
    assert_eq!(
        bluetooth.recorded(),
        [
            "enabled true",
            "discovering false",
            "connect /org/bluez/hci0/dev_01",
            "disconnect /org/bluez/hci0/dev_01",
            "pair /org/bluez/hci0/dev_02"
        ]
    );
}

#[test]
fn the_default_adapter_its_devices_and_requests_against_bluez() {
    let Some(bus) = private_bus("bt") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = FakeBluez::start(&bus);
    let event_loop = event_loop();
    let bluetooth = Bluetooth::with_backend(Backend::Pending);
    let system = event_loop.block_on(bus.connect()).unwrap().unwrap();
    Bluetooth::bind(
        &bluetooth,
        hypertk_svc_bluetooth::Bluetooth::new(&system).unwrap(),
    );
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "BlueZ's devices",
        || bluetooth.devices.get().len() == 3,
    );
    assert_eq!(
        bluetooth.adapter.get(),
        Some(BluetoothAdapter {
            id: bluez::HCI0.into(),
            name: "host".into(),
            enabled: true,
            discovering: false
        })
    );
    let devices = bluetooth.devices.get();
    let names: Vec<&str> = devices.iter().map(|device| device.name.as_str()).collect();
    assert_eq!(names, ["Headphones", "AA-BB-CC-DD-EE-02", "Keyboard K380"]);
    assert_eq!(
        devices[0],
        BluetoothDevice {
            id: bluez::DEV1.into(),
            address: "AA:BB:CC:DD:EE:01".into(),
            name: "Headphones".into(),
            icon: "audio-headset".into(),
            connected: true,
            paired: true,
            bonded: true,
            trusted: true,
            pairing: false,
            state: BluetoothDeviceState::Connected,
            battery_available: true,
            battery: 0.7,
        }
    );
    assert!(!devices[1].battery_available && devices[1].icon.is_empty());
    assert!(devices[2].paired && !devices[2].connected);
    bluetooth.set_discovering(true);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the discovery",
        || {
            bluetooth
                .adapter
                .get()
                .is_some_and(|adapter| adapter.discovering)
        },
    );
    assert!(fake.has_call(&format!("StartDiscovery {}", bluez::HCI0)));
    bluetooth.connect_device(bluez::DEV3);
    run_until(&event_loop, Duration::from_secs(10), "the connect", || {
        fake.count_calls(&format!("Connect {}", bluez::DEV3)) == 1
    });
    // pair(): the questions go to the agent, then trusted and connected, as Quickshell's device does.
    bluetooth.pair_device(bluez::DEV2);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the pairing's connect",
        || fake.count_calls(&format!("Connect {}", bluez::DEV2)) == 1,
    );
    let texts = fake.call_texts();
    let pair = texts
        .iter()
        .position(|text| *text == format!("Pair {}", bluez::DEV2))
        .expect("Pair");
    let trust = texts
        .iter()
        .position(|text| {
            text.starts_with(&format!("Set {} org.bluez.Device1 Trusted", bluez::DEV2))
        })
        .expect("Trusted");
    let connect = texts
        .iter()
        .position(|text| *text == format!("Connect {}", bluez::DEV2))
        .unwrap();
    assert!(pair < trust && trust < connect, "{texts:?}");
    bluetooth.set_enabled(false);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the adapter off",
        || {
            bluetooth
                .adapter
                .get()
                .is_some_and(|adapter| !adapter.enabled)
        },
    );
    assert!(fake.count_calls(&format!("Set {} org.bluez.Adapter1 Powered", bluez::HCI0)) == 1);
    assert!(bluetooth.recorded().is_empty());
}
