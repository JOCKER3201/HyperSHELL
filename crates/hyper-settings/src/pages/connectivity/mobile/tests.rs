// hyper-shell, no QML counterpart: tests of the Mobile Network page (docs/SETTINGS.md section 5.9): its rows from values
// written by hand, and its state against a fake ModemManager and a fake NetworkManager on one private bus standing in
// for the system bus. The expected values come from ModemManager's interface descriptions the fake is written from
// (property names and types, method signatures), NetworkManager's `nm-settings-dbus(5)` (the `gsm` setting's keys) and
// the fixture (an LTE modem `cdc-wdm0` with a ready SIM, registered on its home network).
//
// Owner: settings-connectivity.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::Duration;

use hypertk_dbus::testing::PrivateBus;
use hypertk_svc_network::{Ip4Address, NetworkManager};

use super::*;
use crate::pages::connectivity::fake_modem::{self as mm, FakeModem};
use crate::pages::connectivity::fake_nm::{self as nm, FakeNm};
use crate::pages::connectivity::modem::{Registration, SimInfo};
use crate::pages::connectivity::test_support::{
    Answer, FakeUi, bus_tag, event_loop, run_for, run_until, services,
};

// ---- the rows ---------------------------------------------------------------------------------------------------------

fn modem() -> ModemInfo {
    ModemInfo {
        path: "/m/0".to_owned(),
        manufacturer: "Acme".to_owned(),
        model: "LTE-1".to_owned(),
        revision: "FW 1.2".to_owned(),
        imei: "353000000000001".to_owned(),
        primary_port: "cdc-wdm0".to_owned(),
        ports: vec!["cdc-wdm0".to_owned(), "wwan0".to_owned()],
        state: modem::ModemState::Registered,
        lock: Lock::None,
        retries: None,
        signal: 72,
        access: 1 << 14,
        operator: "Example Mobile".to_owned(),
        operator_code: "26001".to_owned(),
        registration: Registration::Home,
        numbers: vec!["+15550100".to_owned()],
        sim: Some(SimInfo {
            path: "/s/0".to_owned(),
            operator: "Example Mobile".to_owned(),
        }),
        supported_modes: vec![(14, 8), (14, 4), (8, 0)],
        current_modes: (14, 8),
    }
}

fn device(state: DeviceState) -> ModemDevice {
    ModemDevice {
        path: "/d/3".to_owned(),
        interface: "cdc-wdm0".to_owned(),
        ip_interface: "wwan0".to_owned(),
        state,
        ip4: Vec::new(),
        profiles: vec!["/p/8".to_owned()],
        profile: Some("/p/8".to_owned()),
    }
}

fn profile() -> MobileProfile {
    MobileProfile {
        path: "/p/8".to_owned(),
        uuid: "u8".to_owned(),
        name: "Example".to_owned(),
        apn: "internet".to_owned(),
        username: String::new(),
        home_only: true,
        autoconnect: true,
        active: false,
    }
}

fn row<'a>(rows: &'a [RowData], what: &str) -> &'a RowData {
    rows.iter()
        .find(|row| row.key.starts_with(&format!("{what}:")))
        .unwrap_or_else(|| panic!("no row {what}"))
}

#[test]
fn a_modems_card_has_the_rows_of_gnomes_panel_and_dmss_switch() {
    let rows = modem_rows(
        &modem(),
        Some(&device(DeviceState::Disconnected)),
        Some(&profile()),
        true,
    );
    let keys: Vec<_> = rows
        .iter()
        .map(|row| row.key.split(':').next().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "data", "signal", "network", "sim", "roaming", "apn", "mode", "number", "imei",
            "device", "firmware"
        ]
    );
    let first = &rows[0];
    assert_eq!(first.title, "Acme LTE-1");
    assert_eq!(first.hint, "Registered • 4G (LTE)");
    assert_eq!(
        first.trailing,
        [Trail::Toggle {
            id: "data",
            on: false,
            enabled: true
        }]
    );
    assert_eq!(row(&rows, "signal").hint, "72 %");
    assert_eq!(
        row(&rows, "network").hint,
        "Example Mobile • 4G (LTE) • Home network"
    );
    assert_eq!(row(&rows, "sim").hint, "Ready • Example Mobile");
    assert_eq!(row(&rows, "apn").hint, "internet");
    assert_eq!(row(&rows, "mode").hint, "2G, 3G and 4G, 4G preferred");
    assert_eq!(row(&rows, "number").hint, "+15550100");
    assert_eq!(row(&rows, "imei").hint, "353000000000001");
    assert_eq!(row(&rows, "firmware").hint, "FW 1.2");
}

