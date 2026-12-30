// hyper-shell, no QML counterpart: the shell settings the dialog reads, once at start and read only: hyper-shell.lua
// (the user's layered Lua file, its modules and the packaged defaults; `$HYPER_SHELL_CONFIG` names another main file)
// and the shell's state file, evaluated with hypertk-luaconf (`data::evaluate`, `StateFile::load`). hyper-shell-logic's
// catalogue names the keys and their built-in defaults; hyper-shell owns and writes them.
//
// Owner: app-dialog.

use std::collections::BTreeMap;
use std::path::Path;

use hyper_shell_logic::catalogue::{self, PROGRAM};
use hypertk::settings::main_override_from_env;
use hypertk_luaconf::catalogue::Storage;
use hypertk_luaconf::data::{self, DataApi};
use hypertk_luaconf::lua::Limits;
use hypertk_luaconf::paths::Locations;
use hypertk_luaconf::plan::Plan;
use hypertk_luaconf::state::StateFile;
use hypertk_luaconf::value::{KeyPath, Value};

/// The name of the shell's state file in `$STATE` (`hyper-shell-state.lua`).
const STATE_NAME: &str = "hyper-shell-state";

/// The keys read (`theme_wallpaper` is a key of the state file, the others of hyper-shell.lua).
#[allow(
    dead_code,
    reason = "the contract's table; a test checks it against the catalogue and `ShellSettings::default`"
)]
pub const KEYS: [&str; 7] = [
    "dark_mode",
    "theme_source",
    "theme_wallpaper",
    "seed_color",
    "color_scheme",
    "display_size",
    "displays",
];

/// The settings.
#[derive(Clone, PartialEq, Debug)]
pub struct ShellSettings {
    pub dark_mode: bool,
    /// `theme_source`: where the colours come from, `wallpaper` or `accent`.
    pub theme_source: String,
    /// `theme_wallpaper`: the image the colours were last taken from (the shell keeps it); read, never written.
    pub theme_wallpaper: String,
    pub seed_color: String,
    pub color_scheme: String,
    /// `display_size`: Android's display size factor.
    pub display_size: f64,
    /// `displays`: the `diagonal` (inches) of each output name that has one.
    pub diagonals: BTreeMap<String, f64>,
}

impl Default for ShellSettings {
    /// The built-in defaults of [`KEYS`] (a test checks them against the catalogue).
    fn default() -> ShellSettings {
        ShellSettings {
            dark_mode: true,
            theme_source: "wallpaper".to_owned(),
            theme_wallpaper: String::new(),
            seed_color: "#6750A4".to_owned(),
            color_scheme: "scheme-tonal-spot".to_owned(),
            display_size: 1.0,
            diagonals: BTreeMap::new(),
        }
    }
}

/// The effective values of the shell's settings at `locations` (with `main_override` as the user's main file), read
/// once: a setting from hyper-shell.lua's generation, a state key from the state file, both falling back to the
/// built-in default; `None` for a key the catalogue does not know. Errors of the files are logged; a file that fails
/// keeps nothing (the defaults apply in its place).
pub fn lookup_at(
    locations: &Locations,
    main_override: Option<&Path>,
) -> impl Fn(&str) -> Option<Value> + use<> {
    let api = DataApi {
        program: PROGRAM,
        catalogue: catalogue::catalogue(),
        lists: catalogue::list_specs(),
    };
    let plan = Plan::build(PROGRAM, locations, main_override);
    let snapshot = data::evaluate(&api, &plan, None, &Limits::DATA);
    for error in snapshot.errors() {
        log::warn!("{}: {error}", PROGRAM.file_name());
    }
    let (state, error) = StateFile::load(locations, STATE_NAME, api.catalogue.clone());
    if let Some(error) = error {
        log::warn!("{}: {error}", state.path().display());
    }
    let catalogue = api.catalogue;
    move |key| {
        let path = KeyPath::parse_dotted(key);
        let desc = catalogue.get(&path)?;
        let value = match desc.storage {
            Storage::State => state.get(&path),
            Storage::Setting => snapshot.get(&path),
        };
        Some(value.cloned().unwrap_or_else(|| desc.default.clone()))
    }
}

