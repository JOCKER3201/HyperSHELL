// hyper-shell, no QML counterpart: tests of the Network status page's logic (docs/SETTINGS.md section 5.9): which
// profiles a preference touches, the priorities and metrics it writes (DMS's `priority.go`: 100 and 100 for the
// preferred kind, 10 and 300 for the others, nothing for Auto) and the preference the profiles say. The expected
// numbers are DMS's; the key names and types are those of nm-settings-dbus(5): `connection.autoconnect-priority` is
// `i`, `ipv4.route-metric` and `ipv6.route-metric` are `x`.
//
// Owner: settings-connectivity.

use hypertk_dbus::zvariant::{OwnedValue, Value};

use super::*;

fn owned(value: Value<'static>) -> OwnedValue {
    OwnedValue::try_from(value).unwrap()
}

fn profile(kind: &str) -> ConnectionSettings {
    let mut settings = ConnectionSettings::default();
    settings.set("connection", "type", owned(Value::from(kind.to_owned())));
    settings
}

#[test]
fn only_the_kinds_dms_ranks_are_touched() {
    assert_eq!(Kind::of(&profile("802-3-ethernet")), Some(Kind::Ethernet));
    assert_eq!(Kind::of(&profile("802-11-wireless")), Some(Kind::Wifi));
    assert_eq!(Kind::of(&profile("gsm")), Some(Kind::Cellular));
    assert_eq!(Kind::of(&profile("cdma")), Some(Kind::Cellular));
    assert_eq!(Kind::of(&profile("vpn")), None);
    assert_eq!(Kind::of(&profile("wireguard")), None);
    assert_eq!(Kind::of(&ConnectionSettings::default()), None);
    // A hotspot is not a way out: DMS leaves its priority and metrics alone.
    let mut hotspot = profile("802-11-wireless");
    hotspot.set(
        "802-11-wireless",
        "mode",
        owned(Value::from("ap".to_owned())),
    );
    assert_eq!(Kind::of(&hotspot), None);
}

#[test]
fn a_preference_ranks_the_preferred_kind_100_and_the_others_10_and_300() {
    let mut wifi = profile("802-11-wireless");
    assert!(apply_preference(&mut wifi, Kind::Wifi, Preference::Wifi));
    assert_eq!(
        wifi.get("connection", "autoconnect-priority")
            .and_then(|v| v.downcast_ref::<i32>().ok()),
        Some(100)
    );
    for section in ["ipv4", "ipv6"] {
        assert_eq!(
            wifi.get(section, "route-metric")
                .and_then(|v| v.downcast_ref::<i64>().ok()),
            Some(100),
            "{section}"
        );
    }
    let mut cable = profile("802-3-ethernet");
    assert!(apply_preference(
        &mut cable,
        Kind::Ethernet,
        Preference::Wifi
    ));
    assert_eq!(
        cable
            .get("connection", "autoconnect-priority")
            .and_then(|v| v.downcast_ref::<i32>().ok()),
        Some(10)
    );
    assert_eq!(
        cable
            .get("ipv4", "route-metric")
            .and_then(|v| v.downcast_ref::<i64>().ok()),
        Some(300)
    );
    assert_eq!(
        cable
            .get("ipv6", "route-metric")
            .and_then(|v| v.downcast_ref::<i64>().ok()),
        Some(300)
    );
}

#[test]
fn auto_takes_the_ranking_away_and_changing_nothing_says_so() {
    let mut cable = profile("802-3-ethernet");
    apply_preference(&mut cable, Kind::Ethernet, Preference::Ethernet);
    assert!(apply_preference(
        &mut cable,
        Kind::Ethernet,
        Preference::Auto
    ));
    assert!(cable.get("connection", "autoconnect-priority").is_none());
    assert!(cable.get("ipv4", "route-metric").is_none());
    assert!(cable.get("ipv6", "route-metric").is_none());
    // The profile's other settings stay.
    assert_eq!(cable.connection_type().as_deref(), Some("802-3-ethernet"));
    // A profile that already says it is not written again.
    assert!(!apply_preference(
        &mut cable,
        Kind::Ethernet,
        Preference::Auto
    ));
    let mut other = profile("gsm");
    apply_preference(&mut other, Kind::Cellular, Preference::Ethernet);
    assert!(!apply_preference(
        &mut other,
        Kind::Cellular,
        Preference::Ethernet
    ));
}

