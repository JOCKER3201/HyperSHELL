// hyper-shell, no QML counterpart: the tests of NmConnections. The nmcli fallback against a fixture nmcli printing the
// listing of hyper-shell-logic's `nmcli_output` tests (the QML's nmcliOutput.js tests); the expected list is what
// `nmcli_output::connections` gives for that text.

use std::time::Duration;

use hyper_shell_logic::core::nmcli_output;

use super::test_support::{event_loop, fixture_program, program_log, run_for, run_until, test_dir};
use super::*;
use crate::services::network::Network;

/// The listing of the P0 tests (nmcli's terse output, a ":" escaped).
pub(crate) const LISTING: &str = "Wired connection 1:0f8c1b2a-1111-4222-8333-000000000001:802-3-ethernet:yes:activated:1700000300
Office\\: VPN:0f8c1b2a-1111-4222-8333-000000000002:vpn:no::1700000100
wg-home:0f8c1b2a-1111-4222-8333-000000000003:wireguard:yes:activated:1700000200
Cafe:0f8c1b2a-1111-4222-8333-000000000004:802-11-wireless:no::0
";

/// A fixture nmcli: the listing from `$DIR/listing`, the modes from `$DIR/modes`, the devices from `$DIR/devices`,
/// the hotspot's secrets, `connection add` naming a new profile, `connection edit` checking its standard input against
/// `$DIR/expected-edit` (writing only "match" or "mismatch"), `up`/`down` failing while `$DIR/fail` exists.
pub(crate) fn fixture_nmcli(dir: &std::path::Path) -> String {
    std::fs::write(dir.join("listing"), LISTING).unwrap();
    fixture_program(
        dir,
        "nmcli",
        r#"case "$*" in
"-t -f NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP connection show") cat "$DIR/listing" ;;
"-t -f connection.id,connection.uuid,802-11-wireless.mode,802-11-wireless.ssid connection show"*) cat "$DIR/modes" 2>/dev/null ;;
"-t -f GENERAL.DEVICE,GENERAL.TYPE,WIFI-PROPERTIES.AP device show") cat "$DIR/devices" 2>/dev/null ;;
"-s -t -f 802-11-wireless.ssid,802-11-wireless-security.psk connection show uuid "*) printf '802-11-wireless.ssid:%s\n802-11-wireless-security.psk:%s\n' "$(cat "$DIR/ssid")" "$(cat "$DIR/psk")" ;;
"connection add "*) echo "Connection 'Hotspot' (0f8c1b2a-1111-4222-8333-000000000009) successfully added." ;;
"connection modify "*) exit 0 ;;
"connection edit "*) if cat | cmp -s - "$DIR/expected-edit"; then echo match >> "$DIR/edit.result"; else echo mismatch >> "$DIR/edit.result"; fi ;;
"connection up "*|"connection down "*) if [ -e "$DIR/fail" ]; then echo "Error: $(cat "$DIR/fail")" >&2; exit 4; fi ;;
*) echo "unexpected: $*" >&2; exit 2 ;;
esac"#,
    )
}

#[test]
fn the_nmcli_listing_is_read_as_the_qml_reads_it() {
    let event_loop = event_loop();
    let dir = test_dir("nm-list");
    let nmcli = fixture_nmcli(&dir);
    let nm = NmConnections::with(Network::headless(), Some(nmcli.clone()));
    assert_eq!(nm.program, nmcli);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the first listing",
        || nm.known.get(),
    );
    assert_eq!(nm.list.get(), nmcli_output::connections(LISTING));
    assert_eq!(
        program_log(&dir, "nmcli"),
        ["-t -f NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP connection show"]
    );
    // Watched: read at once, then every 3 s; hurried: every second.
    assert!(!nm.watched.get() && !nm.hurried.get());
    nm.set_watched("vpn", true);
    run_until(
        &event_loop,
        Duration::from_secs(5),
        "the read on watching",
        || program_log(&dir, "nmcli").len() == 2,
    );
    nm.set_hurried("hotspot", true);
    assert!(nm.watched.get() && nm.hurried.get());
    run_for(&event_loop, Duration::from_millis(2300));
    let hurried_reads = program_log(&dir, "nmcli").len();
    assert!(
        hurried_reads >= 3,
        "{hurried_reads} reads in 2.3 s while hurried"
    );
    nm.set_watched("vpn", false);
    nm.set_hurried("hotspot", false);
    assert!(!nm.watched.get() && !nm.hurried.get());
    run_for(&event_loop, Duration::from_millis(200));
    let settled = program_log(&dir, "nmcli").len();
    run_for(&event_loop, Duration::from_millis(1500));
    assert_eq!(
        program_log(&dir, "nmcli").len(),
        settled,
        "no reads while nobody watches"
    );
}