#[test]
fn data_roaming_is_the_opposite_of_the_profiles_home_only_and_needs_a_profile() {
    let on = modem_rows(
        &modem(),
        Some(&device(DeviceState::Disconnected)),
        Some(&profile()),
        true,
    );
    // `gsm.home-only` true: no data while roaming, so the switch is off.
    assert_eq!(
        row(&on, "roaming").trailing,
        [Trail::Toggle {
            id: "roaming",
            on: false,
            enabled: true
        }]
    );
    let mut roaming = profile();
    roaming.home_only = false;
    let rows = modem_rows(
        &modem(),
        Some(&device(DeviceState::Disconnected)),
        Some(&roaming),
        true,
    );
    assert!(matches!(
        row(&rows, "roaming").trailing[0],
        Trail::Toggle { on: true, .. }
    ));
    // No profile: the switch is off and says why; the access point button offers to set one up.
    let rows = modem_rows(
        &modem(),
        Some(&device(DeviceState::Disconnected)),
        None,
        true,
    );
    assert!(matches!(
        row(&rows, "roaming").trailing[0],
        Trail::Toggle {
            on: false,
            enabled: false,
            ..
        }
    ));
    assert_eq!(
        row(&rows, "roaming").hint,
        "Set the access point name first"
    );
    assert_eq!(row(&rows, "apn").hint, "Not set");
    assert!(matches!(
        &row(&rows, "apn").trailing[0],
        Trail::Button { label, enabled: true, .. } if label == "Set up…"
    ));
}

#[test]
fn the_switch_follows_the_device_and_says_why_it_cannot_be_used() {
    let connected = {
        let mut connected = device(DeviceState::Activated);
        connected.ip4 = vec![Ip4Address {
            address: Ipv4Addr::new(10, 20, 30, 40),
            prefix: 30,
        }];
        connected
    };
    let rows = modem_rows(&modem(), Some(&connected), Some(&profile()), true);
    assert_eq!(rows[0].hint, "Registered • 4G (LTE) • 10.20.30.40");
    assert!(rows[0].selected && !rows[0].busy);
    assert!(matches!(
        rows[0].trailing[0],
        Trail::Toggle { on: true, .. }
    ));
    let rows = modem_rows(
        &modem(),
        Some(&device(DeviceState::Prepare)),
        Some(&profile()),
        true,
    );
    assert!(rows[0].busy);
    assert!(matches!(
        rows[0].trailing[0],
        Trail::Toggle { on: true, .. }
    ));
    // NetworkManager does not manage the modem, or is not running, or the SIM is locked.
    let rows = modem_rows(&modem(), None, None, true);
    assert!(
        rows[0]
            .hint
            .ends_with("NetworkManager does not manage this modem")
    );
    assert!(matches!(
        rows[0].trailing[0],
        Trail::Toggle { enabled: false, .. }
    ));
    let rows = modem_rows(
        &modem(),
        Some(&device(DeviceState::Disconnected)),
        None,
        false,
    );
    assert!(rows[0].hint.ends_with("NetworkManager is not running"));
    let mut locked = modem();
    locked.lock = Lock::SimPin;
    locked.retries = Some(3);
    let rows = modem_rows(
        &locked,
        Some(&device(DeviceState::Disconnected)),
        Some(&profile()),
        true,
    );
    assert!(rows[0].hint.ends_with("Unlock the SIM card first"));
    assert!(matches!(
        rows[0].trailing[0],
        Trail::Toggle { enabled: false, .. }
    ));
    assert_eq!(row(&rows, "sim").hint, "PIN needed (3 attempts left)");
    assert!(matches!(
        &row(&rows, "sim").trailing[0],
        Trail::Button { id: "unlock", .. }
    ));
}

