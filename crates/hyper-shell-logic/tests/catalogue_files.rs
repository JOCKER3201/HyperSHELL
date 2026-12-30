// hyper-shell, no QML counterpart.
//
// The shell's catalogue against real files: the packaged defaults (data/defaults/hyper-shell.lua) and a user file
// evaluated by hypertk-luaconf's data evaluator. The files live under CARGO_TARGET_TMPDIR.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use hyper_shell_logic::catalogue::{PROGRAM, catalogue, list_specs};
use hypertk_luaconf::data::{DataApi, Snapshot, evaluate};
use hypertk_luaconf::lua::Limits;
use hypertk_luaconf::paths::Locations;
use hypertk_luaconf::plan::{LayerKind, Plan};
use hypertk_luaconf::stage::FileStatus;
use hypertk_luaconf::value::{KeyPath, Value};

fn api() -> DataApi {
    DataApi {
        program: PROGRAM,
        catalogue: catalogue(),
        lists: list_specs(),
    }
}

/// A fresh directory under CARGO_TARGET_TMPDIR (mode 0755).
fn tmp_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("catalogue-{name}"));
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("remove the old test directory");
    }
    fs::create_dir_all(&dir).expect("create the test directory");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("set the mode");
    fs::canonicalize(&dir).expect("resolve the test directory")
}

fn write_file(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("create the parent");
    fs::write(path, text).expect("write a file");
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).expect("set the mode");
}

fn locations(config: &Path, state: &Path, defaults: &Path) -> Locations {
    locations_in_mode(config, state, defaults, None)
}

/// With `mode` set as `HYPERDE_MODE` (`hyperde` adds the packaged mode overlay, `$DEFAULTS/hyperde/`).
fn locations_in_mode(
    config: &Path,
    state: &Path,
    defaults: &Path,
    mode: Option<&str>,
) -> Locations {
    let mut vars: HashMap<&str, OsString> = HashMap::from([
        ("HYPERDE_CONFIG_DIR", config.as_os_str().to_owned()),
        ("HYPERDE_STATE_DIR", state.as_os_str().to_owned()),
        ("HYPERDE_DEFAULTS_DIR", defaults.as_os_str().to_owned()),
    ]);
    if let Some(mode) = mode {
        vars.insert("HYPERDE_MODE", OsString::from(mode));
    }
    Locations::from_vars(&|name| vars.get(name).cloned()).expect("locations")
}

/// Both session modes: standalone (base defaults) and HyperDE (base defaults plus the mode overlay).
const MODES: [Option<&str>; 2] = [None, Some("hyperde")];

fn run(loc: &Locations) -> Snapshot {
    let plan = Plan::build(PROGRAM, loc, None);
    assert!(plan.errors().is_empty(), "{:?}", plan.errors());
    evaluate(&api(), &plan, None, &Limits::DATA)
}

fn packaged_defaults_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/defaults")
}

/// SPEC 1.4: the keys a packaged defaults layer sets that equal their built-in, as messages.
fn defaults_equal_to_builtins(snapshot: &Snapshot) -> Vec<String> {
    let catalogue = catalogue();
    let mut found = Vec::new();
    for (key, resolved) in snapshot.generation().scalars() {
        if !matches!(
            resolved.origin.kind,
            LayerKind::Defaults | LayerKind::ModeDefaults
        ) {
            continue;
        }
        let desc = catalogue.get(&key).expect("a catalogue key");
        if resolved.value == desc.default {
            found.push(format!("{key} is set to its built-in default"));
        }
    }
    found
}

