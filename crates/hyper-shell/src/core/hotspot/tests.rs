// hyper-shell, no QML counterpart: the tests of Hotspot on the nmcli fallback: the QML's commands (expected argument
// lines from hyper-shell-logic's `nmcli_output` command builders, which the P0 tests check against the QML), the
// passphrase on nmcli's standard input only (the fixture compares it and writes only "match"), the restart while on,
// the default name when there is no profile.

use std::cell::RefCell;
use std::path::Path;
use std::time::Duration;

use super::*;
use crate::core::nm_connections::test_support::{event_loop, program_log, run_until, test_dir};
use crate::core::nm_connections::tests::fixture_nmcli;
use crate::services::network::{Network, NetworkDevice};

const HOTSPOT: &str = "0f8c1b2a-1111-4222-8333-000000000005";
const ADDED: &str = "0f8c1b2a-1111-4222-8333-000000000009";

/// The P0 tests' `nmcli device show` and `connection show <uuids>` outputs.
const DEVICES: &str = "GENERAL.DEVICE:eth0\nGENERAL.TYPE:ethernet\n\nGENERAL.DEVICE:wlan0\nGENERAL.TYPE:wifi\nWIFI-PROPERTIES.AP:yes\n\nGENERAL.DEVICE:p2p-dev-wlan0\nGENERAL.TYPE:wifi-p2p\n";
const MODES: &str = "connection.id:Cafe\nconnection.uuid:0f8c1b2a-1111-4222-8333-000000000004\n802-11-wireless.mode:infrastructure\n802-11-wireless.ssid:Cafe\n\nconnection.id:Hotspot\nconnection.uuid:0f8c1b2a-1111-4222-8333-000000000005\n802-11-wireless.mode:ap\n802-11-wireless.ssid:Hotspot_1234\n";

fn network_with_wifi() -> Rc<Network> {
    let network = Network::headless();
    network.devices.set(vec![NetworkDevice {
        id: "/org/freedesktop/NetworkManager/Devices/2".into(),
        interface: "wlan0".into(),
        kind: DeviceType::Wifi,
        connected: true,
        ap_capable: true,
        ..NetworkDevice::default()
    }]);
    network
}

fn hotspot(dir: &Path, listing: &str, modes: &str) -> (Rc<NmConnections>, Rc<Hotspot>) {
    let nmcli = fixture_nmcli(dir);
    std::fs::write(dir.join("listing"), listing).unwrap();
    std::fs::write(dir.join("modes"), modes).unwrap();
    std::fs::write(dir.join("devices"), DEVICES).unwrap();
    let nm = NmConnections::with(network_with_wifi(), Some(nmcli));
    let hotspot = Hotspot::with(nm.clone());
    (nm, hotspot)
}

fn actions(dir: &Path) -> Vec<String> {
    program_log(dir, "nmcli")
        .into_iter()
        .filter(|line| line.starts_with("connection ") && !line.starts_with("connection show"))
        .collect()
}

