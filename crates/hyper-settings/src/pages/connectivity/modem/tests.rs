// hyper-shell, no QML counterpart: tests of the ModemManager client's words and numbers (docs/SETTINGS.md section 5.9).
// The expected numbers are ModemManager's API reference's (the values of `MMModemState`, `MMModem3gppRegistrationState`,
// `MMModemLock`, `MMModemAccessTechnology` and `MMModemMode`), written by hand; what the client reads from the bus is
// tested against the fake in `mobile/tests.rs`.
//
// Owner: settings-connectivity.

use super::*;

#[test]
fn the_states_have_the_numbers_of_the_api_and_words() {
    let numbers = [
        (-1, ModemState::Failed, "Failed"),
        (0, ModemState::Unknown, "Unknown"),
        (1, ModemState::Initializing, "Starting"),
        (2, ModemState::Locked, "Locked"),
        (3, ModemState::Disabled, "Off"),
        (4, ModemState::Disabling, "Turning off"),
        (5, ModemState::Enabling, "Turning on"),
        (6, ModemState::Enabled, "Not registered"),
        (7, ModemState::Searching, "Searching for a network"),
        (8, ModemState::Registered, "Registered"),
        (9, ModemState::Disconnecting, "Disconnecting"),
        (10, ModemState::Connecting, "Connecting"),
        (11, ModemState::Connected, "Connected"),
    ];
    for (value, state, text) in numbers {
        assert_eq!(ModemState::from_i32(value), state, "{value}");
        assert_eq!(state.text(), text);
    }
    assert_eq!(ModemState::from_i32(99), ModemState::Unknown);
}

#[test]
fn registration_says_home_roaming_or_why_not() {
    let numbers = [
        (0, Registration::Idle),
        (1, Registration::Home),
        (2, Registration::Searching),
        (3, Registration::Denied),
        (4, Registration::Unknown),
        (5, Registration::Roaming),
        (6, Registration::HomeSmsOnly),
        (7, Registration::RoamingSmsOnly),
        (8, Registration::EmergencyOnly),
        (9, Registration::HomeCsfbNotPreferred),
        (10, Registration::RoamingCsfbNotPreferred),
        (11, Registration::AttachedRlos),
    ];
    for (value, state) in numbers {
        assert_eq!(Registration::from_u32(value), state, "{value}");
    }
    let roaming: Vec<_> = numbers
        .iter()
        .filter(|(_, state)| state.is_roaming())
        .map(|(value, _)| *value)
        .collect();
    assert_eq!(roaming, [5, 7, 10]);
    assert!(Registration::Home.is_registered() && Registration::Roaming.is_registered());
    assert!(!Registration::Denied.is_registered() && !Registration::Searching.is_registered());
    assert_eq!(Registration::Roaming.text(), "Roaming");
    assert_eq!(Registration::Denied.text(), "Registration denied");
}

#[test]
fn the_lock_numbers_say_what_the_sim_waits_for() {
    assert_eq!(Lock::from_u32(1), Lock::None);
    assert_eq!(Lock::from_u32(2), Lock::SimPin);
    assert_eq!(Lock::from_u32(4), Lock::SimPuk);
    assert_eq!(Lock::from_u32(9), Lock::Other(9));
    assert_eq!(Lock::SimPin.value(), 2);
    assert_eq!(Lock::Other(9).value(), 9);
    assert!(Lock::SimPin.is_unlockable() && Lock::SimPuk.is_unlockable());
    assert!(!Lock::None.is_unlockable() && !Lock::SimPin2.is_unlockable());
}

#[test]
fn the_best_access_technology_of_a_mask_is_named() {
    assert_eq!(access_text(0), "");
    assert_eq!(access_text(1 << 1), "2G");
    assert_eq!(access_text((1 << 3) | (1 << 4)), "2G");
    assert_eq!(access_text(1 << 5), "3G");
    assert_eq!(access_text(1 << 9), "3G");
    assert_eq!(access_text(1 << 12), "CDMA");
    assert_eq!(access_text((1 << 5) | (1 << 14)), "4G (LTE)");
    assert_eq!(access_text((1 << 14) | (1 << 15)), "5G");
    assert_eq!(access_text(1 << 16), "LTE-M");
    assert_eq!(access_text(1 << 17), "NB-IoT");
}

#[test]
fn modes_are_listed_by_generation_with_the_preferred_one() {
    assert_eq!(modes_text(MODE_ANY, 0), "Any");
    assert_eq!(modes_text(MODE_4G, 0), "4G only");
    assert_eq!(
        modes_text(MODE_2G | MODE_3G | MODE_4G, MODE_4G),
        "2G, 3G and 4G, 4G preferred"
    );
    assert_eq!(
        modes_text(MODE_3G | MODE_4G, MODE_3G),
        "3G and 4G, 3G preferred"
    );
    assert_eq!(modes_text(MODE_3G | MODE_4G, 0), "3G and 4G");
    assert_eq!(
        modes_text(MODE_5G | MODE_4G, MODE_5G),
        "4G and 5G, 5G preferred"
    );
    // Circuit-switched voice alone has no generation.
    assert_eq!(modes_text(1, 0), "Voice only");
}

#[test]
fn a_modem_is_named_by_its_maker_and_model_and_its_sim_by_its_lock() {
    let mut modem = ModemInfo {
        manufacturer: "Acme".to_owned(),
        model: "LTE-1".to_owned(),
        sim: Some(SimInfo {
            path: "/s".to_owned(),
            operator: "Example Mobile".to_owned(),
        }),
        lock: Lock::None,
        ..ModemInfo::default()
    };
    assert_eq!(modem.name(), "Acme LTE-1");
    assert_eq!(modem.sim_text(), "Ready • Example Mobile");
    modem.lock = Lock::SimPin;
    modem.retries = Some(3);
    assert_eq!(modem.sim_text(), "PIN needed (3 attempts left)");
    modem.retries = Some(1);
    assert_eq!(modem.sim_text(), "PIN needed (1 attempt left)");
    modem.lock = Lock::SimPuk;
    modem.retries = None;
    assert_eq!(modem.sim_text(), "PUK needed");
    modem.lock = Lock::Other(8);
    assert_eq!(modem.sim_text(), "Locked by the operator");
    modem.sim = None;
    modem.lock = Lock::None;
    assert_eq!(modem.sim_text(), "No SIM card");
    assert_eq!(ModemInfo::default().name(), "Mobile broadband modem");
}

#[test]
fn the_network_line_names_the_operator_technology_and_registration() {
    let modem = ModemInfo {
        operator: "Example Mobile".to_owned(),
        access: 1 << 14,
        registration: Registration::Roaming,
        ..ModemInfo::default()
    };
    assert_eq!(modem.network_text(), "Example Mobile • 4G (LTE) • Roaming");
    // Not registered: the technology it last saw says nothing.
    let searching = ModemInfo {
        access: 1 << 14,
        registration: Registration::Searching,
        ..ModemInfo::default()
    };
    assert_eq!(searching.network_text(), "Searching");
}

#[test]
fn an_operator_of_a_scan_is_named_with_its_technology_and_status() {
    let current = Operator {
        code: "26001".to_owned(),
        name: "Example Mobile".to_owned(),
        status: 2,
        access: 1 << 14,
    };
    assert_eq!(current.label(), "Example Mobile, 4G (LTE), current");
    let other = Operator {
        code: "26002".to_owned(),
        name: "Other Net".to_owned(),
        status: 1,
        access: 0,
    };
    assert_eq!(other.label(), "Other Net");
}
