// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/Theme.qml, as crates/hyper-shell/src/core/theme.rs ports it (role_table_for, source_color_of_image,
//   source_color_of_seed, the baseline fallback)
// See LICENSES/Apache-2.0.txt.
//
// The dialog's colours are the shell's: the same roles from the same settings, computed once before the window shows.
//
// Owner: app-dialog.

use std::collections::BTreeMap;
use std::path::Path;

use hyper_shell_logic::core::theme_source::image_of;
use hypertk::core::geom::Color;
use hypertk_color::utils::string::argb_from_hex;
use hypertk_color::{OnContainerTones, ScoreOptions, SpecVersion};

use crate::settings::ShellSettings;

/// Role name (QML's camel case: `surfaceContainerHigh`) → `[dark, light]`.
pub type RoleTable = BTreeMap<String, [Color; 2]>;

/// `pick`'s colour for a role that is in neither the scheme nor the baseline: `#ff00ff`.
pub const MISSING_ROLE: Color = Color::new(1.0, 0.0, 1.0, 1.0);

/// The four roles the dialog draws with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DialogColors {
    /// `surfaceContainerHigh`: the card.
    pub surface_container_high: Color,
    /// `onSurface` (`surfaceText`): the heading.
    pub surface_text: Color,
    /// `onSurfaceVariant` (`surfaceVariantText`): the message.
    pub surface_variant_text: Color,
    /// `primary`: the buttons' labels and state layers.
    pub primary: Color,
}

/// Every role of a scheme type from a source colour (ARGB): `hypertk_color::theme::role_table_with(source, variant,
/// 0.0, SpecVersion::Spec2021, OnContainerTones::Original2021)` by `Role::camel_name()`.
pub fn role_table_for(source: u32, scheme_type: &str) -> RoleTable {
    hypertk_color::theme::role_table_with(
        source,
        variant_of(scheme_type),
        0.0,
        SpecVersion::Spec2021,
        OnContainerTones::Original2021,
    )
    .into_iter()
    .map(|colors| {
        (
            colors.role.camel_name(),
            [color_of_argb(colors.dark), color_of_argb(colors.light)],
        )
    })
    .collect()
}

/// An opaque ARGB colour.
fn color_of_argb(argb: u32) -> Color {
    Color::from_rgba8((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, 255)
}

/// A `#rrggbb` colour.
fn color_of_hex(hex: &str) -> Option<Color> {
    argb_from_hex(hex).map(color_of_argb)
}

/// The variant of a scheme type (`scheme-` prefix optional; unknown names are tonal spot).
pub fn variant_of(scheme_type: &str) -> hypertk_color::dynamiccolor::Variant {
    hypertk_color::dynamiccolor::Variant::from_name(scheme_type)
        .unwrap_or(hypertk_color::dynamiccolor::Variant::TonalSpot)
}

/// The source colour of an image file (decoded at `extraction_size`, the first scored source colour).
pub fn source_color_of_image(path: &Path) -> Result<u32, String> {
    let error = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let bytes = std::fs::read(path).map_err(|e| error(&e))?;
    let (width, height) = hypertk::image::image_size(&bytes).map_err(|e| error(&e))?;
    let size = hypertk_color::theme::extraction_size(width, height);
    // The pixmap is premultiplied; only opaque pixels count, and those are the same straight.
    let pixmap = hypertk::image::decode(&bytes, Some(size), 1).map_err(|e| error(&e))?;
    hypertk_color::theme::source_colors_from_rgba(&pixmap.data, ScoreOptions::default())
        .first()
        .copied()
        .ok_or_else(|| error(&"no source colour"))
}

/// The source colour of `#rrggbb`; `None` otherwise.
pub fn source_color_of_seed(seed: &str) -> Option<u32> {
    let hex = seed.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|rgb| 0xff00_0000 | rgb)
}

/// A role in a mode: the table's, else the baseline's (hyper-shell-logic's `core::baseline::ROLES`), else magenta.
pub fn pick(table: &RoleTable, role: &str, dark: bool) -> Color {
    let index = if dark { 0 } else { 1 };
    if let Some(pair) = table.get(role) {
        return pair[index];
    }
    baseline_hex(role, dark)
        .and_then(color_of_hex)
        .unwrap_or(MISSING_ROLE)
}

