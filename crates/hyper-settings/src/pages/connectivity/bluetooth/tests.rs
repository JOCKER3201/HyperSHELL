// hyper-shell, no QML counterpart: tests of the Bluetooth page's state and rows against a fake BlueZ on a private bus
// standing in for the system bus (the fixture of docs/api/hypertk-svc-bluetooth.md section 6: `hci0` powered, alias
// "host", not discovering; devices 01 "Headphones" (paired, bonded, trusted, connected, `audio-headset`, battery 70 %),
// 02 "AA-BB-CC-DD-EE-02" (no name, RSSI -60, not paired), 03 "Keyboard K380" (paired, `input-keyboard`); `hci1` off).
// Expected values come from the fixture and BlueZ's interface descriptions (method and property names).
//
// Owner: settings-connectivity.

use std::time::Duration;

use hypertk_dbus::testing::PrivateBus;

use super::*;
use crate::pages::connectivity::fake_bluez::{self as bluez, FakeBluez};
use crate::pages::connectivity::test_support::{FakeUi, bus_tag, event_loop, run_until, services};

struct Rig {
    event_loop: hypertk::core::EventLoop,
    _bus: PrivateBus,
    fake: FakeBluez,
    ui: Rc<FakeUi>,
    state: Rc<BluetoothState>,
}

impl Rig {
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
    }

    fn calls(&self, prefix: &str) -> usize {
        self.fake.count_calls(prefix)
    }
}

fn rig(name: &str) -> Option<Rig> {
    rig_with(name, None)
}

/// [`rig`] with a private bus as the session bus (obexd's).
fn rig_with(name: &str, session: Option<&PrivateBus>) -> Option<Rig> {
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return None;
    };
    let fake = FakeBluez::start(&bus);
    let event_loop = event_loop();
    let (services, _) = match session {
        None => services(name, &event_loop),
        Some(session) => {
            let dir = crate::testing::tmp_dir(name);
            let mut config = crate::services::ServiceConfig::headless(&dir);
            config.session_bus = crate::services::BusAddress::Address(session.address().to_owned());
            (
                crate::services::Services::new(config, Some(event_loop.clone())),
                dir,
            )
        }
    };
    let ui = FakeUi::new();
    let state = BluetoothState::new(services, ui.clone());
    let system = event_loop
        .block_on(bus.connect())
        .expect("the loop")
        .expect("the private bus");
    state.attach(Bluetooth::new(&system).expect("the service"));
    let rig = Rig {
        event_loop,
        _bus: bus,
        fake,
        ui,
        state,
    };
    rig.wait("BlueZ's devices", || {
        rig.state
            .view
            .with(|view| view.paired.len() == 2 && view.nearby.len() == 1)
    });
    Some(rig)
}

#[test]
fn icons_follow_bluezs_icon_names() {
    assert_eq!(device_icon(Some("audio-headset")), "headset");
    assert_eq!(device_icon(Some("input-keyboard")), "keyboard");
    assert_eq!(device_icon(Some("phone")), "smartphone");
    assert_eq!(device_icon(Some("something-new")), "bluetooth");
    assert_eq!(device_icon(None), "bluetooth");
}

#[test]
fn the_view_splits_paired_devices_from_those_nearby() {
    let Some(rig) = rig("bt-view") else { return };
    assert_eq!(rig.state.availability.get(), Availability::Available);
    let view = rig.state.view.get();
    let adapter = view.adapter.expect("the default adapter");
    assert_eq!(
        (adapter.id.as_str(), adapter.alias.as_str(), adapter.powered),
        ("hci0", "host", true)
    );
    let paired: Vec<_> = view.paired.iter().map(|d| d.alias.as_str()).collect();
    assert_eq!(
        paired,
        ["Headphones", "Keyboard K380"],
        "the connected device first"
    );
    let nearby: Vec<_> = view.nearby.iter().map(|d| d.alias.as_str()).collect();
    assert_eq!(nearby, ["AA-BB-CC-DD-EE-02"]);
}

