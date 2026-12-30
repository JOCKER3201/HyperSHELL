// hyper-shell, no QML counterpart.

use std::collections::BTreeSet;

use hypertk_luaconf::catalogue::{Apply, Storage, Strictness, ValueType};
use hypertk_luaconf::value::{KeyPath, Value};

use super::*;

fn path(dotted: &str) -> KeyPath {
    KeyPath::parse_dotted(dotted)
}

fn desc(dotted: &str) -> &'static KeyDesc {
    catalogue_ref()
        .get(&path(dotted))
        .unwrap_or_else(|| panic!("no key {dotted}"))
}

fn is_shell(desc: &KeyDesc) -> bool {
    desc.legacy_id
        .as_deref()
        .is_some_and(|id| id.starts_with("/org/hyperde/shell/"))
}

/// The settings app's rows that used to be GNOME keys: the dconf paths its key rows, its informational rows and its
/// housekeeping task name (not the derived mirror keys, which are bridge targets).
const GNOME_ROWS: &[&str] = &[
    "/org/gnome/desktop/a11y/applications/screen-keyboard-enabled",
    "/org/gnome/desktop/a11y/applications/screen-reader-enabled",
    "/org/gnome/desktop/a11y/interface/high-contrast",
    "/org/gnome/desktop/a11y/keyboard/togglekeys-enable",
    "/org/gnome/desktop/calendar/show-weekdate",
    "/org/gnome/desktop/datetime/automatic-timezone",
    "/org/gnome/desktop/interface/clock-format",
    "/org/gnome/desktop/interface/cursor-blink",
    "/org/gnome/desktop/interface/cursor-blink-time",
    "/org/gnome/desktop/interface/cursor-size",
    "/org/gnome/desktop/interface/cursor-theme",
    "/org/gnome/desktop/interface/document-font-name",
    "/org/gnome/desktop/interface/enable-animations",
    "/org/gnome/desktop/interface/font-antialiasing",
    "/org/gnome/desktop/interface/font-hinting",
    "/org/gnome/desktop/interface/font-name",
    "/org/gnome/desktop/interface/font-rendering",
    "/org/gnome/desktop/interface/font-rgba-order",
    "/org/gnome/desktop/interface/gtk-theme",
    "/org/gnome/desktop/interface/icon-theme",
    "/org/gnome/desktop/interface/locate-pointer",
    "/org/gnome/desktop/interface/monospace-font-name",
    "/org/gnome/desktop/interface/overlay-scrolling",
    "/org/gnome/desktop/interface/show-battery-percentage",
    "/org/gnome/desktop/interface/text-scaling-factor",
    "/org/gnome/desktop/notifications/show-banners",
    "/org/gnome/desktop/notifications/show-in-lock-screen",
    "/org/gnome/desktop/peripherals/mouse/double-click",
    "/org/gnome/desktop/privacy/old-files-age",
    "/org/gnome/desktop/privacy/recent-files-max-age",
    "/org/gnome/desktop/privacy/remember-recent-files",
    "/org/gnome/desktop/privacy/remove-old-temp-files",
    "/org/gnome/desktop/privacy/remove-old-trash-files",
    "/org/gnome/desktop/sound/allow-volume-above-100-percent",
    "/org/gnome/desktop/sound/event-sounds",
    "/org/gnome/desktop/sound/input-feedback-sounds",
    "/org/gnome/desktop/sound/theme-name",
    "/org/gnome/desktop/wm/preferences/visual-bell",
    "/system/locale/region",
    "/system/proxy/autoconfig-url",
    "/system/proxy/ftp/host",
    "/system/proxy/ftp/port",
    "/system/proxy/http/authentication-password",
    "/system/proxy/http/authentication-user",
    "/system/proxy/http/host",
    "/system/proxy/http/port",
    "/system/proxy/http/use-authentication",
    "/system/proxy/https/host",
    "/system/proxy/https/port",
    "/system/proxy/ignore-hosts",
    "/system/proxy/mode",
    "/system/proxy/socks/host",
    "/system/proxy/socks/port",
    "/system/proxy/use-same-proxy",
    "/org/gnome/desktop/notifications/application/*/enable",
];

