// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/theme.go
// See LICENSES/MIT-DankMaterialShell.txt.
// Follows hyper-shell (Apache-2.0):
//   Core/Theme.qml, as crates/hyper-shell/src/core/theme.rs ports it (the role computation)
// See LICENSES/Apache-2.0.txt.
//
// PORT: DMS reads surface, on_surface and primary from its matugen JSON and the light/dark choice from gsettings; here
// they are the shell's own roles (`surface`, `onSurface`, `primary`), computed from the shell's settings as hyper-shell
// computes its theme: hyper-shell.lua (its modules, the packaged defaults; `$HYPER_SHELL_CONFIG` names another main
// file) and the shell's state file, read once and read only with hypertk-luaconf (`data::evaluate`,
// `StateFile::load`).
//
// Owner: app-screenshot.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use std::path::Path;

use hyper_shell_logic::catalogue::{self, PROGRAM};
use hyper_shell_logic::core::theme_source::image_of;
use hypertk::settings::main_override_from_env;
use hypertk_color::{OnContainerTones, ScoreOptions, SpecVersion};
use hypertk_luaconf::catalogue::Storage;
use hypertk_luaconf::data::{self, DataApi};
use hypertk_luaconf::lua::Limits;
use hypertk_luaconf::paths::Locations;
use hypertk_luaconf::plan::Plan;
use hypertk_luaconf::state::StateFile;
use hypertk_luaconf::value::{KeyPath, Value};

/// The overlay's colours (`OverlayStyle`), straight RGB(A) bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct OverlayStyle {
    pub background: [u8; 4],
    pub text: [u8; 3],
    pub accent: [u8; 3],
}

/// `DefaultOverlayStyle`: background 30, 30, 30 at 220; text white; accent 100, 180, 255.
pub const DEFAULT_OVERLAY_STYLE: OverlayStyle = OverlayStyle {
    background: [30, 30, 30, 220],
    text: [255, 255, 255],
    accent: [100, 180, 255],
};

/// The name of the shell's state file in `$STATE` (`hyper-shell-state.lua`).
const STATE_NAME: &str = "hyper-shell-state";

/// The shell settings the style depends on (`theme_wallpaper` is a key of the state file, the others of
/// hyper-shell.lua).
#[derive(Clone, PartialEq, Debug)]
pub struct ThemeSettings {
    /// `dark_mode`, default true.
    pub dark_mode: bool,
    /// `theme_source`, default `wallpaper` (the other choice is `accent`).
    pub theme_source: String,
    /// `theme_wallpaper`, default empty: the image the colours were last taken from (the shell keeps it; this program
    /// only reads it).
    pub theme_wallpaper: String,
    /// `seed_color`, default `#6750A4`.
    pub seed_color: String,
    /// `color_scheme`, default `scheme-tonal-spot`.
    pub color_scheme: String,
}

impl Default for ThemeSettings {
    /// The built-in defaults of the shell's catalogue (a test checks them).
    fn default() -> ThemeSettings {
        ThemeSettings {
            dark_mode: true,
            theme_source: "wallpaper".to_owned(),
            theme_wallpaper: String::new(),
            seed_color: "#6750A4".to_owned(),
            color_scheme: "scheme-tonal-spot".to_owned(),
        }
    }
}

/// The effective values of the shell's settings at `locations` (with `main_override` as the user's main file), read
/// once: a setting from hyper-shell.lua's generation, a state key from the state file, both falling back to the
/// built-in default; `None` for a key the catalogue does not know. Errors of the files are logged at debug (the shell
/// reports them).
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
        log::debug!("{}: {error}", PROGRAM.file_name());
    }
    let (state, error) = StateFile::load(locations, STATE_NAME, api.catalogue.clone());
    if let Some(error) = error {
        log::debug!("{}: {error}", state.path().display());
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

impl ThemeSettings {
    /// From a lookup of dotted keys (`dark_mode`, `seed_color`, ...); missing or mistyped values take the defaults.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<Value>) -> ThemeSettings {
        let defaults = ThemeSettings::default();
        let string = |name: &str, default: String| match lookup(name) {
            Some(Value::Str(text)) => text,
            _ => default,
        };
        ThemeSettings {
            dark_mode: match lookup("dark_mode") {
                Some(Value::Bool(flag)) => flag,
                _ => defaults.dark_mode,
            },
            theme_source: string("theme_source", defaults.theme_source),
            theme_wallpaper: string("theme_wallpaper", defaults.theme_wallpaper),
            seed_color: string("seed_color", defaults.seed_color),
            color_scheme: string("color_scheme", defaults.color_scheme),
        }
    }

    /// From the files the environment names (`HYPERDE_CONFIG_DIR`, `XDG_CONFIG_HOME`, `HYPERDE_STATE_DIR`,
    /// `HYPERDE_SAFE_MODE`, `$HYPER_SHELL_CONFIG`, ...); the defaults when they cannot be located.
    pub fn read() -> ThemeSettings {
        match Locations::from_env() {
            Ok(locations) => {
                let main_override = main_override_from_env(PROGRAM);
                ThemeSettings::from_lookup(&lookup_at(&locations, main_override.as_deref()))
            }
            Err(error) => {
                log::debug!("no settings files for the overlay colours: {error}");
                ThemeSettings::default()
            }
        }
    }
}

