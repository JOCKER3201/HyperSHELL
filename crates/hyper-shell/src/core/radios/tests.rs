// hyper-shell, no QML counterpart: the tests of Radios: native on a fake `/dev/rfkill` (a `SOCK_SEQPACKET` socketpair
// standing in for the kernel, events laid out as `include/uapi/linux/rfkill.h` describes them), and the QML's path
// with a fixture `rfkill` printing the P0 tests' `rfkill -J` listing.

use std::os::fd::OwnedFd;
use std::time::Duration;

use hyper_shell_logic::core::rfkill_output;
use hypertk_svc_hardware::{RfkillEvent, RfkillOp, RfkillType};
use rustix::net::{AddressFamily, SocketFlags, SocketType};

use super::*;
use crate::core::nm_connections::test_support::{
    event_loop, fixture_program, program_log, run_until, test_dir,
};

fn device(id: f64, kind: &str, name: &str, soft: bool, hard: bool) -> Device {
    Device {
        id,
        kind: kind.to_owned(),
        device: name.to_owned(),
        soft,
        hard,
    }
}

fn send(kernel: &OwnedFd, index: u32, kind: RfkillType, op: RfkillOp, soft: bool, hard: bool) {
    let event = RfkillEvent {
        index,
        kind,
        op,
        soft,
        hard,
    };
    rustix::io::write(kernel, &event.encode()).unwrap();
}

#[test]
fn the_native_path_reads_and_writes_dev_rfkill() {
    let event_loop = event_loop();
    let dir = test_dir("radios-native");
    for (index, name) in [(0, "hci0"), (1, "phy0")] {
        let class = dir.join(format!("sys/class/rfkill/rfkill{index}"));
        std::fs::create_dir_all(&class).unwrap();
        std::fs::write(class.join("name"), format!("{name}\n")).unwrap();
    }
    let (ours, kernel) = rustix::net::socketpair(
        AddressFamily::UNIX,
        SocketType::SEQPACKET,
        SocketFlags::CLOEXEC,
        None,
    )
    .unwrap();
    // The kernel's ADD for every device, waiting when the file is opened.
    send(
        &kernel,
        0,
        RfkillType::Bluetooth,
        RfkillOp::Add,
        false,
        false,
    );
    send(&kernel, 1, RfkillType::Wlan, RfkillOp::Add, true, false);
    let roots = Roots::new(dir.join("sys"), dir.join("dev"));
    let rfkill = Rfkill::from_fd(ours, &roots, true).unwrap();
    let radios = Radios::with(None, Some(rfkill));
    // What `rfkill_output::parse` gives for the same devices listed by `rfkill -J` (the P0 tests' listing).
    assert_eq!(
        radios.devices.get(),
        [
            device(0.0, "bluetooth", "hci0", false, false),
            device(1.0, "wlan", "phy0", true, false)
        ]
    );
    assert!(radios.available.get());
    assert!(!radios.airplane_mode.get());
    // Airplane mode: one CHANGE_ALL for every type, as `rfkill block all` writes it.
    radios.set_airplane_mode(true);
    let mut written = [0u8; 16];
    let length = rustix::io::read(&kernel, &mut written).unwrap();
    assert_eq!(
        written[..length],
        RfkillEvent {
            index: 0,
            kind: RfkillType::All,
            op: RfkillOp::ChangeAll,
            soft: true,
            hard: false
        }
        .encode()
    );
    // The kernel's answer: both blocked.
    send(
        &kernel,
        0,
        RfkillType::Bluetooth,
        RfkillOp::Change,
        true,
        false,
    );
    run_until(&event_loop, Duration::from_secs(5), "airplane mode", || {
        radios.airplane_mode.get()
    });
    assert_eq!(radios.last_error.get(), "");
    assert_eq!(radios.program, "rfkill");
}

#[test]
fn a_refused_write_is_logged_with_the_qmls_command() {
    let _event_loop = event_loop();
    let dir = test_dir("radios-refused");
    let (ours, kernel) = rustix::net::socketpair(
        AddressFamily::UNIX,
        SocketType::SEQPACKET,
        SocketFlags::CLOEXEC,
        None,
    )
    .unwrap();
    send(&kernel, 1, RfkillType::Wlan, RfkillOp::Add, false, false);
    let roots = Roots::new(dir.join("sys"), dir.join("dev"));
    // Read-only, as `/dev/rfkill` without the seat's access.
    let rfkill = Rfkill::from_fd(ours, &roots, false).unwrap();
    let radios = Radios::with(None, Some(rfkill));
    radios.set_airplane_mode(false);
    assert!(!radios.last_error.get().is_empty());
}

#[test]
fn the_command_line_path_runs_rfkill() {
    let event_loop = event_loop();
    let dir = test_dir("radios-program");
    let listing = r#"{"rfkilldevices": [{"id": 0, "type": "bluetooth", "device": "hci0", "soft": "unblocked", "hard": "unblocked"}, {"id": 1, "type": "wlan", "device": "phy0", "soft": "blocked", "hard": "unblocked"}]}"#;
    std::fs::write(dir.join("listing.json"), listing).unwrap();
    let rfkill = fixture_program(
        &dir,
        "rfkill",
        r#"case "$1" in -J) cat "$DIR/listing.json" ;; block|unblock) [ -e "$DIR/refuse" ] && { echo "rfkill: cannot open /dev/rfkill: Permission denied" >&2; exit 1; }; exit 0 ;; esac"#,
    );
    let radios = Radios::with(Some(rfkill.clone()), None);
    assert_eq!(radios.program, rfkill);
    run_until(&event_loop, Duration::from_secs(10), "the listing", || {
        !radios.devices.get().is_empty()
    });
    assert_eq!(radios.devices.get(), rfkill_output::parse(listing));
    radios.set_airplane_mode(true);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the change and the read after it",
        || program_log(&dir, "rfkill").len() >= 3,
    );
    assert_eq!(program_log(&dir, "rfkill")[..2], ["-J", "block all"]);
    std::fs::write(dir.join("refuse"), "").unwrap();
    radios.set_airplane_mode(false);
    run_until(&event_loop, Duration::from_secs(10), "the refusal", || {
        !radios.last_error.get().is_empty()
    });
    assert_eq!(
        radios.last_error.get(),
        "rfkill: cannot open /dev/rfkill: Permission denied"
    );
    // Watched: read at once, then every 2 s.
    let before = program_log(&dir, "rfkill").len();
    radios.watched.set(true);
    run_until(&event_loop, Duration::from_secs(5), "the poll", || {
        program_log(&dir, "rfkill").len() >= before + 2
    });
    radios.watched.set(false);
}
