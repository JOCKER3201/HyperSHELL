// hyper-shell, no QML counterpart: tests of the OBEX file sending (docs/SETTINGS.md section 5.10) against a fake obexd on
// a private bus standing in for the session bus. The expected calls are those of BlueZ's OBEX interface descriptions:
// `Client1.CreateSession(destination, {Target: "opp"})`, `ObjectPush1.SendFile(path)`, the transfer's `Status` until
// `complete` or `error`, `Client1.RemoveSession(session)`; the service class 0x1105 of Object Push is the Bluetooth
// Assigned Numbers'.
//
// Owner: settings-connectivity.

use std::path::PathBuf;
use std::time::Duration;

use hypertk_dbus::testing::PrivateBus;

use super::*;
use crate::pages::connectivity::fake_obex::{self as fake, Ending, FakeObex};
use crate::pages::connectivity::test_support::{bus_tag, event_loop};

fn file(name: &str) -> PathBuf {
    let path = crate::testing::tmp_dir("obex-files").join(name);
    std::fs::write(&path, "a file to send").expect("the file");
    path
}

fn quick() -> Limits {
    Limits {
        poll: Duration::from_millis(50),
        give_up: Duration::from_secs(10),
    }
}

struct Rig {
    event_loop: hypertk::core::EventLoop,
    _bus: PrivateBus,
    fake: FakeObex,
    bus: Bus,
}

fn rig(ending: Ending) -> Option<Rig> {
    let Some(private) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return None;
    };
    let fake = FakeObex::start(&private, ending);
    let event_loop = event_loop();
    let bus = event_loop
        .block_on(private.connect())
        .expect("the loop")
        .expect("the private bus");
    Some(Rig {
        event_loop,
        _bus: private,
        fake,
        bus,
    })
}

#[test]
fn a_device_takes_files_when_it_lists_the_object_push_service() {
    let mut device = hypertk_svc_bluetooth::BluetoothDevice {
        path: "/d".to_owned(),
        adapter: "/a".to_owned(),
        address: "AA:BB:CC:DD:EE:01".to_owned(),
        address_type: "public".to_owned(),
        name: None,
        alias: "Phone".to_owned(),
        icon: None,
        class: None,
        appearance: None,
        uuids: vec!["0000110b-0000-1000-8000-00805f9b34fb".to_owned()],
        paired: true,
        bonded: true,
        trusted: false,
        blocked: false,
        connected: false,
        legacy_pairing: false,
        rssi: None,
        battery_percentage: None,
        state: hypertk_svc_bluetooth::DeviceState::Disconnected,
        pairing: false,
    };
    assert!(!accepts_files(&device), "an audio sink takes no files");
    device
        .uuids
        .push("00001105-0000-1000-8000-00805F9B34FB".to_owned());
    assert!(accepts_files(&device), "the UUID is compared without case");
}

#[test]
fn a_transfers_status_says_whether_to_wait() {
    for status in ["queued", "active", "suspended", ""] {
        assert_eq!(Progress::of(status), Progress::Going, "{status}");
    }
    assert_eq!(Progress::of("complete"), Progress::Done);
    assert_eq!(Progress::of("error"), Progress::Failed);
}

#[test]
fn a_file_is_sent_through_an_object_push_session_that_is_closed_afterwards() {
    let Some(rig) = rig(Ending::Complete) else {
        return;
    };
    let path = file("hello.txt");
    let result = rig
        .event_loop
        .block_on(send_file(&rig.bus, "AA:BB:CC:DD:EE:01", &path, quick()))
        .expect("the loop");
    assert_eq!(result, Ok(()));
    assert_eq!(
        rig.fake.calls(),
        [
            "CreateSession AA:BB:CC:DD:EE:01 opp".to_owned(),
            format!("SendFile {} {}", fake::SESSION, path.display()),
            format!("RemoveSession {}", fake::SESSION),
        ]
    );
}

#[test]
fn a_refused_transfer_says_so_and_still_closes_the_session() {
    let Some(rig) = rig(Ending::Error) else {
        return;
    };
    let result = rig
        .event_loop
        .block_on(send_file(
            &rig.bus,
            "AA:BB:CC:DD:EE:01",
            &file("no.txt"),
            quick(),
        ))
        .expect("the loop");
    assert_eq!(
        result,
        Err("the device refused the file or the connection was lost".to_owned())
    );
    assert_eq!(rig.fake.count("RemoveSession"), 1);
}

#[test]
fn a_transfer_nobody_answers_is_cancelled_after_the_limit() {
    let Some(rig) = rig(Ending::Never) else {
        return;
    };
    let limits = Limits {
        poll: Duration::from_millis(50),
        give_up: Duration::from_millis(800),
    };
    let result = rig
        .event_loop
        .block_on(send_file(
            &rig.bus,
            "AA:BB:CC:DD:EE:01",
            &file("late.txt"),
            limits,
        ))
        .expect("the loop");
    assert_eq!(
        result,
        Err("the device did not accept the file in time".to_owned())
    );
    assert_eq!(rig.fake.count("Cancel"), 1);
    assert_eq!(rig.fake.count("RemoveSession"), 1);
}

#[test]
fn a_session_that_cannot_be_made_gives_obexds_own_words_and_sends_nothing() {
    let Some(rig) = rig(Ending::Complete) else {
        return;
    };
    rig.fake
        .fail_next("CreateSession", "org.bluez.obex.Error.Failed");
    let result = rig
        .event_loop
        .block_on(send_file(
            &rig.bus,
            "AA:BB:CC:DD:EE:01",
            &file("x.txt"),
            quick(),
        ))
        .expect("the loop");
    assert_eq!(result, Err("injected failure".to_owned()));
    assert_eq!(rig.fake.count("SendFile"), 0);
}

#[test]
fn a_missing_file_is_refused_before_anything_is_asked_of_the_daemon() {
    let Some(rig) = rig(Ending::Complete) else {
        return;
    };
    let missing = crate::testing::tmp_dir("obex-files").join("not-there.txt");
    let result = rig
        .event_loop
        .block_on(send_file(&rig.bus, "AA:BB:CC:DD:EE:01", &missing, quick()))
        .expect("the loop");
    assert_eq!(result, Err("there is no such file".to_owned()));
    assert!(rig.fake.calls().is_empty());
}

#[test]
fn without_the_daemon_the_bus_sentence_names_it() {
    let Some(private) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = event_loop();
    let bus = event_loop
        .block_on(private.connect())
        .expect("the loop")
        .expect("the private bus");
    let result = event_loop
        .block_on(send_file(
            &bus,
            "AA:BB:CC:DD:EE:01",
            &file("y.txt"),
            quick(),
        ))
        .expect("the loop");
    // No service of that name and none to start (the private bus has no service files).
    assert_eq!(
        result,
        Err("the name org.bluez.obex was not provided by any .service files".to_owned()),
        "the bus's own sentence names the daemon"
    );
}