#[test]
fn the_rows_say_state_battery_and_signal() {
    let Some(rig) = rig("bt-rows") else { return };
    let view = rig.state.view.get();
    let paired = paired_rows(&view, true);
    assert_eq!(paired[0].title, "Headphones");
    assert_eq!(paired[0].hint, "Connected • Battery 70 %");
    assert_eq!(paired[0].icon, "headset");
    assert!(paired[0].selected && paired[0].clickable);
    assert_eq!(paired[1].hint, "Not connected");
    assert_eq!(paired[1].icon, "keyboard");
    // The row's button opens the details; Forget is in the dialog (`dialog_tests.rs`).
    assert!(matches!(
        paired[0].trailing[0],
        Trail::Icon {
            id: "details",
            name: "Device details",
            ..
        }
    ));
    assert!(paired.iter().all(|row| row.trailing.len() == 1));
    let nearby = nearby_rows(&view, true, &BTreeSet::new());
    assert_eq!(nearby[0].hint, "Tap to pair • -60 dBm");
    assert!(nearby[0].clickable && !nearby[0].busy);
    let pending = BTreeSet::from([view.nearby[0].path.clone()]);
    let working = nearby_rows(&view, true, &pending);
    assert!(working[0].busy && !working[0].clickable && working[0].hint == "Pairing…");
    // Switched off: one disabled row.
    let off = paired_rows(&view, false);
    assert_eq!(off.len(), 1);
    assert!(!off[0].enabled && off[0].title == "Bluetooth is off");
    assert!(!nearby_rows(&view, false, &BTreeSet::new())[0].enabled);
}

#[test]
fn empty_lists_explain_themselves() {
    let view = BtView::default();
    assert_eq!(paired_rows(&view, true)[0].title, "No paired devices");
    let looking = nearby_rows(
        &BtView {
            adapter: Some(Adapter {
                path: "/org/bluez/hci0".into(),
                id: "hci0".into(),
                address: String::new(),
                address_type: String::new(),
                name: String::new(),
                alias: String::new(),
                class: 0,
                powered: true,
                power_state: hypertk_svc_bluetooth::AdapterPowerState::On,
                discoverable: false,
                discoverable_timeout: 0,
                pairable: true,
                pairable_timeout: 0,
                discovering: true,
            }),
            ..BtView::default()
        },
        true,
        &BTreeSet::new(),
    );
    assert_eq!(looking[0].title, "Looking for devices");
    assert!(looking[0].busy);
    assert_eq!(
        nearby_rows(&view, true, &BTreeSet::new())[0].title,
        "No devices found"
    );
}

#[test]
fn the_adapter_is_switched_and_renamed_through_bluez() {
    let Some(rig) = rig("bt-adapter") else { return };
    rig.state.set_powered(false);
    rig.wait("the switch", || {
        rig.calls("Set /org/bluez/hci0 org.bluez.Adapter1 Powered") == 1
    });
    let call = rig
        .fake
        .find_call("Set /org/bluez/hci0 org.bluez.Adapter1 Powered")
        .unwrap();
    assert!(call.text.contains("false"), "{}", call.text);
    rig.wait("the view", || {
        rig.state
            .view
            .with(|v| v.adapter.as_ref().is_some_and(|a| !a.powered))
    });
    assert!(matches!(
        rig.state.set_alias("  ".to_owned()),
        Err(StoreError::Invalid(_))
    ));
    rig.state
        .set_alias(" My laptop ".to_owned())
        .expect("valid");
    rig.wait("the alias", || {
        rig.calls("Set /org/bluez/hci0 org.bluez.Adapter1 Alias") == 1
    });
    assert!(
        rig.fake
            .find_call("Set /org/bluez/hci0 org.bluez.Adapter1 Alias")
            .unwrap()
            .text
            .contains("My laptop")
    );
}