#[test]
fn the_mode_button_needs_a_choice_and_the_optional_rows_leave_when_the_modem_has_nothing() {
    let mut plain = modem();
    plain.supported_modes = vec![(8, 0)];
    plain.numbers.clear();
    plain.imei.clear();
    plain.revision.clear();
    let rows = modem_rows(&plain, None, None, true);
    assert!(matches!(
        row(&rows, "mode").trailing[0],
        Trail::Button { enabled: false, .. }
    ));
    let keys: Vec<_> = rows
        .iter()
        .map(|row| row.key.split(':').next().unwrap())
        .collect();
    assert!(!keys.contains(&"number") && !keys.contains(&"imei") && !keys.contains(&"firmware"));
}

#[test]
fn a_modem_belongs_to_the_device_that_has_one_of_its_ports() {
    let a = device(DeviceState::Disconnected);
    let mut b = device(DeviceState::Disconnected);
    b.path = "/d/4".to_owned();
    b.interface = "ttyUSB2".to_owned();
    let mut second = modem();
    second.path = "/m/1".to_owned();
    second.primary_port = "ttyUSB2".to_owned();
    second.ports = vec!["ttyUSB2".to_owned()];
    let devices = [a, b];
    assert_eq!(
        device_of(&modem(), &devices, 2).map(|d| d.path.as_str()),
        Some("/d/3")
    );
    assert_eq!(
        device_of(&second, &devices, 2).map(|d| d.path.as_str()),
        Some("/d/4")
    );
    // One modem and one device that share no port name: they belong together.
    let mut odd = modem();
    odd.primary_port = "other".to_owned();
    odd.ports.clear();
    assert_eq!(
        device_of(&odd, &devices[..1], 1).map(|d| d.path.as_str()),
        Some("/d/3")
    );
    assert!(
        device_of(&odd, &devices, 2).is_none(),
        "two devices: no guessing"
    );
}

#[test]
fn the_saved_configurations_are_rows_the_active_one_selected_and_each_removable() {
    assert_eq!(profile_rows(&[])[0].title, "No saved configurations");
    let mut active = profile();
    active.active = true;
    let mut other = profile();
    other.path = "/p/9".to_owned();
    other.name = "Roaming SIM".to_owned();
    other.apn = String::new();
    let rows = profile_rows(&[active, other]);
    assert_eq!(rows[0].hint, "Active • internet • Home network only");
    assert_eq!(
        rows[1].hint,
        "Access point chosen by NetworkManager • Home network only"
    );
    assert!(rows[0].selected && !rows[0].clickable);
    assert!(rows[1].clickable);
    for row in &rows {
        assert_eq!(
            row.trailing,
            [Trail::Icon {
                id: "remove",
                icon: "delete",
                name: "Remove configuration",
                enabled: true
            }]
        );
    }
}

#[test]
fn the_access_point_form_starts_from_the_profile_and_wants_a_name() {
    let form = apn_form(&modem(), Some(&profile()));
    let labels: Vec<_> = form.fields.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["Access point name", "User name", "Password"]);
    assert!(matches!(
        &form.fields[0].kind,
        crate::pages::connectivity::form::FieldKind::Text { initial, .. } if initial == "internet"
    ));
    let answers = |apn: &str| {
        vec![
            FormValue::Text(apn.to_owned()),
            FormValue::Text(" alice ".to_owned()),
            FormValue::Secret(Secret::copy_from("pw")),
        ]
    };
    assert_eq!(
        apn_request("/d/3", None, &modem(), answers("  ")).err(),
        Some("Enter the access point name.")
    );
    let request = apn_request("/d/3", Some(&profile()), &modem(), answers(" internet2 "))
        .ok()
        .unwrap();
    assert_eq!(
        (
            request.apn.as_str(),
            request.username.as_str(),
            request.name.as_str()
        ),
        ("internet2", "alice", "Example Mobile")
    );
    assert_eq!(request.profile.as_deref(), Some("/p/8"));
    assert_eq!(request.password.unwrap().expose(), "pw");
}

