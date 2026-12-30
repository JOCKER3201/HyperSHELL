// hyper-shell, no QML counterpart: the Privacy and security page's tests (docs/SETTINGS.md section 5.13, test codes K
// and L): the rows' bindings and options against the keys' types, the history file, the snackbar texts.
//
// Owner: settings-system.

use std::collections::HashSet;
use std::fs;

use super::*;
use crate::page::{Binding, ControlSpec, RowKind};
use crate::pages::system::support::gnome_model;
use crate::testing::tmp_dir;

#[test]
fn the_page_has_the_contracts_rows_in_order() {
    let page = page();
    assert_eq!(page.id, "privacy");
    assert_eq!(page.category, "privacy");
    let ids: Vec<&str> = page.rows().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            REMEMBER_RECENT_KEY,
            RECENT_AGE_KEY,
            "privacy/clear-history",
            REMOVE_TRASH_KEY,
            REMOVE_TEMP_KEY,
            OLD_FILES_AGE_KEY,
            "privacy/empty-trash",
            "privacy/delete-temporary",
            "privacy/location",
            "privacy/camera",
            "privacy/microphone",
            "privacy/diagnostics",
            "privacy/thunderbolt",
            "privacy/usb-protection",
            "privacy/privacy-screen",
            "privacy/device-security",
            "privacy/connectivity"
        ]
    );
    // The screen lock is on the Power and lock page, not here; the actions confirm before they delete anything.
    assert!(
        page.rows()
            .all(|row| !row.id.contains("/idle/") && !row.id.contains("lock"))
    );
    for id in [
        "privacy/clear-history",
        "privacy/empty-trash",
        "privacy/delete-temporary",
    ] {
        match &page.row(id).unwrap().kind {
            RowKind::Action { confirm, .. } => assert!(confirm.is_some(), "{id} confirms"),
            other => panic!("{id}: {other:?}"),
        }
    }
    // The section of the files says that only the home trash is touched.
    let footer = page
        .sections
        .iter()
        .find(|section| section.title == Some("Trash and temporary files"))
        .and_then(|section| section.footer)
        .expect("a footer");
    assert!(footer.contains("home directory"), "{footer}");
}

fn options(page: &PageSpec, key: &str) -> Vec<ChoiceOption> {
    match &page.row(key).unwrap().control {
        ControlSpec::Kind(ControlKind::Dropdown { options }) => options.clone(),
        other => panic!("{key}: {other:?}"),
    }
}

#[test]
fn the_dropdowns_offer_the_contracts_values() {
    let page = page();
    let history: Vec<(Variant, String)> = options(&page, RECENT_AGE_KEY)
        .into_iter()
        .map(|option| (option.value, option.label))
        .collect();
    assert_eq!(
        history,
        [
            (Variant::Int32(1), "1 day".to_owned()),
            (Variant::Int32(7), "7 days".to_owned()),
            (Variant::Int32(30), "30 days".to_owned()),
            (Variant::Int32(-1), "Forever".to_owned()),
        ]
    );
    let ages: Vec<u32> = options(&page, OLD_FILES_AGE_KEY)
        .iter()
        .filter_map(|option| match option.value {
            Variant::Uint32(days) => Some(days),
            _ => None,
        })
        .collect();
    assert_eq!(ages, [1, 2, 3, 4, 5, 6, 7, 14, 30]);
}

#[test]
fn conditions_follow_the_switches() {
    let page = page();
    assert_eq!(
        page.row(RECENT_AGE_KEY).unwrap().enabled_when,
        Some(Condition::True(KeyRef::new(REMEMBER_RECENT_KEY)))
    );
    assert_eq!(
        page.row(OLD_FILES_AGE_KEY).unwrap().enabled_when,
        Some(Condition::Any(vec![
            Condition::True(KeyRef::new(REMOVE_TRASH_KEY)),
            Condition::True(KeyRef::new(REMOVE_TEMP_KEY))
        ]))
    );
}

#[test]
fn every_key_is_placed_once_and_the_shell_keys_exist_with_their_types() {
    let page = page();
    let keys: Vec<String> = page
        .placed_keys()
        .iter()
        .map(|key| key.path().to_owned())
        .collect();
    let unique: HashSet<&String> = keys.iter().collect();
    assert_eq!(keys.len(), unique.len(), "{keys:?}");
    // None of the shell's keys (the lock is Power and lock's), the 5 of GNOME's privacy schema.
    assert_eq!(
        keys.iter()
            .filter(|key| key.starts_with("/org/hyperde/shell/"))
            .count(),
        0
    );
    assert_eq!(
        keys.iter()
            .filter(|key| key.starts_with("/org/gnome/"))
            .count(),
        5
    );
    // GNOME's keys, when the model has them.
    let model = gnome_model();
    for (key, kind) in [
        (REMEMBER_RECENT_KEY, "b"),
        (RECENT_AGE_KEY, "i"),
        (REMOVE_TRASH_KEY, "b"),
        (REMOVE_TEMP_KEY, "b"),
        (OLD_FILES_AGE_KEY, "u"),
    ] {
        let info = model
            .key(&KeyRef::new(key))
            .unwrap_or_else(|| panic!("{key}"));
        assert_eq!(info.value_type.as_str(), kind, "{key}");
        if let (Binding::Key(_), ControlSpec::Kind(ControlKind::Dropdown { options })) = (
            &page.row(key).unwrap().binding,
            &page.row(key).unwrap().control,
        ) {
            for option in options {
                info.validate(&option.value)
                    .unwrap_or_else(|error| panic!("{key}: {:?}: {error}", option.value));
            }
        }
    }
}

#[test]
fn the_history_file_is_deleted_and_its_absence_reported() {
    let dir = tmp_dir("privacy-history");
    assert!(!clear_recent_files(&dir).unwrap(), "nothing to clear");
    fs::write(recent_files_path(&dir), "<xbel/>").unwrap();
    assert_eq!(recent_files_path(&dir), dir.join("recently-used.xbel"));
    assert!(clear_recent_files(&dir).unwrap());
    assert!(!recent_files_path(&dir).exists());
    // Another file of the directory stays.
    fs::write(dir.join("other"), "x").unwrap();
    fs::write(recent_files_path(&dir), "<xbel/>").unwrap();
    clear_recent_files(&dir).unwrap();
    assert!(dir.join("other").exists());
}

#[test]
fn the_snackbar_says_what_was_deleted() {
    assert_eq!(
        report_text("the trash", Report::default()),
        "There was nothing to delete in the trash"
    );
    assert_eq!(
        report_text(
            "the trash",
            Report {
                removed: 1,
                failed: 0
            }
        ),
        "Deleted 1 item from the trash"
    );
    assert_eq!(
        report_text(
            "the temporary files",
            Report {
                removed: 5,
                failed: 2
            }
        ),
        "Deleted 5 items from the temporary files; 2 could not be deleted"
    );
}
