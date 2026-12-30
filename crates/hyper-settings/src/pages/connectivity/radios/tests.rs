// hyper-shell, no QML counterpart: tests of the airplane-mode state against a stand-in `rfkill` program the test
// writes (its listing is util-linux rfkill's `-J` JSON, which `hyper-shell-logic`'s parser reads; the stand-in keeps its
// state in a file). Expected values come from rfkill's documented output and the rule "every wireless radio blocked".
//
// Owner: settings-connectivity.

use super::*;
use crate::pages::connectivity::test_support::{DirectRunner, FakeUi, write_script};

const BLOCKED: &str = r#"{"rfkilldevices":[{"id":0,"type":"wlan","device":"phy0","soft":"blocked","hard":"unblocked"},{"id":1,"type":"bluetooth","device":"hci0","soft":"blocked","hard":"unblocked"},{"id":2,"type":"gps","device":"gps0","soft":"unblocked","hard":"unblocked"}]}"#;
const FREE: &str = r#"{"rfkilldevices":[{"id":0,"type":"wlan","device":"phy0","soft":"unblocked","hard":"unblocked"},{"id":1,"type":"bluetooth","device":"hci0","soft":"unblocked","hard":"unblocked"},{"id":2,"type":"gps","device":"gps0","soft":"unblocked","hard":"unblocked"}]}"#;

fn stand_in(name: &str, initial: &str, fail: bool) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = crate::testing::tmp_dir(name);
    std::fs::write(dir.join("state"), initial).unwrap();
    std::fs::write(dir.join("blocked"), BLOCKED).unwrap();
    std::fs::write(dir.join("free"), FREE).unwrap();
    let body = format!(
        r#"D="$(dirname "$0")"
echo "$@" >> "$D/log"
if {fail}; then echo "Operation not permitted" >&2; exit 1; fi
case "$1" in
  -J) cat "$D/state" ;;
  block) cp "$D/blocked" "$D/state" ;;
  unblock) cp "$D/free" "$D/state" ;;
esac"#,
        fail = if fail { "true" } else { "false" }
    );
    let script = write_script(&dir, "rfkill", &body);
    (script, dir)
}

#[test]
fn the_state_reads_the_radios_from_the_program_and_decides_airplane_mode_as_the_shell_does() {
    let (script, dir) = stand_in("radios-read", FREE, false);
    let runner = DirectRunner::new();
    let state = RadiosState::new(
        FakeUi::new(),
        runner.clone(),
        Some(script.display().to_string()),
        None,
    );
    assert!(
        state.available().get(),
        "wlan and bluetooth are radios, gps is not"
    );
    assert!(!state.airplane_mode().get());
    assert_eq!(state.devices.get().len(), 3);
    assert!(runner.log.borrow()[0].ends_with("rfkill -J"));
    std::fs::write(dir.join("state"), BLOCKED).unwrap();
    state.refresh();
    assert!(
        state.airplane_mode().get(),
        "every wireless radio is blocked; the gps does not count"
    );
}

#[test]
fn airplane_mode_blocks_and_unblocks_every_radio_through_the_program() {
    let (script, dir) = stand_in("radios-write", FREE, false);
    let ui = FakeUi::new();
    let state = RadiosState::new(
        ui.clone(),
        DirectRunner::new(),
        Some(script.display().to_string()),
        None,
    );
    let airplane = state.airplane_mode();
    state.write(true).expect("writable");
    let log = std::fs::read_to_string(dir.join("log")).unwrap();
    assert!(log.lines().any(|line| line == "block all"), "{log}");
    assert!(airplane.get(), "the state read the new listing back");
    state.write(false).expect("writable");
    assert!(!airplane.get());
    let log = std::fs::read_to_string(dir.join("log")).unwrap();
    assert!(log.lines().any(|line| line == "unblock all"), "{log}");
    assert!(ui.toasts.borrow().is_empty());
}

#[test]
fn a_refused_change_says_why_and_leaves_the_state_as_it_was() {
    let (script, _dir) = stand_in("radios-refused", FREE, true);
    let ui = FakeUi::new();
    let state = RadiosState::new(
        ui.clone(),
        DirectRunner::new(),
        Some(script.display().to_string()),
        None,
    );
    state.set_airplane_mode(true);
    assert_eq!(
        ui.last_toast().as_deref(),
        Some("Could not change airplane mode: Operation not permitted")
    );
    assert!(!state.airplane_mode().get());
}