#[test]
fn the_mode_form_offers_what_the_modem_supports_and_starts_on_the_current_one() {
    let form = mode_form(&modem());
    let crate::pages::connectivity::form::FieldKind::Choice { options, initial } =
        &form.fields[0].kind
    else {
        panic!("a choice");
    };
    assert_eq!(
        options,
        &[
            "2G, 3G and 4G, 4G preferred",
            "2G, 3G and 4G, 3G preferred",
            "4G only"
        ]
    );
    assert_eq!(*initial, 0);
    let mut other = modem();
    other.current_modes = (8, 0);
    let form = mode_form(&other);
    assert!(matches!(
        form.fields[0].kind,
        crate::pages::connectivity::form::FieldKind::Choice { initial: 2, .. }
    ));
}

#[test]
fn the_page_has_its_two_lists_and_follows_modemmanager() {
    let page = page();
    assert_eq!((page.id, page.category), ("network/mobile", "network"));
    let ids: Vec<_> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["network/mobile/modems", "network/mobile/profiles"]);
    assert!(page.available.is_some());
}

// ---- the state against the fakes -------------------------------------------------------------------------------------

struct Rig {
    event_loop: hypertk::core::EventLoop,
    _bus: PrivateBus,
    modem: FakeModem,
    nm: FakeNm,
    ui: Rc<FakeUi>,
    net: Rc<NetworkState>,
    mobile: Rc<MobileState>,
}

impl Rig {
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
    }
}

/// The states attached to the fakes: `None` (and "skipped") without dbus-daemon.
fn rig(tag: &str, with_profile: bool) -> Option<Rig> {
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return None;
    };
    let nm_fake = FakeNm::start(&bus);
    let modem_fake = FakeModem::start(&bus);
    mm::add_modem_device(&nm_fake, with_profile);
    let event_loop = event_loop();
    let (services, _) = services(tag, &event_loop);
    let ui = FakeUi::new();
    let net = NetworkState::new(services.clone(), ui.clone());
    let system = event_loop
        .block_on(bus.connect())
        .expect("the loop")
        .expect("the private bus");
    net.attach(
        NetworkManager::new(&system).expect("the service"),
        Some(system.clone()),
    );
    let mobile = MobileState::new(services, ui.clone(), net.clone());
    let manager = ObjectManager::new(&system, MM_NAME, MM_PATH).expect("the object manager");
    mobile.attach(manager, system, true);
    let rig = Rig {
        event_loop,
        _bus: bus,
        modem: modem_fake,
        nm: nm_fake,
        ui,
        net,
        mobile,
    };
    rig.wait("the modem and its device", || {
        rig.mobile.modems.with(|modems| modems.len() == 1)
            && rig.net.view.with(|view| view.modems.len() == 1)
    });
    Some(rig)
}

