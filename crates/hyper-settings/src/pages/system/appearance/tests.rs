// hyper-shell, no QML counterpart: the Appearance page's tests (docs/SETTINGS.md section 5.1, test codes K, M and L):
// the accent mapping against GNOME's list of accents, the mirrors' values against the keys they write, the rows'
// bindings, the Windows and Wallpaper sections, and the theme lists found in fixture directories.
//
// Owner: settings-system.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use hypertk_color::utils::string::argb_from_hex;

use super::themes::{Kind, Theme, choices, installed};
use super::*;
use crate::controls::ControlKind;
use crate::page::RowKind;
use crate::pages::system::support::gnome_model;
use crate::services::{ServiceConfig, Services};
use crate::testing::tmp_dir;

fn all_pages() -> Vec<PageSpec> {
    pages()
}

#[test]
fn the_page_and_its_subpage_come_in_the_contracts_order() {
    let ids: Vec<&str> = all_pages().iter().map(|page| page.id).collect();
    assert_eq!(ids, ["appearance", "appearance/themes"]);
    assert!(all_pages().iter().all(|page| page.category == "appearance"));
    // The page has the four sections of the contract; the fourth only leads to the subpage.
    let titles: Vec<Option<&str>> = page()
        .sections
        .iter()
        .map(|section| section.title)
        .collect();
    assert_eq!(
        titles,
        [
            Some("Style"),
            Some("Wallpaper"),
            Some("Windows"),
            Some("Themes")
        ]
    );
    let link = page().row(THEMES_LINK_ID).expect("the link").clone();
    assert!(matches!(link.kind, RowKind::Link(THEMES_ID)));
    assert!(link.placed_keys().is_empty());
}

#[test]
fn the_nine_accents_are_gnomes_in_gnomes_order() {
    // GNOME's `GDesktopAccentColor` nicks (gsettings-desktop-schemas' enumeration, in its order).
    let nicks: Vec<String> = [
        "blue", "teal", "green", "yellow", "orange", "red", "pink", "purple", "slate",
    ]
    .map(str::to_owned)
    .to_vec();
    let ours: Vec<String> = ACCENTS
        .iter()
        .map(|(nick, _, _)| (*nick).to_owned())
        .collect();
    assert_eq!(ours, nicks);
}

#[test]
fn each_accent_maps_to_itself_and_primaries_to_their_neighbours() {
    for (nick, _, hex) in ACCENTS {
        assert_eq!(nearest_accent(hex), nick, "{hex}");
    }
    // Hue 27 (sRGB red), hue 142 (sRGB green), hue 282 (sRGB blue) in HCT.
    assert_eq!(nearest_accent("#ff0000"), "red");
    assert_eq!(nearest_accent("#00ff00"), "green");
    assert_eq!(nearest_accent("#0000ff"), "blue");
    // No chroma, no hue: slate. A broken value: the default accent.
    assert_eq!(nearest_accent("#808080"), "slate");
    assert_eq!(nearest_accent("not a colour"), "blue");
}

#[test]
fn the_style_mirror_writes_gnomes_color_scheme() {
    assert_eq!(
        color_scheme_of(&Variant::Boolean(true)),
        Some(Variant::String("prefer-dark".to_owned()))
    );
    assert_eq!(
        color_scheme_of(&Variant::Boolean(false)),
        Some(Variant::String("default".to_owned()))
    );
    assert_eq!(color_scheme_of(&Variant::String("x".to_owned())), None);
    assert_eq!(
        accent_of(&Variant::String("#2190a4".to_owned())),
        Some(Variant::String("teal".to_owned()))
    );
    assert_eq!(accent_of(&Variant::Boolean(true)), None);
}

fn row<'a>(page: &'a PageSpec, id: &str) -> &'a RowSpec {
    page.row(id)
        .unwrap_or_else(|| panic!("{} has no row {id}", page.id))
}