#[test]
fn the_catalogue_is_built_once_and_has_the_shells_69_keys() {
    let first = catalogue();
    let second = catalogue();
    assert!(Arc::ptr_eq(&first, &second));
    let shell_keys = first.keys().filter(|desc| is_shell(desc)).count();
    assert_eq!(shell_keys, 69);
    assert!(first.keys().count() > shell_keys + 40);
    assert_eq!(first.strictness(), Strictness::Strict);
    assert_eq!(lenient_catalogue().strictness(), Strictness::Lenient);
    assert_eq!(
        lenient_catalogue().keys().count(),
        first.keys().count(),
        "the lenient catalogue has the same keys"
    );
}

#[test]
fn every_key_has_a_summary_a_legacy_id_a_location_and_applies_live() {
    for desc in catalogue_ref().keys() {
        assert!(!desc.summary.is_empty(), "{}: no summary", desc.path);
        assert!(desc.legacy_id.is_some(), "{}: no legacy id", desc.path);
        assert_eq!(desc.apply, Apply::Live, "{}", desc.path);
    }
    assert_eq!(dconf_keys().count(), catalogue_ref().keys().count());
}

/// The key path with a concrete application id at a map position, as a file's key or a dconf directory names it.
fn concrete(path: &KeyPath) -> KeyPath {
    KeyPath(
        path.0
            .iter()
            .map(|segment| {
                if segment == "*" {
                    "org-example-app".to_owned()
                } else {
                    segment.clone()
                }
            })
            .collect(),
    )
}

#[test]
fn every_default_passes_its_own_type() {
    let catalogue = catalogue_ref();
    for desc in catalogue.keys() {
        let checked = catalogue
            .check(&concrete(&desc.path), &desc.default)
            .unwrap_or_else(|error| panic!("{}: {error}", desc.path));
        assert_eq!(checked, desc.default, "{}", desc.path);
    }
}

/// The settings app's way from a key to its dconf path and back: the path resolves to the same key.
#[test]
fn every_dconf_location_resolves_back_to_its_key() {
    for desc in catalogue_ref().keys() {
        let path = concrete(&desc.path);
        let location = dconf_location(&path).unwrap_or_else(|| panic!("{path}: no location"));
        assert!(!location.is_relocatable(), "{path}");
        let resolved =
            resolve_legacy_id(&location.path()).unwrap_or_else(|| panic!("{path}: unresolved"));
        assert_eq!(resolved.path, path);
        assert!(std::ptr::eq(resolved.desc, desc), "{path}");
    }
}

#[test]
fn paths_are_lower_snake_case_without_dashes() {
    for desc in catalogue_ref().keys() {
        for segment in &desc.path.0 {
            assert!(
                segment == "*"
                    || segment
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{}",
                desc.path
            );
        }
    }
}

#[test]
fn the_shell_keys_derive_their_legacy_id_from_their_path() {
    assert_eq!(
        desc("dark_mode").legacy_id.as_deref(),
        Some("/org/hyperde/shell/dark-mode")
    );
    assert_eq!(
        desc("idle.dim_ac").legacy_id.as_deref(),
        Some("/org/hyperde/shell/idle/dim-ac")
    );
    assert_eq!(
        desc("wallpaper_video.hdr_mode").legacy_id.as_deref(),
        Some("/org/hyperde/shell/wallpaper-video/hdr-mode")
    );
    assert_eq!(
        by_legacy_id("/org/hyperde/shell/night-light-temperature").map(|d| d.path.clone()),
        Some(path("night_light_temperature"))
    );
}

/// SPEC 4.4's list, exactly.
#[test]
fn the_state_keys_are_exactly_the_list_of_spec_4_4() {
    let expected: BTreeSet<&str> = [
        "home_items",
        "apps_launched",
        "pinned_apps",
        "dock_defaults_applied",
        "quick_settings",
        "keyboard_positions",
        "keyboard_modes",
        "recent_colors",
        "keep_awake",
        "keep_awake_until",
        "theme_wallpaper",
        "theme_wallpaper_adopted",
        "last_color_correction",
        "do_not_disturb",
        "night_light",
        "invert_colors",
        "extra_dim",
    ]
    .into_iter()
    .collect();
    let found: BTreeSet<String> = state_keys().iter().map(ToString::to_string).collect();
    let found: BTreeSet<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(found, expected);
    assert_eq!(state_keys().len(), 17);
    for desc in catalogue_ref().keys() {
        let state = desc.storage == Storage::State;
        assert_eq!(state, is_state_key(&desc.path), "{}", desc.path);
        assert_eq!(state, expected.contains(desc.path.to_string().as_str()));
    }
    // Only the toggles of night light and extra dim are state; the rest of them stays settings.
    for setting in [
        "night_light_temperature",
        "night_light_schedule",
        "night_light_start",
        "night_light_end",
        "extra_dim_intensity",
        "color_correction",
        "display_size",
        "displays",
    ] {
        assert_eq!(desc(setting).storage, Storage::Setting, "{setting}");
    }
}

