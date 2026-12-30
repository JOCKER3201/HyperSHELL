// hyper-shell, no QML counterpart: the Desktop pages' tests (docs/SETTINGS.md sections 13.4 and 13.5): the pages and
// their order, the placement of the shell's keys (16 on these pages), the rows' shapes, and what the page-level logic
// does with keys.
//
// Owner: settings-desktop.

use super::*;
use crate::controls::{ControlKind, FileKind};
use crate::data::{KeyRef, SchemaModel};
use crate::page::{Binding, Condition, ControlSpec, HubGroup, RowKind, RowSpec};
use crate::registry::LUA_ONLY;
use crate::testing;
use std::collections::{BTreeMap, BTreeSet};

/// The 16 keys of the shell's schemas these pages place (docs/SETTINGS.md sections 5.2 and 13.5): 8 of the root
/// schema, 6 of `screensaver` and 2 of `idle`. The wallpaper's keys are Appearance's, the screen effects' are
/// Accessibility's, the idle policy's are Power and lock's, and the HDR keys of the screen saver are the Displays
/// page's.
const PLACED_HERE: [&str; 16] = [
    "/org/hyperde/shell/pinned-apps",
    "/org/hyperde/shell/home-items",
    "/org/hyperde/shell/apps-launched",
    "/org/hyperde/shell/keyboard-positions",
    "/org/hyperde/shell/keyboard-modes",
    "/org/hyperde/shell/quick-settings",
    "/org/hyperde/shell/screen-record-audio",
    "/org/hyperde/shell/disk-usage-mount",
    "/org/hyperde/shell/screensaver/enabled",
    "/org/hyperde/shell/screensaver/video",
    "/org/hyperde/shell/screensaver/outputs",
    "/org/hyperde/shell/screensaver/wait-for-fullscreen",
    "/org/hyperde/shell/screensaver/gamepad-activity",
    "/org/hyperde/shell/screensaver/manual-control",
    "/org/hyperde/shell/idle/screensaver-ac",
    "/org/hyperde/shell/idle/screensaver-battery",
];

/// The keys of the shell's schemas in the model.
fn shell_keys(model: &SchemaModel) -> BTreeSet<String> {
    model
        .keys()
        .map(|key| key.key.path().to_owned())
        .filter(|path| path.starts_with("/org/hyperde/shell/"))
        .collect()
}

/// How often each key is placed by the pages (rows' bindings, further keys and mirrors).
fn placements(pages: &[crate::page::PageSpec]) -> BTreeMap<String, usize> {
    let mut placed: BTreeMap<String, usize> = BTreeMap::new();
    for page in pages {
        for key in page.placed_keys() {
            *placed.entry(key.path().to_owned()).or_default() += 1;
        }
    }
    placed
}

/// The designed pages of Desktop.
fn designed() -> Vec<crate::page::PageSpec> {
    pages()
}

/// The page of the registry with an id, whichever category it is in.
fn registry_page(id: &str) -> crate::page::PageSpec {
    crate::registry::designed_pages()
        .into_iter()
        .find(|page| page.id == id)
        .unwrap_or_else(|| panic!("{id} is a designed page"))
}

#[test]
fn the_pages_come_in_the_order_of_the_contract() {
    let ids: Vec<&str> = pages().iter().map(|page| page.id).collect();
    assert_eq!(
        ids,
        [
            "desktop/home",
            "desktop/quick-settings",
            "desktop/keyboards",
            "desktop/screensaver",
            "desktop/recording",
            "desktop/session",
            "desktop/background-apps",
            "desktop/screen-sharing",
        ]
    );
}

#[test]
fn every_page_belongs_to_the_category_and_hyperdes_to_its_card() {
    for page in pages() {
        assert_eq!(page.category, "desktop", "{}", page.id);
        assert!(
            !page.title.is_empty() && !page.icon.is_empty(),
            "{}",
            page.id
        );
        if page.rows().any(|row| row.id.starts_with("hyperde:")) {
            assert_eq!(page.hub_group, HubGroup::Named("Session"), "{}", page.id);
        } else {
            assert_eq!(page.hub_group, HubGroup::Main, "{}", page.id);
        }
    }
}

#[test]
fn row_ids_are_unique_within_a_page() {
    for page in pages() {
        let mut seen = BTreeSet::new();
        for row in page.rows() {
            assert!(
                seen.insert(row.id.clone()),
                "{}: row {} twice",
                page.id,
                row.id
            );
        }
    }
}