/// The dialog's colours for the settings (an unusable wallpaper or seed: the baseline, logged).
pub fn colors_for(settings: &ShellSettings) -> DialogColors {
    // The shell's rule (`theme_source::image_of`): the image with `wallpaper` while `theme_wallpaper` is set, else the
    // seed colour.
    let image = image_of(&settings.theme_source, settings.theme_wallpaper.clone());
    let table = if image.is_empty() {
        source_color_of_seed(&settings.seed_color)
            .map(|source| role_table_for(source, &settings.color_scheme))
            .ok_or_else(|| format!("the seed colour {:?} is not #rrggbb", settings.seed_color))
    } else {
        source_color_of_image(Path::new(&image))
            .map(|source| role_table_for(source, &settings.color_scheme))
    };
    let table = table.unwrap_or_else(|error| {
        log::warn!("the theme got no colours: {error}");
        RoleTable::new()
    });
    let dark = settings.dark_mode;
    DialogColors {
        surface_container_high: pick(&table, "surfaceContainerHigh", dark),
        surface_text: pick(&table, "onSurface", dark),
        surface_variant_text: pick(&table, "onSurfaceVariant", dark),
        primary: pick(&table, "primary", dark),
    }
}

/// The baseline colour of a role in a mode (`#rrggbb`).
pub fn baseline_hex(role: &str, dark: bool) -> Option<&'static str> {
    hyper_shell_logic::core::baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, pair)| if dark { pair[0] } else { pair[1] })
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::core::baseline;

    use super::*;

    const ROLES: [&str; 4] = [
        "surfaceContainerHigh",
        "onSurface",
        "onSurfaceVariant",
        "primary",
    ];

    fn hex(text: &str) -> Color {
        color_of_hex(text).expect("a #rrggbb colour")
    }

    fn colors_of(table: &RoleTable, dark: bool) -> DialogColors {
        DialogColors {
            surface_container_high: pick(table, ROLES[0], dark),
            surface_text: pick(table, ROLES[1], dark),
            surface_variant_text: pick(table, ROLES[2], dark),
            primary: pick(table, ROLES[3], dark),
        }
    }

    fn baseline_colors(dark: bool) -> DialogColors {
        let role = |name: &str| hex(baseline_hex(name, dark).expect("a baseline role"));
        DialogColors {
            surface_container_high: role(ROLES[0]),
            surface_text: role(ROLES[1]),
            surface_variant_text: role(ROLES[2]),
            primary: role(ROLES[3]),
        }
    }

    /// The settings with the default colour source (`wallpaper`) and a theme image.
    fn settings(dark: bool, seed: &str, theme_wallpaper: &str) -> ShellSettings {
        ShellSettings {
            dark_mode: dark,
            seed_color: seed.to_owned(),
            theme_wallpaper: theme_wallpaper.to_owned(),
            ..ShellSettings::default()
        }
    }

    #[test]
    fn the_baseline_seed_gives_the_baseline_roles_in_both_modes() {
        // Core/js/baseline.js: Material 3's baseline, tonal spot of #6750A4.
        for dark in [true, false] {
            let colors = colors_for(&settings(dark, "#6750A4", ""));
            assert_eq!(colors, baseline_colors(dark), "dark {dark}");
        }
        // The roles the baseline names are the table's, whole.
        let table = role_table_for(0xff67_50a4, "scheme-tonal-spot");
        for (role, [dark, light]) in baseline::ROLES {
            let pair = table
                .get(role)
                .unwrap_or_else(|| panic!("{role} is missing"));
            assert_eq!([pair[0], pair[1]], [hex(dark), hex(light)], "{role}");
        }
    }

    #[test]
    fn another_seed_gives_the_colour_tables_roles() {
        let source = 0xff42_85f4;
        let table = hypertk_color::theme::role_table_with(
            source,
            hypertk_color::dynamiccolor::Variant::Expressive,
            0.0,
            SpecVersion::Spec2021,
            OnContainerTones::Original2021,
        );
        let expected = |name: &str, dark: bool| {
            let colors = table
                .iter()
                .find(|colors| colors.role.camel_name() == name)
                .expect("a role");
            color_of_argb(if dark { colors.dark } else { colors.light })
        };
        for dark in [true, false] {
            let colors = colors_for(&ShellSettings {
                dark_mode: dark,
                seed_color: "#4285F4".to_owned(),
                color_scheme: "scheme-expressive".to_owned(),
                ..ShellSettings::default()
            });
            assert_eq!(colors.surface_container_high, expected(ROLES[0], dark));
            assert_eq!(colors.surface_text, expected(ROLES[1], dark));
            assert_eq!(colors.surface_variant_text, expected(ROLES[2], dark));
            assert_eq!(colors.primary, expected(ROLES[3], dark));
            assert_ne!(colors, baseline_colors(dark));
        }
    }

    #[test]
    fn an_unusable_seed_or_wallpaper_falls_back_to_the_baseline() {
        for dark in [true, false] {
            assert_eq!(
                colors_for(&settings(dark, "blue", "")),
                baseline_colors(dark)
            );
            assert_eq!(
                colors_for(&settings(dark, "#12345", "")),
                baseline_colors(dark)
            );
            let missing = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-image.png");
            assert_eq!(
                colors_for(&settings(dark, "#4285F4", &missing.to_string_lossy())),
                baseline_colors(dark)
            );
        }
    }

    #[test]
    fn seeds_are_exactly_hash_and_six_digits() {
        assert_eq!(source_color_of_seed("#6750A4"), Some(0xff67_50a4));
        assert_eq!(source_color_of_seed("#6750a4"), Some(0xff67_50a4));
        for bad in [
            "6750A4", "#6750A", "#6750A4F", "#67 0A4", "#+67A4B", "", "#",
        ] {
            assert_eq!(source_color_of_seed(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_role_nobody_names_is_magenta_and_scheme_types_fall_back_to_tonal_spot() {
        assert_eq!(pick(&RoleTable::new(), "noSuchRole", true), MISSING_ROLE);
        assert_eq!(
            role_table_for(0xff67_50a4, "no-such-scheme"),
            role_table_for(0xff67_50a4, "tonal-spot")
        );
    }

    #[test]
    fn an_image_gives_its_dominant_source_colour() {
        // tests/fixtures/blue.svg is one rect of #4285f4: the first scored source colour of a one-colour image is
        // that colour.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/blue.svg");
        assert_eq!(source_color_of_image(&path), Ok(0xff42_85f4));
        // The theme image drives the colours the same way.
        let colors = colors_for(&settings(true, "#6750A4", &path.to_string_lossy()));
        let table = role_table_for(0xff42_85f4, "scheme-tonal-spot");
        assert_eq!(colors, colors_of(&table, true));
        assert_ne!(colors, baseline_colors(true));
    }

    #[test]
    fn the_accent_source_takes_the_seed_and_ignores_the_theme_image() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/blue.svg");
        let image = path.to_string_lossy();
        for dark in [true, false] {
            // With `accent` the seed colour decides, whatever image the theme still names.
            let accent = ShellSettings {
                theme_source: "accent".to_owned(),
                ..settings(dark, "#E53935", &image)
            };
            let table = role_table_for(0xffe5_3935, "scheme-tonal-spot");
            assert_eq!(colors_for(&accent), colors_of(&table, dark), "dark {dark}");
            // An image that cannot be read does not matter either.
            let missing = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-image.png");
            let accent = ShellSettings {
                theme_wallpaper: missing.to_string_lossy().into_owned(),
                ..accent
            };
            assert_eq!(colors_for(&accent), colors_of(&table, dark), "dark {dark}");
        }
    }

    #[test]
    fn the_wallpaper_source_takes_the_seed_while_the_theme_image_is_empty() {
        for dark in [true, false] {
            let table = role_table_for(0xffe5_3935, "scheme-tonal-spot");
            assert_eq!(
                colors_for(&settings(dark, "#E53935", "")),
                colors_of(&table, dark),
                "dark {dark}"
            );
        }
    }

    #[test]
    fn the_wallpaper_key_is_not_read() {
        // Only `theme_wallpaper` counts: a lookup that answers `wallpaper` alone gives the defaults.
        let lookup = |key: &str| {
            (key == "wallpaper")
                .then(|| hypertk_luaconf::value::Value::Str("/some/image.png".into()))
        };
        assert_eq!(
            ShellSettings::from_lookup(&lookup),
            ShellSettings::default()
        );
    }
}