#[test]
fn the_names_fixed_by_spec_d3_come_out_exactly() {
    let wallpaper = desc(names::WALLPAPER);
    assert_eq!(wallpaper.ty, ValueType::Str);
    assert_eq!(wallpaper.default, Value::Str(String::new()));
    let draw = desc(names::DRAW_WALLPAPER);
    assert_eq!(draw.ty, ValueType::Bool);
    assert_eq!(draw.default, Value::Bool(true));
    let seed = desc(names::SEED_COLOR);
    assert_eq!(seed.ty, ValueType::Str);
    assert_eq!(seed.default, Value::Str("#6750A4".to_owned()));
    let dark = desc(names::DARK_MODE);
    assert_eq!(dark.ty, ValueType::Bool);
    assert_eq!(dark.default, Value::Bool(true));
    let scheme = desc(names::COLOR_SCHEME);
    assert_eq!(scheme.default, Value::Str("scheme-tonal-spot".to_owned()));
    let ValueType::Enum(choices) = &scheme.ty else {
        panic!("color_scheme is an enum");
    };
    assert_eq!(choices.len(), 9);
    assert_eq!(
        desc(names::THEME_SOURCE).ty,
        ValueType::Enum(vec!["wallpaper".to_owned(), "accent".to_owned()])
    );
    assert_eq!(desc(names::ICON_THEME).ty, ValueType::Str);
    assert_eq!(desc(names::THEME_WALLPAPER).storage, Storage::State);
    for setting in [
        names::WALLPAPER,
        names::DRAW_WALLPAPER,
        names::SEED_COLOR,
        names::DARK_MODE,
        names::COLOR_SCHEME,
        names::THEME_SOURCE,
        names::ICON_THEME,
    ] {
        assert_eq!(desc(setting).storage, Storage::Setting, "{setting}");
    }
}

#[test]
fn types_ranges_and_choices_come_from_the_schema() {
    assert_eq!(
        desc("night_light_temperature").ty,
        ValueType::Int {
            min: 1000,
            max: 6000
        }
    );
    assert_eq!(desc("night_light_temperature").default, Value::Int(4000));
    assert_eq!(
        desc("extra_dim_intensity").ty,
        ValueType::Double { min: 0.0, max: 1.0 }
    );
    assert_eq!(
        desc("idle.dim_level").ty,
        ValueType::Double { min: 0.1, max: 0.9 }
    );
    assert_eq!(desc("idle.dim_level").default, Value::Float(0.6));
    assert_eq!(
        desc("idle.fade_seconds").ty,
        ValueType::Int { min: 0, max: 60 }
    );
    assert_eq!(
        desc("screensaver.hdr_peak_nits").ty,
        ValueType::Int { min: 0, max: 10000 }
    );
    assert_eq!(
        desc("idle.dim_ac").ty,
        ValueType::Int {
            min: 0,
            max: i64::from(u32::MAX)
        }
    );
    assert_eq!(desc("idle.dim_battery").default, Value::Int(120));
    assert_eq!(desc("idle.suspend_battery").default, Value::Int(900));
    assert_eq!(desc("keep_awake_until").default, Value::Int(0));
    assert_eq!(desc("disk_usage_mount").default, Value::Str("/".to_owned()));
    let ValueType::Enum(tone) = &desc("wallpaper_video.tone_mapping").ty else {
        panic!("tone_mapping is an enum");
    };
    assert_eq!(tone.len(), 10);
    assert!(tone.contains(&"bt.2390".to_owned()));
    let ValueType::Enum(actions) = &desc("idle.suspend_action_ac").ty else {
        panic!("suspend_action_ac is an enum");
    };
    assert_eq!(actions.len(), 4);
    let ValueType::Enum(modes) = &desc("last_color_correction").ty else {
        panic!("last_color_correction is an enum");
    };
    assert!(!modes.contains(&"none".to_owned()));
    assert!(matches!(desc("displays").ty, ValueType::Map(_)));
    assert!(matches!(desc("keyboard_positions").ty, ValueType::Map(_)));
    assert_eq!(
        desc("proxy.http.port").ty,
        ValueType::Int { min: 0, max: 65535 }
    );
    assert_eq!(desc("proxy.http.port").default, Value::Int(8080));
    assert_eq!(
        desc("proxy.ignore_hosts").default,
        Value::List(vec![
            Value::Str("localhost".to_owned()),
            Value::Str("127.0.0.0/8".to_owned()),
            Value::Str("::1".to_owned()),
        ])
    );
}