#[test]
fn the_state_reads_the_modem_from_modemmanager() {
    let Some(rig) = rig("mobile-read", true) else {
        return;
    };
    assert_eq!(rig.mobile.availability.get(), Availability::Available);
    let modems = rig.mobile.modems.get();
    let modem = &modems[0];
    assert_eq!(modem.path, mm::MODEM0);
    assert_eq!(modem.name(), "Acme LTE-1");
    assert_eq!(modem.revision, "FW 1.2");
    assert_eq!(modem.imei, "353000000000001");
    assert_eq!(modem.primary_port, "cdc-wdm0");
    assert_eq!(modem.ports, ["cdc-wdm0", "wwan0"]);
    assert_eq!(modem.state, modem::ModemState::Registered);
    assert_eq!(modem.lock, Lock::None);
    assert_eq!(modem.signal, 72);
    assert_eq!(modem.access, 1 << 14);
    assert_eq!(modem.operator, "Example Mobile");
    assert_eq!(modem.operator_code, "26001");
    assert_eq!(modem.registration, Registration::Home);
    assert_eq!(modem.numbers, ["+15550100"]);
    assert_eq!(
        modem.sim,
        Some(SimInfo {
            path: mm::SIM0.to_owned(),
            operator: "Example Mobile".to_owned()
        })
    );
    assert_eq!(modem.supported_modes, [(14, 8), (14, 4), (8, 0)]);
    assert_eq!(modem.current_modes, (14, 8));
    // NetworkManager's side: the device and the profile with the `gsm` keys.
    let view = rig.net.view.get();
    assert!(view.kinds.cellular);
    let device = &view.modems[0];
    assert_eq!(
        (device.interface.as_str(), device.ip_interface.as_str()),
        ("cdc-wdm0", "wwan0")
    );
    assert_eq!(device.profile.as_deref(), Some(nm::profile(8).as_str()));
    let profile = &view.mobile_profiles[0];
    assert_eq!(
        (
            profile.name.as_str(),
            profile.apn.as_str(),
            profile.home_only,
            profile.autoconnect
        ),
        ("Example", "internet", true, false)
    );
    assert!(device_of(modem, &view.modems, 1).is_some());
}

#[test]
fn what_modemmanager_announces_reaches_the_state() {
    let Some(rig) = rig("mobile-follow", true) else {
        return;
    };
    rig.modem.set_property(
        mm::MODEM0,
        mm::MODEM,
        "SignalQuality",
        mm::ov((31u32, true)),
    );
    rig.wait("the signal", || {
        rig.mobile.modems.with(|m| m[0].signal == 31)
    });
    // The registration changes to roaming: the operator, the state, the technology follow.
    rig.modem.set_property(
        mm::MODEM0,
        mm::MODEM_3GPP,
        "RegistrationState",
        mm::ov(5u32),
    );
    rig.modem.set_property(
        mm::MODEM0,
        mm::MODEM,
        "AccessTechnologies",
        mm::ov(1u32 << 15),
    );
    rig.wait("the registration", || {
        rig.mobile
            .modems
            .with(|m| m[0].registration == Registration::Roaming && m[0].access == 1 << 15)
    });
    assert_eq!(
        rig.mobile.modems.with(|m| m[0].network_text()),
        "Example Mobile • 5G • Roaming"
    );
    // The modem goes away: the page says there is none.
    rig.modem.remove_object(mm::MODEM0);
    rig.wait("no modem", || {
        rig.mobile.availability.get() == Availability::Unavailable(NO_MODEM.to_owned())
    });
}

#[test]
fn without_modemmanager_or_a_modem_the_page_says_which() {
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = event_loop();
    let (services, _) = services("mobile-absent", &event_loop);
    let ui = FakeUi::new();
    let net = NetworkState::new(services.clone(), ui.clone());
    let system = event_loop
        .block_on(bus.connect())
        .expect("the loop")
        .expect("the private bus");
    let mobile = MobileState::new(services.clone(), ui.clone(), net.clone());
    assert_eq!(
        mobile.availability.get(),
        Availability::Unavailable(CONNECTING.to_owned())
    );
    // Nobody owns ModemManager's name.
    let owned = event_loop
        .block_on(name_has_owner(&system))
        .expect("the loop");
    assert!(!owned);
    mobile.attach(
        ObjectManager::new(&system, MM_NAME, MM_PATH).unwrap(),
        system.clone(),
        owned,
    );
    *mobile.owner_answered.borrow_mut() = true;
    mobile.refresh();
    assert_eq!(
        mobile.availability.get(),
        Availability::Unavailable(NO_MODEM_MANAGER.to_owned())
    );
    // ModemManager arrives without a modem: "No modem".
    let _fake = FakeModem::start_with(&bus, BTreeMap::new());
    run_until(&event_loop, Duration::from_secs(20), "ModemManager", || {
        mobile.availability.get() == Availability::Unavailable(NO_MODEM.to_owned())
    });
}