fn edits(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("edit.result"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

const LISTING: &str = "Cafe:0f8c1b2a-1111-4222-8333-000000000004:802-11-wireless:no::0\nHotspot:0f8c1b2a-1111-4222-8333-000000000005:802-11-wireless:no::0\n";
const LISTING_ON: &str = "Cafe:0f8c1b2a-1111-4222-8333-000000000004:802-11-wireless:no::0\nHotspot:0f8c1b2a-1111-4222-8333-000000000005:802-11-wireless:yes:activated:1700000400\n";

#[test]
fn the_profile_and_device_come_from_nmcli_and_a_new_name_goes_through_the_editor() {
    let event_loop = event_loop();
    let dir = test_dir("hotspot-configure");
    let (_nm, hotspot) = hotspot(&dir, LISTING, MODES);
    run_until(&event_loop, Duration::from_secs(10), "the profile", || {
        hotspot.configured.get()
    });
    assert_eq!(hotspot.ap_device.get(), "wlan0");
    assert!(hotspot.supported.get());
    assert_eq!(
        hotspot.profile.get(),
        Some(ApProfile {
            name: "Hotspot".into(),
            uuid: HOTSPOT.into(),
            ssid: "Hotspot_1234".into()
        })
    );
    assert!(!hotspot.enabled.get() && !hotspot.activating.get());
    assert_eq!(hotspot.ssid.get(), "Hotspot_1234");
    // The new passphrase only on the editor's standard input.
    std::fs::write(
        dir.join("expected-edit"),
        nmcli_output::hotspot_secret_script("password123"),
    )
    .unwrap();
    let result: Rc<RefCell<Option<bool>>> = Rc::default();
    {
        let result = result.clone();
        hotspot.configure(
            "MyHotspot",
            Secret::copy_from("password123"),
            Some(Box::new(move |ok| *result.borrow_mut() = Some(ok))),
        );
    }
    assert!(hotspot.busy.get());
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the configuration",
        || result.borrow().is_some(),
    );
    assert_eq!(*result.borrow(), Some(true));
    assert_eq!(
        actions(&dir),
        [
            nmcli_output::hotspot_modify_command("nmcli", HOTSPOT, "MyHotspot")[1..].join(" "),
            nmcli_output::edit_command("nmcli", HOTSPOT)[1..].join(" "),
        ]
    );
    assert_eq!(edits(&dir), ["match"]);
    assert!(
        !program_log(&dir, "nmcli")
            .iter()
            .any(|line| line.contains("password123")),
        "the passphrase is on no command line"
    );
    // Invalid values: nothing runs.
    let invalid: Rc<RefCell<Option<bool>>> = Rc::default();
    {
        let invalid = invalid.clone();
        hotspot.configure(
            &"x".repeat(33),
            Secret::copy_from("password123"),
            Some(Box::new(move |ok| *invalid.borrow_mut() = Some(ok))),
        );
    }
    assert_eq!(*invalid.borrow(), Some(false));
    assert_eq!(hotspot.last_error.get(), "invalid name or passphrase");
    hotspot.configure("Fine", Secret::copy_from("short"), None);
    assert_eq!(hotspot.last_error.get(), "invalid name or passphrase");
    assert_eq!(actions(&dir).len(), 2);
    // On and off.
    hotspot.set_enabled(true);
    run_until(&event_loop, Duration::from_secs(10), "the start", || {
        !hotspot.busy.get()
    });
    assert_eq!(actions(&dir)[2], format!("connection up uuid {HOTSPOT}"));
    // The secrets for the details.
    std::fs::write(dir.join("ssid"), "Hotspot_1234").unwrap();
    std::fs::write(dir.join("psk"), "secretpass").unwrap();
    let secrets: Rc<RefCell<Option<(String, String)>>> = Rc::default();
    {
        let secrets = secrets.clone();
        hotspot.load_secrets(Box::new(move |loaded| {
            *secrets.borrow_mut() = Some((loaded.ssid, loaded.password.expose().to_owned()));
        }));
    }
    run_until(&event_loop, Duration::from_secs(10), "the secrets", || {
        secrets.borrow().is_some()
    });
    assert_eq!(
        *secrets.borrow(),
        Some(("Hotspot_1234".to_owned(), "secretpass".to_owned()))
    );
}

/// `onWifiDeviceChanged`: a Wi-Fi device that appears after the singleton was made has its capability read.
#[test]
fn a_wifi_device_that_appears_later_is_read() {
    let event_loop = event_loop();
    let dir = test_dir("hotspot-late-device");
    let nmcli = fixture_nmcli(&dir);
    std::fs::write(dir.join("listing"), LISTING).unwrap();
    std::fs::write(dir.join("modes"), MODES).unwrap();
    std::fs::write(dir.join("devices"), DEVICES).unwrap();
    let network = Network::headless();
    let nm = NmConnections::with(network.clone(), Some(nmcli));
    let hotspot = Hotspot::with(nm.clone());
    run_until(&event_loop, Duration::from_secs(10), "the listing", || {
        nm.known.get()
    });
    assert!(!hotspot.supported.get());
    assert!(
        !program_log(&dir, "nmcli")
            .iter()
            .any(|line| line.ends_with("device show")),
        "no device read without a Wi-Fi device"
    );
    network.devices.set(network_with_wifi().devices.get());
    run_until(&event_loop, Duration::from_secs(10), "the device", || {
        hotspot.supported.get()
    });
    assert_eq!(hotspot.ap_device.get(), "wlan0");
}

#[test]
fn a_new_configuration_restarts_a_running_hotspot() {
    let event_loop = event_loop();
    let dir = test_dir("hotspot-restart");
    let (_nm, hotspot) = hotspot(&dir, LISTING_ON, MODES);
    run_until(&event_loop, Duration::from_secs(10), "the profile", || {
        hotspot.enabled.get()
    });
    std::fs::write(
        dir.join("expected-edit"),
        nmcli_output::hotspot_secret_script("another pass"),
    )
    .unwrap();
    let result: Rc<RefCell<Option<bool>>> = Rc::default();
    {
        let result = result.clone();
        hotspot.configure(
            "Renamed",
            Secret::copy_from("another pass"),
            Some(Box::new(move |ok| *result.borrow_mut() = Some(ok))),
        );
    }
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the configuration",
        || result.borrow().is_some(),
    );
    assert_eq!(*result.borrow(), Some(true));
    assert_eq!(
        actions(&dir),
        [
            format!("connection modify uuid {HOTSPOT} 802-11-wireless.ssid Renamed"),
            format!("connection edit uuid {HOTSPOT}"),
            format!("connection up uuid {HOTSPOT}"),
        ]
    );
    assert_eq!(edits(&dir), ["match"]);
}

