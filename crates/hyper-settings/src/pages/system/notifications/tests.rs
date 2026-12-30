// hyper-shell, no QML counterpart: the Notifications page's tests (docs/SETTINGS.md section 5.3, test codes K, RO and
// L): the list of applications from desktop entries and the applications hyper-shell.lua has settings for, and the
// rows' bindings and reasons.
//
// Owner: settings-system.

use std::fs;

use hypertk::dconf::Variant;

use super::*;
use crate::data::KeyRef;
use crate::page::{Binding, RowKind};
use crate::pages::system::support::{gnome_model, string_list};
use crate::services::{ServiceConfig, Services};
use crate::testing::tmp_dir;

fn write_entry(dir: &std::path::Path, file: &str, name: &str, extra: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join(file),
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\n{extra}"),
    )
    .unwrap();
}

#[test]
fn an_application_with_settings_in_hyper_shell_lua_shows_its_stored_values() {
    // `old-app` has no desktop entry: it is in the list because hyper-shell.lua has settings for it.
    let dir = tmp_dir("notifications-children");
    let services = Services::new(ServiceConfig::headless(&dir), None);
    let desk = crate::testing::LuaDesk::new("notifications-children-desk", false);
    desk.write(
        "hyper-shell.lua",
        "hypershell.config{ notifications = { apps = { [\"old-app\"] = { enable = true } } } }\n",
    );
    let store = desk.store();
    let apps = apps_of(&services, &store);
    assert_eq!(
        apps.iter().map(|app| app.id.as_str()).collect::<Vec<_>>(),
        ["old-app"]
    );
    // The schema's defaults (on, but the message content on the lock screen: off).
    for (key, _, _) in APP_KEYS {
        assert_eq!(
            app_setting(&store, "old-app", key),
            key != "details-in-lock-screen",
            "{key}"
        );
    }
    // A value stored for that application (and for no other) is read back for it.
    store
        .value_at(
            APPLICATION_SCHEMA,
            "/org/gnome/desktop/notifications/application/old-app/",
            "show-banners",
        )
        .expect("the per-application key")
        .set(Variant::Boolean(false))
        .expect("the write");
    assert!(!app_setting(&store, "old-app", "show-banners"));
    assert!(app_setting(&store, "old-app", "show-in-lock-screen"));
    assert!(app_setting(&store, "other-app", "show-banners"));
    assert!(!app_setting(&store, "other-app", "details-in-lock-screen"));
    assert_eq!(
        app_key_path("old-app", "show-banners"),
        "/org/gnome/desktop/notifications/application/old-app/show-banners"
    );
    // The write went to the application's table of hyper-shell.lua.
    let main = desk.read("hyper-shell.lua");
    assert!(main.contains("show_banners = false"), "{main}");
}

#[test]
fn the_per_application_settings_are_the_ones_gnome_settings_shows() {
    let model = gnome_model();
    let relocatable = model
        .relocatable(APPLICATION_SCHEMA)
        .expect("the relocatable schema of one application");
    for (key, _, _) in APP_KEYS {
        let info = relocatable
            .keys
            .iter()
            .find(|info| info.name == key)
            .unwrap_or_else(|| panic!("{key} is not in the relocatable schema"));
        assert_eq!(info.value_type.as_str(), "b", "{key}");
        // On by default, but the message content on the lock screen (GNOME's schema, `details-in-lock-screen`).
        assert_eq!(
            info.default,
            Variant::Boolean(key != "details-in-lock-screen"),
            "{key}"
        );
    }
    let titles: Vec<&str> = APP_KEYS.iter().map(|(_, title, _)| *title).collect();
    assert_eq!(
        titles,
        [
            "Notifications",
            "Banners",
            "Lock screen",
            "Message content on the lock screen"
        ]
    );
}

#[test]
fn settings_ids_are_lower_case_with_dashes() {
    assert_eq!(
        canonical_id("org.gnome.Nautilus.desktop"),
        "org-gnome-nautilus"
    );
    assert_eq!(canonical_id("My_App 2.desktop"), "my-app-2");
    assert_eq!(canonical_id("plain"), "plain");
}

