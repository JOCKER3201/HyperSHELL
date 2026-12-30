// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/WallpaperColorsTab.qml and quickshell/Modules/Settings/TypographyMotionTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Appearance on this system (docs/SETTINGS.md section 5.1), one page `appearance` with the sections
// Style, Wallpaper and Windows and a link to the subpage `appearance/themes`: the shell's own style keys
// (`dark-mode`, `seed-color`, `color-scheme`), which the shell's bridge gives GNOME's interface keys (so that GTK 4
// and libadwaita applications follow through the settings portal), GNOME's font, icon, cursor and theme keys (keys of
// `hyper-shell.lua` now), and the lists of installed themes read from the XDG directories. DMS's matugen and its own typography settings are not
// ported; its page layout and widgets are (through the core's controls). The colour source (`theme-source`) is
// Android's choice of wallpaper colours or basic colours: from the wallpaper, the shell takes the colours from
// `theme-wallpaper`, the image it keeps while the still wallpaper is shown (the video wallpaper leaves it as it was);
// picking an accent colour also picks the accent as the source. The `wallpaper` key (which the bridge gives GNOME's
// background keys) is chosen in the Wallpaper section; this file keeps the mappings the bridge writes GNOME's keys
// with.
//
// Owner: settings-system.

pub mod font_preview;
mod gap_row;
pub mod preview;
pub mod themes;
pub mod wallpaper;
pub mod windows;

use hypertk::core::geom::Color;
use hypertk::dconf::Variant;
use hypertk_color::hct::Hct;
use hypertk_color::utils::math::difference_degrees;
use hypertk_color::utils::string::argb_from_hex;

use std::rc::Rc;

use crate::controls::{ChoiceOption, ControlKind, Swatch};
use crate::data::{BoundValue, KeyInfo, KeyRef, KeyValue, StoreError, ValueSource};
use crate::page::{Condition, PageContext, PageSpec, RowSpec, SectionSpec};

/// The ids of the keys of the three pages.
pub const DARK_MODE_KEY: &str = "/org/hyperde/shell/dark-mode";
pub const SEED_COLOR_KEY: &str = "/org/hyperde/shell/seed-color";
pub const PALETTE_KEY: &str = "/org/hyperde/shell/color-scheme";
pub const WALLPAPER_KEY: &str = "/org/hyperde/shell/wallpaper";
/// Where the shell's colours come from: `wallpaper` or `accent` (docs/SETTINGS.md section 5.1).
pub const THEME_SOURCE_KEY: &str = "/org/hyperde/shell/theme-source";
/// The image the shell's colours were last taken from; the shell keeps it (Lua only).
pub const THEME_WALLPAPER_KEY: &str = "/org/hyperde/shell/theme-wallpaper";
pub const COLOR_SCHEME_MIRROR_KEY: &str = "/org/gnome/desktop/interface/color-scheme";
pub const ACCENT_MIRROR_KEY: &str = "/org/gnome/desktop/interface/accent-color";
pub const FONT_NAME_KEY: &str = "/org/gnome/desktop/interface/font-name";
pub const DOCUMENT_FONT_KEY: &str = "/org/gnome/desktop/interface/document-font-name";
pub const MONOSPACE_FONT_KEY: &str = "/org/gnome/desktop/interface/monospace-font-name";
pub const FONT_RENDERING_KEY: &str = "/org/gnome/desktop/interface/font-rendering";
pub const ANTIALIASING_KEY: &str = "/org/gnome/desktop/interface/font-antialiasing";
pub const HINTING_KEY: &str = "/org/gnome/desktop/interface/font-hinting";
pub const RGBA_ORDER_KEY: &str = "/org/gnome/desktop/interface/font-rgba-order";
pub const ICON_THEME_KEY: &str = "/org/gnome/desktop/interface/icon-theme";
pub const CURSOR_THEME_KEY: &str = "/org/gnome/desktop/interface/cursor-theme";
pub const GTK_THEME_KEY: &str = "/org/gnome/desktop/interface/gtk-theme";
pub const CURSOR_SIZE_KEY: &str = "/org/gnome/desktop/interface/cursor-size";
/// GNOME's background keys the bridge writes from the wallpaper (docs/SETTINGS.md section 5.1): the image as a URI for
/// the light and the dark look, and how it fits the screen.
pub const BACKGROUND_URI_KEY: &str = "/org/gnome/desktop/background/picture-uri";
pub const BACKGROUND_URI_DARK_KEY: &str = "/org/gnome/desktop/background/picture-uri-dark";
pub const BACKGROUND_OPTIONS_KEY: &str = "/org/gnome/desktop/background/picture-options";

