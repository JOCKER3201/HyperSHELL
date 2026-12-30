// hyper-shell, no QML counterpart: the colours of the window (docs/SETTINGS.md section 6.3): the shell's Material roles
// from the host, and DankMaterialShell's surfaces mapped onto them as DMS's defaults do (Common/Theme.qml:
// hostSurface, cardSurface, chipSurface, chipSurfaceNested, selectedContainer).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::Memo;
use hypertk::core::geom::Color;
use hypertk::shape::Shape;

use crate::host::{RoleTable, ThemeSource};

/// The colour of a role in neither the shell's scheme nor the baseline (as the shell's theme draws it).
pub const MISSING_ROLE: Color = Color::new(1.0, 0.0, 1.0, 1.0);

/// Material role names (camel case, as the shell's scheme keys them).
pub mod roles {
    pub const PRIMARY: &str = "primary";
    pub const ON_PRIMARY: &str = "onPrimary";
    pub const PRIMARY_CONTAINER: &str = "primaryContainer";
    pub const ON_PRIMARY_CONTAINER: &str = "onPrimaryContainer";
    pub const SECONDARY: &str = "secondary";
    pub const SECONDARY_CONTAINER: &str = "secondaryContainer";
    pub const ON_SECONDARY_CONTAINER: &str = "onSecondaryContainer";
    pub const TERTIARY: &str = "tertiary";
    pub const ERROR: &str = "error";
    pub const ON_ERROR: &str = "onError";
    pub const SURFACE: &str = "surface";
    pub const ON_SURFACE: &str = "onSurface";
    pub const ON_SURFACE_VARIANT: &str = "onSurfaceVariant";
    pub const SURFACE_CONTAINER_LOW: &str = "surfaceContainerLow";
    pub const SURFACE_CONTAINER: &str = "surfaceContainer";
    pub const SURFACE_CONTAINER_HIGH: &str = "surfaceContainerHigh";
    pub const SURFACE_CONTAINER_HIGHEST: &str = "surfaceContainerHighest";
    pub const OUTLINE: &str = "outline";
    pub const OUTLINE_VARIANT: &str = "outlineVariant";
    pub const INVERSE_SURFACE: &str = "inverseSurface";
    pub const INVERSE_ON_SURFACE: &str = "inverseOnSurface";
    pub const SCRIM: &str = "scrim";
}

/// DMS's surfaces (docs/SETTINGS.md section 6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The window (`hostSurface`): `surface`.
    Window,
    /// The content pane (`floatingWindowNestedSurface` = `cardSurface`): `surfaceContainer`.
    Pane,
    /// Rows and sidebar rows (`chipSurface`): `surfaceContainerHigh`.
    Row,
    /// Controls on rows (`chipSurfaceNested`): `surfaceContainerHighest`.
    Control,
    /// Selected rows (`selectedContainer`): `secondaryContainer`.
    Selected,
}

impl Surface {
    /// Its Material role.
    pub fn role(self) -> &'static str {
        match self {
            Surface::Window => roles::SURFACE,
            Surface::Pane => roles::SURFACE_CONTAINER,
            Surface::Row => roles::SURFACE_CONTAINER_HIGH,
            Surface::Control => roles::SURFACE_CONTAINER_HIGHEST,
            Surface::Selected => roles::SECONDARY_CONTAINER,
        }
    }
}

/// The window's colours, following the host's theme.
pub struct Theme {
    source: ThemeSource,
    shape: Shape,
}

impl Theme {
    /// On the host's theme.
    pub fn new(source: &ThemeSource) -> Rc<Theme> {
        Rc::new(Theme {
            source: source.clone(),
            shape: Shape::new(),
        })
    }

    /// Material's baseline (tests).
    pub fn baseline(dark: bool) -> Rc<Theme> {
        Theme::new(&ThemeSource::baseline(dark))
    }