#[test]
fn applications_are_the_entries_that_notify_and_the_children_of_the_list() {
    let dir = tmp_dir("notifications-apps");
    let config = ServiceConfig::headless(&dir);
    let applications = config.data_dirs[0].join("applications");
    write_entry(
        &applications,
        "org.example.Chat.desktop",
        "Chat",
        "X-GNOME-UsesNotifications=true\n",
    );
    write_entry(&applications, "silent.desktop", "Silent", "");
    write_entry(
        &applications,
        "no.desktop",
        "Says no",
        "X-GNOME-UsesNotifications=false\n",
    );
    write_entry(
        &applications,
        "hidden.desktop",
        "Hidden chat",
        "X-GNOME-UsesNotifications=true\nHidden=true\n",
    );
    write_entry(&applications, "mailer.desktop", "mailer", "");
    let services = Services::new(config, None);
    let xdg = xdg_dirs(&services);
    let catalog = AppCatalog::scan(&applications::application_dirs(&xdg), None);
    // `mailer` is a child of the list (named by its entry), `old-app` is one nobody has an entry for, and `chat` is
    // `org-example-chat`'s duplicate under another name: not repeated.
    let children = vec![
        "mailer".to_owned(),
        "old-app".to_owned(),
        "org-example-chat".to_owned(),
    ];
    let apps = notification_apps(&catalog, &children);
    let summary: Vec<(&str, &str)> = apps
        .iter()
        .map(|app| (app.id.as_str(), app.name.as_str()))
        .collect();
    assert_eq!(
        summary,
        [
            ("org-example-chat", "Chat"),
            ("mailer", "mailer"),
            ("old-app", "old-app")
        ]
    );
    // Without children only the entries that say so.
    let apps = notification_apps(&catalog, &[]);
    assert_eq!(apps.len(), 1);
}

#[test]
fn the_page_edits_do_not_disturb_and_gnomes_settings_which_the_shell_reads() {
    let page = page();
    assert_eq!(page.id, "notifications");
    assert_eq!(page.category, "notifications");
    let dnd = page.row(DO_NOT_DISTURB_KEY).expect("do not disturb");
    assert!(matches!(&dnd.binding, Binding::Key(key) if key.path() == DO_NOT_DISTURB_KEY));
    assert_eq!(dnd.read_only, None);
    // GNOME's two switches and the list of applications are editable: the shell reads them (core/gnome_settings.rs).
    for key in [SHOW_BANNERS_KEY, SHOW_IN_LOCK_SCREEN_KEY] {
        let row = page.row(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(row.read_only, None, "{key}");
        assert!(matches!(&row.binding, Binding::Key(placed) if placed.path() == key));
    }
    let apps = page
        .row("notifications/apps")
        .expect("the applications row");
    assert!(matches!(apps.kind, RowKind::Custom(_)));
    assert_eq!(apps.read_only, None);
    let placed: Vec<String> = page
        .placed_keys()
        .iter()
        .map(|key| key.path().to_owned())
        .collect();
    assert_eq!(
        placed,
        [
            DO_NOT_DISTURB_KEY,
            SHOW_BANNERS_KEY,
            SHOW_IN_LOCK_SCREEN_KEY,
        ]
    );
    // Do not disturb is a toggle card: its first row is the switch, the card's content is the note row, which places
    // no key and has no condition of its own (the card shows it while the switch is on).
    let card = page
        .sections
        .iter()
        .find(|section| section.rows.iter().any(|row| row.id == DND_CONTENT_ID))
        .expect("the card's section");
    assert!(card.toggle_card);
    assert_eq!(card.rows[0].id, DO_NOT_DISTURB_KEY);
    let content = page.row(DND_CONTENT_ID).expect("the card's content");
    assert!(matches!(content.kind, RowKind::Note(_)));
    assert_eq!(content.visible_when, None);
    // The shell plays no notification sounds: there is no sound alerts switch.
    assert!(
        APP_KEYS
            .iter()
            .all(|(key, _, _)| *key != "enable-sound-alerts")
    );
}

#[test]
fn the_keys_exist_with_gnomes_types_and_the_relocatable_schema_has_the_per_app_keys() {
    let model = gnome_model();
    for (key, kind) in [
        (DO_NOT_DISTURB_KEY, "b"),
        (SHOW_BANNERS_KEY, "b"),
        (SHOW_IN_LOCK_SCREEN_KEY, "b"),
    ] {
        let info = model
            .key(&KeyRef::new(key))
            .unwrap_or_else(|| panic!("{key} is not in the model"));
        assert_eq!(info.value_type.as_str(), kind, "{key}");
    }
    let relocatable = model
        .relocatable(APPLICATION_SCHEMA)
        .expect("the relocatable schema of one application");
    for name in [
        "enable",
        "show-banners",
        "show-in-lock-screen",
        "details-in-lock-screen",
    ] {
        assert!(
            relocatable.keys.iter().any(|key| key.name == name),
            "{name}"
        );
    }
}

#[test]
fn string_lists_are_read_from_array_values() {
    let list = Variant::string_array(&["a", "b"]);
    assert_eq!(string_list(&list), ["a", "b"]);
    assert!(string_list(&Variant::Boolean(true)).is_empty());
}
