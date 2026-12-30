// Ported from DankMaterialShell (MIT):
//   quickshell/Common/SettingsTabs.qml (the sidebar's structure: categories in groups, hub pages of children)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the categories are GNOME Settings' panels that this system serves and the Desktop category, in DMS's sidebar
// order (docs/SETTINGS.md section 4.1); the pages come from the four page modules as data; the placement rule and the
// targets are ours (section 7.5, 12.1).
//
// Owner: settings-core.

use crate::compositor::{CompositorOption, LiveEffect, builtin_effects};
use crate::data::{KeyRef, SchemaModel};
use crate::page::PageSpec;
use crate::pages;
use crate::services::BackgroundTask;

/// A sidebar category (DMS's top-level entry of `SettingsTabs.structure`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Category {
    /// The id (the IPC's and the command line's name).
    pub id: &'static str,
    /// The title.
    pub title: &'static str,
    /// The icon (Material Symbols name) in the sidebar's badge.
    pub icon: &'static str,
    /// The sidebar's hint.
    pub hint: &'static str,
    /// The sidebar group (DMS's separators split groups): 1 to 7.
    pub group: u8,
    /// The builder whose module provides its pages.
    pub owner: &'static str,
}

/// The categories in sidebar order (docs/SETTINGS.md section 4.1).
pub const CATEGORIES: [Category; 16] = [
    Category {
        id: "appearance",
        title: "Appearance",
        icon: "palette",
        hint: "Style, wallpaper, windows, themes",
        group: 1,
        owner: "settings-system",
    },
    Category {
        id: "desktop",
        title: "Desktop",
        icon: "desktop_windows",
        hint: "Home screen, dock, quick settings, screen saver, session",
        group: 2,
        owner: "settings-desktop",
    },
    Category {
        id: "notifications",
        title: "Notifications",
        icon: "notifications",
        hint: "Do not disturb, apps",
        group: 3,
        owner: "settings-system",
    },
    Category {
        id: "sound",
        title: "Sound",
        icon: "volume_up",
        hint: "Output, input, alerts",
        group: 3,
        owner: "settings-connectivity",
    },
    Category {
        id: "displays",
        title: "Displays",
        icon: "monitor",
        hint: "Resolution, scale, night light",
        group: 4,
        owner: "settings-devices",
    },
    Category {
        id: "input",
        title: "Input",
        icon: "keyboard",
        hint: "Shortcuts, keyboard, mouse",
        group: 4,
        owner: "settings-devices",
    },
    Category {
        id: "accessibility",
        title: "Accessibility",
        icon: "accessibility_new",
        hint: "Seeing, typing, pointing, zoom",
        group: 4,
        owner: "settings-devices",
    },
    Category {
        id: "power",
        title: "Power and lock",
        icon: "power_settings_new",
        hint: "Battery, power mode, sleep, lock",
        group: 4,
        owner: "settings-devices",
    },
    Category {
        id: "network",
        title: "Network",
        icon: "wifi",
        hint: "Wi-Fi, wired, VPN, hotspot, proxy",
        group: 4,
        owner: "settings-connectivity",
    },
    Category {
        id: "bluetooth",
        title: "Bluetooth",
        icon: "bluetooth",
        hint: "Devices, visibility",
        group: 4,
        owner: "settings-connectivity",
    },
    Category {
        id: "users",
        title: "Users",
        icon: "account_circle",
        hint: "Name, picture",
        group: 5,
        owner: "settings-system",
    },
    Category {
        id: "privacy",
        title: "Privacy and security",
        icon: "lock",
        hint: "History, trash, temporary files",
        group: 5,
        owner: "settings-system",
    },
    Category {
        id: "apps",
        title: "Applications",
        icon: "apps",
        hint: "Default apps",
        group: 6,
        owner: "settings-system",
    },
    Category {
        id: "region",
        title: "Date, time and region",
        icon: "schedule",
        hint: "Clock, time zone, language",
        group: 6,
        owner: "settings-system",
    },
    Category {
        id: "printers",
        title: "Printers",
        icon: "print",
        hint: "Printers, queues",
        group: 6,
        owner: "settings-connectivity",
    },
    Category {
        id: "about",
        title: "About",
        icon: "info",
        hint: "System, hardware, versions",
        group: 7,
        owner: "settings-system",
    },
];

