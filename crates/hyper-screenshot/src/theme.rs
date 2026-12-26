// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/theme.go
// See LICENSES/MIT-DankMaterialShell.txt.
// Follows hyper-shell (Apache-2.0):
//   Core/Theme.qml, as crates/hyper-shell/src/core/theme.rs ports it (the role computation)
// See LICENSES/Apache-2.0.txt.
//
// PORT: DMS reads surface, on_surface and primary from its matugen JSON and the light/dark choice from gsettings; here
// they are the shell's own roles (`surface`, `onSurface`, `primary`), computed from the shell's dconf settings
// (org.hyperde.shell, read only) as hyper-shell computes its theme.
//
// Owner: app-screenshot.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use hypertk::gvariant::Variant;
use hypertk_color::{OnContainerTones, ScoreOptions, SpecVersion};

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

/// The dconf directory of the shell's settings.
const SETTINGS_DIR: &str = "/org/hyperde/shell/";

/// The shell settings the style depends on (keys of `/org/hyperde/shell/`).
#[derive(Clone, PartialEq, Debug)]
pub struct ThemeSettings {
    /// `dark-mode`, default true.
    pub dark_mode: bool,
    /// `wallpaper`, default empty.
    pub wallpaper: String,
    /// `seed-color`, default `#6750A4`.
    pub seed_color: String,
    /// `color-scheme`, default `scheme-tonal-spot`.
    pub color_scheme: String,
}

impl Default for ThemeSettings {
    /// The schema's defaults (data/org.hyperde.shell.gschema.xml).
    fn default() -> ThemeSettings {
        ThemeSettings {
            dark_mode: true,
            wallpaper: String::new(),
            seed_color: "#6750A4".to_owned(),
            color_scheme: "scheme-tonal-spot".to_owned(),
        }
    }
}

impl ThemeSettings {
    /// From a dconf lookup of full key paths (`/org/hyperde/shell/dark-mode`, ...); missing or mistyped values take
    /// the defaults.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<Variant>) -> ThemeSettings {
        let defaults = ThemeSettings::default();
        let key = |name: &str| lookup(&format!("{SETTINGS_DIR}{name}"));
        let string = |name: &str, default: String| {
            key(name)
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or(default)
        };
        ThemeSettings {
            dark_mode: key("dark-mode")
                .and_then(|value| value.as_bool())
                .unwrap_or(defaults.dark_mode),
            wallpaper: string("wallpaper", defaults.wallpaper),
            seed_color: string("seed-color", defaults.seed_color),
            color_scheme: string("color-scheme", defaults.color_scheme),
        }
    }

    /// From the user's dconf (a `hypertk::dconf::Client` with default options), the defaults without one.
    pub fn read() -> ThemeSettings {
        match hypertk::dconf::Client::new(hypertk::dconf::ClientOptions::default()) {
            Ok(client) => ThemeSettings::from_lookup(&|key| client.read(key)),
            Err(error) => {
                log::debug!("no dconf for the overlay colours: {error}");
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
/// hyper-shell's theme does (wallpaper image source colour, else the seed; baseline for missing roles). Blocking
/// (it may decode the wallpaper).
pub fn style_for(settings: &ThemeSettings) -> OverlayStyle {
    let source = if settings.wallpaper.is_empty() {
        source_of_seed(&settings.seed_color)
    } else {
        source_of_image(&settings.wallpaper)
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
    fn defaults_without_dconf() {
        assert_eq!(
            ThemeSettings::from_lookup(&|_| None),
            ThemeSettings::default()
        );
        let defaults = ThemeSettings::default();
        assert!(defaults.dark_mode);
        assert_eq!(defaults.seed_color, "#6750A4");
        assert_eq!(defaults.color_scheme, "scheme-tonal-spot");
        assert!(defaults.wallpaper.is_empty());
    }

    #[test]
    fn settings_from_dconf_keys() {
        let values: HashMap<&str, Variant> = [
            ("/org/hyperde/shell/dark-mode", Variant::Boolean(false)),
            (
                "/org/hyperde/shell/seed-color",
                Variant::String("#E53935".into()),
            ),
            (
                "/org/hyperde/shell/color-scheme",
                Variant::String("scheme-vibrant".into()),
            ),
            // Mistyped: the default.
            ("/org/hyperde/shell/wallpaper", Variant::Int32(3)),
        ]
        .into_iter()
        .collect();
        let settings = ThemeSettings::from_lookup(&|key| values.get(key).cloned());
        assert_eq!(
            settings,
            ThemeSettings {
                dark_mode: false,
                wallpaper: String::new(),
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
            wallpaper: crate::test_support::tmp_dir()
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
}