#[test]
fn the_packaged_defaults_evaluate_without_errors() {
    let root = tmp_dir("packaged");
    for mode in MODES {
        let loc = locations_in_mode(
            &root.join("cfg"),
            &root.join("state"),
            &packaged_defaults_dir(),
            mode,
        );
        let snapshot = run(&loc);
        assert!(
            snapshot.errors().is_empty(),
            "{mode:?}: {:?}",
            snapshot.errors()
        );
        let files = &snapshot.generation().files;
        assert!(!files.is_empty(), "{mode:?}: the packaged file is planned");
        for (file, status) in files {
            assert!(
                matches!(file.kind, LayerKind::Defaults | LayerKind::ModeDefaults),
                "{mode:?}: only packaged files: {}",
                file.path.display()
            );
            assert!(matches!(status, FileStatus::Ok), "{mode:?}: {status:?}");
        }
        let (base, _) = &files[0];
        assert_eq!(base.kind, LayerKind::Defaults);
        assert!(base.path.ends_with("hyper-shell.lua"));
    }
}

#[test]
fn every_packaged_default_differs_from_its_built_in() {
    let root = tmp_dir("differs");
    for mode in MODES {
        let loc = locations_in_mode(
            &root.join("cfg"),
            &root.join("state"),
            &packaged_defaults_dir(),
            mode,
        );
        let snapshot = run(&loc);
        assert_eq!(
            defaults_equal_to_builtins(&snapshot),
            Vec::<String>::new(),
            "{mode:?}"
        );
    }
}

/// SPEC 4.2's example file, verbatim: every key it names exists with the type it gives.
#[test]
fn the_example_of_spec_4_2_evaluates_without_errors() {
    let root = tmp_dir("spec-example");
    let cfg = root.join("cfg");
    write_file(
        &cfg.join("hyper-shell.lua"),
        r##"hypershell.config{
  dark_mode = true, seed_color = "#3465a4", theme_source = "wallpaper",
  wallpaper = "/usr/share/backgrounds/example.jpg", draw_wallpaper = true,
  idle = { dim_ac = 120 }, screensaver = { enabled = false }, wallpaper_video = { enabled = false },
  appearance = { gtk_theme = "Adwaita", icon_theme = "Adwaita", font = "Cantarell 11" },
  clock = { format = "24h" },
  notifications = { show_banners = true, apps = { ["org.example.App"] = { enable = false } } },
}
"##,
    );
    let loc = locations(&cfg, &root.join("state"), &root.join("defaults"));
    let snapshot = run(&loc);
    assert!(snapshot.errors().is_empty(), "{:?}", snapshot.errors());
    assert_eq!(
        snapshot.get_dotted("appearance.font"),
        Some(&Value::Str("Cantarell 11".to_owned()))
    );
    assert_eq!(
        snapshot.get_dotted("wallpaper"),
        Some(&Value::Str("/usr/share/backgrounds/example.jpg".to_owned()))
    );
    assert_eq!(snapshot.get_dotted("idle.dim_ac"), Some(&Value::Int(120)));
    let app = KeyPath(vec![
        "notifications".to_owned(),
        "apps".to_owned(),
        "org.example.App".to_owned(),
        "enable".to_owned(),
    ]);
    assert_eq!(snapshot.get(&app), Some(&Value::Bool(false)));
}

#[test]
fn the_defaults_check_finds_a_value_equal_to_its_built_in() {
    let root = tmp_dir("equal");
    let defaults = root.join("defaults");
    write_file(
        &defaults.join("hyper-shell.lua"),
        "hypershell.config{ dark_mode = true, idle = { dim_battery = 60, dim_ac = 0 } }\n",
    );
    let loc = locations(&root.join("cfg"), &root.join("state"), &defaults);
    let snapshot = run(&loc);
    assert!(snapshot.errors().is_empty(), "{:?}", snapshot.errors());
    let mut found = defaults_equal_to_builtins(&snapshot);
    found.sort();
    assert_eq!(
        found,
        vec![
            "dark_mode is set to its built-in default".to_owned(),
            "idle.dim_ac is set to its built-in default".to_owned(),
        ]
    );
    // The mode overlay is checked too, and only in its mode.
    write_file(
        &defaults.join("hyperde/hyper-shell.lua"),
        "hypershell.config{ draw_wallpaper = true }\n",
    );
    let loc = locations_in_mode(
        &root.join("cfg"),
        &root.join("state"),
        &defaults,
        Some("hyperde"),
    );
    let snapshot = run(&loc);
    assert!(snapshot.errors().is_empty(), "{:?}", snapshot.errors());
    let mut found = defaults_equal_to_builtins(&snapshot);
    found.sort();
    assert_eq!(
        found,
        vec![
            "dark_mode is set to its built-in default".to_owned(),
            "draw_wallpaper is set to its built-in default".to_owned(),
            "idle.dim_ac is set to its built-in default".to_owned(),
        ]
    );
    let snapshot = run(&locations(
        &root.join("cfg"),
        &root.join("state"),
        &defaults,
    ));
    assert_eq!(defaults_equal_to_builtins(&snapshot).len(), 2);
}