#[test]
fn mobile_data_is_switched_on_through_the_modems_profile_and_off_again() {
    let Some(rig) = rig("mobile-data", true) else {
        return;
    };
    rig.mobile.set_data(mm::MODEM0, true);
    rig.wait("the activation", || rig.nm.count("ActivateConnection") == 1);
    // The profile connects by itself from now on, and is activated on the modem's device.
    let (settings,): (nm::SettingsMap,) = rig.nm.calls_of("Update")[0].args();
    assert_eq!(rig.nm.calls_of("Update")[0].path, nm::profile(8));
    assert_eq!(
        bool::try_from(settings["connection"]["autoconnect"].try_clone().unwrap()).ok(),
        Some(true)
    );
    let (profile, device, _): (
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = rig.nm.calls_of("ActivateConnection")[0].args();
    assert_eq!(
        (profile.as_str(), device.as_str()),
        (nm::profile(8).as_str(), nm::device(3).as_str())
    );
    // Off: it stops connecting by itself and the device is disconnected.
    rig.mobile.set_data(mm::MODEM0, false);
    rig.wait("the disconnect", || rig.nm.count("Disconnect") == 1);
    assert_eq!(rig.nm.calls_of("Disconnect")[0].path, nm::device(3));
    let settings = rig.nm.profile_settings(&nm::profile(8)).unwrap();
    assert_eq!(
        bool::try_from(settings["connection"]["autoconnect"].try_clone().unwrap()).ok(),
        Some(false)
    );
    assert!(
        rig.ui.toasts.borrow().is_empty(),
        "{:?}",
        rig.ui.toasts.borrow()
    );
}

#[test]
fn data_roaming_is_written_as_the_opposite_of_home_only() {
    let Some(rig) = rig("mobile-roaming", true) else {
        return;
    };
    rig.mobile.set_roaming(mm::MODEM0, true);
    rig.wait("the update", || rig.nm.count("Update") == 1);
    let settings = rig.nm.profile_settings(&nm::profile(8)).unwrap();
    assert_eq!(
        bool::try_from(settings["gsm"]["home-only"].try_clone().unwrap()).ok(),
        Some(false),
        "roaming allowed: not home only"
    );
    // The rest of the profile is kept.
    assert_eq!(
        String::try_from(settings["gsm"]["apn"].try_clone().unwrap()).unwrap(),
        "internet"
    );
}

#[test]
fn the_access_point_of_a_modem_with_a_profile_is_changed_in_the_profile() {
    let Some(rig) = rig("mobile-apn", true) else {
        return;
    };
    rig.ui.answer(Some(vec![
        Answer::Text("internet.example"),
        Answer::Text("alice"),
        Answer::Secret("s3cret"),
    ]));
    rig.mobile.set_access_point(mm::MODEM0);
    rig.wait("the update", || rig.nm.count("Update") == 1);
    let settings = rig.nm.profile_settings(&nm::profile(8)).unwrap();
    let text = |key: &str| String::try_from(settings["gsm"][key].try_clone().unwrap()).unwrap();
    assert_eq!(text("apn"), "internet.example");
    assert_eq!(text("username"), "alice");
    assert_eq!(text("password"), "s3cret");
    assert_eq!(rig.nm.count("AddConnection"), 0);
    // The form started from the profile's own values.
    let forms = rig.ui.forms.borrow();
    assert!(matches!(
        &forms[0].fields[0].kind,
        crate::pages::connectivity::form::FieldKind::Text { initial, .. } if initial == "internet"
    ));
}

#[test]
fn a_modem_without_a_profile_makes_one_from_its_access_point_and_connects() {
    let Some(rig) = rig("mobile-new-profile", false) else {
        return;
    };
    // Mobile data on: the access point is asked first.
    rig.ui.answer(Some(vec![
        Answer::Text("web.example"),
        Answer::Text(""),
        Answer::Secret(""),
    ]));
    rig.mobile.set_data(mm::MODEM0, true);
    rig.wait("the activation", || rig.nm.count("ActivateConnection") == 1);
    let (settings,): (nm::SettingsMap,) = rig.nm.calls_of("AddConnection")[0].args();
    let text = |section: &str, key: &str| {
        String::try_from(settings[section][key].try_clone().unwrap()).unwrap()
    };
    assert_eq!(text("connection", "type"), "gsm");
    assert_eq!(text("connection", "id"), "Example Mobile");
    assert_eq!(text("gsm", "apn"), "web.example");
    assert!(!settings["gsm"].contains_key("username"));
    assert_eq!(text("ipv4", "method"), "auto");
    assert_eq!(text("ipv6", "method"), "auto");
    assert_eq!(
        bool::try_from(settings["connection"]["autoconnect"].try_clone().unwrap()).ok(),
        Some(true)
    );
}

#[test]
fn an_empty_access_point_name_is_refused_with_its_own_sentence() {
    let Some(rig) = rig("mobile-apn-empty", true) else {
        return;
    };
    rig.ui.answer(Some(vec![
        Answer::Text("  "),
        Answer::Text(""),
        Answer::Secret(""),
    ]));
    rig.mobile.set_access_point(mm::MODEM0);
    rig.wait("the message", || {
        rig.ui.last_toast().as_deref() == Some("Enter the access point name.")
    });
    run_for(&rig.event_loop, Duration::from_millis(200));
    assert_eq!(rig.nm.count("Update") + rig.nm.count("AddConnection"), 0);
}

#[test]
fn a_locked_sim_is_unlocked_with_its_pin_and_a_wrong_pin_says_so() {
    let Some(rig) = rig("mobile-unlock", true) else {
        return;
    };
    rig.modem
        .set_property(mm::MODEM0, mm::MODEM, "UnlockRequired", mm::ov(2u32));
    rig.modem
        .set_property(mm::MODEM0, mm::MODEM, "State", mm::ov(2i32));
    rig.wait("the lock", || {
        rig.mobile.modems.with(|m| m[0].lock == Lock::SimPin)
    });
    assert_eq!(
        rig.mobile.modems.with(|m| m[0].sim_text()),
        "PIN needed (3 attempts left)"
    );
    // A wrong PIN: ModemManager refuses, the snackbar says so, the SIM stays locked.
    rig.ui.answer(Some(vec![Answer::Secret("0000")]));
    rig.mobile.unlock(mm::MODEM0);
    rig.wait("the refusal", || {
        rig.ui
            .last_toast()
            .is_some_and(|toast| toast.starts_with("Could not unlock the SIM card"))
    });
    assert_eq!(rig.mobile.modems.with(|m| m[0].lock), Lock::SimPin);
    // The right one.
    rig.ui.answer(Some(vec![Answer::Secret("1234")]));
    rig.mobile.unlock(mm::MODEM0);
    rig.wait("the unlock", || {
        rig.mobile.modems.with(|m| m[0].lock == Lock::None)
    });
    let calls = rig.modem.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.starts_with("SendPin"))
            .collect::<Vec<_>>(),
        [
            &format!("SendPin {} 0000", mm::SIM0),
            &format!("SendPin {} 1234", mm::SIM0)
        ]
    );
    // The prompt asked for a secret.
    assert!(
        rig.ui
            .prompts
            .borrow()
            .iter()
            .all(|prompt| prompt.fields[0].secret)
    );
}