/// GNOME's nine accent colours: `(nick, label, #rrggbb)` (docs/SETTINGS.md section 5.1).
pub const ACCENTS: [(&str, &str, &str); 9] = [
    ("blue", "Blue", "#3584e4"),
    ("teal", "Teal", "#2190a4"),
    ("green", "Green", "#3a944a"),
    ("yellow", "Yellow", "#c88800"),
    ("orange", "Orange", "#ed5b00"),
    ("red", "Red", "#e62d42"),
    ("pink", "Pink", "#d56199"),
    ("purple", "Purple", "#9141ac"),
    ("slate", "Slate", "#6f8396"),
];

/// A colour with less chroma than this has no hue worth comparing: it is the slate accent.
pub const ACHROMATIC_CHROMA: f64 = 4.0;

/// The page of the category and its subpage.
pub const PAGE_ID: &str = "appearance";
/// The subpage with the themes, the cursor and the fonts.
pub const THEMES_ID: &str = "appearance/themes";

/// The pages of this file: `appearance` and its subpage `appearance/themes`.
pub fn pages() -> Vec<PageSpec> {
    vec![page(), themes_page()]
}

// ---------------------------------------------------------------------------------------------------------------------
// Style

/// GNOME's accent whose hue is nearest to the colour's, by distance of HCT hues; a colour with almost no chroma is
/// slate.
pub fn nearest_accent(hex: &str) -> &'static str {
    let Some(argb) = argb_from_hex(hex) else {
        return "blue";
    };
    let colour = Hct::from_int(argb);
    if colour.chroma() < ACHROMATIC_CHROMA {
        return "slate";
    }
    ACCENTS
        .iter()
        .filter_map(|(nick, _, accent)| {
            let accent = Hct::from_int(argb_from_hex(accent)?);
            Some((*nick, difference_degrees(colour.hue(), accent.hue())))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or("blue", |(nick, _)| nick)
}

/// GNOME's colour scheme of the shell's style (what the bridge writes): dark → `prefer-dark`, light → `default`.
pub fn color_scheme_of(dark: &Variant) -> Option<Variant> {
    Some(Variant::String(
        if dark.as_bool()? {
            "prefer-dark"
        } else {
            "default"
        }
        .to_owned(),
    ))
}

/// GNOME's accent of the shell's seed colour (what the bridge writes): the nearest named accent.
pub fn accent_of(seed: &Variant) -> Option<Variant> {
    Some(Variant::String(nearest_accent(seed.as_str()?).to_owned()))
}

/// What the accent row also writes: picking an accent colour makes it the colour source.
pub(crate) fn accent_source_of(seed: &Variant) -> Option<Variant> {
    seed.as_str()?;
    Some(Variant::String("accent".to_owned()))
}

/// The accent row's value: the seed colour; a pick also makes the accent the colour source (written after the seed,
/// only when it changes).
struct AccentSource {
    seed: KeyValue,
    source: Option<KeyValue>,
}

impl AccentSource {
    /// Makes the accent the colour source after a pick.
    fn pick(&self, seed: &Variant) {
        let (Some(source), Some(wanted)) = (&self.source, accent_source_of(seed)) else {
            return;
        };
        if source.value().get_untracked() == wanted {
            return;
        }
        if let Err(error) = source.set(wanted) {
            log::debug!("settings: the colour source after an accent pick: {error}");
        }
    }
}

impl ValueSource for AccentSource {
    fn info(&self) -> &KeyInfo {
        self.seed.info()
    }

    fn value(&self) -> hypertk::Memo<Variant> {
        self.seed.value()
    }

    fn is_set(&self) -> hypertk::Memo<bool> {
        self.seed.is_set()
    }

    fn writable(&self) -> hypertk::Memo<bool> {
        ValueSource::writable(&self.seed)
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        self.seed.set(value.clone())?;
        self.pick(&value);
        Ok(())
    }

    fn reset(&self) -> Result<(), StoreError> {
        self.seed.reset()?;
        self.pick(&self.seed.value().get_untracked());
        Ok(())
    }

    fn lock_reason(&self) -> hypertk::Memo<Option<String>> {
        self.seed.lock_reason()
    }

    fn badge(&self) -> hypertk::Memo<Option<String>> {
        self.seed.badge()
    }
}

/// The source of the accent row ([`AccentSource`]).
fn accent_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let seed = context.store.value(&KeyRef::new(SEED_COLOR_KEY))?;
    let source = context.store.value(&KeyRef::new(THEME_SOURCE_KEY));
    Some(BoundValue::new(Rc::new(AccentSource { seed, source })))
}