impl ShellSettings {
    /// From a lookup of dotted keys (`dark_mode`, `displays`, ...); missing or mistyped values take the defaults.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<Value>) -> ShellSettings {
        let defaults = ShellSettings::default();
        let text = |name: &str, default: String| match lookup(name) {
            Some(Value::Str(text)) => text,
            _ => default,
        };
        ShellSettings {
            dark_mode: match lookup("dark_mode") {
                Some(Value::Bool(flag)) => flag,
                _ => defaults.dark_mode,
            },
            theme_source: text("theme_source", defaults.theme_source),
            theme_wallpaper: text("theme_wallpaper", defaults.theme_wallpaper),
            seed_color: text("seed_color", defaults.seed_color),
            color_scheme: text("color_scheme", defaults.color_scheme),
            display_size: lookup("display_size")
                .as_ref()
                .and_then(number)
                .filter(|size| size.is_finite())
                .unwrap_or(defaults.display_size),
            diagonals: lookup("displays")
                .map(|value| diagonals_of(&value))
                .unwrap_or_default(),
        }
    }

    /// From the files the environment names (`HYPERDE_CONFIG_DIR`, `XDG_CONFIG_HOME`, `HYPERDE_STATE_DIR`,
    /// `HYPERDE_SAFE_MODE`, `$HYPER_SHELL_CONFIG`, ...); the defaults when they cannot be located.
    pub fn read() -> ShellSettings {
        match Locations::from_env() {
            Ok(locations) => {
                let main_override = main_override_from_env(PROGRAM);
                ShellSettings::from_lookup(&lookup_at(&locations, main_override.as_deref()))
            }
            Err(error) => {
                log::warn!(
                    "settings: {} cannot be located ({error}); the defaults apply",
                    PROGRAM.file_name()
                );
                ShellSettings::default()
            }
        }
    }

    /// The diagonal of an output, 0 when the settings name none.
    pub fn diagonal(&self, output: &str) -> f64 {
        self.diagonals.get(output).copied().unwrap_or(0.0)
    }
}

/// A number's value (an integer or a float).
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Float(number) => Some(*number),
        Value::Int(number) => Some(*number as f64),
        _ => None,
    }
}

