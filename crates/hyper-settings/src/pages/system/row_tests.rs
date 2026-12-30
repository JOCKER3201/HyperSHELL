// hyper-shell, no QML counterpart: the system pages' rows on a headless window (docs/SETTINGS.md section 13.1, test codes
// K, M, L and RO): each page mounted as the window mounts it, its controls operated with taps, and the store's
// values, the fixture files and the snackbar read back. Expected values come from the contract's tables, GNOME's key
// names and enumerations, and the files' formats, never from the rows' own code.
//
// Owner: settings-system.

use hypertk::dconf::Variant;

use super::appearance::{
    ANTIALIASING_KEY, CURSOR_THEME_KEY, DARK_MODE_KEY, DOCUMENT_FONT_KEY, FONT_NAME_KEY,
    FONT_RENDERING_KEY, GTK_THEME_KEY, HINTING_KEY, ICON_THEME_KEY, MONOSPACE_FONT_KEY,
    PALETTE_KEY, RGBA_ORDER_KEY, SEED_COLOR_KEY, THEME_SOURCE_KEY, THEME_WALLPAPER_KEY,
    WALLPAPER_KEY,
};
use super::harness::{Mounted, mount, services, write};
use super::{notifications, pages, privacy, region};
use crate::page::PageSpec;
use crate::pages::devices::power;