    /// The window's corner radius: HyperWM's `decoration:rounding`, which every rounded shape of the window follows
    /// (unknown until the window binds it to the compositor's value: shapes keep their designed radii).
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Dark mode, followed.
    pub fn dark(&self) -> Memo<bool> {
        self.source.dark.clone()
    }

    /// The host's (the shell's) scheme, both modes of every role, followed: what the shell made last, on its own
    /// schedule (it takes an image's colours on a worker thread), so reading it costs nothing.
    pub fn scheme(&self) -> Memo<Rc<RoleTable>> {
        self.source.scheme.clone()
    }

    /// A role's colour now (tracked: inside a binding it follows the theme).
    pub fn pick(&self, role: &str) -> Color {
        let dark = self.source.dark.get();
        self.source.scheme.with(|table| {
            table
                .get(role)
                .map(|[dark_color, light_color]| if dark { *dark_color } else { *light_color })
                .unwrap_or(MISSING_ROLE)
        })
    }

    /// A role's colour, followed.
    pub fn color(self: &Rc<Self>, role: &'static str) -> Memo<Color> {
        let theme = self.clone();
        Memo::new(move || theme.pick(role))
    }

    /// A DMS surface's colour, followed.
    pub fn surface(self: &Rc<Self>, surface: Surface) -> Memo<Color> {
        self.color(surface.role())
    }

    /// A colour with alpha (`Theme.withAlpha`).
    pub fn with_alpha(color: Color, alpha: f32) -> Color {
        Color::new(color.r, color.g, color.b, color.a * alpha)
    }
}