/// The shell's keys no page shows: the shell's own state, written by the shell itself and kept in `hyper-shell.lua`
/// (docs/SETTINGS.md section 5.2). Every other key of the three schema families sits on exactly one page.
pub const LUA_ONLY: [&str; 6] = [
    "/org/hyperde/shell/dock-defaults-applied",
    "/org/hyperde/shell/recent-colors",
    "/org/hyperde/shell/last-color-correction",
    "/org/hyperde/shell/keep-awake-until",
    "/org/hyperde/shell/theme-wallpaper",
    "/org/hyperde/shell/theme-wallpaper-adopted",
];

/// A category by id.
pub fn category(id: &str) -> Option<&'static Category> {
    CATEGORIES.iter().find(|category| category.id == id)
}

/// Every designed page of the four modules, ordered by [`CATEGORIES`], each category's pages
/// in its module's order.
pub fn designed_pages() -> Vec<PageSpec> {
    let mut all: Vec<PageSpec> = Vec::new();
    all.extend(pages::connectivity::pages());
    all.extend(pages::devices::pages());
    all.extend(pages::system::pages());
    all.extend(pages::desktop::pages());
    let mut ordered = Vec::with_capacity(all.len());
    for category in &CATEGORIES {
        ordered.extend(
            all.iter()
                .filter(|page| page.category == category.id)
                .cloned(),
        );
    }
    ordered
}

/// The pages of a category, in order.
pub fn pages_of<'a>(pages: &'a [PageSpec], category: &str) -> Vec<&'a PageSpec> {
    pages
        .iter()
        .filter(|page| page.category == category)
        .collect()
}

/// The pages shown with a model (docs/SETTINGS.md section 4.5).
pub fn shown_pages(pages: Vec<PageSpec>, model: &SchemaModel) -> Vec<PageSpec> {
    pages
        .into_iter()
        .filter(|page| page.shows_in(model))
        .collect()
}

/// Every compositor option the pages edit (each once, in page order): what the helper applies at start (8.3).
pub fn compositor_options(pages: &[PageSpec]) -> Vec<&'static CompositorOption> {
    let mut options: Vec<&'static CompositorOption> = Vec::new();
    for option in pages.iter().flat_map(PageSpec::compositor_options) {
        if !options.iter().any(|known| known.key == option.key) {
            options.push(option);
        }
    }
    options
}

/// The live effects: the core's own, then the modules'.
pub fn effects() -> Vec<LiveEffect> {
    let mut effects = builtin_effects();
    effects.extend(pages::connectivity::effects());
    effects.extend(pages::devices::effects());
    effects.extend(pages::system::effects());
    effects.extend(pages::desktop::effects());
    effects
}

/// The background tasks of the modules (docs/SETTINGS.md section 5.13).
pub fn background() -> Vec<BackgroundTask> {
    let mut tasks = Vec::new();
    tasks.extend(pages::connectivity::background());
    tasks.extend(pages::devices::background());
    tasks.extend(pages::system::background());
    tasks.extend(pages::desktop::background());
    tasks
}

/// The first page (in order) and row placing a key.
pub fn place_of(pages: &[PageSpec], key: &KeyRef) -> Option<(&'static str, String)> {
    pages.iter().find_map(|page| {
        page.rows()
            .find(|row| row.placed_keys().contains(key))
            .map(|row| (page.id, row.id.clone()))
    })
}