#[test]
fn the_adapter_is_visible_and_discovering_exactly_while_the_page_shows() {
    let Some(rig) = rig("bt-showing") else { return };
    rig.state.set_showing(true);
    rig.wait("the discovery", || {
        rig.calls(&format!("StartDiscovery {}", bluez::HCI0)) == 1
    });
    rig.wait("discoverable", || {
        rig.calls("Set /org/bluez/hci0 org.bluez.Adapter1 Discoverable") == 1
    });
    assert!(
        rig.fake
            .find_call("Set /org/bluez/hci0 org.bluez.Adapter1 Discoverable")
            .unwrap()
            .text
            .contains("true")
    );
    // A refresh while showing does not start it again.
    rig.state.refresh();
    crate::pages::connectivity::test_support::run_for(&rig.event_loop, Duration::from_millis(150));
    assert_eq!(rig.calls("StartDiscovery"), 1);
    // BlueZ reports what it is doing now.
    rig.fake
        .set_property(bluez::HCI0, bluez::ADAPTER, "Discovering", bluez::ov(true));
    rig.fake
        .set_property(bluez::HCI0, bluez::ADAPTER, "Discoverable", bluez::ov(true));
    rig.wait("the discovering state", || {
        rig.state.view.with(|v| {
            v.adapter
                .as_ref()
                .is_some_and(|a| a.discovering && a.discoverable)
        })
    });
    rig.state.set_showing(false);
    rig.wait("the stop", || {
        rig.calls(&format!("StopDiscovery {}", bluez::HCI0)) == 1
    });
    rig.wait("hidden again", || {
        rig.calls("Set /org/bluez/hci0 org.bluez.Adapter1 Discoverable") == 2
    });
    assert!(
        rig.fake
            .call_texts()
            .iter()
            .rev()
            .find(|t| t.contains("Discoverable"))
            .unwrap()
            .contains("false")
    );
}

#[test]
fn an_adapter_that_was_discoverable_stays_so_when_the_page_goes() {
    let Some(rig) = rig("bt-keep") else { return };
    rig.fake
        .set_property(bluez::HCI0, bluez::ADAPTER, "Discoverable", bluez::ov(true));
    rig.wait("discoverable", || {
        rig.state
            .view
            .with(|v| v.adapter.as_ref().is_some_and(|a| a.discoverable))
    });
    rig.state.set_showing(true);
    rig.wait("the discovery", || rig.calls("StartDiscovery") == 1);
    rig.fake
        .set_property(bluez::HCI0, bluez::ADAPTER, "Discovering", bluez::ov(true));
    rig.wait("discovering", || {
        rig.state
            .view
            .with(|v| v.adapter.as_ref().is_some_and(|a| a.discovering))
    });
    rig.state.set_showing(false);
    rig.wait("the stop", || rig.calls("StopDiscovery") == 1);
    crate::pages::connectivity::test_support::run_for(&rig.event_loop, Duration::from_millis(150));
    assert_eq!(
        rig.calls("Set /org/bluez/hci0 org.bluez.Adapter1 Discoverable"),
        0
    );
}

#[test]
fn a_paired_device_is_connected_disconnected_and_forgotten() {
    let Some(rig) = rig("bt-paired") else { return };
    rig.state.toggle_connection(bluez::DEV3);
    rig.wait("the connection", || {
        rig.calls(&format!("Connect {}", bluez::DEV3)) == 1
    });
    rig.state.toggle_connection(bluez::DEV1);
    rig.wait("the disconnection", || {
        rig.calls(&format!("Disconnect {}", bluez::DEV1)) == 1
    });
    rig.state.forget(bluez::DEV3);
    rig.wait("the removal", || rig.calls("RemoveDevice") == 1);
    assert!(
        rig.fake
            .find_call("RemoveDevice")
            .unwrap()
            .text
            .contains(bluez::DEV3)
    );
    // A nearby device is not a paired one: a tap on its path does nothing here.
    rig.state.toggle_connection(bluez::DEV2);
    crate::pages::connectivity::test_support::run_for(&rig.event_loop, Duration::from_millis(100));
    assert_eq!(rig.calls(&format!("Connect {}", bluez::DEV2)), 0);
}

#[test]
fn a_nearby_device_is_paired_trusted_then_connected() {
    let Some(rig) = rig("bt-pair") else { return };
    rig.state.pair(bluez::DEV2);
    rig.wait("the connection", || {
        rig.calls(&format!("Connect {}", bluez::DEV2)) == 1
    });
    let texts = rig.fake.call_texts();
    let at = |prefix: &str| {
        texts
            .iter()
            .position(|text| text.starts_with(prefix) && text.contains(bluez::DEV2))
    };
    let pair = at("Pair").expect("Pair");
    let trust = texts
        .iter()
        .position(|t| t.contains("Trusted") && t.contains(bluez::DEV2))
        .expect("Trusted");
    let connect = at("Connect").expect("Connect");
    assert!(pair < trust && trust < connect, "{texts:?}");
    rig.wait("the end of the pairing", || {
        rig.state.pending.get().is_empty()
    });
    assert!(rig.ui.toasts.borrow().is_empty());
}

