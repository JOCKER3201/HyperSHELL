// hyper-shell, no QML counterpart: the system module's tests over all of its pages (docs/SETTINGS.md section 13.5):
// order, ids, categories, and that its share of the placement counts holds.
//
// Owner: settings-system.

use std::collections::HashMap;

use super::*;
use crate::page::RowKind;
use crate::pages::system::support::gnome_model;
use crate::testing::model;

#[test]
fn the_pages_come_in_the_contracts_order_with_the_contracts_categories() {
    let pages = pages();
    let summary: Vec<(&str, &str)> = pages.iter().map(|page| (page.id, page.category)).collect();
    assert_eq!(
        summary,
        [
            ("appearance", "appearance"),
            ("appearance/themes", "appearance"),
            ("notifications", "notifications"),
            ("users", "users"),
            ("privacy", "privacy"),
            ("apps", "apps"),
            ("region/datetime", "region"),
            ("region/language", "region"),
            ("about", "about"),
        ]
    );
    // Each page belongs to a category of the registry that this module owns, and its id is the category's (a single
    // page) or starts with it.
    for page in &pages {
        let category = crate::registry::CATEGORIES
            .iter()
            .find(|category| category.id == page.category)
            .unwrap_or_else(|| panic!("{} has no category {}", page.id, page.category));
        assert_eq!(category.owner, "settings-system", "{}", page.id);
        assert!(
            page.id == category.id || page.id.starts_with(&format!("{}/", category.id)),
            "{}",
            page.id
        );
    }
}

#[test]
fn page_and_row_ids_are_unique_and_every_page_has_rows() {
    let pages = pages();
    let mut ids: HashMap<&str, ()> = HashMap::new();
    for page in &pages {
        assert!(ids.insert(page.id, ()).is_none(), "{} twice", page.id);
        assert!(page.rows().count() > 0, "{} has no rows", page.id);
        let mut row_ids: Vec<&str> = page.rows().map(|row| row.id.as_str()).collect();
        let count = row_ids.len();
        row_ids.sort_unstable();
        row_ids.dedup();
        assert_eq!(row_ids.len(), count, "{} has a row id twice", page.id);
        assert!(
            !page.title.is_empty() && !page.icon.is_empty() && !page.hint.is_empty(),
            "{}",
            page.id
        );
    }
}

#[test]
fn the_shell_keys_of_this_module_are_the_contracts_share() {
    // Appearance 10 (the wallpaper's five among them) and Notifications 1 of the shell's 69 keys (docs/SETTINGS.md
    // section 13.5).
    let model = model();
    let mut placed: Vec<String> = Vec::new();
    for page in pages() {
        for key in page.placed_keys() {
            if key.path().starts_with("/org/hyperde/shell/") {
                assert!(
                    model.key(&key).is_some(),
                    "{} is not a key of the shell's schema",
                    key.path()
                );
                placed.push(key.path().to_owned());
            }
        }
    }
    placed.sort();
    assert_eq!(
        placed,
        [
            "/org/hyperde/shell/color-scheme",
            "/org/hyperde/shell/dark-mode",
            "/org/hyperde/shell/do-not-disturb",
            "/org/hyperde/shell/draw-wallpaper",
            "/org/hyperde/shell/frame-scale",
            "/org/hyperde/shell/seed-color",
            "/org/hyperde/shell/theme-source",
            "/org/hyperde/shell/wallpaper",
            "/org/hyperde/shell/wallpaper-video/enabled",
            "/org/hyperde/shell/wallpaper-video/outputs",
            "/org/hyperde/shell/wallpaper-video/video",
        ]
    );
}

#[test]
fn no_gnome_key_is_placed_twice_and_every_one_is_in_the_model() {
    let mut seen: HashMap<String, &str> = HashMap::new();
    let mut gnome = Vec::new();
    for page in pages() {
        for key in page.placed_keys() {
            let path = key.path().to_owned();
            if path.starts_with("/org/hyperde/") {
                continue;
            }
            if let Some(first) = seen.insert(path.clone(), page.id) {
                panic!("{path} is placed on {first} and on {}", page.id);
            }
            gnome.push(key);
        }
    }
    let model = gnome_model();
    for key in gnome {
        assert!(
            model.key(&key).is_some(),
            "{} is not in the model",
            key.path()
        );
    }
}

#[test]
fn rows_without_a_key_say_what_they_are() {
    // Every info row has a title, every note a text, every action a label and (here) a confirmation.
    for page in pages() {
        for row in page.rows() {
            match &row.kind {
                RowKind::Info(_) => assert!(!row.title.is_empty(), "{}", row.id),
                RowKind::Note(text) => assert!(!text.is_empty(), "{}", row.id),
                RowKind::Action { label, confirm, .. } => {
                    assert!(!label.is_empty(), "{}", row.id);
                    assert!(confirm.is_some(), "{} deletes without asking", row.id);
                }
                _ => {}
            }
        }
    }
}

