// hyper-shell, no QML counterpart: the checks of the shell's catalogue (hyper-shell-logic) for the keys of the three
// P5 sections as docs/SHELL-P5.md section 5 gives them (`idle`, `screensaver`, `wallpaper_video`): every key with its
// type, default, range and choices, and nothing more; the new choice lists; and `keyboard_modes` (docs/SHELL-P4.md
// section 11). They replace the checks of the GSettings schema file these keys came from.

use std::collections::BTreeMap;

use hyper_shell_logic::catalogue::{self, is_state_key};
use hypertk_luaconf::catalogue::{Storage, ValueType};
use hypertk_luaconf::value::{KeyPath, Value};

/// (key, type, default, stored in the state file).
type Key = (&'static str, ValueType, Value, bool);

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

fn choices(values: &[&str]) -> ValueType {
    ValueType::Enum(values.iter().map(|value| (*value).to_owned()).collect())
}

fn hdr_mode() -> ValueType {
    choices(&["passthrough", "tonemap"])
}

fn tone_mapping() -> ValueType {
    choices(&[
        "auto",
        "spline",
        "bt.2390",
        "bt.2446a",
        "st2094-40",
        "st2094-10",
        "hable",
        "mobius",
        "reinhard",
        "clip",
    ])
}

fn suspend_action() -> ValueType {
    choices(&[
        "suspend",
        "hibernate",
        "suspend-then-hibernate",
        "hybrid-sleep",
    ])
}

/// An unsigned 32-bit number without a range of its own.
fn unsigned() -> ValueType {
    ValueType::Int {
        min: 0,
        max: i64::from(u32::MAX),
    }
}

fn peak_nits() -> ValueType {
    ValueType::Int { min: 0, max: 10000 }
}

fn no_strings() -> ValueType {
    ValueType::Array(Box::new(ValueType::Str))
}

fn no_list() -> Value {
    Value::List(Vec::new())
}

fn screensaver() -> Vec<Key> {
    vec![
        ("enabled", ValueType::Bool, Value::Bool(true), false),
        ("video", ValueType::Str, text(""), false),
        ("outputs", no_strings(), no_list(), false),
        (
            "wait_for_fullscreen",
            ValueType::Bool,
            Value::Bool(true),
            false,
        ),
        (
            "gamepad_activity",
            ValueType::Bool,
            Value::Bool(true),
            false,
        ),
        ("manual_control", ValueType::Bool, Value::Bool(false), false),
        ("hdr_mode", hdr_mode(), text("passthrough"), false),
        ("hdr_peak_nits", peak_nits(), Value::Int(0), false),
        ("tone_mapping", tone_mapping(), text("auto"), false),
        ("peak_detection", ValueType::Bool, Value::Bool(true), false),
    ]
}

fn wallpaper_video() -> Vec<Key> {
    vec![
        ("enabled", ValueType::Bool, Value::Bool(false), false),
        ("video", ValueType::Str, text(""), false),
        ("outputs", no_strings(), no_list(), false),
        ("hdr_mode", hdr_mode(), text("passthrough"), false),
        ("hdr_peak_nits", peak_nits(), Value::Int(0), false),
        ("tone_mapping", tone_mapping(), text("auto"), false),
        ("peak_detection", ValueType::Bool, Value::Bool(true), false),
    ]
}

fn idle() -> Vec<Key> {
    let seconds = |name, default| (name, unsigned(), Value::Int(default), false);
    vec![
        ("enabled", ValueType::Bool, Value::Bool(true), false),
        (
            "honor_inhibitors",
            ValueType::Bool,
            Value::Bool(true),
            false,
        ),
        seconds("dim_ac", 0),
        seconds("dim_battery", 120),
        (
            "dim_level",
            ValueType::Double { min: 0.1, max: 0.9 },
            Value::Float(0.6),
            false,
        ),
        seconds("screensaver_ac", 300),
        seconds("screensaver_battery", 180),
        seconds("lock_ac", 0),
        seconds("lock_battery", 0),
        seconds("displays_off_ac", 600),
        seconds("displays_off_battery", 300),
        seconds("suspend_ac", 0),
        seconds("suspend_battery", 900),
        (
            "suspend_action_ac",
            suspend_action(),
            text("suspend"),
            false,
        ),
        (
            "suspend_action_battery",
            suspend_action(),
            text("suspend"),
            false,
        ),
        seconds("locked_displays_off", 60),
        (
            "fade_seconds",
            ValueType::Int { min: 0, max: 60 },
            Value::Int(5),
            false,
        ),
        (
            "lock_before_suspend",
            ValueType::Bool,
            Value::Bool(true),
            false,
        ),
    ]
}

/// The keys of one section: exactly the table's.
fn check_section(section: &str, table: &[Key]) {
    let catalogue = catalogue::catalogue();
    let mut found: Vec<String> = catalogue
        .keys()
        .filter(|desc| desc.path.0.len() == 2 && desc.path.0[0] == section)
        .map(|desc| desc.path.0[1].clone())
        .collect();
    let mut expected: Vec<String> = table.iter().map(|key| key.0.to_owned()).collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected, "{section}: no key more, no key less");
    for (name, ty, default, state) in table {
        let path = KeyPath(vec![section.to_owned(), (*name).to_owned()]);
        let desc = catalogue
            .get(&path)
            .unwrap_or_else(|| panic!("{path} is missing"));
        assert_eq!(&desc.ty, ty, "{path}'s type");
        assert_eq!(&desc.default, default, "{path}'s default");
        assert_eq!(
            desc.storage,
            if *state {
                Storage::State
            } else {
                Storage::Setting
            },
            "{path}'s storage"
        );
        assert_eq!(is_state_key(&path), *state, "{path}");
        assert!(!desc.summary.is_empty(), "{path} has a summary");
        // The default passes the key's own type, and the shell keeps no secret in these sections.
        assert_eq!(
            catalogue.check(&path, &desc.default),
            Ok(desc.default.clone()),
            "{path}'s default fits its type"
        );
        assert!(!desc.secret, "{path}");
    }
}