#[test]
fn turning_on_without_a_profile_makes_the_default_one_first() {
    let event_loop = event_loop();
    let dir = test_dir("hotspot-default");
    let listing = "Cafe:0f8c1b2a-1111-4222-8333-000000000004:802-11-wireless:no::0\n";
    let modes = "connection.id:Cafe\nconnection.uuid:0f8c1b2a-1111-4222-8333-000000000004\n802-11-wireless.mode:infrastructure\n802-11-wireless.ssid:Cafe\n";
    let (nm, hotspot) = hotspot(&dir, listing, modes);
    run_until(&event_loop, Duration::from_secs(10), "the device", || {
        hotspot.ap_device.get() == "wlan0" && nm.known.get()
    });
    // `connection add` makes the profile as nmcli would: listed, in access point mode.
    let nmcli = dir.join("nmcli");
    let script = std::fs::read_to_string(&nmcli).unwrap().replace(
        r#""connection add "*) echo"#,
        r#""connection add "*) printf 'Hotspot:0f8c1b2a-1111-4222-8333-000000000009:802-11-wireless:no::0\n' >> "$DIR/listing"; printf '\nconnection.id:Hotspot\nconnection.uuid:0f8c1b2a-1111-4222-8333-000000000009\n802-11-wireless.mode:ap\n802-11-wireless.ssid:%s\n' "${12}" >> "$DIR/modes"; echo"#,
    );
    // A new file renamed over the program (it may be running: writing it in place fails with ETXTBSY).
    let replacement = dir.join("nmcli.new");
    std::fs::write(&replacement, script).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&replacement, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::rename(&replacement, &nmcli).unwrap();
    std::fs::write(dir.join("expected-edit"), "unknowable\n").unwrap();
    assert!(!hotspot.configured.get());
    hotspot.set_enabled(true);
    run_until(&event_loop, Duration::from_secs(15), "the start", || {
        actions(&dir)
            .iter()
            .any(|line| line.starts_with("connection up"))
    });
    let actions = actions(&dir);
    let add = &actions[0];
    let words: Vec<&str> = add.split(' ').collect();
    // nmcliOutput.hotspotAddCommand with the device and "Hotspot_" and four digits.
    assert_eq!(
        &words[..11],
        [
            "connection",
            "add",
            "type",
            "wifi",
            "ifname",
            "wlan0",
            "con-name",
            "Hotspot",
            "autoconnect",
            "no",
            "ssid"
        ]
    );
    let ssid = words[11];
    assert!(
        ssid.len() == 12
            && ssid.starts_with("Hotspot_")
            && ssid[8..].bytes().all(|byte| byte.is_ascii_digit()),
        "{ssid}"
    );
    assert_eq!(
        &words[12..],
        ["802-11-wireless.mode", "ap", "ipv4.method", "shared"]
    );
    assert_eq!(actions[1], format!("connection edit uuid {ADDED}"));
    assert_eq!(actions[2], format!("connection up uuid {ADDED}"));
    assert_eq!(
        edits(&dir),
        ["mismatch"],
        "a random passphrase went to the editor"
    );
}