#[test]
fn a_failed_pairing_says_so_and_ends_the_wait() {
    let Some(rig) = rig("bt-fail") else { return };
    rig.fake
        .fail_next("Pair", "org.bluez.Error.AuthenticationFailed");
    rig.state.pair(bluez::DEV2);
    rig.wait("the message", || !rig.ui.toasts.borrow().is_empty());
    assert!(
        rig.ui
            .last_toast()
            .unwrap()
            .starts_with("Could not pair the device")
    );
    rig.wait("the end", || rig.state.pending.get().is_empty());
    assert_eq!(rig.calls("Connect"), 0, "nothing after a failed pairing");
}

#[test]
fn without_bluez_or_an_adapter_the_page_says_which() {
    let Some(rig) = rig("bt-gone") else { return };
    for path in [
        bluez::DEV1,
        bluez::DEV2,
        bluez::DEV3,
        bluez::HCI0,
        bluez::HCI1,
    ] {
        rig.fake.remove_object(path);
    }
    rig.wait("no adapter", || {
        rig.state.availability.get() == Availability::Unavailable(NO_ADAPTER.to_owned())
    });
    rig.fake.release_name();
    rig.wait("no BlueZ", || {
        rig.state.availability.get() == Availability::Unavailable(NO_BLUEZ.to_owned())
    });
    assert_eq!(rig.state.view.get(), BtView::default());
}

#[test]
fn a_devices_details_are_its_name_type_state_battery_address_and_trust() {
    let Some(rig) = rig("bt-details") else { return };
    let view = rig.state.view.get();
    let headphones = &view.paired[0];
    let rows = detail_rows(headphones, None);
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        ["name", "type", "status", "battery", "address", "trusted"]
    );
    assert_eq!(rows[0].hint, "Headphones");
    assert_eq!(rows[1].hint, "Headset");
    assert_eq!(rows[2].hint, "Connected");
    assert_eq!(rows[3].hint, "70 %");
    assert_eq!(rows[4].hint, "AA:BB:CC:DD:EE:01");
    assert!(matches!(
        &rows[0].trailing[0],
        Trail::Button { id: "rename", .. }
    ));
    assert_eq!(
        rows[5].trailing,
        [Trail::Toggle {
            id: "trusted",
            on: true,
            enabled: true
        }]
    );
    // The keyboard reports no battery and is not trusted.
    let rows = detail_rows(&view.paired[1], None);
    assert!(rows.iter().all(|row| row.key != "battery"));
    assert_eq!(rows[1].hint, "Keyboard");
    assert_eq!(rows[2].hint, "Not connected");
}

#[test]
fn device_types_follow_bluezs_icon_names() {
    assert_eq!(device_type_text(Some("audio-headset")), "Headset");
    assert_eq!(device_type_text(Some("input-mouse")), "Mouse");
    assert_eq!(device_type_text(Some("phone")), "Phone");
    assert_eq!(device_type_text(Some("something-new")), "Bluetooth device");
    assert_eq!(device_type_text(None), "Bluetooth device");
}

#[test]
fn trusting_and_renaming_a_device_write_its_properties_and_an_empty_name_is_refused() {
    let Some(rig) = rig("bt-trust-rename") else {
        return;
    };
    let keyboard = rig.state.view.get().paired[1].path.clone();
    rig.state.set_trusted(&keyboard, true);
    rig.wait("the property", || {
        rig.calls(&format!("Set {keyboard} org.bluez.Device1 Trusted")) == 1
    });
    rig.state.rename(&keyboard, "  Desk keyboard ");
    rig.wait("the alias", || {
        rig.calls(&format!("Set {keyboard} org.bluez.Device1 Alias")) == 1
    });
    rig.state.rename(&keyboard, "   ");
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("The name cannot be empty.")
    );
    assert_eq!(
        rig.calls(&format!("Set {keyboard} org.bluez.Device1 Alias")),
        1
    );
}