#[test]
fn a_user_file_sets_settings_in_every_shape() {
    let root = tmp_dir("user");
    let cfg = root.join("cfg");
    write_file(
        &cfg.join("hyper-shell.lua"),
        r##"hypershell.config{
  dark_mode = false, seed_color = "#3465a4", theme_source = "accent",
  idle = { dim_ac = 120 },
  ["screensaver.enabled"] = false,
  wallpaper_video = { hdr_peak_nits = 1000, tone_mapping = "bt.2390" },
  appearance = { gtk_theme = "Adwaita-dark", icon_theme = "Papirus", font = "Sans 10" },
  clock = { format = "12h" },
  notifications = {
    show_banners = false,
    apps = {
      ["org-example-app"] = { enable = false },
      ["org.example.Dotted"] = { details_in_lock_screen = true },
    },
  },
  proxy = { mode = "manual", http = { host = "proxy.example.org", port = 3128 } },
  displays = { ["DP-1"] = { diagonal = 27 } },
  extra_dim_intensity = 1,
}
"##,
    );
    let loc = locations(&cfg, &root.join("state"), &root.join("defaults"));
    let snapshot = run(&loc);
    assert!(snapshot.errors().is_empty(), "{:?}", snapshot.errors());
    let get = |dotted: &str| snapshot.get_dotted(dotted).cloned();
    assert_eq!(get("dark_mode"), Some(Value::Bool(false)));
    assert_eq!(get("theme_source"), Some(Value::Str("accent".to_owned())));
    assert_eq!(get("idle.dim_ac"), Some(Value::Int(120)));
    assert_eq!(get("screensaver.enabled"), Some(Value::Bool(false)));
    assert_eq!(get("wallpaper_video.hdr_peak_nits"), Some(Value::Int(1000)));
    assert_eq!(
        get("appearance.icon_theme"),
        Some(Value::Str("Papirus".to_owned()))
    );
    assert_eq!(get("clock.format"), Some(Value::Str("12h".to_owned())));
    assert_eq!(get("proxy.http.port"), Some(Value::Int(3128)));
    // An integer for a double is normalised, and an untouched key reads as its built-in.
    assert_eq!(get("extra_dim_intensity"), Some(Value::Float(1.0)));
    assert_eq!(get("idle.dim_battery"), Some(Value::Int(120)));
    assert_eq!(get("night_light_temperature"), Some(Value::Int(4000)));
    // The map `notifications.apps`: each leaf is a key, an id with dots is one segment.
    let app = |id: &str, field: &str| {
        KeyPath(vec![
            "notifications".to_owned(),
            "apps".to_owned(),
            id.to_owned(),
            field.to_owned(),
        ])
    };
    assert_eq!(
        snapshot.get(&app("org-example-app", "enable")),
        Some(&Value::Bool(false))
    );
    assert_eq!(
        snapshot.get(&app("org.example.Dotted", "details_in_lock_screen")),
        Some(&Value::Bool(true))
    );
    assert!(
        snapshot
            .resolved(&app("org-example-app", "show_banners"))
            .is_none()
    );
    assert_eq!(
        snapshot.get(&app("other-app", "enable")),
        Some(&Value::Bool(true))
    );
    assert_eq!(get("notifications.show_banners"), Some(Value::Bool(false)));
    // The user's file is the one that wrote them.
    let resolved = snapshot
        .resolved(&KeyPath::parse_dotted("dark_mode"))
        .expect("written");
    assert_eq!(resolved.origin.kind, LayerKind::Main);
    assert_eq!(resolved.origin.line, Some(1));
}