#[test]
fn the_style_section_has_the_contracts_rows_and_mirrors() {
    let page = page();
    // The style row is DMS's button group over the key with the mirror to GNOME's colour scheme; the previews under
    // it are a row of their own that places no key.
    let style = row(&page, DARK_MODE_KEY);
    assert!(matches!(style.kind, RowKind::Value));
    match &style.control {
        crate::page::ControlSpec::Kind(ControlKind::ButtonGroup { options }) => {
            let shown: Vec<(&Variant, &str)> = options
                .iter()
                .map(|option| (&option.value, option.label.as_str()))
                .collect();
            assert_eq!(
                shown,
                [
                    (&Variant::Boolean(false), "Light"),
                    (&Variant::Boolean(true), "Dark")
                ]
            );
        }
        other => panic!("{other:?}"),
    }
    let previews = row(&page, PREVIEWS_ID);
    assert!(matches!(previews.kind, RowKind::Custom(_)));
    assert!(previews.placed_keys().is_empty());
    let placed: Vec<String> = style
        .placed_keys()
        .iter()
        .map(|key| key.path().to_owned())
        .collect();
    // GNOME's colour scheme follows through the shell's bridge, not the row.
    assert_eq!(placed, [DARK_MODE_KEY]);
    assert_eq!(
        color_scheme_of(&Variant::Boolean(true)),
        Some(Variant::String("prefer-dark".to_owned()))
    );
    let accent = row(&page, SEED_COLOR_KEY);
    // Picking an accent also makes it the colour source, a key the colour source row places (not this row).
    assert_eq!(
        accent_source_of(&Variant::String("#3584e4".to_owned())),
        Some(Variant::String("accent".to_owned()))
    );
    assert_eq!(accent_source_of(&Variant::Boolean(true)), None);
    let accent_keys: Vec<String> = accent
        .placed_keys()
        .iter()
        .map(|key| key.path().to_owned())
        .collect();
    assert_eq!(accent_keys, [SEED_COLOR_KEY]);
    // The accent row is never disabled, whatever the wallpaper (Android's basic colours stay choosable).
    assert_eq!(accent.enabled_when, None);
    assert_eq!(accent.visible_when, None);
    // The colour source: From the wallpaper or Accent colour, over the key, above the accent row.
    let source = row(&page, THEME_SOURCE_KEY);
    assert!(matches!(source.kind, RowKind::Value));
    assert_eq!(source.enabled_when, None);
    match &source.control {
        crate::page::ControlSpec::Kind(ControlKind::ButtonGroup { options }) => {
            let shown: Vec<(&Variant, &str)> = options
                .iter()
                .map(|option| (&option.value, option.label.as_str()))
                .collect();
            assert_eq!(
                shown,
                [
                    (
                        &Variant::String("wallpaper".to_owned()),
                        "From the wallpaper"
                    ),
                    (&Variant::String("accent".to_owned()), "Accent colour")
                ]
            );
        }
        other => panic!("{other:?}"),
    }
    let style_rows: Vec<&str> = page.sections[0]
        .rows
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(
        style_rows,
        [
            DARK_MODE_KEY,
            PREVIEWS_ID,
            THEME_SOURCE_KEY,
            SEED_COLOR_KEY,
            PALETTE_KEY
        ]
    );
    // The page explains nothing in rows of their own: the colour source's summary is the one short sentence.
    assert!(page.rows().all(|row| !matches!(row.kind, RowKind::Note(_))));
    match &accent.control {
        crate::page::ControlSpec::Kind(ControlKind::Swatches { swatches, custom }) => {
            assert!(*custom);
            let hexes: Vec<String> = swatches
                .iter()
                .map(|swatch| swatch.value.as_str().unwrap().to_owned())
                .collect();
            assert_eq!(
                hexes,
                [
                    "#3584e4", "#2190a4", "#3a944a", "#c88800", "#ed5b00", "#e62d42", "#d56199",
                    "#9141ac", "#6f8396"
                ]
            );
            assert_eq!(swatches[0].label, "Blue");
            assert!((swatches[0].color.r - 0x35 as f32 / 255.0).abs() < 1e-3);
        }
        other => panic!("{other:?}"),
    }
    let palette = row(&page, PALETTE_KEY);
    assert_eq!(palette.labels.len(), 9);
    assert!(
        palette
            .labels
            .contains(&("scheme-tonal-spot", "Tonal spot"))
    );
    // The wallpaper image is chosen in the Wallpaper section of this page, once.
    assert!(page.row(WALLPAPER_KEY).is_some());
}