#[test]
fn every_gnome_row_maps_to_exactly_one_path() {
    let mut paths = BTreeSet::new();
    for &id in GNOME_ROWS {
        let desc = by_legacy_id(id).unwrap_or_else(|| panic!("no key for {id}"));
        assert!(paths.insert(desc.path.clone()), "{id} shares a path");
        assert_eq!(desc.legacy_id.as_deref(), Some(id));
        assert!(!is_shell(desc), "{id}");
    }
    // The catalogue has no GNOME key that no row names, except the other three per-application keys.
    let gnome = catalogue_ref().keys().filter(|d| !is_shell(d)).count();
    assert_eq!(gnome, GNOME_ROWS.len() + 3);
}

#[test]
fn the_topic_sections_are_the_specs() {
    for (dotted, id) in [
        (
            "appearance.gtk_theme",
            "/org/gnome/desktop/interface/gtk-theme",
        ),
        (
            "appearance.icon_theme",
            "/org/gnome/desktop/interface/icon-theme",
        ),
        (
            "appearance.cursor_size",
            "/org/gnome/desktop/interface/cursor-size",
        ),
        ("appearance.font", "/org/gnome/desktop/interface/font-name"),
        ("clock.format", "/org/gnome/desktop/interface/clock-format"),
        (
            "mouse.double_click",
            "/org/gnome/desktop/peripherals/mouse/double-click",
        ),
        ("sound.theme_name", "/org/gnome/desktop/sound/theme-name"),
        (
            "privacy.old_files_age",
            "/org/gnome/desktop/privacy/old-files-age",
        ),
        (
            "accessibility.high_contrast",
            "/org/gnome/desktop/a11y/interface/high-contrast",
        ),
        ("proxy.mode", "/system/proxy/mode"),
        ("proxy.socks.port", "/system/proxy/socks/port"),
        (
            "notifications.show_banners",
            "/org/gnome/desktop/notifications/show-banners",
        ),
    ] {
        assert_eq!(by_legacy_id(id).map(|d| d.path.clone()), Some(path(dotted)));
    }
    assert_eq!(
        desc("clock.format").ty,
        ValueType::Enum(vec!["24h".to_owned(), "12h".to_owned()])
    );
    assert_eq!(desc("clock.format").default, Value::Str("24h".to_owned()));
}