#[test]
fn without_the_program_the_switch_reports_the_error() {
    let ui = FakeUi::new();
    let state = RadiosState::new(
        ui.clone(),
        DirectRunner::new(),
        Some("/nonexistent/rfkill".to_owned()),
        None,
    );
    assert!(!state.available().get(), "no listing, no radios");
    state.set_airplane_mode(true);
    assert!(
        ui.last_toast()
            .unwrap()
            .starts_with("Could not change airplane mode")
    );
}

// ---- /dev/rfkill itself ------------------------------------------------------------------------------------------

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixDatagram;
use std::time::Duration;

use hypertk::dconf::Variant;

use crate::frame::page_view::PageView;
use crate::pages::connectivity::test_support::{Driver, event_loop, run_until};

/// The kernel's 8-byte record (`struct rfkill_event`: the index in native byte order, type, op, soft, hard).
fn record(index: u32, kind: u8, op: u8, soft: u8, hard: u8) -> Vec<u8> {
    let mut bytes = index.to_ne_bytes().to_vec();
    bytes.extend_from_slice(&[kind, op, soft, hard]);
    bytes
}

const ADD: u8 = 0;
const CHANGE: u8 = 2;
const WLAN: u8 = 1;
const BLUETOOTH: u8 = 2;
const GPS: u8 = 6;

/// A `/dev/rfkill` stand-in: datagrams, one record each, as the kernel's character device gives them. The first end
/// is ours (the code under test), the second the kernel's.
fn kernel(name: &str, writable: bool) -> (Rfkill, UnixDatagram) {
    // The device follows its descriptor on the thread's loop.
    let _loop = event_loop();
    let dir = crate::testing::tmp_dir(name);
    let (ours, theirs) = UnixDatagram::pair().expect("a socket pair");
    // The kernel queued an ADD for every device when the file was opened.
    for event in [
        record(0, WLAN, ADD, 0, 0),
        record(1, BLUETOOTH, ADD, 0, 0),
        record(2, GPS, ADD, 0, 0),
    ] {
        theirs.send(&event).expect("a record");
    }
    let roots = Roots::new(dir.join("sys"), dir.join("dev"));
    let rfkill = Rfkill::from_fd(OwnedFd::from(ours), &roots, writable).expect("the device");
    (rfkill, theirs)
}

fn receive(kernel: &UnixDatagram) -> Vec<u8> {
    kernel
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("a timeout");
    let mut buffer = [0u8; 64];
    let count = kernel.recv(&mut buffer).expect("a record from the code");
    buffer[..count].to_vec()
}

#[test]
fn the_native_device_gives_the_radios_and_airplane_mode_follows_its_events() {
    let event_loop = event_loop();
    let (rfkill, kernel) = kernel("radios-native", true);
    let ui = FakeUi::new();
    let state = RadiosState::new(ui.clone(), DirectRunner::new(), None, Some(rfkill));
    assert!(state.available().get(), "wlan and bluetooth are radios");
    let kinds: Vec<_> = state
        .devices
        .get()
        .iter()
        .map(|device| device.kind.clone())
        .collect();
    assert_eq!(kinds, ["wlan", "bluetooth", "gps"]);
    assert!(!state.airplane_mode().get());
    // The kernel reports both radios blocked: airplane mode (the gps does not count).
    kernel.send(&record(0, WLAN, CHANGE, 1, 0)).unwrap();
    kernel.send(&record(1, BLUETOOTH, CHANGE, 0, 1)).unwrap();
    let airplane = state.airplane_mode();
    run_until(&event_loop, Duration::from_secs(10), "the events", || {
        airplane.get()
    });
    kernel.send(&record(0, WLAN, CHANGE, 0, 0)).unwrap();
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "one radio free",
        || !airplane.get(),
    );
}