#[test]
fn native_configuration_start_and_secrets_through_networkmanager() {
    let Some(bus) = crate::services::fakes::private_bus("hsnative") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = crate::services::fakes::nm::FakeNm::start(&bus);
    let event_loop = event_loop();
    let network = crate::services::network::tests::bound(&event_loop, &bus);
    let hotspot = Hotspot::with(NmConnections::with(network, None));
    run_until(&event_loop, Duration::from_secs(10), "the profile", || {
        hotspot.configured.get()
    });
    assert_eq!(hotspot.ap_device.get(), "wlan0");
    assert!(hotspot.supported.get());
    assert_eq!(
        hotspot.profile.get(),
        Some(ApProfile {
            name: "Hotspot".into(),
            uuid: crate::services::fakes::nm::uuid(5),
            ssid: "Hotspot_1234".into()
        })
    );
    assert!(!hotspot.enabled.get());
    let result: Rc<RefCell<Option<bool>>> = Rc::default();
    {
        let result = result.clone();
        hotspot.configure(
            "MyHotspot",
            Secret::copy_from("password123"),
            Some(Box::new(move |ok| *result.borrow_mut() = Some(ok))),
        );
    }
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the configuration",
        || result.borrow().is_some(),
    );
    assert_eq!(*result.borrow(), Some(true));
    let update = &fake.calls_of("Update")[0];
    assert_eq!(update.path, crate::services::fakes::nm::profile(5));
    let (settings,): (crate::services::fakes::nm::SettingsMap,) = update.args();
    let ssid: Vec<u8> = settings["802-11-wireless"]["ssid"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(ssid, b"MyHotspot");
    let psk = String::try_from(
        settings["802-11-wireless-security"]["psk"]
            .try_clone()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(psk, "password123");
    hotspot.set_enabled(true);
    run_until(&event_loop, Duration::from_secs(10), "the start", || {
        fake.count("ActivateConnection") == 1
    });
    let (profile, device, _specific): (
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = fake.calls_of("ActivateConnection")[0].args();
    assert_eq!(
        (profile.as_str(), device.as_str()),
        (
            crate::services::fakes::nm::profile(5).as_str(),
            crate::services::fakes::nm::device(2).as_str()
        )
    );
    let secrets: Rc<RefCell<Option<(String, String)>>> = Rc::default();
    {
        let secrets = secrets.clone();
        hotspot.load_secrets(Box::new(move |loaded| {
            *secrets.borrow_mut() = Some((loaded.ssid, loaded.password.expose().to_owned()));
        }));
    }
    run_until(&event_loop, Duration::from_secs(10), "the secrets", || {
        secrets.borrow().is_some()
    });
    // The fixture's GetSecrets answer (the SSID is the profile's, renamed above or not yet re-read).
    let (ssid, password) = secrets.borrow().clone().unwrap();
    assert_eq!(password, "secretpass");
    assert!(ssid == "MyHotspot" || ssid == "Hotspot_1234", "{ssid}");
}