#[test]
fn notification_apps_are_a_map_with_a_position() {
    let catalogue = catalogue_ref();
    for (field, default) in [
        ("enable", true),
        ("show_banners", true),
        ("show_in_lock_screen", true),
        ("details_in_lock_screen", false),
    ] {
        let key = path(&format!("notifications.apps.org-example-app.{field}"));
        let found = catalogue.get(&key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(found.path, path(&format!("notifications.apps.*.{field}")));
        assert_eq!(found.ty, ValueType::Bool);
        assert_eq!(found.default, Value::Bool(default));
        assert!(found.bridge.is_none());
        assert_eq!(
            catalogue.check(&key, &Value::Bool(!default)),
            Ok(Value::Bool(!default))
        );
        assert!(catalogue.check(&key, &Value::Int(1)).is_err());
        // A dotted id is one map key.
        assert!(
            catalogue
                .get(&KeyPath(vec![
                    "notifications".to_owned(),
                    "apps".to_owned(),
                    "org.example.App".to_owned(),
                    field.to_owned(),
                ]))
                .is_some()
        );
    }
    assert!(!catalogue.is_leaf(&path("notifications.apps")));
    assert!(!catalogue.is_leaf(&path("notifications.apps.org-example-app")));
    assert!(catalogue.is_leaf(&path("notifications.apps.org-example-app.enable")));
    assert!(
        catalogue
            .get(&path(
                "notifications.apps.org-example-app.enable_sound_alerts"
            ))
            .is_none()
    );
    assert_eq!(
        notification_app_key("org.example.App.desktop", "enable"),
        path("notifications.apps.org-example-app.enable")
    );
}

#[test]
fn legacy_ids_of_applications_resolve_with_their_settings_id() {
    let dir = "/org/gnome/desktop/notifications/application/org-example-app/";
    let resolved = resolve_legacy_id(&format!("{dir}details-in-lock-screen")).expect("resolves");
    assert_eq!(
        resolved.path,
        path("notifications.apps.org-example-app.details_in_lock_screen")
    );
    assert_eq!(
        resolved.desc.path,
        path("notifications.apps.*.details_in_lock_screen")
    );
    // The unfinished, foreign and sound-alert ids resolve to nothing.
    for id in [
        "/org/gnome/desktop/notifications/application/org-example-app/enable-sound-alerts",
        "/org/gnome/desktop/notifications/application//enable",
        "/org/gnome/desktop/notifications/application/a/b/enable",
        "/org/gnome/desktop/interface/nope",
        "",
    ] {
        assert!(resolve_legacy_id(id).is_none(), "{id}");
    }
    // Plain ids resolve to their own path.
    let plain = resolve_legacy_id("/system/proxy/mode").expect("resolves");
    assert_eq!(plain.path, path("proxy.mode"));
}

#[test]
fn the_bridge_leaves_notifications_cursor_and_secrets_alone() {
    let catalogue = catalogue_ref();
    for desc in catalogue.keys() {
        let dotted = desc.path.to_string();
        let excluded = dotted.starts_with("notifications")
            || dotted == "appearance.cursor_theme"
            || dotted == "appearance.cursor_size"
            || desc.secret;
        if excluded {
            assert!(desc.bridge.is_none(), "{dotted} is bridged");
        }
        // Every key of the GNOME families except the excluded ones is bridged; shell keys only when derived.
        if !is_shell(desc) && !excluded {
            assert!(desc.bridge.is_some(), "{dotted} is not bridged");
        }
    }
    let secrets: Vec<_> = catalogue.keys().filter(|d| d.secret).collect();
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].path, path("proxy.http.authentication_password"));
    assert_eq!(secrets[0].storage, Storage::Setting);
    assert!(by_bridge_target("/system/proxy/http/authentication-password").is_none());
    assert!(by_bridge_target("/org/gnome/desktop/interface/cursor-theme").is_none());
    assert!(by_bridge_target("/org/gnome/desktop/notifications/show-banners").is_none());
}

#[test]
fn every_bridge_target_has_sources_and_a_location() {
    let catalogue = catalogue_ref();
    let mut seen = BTreeSet::new();
    for target in bridge_targets() {
        assert!(
            seen.insert(target.dconf.path()),
            "{} twice",
            target.dconf.path()
        );
        assert!(!target.dconf.is_relocatable());
        assert!(!target.sources.is_empty());
        for source in &target.sources {
            assert!(catalogue.get(source).is_some(), "{source}");
        }
        assert_eq!(
            by_bridge_target(&target.dconf.path()),
            Some(target),
            "{}",
            target.dconf.path()
        );
        if target.derivation == Derivation::Direct {
            let source = catalogue.get(&target.sources[0]).expect("the source");
            assert_eq!(source.bridge.as_deref(), Some(target.dconf.path().as_str()));
            assert_eq!(
                source.legacy_id.as_deref(),
                Some(target.dconf.path().as_str())
            );
        }
    }
    // Every bridged key names a target.
    for desc in catalogue.keys() {
        if let Some(bridge) = &desc.bridge {
            let target = by_bridge_target(bridge).unwrap_or_else(|| panic!("{bridge}"));
            assert!(target.sources.contains(&desc.path), "{bridge}");
        }
    }
    // The derived targets of SPEC 7.3.
    for (dconf, source, derivation) in [
        (
            "/org/gnome/desktop/interface/color-scheme",
            "dark_mode",
            Derivation::ColorScheme,
        ),
        (
            "/org/gnome/desktop/interface/accent-color",
            "seed_color",
            Derivation::AccentColor,
        ),
        (
            "/org/gnome/desktop/background/picture-uri",
            "wallpaper",
            Derivation::PictureUri,
        ),
        (
            "/org/gnome/desktop/background/picture-uri-dark",
            "wallpaper",
            Derivation::PictureUriDark,
        ),
        (
            "/org/gnome/desktop/background/picture-options",
            "wallpaper",
            Derivation::PictureOptions,
        ),
    ] {
        let target = by_bridge_target(dconf).unwrap_or_else(|| panic!("{dconf}"));
        assert_eq!(target.derivation, derivation);
        assert_eq!(target.sources, vec![path(source)]);
        assert_eq!(target.dconf.gvariant_type, "s");
    }
    assert_eq!(
        by_bridge_target("/org/gnome/desktop/interface/clock-format")
            .map(|t| (t.derivation, t.sources.clone())),
        Some((Derivation::Direct, vec![path("clock.format")]))
    );
    assert_eq!(
        desc("dark_mode").bridge.as_deref(),
        Some("/org/gnome/desktop/interface/color-scheme")
    );
    assert_eq!(
        desc("wallpaper").bridge.as_deref(),
        Some("/org/gnome/desktop/background/picture-uri")
    );
}