#[test]
fn the_native_switch_writes_one_change_all_event_for_every_radio() {
    let (rfkill, kernel) = kernel("radios-native-write", true);
    let ui = FakeUi::new();
    let state = RadiosState::new(ui.clone(), DirectRunner::new(), None, Some(rfkill));
    state.write(true).expect("writable");
    // idx 0, type ALL (0), op CHANGE_ALL (3), soft 1, hard 0.
    assert_eq!(receive(&kernel), [0, 0, 0, 0, 0x00, 0x03, 0x01, 0x00]);
    state.write(false).expect("writable");
    assert_eq!(receive(&kernel), [0, 0, 0, 0, 0x00, 0x03, 0x00, 0x00]);
    assert!(ui.toasts.borrow().is_empty());
}

#[test]
fn a_device_the_user_may_not_write_says_so_instead_of_doing_nothing() {
    let (rfkill, _kernel) = kernel("radios-native-readonly", false);
    let ui = FakeUi::new();
    let state = RadiosState::new(ui.clone(), DirectRunner::new(), None, Some(rfkill));
    state.set_airplane_mode(true);
    assert_eq!(
        ui.last_toast().as_deref(),
        Some("Could not change airplane mode: /dev/rfkill is open read-only")
    );
}

#[test]
fn the_production_path_opens_the_device_only_without_a_stand_in_and_with_a_loop() {
    let dir = crate::testing::tmp_dir("radios-open");
    std::fs::create_dir_all(dir.join("dev")).unwrap();
    // A FIFO opened for reading and writing stands in for the device node.
    let fifo = dir.join("dev").join("rfkill");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .status();
    if !made.is_ok_and(|status| status.success()) {
        println!("skipped: mkfifo is not installed");
        return;
    }
    let roots = Roots::new(dir.join("sys"), dir.join("dev"));
    let _loop = event_loop();
    // A stand-in program wins, and without a loop there is nothing to follow the device on.
    assert!(open_native(Some("rfkill"), true, &roots).is_none());
    assert!(open_native(None, false, &roots).is_none());
    // Without either the device under the roots is opened.
    let rfkill = open_native(None, true, &roots).expect("the device under the roots");
    assert!(rfkill.devices().is_empty(), "nothing queued");
    // A root without a device node falls back to the program (`None`), as on a system without rfkill.
    let missing = Roots::new(dir.join("sys"), dir.join("nowhere"));
    assert!(open_native(None, true, &missing).is_none());
}

#[test]
fn the_airplane_row_follows_the_device_and_a_tap_on_it_blocks_every_radio() {
    use hypertk_dbus::testing::PrivateBus;

    use crate::pages::connectivity::fake_nm::FakeNm;
    use crate::pages::connectivity::test_support::{bus_tag, page_on};

    let event_loop = event_loop();
    let (window, base) = crate::testing::context(1000.0, 1200.0);
    // The Wi-Fi page shows only while NetworkManager answers: a fake on a private bus.
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let _nm = FakeNm::start(&bus);
    let page = page_on(Some(&bus), None, &base, "radios-row");
    let (rfkill, kernel) = kernel("radios-row", true);
    let state = RadiosState::new(FakeUi::new(), DirectRunner::new(), None, Some(rfkill));
    crate::pages::connectivity::support::register(&page, &state);
    let spec = crate::pages::connectivity::wifi::page();
    let view = PageView::new(&page, &spec);
    window.content_item().add_child(view.item());
    view.item().width.set(1000.0);
    view.item().height.set(1200.0);
    let driver = Driver::new(window);
    run_until(&event_loop, Duration::from_secs(20), "the page", || {
        view.available()
    });
    driver.frame();
    let row = view.row("network/wifi/airplane").expect("the row");
    assert!(row.enabled(), "the device has radios");
    assert_eq!(row.value().unwrap().get(), Variant::Boolean(false));
    // A tap on the row's switch asks the kernel to block every radio.
    driver.click(row.control().unwrap().item());
    assert_eq!(receive(&kernel), [0, 0, 0, 0, 0x00, 0x03, 0x01, 0x00]);
    // The kernel does it and says so: the row follows.
    kernel.send(&record(0, WLAN, CHANGE, 1, 0)).unwrap();
    kernel.send(&record(1, BLUETOOTH, CHANGE, 1, 0)).unwrap();
    run_until(&event_loop, Duration::from_secs(10), "the row", || {
        row.value().unwrap().get() == Variant::Boolean(true)
    });
    driver.click(row.control().unwrap().item());
    assert_eq!(receive(&kernel), [0, 0, 0, 0, 0x00, 0x03, 0x00, 0x00]);
}