#[test]
fn a_blocked_sim_is_unlocked_with_its_puk_and_a_new_pin() {
    let Some(rig) = rig("mobile-puk", true) else {
        return;
    };
    rig.modem
        .set_property(mm::MODEM0, mm::MODEM, "UnlockRequired", mm::ov(4u32));
    rig.wait("the lock", || {
        rig.mobile.modems.with(|m| m[0].lock == Lock::SimPuk)
    });
    rig.ui.answer(Some(vec![
        Answer::Secret("12345678"),
        Answer::Secret("4321"),
    ]));
    rig.mobile.unlock(mm::MODEM0);
    rig.wait("the call", || rig.modem.count("SendPuk") == 1);
    assert_eq!(
        rig.modem.calls().last().unwrap(),
        &format!("SendPuk {} 12345678 4321", mm::SIM0)
    );
    // An empty code sends nothing.
    rig.ui
        .answer(Some(vec![Answer::Secret(""), Answer::Secret("")]));
    rig.mobile.unlock(mm::MODEM0);
    rig.wait("the message", || {
        rig.ui.last_toast().as_deref() == Some("Enter the code.")
    });
    assert_eq!(rig.modem.count("SendPuk"), 1);
}

#[test]
fn the_network_mode_is_chosen_among_the_supported_ones_and_set() {
    let Some(rig) = rig("mobile-mode", true) else {
        return;
    };
    // The third pair: 4G only.
    rig.ui.answer(Some(vec![Answer::Choice(2)]));
    rig.mobile.choose_mode(mm::MODEM0);
    rig.wait("the call", || rig.modem.count("SetCurrentModes") == 1);
    assert_eq!(
        rig.modem.calls().last().unwrap(),
        &format!("SetCurrentModes {} 8 0", mm::MODEM0)
    );
    rig.wait("the new mode", || {
        rig.mobile.modems.with(|m| m[0].current_modes == (8, 0))
    });
    assert_eq!(rig.mobile.modems.with(|m| m[0].modes_text()), "4G only");
    // A modem that refuses: the snackbar says so.
    rig.modem.fail_next(
        "SetCurrentModes",
        "org.freedesktop.ModemManager1.Error.Core.Unsupported",
    );
    rig.ui.answer(Some(vec![Answer::Choice(0)]));
    rig.mobile.choose_mode(mm::MODEM0);
    rig.wait("the refusal", || {
        rig.ui
            .last_toast()
            .is_some_and(|toast| toast.starts_with("Could not set the network mode"))
    });
}

