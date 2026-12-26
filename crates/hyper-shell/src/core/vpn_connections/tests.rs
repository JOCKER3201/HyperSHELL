// hyper-shell, no QML counterpart: the tests of VpnConnections on the nmcli fallback (the QML's `nmcli connection
// up|down uuid`; the toggle rules of DankMaterialShell's toggleVpn as the QML file restates them).

use std::time::Duration;

use super::*;
use crate::core::nm_connections::test_support::{event_loop, program_log, run_until, test_dir};
use crate::core::nm_connections::tests::fixture_nmcli;
use crate::services::network::Network;

const OFFICE: &str = "0f8c1b2a-1111-4222-8333-000000000002";
const WG_HOME: &str = "0f8c1b2a-1111-4222-8333-000000000003";

fn vpn(dir: &std::path::Path) -> (Rc<NmConnections>, Rc<VpnConnections>) {
    let nm = NmConnections::with(Network::headless(), Some(fixture_nmcli(dir)));
    let vpn = VpnConnections::with(nm.clone());
    (nm, vpn)
}

/// Replaces the fixture's listing at once: a listing read by an nmcli still running from an earlier refresh sees the
/// old file or the new one, never an empty file in between (as `std::fs::write` would leave it for a moment, which
/// made a test take an empty listing for the new one under load).
fn replace_listing(dir: &std::path::Path, listing: &str) {
    let next = dir.join("listing.next");
    std::fs::write(&next, listing).unwrap();
    std::fs::rename(&next, dir.join("listing")).unwrap();
}

fn actions(dir: &std::path::Path) -> Vec<String> {
    program_log(dir, "nmcli")
        .into_iter()
        .filter(|line| line.starts_with("connection "))
        .collect()
}

#[test]
fn profiles_and_the_tile_toggle_follow_the_listing() {
    let event_loop = event_loop();
    let dir = test_dir("vpn-toggle");
    let (nm, vpn) = vpn(&dir);
    run_until(&event_loop, Duration::from_secs(10), "the listing", || {
        nm.known.get()
    });
    let names: Vec<String> = vpn
        .profiles
        .get()
        .iter()
        .map(|profile| profile.name.clone())
        .collect();
    assert_eq!(names, ["Office: VPN", "wg-home"]);
    assert!(vpn.connected.get());
    assert_eq!(vpn.summary.get().kind, SummaryKind::Connected);
    assert_eq!(vpn.summary.get().name, "wg-home");
    // The active profile is the one used last.
    assert_eq!(vpn.last_uuid.get(), WG_HOME);
    // A profile is up: the tile takes it down.
    vpn.toggle();
    assert!(vpn.busy.get());
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the disconnect",
        || !vpn.busy.get(),
    );
    assert_eq!(actions(&dir), [format!("connection down uuid {WG_HOME}")]);
    // Nothing up: the profile used last comes up, pending at once ("Connecting…").
    replace_listing(
        &dir,
        "Office\\: VPN:0f8c1b2a-1111-4222-8333-000000000002:vpn:no::1700000100\n\
         wg-home:0f8c1b2a-1111-4222-8333-000000000003:wireguard:no::1700000200\n",
    );
    vpn.refresh();
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the new listing",
        || !vpn.connected.get() && vpn.profiles.with(|profiles| profiles.len() == 2),
    );
    vpn.last_uuid.set(String::new());
    vpn.toggle();
    assert_eq!(vpn.pending_uuid.get(), WG_HOME, "the latest activation");
    assert!(vpn.connecting.get());
    assert_eq!(vpn.summary.get().kind, SummaryKind::Connecting);
    run_until(&event_loop, Duration::from_secs(10), "the connect", || {
        vpn.pending_uuid.get().is_empty()
    });
    assert_eq!(
        actions(&dir).last().unwrap(),
        &format!("connection up uuid {WG_HOME}")
    );
    assert_eq!(vpn.last_error.get(), "");
}