// ---- sending a file -----------------------------------------------------------------------------------------------

use crate::pages::connectivity::fake_obex::{self, Ending, FakeObex};

/// The headphones of the fixture also list the Object Push service, as a phone does.
fn give_object_push(rig: &Rig) {
    rig.fake.set_property(
        bluez::DEV1,
        bluez::DEVICE,
        "UUIDs",
        bluez::ov(vec![
            "0000110b-0000-1000-8000-00805f9b34fb".to_owned(),
            "00001105-0000-1000-8000-00805f9b34fb".to_owned(),
        ]),
    );
    rig.wait("the services", || {
        rig.state
            .view
            .with(|view| view.paired.iter().any(obex::accepts_files))
    });
}

fn quick_limits() -> obex::Limits {
    obex::Limits {
        poll: Duration::from_millis(50),
        give_up: Duration::from_secs(10),
    }
}

#[test]
fn a_chosen_file_is_sent_to_the_device_and_the_messages_say_so() {
    let Some(session) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let obexd = FakeObex::start(&session, Ending::Complete);
    let Some(rig) = rig_with("bt-send", Some(&session)) else {
        return;
    };
    rig.state.set_obex_limits(quick_limits());
    give_object_push(&rig);
    let file = crate::testing::tmp_dir("bt-send-files").join("photo.jpg");
    std::fs::write(&file, "not a photo").unwrap();
    rig.ui.choose(Some(file.clone()));
    rig.state.send_file(bluez::DEV1);
    rig.wait("the end", || {
        rig.ui
            .last_toast()
            .is_some_and(|toast| toast.starts_with("Sent"))
    });
    assert_eq!(
        *rig.ui.toasts.borrow(),
        [
            "Sending “photo.jpg” to Headphones…",
            "Sent “photo.jpg” to Headphones."
        ]
    );
    assert_eq!(rig.ui.choosers.borrow()[0], "Send a file to Headphones");
    // The device's address is the destination, the profile is Object Push.
    assert_eq!(obexd.calls()[0], "CreateSession AA:BB:CC:DD:EE:01 opp");
    assert_eq!(
        obexd.calls()[1],
        format!("SendFile {} {}", fake_obex::SESSION, file.display())
    );
}

#[test]
fn a_refused_file_is_said_in_the_snackbar_and_a_cancelled_chooser_sends_nothing() {
    let Some(session) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let obexd = FakeObex::start(&session, Ending::Error);
    let Some(rig) = rig_with("bt-send-refused", Some(&session)) else {
        return;
    };
    rig.state.set_obex_limits(quick_limits());
    give_object_push(&rig);
    // Cancel: nothing is asked of obexd.
    rig.ui.choose(None);
    rig.state.send_file(bluez::DEV1);
    crate::pages::connectivity::test_support::run_for(&rig.event_loop, Duration::from_millis(200));
    assert!(obexd.calls().is_empty());
    assert!(rig.ui.toasts.borrow().is_empty());
    // A file the device refuses.
    let file = crate::testing::tmp_dir("bt-send-files").join("virus.exe");
    std::fs::write(&file, "x").unwrap();
    rig.ui.choose(Some(file));
    rig.state.send_file(bluez::DEV1);
    rig.wait("the refusal", || {
        rig.ui
            .last_toast()
            .is_some_and(|toast| toast.starts_with("Could not send"))
    });
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("Could not send “virus.exe”: the device refused the file or the connection was lost.")
    );
}

#[test]
fn without_a_session_bus_the_snackbar_says_why() {
    let Some(rig) = rig("bt-send-no-bus") else {
        return;
    };
    give_object_push(&rig);
    let file = crate::testing::tmp_dir("bt-send-files").join("a.txt");
    std::fs::write(&file, "x").unwrap();
    rig.ui.choose(Some(file));
    rig.state.send_file(bluez::DEV1);
    rig.wait("the message", || rig.ui.last_toast().is_some());
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("Could not send “a.txt”: there is no session bus.")
    );
}