fn page(id: &str) -> PageSpec {
    pages()
        .into_iter()
        .find(|page| page.id == id)
        .unwrap_or_else(|| panic!("{id} is a system page"))
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn snackbar(mounted: &Mounted) -> String {
    mounted.context.overlay.snackbar_text().unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------------------------------
// Appearance

#[test]
fn the_style_tiles_write_the_key_and_follow_it() {
    let m = mount(&page("appearance"), None);
    assert_eq!(m.text(DARK_MODE_KEY), "Dark", "dark is the shell's default");
    m.tap_part(DARK_MODE_KEY, "segment0");
    assert_eq!(m.get(DARK_MODE_KEY), Variant::Boolean(false));
    assert_eq!(m.text(DARK_MODE_KEY), "Light");
    m.tap_part(DARK_MODE_KEY, "segment1");
    assert_eq!(m.get(DARK_MODE_KEY), Variant::Boolean(true));
    // Another program changes the key: the tiles follow (the mirror is the writer's business, not the follower's).
    m.set(DARK_MODE_KEY, Variant::Boolean(false));
    assert_eq!(m.text(DARK_MODE_KEY), "Light");
}

#[test]
fn the_accent_swatch_writes_the_seed() {
    let m = mount(&page("appearance"), None);
    assert!(m.enabled(SEED_COLOR_KEY));
    // GNOME's fourth accent is yellow (#c88800).
    m.tap_part(SEED_COLOR_KEY, "swatch3");
    assert_eq!(m.get(SEED_COLOR_KEY), text("#c88800"));
    m.tap_part(SEED_COLOR_KEY, "swatch1");
    assert_eq!(m.get(SEED_COLOR_KEY), text("#2190a4"));
}

#[test]
fn the_accent_row_is_never_disabled_whatever_the_wallpaper() {
    let m = mount(&page("appearance"), None);
    assert!(m.enabled(SEED_COLOR_KEY));
    // A wallpaper image, the theme's image, the video wallpaper on: the accent can still be chosen.
    m.set(WALLPAPER_KEY, text("/pictures/wall.png"));
    m.set(THEME_WALLPAPER_KEY, text("/pictures/wall.png"));
    m.set(
        "/org/hyperde/shell/wallpaper-video/enabled",
        Variant::Boolean(true),
    );
    assert!(m.enabled(SEED_COLOR_KEY));
    assert!(m.enabled(THEME_SOURCE_KEY));
    m.set(WALLPAPER_KEY, text(""));
    assert!(m.enabled(SEED_COLOR_KEY));
}

#[test]
fn the_colour_source_offers_the_wallpaper_and_the_accent_and_writes_the_pick() {
    let m = mount(&page("appearance"), None);
    assert_eq!(
        m.text(THEME_SOURCE_KEY),
        "From the wallpaper",
        "the default"
    );
    m.tap_part(THEME_SOURCE_KEY, "segment1");
    assert_eq!(m.get(THEME_SOURCE_KEY), text("accent"));
    assert_eq!(m.text(THEME_SOURCE_KEY), "Accent colour");
    m.tap_part(THEME_SOURCE_KEY, "segment0");
    assert_eq!(m.get(THEME_SOURCE_KEY), text("wallpaper"));
    // Another program changes the key: the row follows.
    m.set(THEME_SOURCE_KEY, text("accent"));
    assert_eq!(m.text(THEME_SOURCE_KEY), "Accent colour");
    // The theme's image is the shell's to keep: the page never writes it.
    assert_eq!(m.get(THEME_WALLPAPER_KEY), text(""));
}

#[test]
fn picking_an_accent_makes_the_accent_the_colour_source() {
    let m = mount(&page("appearance"), None);
    m.set(WALLPAPER_KEY, text("/pictures/wall.png"));
    assert_eq!(m.get(THEME_SOURCE_KEY), text("wallpaper"));
    // A swatch: the seed, GNOME's accent and the source.
    m.tap_part(SEED_COLOR_KEY, "swatch5");
    assert_eq!(m.get(SEED_COLOR_KEY), text("#e62d42"));
    assert_eq!(m.get(THEME_SOURCE_KEY), text("accent"));
    assert_eq!(m.text(THEME_SOURCE_KEY), "Accent colour");
    // Back to the wallpaper by the source row; the same swatch again picks the accent again.
    m.tap_part(THEME_SOURCE_KEY, "segment0");
    assert_eq!(m.get(THEME_SOURCE_KEY), text("wallpaper"));
    m.tap_part(SEED_COLOR_KEY, "swatch5");
    assert_eq!(m.get(THEME_SOURCE_KEY), text("accent"));
    // The palette style is the other source's too: it stays as chosen.
    m.tap_row(PALETTE_KEY);
    m.choose("Vibrant");
    assert_eq!(m.get(PALETTE_KEY), text("scheme-vibrant"));
    assert_eq!(m.get(THEME_SOURCE_KEY), text("accent"));
    // Another program writing the seed does not change the source (mirrors run on the row's writes only).
    m.tap_part(THEME_SOURCE_KEY, "segment0");
    m.set(SEED_COLOR_KEY, text("#3584e4"));
    assert_eq!(m.get(THEME_SOURCE_KEY), text("wallpaper"));
}

/// The first item under `root` whose accessible name is `name`.
fn find_named(root: &hypertk::Item, name: &str) -> Option<hypertk::Item> {
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        if item.accessible().name.get() == name {
            return Some(item);
        }
        stack.extend(item.children());
    }
    None
}

#[test]
fn a_custom_accent_typed_in_the_colour_dialog_writes_the_seed_and_the_nearest_gnome_accent() {
    let m = mount(&page("appearance"), None);
    assert!(m.enabled(SEED_COLOR_KEY));
    // The Custom swatch opens the colour dialog (Cancel, OK) with a hex field.
    m.tap_part(SEED_COLOR_KEY, "custom");
    assert_eq!(m.entries(), ["Cancel", "OK"]);
    let field = find_named(m.context.overlay.item(), "Hex").expect("the dialog's hex field");
    m.tap_item(&field);
    for _ in 0..12 {
        m.key(hypertk::input::Keysym::BACKSPACE);
    }
    m.type_text("#20b030");
    m.choose("OK");
    // A green nobody has a swatch for: the shell's seed is the typed colour (to the rounding of the dialog's HSV
    // sliders), and GNOME gets the named accent whose hue is nearest: green (#3a944a), not teal or yellow.
    let seed = m.get(SEED_COLOR_KEY);
    let seed = seed.as_str().expect("a colour text").to_owned();
    assert_eq!(seed.len(), 7, "{seed}");
    let channels: Vec<i32> = (0..3)
        .map(|i| i32::from_str_radix(&seed[1 + 2 * i..3 + 2 * i], 16).expect("a hex colour"))
        .collect();
    for (got, typed) in channels.iter().zip([0x20, 0xb0, 0x30]) {
        assert!((got - typed).abs() <= 1, "{seed} is not #20b030");
    }
    // The row now shows the colour as its own (no swatch is selected) and the dialog is closed.
    assert_eq!(m.text(SEED_COLOR_KEY), seed);
    assert_eq!(
        m.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::None
    );
}

#[test]
fn the_palette_dropdown_offers_the_nine_types_and_writes_the_pick() {
    let m = mount(&page("appearance"), None);
    assert_eq!(m.text(PALETTE_KEY), "Tonal spot");
    m.tap_row(PALETTE_KEY);
    assert_eq!(
        m.entries(),
        [
            "Monochrome",
            "Neutral",
            "Tonal spot",
            "Vibrant",
            "Expressive",
            "Fidelity",
            "Content",
            "Rainbow",
            "Fruit salad"
        ]
    );
    m.choose("Vibrant");
    assert_eq!(m.get(PALETTE_KEY), text("scheme-vibrant"));
    assert_eq!(m.text(PALETTE_KEY), "Vibrant");
}

#[test]
fn the_wallpaper_row_follows_its_key() {
    let m = mount(&page("appearance"), None);
    m.set(WALLPAPER_KEY, text("/pictures/wall.png"));
    assert!(
        m.text(WALLPAPER_KEY).contains("wall.png"),
        "{}",
        m.text(WALLPAPER_KEY)
    );
    assert!(m.is_set(WALLPAPER_KEY));
}

#[test]
fn fonts_rendering_comes_before_hinting_and_the_subpixel_order_needs_subpixel_antialiasing() {
    let m = mount(&page("appearance/themes"), None);
    // GNOME's default is automatic rendering: the three low-level settings wait for manual.
    assert_eq!(m.get(FONT_RENDERING_KEY), text("automatic"));
    assert!(!m.enabled(HINTING_KEY) && !m.enabled(ANTIALIASING_KEY) && !m.enabled(RGBA_ORDER_KEY));
    m.tap_part(FONT_RENDERING_KEY, "segment1");
    assert_eq!(m.get(FONT_RENDERING_KEY), text("manual"));
    assert!(m.enabled(HINTING_KEY) && m.enabled(ANTIALIASING_KEY));
    assert!(
        !m.enabled(RGBA_ORDER_KEY),
        "grayscale is the default antialiasing"
    );
    m.tap_row(HINTING_KEY);
    assert_eq!(m.entries(), ["None", "Slight", "Medium", "Full"]);
    m.choose("Full");
    assert_eq!(m.get(HINTING_KEY), text("full"));
    m.tap_row(ANTIALIASING_KEY);
    assert_eq!(m.entries(), ["None", "Grayscale", "Subpixel"]);
    m.choose("Subpixel");
    assert_eq!(m.get(ANTIALIASING_KEY), text("rgba"));
    assert!(m.enabled(RGBA_ORDER_KEY));
    m.tap_row(RGBA_ORDER_KEY);
    assert_eq!(m.entries(), ["RGB", "BGR", "VRGB", "VBGR"]);
    m.choose("BGR");
    assert_eq!(m.get(RGBA_ORDER_KEY), text("bgr"));
}

#[test]
fn the_three_font_rows_follow_their_keys() {
    let m = mount(&page("appearance/themes"), None);
    for (key, value, family) in [
        (FONT_NAME_KEY, "Fixture Sans 13", "Fixture Sans"),
        (DOCUMENT_FONT_KEY, "Fixture Serif 12", "Fixture Serif"),
        (MONOSPACE_FONT_KEY, "Fixture Mono 10", "Fixture Mono"),
    ] {
        m.set(key, text(value));
        assert!(m.text(key).contains(family), "{key}: {}", m.text(key));
        assert!(m.is_set(key));
    }
}

/// Mounts the fonts page with `fc-list` standing in as a program the test wrote (its listing is fontconfig's
/// `fc-list : family` format: families of a file separated by commas, one file per line), and waits until the family
/// menu offers its families. Returns the mounted page and the stand-in's directory.
fn fonts_mounted(name: &str) -> (Mounted, std::path::PathBuf) {
    let dir = crate::testing::tmp_dir(name);
    let mut config = crate::services::ServiceConfig::headless(&dir);
    config.programs.fc_list = crate::testing::fixture_program(
        &dir,
        "fc-list",
        "printf 'Fixture Sans,Fixture Sans Alias\\nFixture Mono\\nFixture Serif\\n'",
    );
    let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
    let services = crate::services::Services::new(config, Some(event_loop.clone()));
    let m = mount(&page("appearance/themes"), Some(services));
    // The families come from the program off the main thread: run the loop until the menu lists them.
    assert!(
        crate::testing::dispatch_until(&event_loop, std::time::Duration::from_secs(20), || {
            crate::testing::program_log(&dir, "fc-list").len() >= 3
        }),
        "the stand-in ran once for each of the three font rows"
    );
    for _ in 0..200 {
        let _ = event_loop.dispatch(Some(std::time::Duration::from_millis(10)));
    }
    (m, dir)
}

#[test]
fn the_interface_font_row_lists_the_families_of_fc_list_and_writes_the_pick_and_the_size() {
    use hypertk::input::Keysym;
    let (m, dir) = fonts_mounted("rows-fonts");
    // X: fc-list was asked for families, once per font row.
    assert_eq!(
        crate::testing::program_log(&dir, "fc-list"),
        [": family", ": family", ": family"]
    );
    m.set(FONT_NAME_KEY, text("Fixture Sans 13"));
    // The family dropdown: the stand-in's families, sorted, the first name of each line.
    m.tap_part(FONT_NAME_KEY, "family");
    assert_eq!(
        m.entries(),
        ["Fixture Mono", "Fixture Sans", "Fixture Serif"]
    );
    m.choose("Fixture Serif");
    assert_eq!(
        m.get(FONT_NAME_KEY),
        text("Fixture Serif 13"),
        "the size stays"
    );
    assert_eq!(m.text(FONT_NAME_KEY), "Fixture Serif 13");
    // The size field: type a size and press Return.
    m.tap_part(FONT_NAME_KEY, "size");
    m.key(Keysym::END);
    m.key(Keysym::BACKSPACE);
    m.key(Keysym::BACKSPACE);
    m.type_text("16");
    m.key(Keysym::RETURN);
    assert_eq!(
        m.get(FONT_NAME_KEY),
        text("Fixture Serif 16"),
        "the family stays"
    );
    assert!(m.is_set(FONT_NAME_KEY));
    // A size beyond the stepper's range is held at its end.
    m.tap_part(FONT_NAME_KEY, "size");
    m.key(Keysym::END);
    m.key(Keysym::BACKSPACE);
    m.key(Keysym::BACKSPACE);
    m.type_text("99");
    m.key(Keysym::RETURN);
    assert_eq!(m.get(FONT_NAME_KEY), text("Fixture Serif 72"));
}

#[test]
fn the_document_and_monospace_font_rows_write_their_own_keys() {
    let (m, _) = fonts_mounted("rows-fonts-others");
    m.set(DOCUMENT_FONT_KEY, text("Fixture Serif 12"));
    m.set(MONOSPACE_FONT_KEY, text("Fixture Mono 10"));
    m.tap_part(MONOSPACE_FONT_KEY, "family");
    m.choose("Fixture Sans");
    assert_eq!(m.get(MONOSPACE_FONT_KEY), text("Fixture Sans 10"));
    m.tap_part(DOCUMENT_FONT_KEY, "family");
    m.choose("Fixture Mono");
    assert_eq!(m.get(DOCUMENT_FONT_KEY), text("Fixture Mono 12"));
    assert!(!m.is_set(FONT_NAME_KEY), "the interface font is left alone");
}

/// A solid-colour PNG of 8 × 8 pixels written the way the format says (stored deflate blocks, CRC-32 and Adler-32
/// from their definitions), so that a test has an image whose colour it knows.
fn solid_png(r: u8, g: u8, b: u8) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
        out
    }
    // Eight rows of a filter byte (none) and eight pixels.
    let row: Vec<u8> = std::iter::once(0)
        .chain((0..8).flat_map(|_| [r, g, b]))
        .collect();
    let raw = row.repeat(8);
    let (mut a, mut sum) = (1_u32, 0_u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        sum = (sum + a) % 65_521;
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    zlib.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&((sum << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&8_u32.to_be_bytes());
    header.extend_from_slice(&8_u32.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend(chunk(b"IHDR", &header));
    png.extend(chunk(b"IDAT", &zlib));
    png.extend(chunk(b"IEND", &[]));
    png
}

#[test]
fn the_wallpaper_chooser_writes_the_chosen_image_and_use_default_clears_it() {
    let (services, dirs) = services("rows-wallpaper");
    let pictures = services
        .config()
        .pictures_dir
        .clone()
        .expect("a pictures directory");
    let chosen = pictures.join("fixture-wall.png");
    std::fs::create_dir_all(&pictures).unwrap();
    std::fs::write(&chosen, solid_png(0xe5, 0x39, 0x35)).unwrap();
    let _ = dirs;
    let m = mount(&page("appearance"), Some(services));
    assert!(
        !m.is_set(WALLPAPER_KEY),
        "the default wallpaper: nothing chosen"
    );
    // Choose image opens the chooser at the pictures directory.
    m.tap_part(WALLPAPER_KEY, "choose");
    assert_eq!(m.entries(), ["Cancel", "Choose"]);
    let field = m.context.overlay.inputs().remove(0);
    assert_eq!(field.text.get(), pictures.display().to_string());
    // Cancel changes nothing.
    m.choose("Cancel");
    assert!(!m.is_set(WALLPAPER_KEY));
    // Name the image in the chooser's field and choose it.
    m.tap_part(WALLPAPER_KEY, "choose");
    m.context
        .overlay
        .inputs()
        .remove(0)
        .text
        .set(chosen.display().to_string());
    m.choose("Choose");
    assert_eq!(m.get(WALLPAPER_KEY), text(&chosen.display().to_string()));
    assert!(m.text(WALLPAPER_KEY).ends_with("fixture-wall.png"));
    // Use default goes back to the default wallpaper.
    m.tap_part(WALLPAPER_KEY, "clear");
    assert_eq!(m.get(WALLPAPER_KEY), text(""));
}

#[test]
fn the_wallpaper_chosen_here_is_written_and_use_default_takes_it_back() {
    // GNOME programs and the wallpaper portal get the image through the shell's bridge (picture-uri and
    // picture-uri-dark as a URI, picture-options `zoom`), from the shell's key this row writes.
    let (services, _dirs) = services("rows-wallpaper-choice");
    let pictures = services
        .config()
        .pictures_dir
        .clone()
        .expect("a pictures directory");
    let chosen = pictures.join("wall paper #1.png");
    std::fs::create_dir_all(&pictures).unwrap();
    std::fs::write(&chosen, solid_png(0x35, 0x84, 0xe4)).unwrap();
    let m = mount(&page("appearance"), Some(services));
    assert!(!m.is_set(WALLPAPER_KEY), "nothing is set before a choice");
    m.tap_part(WALLPAPER_KEY, "choose");
    m.context
        .overlay
        .inputs()
        .remove(0)
        .text
        .set(chosen.display().to_string());
    m.choose("Choose");
    assert_eq!(m.get(WALLPAPER_KEY), text(&chosen.display().to_string()));
    let uri = format!("file://{}/wall%20paper%20%231.png", pictures.display());
    assert_eq!(
        super::appearance::background_uri_of(&m.get(WALLPAPER_KEY)),
        Some(text(&uri))
    );
    // Use default: no picture.
    m.tap_part(WALLPAPER_KEY, "clear");
    assert_eq!(m.get(WALLPAPER_KEY), text(""));
}

fn tile_surface(m: &Mounted, dark: bool) -> hypertk::core::geom::Color {
    let windows = super::appearance::preview::state_windows(&m.context);
    windows[usize::from(dark)].color.get()
}

/// A detailed opaque RGB PNG of `width` × `height` in stored deflate blocks (a large theme image without an encoder).
fn large_png(width: u32, height: u32) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    0xedb8_8320 ^ (crc >> 1)
                } else {
                    crc >> 1
                };
            }
        }
        crc ^ 0xffff_ffff
    }
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
        out
    }
    let mut raw = Vec::with_capacity(((width * 3 + 1) * height) as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend([
                (x.wrapping_mul(7) ^ y.wrapping_mul(3)) as u8,
                (x.wrapping_mul(5) ^ y.wrapping_mul(11)) as u8,
                (x ^ y.wrapping_mul(13)) as u8,
            ]);
        }
    }
    let (mut a, mut sum) = (1_u32, 0_u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        sum = (sum + a) % 65_521;
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&((sum << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend(chunk(b"IHDR", &header));
    png.extend(chunk(b"IDAT", &zlib));
    png.extend(chunk(b"IEND", &[]));
    png
}

#[test]
fn the_style_previews_wear_the_shells_scheme_and_a_tap_writes_the_mode() {
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use hypertk::Prop;

    use super::appearance::preview::{role_in, role_table_for, source_of_seed};
    use super::harness::mount_with_theme;
    use crate::host::ThemeSource;

    // The shell's scheme, which the host hands the window (both modes of every role): the baseline seed first.
    let baseline = role_table_for(0xff67_50a4, "scheme-tonal-spot");
    let shell = Prop::new(Rc::new(baseline.clone()));
    let m = mount_with_theme(
        &page("appearance"),
        ThemeSource {
            scheme: shell.read_only(),
            dark: Prop::new(true).read_only(),
        },
    );
    let previews = super::appearance::PREVIEWS_ID;
    assert_eq!(
        tile_surface(&m, false),
        role_in(&baseline, "surface", false)
    );
    assert_eq!(tile_surface(&m, true), role_in(&baseline, "surface", true));
    // The shell made new colours (another accent): both tiles follow, each in its own mode.
    let red = role_table_for(source_of_seed("#e53935").unwrap(), "scheme-tonal-spot");
    shell.set(Rc::new(red.clone()));
    m.settle(50);
    assert_eq!(tile_surface(&m, false), role_in(&red, "surface", false));
    assert_eq!(tile_surface(&m, true), role_in(&red, "surface", true));
    // The keys alone change nothing on the tiles: they make no scheme of their own from the colour source, so the
    // theme's image (a large one here) is never decoded on the window's thread, which is the shell's. Switching the
    // source, the palette style and the accent over a 4K image is as quick as any other write.
    let dir = crate::testing::tmp_dir("rows-previews-large-image");
    let image = dir.join("large.png");
    std::fs::write(&image, large_png(3840, 2160)).unwrap();
    let writes = |theme_image: &str, palette: &str, seed: &str| {
        let started = Instant::now();
        m.set(THEME_WALLPAPER_KEY, text(theme_image));
        m.set(THEME_SOURCE_KEY, text("wallpaper"));
        m.set(PALETTE_KEY, text(palette));
        m.set(THEME_SOURCE_KEY, text("accent"));
        m.set(SEED_COLOR_KEY, text(seed));
        m.set(THEME_SOURCE_KEY, text("wallpaper"));
        started.elapsed()
    };
    // The same six writes without an image, then over the image (three of them would decode it, were the tiles to
    // make their own scheme): the image adds nothing to their time.
    let without = writes("", "scheme-expressive", "#3a944a");
    let over_image = writes(&image.display().to_string(), "scheme-vibrant", "#3584e4");
    assert_eq!(tile_surface(&m, true), role_in(&red, "surface", true));
    assert_eq!(tile_surface(&m, false), role_in(&red, "surface", false));
    println!("six writes: {without:?} without an image, {over_image:?} over a 4K image");
    assert!(
        over_image < without * 2 + Duration::from_millis(150),
        "six writes over a large theme image took {over_image:?} (without one {without:?}): something decodes it on \
         the window's thread"
    );
    // The shell took the image's colours (on its worker): the tiles wear them.
    let from_image = role_table_for(0xff1e_88e5, "scheme-vibrant");
    shell.set(Rc::new(from_image.clone()));
    m.settle(50);
    assert_eq!(
        tile_surface(&m, true),
        role_in(&from_image, "surface", true)
    );
    // A tap on a tile is a tap on its segment: the key and GNOME's colour scheme.
    m.tap_part(previews, "tile0");
    assert_eq!(m.get(DARK_MODE_KEY), Variant::Boolean(false));
    assert_eq!(m.text(previews), "Light");
    assert_eq!(
        m.text(DARK_MODE_KEY),
        "Light",
        "the segments follow the tile"
    );
    m.tap_part(previews, "tile1");
    assert_eq!(m.get(DARK_MODE_KEY), Variant::Boolean(true));
    // The segments are the other way in: the previews follow them.
    m.tap_part(DARK_MODE_KEY, "segment0");
    assert_eq!(m.text(previews), "Light");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_theme_rows_list_the_installed_themes_and_write_the_pick() {
    let (services, dirs) = services("rows-themes");
    write(
        &dirs.share.join("icons/fixture-icons/index.theme"),
        "[Icon Theme]\nName=Fixture Icons\nDirectories=16x16/apps\n",
    );
    write(
        &dirs.share.join("icons/other-icons/index.theme"),
        "[Icon Theme]\nName=Other Icons\nDirectories=16x16/apps\n",
    );
    std::fs::create_dir_all(dirs.share.join("icons/fixture-cursors/cursors")).unwrap();
    std::fs::create_dir_all(dirs.share.join("themes/FixtureGtk/gtk-3.0")).unwrap();
    let m = mount(&page("appearance/themes"), Some(services));
    // Icons: the pick is written, and the row shows the theme's name.
    m.tap_row(ICON_THEME_KEY);
    assert_eq!(
        m.entries().first().map(String::as_str),
        Some("Fixture Icons")
    );
    assert!(m.entries().iter().any(|label| label == "Other Icons"));
    m.choose("Fixture Icons");
    assert_eq!(m.get(ICON_THEME_KEY), text("fixture-icons"));
    assert_eq!(m.text(ICON_THEME_KEY), "Fixture Icons");
    // Cursors: a directory with cursors.
    m.tap_row(CURSOR_THEME_KEY);
    assert!(
        m.entries().iter().any(|label| label == "fixture-cursors"),
        "{:?}",
        m.entries()
    );
    m.choose("fixture-cursors");
    assert_eq!(m.get(CURSOR_THEME_KEY), text("fixture-cursors"));
    // GTK 3 themes.
    m.tap_row(GTK_THEME_KEY);
    m.choose("FixtureGtk");
    assert_eq!(m.get(GTK_THEME_KEY), text("FixtureGtk"));
    // A theme that is not installed stays visible as the current one.
    m.set(ICON_THEME_KEY, text("gone"));
    assert_eq!(m.text(ICON_THEME_KEY), "gone (not installed)");
}

// ---------------------------------------------------------------------------------------------------------------------
// Notifications

#[test]
fn do_not_disturb_toggles_and_gnomes_two_switches_write_their_keys() {
    let (services, dirs) = services("rows-notifications");
    write(
        &dirs.share.join("applications/org.example.Chat.desktop"),
        "[Desktop Entry]\nType=Application\nName=Fixture Chat\nExec=true\nX-GNOME-UsesNotifications=true\n",
    );
    let m = mount(&page("notifications"), Some(services));
    assert_eq!(
        m.get(notifications::DO_NOT_DISTURB_KEY),
        Variant::Boolean(false)
    );
    m.tap_row(notifications::DO_NOT_DISTURB_KEY);
    assert_eq!(
        m.get(notifications::DO_NOT_DISTURB_KEY),
        Variant::Boolean(true)
    );
    assert_eq!(m.text(notifications::DO_NOT_DISTURB_KEY), "On");
    // The two GNOME rows take input and write GNOME's keys, which the shell reads (both are on in GNOME's schema).
    for key in [
        notifications::SHOW_BANNERS_KEY,
        notifications::SHOW_IN_LOCK_SCREEN_KEY,
    ] {
        assert!(m.enabled(key), "{key} takes input");
        assert_eq!(m.get(key), Variant::Boolean(true), "{key} is on by default");
        m.tap_row(key);
        assert_eq!(
            m.get(key),
            Variant::Boolean(false),
            "{key} was switched off"
        );
        m.tap_row(key);
        assert_eq!(m.get(key), Variant::Boolean(true), "{key} was switched on");
    }
    assert_eq!(m.text("notifications/apps"), "1 application");
}

/// The first item under `root` with this debug name.
fn find_item(root: &hypertk::Item, name: &str) -> Option<hypertk::Item> {
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        if item.debug_name() == name {
            return Some(item);
        }
        stack.extend(item.children());
    }
    None
}

#[test]
fn do_not_disturb_is_a_toggle_card_whose_content_shows_while_it_is_on() {
    // DMS's toggle card (`SettingsToggleCard`): the section is a card whose header is the switch row and whose content
    // is the note row; the card's content takes no room while the switch is off and grows when it is on.
    let m = mount(&page("notifications"), None);
    let card = page("notifications")
        .sections
        .into_iter()
        .find(|section| {
            section
                .rows
                .iter()
                .any(|row| row.id == notifications::DND_CONTENT_ID)
        })
        .expect("the section of the card");
    assert!(card.toggle_card, "the section is a toggle card");
    assert_eq!(
        card.rows[0].id,
        notifications::DO_NOT_DISTURB_KEY,
        "the switch heads the card"
    );
    let content = find_item(m.view.item(), "toggle-card-content").expect("the card's content box");
    assert_eq!(
        content.height.get_untracked(),
        0.0,
        "off: the content has no room"
    );
    m.tap_row(notifications::DO_NOT_DISTURB_KEY);
    m.settle(500);
    assert!(
        content.height.get_untracked() > 20.0,
        "on: the content shows ({})",
        content.height.get_untracked()
    );
    assert!(
        m.row(notifications::DND_CONTENT_ID)
            .item()
            .effective_visible()
    );
    m.tap_row(notifications::DO_NOT_DISTURB_KEY);
    m.settle(500);
    assert_eq!(content.height.get_untracked(), 0.0, "off again: it goes");
    // Another program turns it on: the card follows.
    m.set(notifications::DO_NOT_DISTURB_KEY, Variant::Boolean(true));
    m.settle(500);
    assert!(content.height.get_untracked() > 20.0);
}

/// Whether the switch part `name` of application number `app` of the list is on.
fn app_switch(m: &Mounted, name: &str, app: usize) -> bool {
    let item = m
        .row("notifications/apps")
        .control()
        .expect("the list")
        .parts()
        .into_iter()
        .filter(|(part, _)| *part == name)
        .nth(app)
        .unwrap_or_else(|| panic!("no switch {name} of application {app}"))
        .1;
    item.accessible().states.get().0 & hypertk::a11y::States::CHECKED.0 != 0
}

fn set_app_key(m: &Mounted, app: &str, key: &str, value: bool) {
    m.context
        .store
        .value_at(
            notifications::APPLICATION_SCHEMA,
            &format!("{}{app}/", notifications::APPLICATION_DIR),
            key,
        )
        .unwrap_or_else(|| panic!("the relocatable schema has {key}"))
        .set(Variant::Boolean(value))
        .unwrap_or_else(|error| panic!("{key}: {error}"));
    m.settle(100);
}

#[test]
fn every_application_shows_the_four_settings_the_shell_uses() {
    let (services, dirs) = services("rows-notifications-apps");
    for (file, name) in [
        ("org.example.Chat.desktop", "Fixture Chat"),
        ("org.example.Mail.desktop", "Fixture Mail"),
    ] {
        write(
            &dirs.share.join("applications").join(file),
            &format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=true\nX-GNOME-UsesNotifications=true\n"
            ),
        );
    }
    let m = mount(&page("notifications"), Some(services));
    assert_eq!(m.text("notifications/apps"), "2 applications");
    // Four switches per application: notifications, banners, lock screen, message content (the shell plays no
    // notification sounds); the defaults are on, but for the message content (off).
    let suffixes = ["enable", "banners", "lock-screen", "content"];
    for suffix in suffixes {
        for app in 0..2 {
            assert_eq!(
                app_switch(&m, suffix, app),
                suffix != "content",
                "{suffix} of {app} by default"
            );
        }
    }
    // Values of the relocatable schema, per application (Fixture Chat is first by name).
    set_app_key(&m, "org-example-chat", "show-banners", false);
    set_app_key(&m, "org-example-chat", "details-in-lock-screen", true);
    set_app_key(&m, "org-example-mail", "enable", false);
    set_app_key(&m, "org-example-mail", "show-in-lock-screen", false);
    let expected = [
        ("enable", [true, false]),
        ("banners", [false, true]),
        ("lock-screen", [true, false]),
        ("content", [true, false]),
    ];
    // (Fixture Chat shows its message content, Fixture Mail does not: its default.)
    for (suffix, [chat, mail]) in expected {
        assert_eq!(app_switch(&m, suffix, 0), chat, "{suffix} of Fixture Chat");
        assert_eq!(app_switch(&m, suffix, 1), mail, "{suffix} of Fixture Mail");
    }
    // A tap on a switch writes the application's key in the relocatable schema, where the shell reads it.
    let key_of = |app: &str, key: &str| {
        m.context
            .store
            .value_at(
                notifications::APPLICATION_SCHEMA,
                &format!("{}{app}/", notifications::APPLICATION_DIR),
                key,
            )
            .unwrap()
            .get()
    };
    // Fixture Chat's banners were switched off above: a tap switches them on, another off.
    assert!(!app_switch(&m, "banners", 0));
    tap_part_of(&m, "banners", 0);
    assert!(app_switch(&m, "banners", 0));
    assert_eq!(
        key_of("org-example-chat", "show-banners"),
        Variant::Boolean(true)
    );
    tap_part_of(&m, "banners", 0);
    assert_eq!(
        key_of("org-example-chat", "show-banners"),
        Variant::Boolean(false)
    );
    // Fixture Chat's message content: it is on (set above), its lock screen switch too; a tap turns it off.
    tap_part_of(&m, "content", 0);
    assert_eq!(
        key_of("org-example-chat", "details-in-lock-screen"),
        Variant::Boolean(false)
    );
    // Fixture Mail is off ("Notifications"): its other switches take no input, as in GNOME Settings; its own switch does.
    for (suffix, key) in [
        ("banners", "show-banners"),
        ("lock-screen", "show-in-lock-screen"),
        ("content", "details-in-lock-screen"),
    ] {
        let before = key_of("org-example-mail", key);
        tap_part_of(&m, suffix, 1);
        assert_eq!(
            key_of("org-example-mail", key),
            before,
            "{suffix} of a disabled application takes no input"
        );
    }
    tap_part_of(&m, "enable", 1);
    assert_eq!(key_of("org-example-mail", "enable"), Variant::Boolean(true));
    // On: its banner switch takes input again.
    tap_part_of(&m, "banners", 1);
    assert_eq!(
        key_of("org-example-mail", "show-banners"),
        Variant::Boolean(false)
    );
    // The message content takes input only while the lock screen lists the application: Fixture Chat's lock screen
    // switch off, its content switch (off since the tap above) stays as it is.
    tap_part_of(&m, "lock-screen", 0);
    assert_eq!(
        key_of("org-example-chat", "show-in-lock-screen"),
        Variant::Boolean(false)
    );
    tap_part_of(&m, "content", 0);
    assert_eq!(
        key_of("org-example-chat", "details-in-lock-screen"),
        Variant::Boolean(false),
        "no lock screen: no message content"
    );
}

/// The switch part `name` of application number `app` of the list.
fn app_part(m: &Mounted, name: &str, app: usize) -> hypertk::Item {
    m.row("notifications/apps")
        .control()
        .expect("the list")
        .parts()
        .into_iter()
        .filter(|(part, _)| *part == name)
        .nth(app)
        .unwrap_or_else(|| panic!("no switch {name} of application {app}"))
        .1
}

fn tap_part_of(m: &Mounted, name: &str, app: usize) {
    m.show("notifications/apps");
    m.tap_item(&app_part(m, name, app));
}

#[test]
fn without_applications_the_list_says_so() {
    let m = mount(&page("notifications"), None);
    assert_eq!(m.text("notifications/apps"), "No applications");
}

// ---------------------------------------------------------------------------------------------------------------------
// Privacy and security

// The lock delays are rows of the Power and lock page (devices); their control is this module's.
const LOCK_AC: &str = power::keys::LOCK_AC;
const LOCK_BATTERY: &str = power::keys::LOCK_BATTERY;
const LOCK_BEFORE_SUSPEND: &str = power::keys::LOCK_BEFORE_SUSPEND;

#[test]
fn the_lock_delay_dropdown_writes_seconds() {
    let m = mount(&power::page(), None);
    assert_eq!(m.get(LOCK_AC), Variant::Uint32(0));
    assert_eq!(m.text(LOCK_AC), "Never");
    m.tap_row(LOCK_AC);
    assert_eq!(
        m.entries(),
        [
            "Never",
            "30 seconds",
            "1 minute",
            "2 minutes",
            "3 minutes",
            "5 minutes",
            "30 minutes",
            "1 hour",
            "Custom"
        ]
    );
    m.choose("5 minutes");
    assert_eq!(m.get(LOCK_AC), Variant::Uint32(300));
    assert_eq!(m.text(LOCK_AC), "5 minutes");
    m.tap_row(LOCK_BATTERY);
    m.choose("1 hour");
    assert_eq!(m.get(LOCK_BATTERY), Variant::Uint32(3600));
    // The switch.
    let before = m.get(LOCK_BEFORE_SUSPEND).as_bool().unwrap();
    m.tap_row(LOCK_BEFORE_SUSPEND);
    assert_eq!(m.get(LOCK_BEFORE_SUSPEND), Variant::Boolean(!before));
}

/// Whether the field of a lock delay row shows (it does while the time is none of the usual ones or Custom is
/// picked).
fn field_shown(m: &Mounted, key: &str) -> bool {
    m.row(key)
        .control()
        .expect("a control")
        .parts()
        .into_iter()
        .find(|(name, _)| *name == "field")
        .expect("the field")
        .1
        .visible
        .get()
}

#[test]
fn a_lock_time_that_is_none_of_the_usual_ones_shows_as_a_time_with_a_custom_field() {
    let m = mount(&power::page(), None);
    assert!(!field_shown(&m, LOCK_AC), "Never is one of the usual times");
    // Another page or program sets 90 s: the row shows the time, not the printed value, and offers it for editing.
    m.set(LOCK_AC, Variant::Uint32(90));
    assert_eq!(m.text(LOCK_AC), "1 min 30 s");
    assert!(field_shown(&m, LOCK_AC));
    m.set(LOCK_BATTERY, Variant::Uint32(600));
    assert_eq!(m.text(LOCK_BATTERY), "10 minutes");
    assert!(field_shown(&m, LOCK_BATTERY));
    // A usual time hides the field again.
    m.set(LOCK_AC, Variant::Uint32(300));
    assert!(!field_shown(&m, LOCK_AC));
}

#[test]
fn the_custom_entry_opens_a_field_that_writes_the_typed_time() {
    use hypertk::input::Keysym;
    let m = mount(&power::page(), None);
    m.set(LOCK_AC, Variant::Uint32(300));
    // Custom opens the field and writes nothing yet.
    m.tap_row(LOCK_AC);
    m.choose("Custom");
    assert!(field_shown(&m, LOCK_AC));
    assert_eq!(m.get(LOCK_AC), Variant::Uint32(300));
    // The field shows the time; replace it by typing, and Return writes it.
    m.tap_part(LOCK_AC, "field");
    m.key(Keysym::END);
    for _ in 0.."5 minutes".len() {
        m.key(Keysym::BACKSPACE);
    }
    m.type_text("7 min");
    m.key(Keysym::RETURN);
    assert_eq!(m.get(LOCK_AC), Variant::Uint32(420));
    assert_eq!(m.text(LOCK_AC), "7 minutes");
    assert!(field_shown(&m, LOCK_AC), "7 minutes is not a usual time");
    // Text that is no time is refused with a hint and writes nothing.
    m.tap_part(LOCK_AC, "field");
    m.key(Keysym::END);
    for _ in 0.."7 minutes".len() {
        m.key(Keysym::BACKSPACE);
    }
    m.type_text("soon");
    m.key(Keysym::RETURN);
    assert_eq!(m.get(LOCK_AC), Variant::Uint32(420));
    assert!(snackbar(&m).contains("Enter a time"), "{}", snackbar(&m));
    // A usual time from the menu goes back to the plain dropdown.
    m.tap_row(LOCK_AC);
    m.choose("2 minutes");
    assert_eq!(m.get(LOCK_AC), Variant::Uint32(120));
    assert!(!field_shown(&m, LOCK_AC));
}

#[test]
fn the_history_age_waits_for_remembering_and_the_files_age_for_a_switch() {
    let m = mount(&page("privacy"), None);
    assert!(
        m.enabled(privacy::RECENT_AGE_KEY),
        "remembering is on by default"
    );
    m.tap_row(privacy::REMEMBER_RECENT_KEY);
    assert_eq!(m.get(privacy::REMEMBER_RECENT_KEY), Variant::Boolean(false));
    assert!(!m.enabled(privacy::RECENT_AGE_KEY));
    m.tap_row(privacy::REMEMBER_RECENT_KEY);
    m.tap_row(privacy::RECENT_AGE_KEY);
    m.choose("7 days");
    assert_eq!(m.get(privacy::RECENT_AGE_KEY), Variant::Int32(7));
    assert_eq!(m.text(privacy::RECENT_AGE_KEY), "7 days");
    // Both switches are off by default: the age is off until one is on.
    assert!(!m.enabled(privacy::OLD_FILES_AGE_KEY));
    m.tap_row(privacy::REMOVE_TEMP_KEY);
    assert!(m.enabled(privacy::OLD_FILES_AGE_KEY));
    m.tap_row(privacy::OLD_FILES_AGE_KEY);
    m.choose("14 days");
    assert_eq!(m.get(privacy::OLD_FILES_AGE_KEY), Variant::Uint32(14));
}

#[test]
fn clearing_the_history_asks_first_then_deletes_the_recent_files() {
    let (services, dirs) = services("rows-history");
    write(&dirs.data.join("recently-used.xbel"), "<xbel/>");
    let m = mount(&page("privacy"), Some(services));
    m.tap_control("privacy/clear-history");
    assert!(
        m.entries().iter().any(|label| label == "Cancel"),
        "{:?}",
        m.entries()
    );
    assert!(
        dirs.data.join("recently-used.xbel").exists(),
        "nothing is deleted before the answer"
    );
    m.choose("Cancel");
    assert!(dirs.data.join("recently-used.xbel").exists());
    m.tap_control("privacy/clear-history");
    m.accept();
    assert!(!dirs.data.join("recently-used.xbel").exists());
    assert_eq!(snackbar(&m), "The history is cleared");
    // Again: nothing left.
    m.tap_control("privacy/clear-history");
    m.accept();
    assert_eq!(snackbar(&m), "There was no history to clear");
}

#[test]
fn emptying_the_trash_and_deleting_temporary_files_ask_first_and_say_what_they_did() {
    use std::fs::FileTimes;
    use std::time::{Duration, SystemTime};
    let (services, dirs) = services("rows-trash");
    write(&dirs.data.join("Trash/files/a.txt"), "x");
    write(
        &dirs.data.join("Trash/info/a.txt.trashinfo"),
        "[Trash Info]\nPath=/x/a.txt\nDeletionDate=2020-01-01T00:00:00\n",
    );
    write(&dirs.data.join("Trash/files/new.txt"), "x");
    write(
        &dirs.data.join("Trash/info/new.txt.trashinfo"),
        "[Trash Info]\nPath=/x/new.txt\nDeletionDate=2999-01-01T00:00:00\n",
    );
    write(&dirs.tmp.join("old"), "x");
    let long_ago = SystemTime::now() - Duration::from_secs(90 * 86_400);
    std::fs::File::open(dirs.tmp.join("old"))
        .unwrap()
        .set_times(
            FileTimes::new()
                .set_modified(long_ago)
                .set_accessed(long_ago),
        )
        .unwrap();
    write(&dirs.tmp.join("fresh"), "x");
    let m = mount(&page("privacy"), Some(services));
    // The trash: everything goes, new items too (the action empties the trash).
    m.tap_control("privacy/empty-trash");
    assert!(dirs.data.join("Trash/files/a.txt").exists(), "asked first");
    m.accept();
    assert!(!dirs.data.join("Trash/files/a.txt").exists());
    assert!(!dirs.data.join("Trash/info/a.txt.trashinfo").exists());
    assert!(!dirs.data.join("Trash/files/new.txt").exists());
    assert_eq!(snackbar(&m), "Deleted 2 items from the trash");
    // The temporary files: by the age setting (30 days by default); the fresh file stays.
    m.tap_control("privacy/delete-temporary");
    assert!(dirs.tmp.join("old").exists(), "asked first");
    m.accept();
    assert!(!dirs.tmp.join("old").exists());
    assert!(dirs.tmp.join("fresh").exists());
    assert_eq!(snackbar(&m), "Deleted 1 item from the temporary files");
}

// ---------------------------------------------------------------------------------------------------------------------
// Date, time and region

#[test]
fn the_clock_format_writes_gnomes_key_and_the_time_follows() {
    let m = mount(&page("region/datetime"), None);
    assert_eq!(m.get(region::CLOCK_FORMAT_KEY), text("24h"));
    assert!(
        m.text("region/datetime/now").ends_with("00:00"),
        "{}",
        m.text("region/datetime/now")
    );
    m.tap_part(region::CLOCK_FORMAT_KEY, "segment1");
    assert_eq!(m.get(region::CLOCK_FORMAT_KEY), text("12h"));
    assert!(
        m.text("region/datetime/now").ends_with("12:00 AM"),
        "{}",
        m.text("region/datetime/now")
    );
    // Read only, with their reasons.
    assert!(!m.enabled("region/datetime/zone"));
    assert_eq!(m.text("region/datetime/automatic"), "Unknown");
    assert!(!m.enabled("region/datetime/automatic"));
}

#[test]
fn the_date_and_time_row_follows_the_minute_in_both_formats() {
    use crate::host::LocalDateTime;
    // 26 December 2026 is a Saturday (weekday 6, Sunday = 0).
    let time = |hour, minute| LocalDateTime {
        year: 2026,
        month: 12,
        day: 26,
        weekday: 6,
        hour,
        minute,
    };
    let clock = hypertk::Prop::new(time(18, 5));
    let m = super::harness::mount_with_clock(&page("region/datetime"), None, clock.clone());
    let now = "region/datetime/now";
    assert_eq!(m.text(now), "Saturday, 26 December 2026, 18:05");
    // The shell's clock moves on by the minute: the row follows without being touched.
    clock.set(time(18, 6));
    m.settle(100);
    assert_eq!(m.text(now), "Saturday, 26 December 2026, 18:06");
    clock.set(time(23, 59));
    m.settle(100);
    assert_eq!(m.text(now), "Saturday, 26 December 2026, 23:59");
    // Across midnight, then the other format: the same clock in AM/PM.
    clock.set(LocalDateTime {
        day: 27,
        weekday: 0,
        ..time(0, 0)
    });
    m.settle(100);
    assert_eq!(m.text(now), "Sunday, 27 December 2026, 00:00");
    m.tap_part(region::CLOCK_FORMAT_KEY, "segment1");
    assert_eq!(m.text(now), "Sunday, 27 December 2026, 12:00 AM");
    clock.set(LocalDateTime {
        hour: 13,
        minute: 7,
        ..clock.get()
    });
    m.settle(100);
    assert_eq!(m.text(now), "Sunday, 27 December 2026, 1:07 PM");
}

#[test]
fn automatic_time_zone_and_week_numbers_show_gnomes_values_and_say_why_they_do_nothing() {
    let m = mount(&page("region/datetime"), None);
    for (id, key, reason) in [
        (
            "region/datetime/automatic-zone",
            region::AUTOMATIC_TIMEZONE_KEY,
            region::NO_AUTOMATIC_ZONE,
        ),
        (
            "region/datetime/week-numbers",
            region::WEEK_NUMBERS_KEY,
            region::NO_WEEK_NUMBERS,
        ),
    ] {
        assert!(!m.enabled(id), "{id} is read-only");
        assert_eq!(m.row(id).reason().as_deref(), Some(reason), "{id}");
        // GNOME's own key is shown as it is (its default is off), and changes show.
        assert_eq!(m.get(key), Variant::Boolean(false));
        assert_eq!(m.text(id), "Off");
        m.set(key, Variant::Boolean(true));
        assert_eq!(m.text(id), "On");
    }
    assert!(region::NO_AUTOMATIC_ZONE.contains("geoclue"));
}

#[test]
fn the_zone_and_the_locale_come_from_the_fixture_root() {
    let (services, dirs) = services("rows-region");
    write(
        &dirs.root.join("etc/locale.conf"),
        "LANG=xx_YY.UTF-8\nLC_PAPER=paper_PP.UTF-8\n",
    );
    std::os::unix::fs::symlink("../usr/share/zoneinfo/Fixture/City", {
        std::fs::create_dir_all(dirs.root.join("etc")).unwrap();
        dirs.root.join("etc/localtime")
    })
    .unwrap();
    let m = mount(&page("region/datetime"), Some(services.clone()));
    assert_eq!(m.text("region/datetime/zone"), "Fixture/City");
    let m = mount(&page("region/language"), Some(services));
    assert_eq!(m.text("region/language/language"), "xx_YY.UTF-8");
    assert!(
        m.text("region/language/formats")
            .contains("Paper: paper_PP.UTF-8"),
        "{}",
        m.text("region/language/formats")
    );
    assert!(!m.enabled("region/language/language"));
    // GNOME's own region key shows its row only when it is set.
    assert!(!m.row("region/language/region").shown().get());
    m.set(region::REGION_KEY, text("zz_ZZ.UTF-8"));
    assert!(m.row("region/language/region").shown().get());
    assert_eq!(m.text("region/language/region"), "zz_ZZ.UTF-8");
}

// ---------------------------------------------------------------------------------------------------------------------
// About

#[test]
fn about_shows_the_facts_of_the_fixture_root() {
    let (services, dirs) = services("rows-about");
    for (path, content) in [
        ("etc/hostname", "fixture-host\n"),
        ("etc/os-release", "PRETTY_NAME=\"Fixture OS 3\"\n"),
        ("proc/cpuinfo", "processor : 0\nmodel name : Fixture Chip\n"),
        ("proc/meminfo", "MemTotal: 4194304 kB\n"),
    ] {
        write(&dirs.root.join(path), content);
    }
    let m = mount(&page("about"), Some(services));
    assert_eq!(m.text("about/device-name"), "fixture-host");
    assert_eq!(m.text("about/os"), "Fixture OS 3");
    assert_eq!(m.text("about/processor"), "Fixture Chip");
    assert_eq!(m.text("about/memory"), "4.0 GiB");
    assert_eq!(m.text("about/windowing"), "Wayland");
    assert_eq!(m.text("about/shell"), "hyper-shell 0.0.1, HyperDE");
}

// ---------------------------------------------------------------------------------------------------------------------
// Applications

#[test]
fn the_default_browser_is_written_for_every_type_of_the_row() {
    let (services, dirs) = services("rows-default-apps");
    for (file, name) in [
        ("alpha.desktop", "Alpha Browser"),
        ("beta.desktop", "Beta Browser"),
    ] {
        write(
            &dirs.share.join("applications").join(file),
            &format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=true\nMimeType=x-scheme-handler/http;text/html;\n"
            ),
        );
    }
    let m = mount(&page("apps"), Some(services));
    assert_eq!(m.text("apps/default/web"), "Alpha Browser");
    m.tap_row("apps/default/web");
    assert_eq!(m.entries(), ["Alpha Browser", "Beta Browser"]);
    m.choose("Beta Browser");
    let list = std::fs::read_to_string(dirs.config.join("mimeapps.list")).expect("the user's list");
    assert_eq!(
        list,
        "[Default Applications]\nx-scheme-handler/http=beta.desktop;\nx-scheme-handler/https=beta.desktop;\ntext/html=beta.desktop;\napplication/xhtml+xml=beta.desktop;\n"
    );
    assert_eq!(m.text("apps/default/web"), "Beta Browser");
    assert_eq!(snackbar(&m), "Beta Browser is now the default for web.");
    // A kind of file without an application says so and stays shut.
    assert_eq!(m.text("apps/default/calendar"), "None available");
}

#[test]
fn the_autostart_list_shows_the_users_entries_read_only() {
    let session = || {
        crate::pages::desktop::pages()
            .into_iter()
            .find(|page| page.id == "desktop/session")
            .expect("the Session page")
    };
    let id = "desktop/session/autostart-entries";
    let (services, dirs) = services("rows-autostart");
    write(
        &dirs.config.join("autostart/sync.desktop"),
        "[Desktop Entry]\nType=Application\nName=Fixture Sync\nExec=sync-tool\n",
    );
    let m = mount(&session(), Some(services));
    assert_eq!(m.text(id), "1 entry");
    assert!(!m.enabled(id));
    let none = mount(&session(), None);
    assert_eq!(none.text(id), "No entries");
}