#[test]
fn a_rows_toggle_and_a_failure() {
    let event_loop = event_loop();
    let dir = test_dir("vpn-row");
    let (nm, vpn) = vpn(&dir);
    run_until(&event_loop, Duration::from_secs(10), "the listing", || {
        nm.known.get()
    });
    std::fs::write(dir.join("fail"), "no secrets").unwrap();
    vpn.toggle_profile(OFFICE);
    assert_eq!(vpn.pending_uuid.get(), OFFICE);
    // A second connect while one is pending is ignored.
    vpn.connect(WG_HOME);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the failed connect",
        || vpn.pending_uuid.get().is_empty(),
    );
    assert_eq!(vpn.last_error.get(), "Error: no secrets");
    assert_eq!(actions(&dir), [format!("connection up uuid {OFFICE}")]);
    // A row that is up goes down.
    std::fs::remove_file(dir.join("fail")).unwrap();
    vpn.toggle_profile(WG_HOME);
    assert_eq!(vpn.stopping.get(), [WG_HOME]);
    // Taps on a profile being taken down are ignored.
    vpn.toggle_profile(WG_HOME);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the disconnect",
        || vpn.stopping.get().is_empty(),
    );
    assert_eq!(
        actions(&dir).last().unwrap(),
        &format!("connection down uuid {WG_HOME}")
    );
    assert_eq!(actions(&dir).len(), 2);
}

#[test]
fn a_tap_while_pending_cancels_the_connect_without_an_error() {
    let event_loop = event_loop();
    let dir = test_dir("vpn-cancel");
    let (nm, vpn) = vpn(&dir);
    run_until(&event_loop, Duration::from_secs(10), "the listing", || {
        nm.known.get()
    });
    replace_listing(
        &dir,
        "Office\\: VPN:0f8c1b2a-1111-4222-8333-000000000002:vpn:no::1700000100\n",
    );
    vpn.refresh();
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the new listing",
        || !vpn.connected.get() && vpn.profiles.with(|profiles| profiles.len() == 1),
    );
    std::fs::write(dir.join("fail"), "cancelled").unwrap();
    vpn.connect(OFFICE);
    vpn.toggle();
    assert_eq!(vpn.stopping.get(), [OFFICE]);
    run_until(&event_loop, Duration::from_secs(10), "both actions", || {
        !vpn.busy.get()
    });
    assert_eq!(vpn.pending_uuid.get(), "");
    // The disconnect's own failure is reported; the cancelled connect's is not.
    assert_eq!(vpn.last_error.get(), "Error: cancelled");
    let connects = actions(&dir)
        .iter()
        .filter(|line| line.contains(" up "))
        .count();
    assert_eq!(connects, 1);
}

#[test]
fn native_connects_and_disconnects_through_networkmanager() {
    let Some(bus) = crate::services::fakes::private_bus("vpnnat") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = crate::services::fakes::nm::FakeNm::start(&bus);
    let event_loop = event_loop();
    let network = crate::services::network::tests::bound(&event_loop, &bus);
    let vpn = VpnConnections::with(NmConnections::with(network, None));
    let names: Vec<String> = vpn
        .profiles
        .get()
        .iter()
        .map(|profile| profile.name.clone())
        .collect();
    assert_eq!(names, ["Work VPN", "wg0"]);
    assert!(!vpn.connected.get());
    // The tile with nothing up: the profile used last (wg0's timestamp is the latest).
    vpn.toggle();
    assert_eq!(vpn.pending_uuid.get(), crate::services::fakes::nm::uuid(4));
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the activation",
        || vpn.pending_uuid.get().is_empty(),
    );
    let activation = &fake.calls_of("ActivateConnection")[0];
    let (profile, device, specific): (
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = activation.args();
    assert_eq!(
        (profile.as_str(), device.as_str(), specific.as_str()),
        (crate::services::fakes::nm::profile(4).as_str(), "/", "/")
    );
    assert_eq!(vpn.last_error.get(), "");
    // Taking down a profile that is not up: NetworkManager's service says so.
    vpn.disconnect(&crate::services::fakes::nm::uuid(3));
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the failed disconnect",
        || vpn.stopping.get().is_empty(),
    );
    assert!(!vpn.last_error.get().is_empty());
}