#[test]
fn bad_values_and_unknown_keys_are_reported_and_skip_only_themselves() {
    let root = tmp_dir("bad");
    let cfg = root.join("cfg");
    write_file(
        &cfg.join("hyper-shell.lua"),
        "hypershell.config{ dark_mode = false }\n\
         hypershell.config{ idle = { fade_seconds = 61 }, color_scheme = \"nope\", no_such_key = 1,\n\
         \x20 notifications = { apps = { x = { enable_sound_alerts = false } } } }\n\
         hypershell.config{ extra_dim_intensity = 2.5, night_light_temperature = 500 }\n",
    );
    let loc = locations(&cfg, &root.join("state"), &root.join("defaults"));
    let snapshot = run(&loc);
    let messages: Vec<String> = snapshot.errors().iter().map(ToString::to_string).collect();
    assert_eq!(messages.len(), 6, "{messages:#?}");
    assert!(
        messages
            .iter()
            .any(|m| m.contains("hyper-shell.lua:2") && m.contains("idle.fade_seconds"))
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("hyper-shell.lua:2") && m.contains("color_scheme"))
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("unknown config key 'no_such_key'"))
    );
    assert!(messages.iter().any(|m| m.contains("enable_sound_alerts")));
    assert!(
        messages
            .iter()
            .any(|m| m.contains("hyper-shell.lua:4") && m.contains("extra_dim_intensity"))
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("hyper-shell.lua:4") && m.contains("night_light_temperature"))
    );
    // The statement before them still applied, and so did nothing of the bad keys.
    assert_eq!(snapshot.get_dotted("dark_mode"), Some(&Value::Bool(false)));
    assert_eq!(
        snapshot.get_dotted("idle.fade_seconds"),
        Some(&Value::Int(5))
    );
    assert_eq!(
        snapshot.get_dotted("color_scheme"),
        Some(&Value::Str("scheme-tonal-spot".to_owned()))
    );
}

#[test]
fn the_main_file_overrides_the_packaged_defaults_and_the_modules_override_the_main_file() {
    let root = tmp_dir("layers");
    let cfg = root.join("cfg");
    let defaults = root.join("defaults");
    write_file(
        &defaults.join("hyper-shell.lua"),
        "hypershell.config{ idle = { dim_battery = 60, dim_ac = 100 } }\n",
    );
    write_file(
        &cfg.join("hyper-shell.lua.d/10-power.lua"),
        "hypershell.config{ idle = { dim_battery = 90, suspend_battery = 0 } }\n",
    );
    write_file(
        &cfg.join("hyper-shell.lua.d/90-late.lua"),
        "hypershell.config{ idle = { suspend_battery = 1200 } }\n",
    );
    write_file(
        &cfg.join("hyper-shell.lua"),
        "hypershell.config{ idle = { suspend_battery = 30, dim_ac = 45 } }\n",
    );
    let loc = locations(&cfg, &root.join("state"), &defaults);
    let snapshot = run(&loc);
    assert!(snapshot.errors().is_empty(), "{:?}", snapshot.errors());
    assert_eq!(
        snapshot.get_dotted("idle.dim_battery"),
        Some(&Value::Int(90))
    );
    // The modules rank above the main file; between modules the earlier name wins.
    assert_eq!(
        snapshot.get_dotted("idle.suspend_battery"),
        Some(&Value::Int(0))
    );
    // The main file ranks above the packaged defaults.
    assert_eq!(snapshot.get_dotted("idle.dim_ac"), Some(&Value::Int(45)));
}