/// The colour source's choices: (nick, label).
pub const THEME_SOURCE_LABELS: [(&str, &str); 2] = [
    ("wallpaper", "From the wallpaper"),
    ("accent", "Accent colour"),
];

/// A file path as the `file://` URI GNOME stores wallpapers as (GIO's `g_filename_to_uri`: the characters of a path that a
/// URI allows stay, every other byte is `%XX`); `""` for no path.
pub fn file_uri(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// GNOME's `picture-uri` and `picture-uri-dark` of the shell's wallpaper (what the bridge writes): the chosen image (one
/// image for both looks), or nothing for the default wallpaper.
pub fn background_uri_of(path: &Variant) -> Option<Variant> {
    Some(Variant::String(file_uri(path.as_str()?)))
}

/// GNOME's `picture-options` of the shell's wallpaper (what the bridge writes): the shell draws the image to fill the
/// screen, which GNOME calls `zoom`; without an image GNOME draws no picture (`none`) and shows its colour.
pub fn background_options_of(path: &Variant) -> Option<Variant> {
    Some(Variant::String(
        if path.as_str()?.is_empty() {
            "none"
        } else {
            "zoom"
        }
        .to_owned(),
    ))
}

fn accent_swatches() -> Vec<Swatch> {
    ACCENTS
        .iter()
        .filter_map(|(_, label, hex)| {
            let argb = argb_from_hex(hex)?;
            Some(Swatch {
                value: Variant::String((*hex).to_owned()),
                label: (*label).to_owned(),
                color: Color::from_rgba8((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, 255),
            })
        })
        .collect()
}

/// The palette types' labels (matugen's scheme types as the shell names them).
pub const PALETTE_LABELS: [(&str, &str); 9] = [
    ("scheme-monochrome", "Monochrome"),
    ("scheme-neutral", "Neutral"),
    ("scheme-tonal-spot", "Tonal spot"),
    ("scheme-vibrant", "Vibrant"),
    ("scheme-expressive", "Expressive"),
    ("scheme-fidelity", "Fidelity"),
    ("scheme-content", "Content"),
    ("scheme-rainbow", "Rainbow"),
    ("scheme-fruit-salad", "Fruit salad"),
];

/// The id of the row with the two previews under the style row.
pub const PREVIEWS_ID: &str = "appearance/previews";

/// The row of the Themes section that opens the subpage.
pub const THEMES_LINK_ID: &str = "appearance/themes-link";

/// The style row: DMS's button group (Light, Dark) over the shell's `dark-mode` key, written with its mirror to GNOME's
/// `color-scheme` so that GTK 4 and libadwaita applications follow through the settings portal.
pub(crate) fn style_row() -> RowSpec {
    RowSpec::key(DARK_MODE_KEY, "Style")
        .summary("Light or dark colours for the shell and for applications that follow the system.")
        .icon("contrast")
        .control(ControlKind::ButtonGroup {
            options: vec![
                ChoiceOption {
                    value: Variant::Boolean(false),
                    label: "Light".to_owned(),
                },
                ChoiceOption {
                    value: Variant::Boolean(true),
                    label: "Dark".to_owned(),
                },
            ],
        })
        .keywords(&["night mode", "dark theme", "light theme", "color-scheme"])
}

/// The page `appearance`: the Style, Wallpaper and Windows sections and the link to the themes.
fn page() -> PageSpec {
    PageSpec::new(PAGE_ID, "appearance", "Appearance", "palette")
        .hint("Style, wallpaper, windows, themes")
        .keywords(&[
            "theme",
            "dark mode",
            "light mode",
            "dark",
            "light",
            "color scheme",
            "accent",
            "colour",
            "color",
            "background",
            "material you",
            "palette",
            "colour source",
            "wallpaper colours",
        ])
        .section(SectionSpec::new(
            "Style",
            vec![
                style_row(),
                RowSpec::custom(
                    PREVIEWS_ID,
                    "Preview",
                    &[],
                    preview::build_previews,
                )
                .summary("How the shell looks in each mode with the colours it has now."),
                RowSpec::key(THEME_SOURCE_KEY, "Colour source")
                    .summary("The still wallpaper's image or the accent colour; with a video wallpaper or no image the colours stay as they were or follow the accent.")
                    .icon("format_color_fill")
                    .control(ControlKind::button_group(&THEME_SOURCE_LABELS))
                    .keywords(&[
                        "theme source",
                        "wallpaper colours",
                        "wallpaper colors",
                        "basic colours",
                        "material you",
                        "dynamic colour",
                    ]),
                RowSpec::source(SEED_COLOR_KEY, "Accent colour", accent_source)
                    .summary("Colours the shell when it is the colour source, and, as the nearest of GNOME's accents, applications that follow the system. Picking one makes it the colour source.")
                    .icon("colorize")
                    .control(ControlKind::Swatches {
                        swatches: accent_swatches(),
                        custom: true,
                    })
                    .also_places(&[SEED_COLOR_KEY])
                    .keywords(&["accent-color", "seed", "highlight colour"]),
                RowSpec::key(PALETTE_KEY, "Palette style")
                    .summary("How the shell's colours are made from the wallpaper image or the accent colour.")
                    .icon("auto_awesome")
                    .labels(&PALETTE_LABELS)
                    .keywords(&["scheme", "tonal spot", "vibrant", "monochrome", "material"]),
            ],
        ))
        .section(wallpaper::section())
        .section(windows::section())
        .section(SectionSpec::new(
            "Themes",
            vec![
                RowSpec::link(
                    THEMES_LINK_ID,
                    "Themes, cursor and fonts",
                    THEMES_ID,
                )
                .summary("The GTK theme, the icon theme, the cursor theme and its size, and the fonts.")
                .icon("category")
                .keywords(&["icons", "cursor", "fonts", "gtk theme", "typeface"]),
            ],
        ))
}

// ---------------------------------------------------------------------------------------------------------------------
// Themes

/// The subpage `appearance/themes`: the GTK, icon and cursor themes, the cursor size and the fonts.
fn themes_page() -> PageSpec {
    PageSpec::new(
        THEMES_ID,
        "appearance",
        "Themes, cursor and fonts",
        "category",
    )
    .hint("GTK theme, icons, cursor, fonts")
    .keywords(&[
        "icon theme",
        "icons",
        "cursor theme",
        "mouse pointer",
        "pointer",
        "cursor size",
        "gtk theme",
        "gtk 3",
        "theme",
        "xcursor",
        "font",
        "typeface",
        "text",
        "antialiasing",
        "hinting",
        "subpixel",
        "rendering",
    ])
    .section(SectionSpec::new(
        "Themes",
        vec![
            RowSpec::custom(
                GTK_THEME_KEY,
                "GTK 3 theme",
                &[GTK_THEME_KEY],
                themes::build_gtk_theme,
            )
            .summary("The look of applications written with GTK 3.")
            .icon("web_asset"),
            RowSpec::custom(
                ICON_THEME_KEY,
                "Icon theme",
                &[ICON_THEME_KEY],
                themes::build_icon_theme,
            )
            .summary("Icons of applications and of the shell.")
            .icon("interests"),
        ],
    ))
    .section(SectionSpec::new(
        "Cursor",
        vec![
            RowSpec::custom(
                CURSOR_THEME_KEY,
                "Cursor theme",
                &[CURSOR_THEME_KEY],
                themes::build_cursor_theme,
            )
            .summary("The pointer of the compositor and of applications.")
            .icon("arrow_selector_tool"),
            RowSpec::key(CURSOR_SIZE_KEY, "Cursor size")
                .summary("The size of the pointer, in pixels.")
                .icon("arrow_selector_tool")
                .control(cursor_size_choices()),
        ],
    ))
    .section(SectionSpec::new(
        "Fonts",
        vec![
            RowSpec::custom(
                font_preview::FONT_PREVIEW_ID,
                "Preview",
                &[],
                font_preview::build_font_preview,
            )
            .icon("text_fields"),
            RowSpec::key(FONT_NAME_KEY, "Interface text")
                .summary("Menus, buttons and window titles of GTK applications.")
                .icon("title")
                .control(ControlKind::Font),
            RowSpec::key(DOCUMENT_FONT_KEY, "Document text")
                .summary("Applications that show documents, such as document viewers.")
                .icon("article")
                .control(ControlKind::Font),
            RowSpec::key(MONOSPACE_FONT_KEY, "Monospace text")
                .summary("Terminals and code editors.")
                .icon("code")
                .control(ControlKind::Font),
        ],
    ))
    .section(font_rendering_section())
}

/// The cursor sizes offered (pixels).
pub const CURSOR_SIZES: [i64; 5] = [24, 32, 48, 64, 96];

/// The cursor-size choices.
fn cursor_size_choices() -> ControlKind {
    ControlKind::ButtonGroup {
        options: CURSOR_SIZES
            .iter()
            .map(|size| ChoiceOption {
                value: Variant::Int32(*size as i32),
                label: size.to_string(),
            })
            .collect(),
    }
}

/// How the fonts are drawn: automatic, or the antialiasing, hinting and subpixel order of the user's choice.
fn font_rendering_section() -> SectionSpec {
    let manual = Condition::Equals(KeyRef::new(FONT_RENDERING_KEY), "manual");
    SectionSpec::new(
        "Font rendering",
        vec![
            RowSpec::key(FONT_RENDERING_KEY, "Font rendering")
                .summary("Automatic lets each toolkit choose; the three settings below apply with Manual.")
                .icon("tune")
                .control(ControlKind::button_group(&[
                    ("automatic", "Automatic"),
                    ("manual", "Manual"),
                ])),
            RowSpec::key(ANTIALIASING_KEY, "Antialiasing")
                .icon("blur_on")
                .control(ControlKind::dropdown(&[
                    ("none", "None"),
                    ("grayscale", "Grayscale"),
                    ("rgba", "Subpixel"),
                ]))
                .enabled_when(manual.clone()),
            RowSpec::key(HINTING_KEY, "Hinting")
                .icon("grid_on")
                .control(ControlKind::dropdown(&[
                    ("none", "None"),
                    ("slight", "Slight"),
                    ("medium", "Medium"),
                    ("full", "Full"),
                ]))
                .enabled_when(manual.clone()),
            RowSpec::key(RGBA_ORDER_KEY, "Subpixel order")
                .summary("The order of the red, green and blue parts of a pixel on your screen.")
                .icon("looks")
                .control(ControlKind::dropdown(&[
                    ("rgb", "RGB"),
                    ("bgr", "BGR"),
                    ("vrgb", "VRGB"),
                    ("vbgr", "VBGR"),
                ]))
                .enabled_when(Condition::All(vec![
                    manual,
                    Condition::Equals(KeyRef::new(ANTIALIASING_KEY), "rgba"),
                ])),
        ],
    )
    .footer("GTK applications read these settings; the shell's own text is not affected.")
}

#[cfg(test)]
mod tests;
