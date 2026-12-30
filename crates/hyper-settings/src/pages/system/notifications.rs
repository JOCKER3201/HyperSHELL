// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NotificationsTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Notifications on this system (docs/SETTINGS.md section 5.3). Do not disturb is the shell's own
// key, drawn as DMS's toggle card (the switch heads a card whose content shows while it is on). GNOME's banner and lock
// screen settings, global and per application, are editable: the shell reads them (core/gnome_settings.rs) for its
// pop-ups, its notification store and its lock screen. They are keys of `hyper-shell.lua` now (`notifications.*`,
// per application `notifications.apps.<id>.*`). Per application the page shows what the shell uses of what GNOME
// Settings shows (notifications, banners, lock screen, message content on the lock screen): the shell plays no
// notification sounds, so there is no sound alerts switch. The applications are those whose desktop entries say they
// send notifications and those `hyper-shell.lua` has settings for. The switches under Notifications are disabled while
// it is off, as in GNOME Settings. DMS's per-app rules, history and sounds are not
// ported (the shell's notification service has its own).
//
// Owner: settings-system.

use std::rc::Rc;
use std::sync::Arc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo};
use hypertk_svc_desktop::{AppCatalog, applications};

use crate::controls::{Control, Kit, ListRowSpec, Placement};
use crate::data::Store;
use crate::page::{PageContext, PageSpec, RowSpec, SectionSpec};
use crate::pages::system::apps::xdg_dirs;
use crate::pages::system::support::{constant, state_of};
use crate::services::Services;

pub const DO_NOT_DISTURB_KEY: &str = "/org/hyperde/shell/do-not-disturb";
pub const SHOW_BANNERS_KEY: &str = "/org/gnome/desktop/notifications/show-banners";
pub const SHOW_IN_LOCK_SCREEN_KEY: &str = "/org/gnome/desktop/notifications/show-in-lock-screen";
/// GNOME's registry of applications with notification settings: not a setting of this desktop (the page lists the
/// applications from their desktop entries and from `hyper-shell.lua`).
pub const APPLICATION_CHILDREN_KEY: &str = "/org/gnome/desktop/notifications/application-children";
/// The relocatable schema of one application's settings and the directory its instances live under.
pub const APPLICATION_SCHEMA: &str = "org.gnome.desktop.notifications.application";
pub const APPLICATION_DIR: &str = "/org/gnome/desktop/notifications/application/";

/// The id and the text of the toggle card's content: the row that shows while Do not disturb is on.
pub const DND_CONTENT_ID: &str = "notifications/dnd-content";
pub const DND_CONTENT: &str = "Do not disturb is on: new notifications do not pop up. They wait in the shade until you turn it off.";

/// The page `notifications`.
pub fn page() -> PageSpec {
    PageSpec::new(
        "notifications",
        "notifications",
        "Notifications",
        "notifications",
    )
    .hint("Do not disturb, apps")
    .keywords(&[
        "do not disturb",
        "dnd",
        "banners",
        "popups",
        "alerts",
        "lock screen",
        "notification",
    ])
    // DMS's toggle card (`SettingsToggleCard`): the header row with the switch, and the card's content, which shows
    // while the switch is on.
    .section(
        SectionSpec::untitled(vec![
            RowSpec::key(DO_NOT_DISTURB_KEY, "Do not disturb")
                .summary("Notifications are kept quietly in the shade instead of popping up.")
                .icon("do_not_disturb_on"),
            RowSpec::note(DND_CONTENT_ID, DND_CONTENT),
        ])
        .toggle_card(),
    )
    .section(SectionSpec::new(
        "Notifications",
        vec![
            RowSpec::key(SHOW_BANNERS_KEY, "Show banners")
                .summary("New notifications pop up on the screen. Off: they are only kept in the shade.")
                .icon("web_asset"),
            RowSpec::key(SHOW_IN_LOCK_SCREEN_KEY, "Show on the lock screen")
                .summary("The lock screen lists notifications. Each application can still be switched off below.")
                .icon("lock"),
        ],
    ))
    .section(SectionSpec::new(
        "Applications",
        vec![
            RowSpec::custom("notifications/apps", "Applications", &[], build_apps).icon("apps"),
        ],
    ))
}

// ---------------------------------------------------------------------------------------------------------------------
// The applications

/// An application that sends notifications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationApp {
    /// The id of its settings: the desktop file id without `.desktop`, lower case, other characters as `-`.
    pub id: String,
    /// The application's name (its desktop entry's, else the id).
    pub name: String,
}