fn ranking(kind: Kind, priority: i32, metric: i64) -> Ranking {
    Ranking {
        kind,
        priority,
        metric4: metric,
        metric6: metric,
    }
}

#[test]
fn the_preference_shown_is_the_one_the_profiles_say() {
    assert_eq!(preference_of(&[]), Preference::Auto);
    assert_eq!(
        preference_of(&[
            ranking(Kind::Wifi, 100, 100),
            ranking(Kind::Ethernet, 10, 300)
        ]),
        Preference::Wifi
    );
    assert_eq!(
        preference_of(&[
            ranking(Kind::Cellular, 100, 100),
            ranking(Kind::Wifi, 10, 300)
        ]),
        Preference::Cellular
    );
    // Two profiles of the preferred kind are still one preference.
    assert_eq!(
        preference_of(&[
            ranking(Kind::Ethernet, 100, 100),
            ranking(Kind::Ethernet, 100, 100)
        ]),
        Preference::Ethernet
    );
    // Nothing set, or set by someone else's numbers: Auto.
    assert_eq!(
        preference_of(&[ranking(Kind::Wifi, 0, -1), ranking(Kind::Ethernet, 0, -1)]),
        Preference::Auto
    );
    assert_eq!(
        preference_of(&[ranking(Kind::Wifi, 100, 50)]),
        Preference::Auto
    );
    // Two kinds at the top is nobody's preference.
    assert_eq!(
        preference_of(&[
            ranking(Kind::Wifi, 100, 100),
            ranking(Kind::Ethernet, 100, 100)
        ]),
        Preference::Auto
    );
}

#[test]
fn a_profile_without_ranking_keys_ranks_at_networkmanagers_defaults() {
    // nm-settings: autoconnect-priority 0 and route-metric -1 are the defaults GetSettings leaves out.
    assert_eq!(
        Ranking::of(&profile("802-3-ethernet")),
        Some(Ranking {
            kind: Kind::Ethernet,
            priority: 0,
            metric4: -1,
            metric6: -1
        })
    );
}

#[test]
fn the_status_row_says_what_dms_says_and_names_other_kinds() {
    assert_eq!(status_text(""), "Disconnected");
    assert_eq!(status_text("802-3-ethernet"), "Ethernet");
    assert_eq!(status_text("802-11-wireless"), "Wi-Fi");
    assert_eq!(status_text("gsm"), "Cellular");
    assert_eq!(status_text("cdma"), "Cellular");
    assert_eq!(status_text("wireguard"), "VPN");
    assert_eq!(status_text("bridge"), "bridge");
}

#[test]
fn the_choice_values_round_trip() {
    for preference in [
        Preference::Auto,
        Preference::Ethernet,
        Preference::Wifi,
        Preference::Cellular,
    ] {
        assert_eq!(Preference::from_value(preference.value()), preference);
    }
    assert_eq!(Preference::from_value("nonsense"), Preference::Auto);
}

#[test]
fn the_page_is_five_rows_and_the_preference_waits_for_two_kinds() {
    let page = page();
    assert_eq!((page.id, page.category), ("network/status", "network"));
    let ids: Vec<_> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "network/status/backend",
            "network/status/status",
            "network/status/connectivity",
            "network/status/primary",
            "network/status/preference"
        ]
    );
    assert!(page.available.is_some());
    assert!(
        page.row("network/status/preference")
            .unwrap()
            .available
            .is_some()
    );
    let kinds = Kinds {
        wifi: true,
        ..Kinds::default()
    };
    assert_eq!(kinds.count(), 1);
    assert!(kinds.has(Kind::Wifi) && !kinds.has(Kind::Ethernet));
}