/// A `#rrggbb` colour as RGB bytes.
fn rgb_of_hex(hex: &str) -> Option<[u8; 3]> {
    let digits = hex.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

fn rgb_of_argb(argb: u32) -> [u8; 3] {
    [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8]
}

/// The source colour of a seed text (`"#6750A4"`, hyper-shell's `source_color_of_seed`).
fn source_of_seed(seed: &str) -> Option<u32> {
    rgb_of_hex(seed)
        .map(|[r, g, b]| 0xff00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
}

/// The source colour of a wallpaper image (hyper-shell's `source_color_of_image`): decoded at
/// `hypertk_color::theme::extraction_size`, the first scored source colour.
fn source_of_image(path: &str) -> Result<u32, String> {
    let error = |error: &dyn std::fmt::Display| format!("{path}: {error}");
    let bytes = std::fs::read(path).map_err(|e| error(&e))?;
    let (width, height) = hypertk::image::image_size(&bytes).map_err(|e| error(&e))?;
    let size = hypertk_color::theme::extraction_size(width, height);
    let pixmap = hypertk::image::decode(&bytes, Some(size), 1).map_err(|e| error(&e))?;
    hypertk_color::theme::source_colors_from_rgba(&pixmap.data, ScoreOptions::default())
        .first()
        .copied()
        .ok_or_else(|| error(&"no source colour"))
}

/// The style of the settings: `surface` (alpha 220), `onSurface`, `primary` in the settings' mode, computed as
/// hyper-shell's theme does (the colour source's image, `theme-wallpaper` with `theme-source` "wallpaper", else the
/// seed; baseline for missing roles). Blocking (it may decode the image).
pub fn style_for(settings: &ThemeSettings) -> OverlayStyle {
    let image = image_of(&settings.theme_source, settings.theme_wallpaper.clone());
    let source = if image.is_empty() {
        source_of_seed(&settings.seed_color)
    } else {
        source_of_image(&image)
            .inspect_err(|error| log::debug!("overlay colours: {error}"))
            .ok()
    };
    // No source: the theme keeps its scheme, which starts as the baseline.
    let table: Vec<(String, [u32; 2])> = source
        .map(|source| {
            hypertk_color::theme::role_table_with(
                source,
                variant_of(&settings.color_scheme),
                0.0,
                SpecVersion::Spec2021,
                OnContainerTones::Original2021,
            )
            .into_iter()
            .map(|colors| (colors.role.camel_name(), [colors.dark, colors.light]))
            .collect()
        })
        .unwrap_or_default();
    let dark = settings.dark_mode;
    let pick = |role: &str, fallback: [u8; 3]| -> [u8; 3] {
        if let Some((_, pair)) = table.iter().find(|(name, _)| name == role) {
            return rgb_of_argb(if dark { pair[0] } else { pair[1] });
        }
        baseline_hex(role, dark)
            .and_then(rgb_of_hex)
            .unwrap_or(fallback)
    };
    let surface = pick("surface", [30, 30, 30]);
    OverlayStyle {
        background: [
            surface[0],
            surface[1],
            surface[2],
            DEFAULT_OVERLAY_STYLE.background[3],
        ],
        text: pick("onSurface", DEFAULT_OVERLAY_STYLE.text),
        accent: pick("primary", DEFAULT_OVERLAY_STYLE.accent),
    }
}

/// The variant of a scheme type (`"scheme-tonal-spot"`, also without the prefix; unknown names are tonal spot), as
/// hyper-shell's `theme::variant_of`.
pub fn variant_of(scheme_type: &str) -> hypertk_color::dynamiccolor::Variant {
    hypertk_color::dynamiccolor::Variant::from_name(scheme_type)
        .unwrap_or(hypertk_color::dynamiccolor::Variant::TonalSpot)
}

/// The baseline colour (`Core/js/baseline.js`, hyper-shell-logic's `core::baseline::ROLES`) of a role in a mode, as
/// `#rrggbb`.
pub fn baseline_hex(role: &str, dark: bool) -> Option<&'static str> {
    hyper_shell_logic::core::baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, pair)| if dark { pair[0] } else { pair[1] })
}