#[test]
fn a_refresh_during_a_read_reads_once_more_after_it() {
    let event_loop = event_loop();
    let dir = test_dir("nm-pending");
    let nmcli = fixture_nmcli(&dir);
    let nm = NmConnections::with(Network::headless(), Some(nmcli));
    nm.refresh();
    nm.refresh();
    run_until(&event_loop, Duration::from_secs(10), "both reads", || {
        program_log(&dir, "nmcli").len() == 2
    });
    run_for(&event_loop, Duration::from_millis(300));
    assert_eq!(
        program_log(&dir, "nmcli").len(),
        2,
        "two refreshes during one read: one more read"
    );
}

#[test]
fn nothing_is_read_before_networkmanagers_presence_is_known() {
    let network = Network::headless();
    network.settled.set(false);
    let nm = NmConnections::with(network.clone(), None);
    assert!(matches!(nm.backend(), NmBackend::Unsettled));
    network.settled.set(true);
    assert!(matches!(nm.backend(), NmBackend::Nmcli(program) if program == "nmcli"));
}

#[test]
fn the_native_listing_is_what_nmcli_lists_for_the_same_profiles() {
    let Some(bus) = crate::services::fakes::private_bus("nmlist") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let _fake = crate::services::fakes::nm::FakeNm::start(&bus);
    let event_loop = event_loop();
    let network = crate::services::network::tests::bound(&event_loop, &bus);
    let nm = NmConnections::with(network, None);
    assert!(matches!(nm.backend(), NmBackend::Native(_)));
    assert!(nm.known.get());
    // What nmcli itself lists for the same profiles (the system's tool against the fake, never the real
    // NetworkManager), read with the QML's parser; when nmcli is missing or cannot read the fake, the rows as nmcli has
    // been observed to order them (the profile with the default route first, then the other active ones and then the
    // rest by name; inactive rows have no state).
    let uuid = crate::services::fakes::nm::uuid;
    let observed = format!(
        "Wired connection 1:{}:802-3-ethernet:yes:activated:1700000050\n\
         Home:{}:802-11-wireless:yes:activated:1700000000\n\
         Hotspot:{}:802-11-wireless:no::0\n\
         Work VPN:{}:vpn:no::1700000100\n\
         wg0:{}:wireguard:no::1700000200\n",
        uuid(2),
        uuid(1),
        uuid(5),
        uuid(3),
        uuid(4)
    );
    let listing = nmcli_listing(bus.address()).unwrap_or(observed);
    assert_eq!(nm.list.get(), nmcli_output::connections(&listing));
}

/// `nmcli -t -f NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP connection show` against the bus at `address` (cleared
/// environment, `DBUS_SYSTEM_BUS_ADDRESS` only), bounded by 10 s; `None` when nmcli is missing or fails.
fn nmcli_listing(address: &str) -> Option<String> {
    let nmcli = std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join("nmcli"))
        .find(|candidate| candidate.is_file())?;
    let mut command = std::process::Command::new(nmcli);
    command
        .args([
            "-t",
            "-f",
            "NAME,UUID,TYPE,ACTIVE,STATE,TIMESTAMP",
            "connection",
            "show",
        ])
        .env_clear()
        .env("DBUS_SYSTEM_BUS_ADDRESS", address)
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    hypertk::core::reset_mask_in_child(&mut command);
    let mut child = command.spawn().ok()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while child.try_wait().ok()?.is_none() {
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            println!("skipped the nmcli cross-check: nmcli did not answer");
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        println!("skipped the nmcli cross-check: nmcli cannot read the fake");
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}