/// A colour as `0xAARRGGBB`.
pub fn argb_of_color(color: Color) -> u32 {
    let channel = |value: f32| u32::from((value.clamp(0.0, 1.0) * 255.0).round() as u8);
    (channel(color.a) << 24) | (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
}

/// `0xAARRGGBB` as a colour.
pub fn color_of_argb_alpha(argb: u32) -> Color {
    Color::from_rgba8(
        (argb >> 16) as u8,
        (argb >> 8) as u8,
        argb as u8,
        (argb >> 24) as u8,
    )
}

/// `#rrggbb` as an opaque colour.
pub fn color_of_hex(hex: &str) -> Option<Color> {
    hypertk_color::utils::string::argb_from_hex(hex)
        .map(|argb| color_of_argb_alpha(0xff00_0000 | argb))
}

/// A blend of two colours (`Theme.blend`: `amount` of `over` on `base`).
pub fn blend(base: Color, over: Color, amount: f32) -> Color {
    let mix = |a: f32, b: f32| a + (b - a) * amount;
    Color::new(
        mix(base.r, over.r),
        mix(base.g, over.g),
        mix(base.b, over.b),
        mix(base.a, over.a),
    )
}

/// DMS's accent slots (`DCommon/Common/Accents.js`: `SLOTS` with their `ANCHOR_HUES`).
pub const ACCENT_SLOTS: [(&str, f64); 8] = [
    ("red", 25.0),
    ("orange", 55.0),
    ("yellow", 90.0),
    ("green", 150.0),
    ("teal", 195.0),
    ("blue", 260.0),
    ("purple", 300.0),
    ("pink", 345.0),
];

/// The accent of each sidebar group, in group order (`Common/SettingsTabs.qml`'s `groupAccents`).
pub const GROUP_ACCENTS: [&str; 8] = [
    "purple", "blue", "green", "orange", "pink", "teal", "yellow", "red",
];

// Accents.js's constants.
const NEUTRAL_CHROMA: f64 = 8.0;
const FILL_TONE_DARK: f64 = 77.0;
const FILL_TONE_LIGHT: f64 = 86.0;
const FILL_CHROMA_MIN: f64 = 16.0;
const FILL_CHROMA_MAX: f64 = 33.0;
const GLYPH_CHROMA_MIN: f64 = 23.0;
const GLYPH_CHROMA_MAX: f64 = 46.0;
const KEY_CHROMA_FILL_SCALE: f64 = 0.8;
const TARGET_RATIO: f64 = 4.5;

/// WCAG's contrast ratio of two opaque `0xAARRGGBB` colours (`Contrast.js`'s `ratio` on sRGB luminance).
pub fn contrast_ratio(a: u32, b: u32) -> f64 {
    let luminance = |argb: u32| {
        let linear = |channel: u32| {
            let value = f64::from((channel & 0xff) as u8) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(argb >> 16) + 0.7152 * linear(argb >> 8) + 0.0722 * linear(argb)
    };
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// The derived accent `(container, onContainer)` of a slot for a key colour (`Accents.derive` without overrides):
/// the slot's anchor hue harmonised towards the key's hue (unless the key is neutral), the fill at tone 77 (dark)
/// or 86 (light) with the key's chroma × 0.8 within 16..33, fitted so that every slot reaches it; the glyph at a
/// tone with 4.5:1 contrast to the fill.
pub fn derive_accent(primary: u32, light: bool, slot: &str) -> (u32, u32) {
    use hypertk_color::hct::Hct;
    let key = Hct::from_int(primary);
    let neutral = key.chroma() < NEUTRAL_CHROMA;
    let fill_tone = if light {
        FILL_TONE_LIGHT
    } else {
        FILL_TONE_DARK
    };
    let hue_of = |anchor: f64| {
        if neutral {
            anchor
        } else {
            harmonize_hue(anchor, key.hue())
        }
    };
    let hues: Vec<f64> = ACCENT_SLOTS
        .iter()
        .map(|(_, anchor)| hue_of(*anchor))
        .collect();
    let chroma = (key.chroma() * KEY_CHROMA_FILL_SCALE).clamp(FILL_CHROMA_MIN, FILL_CHROMA_MAX);
    // `fittedChroma`: what every slot's hue can reach at the fill tone.
    let fill_chroma = hues.iter().fold(chroma, |fitted, hue| {
        fitted.min(Hct::from_int(Hct::from(*hue, chroma, fill_tone).to_int()).chroma())
    });
    let hue = ACCENT_SLOTS
        .iter()
        .position(|(name, _)| *name == slot)
        .map_or(hues[0], |index| hues[index]);
    let fill = Hct::from(hue, fill_chroma, fill_tone).to_int();
    // `readableGlyph`.
    let glyph_chroma = key.chroma().clamp(GLYPH_CHROMA_MIN, GLYPH_CHROMA_MAX);
    let mut tone = hypertk_color::contrast::darker(fill_tone, TARGET_RATIO).max(0.0);
    let mut glyph = Hct::from(hue, glyph_chroma, tone).to_int();
    while tone > 0.0 && contrast_ratio(glyph, fill) < TARGET_RATIO {
        tone = (tone - 1.0).max(0.0);
        glyph = Hct::from(hue, glyph_chroma, tone).to_int();
    }
    (fill, glyph)
}

/// `Hct.harmonize`: `hue` turned towards `key` by half their difference, at most 15°.
fn harmonize_hue(hue: f64, key: f64) -> f64 {
    use hypertk_color::utils::math;
    let rotation = (math::difference_degrees(hue, key) * 0.5).min(15.0);
    math::sanitize_degrees_double(hue + rotation * math::rotation_direction(hue, key))
}

/// The badge colours of a sidebar group (DMS's `SettingsTabs.accentFor`: the group's accent derived from the
/// theme's `primary`, `container` behind the glyph and `onContainer` for it), followed.
pub fn group_accent(theme: &Rc<Theme>, group: usize) -> (Memo<Color>, Memo<Color>) {
    let slot = GROUP_ACCENTS[group % GROUP_ACCENTS.len()];
    let derived = {
        let (primary, dark) = (theme.color(roles::PRIMARY), theme.dark());
        Memo::new(move || derive_accent(argb_of_color(primary.get()), !dark.get(), slot))
    };
    let container = {
        let derived = derived.clone();
        Memo::new(move || color_of_argb_alpha(derived.get().0 | 0xff00_0000))
    };
    let content = Memo::new(move || color_of_argb_alpha(derived.get().1 | 0xff00_0000));
    (container, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dms_surfaces_map_onto_the_material_roles() {
        // docs/SETTINGS.md section 6.3: Common/Theme.qml's defaults.
        assert_eq!(Surface::Window.role(), "surface");
        assert_eq!(Surface::Pane.role(), "surfaceContainer");
        assert_eq!(Surface::Row.role(), "surfaceContainerHigh");
        assert_eq!(Surface::Control.role(), "surfaceContainerHighest");
        assert_eq!(Surface::Selected.role(), "secondaryContainer");
        // The baseline's dark surface (Material 3's baseline scheme: #141218).
        let theme = Theme::baseline(true);
        assert_eq!(
            argb_of_color(theme.pick(Surface::Window.role())),
            0xff14_1218
        );
        assert_eq!(theme.pick("noSuchRole"), MISSING_ROLE);
        let light = Theme::baseline(false);
        assert_eq!(argb_of_color(light.pick("surface")), 0xfffd_f7ff);
    }

    #[test]
    fn group_accents_follow_dms_accents_js() {
        // SettingsTabs.qml's groupAccents.
        assert_eq!(GROUP_ACCENTS[0], "purple");
        assert_eq!(GROUP_ACCENTS[6], "yellow");
        // Material 3's baseline primary (#6750A4, chroma about 49): its fill chroma is clamped to 33 and fitted,
        // the fill sits at tone 77 (dark) or 86 (light), and every glyph keeps 4.5:1 to its fill.
        let primary = 0xff67_50a4;
        let mut fills = Vec::new();
        for (slot, anchor) in ACCENT_SLOTS {
            for light in [false, true] {
                let (fill, glyph) = derive_accent(primary, light, slot);
                let hct = hypertk_color::hct::Hct::from_int(fill);
                let tone = if light { 86.0 } else { 77.0 };
                assert!(
                    (hct.tone() - tone).abs() < 1.0,
                    "{slot}: tone {}",
                    hct.tone()
                );
                assert!(hct.chroma() <= 33.5, "{slot}: chroma {}", hct.chroma());
                assert!(contrast_ratio(glyph, fill) >= 4.5, "{slot}");
                // Harmonised: within 15° of the anchor hue.
                let turn = hypertk_color::utils::math::difference_degrees(hct.hue(), anchor);
                assert!(turn <= 15.5 + 2.0, "{slot}: {turn}°");
                if !light {
                    fills.push(fill);
                }
            }
        }
        // Eight different fills.
        fills.sort_unstable();
        fills.dedup();
        assert_eq!(fills.len(), 8);
        // A neutral key keeps the anchor hues.
        let (fill, _) = derive_accent(0xff80_8080, false, "blue");
        let hue = hypertk_color::hct::Hct::from_int(fill).hue();
        assert!(
            hypertk_color::utils::math::difference_degrees(hue, 260.0) < 2.0,
            "{hue}"
        );
        // WCAG: black on white is 21:1.
        assert!((contrast_ratio(0xff00_0000, 0xffff_ffff) - 21.0).abs() < 0.01);
    }

    #[test]
    fn colours_convert_between_argb_and_hex() {
        assert_eq!(argb_of_color(color_of_argb_alpha(0x80ff_3366)), 0x80ff_3366);
        assert_eq!(
            color_of_hex("#3584e4").map(argb_of_color),
            Some(0xff35_84e4)
        );
        assert_eq!(color_of_hex("nope"), None);
        let mid = blend(
            Color::new(0.0, 0.0, 0.0, 1.0),
            Color::new(1.0, 1.0, 1.0, 1.0),
            0.2,
        );
        assert!((mid.r - 0.2).abs() < 1e-6);
    }
}