#[test]
fn the_pages_place_the_16_shell_keys_exactly_once() {
    let model = testing::model();
    let placed = placements(&designed());
    let twice: Vec<&String> = placed
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|(key, _)| key)
        .collect();
    assert!(twice.is_empty(), "placed more than once: {twice:?}");
    // Only the shell's own keys (and HyperDE's, checked below): GNOME's background keys follow the wallpaper through
    // the shell's bridge.
    let (ours, others): (BTreeSet<String>, BTreeSet<String>) = placed
        .keys()
        .filter(|path| !path.starts_with("hyperde:"))
        .cloned()
        .partition(|path| path.starts_with("/org/hyperde/shell/"));
    assert!(others.is_empty(), "{others:?}");
    let expected: BTreeSet<String> = PLACED_HERE.iter().map(|key| (*key).to_owned()).collect();
    assert_eq!(
        ours.difference(&expected).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "keys placed that the contract gives to others"
    );
    assert_eq!(
        expected.difference(&ours).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "keys of section 5.2 no row places"
    );
    assert_eq!(ours.len(), 16);
    let known = shell_keys(&model);
    for key in &ours {
        assert!(known.contains(key), "{key} is not in the shell's schemas");
    }
}

#[test]
fn what_the_other_pages_place_adds_up_to_every_shell_key() {
    // Docs/SETTINGS.md section 13.5: Appearance 9 (the wallpaper's keys among them), Displays 10 (the HDR keys of the
    // video wallpaper and of the screen saver among them), Night Light 5, Notifications 1, Accessibility 4 (the screen
    // effects), Privacy 3, Power and lock 18 (Keep awake and the idle policy among them), Desktop 16, and the six
    // internal keys that only the Lua files hold: 69 keys.
    let elsewhere: [&str; 47] = [
        "/org/hyperde/shell/frame-scale",
        "/org/hyperde/shell/seed-color",
        "/org/hyperde/shell/dark-mode",
        "/org/hyperde/shell/color-scheme",
        "/org/hyperde/shell/theme-source",
        "/org/hyperde/shell/wallpaper",
        "/org/hyperde/shell/draw-wallpaper",
        "/org/hyperde/shell/wallpaper-video/enabled",
        "/org/hyperde/shell/wallpaper-video/video",
        "/org/hyperde/shell/wallpaper-video/outputs",
        "/org/hyperde/shell/displays",
        "/org/hyperde/shell/display-size",
        "/org/hyperde/shell/wallpaper-video/hdr-mode",
        "/org/hyperde/shell/wallpaper-video/hdr-peak-nits",
        "/org/hyperde/shell/wallpaper-video/tone-mapping",
        "/org/hyperde/shell/wallpaper-video/peak-detection",
        "/org/hyperde/shell/screensaver/hdr-mode",
        "/org/hyperde/shell/screensaver/hdr-peak-nits",
        "/org/hyperde/shell/screensaver/tone-mapping",
        "/org/hyperde/shell/screensaver/peak-detection",
        "/org/hyperde/shell/night-light",
        "/org/hyperde/shell/night-light-temperature",
        "/org/hyperde/shell/night-light-schedule",
        "/org/hyperde/shell/night-light-start",
        "/org/hyperde/shell/night-light-end",
        "/org/hyperde/shell/do-not-disturb",
        "/org/hyperde/shell/invert-colors",
        "/org/hyperde/shell/color-correction",
        "/org/hyperde/shell/extra-dim",
        "/org/hyperde/shell/extra-dim-intensity",
        "/org/hyperde/shell/idle/enabled",
        "/org/hyperde/shell/idle/honor-inhibitors",
        "/org/hyperde/shell/idle/dim-ac",
        "/org/hyperde/shell/idle/dim-battery",
        "/org/hyperde/shell/idle/dim-level",
        "/org/hyperde/shell/idle/fade-seconds",
        "/org/hyperde/shell/idle/locked-displays-off",
        "/org/hyperde/shell/idle/lock-ac",
        "/org/hyperde/shell/idle/lock-battery",
        "/org/hyperde/shell/idle/lock-before-suspend",
        "/org/hyperde/shell/idle/displays-off-ac",
        "/org/hyperde/shell/idle/displays-off-battery",
        "/org/hyperde/shell/idle/suspend-ac",
        "/org/hyperde/shell/idle/suspend-battery",
        "/org/hyperde/shell/idle/suspend-action-ac",
        "/org/hyperde/shell/idle/suspend-action-battery",
        "/org/hyperde/shell/keep-awake",
    ];
    let model = testing::model();
    let mut all: BTreeSet<String> = PLACED_HERE.iter().map(|key| (*key).to_owned()).collect();
    all.extend(elsewhere.iter().map(|key| (*key).to_owned()));
    all.extend(LUA_ONLY.iter().map(|key| (*key).to_owned()));
    assert_eq!(all, shell_keys(&model), "the shell's keys and their places");
    assert_eq!(all.len(), 69);
}

#[test]
fn rows_condition_only_on_keys_the_model_knows() {
    fn keys(condition: &Condition, into: &mut Vec<KeyRef>) {
        match condition {
            Condition::True(key)
            | Condition::False(key)
            | Condition::Equals(key, _)
            | Condition::NotEquals(key, _) => into.push(key.clone()),
            Condition::All(list) | Condition::Any(list) => {
                list.iter().for_each(|condition| keys(condition, into));
            }
        }
    }
    let model = testing::model();
    for page in pages() {
        for row in page.rows() {
            let mut used = Vec::new();
            for condition in [&row.visible_when, &row.enabled_when].into_iter().flatten() {
                keys(condition, &mut used);
            }
            for key in used {
                assert!(
                    model.key(&key).is_some(),
                    "{}: {} reads {}, which is not in the model",
                    page.id,
                    row.id,
                    key.path()
                );
            }
        }
        for section in &page.sections {
            let mut used = Vec::new();
            if let Some(condition) = &section.visible_when {
                keys(condition, &mut used);
            }
            for key in used {
                assert!(model.key(&key).is_some(), "{}: {}", page.id, key.path());
            }
        }
    }
}