/// The style of the user's settings, computed once per process.
static STYLE: OnceLock<OverlayStyle> = OnceLock::new();
/// Whether a prefetch thread was started.
static PREFETCHING: AtomicBool = AtomicBool::new(false);

/// `PrefetchOverlayStyle`: starts `load_overlay_style` on a worker thread.
pub fn prefetch_overlay_style() {
    if STYLE.get().is_some() || PREFETCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("hyper-screenshot-theme".to_owned())
        .spawn(|| {
            load_overlay_style();
        });
    if let Err(error) = spawned {
        log::debug!("overlay colours prefetch: {error}");
        PREFETCHING.store(false, Ordering::SeqCst);
    }
}

/// `LoadOverlayStyle`: the style (computed once per process; waits for a running prefetch).
pub fn load_overlay_style() -> OverlayStyle {
    *STYLE.get_or_init(|| style_for(&ThemeSettings::read()))
}

/// The style once it is known, waiting at most `timeout` for a running prefetch (the first paint's 200 ms); `None`
/// when it is not ready by then.
pub fn overlay_style_within(timeout: Duration) -> Option<OverlayStyle> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(style) = STYLE.get() {
            return Some(*style);
        }
        if !PREFETCHING.load(Ordering::SeqCst) || Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The style if it is known already.