#[test]
fn a_network_is_chosen_from_a_scan_or_left_to_the_modem() {
    let Some(rig) = rig("mobile-network", true) else {
        return;
    };
    // The scan found three operators, one forbidden: the form lists Automatic and the two others.
    rig.ui.answer(Some(vec![Answer::Choice(2)]));
    rig.mobile.choose_network(mm::MODEM0);
    rig.wait("the registration", || rig.modem.count("Register") == 1);
    assert_eq!(rig.modem.count("Scan"), 1);
    assert_eq!(
        rig.modem.calls().last().unwrap(),
        &format!("Register {} 26002", mm::MODEM0)
    );
    let form = rig.ui.forms.borrow()[0].clone();
    let crate::pages::connectivity::form::FieldKind::Choice { options, .. } = &form.fields[0].kind
    else {
        panic!("a choice");
    };
    assert_eq!(
        options,
        &[
            "Automatic",
            "Example Mobile, 4G (LTE), current",
            "Other Net, 3G"
        ]
    );
    // Automatic registers with the empty operator.
    rig.ui.answer(Some(vec![Answer::Choice(0)]));
    rig.mobile.choose_network(mm::MODEM0);
    rig.wait("the second registration", || {
        rig.modem.count("Register") == 2
    });
    assert_eq!(
        rig.modem.calls().last().unwrap(),
        &format!("Register {} ", mm::MODEM0)
    );
    // Cancel registers nothing.
    rig.ui.answer(None);
    rig.mobile.choose_network(mm::MODEM0);
    rig.wait("the third scan", || rig.modem.count("Scan") == 3);
    run_for(&rig.event_loop, Duration::from_millis(200));
    assert_eq!(rig.modem.count("Register"), 2);
}

#[test]
fn a_saved_mobile_configuration_is_activated_on_the_modem_that_lists_it() {
    let Some(rig) = rig("mobile-profiles", true) else {
        return;
    };
    rig.net.activate_mobile_profile(&nm::profile(8));
    rig.wait("the activation", || rig.nm.count("ActivateConnection") == 1);
    let (profile, device, _): (
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
        hypertk_dbus::zvariant::OwnedObjectPath,
    ) = rig.nm.calls_of("ActivateConnection")[0].args();
    assert_eq!(
        (profile.as_str(), device.as_str()),
        (nm::profile(8).as_str(), nm::device(3).as_str())
    );
}