#[test]
fn every_row_of_a_shell_key_builds_with_the_model() {
    let model = testing::model();
    for page in designed() {
        for row in page.rows() {
            assert!(
                crate::page::row_builds(row, &model),
                "{}: {} is not built",
                page.id,
                row.id
            );
        }
        assert!(page.shows_in(&model), "{}", page.id);
    }
}

#[test]
fn rows_that_need_a_particular_control_have_it() {
    let row = |page: &str, id: &str| -> RowSpec {
        registry_page(page)
            .row(id)
            .cloned()
            .unwrap_or_else(|| panic!("{page} has {id}"))
    };
    let kind = |row: &RowSpec| match &row.control {
        ControlSpec::Kind(kind) => kind.clone(),
        ControlSpec::Auto => panic!("{} has an automatic control", row.id),
    };
    for (page, id) in [
        ("appearance", shell_key!("wallpaper-video/outputs")),
        ("desktop/screensaver", shell_key!("screensaver/outputs")),
    ] {
        assert_eq!(kind(&row(page, id)), ControlKind::OutputPicker, "{id}");
    }
    for (page, id) in [
        ("appearance", shell_key!("wallpaper-video/video")),
        ("desktop/screensaver", shell_key!("screensaver/video")),
    ] {
        assert_eq!(
            kind(&row(page, id)),
            ControlKind::File {
                kind: FileKind::Video
            },
            "{id}"
        );
    }
    assert!(matches!(
        kind(&row("desktop/recording", shell_key!("screen-record-audio"))),
        ControlKind::ButtonGroup { options } if options.len() == 3
    ));
    let disk = row("desktop/recording", shell_key!("disk-usage-mount"));
    assert_eq!(
        kind(&disk),
        ControlKind::Text {
            placeholder: "/".to_owned()
        }
    );
}

#[test]
fn the_reset_rows_are_actions_with_their_confirmations() {
    let resets = [
        ("desktop/home", shell_key!("home-items"), true),
        ("desktop/home", shell_key!("apps-launched"), true),
        ("desktop/quick-settings", shell_key!("quick-settings"), true),
        ("desktop/keyboards", shell_key!("keyboard-positions"), false),
    ];
    for (page, key, confirmed) in resets {
        let page = pages()
            .into_iter()
            .find(|candidate| candidate.id == page)
            .expect("the page");
        let row = page.row(key).unwrap_or_else(|| panic!("{key}"));
        match &row.kind {
            RowKind::Action { confirm, .. } => assert_eq!(confirm.is_some(), confirmed, "{key}"),
            other => panic!("{key} is {other:?}"),
        }
        assert!(matches!(row.binding, Binding::None));
        assert_eq!(row.placed_keys(), [KeyRef::new(key)], "{key}");
    }
}

#[test]
fn rows_gated_on_a_switch_name_it() {
    let find = |page: &str, id: &str| -> RowSpec {
        registry_page(page)
            .row(id)
            .cloned()
            .unwrap_or_else(|| panic!("{page} has {id}"))
    };
    // The screen saver's choices wait for manual control, the idle stages for the idle policy, the extra dim's
    // intensity for extra dim; the video wallpaper's type choice waits for nothing, its rows are shown by it.
    let waits = |row: &RowSpec, key: &str| matches!(&row.enabled_when, Some(Condition::True(own)) if own.path() == key);
    assert!(
        find("appearance", shell_key!("wallpaper-video/enabled"))
            .enabled_when
            .is_none()
    );
    for id in ["outputs", "wait-for-fullscreen", "gamepad-activity"] {
        let row = find(
            "desktop/screensaver",
            &format!("/org/hyperde/shell/screensaver/{id}"),
        );
        assert!(
            waits(&row, "/org/hyperde/shell/screensaver/manual-control"),
            "{id}"
        );
    }
    for id in [
        "dim-ac",
        "dim-battery",
        "dim-level",
        "fade-seconds",
        "honor-inhibitors",
        "lock-ac",
        "lock-battery",
    ] {
        let row = find("power", &format!("/org/hyperde/shell/idle/{id}"));
        assert!(waits(&row, "/org/hyperde/shell/idle/enabled"), "{id}");
    }
    assert!(waits(
        &find("accessibility", shell_key!("extra-dim-intensity")),
        "/org/hyperde/shell/extra-dim"
    ));
}

#[test]
fn the_pages_do_no_background_work_and_no_live_effect() {
    assert!(background().is_empty());
    assert!(effects().is_empty());
}