#[test]
fn the_sections_hold_every_key_of_p5_with_its_default() {
    check_section("screensaver", &screensaver());
    check_section("wallpaper_video", &wallpaper_video());
    check_section("idle", &idle());
}

#[test]
fn the_ranges_are_those_of_p5() {
    let catalogue = catalogue::catalogue();
    let ty = |name: &str| {
        catalogue
            .get(&KeyPath::parse_dotted(name))
            .unwrap_or_else(|| panic!("{name}"))
            .ty
            .clone()
    };
    for name in ["screensaver.hdr_peak_nits", "wallpaper_video.hdr_peak_nits"] {
        assert_eq!(ty(name), peak_nits(), "{name}");
        assert!(
            catalogue
                .check(&KeyPath::parse_dotted(name), &Value::Int(10001))
                .is_err()
        );
        assert!(
            catalogue
                .check(&KeyPath::parse_dotted(name), &Value::Int(10000))
                .is_ok()
        );
    }
    assert_eq!(
        ty("idle.dim_level"),
        ValueType::Double { min: 0.1, max: 0.9 }
    );
    assert!(
        catalogue
            .check(
                &KeyPath::parse_dotted("idle.dim_level"),
                &Value::Float(0.95)
            )
            .is_err()
    );
    assert_eq!(ty("idle.fade_seconds"), ValueType::Int { min: 0, max: 60 });
    assert!(
        catalogue
            .check(&KeyPath::parse_dotted("idle.fade_seconds"), &Value::Int(61))
            .is_err()
    );
}

#[test]
fn the_choices_hold_mpvbackground_mpv_and_logind_names() {
    let catalogue = catalogue::catalogue();
    let nicks = |name: &str| -> Vec<String> {
        match &catalogue
            .get(&KeyPath::parse_dotted(name))
            .unwrap_or_else(|| panic!("{name}"))
            .ty
        {
            ValueType::Enum(values) => values.clone(),
            other => panic!("{name} is {other:?}"),
        }
    };
    let strings = |values: &[&str]| -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    };
    assert_eq!(
        nicks("screensaver.hdr_mode"),
        strings(&["passthrough", "tonemap"])
    );
    assert_eq!(
        nicks("wallpaper_video.hdr_mode"),
        nicks("screensaver.hdr_mode")
    );
    assert_eq!(
        nicks("screensaver.tone_mapping"),
        strings(&[
            "auto",
            "spline",
            "bt.2390",
            "bt.2446a",
            "st2094-40",
            "st2094-10",
            "hable",
            "mobius",
            "reinhard",
            "clip",
        ])
    );
    assert_eq!(
        nicks("wallpaper_video.tone_mapping"),
        nicks("screensaver.tone_mapping")
    );
    for name in ["idle.suspend_action_ac", "idle.suspend_action_battery"] {
        assert_eq!(
            nicks(name),
            strings(&[
                "suspend",
                "hibernate",
                "suspend-then-hibernate",
                "hybrid-sleep"
            ]),
            "{name}"
        );
    }
}

#[test]
fn keyboard_modes_is_a_state_key_holding_a_map_of_strings() {
    let catalogue = catalogue::catalogue();
    let path = KeyPath::parse_dotted("keyboard_modes");
    let desc = catalogue.get(&path).expect("keyboard_modes");
    assert_eq!(desc.ty, ValueType::Map(Box::new(ValueType::Str)));
    assert_eq!(desc.default, Value::Map(BTreeMap::new()));
    assert_eq!(desc.storage, Storage::State);
    assert!(is_state_key(&path));
    assert_eq!(
        catalogue::dconf_location(&path).map(|location| location.gvariant_type),
        Some("a{ss}")
    );
}

#[test]
fn the_dconf_types_of_the_sections_are_those_of_the_old_schema() {
    // The old schema's GVariant types (uint32 for the seconds and the peak, double, string arrays), which the
    // catalogue's value types alone do not tell apart; the settings app and the bridge use them.
    let type_of = |name: &str| {
        catalogue::dconf_location(&KeyPath::parse_dotted(name))
            .unwrap_or_else(|| panic!("{name}"))
            .gvariant_type
    };
    assert_eq!(type_of("idle.dim_ac"), "u");
    assert_eq!(type_of("idle.dim_level"), "d");
    assert_eq!(type_of("idle.fade_seconds"), "u");
    assert_eq!(type_of("screensaver.hdr_peak_nits"), "u");
    assert_eq!(type_of("screensaver.outputs"), "as");
    assert_eq!(type_of("wallpaper_video.tone_mapping"), "s");
    assert_eq!(type_of("idle.enabled"), "b");
}

#[test]
fn every_default_of_the_catalogue_fits_its_type_and_no_key_lacks_a_summary() {
    let catalogue = catalogue::catalogue();
    for desc in catalogue.keys() {
        let path = KeyPath(
            desc.path
                .0
                .iter()
                .map(|segment| {
                    if segment == "*" {
                        "org-example-app".to_owned()
                    } else {
                        segment.clone()
                    }
                })
                .collect(),
        );
        assert_eq!(
            catalogue.check(&path, &desc.default),
            Ok(desc.default.clone()),
            "{path}'s default"
        );
        assert!(!desc.summary.is_empty(), "{path} has a summary");
    }
}