#[test]
fn the_background_task_is_the_housekeeping() {
    let tasks = background();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, "housekeeping");
    assert!(effects().is_empty());
}

#[test]
fn the_search_finds_the_pages_and_rows_by_the_words_people_use() {
    use crate::pages::system::appearance::{
        DARK_MODE_KEY, ICON_THEME_KEY, THEME_SOURCE_KEY, THEMES_LINK_ID, WALLPAPER_KEY,
    };
    use crate::search::{SearchIndex, Target};
    let model = gnome_model();
    let pages = pages();
    let index = SearchIndex::build(&pages, &model);
    let has = |query: &str, expected: &dyn Fn(&Target) -> bool| {
        let found = index.search(query, 5);
        assert!(
            found.iter().any(|result| expected(&result.target)),
            "{query}: {:?}",
            found
                .iter()
                .map(|result| (&result.title, &result.target))
                .collect::<Vec<_>>()
        );
    };
    let row = |page: &'static str, id: &'static str| move |target: &Target| matches!(target, Target::Row { page: p, row: r } if *p == page && r == id);
    let page = |id: &'static str| move |target: &Target| matches!(target, Target::Page { page: p } if *p == id);
    has("dark mode", &row("appearance", DARK_MODE_KEY));
    // The colour source (wallpaper colours or the accent), by its title and by Android's words.
    for query in ["colour source", "color source", "basic colours"] {
        has(query, &row("appearance", THEME_SOURCE_KEY));
    }
    has("icon theme", &row("appearance/themes", ICON_THEME_KEY));
    // The image is chosen in the Wallpaper section of the Appearance page; the Themes section leads to the subpage.
    has("wallpaper", &row("appearance", WALLPAPER_KEY));
    has("cursor theme", &row("appearance", THEMES_LINK_ID));
    has("time zone", &row("region/datetime", "region/datetime/zone"));
    has("device name", &row("about", "about/device-name"));
    has("empty trash", &row("privacy", "privacy/empty-trash"));
    has(
        "do not disturb",
        &row("notifications", "/org/hyperde/shell/do-not-disturb"),
    );
    has("browser", &page("apps"));
    has("picture", &row("users", "users/picture"));
    // The options GNOME Settings has and this system cannot serve are found, and the row says why (a banner under
    // it): the search never answers with nothing.
    has("camera", &row("privacy", "privacy/camera"));
    has("microphone", &row("privacy", "privacy/microphone"));
    has("location services", &row("privacy", "privacy/location"));
    has("thunderbolt", &row("privacy", "privacy/thunderbolt"));
    // GNOME's USB protection, Privacy screen and Device security answer too, each with its reason.
    has("usb protection", &row("privacy", "privacy/usb-protection"));
    has("usbguard", &row("privacy", "privacy/usb-protection"));
    has("privacy screen", &row("privacy", "privacy/privacy-screen"));
    has(
        "device security",
        &row("privacy", "privacy/device-security"),
    );
    has("secure boot", &row("privacy", "privacy/device-security"));
    has(
        "connectivity checking",
        &row("privacy", "privacy/connectivity"),
    );
    has("usage statistics", &row("privacy", "privacy/diagnostics"));
    has(
        "removable media",
        &row("apps", "apps/default/removable-media"),
    );
    has(
        "application permissions",
        &row("apps", "apps/default/permissions"),
    );
    has(
        "week numbers",
        &row("region/datetime", "region/datetime/week-numbers"),
    );
    has(
        "automatic time zone",
        &row("region/datetime", "region/datetime/automatic-zone"),
    );
    has("os type", &row("about", "about/os-type"));
}

#[test]
fn every_row_of_an_unavailable_section_says_why_and_is_read_only() {
    let all = pages();
    let find = |page: &str, id: &str| {
        all.iter()
            .find(|spec| spec.id == page)
            .and_then(|spec| spec.row(id))
            .unwrap_or_else(|| panic!("{page}: {id}"))
            .clone()
    };
    for (id, _, _, reason) in privacy::UNAVAILABLE {
        let row = find("privacy", id);
        assert_eq!(row.read_only, Some(reason), "{id}");
        assert!(reason.len() > 30, "{id}: a reason is a sentence");
        assert!(matches!(row.kind, RowKind::Info(_)), "{id}");
        assert!(row.placed_keys().is_empty(), "{id} switches nothing");
    }
    for (id, _, _, reason) in apps::UNAVAILABLE {
        let row = find("apps", id);
        assert_eq!(row.read_only, Some(reason), "{id}");
        assert!(reason.len() > 30, "{id}: a reason is a sentence");
    }
}