pub fn overlay_style_now() -> Option<OverlayStyle> {
    STYLE.get().copied()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn hex(text: &str) -> [u8; 3] {
        rgb_of_hex(text).unwrap()
    }

    #[test]
    fn defaults_without_settings() {
        assert_eq!(
            ThemeSettings::from_lookup(&|_| None),
            ThemeSettings::default()
        );
        let defaults = ThemeSettings::default();
        assert!(defaults.dark_mode);
        assert_eq!(defaults.seed_color, "#6750A4");
        assert_eq!(defaults.color_scheme, "scheme-tonal-spot");
        assert_eq!(defaults.theme_source, "wallpaper");
        assert!(defaults.theme_wallpaper.is_empty());
    }

    #[test]
    fn the_defaults_are_the_catalogues() {
        let catalogue = catalogue::catalogue();
        let built_in = |name: &str| {
            catalogue
                .get(&KeyPath::parse_dotted(name))
                .map(|desc| desc.default.clone())
        };
        assert_eq!(
            ThemeSettings::from_lookup(&built_in),
            ThemeSettings::default()
        );
        assert_eq!(
            catalogue
                .get(&KeyPath::parse_dotted("theme_wallpaper"))
                .unwrap()
                .storage,
            Storage::State
        );
    }

    #[test]
    fn settings_from_lua_keys() {
        let text = |value: &str| Value::Str(value.to_owned());
        let values: HashMap<&str, Value> = [
            ("dark_mode", Value::Bool(false)),
            ("seed_color", text("#E53935")),
            ("color_scheme", text("scheme-vibrant")),
            ("theme_source", text("accent")),
            // Mistyped: the default.
            ("theme_wallpaper", Value::Int(3)),
            // Not read: the shell keeps `theme_wallpaper` from it.
            ("wallpaper", text("/some/image.png")),
        ]
        .into_iter()
        .collect();
        let settings = ThemeSettings::from_lookup(&|key| values.get(key).cloned());
        assert_eq!(
            settings,
            ThemeSettings {
                dark_mode: false,
                theme_source: "accent".into(),
                theme_wallpaper: String::new(),
                seed_color: "#E53935".into(),
                color_scheme: "scheme-vibrant".into(),
            }
        );
    }

    #[test]
    fn the_baseline_seed_gives_the_baseline_roles() {
        // Core/js/baseline.js is Material 3's baseline: the tonal spot of #6750A4.
        let dark = style_for(&ThemeSettings::default());
        assert_eq!(dark.background, {
            let [r, g, b] = hex(baseline_hex("surface", true).unwrap());
            [r, g, b, 220]
        });
        assert_eq!(dark.text, hex(baseline_hex("onSurface", true).unwrap()));
        assert_eq!(dark.accent, hex(baseline_hex("primary", true).unwrap()));
        let light = style_for(&ThemeSettings {
            dark_mode: false,
            ..ThemeSettings::default()
        });
        assert_eq!(
            &light.background[..3],
            &hex(baseline_hex("surface", false).unwrap())
        );
        assert_eq!(light.text, hex(baseline_hex("onSurface", false).unwrap()));
        assert_eq!(light.accent, hex(baseline_hex("primary", false).unwrap()));
        // baseline.js: primary is #cfbdfe dark, #65558f light.
        assert_eq!(dark.accent, [0xcf, 0xbd, 0xfe]);
        assert_eq!(light.accent, [0x65, 0x55, 0x8f]);
    }

    #[test]
    fn broken_sources_keep_the_baseline() {
        let bad_seed = style_for(&ThemeSettings {
            seed_color: "red".into(),
            ..ThemeSettings::default()
        });
        assert_eq!(bad_seed.accent, hex(baseline_hex("primary", true).unwrap()));
        let missing = style_for(&ThemeSettings {
            theme_wallpaper: crate::test_support::tmp_dir()
                .join("no-such-wallpaper.png")
                .to_string_lossy()
                .into_owned(),
            ..ThemeSettings::default()
        });
        assert_eq!(missing.accent, hex(baseline_hex("primary", true).unwrap()));
        // Another seed changes the colours.
        let red = style_for(&ThemeSettings {
            seed_color: "#E53935".into(),
            ..ThemeSettings::default()
        });
        assert_ne!(red.accent, bad_seed.accent);
        assert_eq!(variant_of("vibrant"), variant_of("scheme-vibrant"));
        assert_eq!(
            variant_of("nonsense"),
            hypertk_color::dynamiccolor::Variant::TonalSpot
        );
    }

    /// A one-colour wallpaper image (`#4285f4`, as hyper-dialog's fixture): the first scored source colour of a
    /// one-colour image is that colour, so its style is the style of the seed `#4285F4`.
    fn blue_wallpaper(name: &str) -> String {
        let path = crate::test_support::tmp_dir().join(name);
        std::fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#4285f4"/></svg>"##,
        )
        .expect("the wallpaper file");
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn the_wallpaper_source_takes_the_theme_image() {
        let image = blue_wallpaper("theme-test-wallpaper-source.svg");
        let blue_seed = ThemeSettings {
            seed_color: "#4285F4".into(),
            ..ThemeSettings::default()
        };
        let red_seed = ThemeSettings {
            seed_color: "#E53935".into(),
            ..ThemeSettings::default()
        };
        // With `wallpaper` the image decides, not the seed.
        let from_image = style_for(&ThemeSettings {
            theme_wallpaper: image,
            ..red_seed.clone()
        });
        assert_eq!(from_image, style_for(&blue_seed));
        assert_ne!(from_image, style_for(&red_seed));
        // While `theme-wallpaper` is empty the seed decides.
        assert_ne!(style_for(&red_seed), style_for(&blue_seed));
    }

    #[test]
    fn the_accent_source_takes_the_seed_and_ignores_the_theme_image() {
        let image = blue_wallpaper("theme-test-accent-source.svg");
        let red_seed = ThemeSettings {
            seed_color: "#E53935".into(),
            ..ThemeSettings::default()
        };
        let accent = ThemeSettings {
            theme_source: "accent".into(),
            theme_wallpaper: image,
            ..red_seed.clone()
        };
        assert_eq!(style_for(&accent), style_for(&red_seed));
        // Not even an image that cannot be read matters.
        let missing = ThemeSettings {
            theme_wallpaper: crate::test_support::tmp_dir()
                .join("no-such-wallpaper.png")
                .to_string_lossy()
                .into_owned(),
            ..accent
        };
        assert_eq!(style_for(&missing), style_for(&red_seed));
    }

    #[test]
    fn the_settings_file_and_the_state_file_are_read() {
        let dir = crate::test_support::tmp_dir().join(format!("theme-lua-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["config/hyper-shell.lua.d", "state", "defaults"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(
            dir.join("config/hyper-shell.lua"),
            "hypershell.config{ dark_mode = false, seed_color = \"#E53935\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("config/hyper-shell.lua.d/10-x.lua"),
            "hypershell.config{ seed_color = \"#000000\", color_scheme = \"scheme-vibrant\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("state/hyper-shell-state.lua"),
            "return { version = 1, values = { theme_wallpaper = \"/pictures/a.png\" } }\n",
        )
        .unwrap();
        let vars = [
            ("HYPERDE_CONFIG_DIR", dir.join("config")),
            ("HYPERDE_STATE_DIR", dir.join("state")),
            ("HYPERDE_DEFAULTS_DIR", dir.join("defaults")),
        ];
        let locations = Locations::from_vars(&|name| {
            vars.iter()
                .find(|(var, _)| *var == name)
                .map(|(_, path)| path.clone().into_os_string())
        })
        .unwrap();
        assert_eq!(
            ThemeSettings::from_lookup(&lookup_at(&locations, None)),
            ThemeSettings {
                dark_mode: false,
                theme_source: "wallpaper".into(),
                theme_wallpaper: "/pictures/a.png".into(),
                seed_color: "#E53935".into(),
                color_scheme: "scheme-vibrant".into(),
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