/// The `diagonal` of every output of a `displays` value (a map of output names to tables); entries of another shape
/// are skipped.
fn diagonals_of(displays: &Value) -> BTreeMap<String, f64> {
    let Value::Map(outputs) = displays else {
        return BTreeMap::new();
    };
    outputs
        .iter()
        .filter_map(|(name, properties)| {
            let Value::Map(properties) = properties else {
                return None;
            };
            let diagonal = properties.get("diagonal").and_then(number)?;
            Some((name.clone(), diagonal))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_defaults_are_the_catalogues() {
        let catalogue = catalogue::catalogue();
        let built_in = |name: &str| {
            catalogue
                .get(&KeyPath::parse_dotted(name))
                .unwrap_or_else(|| panic!("{name} is a key"))
                .default
                .clone()
        };
        let all: BTreeMap<String, Value> = KEYS
            .iter()
            .map(|name| ((*name).to_owned(), built_in(name)))
            .collect();
        assert_eq!(
            ShellSettings::from_lookup(&|name| all.get(name).cloned()),
            ShellSettings::default()
        );
        // `theme_wallpaper` is the shell's state, the others are settings.
        for name in KEYS {
            let storage = catalogue.get(&KeyPath::parse_dotted(name)).unwrap().storage;
            let expected = if name == "theme_wallpaper" {
                Storage::State
            } else {
                Storage::Setting
            };
            assert_eq!(storage, expected, "{name}");
        }
    }

    fn displays(entries: &[(&str, &[(&str, Value)])]) -> Value {
        Value::Map(
            entries
                .iter()
                .map(|(name, properties)| {
                    (
                        (*name).to_owned(),
                        Value::Map(
                            properties
                                .iter()
                                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                                .collect(),
                        ),
                    )
                })
                .collect(),
        )
    }

    fn lookup_of(values: Vec<(&'static str, Value)>) -> impl Fn(&str) -> Option<Value> {
        move |key| {
            values
                .iter()
                .find(|(name, _)| key == *name)
                .map(|(_, value)| value.clone())
        }
    }

    fn text(value: &str) -> Value {
        Value::Str(value.to_owned())
    }

    #[test]
    fn nothing_found_gives_the_defaults() {
        assert_eq!(
            ShellSettings::from_lookup(&|_| None),
            ShellSettings::default()
        );
        assert_eq!(ShellSettings::default().diagonal("DP-1"), 0.0);
    }

    #[test]
    fn values_are_read_from_their_keys() {
        let lookup = lookup_of(vec![
            ("dark_mode", Value::Bool(false)),
            ("theme_source", text("accent")),
            ("theme_wallpaper", text("/some/image.png")),
            ("seed_color", text("#4285F4")),
            ("color_scheme", text("scheme-expressive")),
            ("display_size", Value::Float(1.15)),
            (
                "displays",
                displays(&[
                    ("DP-1", &[("diagonal", Value::Float(27.0))]),
                    ("eDP-1", &[]),
                    ("HDMI-A-2", &[("diagonal", Value::Int(32))]),
                ]),
            ),
        ]);
        let settings = ShellSettings::from_lookup(&lookup);
        assert!(!settings.dark_mode);
        assert_eq!(settings.theme_source, "accent");
        assert_eq!(settings.theme_wallpaper, "/some/image.png");
        assert_eq!(settings.seed_color, "#4285F4");
        assert_eq!(settings.color_scheme, "scheme-expressive");
        assert_eq!(settings.display_size, 1.15);
        assert_eq!(settings.diagonal("DP-1"), 27.0);
        assert_eq!(settings.diagonal("HDMI-A-2"), 32.0);
        // An output without a diagonal and an output nobody named: 0.
        assert_eq!(settings.diagonal("eDP-1"), 0.0);
        assert_eq!(settings.diagonal("HDMI-A-1"), 0.0);
    }

    #[test]
    fn mistyped_values_take_the_defaults() {
        let lookup = lookup_of(vec![
            ("dark_mode", text("yes")),
            ("theme_source", Value::Bool(false)),
            ("theme_wallpaper", Value::Bool(true)),
            ("seed_color", Value::Float(1.0)),
            ("color_scheme", Value::Int(3)),
            ("display_size", text("big")),
            ("displays", text("{}")),
        ]);
        assert_eq!(
            ShellSettings::from_lookup(&lookup),
            ShellSettings::default()
        );
        let lookup = lookup_of(vec![("display_size", Value::Float(f64::NAN))]);
        assert_eq!(ShellSettings::from_lookup(&lookup).display_size, 1.0);
    }

    /// A directory of a test under the target directory, removed on drop.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> TestDir {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let target = option_env!("CARGO_TARGET_DIR")
                .map_or_else(|| root.join("target"), |dir| root.join(dir));
            let dir = target
                .join("tmp")
                .join("hyper-dialog")
                .join(format!("{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("config")).unwrap();
            std::fs::create_dir_all(dir.join("state")).unwrap();
            std::fs::create_dir_all(dir.join("defaults")).unwrap();
            TestDir(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn locations(dir: &Path) -> Locations {
        let vars: Vec<(&str, OsString)> = vec![
            ("HYPERDE_CONFIG_DIR", dir.join("config").into_os_string()),
            ("HYPERDE_STATE_DIR", dir.join("state").into_os_string()),
            (
                "HYPERDE_DEFAULTS_DIR",
                dir.join("defaults").into_os_string(),
            ),
        ];
        Locations::from_vars(&|name| {
            vars.iter()
                .find(|(var, _)| *var == name)
                .map(|(_, value)| value.clone())
        })
        .unwrap()
    }

    #[test]
    fn the_settings_file_and_the_state_file_are_read() {
        let dir = TestDir::new("settings-lua");
        std::fs::write(
            dir.0.join("defaults/hyper-shell.lua"),
            "hypershell.config{ display_size = 1.25 }\n",
        )
        .unwrap();
        std::fs::write(
            dir.0.join("config/hyper-shell.lua"),
            "hypershell.config{\n  dark_mode = false, seed_color = \"#4285F4\",\n  displays = { [\"DP-1\"] = { diagonal = 27 } },\n}\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.0.join("config/hyper-shell.lua.d")).unwrap();
        std::fs::write(
            dir.0.join("config/hyper-shell.lua.d/10-theme.lua"),
            "hypershell.config{ theme_source = \"accent\", seed_color = \"#000000\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.0.join("state/hyper-shell-state.lua"),
            "-- machine-written; do not edit; settings belong in hyper-shell.lua\nreturn { version = 1, values = { theme_wallpaper = \"/pictures/a.png\" } }\n",
        )
        .unwrap();
        let settings = ShellSettings::from_lookup(&lookup_at(&locations(&dir.0), None));
        assert_eq!(
            settings,
            ShellSettings {
                dark_mode: false,
                theme_source: "accent".to_owned(),
                theme_wallpaper: "/pictures/a.png".to_owned(),
                // The user's module beats the user's main file (hypertk-luaconf's order: the settings app writes only
                // the main file, so a module holds the overrides it must not change).
                seed_color: "#000000".to_owned(),
                color_scheme: "scheme-tonal-spot".to_owned(),
                display_size: 1.25,
                diagonals: BTreeMap::from([("DP-1".to_owned(), 27.0)]),
            }
        );
        // A state key in hyper-shell.lua is not the state: only the state file is.
        std::fs::write(
            dir.0.join("config/hyper-shell.lua"),
            "hypershell.config{ theme_wallpaper = \"/pictures/b.png\" }\n",
        )
        .unwrap();
        let settings = ShellSettings::from_lookup(&lookup_at(&locations(&dir.0), None));
        assert_eq!(settings.theme_wallpaper, "/pictures/a.png");
        // `$HYPER_SHELL_CONFIG`: another main file replaces only the user's.
        let other = dir.0.join("other.lua");
        std::fs::write(
            &other,
            "hypershell.config{ color_scheme = \"scheme-vibrant\" }\n",
        )
        .unwrap();
        let settings = ShellSettings::from_lookup(&lookup_at(&locations(&dir.0), Some(&other)));
        assert_eq!(settings.color_scheme, "scheme-vibrant");
        assert!(settings.dark_mode, "the default main file is not read");
        assert_eq!(
            settings.display_size, 1.25,
            "the packaged defaults still apply"
        );
        // The files are only read.
        assert!(!dir.0.join("config/.settings.lock").exists());
    }
}