#[test]
fn dconf_locations_carry_the_schema_directory_the_name_and_the_type() {
    let location = dconf_location(&path("idle.dim_ac")).expect("a location");
    assert_eq!(location.dir, "/org/hyperde/shell/idle/");
    assert_eq!(location.name, "dim-ac");
    assert_eq!(location.gvariant_type, "u");
    assert_eq!(location.path(), "/org/hyperde/shell/idle/dim-ac");
    assert_eq!(
        dconf_location(&path("apps_launched")).map(|l| l.gvariant_type),
        Some("a{sx}")
    );
    assert_eq!(
        dconf_location(&path("keyboard_positions")).map(|l| l.gvariant_type),
        Some("a{s(dd)}")
    );
    assert_eq!(
        dconf_location(&path("displays")).map(|l| l.gvariant_type),
        Some("a{sa{sv}}")
    );
    assert_eq!(
        dconf_location(&path("keep_awake_until")).map(|l| l.gvariant_type),
        Some("x")
    );
    let proxy = dconf_location(&path("proxy.https.port")).expect("a location");
    assert_eq!(proxy.dir, "/system/proxy/https/");
    assert_eq!(proxy.name, "port");
    assert_eq!(proxy.gvariant_type, "i");
    let app = dconf_location(&path("notifications.apps.org.example.App.enable"));
    assert!(
        app.is_none(),
        "dots split a key path; a map key is one segment"
    );
    let app = dconf_location(&notification_app_key("org.example.App", "show_banners"))
        .expect("a location");
    assert_eq!(
        app.path(),
        "/org/gnome/desktop/notifications/application/org-example-app/show-banners"
    );
    assert!(!app.is_relocatable());
    // The catalogue's own key is the pattern.
    let pattern = dconf_keys()
        .find(|(desc, _)| desc.path == path("notifications.apps.*.enable"))
        .map(|(_, location)| location)
        .expect("the pattern");
    assert!(pattern.is_relocatable());
    assert_eq!(pattern.dir, APPLICATION_DIR_PATTERN);
    assert!(dconf_location(&path("no.such.key")).is_none());
}

#[test]
fn the_dconf_type_matches_the_value_type() {
    for (desc, location) in dconf_keys() {
        let expected: &[&str] = match &desc.ty {
            ValueType::Bool => &["b"],
            ValueType::Int { .. } => &["i", "u", "x"],
            ValueType::Double { .. } => &["d"],
            ValueType::Str | ValueType::Enum(_) => &["s"],
            ValueType::Array(_) => &["as"],
            ValueType::Map(_) => &["a{sx}", "a{s(dd)}", "a{ss}", "a{sa{sv}}"],
            other => panic!("{}: unexpected type {other:?}", desc.path),
        };
        assert!(
            expected.contains(&location.gvariant_type),
            "{}: {}",
            desc.path,
            location.gvariant_type
        );
        if let ValueType::Int { min, max } = &desc.ty {
            match location.gvariant_type {
                "i" => assert!(*min >= i64::from(i32::MIN) && *max <= i64::from(i32::MAX)),
                "u" => assert!(*min >= 0 && *max <= i64::from(u32::MAX)),
                _ => {}
            }
        }
        // The location is where the legacy id says.
        assert_eq!(
            Some(location.path()),
            desc.legacy_id,
            "{}: location and legacy id differ",
            desc.path
        );
    }
}

#[test]
fn the_canonical_application_id_is_the_name_of_the_dconf_directory() {
    assert_eq!(
        canonical_app_id("org.gnome.Nautilus.desktop"),
        "org-gnome-nautilus"
    );
    assert_eq!(canonical_app_id("org-example-app"), "org-example-app");
    assert_eq!(canonical_app_id("Firefox_ESR"), "firefox-esr");
    assert_eq!(canonical_app_id(""), "");
}

#[test]
fn the_shell_has_no_lists_and_one_program() {
    assert!(list_specs().is_empty());
    assert_eq!(PROGRAM, Program::HyperShell);
}