#[test]
fn the_font_rows_have_the_contracts_controls_and_conditions() {
    let page = themes_page();
    for key in [FONT_NAME_KEY, DOCUMENT_FONT_KEY, MONOSPACE_FONT_KEY] {
        assert_eq!(
            row(&page, key).control,
            crate::page::ControlSpec::Kind(ControlKind::Font),
            "{key}"
        );
    }
    let manual = Condition::Equals(KeyRef::new(FONT_RENDERING_KEY), "manual");
    assert_eq!(
        row(&page, ANTIALIASING_KEY).enabled_when,
        Some(manual.clone())
    );
    assert_eq!(row(&page, HINTING_KEY).enabled_when, Some(manual.clone()));
    // The subpixel order matters with subpixel antialiasing only (and manual rendering).
    assert_eq!(
        row(&page, RGBA_ORDER_KEY).enabled_when,
        Some(Condition::All(vec![
            manual,
            Condition::Equals(KeyRef::new(ANTIALIASING_KEY), "rgba")
        ]))
    );
    match &row(&page, RGBA_ORDER_KEY).control {
        crate::page::ControlSpec::Kind(ControlKind::Dropdown { options }) => {
            let labels: Vec<&str> = options.iter().map(|option| option.label.as_str()).collect();
            assert_eq!(labels, ["RGB", "BGR", "VRGB", "VBGR"]);
        }
        other => panic!("{other:?}"),
    }
    match &row(&page, ANTIALIASING_KEY).control {
        crate::page::ControlSpec::Kind(ControlKind::Dropdown { options }) => {
            let labels: Vec<&str> = options.iter().map(|option| option.label.as_str()).collect();
            assert_eq!(labels, ["None", "Grayscale", "Subpixel"]);
            assert_eq!(options[2].value, Variant::String("rgba".to_owned()));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn no_key_is_placed_twice_and_every_key_exists_with_the_right_type() {
    let all = all_pages();
    let mut seen = HashSet::new();
    for page in &all {
        for key in page.placed_keys() {
            assert!(
                seen.insert(key.path().to_owned()),
                "{} is placed twice",
                key.path()
            );
        }
    }
    // 4 shell keys (with the colour source) + the 4 wallpaper keys and "Draw the wallpaper" + the Windows section's
    // 4 HyperWM keys and the frame size + 3 fonts + font rendering, antialiasing, hinting, subpixel order + 3 themes
    // + the cursor size. GNOME's colour scheme, accent and background keys are written by the shell's bridge; the
    // theme's image is the shell's own state.
    assert_eq!(seen.len(), 4 + 5 + 5 + 3 + 4 + 3 + 1);
    assert!(seen.contains(WALLPAPER_KEY));
    assert!(!seen.contains(THEME_WALLPAPER_KEY));
    let model = gnome_model();
    let types: &[(&str, &str)] = &[
        (DARK_MODE_KEY, "b"),
        (SEED_COLOR_KEY, "s"),
        (PALETTE_KEY, "s"),
        (WALLPAPER_KEY, "s"),
        (THEME_SOURCE_KEY, "s"),
        (THEME_WALLPAPER_KEY, "s"),
        (FONT_NAME_KEY, "s"),
        (DOCUMENT_FONT_KEY, "s"),
        (MONOSPACE_FONT_KEY, "s"),
        (FONT_RENDERING_KEY, "s"),
        (ANTIALIASING_KEY, "s"),
        (HINTING_KEY, "s"),
        (RGBA_ORDER_KEY, "s"),
        (ICON_THEME_KEY, "s"),
        (CURSOR_THEME_KEY, "s"),
        (CURSOR_SIZE_KEY, "i"),
        (GTK_THEME_KEY, "s"),
    ];
    for (path, value_type) in types {
        let info = model
            .key(&KeyRef::new(path))
            .unwrap_or_else(|| panic!("{path} is not in the model"));
        assert_eq!(info.value_type.as_str(), *value_type, "{path}");
    }
    // The values the bridge writes are values GNOME's keys take.
    for dark in [true, false] {
        let value = color_scheme_of(&Variant::Boolean(dark)).unwrap();
        assert!(
            ["default", "prefer-dark", "prefer-light"].contains(&value.as_str().unwrap()),
            "{value:?}"
        );
    }
    let nicks: Vec<&str> = ACCENTS.iter().map(|(nick, _, _)| *nick).collect();
    for (_, _, hex) in ACCENTS {
        let value = accent_of(&Variant::String(hex.to_owned())).unwrap();
        assert!(nicks.contains(&value.as_str().unwrap()), "{value:?}");
    }
    for chosen in ["/pictures/a b.png", ""] {
        let uri = background_uri_of(&Variant::String(chosen.to_owned())).unwrap();
        assert!(uri.as_str().unwrap().is_empty() || uri.as_str().unwrap().starts_with("file://"));
        let options = background_options_of(&Variant::String(chosen.to_owned())).unwrap();
        assert!(["zoom", "none"].contains(&options.as_str().unwrap()));
    }
    // Every nick the dropdowns offer is a nick of its key.
    for (path, nicks) in [
        (ANTIALIASING_KEY, vec!["none", "grayscale", "rgba"]),
        (HINTING_KEY, vec!["none", "slight", "medium", "full"]),
        (RGBA_ORDER_KEY, vec!["rgb", "bgr", "vrgb", "vbgr"]),
        (FONT_RENDERING_KEY, vec!["automatic", "manual"]),
    ] {
        let info = model.key(&KeyRef::new(path)).unwrap();
        for nick in nicks {
            assert!(
                info.choices.iter().any(|choice| choice == nick),
                "{path}: {nick}"
            );
        }
    }
    // The colour source's choices are the key's nicks, and the accent row writes one of them.
    let source = model.key(&KeyRef::new(THEME_SOURCE_KEY)).unwrap();
    let nicks: Vec<&str> = THEME_SOURCE_LABELS.iter().map(|(nick, _)| *nick).collect();
    assert_eq!(source.choices, nicks);
    source
        .validate(&accent_source_of(&Variant::String("#3584e4".to_owned())).unwrap())
        .unwrap();
    let palette = model.key(&KeyRef::new(PALETTE_KEY)).unwrap();
    for (nick, _) in PALETTE_LABELS {
        assert!(
            palette.choices.iter().any(|choice| choice == nick),
            "{nick}"
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The themes found in directories

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn fixture(name: &str) -> (Rc<Services>, std::path::PathBuf, std::path::PathBuf) {
    let dir = tmp_dir(name);
    let config = ServiceConfig::headless(&dir);
    let user = config.data_home.clone().unwrap();
    let system = config.data_dirs[0].clone();
    (Services::new(config, None), user, system)
}

fn ids(themes: &[Theme]) -> Vec<&str> {
    themes.iter().map(|theme| theme.id.as_str()).collect()
}

#[test]
fn icon_themes_have_an_index_with_directories_and_are_not_hidden() {
    let (services, user, system) = fixture("themes-icons");
    write(
        &system.join("icons/beta/index.theme"),
        "[Icon Theme]\nName=Beta Icons\nDirectories=16x16/apps\n",
    );
    write(
        &system.join("icons/alpha/index.theme"),
        "[Icon Theme]\nName=alpha lowercase\nDirectories=scalable/apps\n",
    );
    // The fallback theme, a hidden one, one without directories and a directory without an index are not choices.
    write(
        &system.join("icons/hicolor/index.theme"),
        "[Icon Theme]\nName=Hicolor\nDirectories=16x16/apps\n",
    );
    write(
        &system.join("icons/secret/index.theme"),
        "[Icon Theme]\nName=Secret\nHidden=true\nDirectories=16x16/apps\n",
    );
    write(
        &system.join("icons/cursors-only/index.theme"),
        "[Icon Theme]\nName=Cursors only\n",
    );
    fs::create_dir_all(system.join("icons/empty")).unwrap();
    // The user's directory comes first: its `beta` hides the system's.
    write(
        &user.join("icons/beta/index.theme"),
        "[Icon Theme]\nName=Beta of the user\nDirectories=16x16/apps\n",
    );
    let themes = installed(&services, Kind::Icons);
    assert_eq!(ids(&themes), ["alpha", "beta"]);
    assert_eq!(themes[0].name, "alpha lowercase");
    assert_eq!(themes[1].name, "Beta of the user");
}

#[test]
fn cursor_themes_are_directories_with_cursors_and_gtk_themes_with_gtk_3() {
    let (services, user, system) = fixture("themes-cursors");
    fs::create_dir_all(system.join("icons/pointer-a/cursors")).unwrap();
    write(
        &system.join("icons/pointer-b/index.theme"),
        "[Icon Theme]\nName=Pointer B\n",
    );
    fs::create_dir_all(system.join("icons/pointer-b/cursors")).unwrap();
    // An icon theme without cursors is not a cursor theme.
    write(
        &system.join("icons/just-icons/index.theme"),
        "[Icon Theme]\nName=Just icons\nDirectories=16x16/apps\n",
    );
    // By name, not by directory: "Pointer B" (its index.theme's name) sorts before "pointer-a" (no index: its id).
    let cursors = installed(&services, Kind::Cursors);
    assert_eq!(ids(&cursors), ["pointer-b", "pointer-a"]);
    assert_eq!(cursors[0].name, "Pointer B");
    assert_eq!(cursors[1].name, "pointer-a");
    fs::create_dir_all(system.join("themes/Fancy/gtk-3.0")).unwrap();
    fs::create_dir_all(system.join("themes/Only4/gtk-4.0")).unwrap();
    fs::create_dir_all(user.join("themes/Mine/gtk-3.0")).unwrap();
    assert_eq!(ids(&installed(&services, Kind::Gtk3)), ["Fancy", "Mine"]);
    // Missing directories are nothing.
    let (bare, _, _) = fixture("themes-bare");
    assert!(installed(&bare, Kind::Icons).is_empty());
}

#[test]
fn the_current_value_stays_in_the_choices_when_it_is_not_installed() {
    let themes = vec![
        Theme {
            id: "a".into(),
            name: "A".into(),
        },
        Theme {
            id: "b".into(),
            name: "B".into(),
        },
    ];
    assert_eq!(choices(&themes, "b"), themes);
    assert_eq!(choices(&themes, ""), themes);
    let with_missing = choices(&themes, "gone");
    assert_eq!(with_missing.len(), 3);
    assert_eq!(with_missing[2].id, "gone");
    assert_eq!(with_missing[2].name, "gone (not installed)");
}

#[test]
fn the_theme_rows_place_their_keys_as_custom_rows() {
    let page = themes_page();
    for key in [ICON_THEME_KEY, CURSOR_THEME_KEY, GTK_THEME_KEY] {
        let row = row(&page, key);
        assert!(matches!(row.kind, RowKind::Custom(_)), "{key}");
        assert_eq!(
            row.placed_keys()
                .iter()
                .map(|k| k.path().to_owned())
                .collect::<Vec<_>>(),
            [key]
        );
    }
}

#[test]
fn the_preview_colours_are_the_shells_scheme_in_each_mode() {
    use super::preview::{role_in, role_table_for, source_of_seed};
    use hyper_shell_logic::core::baseline::ROLES;
    let luminance =
        |color: hypertk::core::geom::Color| 0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b;
    // The baseline seed gives Material 3's baseline (hyper-shell-logic holds it as the QML shell's baseline.js did).
    let baseline = role_table_for(0xff67_50a4, "scheme-tonal-spot");
    for (role, [dark, light]) in ROLES {
        for (is_dark, hex) in [(true, dark), (false, light)] {
            let argb = argb_from_hex(hex).expect("a colour");
            let color = role_in(&baseline, role, is_dark);
            let got = (
                (color.r * 255.0).round() as u32,
                (color.g * 255.0).round() as u32,
                (color.b * 255.0).round() as u32,
            );
            // The light on-container roles differ from the baseline's by the spec's tone choice only for other
            // seeds; for the baseline seed every role is the baseline's.
            assert_eq!(
                got,
                ((argb >> 16) & 255, (argb >> 8) & 255, argb & 255),
                "{role} dark={is_dark}"
            );
        }
    }
    // A dark window is darker than a light one, and its text lighter than the light window's text.
    assert!(luminance(role_in(&baseline, "surface", true)) < 0.1);
    assert!(luminance(role_in(&baseline, "surface", false)) > 0.9);
    assert!(
        luminance(role_in(&baseline, "onSurface", true))
            > luminance(role_in(&baseline, "onSurface", false))
    );
    // The accent is lighter in the dark mode (Material's tone 80 against tone 40).
    assert!(
        luminance(role_in(&baseline, "primary", true))
            > luminance(role_in(&baseline, "primary", false))
    );
    // Another accent colour and another palette type give other colours: the tiles are not the baseline's.
    let red = role_table_for(source_of_seed("#e53935").unwrap(), "scheme-tonal-spot");
    assert_ne!(
        role_in(&red, "primary", true),
        role_in(&baseline, "primary", true)
    );
    let vibrant = role_table_for(source_of_seed("#e53935").unwrap(), "scheme-vibrant");
    assert_ne!(
        role_in(&vibrant, "secondary", true),
        role_in(&red, "secondary", true)
    );
    // A role the table lacks is the missing-role magenta.
    let missing = role_in(&baseline, "nonsense", true);
    assert_eq!((missing.r, missing.g, missing.b), (1.0, 0.0, 1.0));
    assert_eq!(source_of_seed("e53935"), None);
    assert_eq!(source_of_seed("#e5393"), None);
    assert_eq!(source_of_seed("#e53935"), Some(0xffe5_3935));
}

/// The cursor and icon theme rows take effect through the core's live effects: those watch the keys the rows write,
/// so a pick sends `setcursor` and changes the shell's icons at once (no dead rows).
#[test]
fn the_cursor_and_icon_theme_rows_write_the_keys_the_core_effects_watch() {
    use crate::compositor::{CompositorRequest, EffectInput, HostEffect, builtin_effects};
    let effects = builtin_effects();
    let find = |id: &str| {
        effects
            .iter()
            .find(|effect| effect.id == id)
            .unwrap_or_else(|| panic!("no core effect {id}"))
    };
    assert!(find("cursor").keys.contains(&KeyRef::new(CURSOR_THEME_KEY)));
    assert!(
        find("icon-theme")
            .keys
            .contains(&KeyRef::new(ICON_THEME_KEY))
    );
    // What the effects ask for after a pick: HyperWM's `setcursor THEME SIZE` (its IPC command, ipc/s1/commands.rs)
    // and the shell's icon theme.
    let get = |key: &KeyRef| match key.path() {
        CURSOR_THEME_KEY | ICON_THEME_KEY => Some(Variant::String("fixture".to_owned())),
        "/org/gnome/desktop/interface/cursor-size" => Some(Variant::Int32(24)),
        _ => None,
    };
    assert_eq!(
        (find("cursor").apply)(&EffectInput { get: &get }),
        vec![CompositorRequest::Raw("setcursor fixture 24".to_owned())]
    );
    assert_eq!(
        (find("icon-theme").apply)(&EffectInput { get: &get }),
        vec![CompositorRequest::Host(HostEffect::IconTheme(
            "fixture".to_owned()
        ))]
    );
}

#[test]
fn a_wallpaper_path_becomes_the_file_uri_gnome_stores() {
    // RFC 3986 and GIO's `g_filename_to_uri`: the path's slashes and the characters a URI allows in a path stay; spaces,
    // `#`, `%`, `?` and non-ASCII bytes are percent-encoded (UTF-8, upper-case hex).
    assert_eq!(file_uri(""), "");
    assert_eq!(file_uri("/pictures/a.png"), "file:///pictures/a.png");
    assert_eq!(
        file_uri("/pictures/my wall #1 100%?.png"),
        "file:///pictures/my%20wall%20%231%20100%25%3F.png"
    );
    assert_eq!(file_uri("/b/\u{e4}.jpg"), "file:///b/%C3%A4.jpg");
    assert_eq!(
        file_uri("/a/b-c_d.e~f(1)+g,h;i=j:k@l.png"),
        "file:///a/b-c_d.e~f(1)+g,h;i=j:k@l.png"
    );
}

#[test]
fn the_bridge_maps_the_wallpaper_to_gnomes_background_keys() {
    // The row is in the Wallpaper section; the values the bridge writes are Appearance's mappings.
    let page = page();
    let wallpaper = row(&page, WALLPAPER_KEY);
    assert_eq!(
        wallpaper.control,
        crate::page::ControlSpec::Kind(ControlKind::File {
            kind: crate::controls::FileKind::Image
        })
    );
    // The chosen image: the URI for the light and the dark look, drawn to fill (GNOME's `zoom`); none: no picture.
    let image = Variant::String("/pictures/a.png".to_owned());
    let none = Variant::String(String::new());
    assert_eq!(
        background_uri_of(&image),
        Some(Variant::String("file:///pictures/a.png".to_owned()))
    );
    assert_eq!(
        background_options_of(&image),
        Some(Variant::String("zoom".to_owned()))
    );
    assert_eq!(
        background_uri_of(&none),
        Some(Variant::String(String::new()))
    );
    assert_eq!(
        background_options_of(&none),
        Some(Variant::String("none".to_owned()))
    );
    // A value that is no text is skipped.
    assert_eq!(background_uri_of(&Variant::Boolean(true)), None);
}

#[test]
fn the_font_preview_shows_the_three_fonts_in_dms_s_lines() {
    use super::font_preview::{
        FONT_PREVIEW_ID, FontPreview, SAMPLE_DOCUMENT, SAMPLE_INTERFACE, SAMPLE_MONOSPACE,
    };
    use crate::pages::system::harness;
    use hypertk::text::Family;
    let page = themes_page();
    // The preview opens the fonts card and places no key.
    assert!(page.row(FONT_PREVIEW_ID).unwrap().placed_keys().is_empty());
    let m = harness::mount(&page, None);
    // The row shows, with its three lines drawn.
    let shown = m.row(FONT_PREVIEW_ID);
    let parts = shown.control().expect("a control").parts();
    let names: Vec<&str> = parts.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["interface", "document", "monospace"]);
    for (name, item) in &parts {
        assert!(item.window_bounds().width > 0.0, "{name} has a width");
        assert!(item.window_bounds().height > 0.0, "{name} has a height");
    }
    // The lines wear the families of the keys (Pango's `Family Size`: the size is not part of the family), and follow
    // them when they change.
    let preview = FontPreview::new(&m.context);
    let texts: Vec<String> = preview
        .lines
        .iter()
        .map(|line| line.text.get_untracked())
        .collect();
    assert_eq!(texts, [SAMPLE_INTERFACE, SAMPLE_DOCUMENT, SAMPLE_MONOSPACE]);
    m.set(FONT_NAME_KEY, Variant::String("Fixture Sans 13".to_owned()));
    m.set(
        DOCUMENT_FONT_KEY,
        Variant::String("Fixture Serif 12".to_owned()),
    );
    m.set(
        MONOSPACE_FONT_KEY,
        Variant::String("Fixture Mono 10".to_owned()),
    );
    let family = |index: usize| preview.lines[index].font_families.get_untracked();
    assert_eq!(family(0), vec![Family::Name("Fixture Sans".to_owned())]);
    assert_eq!(family(1), vec![Family::Name("Fixture Serif".to_owned())]);
    assert_eq!(family(2), vec![Family::Name("Fixture Mono".to_owned())]);
    m.set(FONT_NAME_KEY, Variant::String("Other Face 9".to_owned()));
    assert_eq!(family(0), vec![Family::Name("Other Face".to_owned())]);
    // A generic name is the generic family.
    m.set(
        MONOSPACE_FONT_KEY,
        Variant::String("monospace 10".to_owned()),
    );
    assert_eq!(family(2), vec![Family::Monospace]);
}

// ---------------------------------------------------------------------------------------------------------------------
// The Windows and Wallpaper sections

use super::windows::{self, HYPERWM_KEYS};
use crate::page::holds;
use crate::testing;

#[test]
fn the_windows_section_has_only_the_simple_window_settings() {
    let section = windows::section();
    assert_eq!(section.title, Some("Windows"));
    let ids: Vec<&str> = section.rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "general.gaps_in",
            "general.gaps_out",
            "general.border_size",
            "decoration.rounding",
            "/org/hyperde/shell/frame-scale",
        ]
    );
    assert_eq!(HYPERWM_KEYS.len(), 4);
    // No manual colour row: the colours follow the theme.
    assert!(
        ids.iter()
            .all(|id| !id.contains("col") && !id.contains("shadow"))
    );
}

#[test]
fn the_rows_of_the_page_exist_in_the_model() {
    let model = testing::model();
    for page in all_pages() {
        for row in page.rows() {
            assert!(crate::page::row_builds(row, &model), "{}", row.id);
        }
    }
}

#[test]
fn the_wallpaper_section_shows_only_the_rows_of_the_chosen_kind() {
    use super::wallpaper::{DRAW_WALLPAPER_KEY, VIDEO_ENABLED_KEY, VIDEO_KEY, VIDEO_OUTPUTS_KEY};
    let section = super::wallpaper::section();
    let switch = KeyRef::new(VIDEO_ENABLED_KEY);
    // The choice is the first row and has no condition.
    let first = section.rows.first().expect("a row");
    assert_eq!(first.id, switch.path());
    assert!(first.visible_when.is_none() && first.enabled_when.is_none());
    let (_window, context) = testing::context(700.0, 600.0);
    let shown = |context: &crate::page::PageContext| -> Vec<&str> {
        section
            .rows
            .iter()
            .filter(|row| {
                row.visible_when
                    .as_ref()
                    .is_none_or(|condition: &Condition| holds(condition, &context.store))
            })
            .map(|row| row.id.as_str())
            .collect()
    };
    let still = [switch.path(), WALLPAPER_KEY, DRAW_WALLPAPER_KEY];
    let video = [
        switch.path(),
        VIDEO_KEY,
        VIDEO_OUTPUTS_KEY,
        DRAW_WALLPAPER_KEY,
    ];
    context
        .store
        .value(&switch)
        .expect("the key")
        .set(Variant::Boolean(false))
        .expect("write");
    assert_eq!(shown(&context), still);
    context
        .store
        .value(&switch)
        .expect("the key")
        .set(Variant::Boolean(true))
        .expect("write");
    assert_eq!(shown(&context), video);
}