/// The id GNOME names an application's settings by (`org.example.App.desktop` → `org-example-app`).
pub fn canonical_id(desktop_id: &str) -> String {
    desktop_id
        .strip_suffix(".desktop")
        .unwrap_or(desktop_id)
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The applications of the list: every desktop entry that says `X-GNOME-UsesNotifications=true`, and every application
/// with settings in `children` (`hyper-shell.lua`'s `notifications.apps`; named by its entry when one has that id), by
/// name.
pub fn notification_apps(catalog: &AppCatalog, children: &[String]) -> Vec<NotificationApp> {
    let mut apps: Vec<NotificationApp> = catalog
        .entries
        .values()
        .filter(|entry| {
            !entry.hidden
                && entry
                    .raw
                    .get("X-GNOME-UsesNotifications")
                    .map(String::as_str)
                    == Some("true")
        })
        .map(|entry| NotificationApp {
            id: canonical_id(&entry.id),
            name: entry.name.clone(),
        })
        .collect();
    for child in children {
        if apps.iter().any(|app| &app.id == child) {
            continue;
        }
        let name = catalog
            .entries
            .values()
            .find(|entry| canonical_id(&entry.id) == *child)
            .map_or_else(|| child.clone(), |entry| entry.name.clone());
        apps.push(NotificationApp {
            id: child.clone(),
            name,
        });
    }
    apps.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    apps.dedup_by(|a, b| a.id == b.id);
    apps
}

/// The applications of the system now.
pub fn apps_of(services: &Services, store: &Store) -> Vec<NotificationApp> {
    let xdg = xdg_dirs(services);
    let catalog: Arc<AppCatalog> = Arc::new(AppCatalog::scan(
        &applications::application_dirs(&xdg),
        None,
    ));
    notification_apps(&catalog, &store.notification_app_ids())
}

struct AppsList {
    item: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl Control for AppsList {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// What the page shows for an application, in GNOME Settings' order: the key of the relocatable schema, the row's title
/// and the name of the switch's part (`Control::parts`: one per application, in the order of the applications). Every
/// key's default but the message content's is on, which is what an application without a stored value has.
pub const APP_KEYS: [(&str, &str, &str); 4] = [
    ("enable", "Notifications", "enable"),
    ("show-banners", "Banners", "banners"),
    ("show-in-lock-screen", "Lock screen", "lock-screen"),
    (
        "details-in-lock-screen",
        "Message content on the lock screen",
        "content",
    ),
];

/// The path of an application's key in the relocatable schema.
pub fn app_key_path(app_id: &str, key: &str) -> String {
    format!("{APPLICATION_DIR}{app_id}/{key}")
}

/// An application's setting now: its stored value, else the schema's default (`true` when the schema has none).
pub fn app_setting(store: &Store, app_id: &str, key: &str) -> bool {
    store
        .value_at(
            APPLICATION_SCHEMA,
            &format!("{APPLICATION_DIR}{app_id}/"),
            key,
        )
        .is_none_or(|value| value.value().get().as_bool().unwrap_or(true))
}

/// The switch of one application's key: it shows the stored value (the schema's default while unset) and writes the
/// other one; `enabled` says whether it takes input.
fn app_toggle(
    kit: &Kit,
    context: &Rc<PageContext>,
    app: &NotificationApp,
    key: &str,
    enabled: Memo<bool>,
) -> Item {
    let value = context.store.value_at(
        APPLICATION_SCHEMA,
        &format!("{APPLICATION_DIR}{}/", app.id),
        key,
    );
    let default = key != "details-in-lock-screen";
    let on = {
        let value = value.clone();
        Memo::new(move || {
            value
                .as_ref()
                .is_none_or(|value| value.value().get().as_bool().unwrap_or(default))
        })
    };
    let write = {
        let key = key.to_owned();
        Rc::new(move |on: bool| {
            if let Some(value) = &value
                && let Err(error) = value.set(Variant::Boolean(on))
            {
                log::warn!("settings: {key}: {error}");
            }
        })
    };
    kit.toggle(on, enabled, write)
}

/// Whether one application's key is on now (tracked), the schema's default while unset.
fn app_flag(store: &Store, app_id: &str, key: &str) -> Memo<bool> {
    let value = store.value_at(
        APPLICATION_SCHEMA,
        &format!("{APPLICATION_DIR}{app_id}/"),
        key,
    );
    let default = key != "details-in-lock-screen";
    Memo::new(move || {
        value
            .as_ref()
            .is_none_or(|value| value.value().get().as_bool().unwrap_or(default))
    })
}

fn build_apps(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    struct Found(Vec<NotificationApp>);
    let found = state_of(context, || {
        Found(apps_of(&context.services, &context.store))
    });
    let kit = Kit::new(context);
    let text = constant(match found.0.len() {
        0 => "No applications".to_owned(),
        1 => "1 application".to_owned(),
        count => format!("{count} applications"),
    });
    if found.0.is_empty() {
        let item = kit.empty_state(
            "notifications",
            constant("No application has asked to send notifications yet".to_owned()),
        );
        return Rc::new(AppsList {
            item,
            text,
            parts: Vec::new(),
        });
    }
    let mut rows: Vec<Item> = Vec::new();
    let mut parts: Vec<(&'static str, Item)> = Vec::new();
    for app in &found.0 {
        // The switches under "Notifications" take input while it is on; the message content also while the lock screen
        // lists the application (GNOME Settings greys them the same way).
        let enable = app_flag(&context.store, &app.id, "enable");
        let lock_screen = app_flag(&context.store, &app.id, "show-in-lock-screen");
        for (index, (key, title, suffix)) in APP_KEYS.iter().enumerate() {
            let enabled = {
                let (enable, lock_screen) = (enable.clone(), lock_screen.clone());
                let key = *key;
                Memo::new(move || match key {
                    "enable" => true,
                    "details-in-lock-screen" => enable.get() && lock_screen.get(),
                    _ => enable.get(),
                })
            };
            let switch = app_toggle(&kit, context, app, key, enabled.clone());
            // One part per application and setting, named by the setting, in the order of the applications.
            parts.push((suffix, switch.clone()));
            let (icon, title, hint) = if index == 0 {
                ("notifications", app.name.clone(), (*title).to_owned())
            } else {
                (
                    "subdirectory_arrow_right",
                    (*title).to_owned(),
                    String::new(),
                )
            };
            rows.push(kit.list_row(ListRowSpec {
                icon: Some(constant(icon.to_owned())),
                title: constant(title),
                hint: constant(hint),
                trailing: vec![switch],
                on_click: None,
                selected: constant(false),
                enabled,
            }));
        }
    }
    Rc::new(AppsList {
        item: kit.group(constant(rows)),
        text,
        parts,
    })
}

#[cfg(test)]
mod tests;