/// What a target names (docs/SETTINGS.md section 4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// A category (its hub or its single page).
    Category(&'static str),
    /// A page.
    Page(&'static str),
    /// A row of a page.
    Row { page: &'static str, row: String },
}

/// Resolves a target: a category id, a page id, a row id or a placed key's path (its page and row); `None` otherwise
/// (a key no row places is set in the Lua files only).
pub fn resolve_target(pages: &[PageSpec], model: &SchemaModel, target: &str) -> Option<Resolved> {
    let target = target.trim();
    if target.is_empty() {
        return None;
    }
    if let Some(category) = CATEGORIES.iter().find(|category| category.id == target)
        && pages.iter().any(|page| page.category == category.id)
    {
        // A single-page category's page has the category's id: the page itself.
        if let Some(page) = pages.iter().find(|page| page.id == category.id) {
            return Some(Resolved::Page(page.id));
        }
        return Some(Resolved::Category(category.id));
    }
    if let Some(page) = pages.iter().find(|page| page.id == target) {
        return Some(Resolved::Page(page.id));
    }
    let built = |_: &PageSpec, row: &crate::page::RowSpec| crate::page::row_builds(row, model);
    for page in pages {
        if let Some(row) = page.rows().find(|row| row.id == target && built(page, row)) {
            return Some(Resolved::Row {
                page: page.id,
                row: row.id.clone(),
            });
        }
    }
    if target.starts_with('/') {
        let key = KeyRef::owned(target.to_owned());
        for page in pages {
            if let Some(row) = page
                .rows()
                .find(|row| built(page, row) && row.placed_keys().contains(&key))
            {
                return Some(Resolved::Row {
                    page: page.id,
                    row: row.id.clone(),
                });
            }
        }
    }
    None
}

/// The command line's `--pages`: (id, title) of the designed pages shown with the embedded catalogues.
pub fn page_list_from_env() -> Vec<(String, String)> {
    let model = SchemaModel::application();
    shown_pages(designed_pages(), &model)
        .into_iter()
        .map(|page| (page.id.to_owned(), page.title.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The icon names the core draws itself (frame, controls, overlay, search).
    const CORE_ICONS: &[&str] = &[
        "add",
        "arrow_back",
        "arrow_downward",
        "arrow_drop_down",
        "arrow_upward",
        "block",
        "check",
        "chevron_right",
        "close",
        "colorize",
        "delete",
        "draft",
        "expand_less",
        "expand_more",
        "folder",
        "folder_open",
        "image",
        "info",
        "menu",
        "person",
        "progress_activity",
        "restart_alt",
        "schedule",
        "search",
        "settings",
        "tune",
    ];

    /// Whether `name` is a glyph of the shell's Material Symbols Rounded (data/fonts in the repository): the font's
    /// ligatures turn a valid name into one glyph (as the icons draw it), others stay one glyph per letter.
    fn glyph_check() -> impl Fn(&str) -> bool {
        use hypertk::text::{Direction, Font, FontDb, Shaper};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/fonts/material-symbols/MaterialSymbolsRounded.ttf");
        let mut db = FontDb::new();
        let face = *db
            .add_file(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .first()
            .expect("a face");
        let shaper = std::cell::RefCell::new(Shaper::new());
        move |name: &str| {
            let font = Font {
                face,
                size: 24.0,
                variations: Vec::new(),
                features: Vec::new(),
            };
            let run = shaper
                .borrow_mut()
                .shape(&db, &font, name, Direction::Ltr, None, None);
            run.glyphs.len() == 1 && run.glyphs[0].id != 0
        }
    }

    #[test]
    fn every_icon_name_is_a_glyph_of_the_shipped_font() {
        let is_glyph = glyph_check();
        // The check itself: a known glyph passes, a word that is none fails.
        assert!(is_glyph("palette"));
        assert!(!is_glyph("no_such_symbol_name"));
        let pages = designed_pages();
        let mut names: Vec<(String, &str)> = Vec::new();
        for category in CATEGORIES {
            names.push((format!("category {}", category.id), category.icon));
        }
        for page in &pages {
            names.push((format!("page {}", page.id), page.icon));
            for row in page.rows() {
                if let Some(icon) = row.icon {
                    names.push((format!("row {}", row.id), icon));
                }
            }
        }
        for icon in CORE_ICONS {
            names.push(("core".to_owned(), icon));
        }
        let missing: Vec<String> = names
            .iter()
            .filter(|(_, icon)| !is_glyph(icon))
            .map(|(place, icon)| format!("{place}: {icon}"))
            .collect();
        assert!(
            missing.is_empty(),
            "icon names the font has no glyph for: {missing:?}"
        );
    }

    #[test]
    fn categories_are_in_sidebar_order_with_unique_ids() {
        let ids: Vec<&str> = CATEGORIES.iter().map(|category| category.id).collect();
        assert_eq!(
            ids,
            [
                "appearance",
                "desktop",
                "notifications",
                "sound",
                "displays",
                "input",
                "accessibility",
                "power",
                "network",
                "bluetooth",
                "users",
                "privacy",
                "apps",
                "region",
                "printers",
                "about"
            ]
        );
        let groups: Vec<u8> = CATEGORIES.iter().map(|category| category.group).collect();
        assert!(
            groups.windows(2).all(|pair| pair[0] <= pair[1]),
            "{groups:?}"
        );
        assert_eq!(
            category("network").map(|c| c.owner),
            Some("settings-connectivity")
        );
    }

    #[test]
    fn every_designed_page_names_a_category_and_has_a_unique_id() {
        let pages = designed_pages();
        let mut ids: Vec<&str> = pages.iter().map(|page| page.id).collect();
        for page in &pages {
            assert!(
                category(page.category).is_some(),
                "{}: {}",
                page.id,
                page.category
            );
            assert!(
                page.id == page.category || page.id.starts_with(&format!("{}/", page.category)),
                "{} is not under {}",
                page.id,
                page.category
            );
        }
        ids.sort_unstable();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count, "duplicate page ids");
    }

    use std::collections::BTreeMap;

    use crate::data::schema::{COMPOSITOR_SCHEMA, SHELL_SCHEMA};
    use crate::page::{RowSpec, SectionSpec};
    use crate::testing;

    /// Every key's places: (page, row) per placing row.
    fn places(pages: &[PageSpec]) -> BTreeMap<String, Vec<(String, String)>> {
        let mut places: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for page in pages {
            for row in page.rows() {
                let mut keys = row.placed_keys();
                keys.sort();
                keys.dedup();
                for key in keys {
                    places
                        .entry(key.path().to_owned())
                        .or_default()
                        .push((page.id.to_owned(), row.id.clone()));
                }
            }
        }
        places
    }

    #[test]
    fn targets_resolve_to_categories_pages_rows_and_keys() {
        let model = testing::model_with_gnome();
        let pages = vec![
            PageSpec::new("network/wifi", "network", "Wi-Fi", "wifi").section(
                SectionSpec::untitled(vec![RowSpec::note("network/wifi/note", "n")]),
            ),
            PageSpec::new("network/proxy", "network", "Proxy", "vpn_lock").section(
                SectionSpec::untitled(vec![RowSpec::key("/system/proxy/mode", "Proxy")]),
            ),
            PageSpec::new(
                "notifications",
                "notifications",
                "Notifications",
                "notifications",
            ),
        ];
        assert_eq!(
            resolve_target(&pages, &model, "network"),
            Some(Resolved::Category("network"))
        );
        assert_eq!(
            resolve_target(&pages, &model, "notifications"),
            Some(Resolved::Page("notifications"))
        );
        assert_eq!(
            resolve_target(&pages, &model, "network/proxy"),
            Some(Resolved::Page("network/proxy"))
        );
        assert_eq!(
            resolve_target(&pages, &model, "network/wifi/note"),
            Some(Resolved::Row {
                page: "network/wifi",
                row: "network/wifi/note".into()
            })
        );
        assert_eq!(
            resolve_target(&pages, &model, "/system/proxy/mode"),
            Some(Resolved::Row {
                page: "network/proxy",
                row: "/system/proxy/mode".into()
            })
        );
        // A key of the model that no row places is a Lua-only setting: not a target.
        assert_eq!(
            resolve_target(&pages, &model, "/system/proxy/autoconfig-url"),
            None
        );
        assert_eq!(resolve_target(&pages, &model, "advanced"), None);
        // A category without shown pages, junk and unknown keys.
        assert_eq!(resolve_target(&pages, &model, "bluetooth"), None);
        assert_eq!(resolve_target(&pages, &model, "no such page"), None);
        assert_eq!(
            resolve_target(&pages, &model, "/org/gnome/desktop/interface/nope"),
            None
        );
        assert_eq!(resolve_target(&pages, &model, ""), None);
    }

    #[test]
    fn the_wallpaper_rows_live_in_the_wallpaper_section_of_the_appearance_page() {
        use crate::pages::system::appearance::WALLPAPER_KEY;
        use crate::pages::system::appearance::wallpaper::{
            DRAW_WALLPAPER_KEY, VIDEO_ENABLED_KEY, VIDEO_KEY, VIDEO_OUTPUTS_KEY,
        };
        let model = testing::model_with_gnome();
        let pages = designed_pages();
        // The page Desktop > Wallpaper is gone, and no shortcut row leads anywhere: the type choice, the image row,
        // the video rows and "Draw the wallpaper" are the one section of the one Appearance page.
        assert!(pages.iter().all(|page| page.id != "desktop/wallpaper"));
        let appearance = pages
            .iter()
            .find(|page| page.id == "appearance")
            .expect("the Appearance page");
        let section = appearance
            .sections
            .iter()
            .find(|section| section.title == Some("Wallpaper"))
            .expect("the Wallpaper section");
        let rows: Vec<&str> = section.rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(
            rows,
            [
                VIDEO_ENABLED_KEY,
                WALLPAPER_KEY,
                VIDEO_KEY,
                VIDEO_OUTPUTS_KEY,
                DRAW_WALLPAPER_KEY,
            ]
        );
        assert_eq!(places(&pages)[WALLPAPER_KEY].len(), 1);
        // The key, as an IPC target, leads to the image row on the Appearance page.
        assert_eq!(
            resolve_target(&pages, &model, WALLPAPER_KEY),
            Some(Resolved::Row {
                page: "appearance",
                row: WALLPAPER_KEY.into()
            })
        );
        // The search answers for the image with that row.
        let index = crate::search::SearchIndex::build(&pages, &model);
        let found: Vec<crate::search::Target> = index
            .search("wallpaper image", 8)
            .into_iter()
            .map(|result| result.target)
            .collect();
        assert!(
            found.contains(&crate::search::Target::Row {
                page: "appearance",
                row: WALLPAPER_KEY.into()
            }),
            "{found:?}"
        );
    }

    #[test]
    fn every_shell_key_is_placed_once_or_lua_only() {
        let model = testing::model_with_gnome();
        let pages = designed_pages();
        let places = places(&pages);
        let mut problems = Vec::new();
        let mut by_category: BTreeMap<&str, usize> = BTreeMap::new();
        let shell_keys: Vec<&crate::data::KeyInfo> = model
            .keys()
            .filter(|key| model.family_of(&key.key) == Some(SHELL_SCHEMA))
            .collect();
        // docs/SETTINGS.md section 13.5: the shell's keys in the catalogue.
        assert_eq!(shell_keys.len(), 69);
        for key in shell_keys {
            let path = key.key.path();
            let found = places.get(path).cloned().unwrap_or_default();
            let lua_only = LUA_ONLY.contains(&path);
            match (found.len(), lua_only) {
                (0, true) => {}
                (1, false) => {
                    let page = pages.iter().find(|page| page.id == found[0].0).unwrap();
                    let label = if page.id == "displays/night-light" {
                        "night-light"
                    } else {
                        page.category
                    };
                    *by_category.entry(label).or_default() += 1;
                }
                _ => problems.push(format!("{path}: {found:?} (Lua only: {lua_only})")),
            }
        }
        // The Lua-only list names real keys of the catalogue (no stale entry).
        for path in LUA_ONLY {
            assert!(
                model.key(&KeyRef::new(path)).is_some(),
                "{path} is not in the shell's catalogue"
            );
        }
        assert!(
            problems.is_empty(),
            "shell keys placed wrongly:\n{}",
            problems.join("\n")
        );
        let expected: BTreeMap<&str, usize> = [
            ("appearance", 10),
            ("displays", 10),
            ("night-light", 5),
            ("notifications", 1),
            ("accessibility", 4),
            ("power", 17),
            ("desktop", 16),
        ]
        .into_iter()
        .collect();
        assert_eq!(by_category, expected);
    }

    /// The HyperWM keys the application places, each by exactly one row (docs/SETTINGS.md section 8.2 and the
    /// Windows section of Appearance). Every other key of HyperWM's catalogue is Lua only: it is valid in
    /// `hyperwm.lua` and its modules, and no page shows it (docs/SETTINGS.md section 11).
    const HYPERWM_PLACED: [&str; 43] = [
        // Keyboard.
        "input.kb_layout",
        "input.kb_variant",
        "input.kb_options",
        "input.repeat_rate",
        "input.repeat_delay",
        "input.numlock_by_default",
        // Mouse and touchpad.
        "input.sensitivity",
        "input.accel_profile",
        "input.left_handed",
        "input.natural_scroll",
        "input.scroll_factor",
        "input.scroll_method",
        "input.touchpad.disable_while_typing",
        "input.touchpad.natural_scroll",
        "input.touchpad.scroll_factor",
        "input.touchpad.middle_button_emulation",
        "input.touchpad.tap_button_map",
        "input.touchpad.clickfinger_behavior",
        "input.touchpad.tap-to-click",
        "input.touchpad.drag_lock",
        "input.touchpad.tap-and-drag",
        // Accessibility.
        "animations.enabled",
        "cursor.zoom_factor",
        "cursor.zoom_rigid",
        "cursor.hide_on_key_press",
        // Displays and HDR.
        "lists.monitors",
        "misc.vrr",
        "render.cm_enabled",
        "render.cm_auto_hdr",
        "render.cm_sdr_eotf",
        "render.cm_tonemap",
        "render.use_fp16",
        "render.fp16_sdr_tf",
        "render.direct_scanout",
        "render.non_shader_cm",
        "render.send_content_type",
        "quirks.prefer_hdr",
        "experimental.wp_cm_1_2",
        // Power and lock.
        "desktop.power_button",
        // Appearance, Windows section.
        "general.gaps_in",
        "general.gaps_out",
        "general.border_size",
        "decoration.rounding",
    ];

    /// The Lua-only HyperWM keys by schema: the keys of the catalogue's schema that no page places, with how many
    /// each has (the table of docs/SETTINGS.md section 11). A new option of HyperWM, or a row that takes one over
    /// from this list, changes a count and so this test.
    const HYPERWM_LUA_ONLY: &[(&str, usize)] = &[
        ("org.hyperde.hyperwm.animations", 1),
        ("org.hyperde.hyperwm.binds", 16),
        ("org.hyperde.hyperwm.cursor", 19),
        ("org.hyperde.hyperwm.debug", 22),
        ("org.hyperde.hyperwm.decoration", 11),
        ("org.hyperde.hyperwm.decoration.blur", 18),
        ("org.hyperde.hyperwm.decoration.blur.acrylic", 5),
        ("org.hyperde.hyperwm.decoration.blur.aurora", 4),
        ("org.hyperde.hyperwm.decoration.blur.drops", 1),
        ("org.hyperde.hyperwm.decoration.blur.fluid-jar", 7),
        ("org.hyperde.hyperwm.decoration.blur.glass", 3),
        ("org.hyperde.hyperwm.decoration.blur.haze", 2),
        ("org.hyperde.hyperwm.decoration.blur.heat-shimmer", 1),
        ("org.hyperde.hyperwm.decoration.blur.ripple", 4),
        ("org.hyperde.hyperwm.decoration.blur.water", 5),
        ("org.hyperde.hyperwm.decoration.glow", 5),
        ("org.hyperde.hyperwm.decoration.motion-blur", 2),
        ("org.hyperde.hyperwm.decoration.shadow", 8),
        ("org.hyperde.hyperwm.decoration.wobble", 8),
        ("org.hyperde.hyperwm.desktop", 6),
        ("org.hyperde.hyperwm.dwindle", 11),
        ("org.hyperde.hyperwm.ecosystem", 3),
        ("org.hyperde.hyperwm.general", 15),
        ("org.hyperde.hyperwm.general.snap", 5),
        ("org.hyperde.hyperwm.gestures", 16),
        ("org.hyperde.hyperwm.gestures.scrolling", 2),
        ("org.hyperde.hyperwm.group", 12),
        ("org.hyperde.hyperwm.group.groupbar", 35),
        ("org.hyperde.hyperwm.input", 19),
        ("org.hyperde.hyperwm.input-capture", 2),
        ("org.hyperde.hyperwm.input.tablet", 10),
        ("org.hyperde.hyperwm.input.tablettool", 4),
        ("org.hyperde.hyperwm.input.touchdevice", 6),
        ("org.hyperde.hyperwm.input.touchpad", 3),
        ("org.hyperde.hyperwm.input.virtualkeyboard", 2),
        ("org.hyperde.hyperwm.layers", 2),
        ("org.hyperde.hyperwm.layout", 2),
        ("org.hyperde.hyperwm.lists", 11),
        ("org.hyperde.hyperwm.master", 14),
        ("org.hyperde.hyperwm.misc", 39),
        ("org.hyperde.hyperwm.opengl", 1),
        ("org.hyperde.hyperwm.quirks", 1),
        ("org.hyperde.hyperwm.render", 11),
        ("org.hyperde.hyperwm.scrolling", 9),
        ("org.hyperde.hyperwm.xwayland", 4),
    ];

    #[test]
    fn every_hyperwm_key_is_placed_once_or_lua_only() {
        let model = testing::model_with_gnome();
        let pages = designed_pages();
        let places = places(&pages);
        let family: Vec<&crate::data::KeyInfo> = model
            .keys()
            .filter(|key| model.family_of(&key.key) == Some(COMPOSITOR_SCHEMA))
            .collect();
        let mut problems = Vec::new();
        let mut placed: Vec<&str> = Vec::new();
        let mut lua_only: BTreeMap<&str, usize> = BTreeMap::new();
        for key in &family {
            let path = key.key.path();
            let found = places.get(path).cloned().unwrap_or_default();
            match found.len() {
                0 => *lua_only.entry(key.schema_id.as_str()).or_default() += 1,
                1 => placed.push(path),
                _ => problems.push(format!("{path} is placed twice: {found:?}")),
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        // Every key a page places for HyperWM is the explicit list's, and every key of the list is placed.
        placed.sort_unstable();
        let mut expected = HYPERWM_PLACED.to_vec();
        expected.sort_unstable();
        assert_eq!(placed, expected, "the HyperWM keys the pages place");
        // The list names real keys of the catalogue (no stale entry), and the Lua-only remainder is the table's.
        for path in HYPERWM_PLACED {
            assert!(
                family.iter().any(|key| key.key.path() == path),
                "{path} is not in HyperWM's catalogue"
            );
        }
        let table: BTreeMap<&str, usize> = HYPERWM_LUA_ONLY.iter().copied().collect();
        assert_eq!(lua_only, table, "the Lua-only keys by schema");
        assert_eq!(
            lua_only.values().sum::<usize>() + HYPERWM_PLACED.len(),
            family.len()
        );
    }

    #[test]
    fn no_gnome_key_is_placed_twice_and_no_row_names_a_missing_key() {
        let model = testing::model_with_gnome();
        let pages = designed_pages();
        let mut problems = Vec::new();
        for (path, found) in places(&pages) {
            let key = KeyRef::owned(path.clone());
            if path.starts_with("/org/gnome/") || path.starts_with("/system/") {
                if found.len() > 1 {
                    problems.push(format!("{path} placed twice: {found:?}"));
                }
                if model.key(&key).is_none() {
                    problems.push(format!("{path} is not in GNOME's schemas: {found:?}"));
                }
            } else if !crate::page::key_known(&key, &model) {
                problems.push(format!("{path} is in no schema: {found:?}"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn the_compositor_options_of_the_pages_are_collected_once_each() {
        let pages = designed_pages();
        let options = compositor_options(&pages);
        let mut keys: Vec<&str> = options.iter().map(|option| option.key).collect();
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count);
        let ids: Vec<&str> = effects().iter().map(|effect| effect.id).collect();
        assert_eq!(&ids[..2], ["cursor", "icon-theme"]);
    }
}
