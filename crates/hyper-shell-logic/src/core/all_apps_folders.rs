// Ported from hyper-shell (Apache-2.0):
//   Core/js/allAppsFolders.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: an app item is `AppItem` and a folder of all apps a `Resolved` (`HomeItems.allAppsFolders()`); a grid entry is
// the `GridEntry` struct whose `item` holds the fields the JS spreads from the item (for a folder: `id` is the key,
// `name`, `sort_key` and `launched` are the folder's); `compare` is an optional `&dyn Fn(&Ranked, &Ranked) -> Ordering`;
// strings compare by UTF-16 code unit as in JS.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::home_items::Resolved;
use super::launch_order::{self, Ranked, Times};
use crate::app_drawer::apps_model::AppItem;
use crate::js::{cmp_utf16, normalize_text};

// All apps with folders. Android's all apps has none (it is alphabetical); here the folders made in all apps (an app
// dropped on another, Launcher3's FolderIcon and FolderInfo, AOSP android17-qpr2-release) come first, before the apps,
// the most recently used first (Core/js/launchOrder.js: a folder's time is set as it is made and at every launch of one
// of its apps), by name among equal times. The apps in them leave the main list. A search does not use this: it finds
// every app, those in folders too, and shows no folders.

// Lower case without accents, as Modules/AppDrawer/appsModel.js normalize sorts the apps.
pub fn normalize(text: &str) -> String {
    normalize_text(text)
}

fn lower(id: &str) -> String {
    id.to_lowercase()
}

// The app ids that are in the folders (and in lower case, so that a spelling of another case still counts).
pub fn hidden_apps(folders: &[Resolved]) -> HashSet<String> {
    let mut hidden = HashSet::new();
    for folder in folders {
        for entry in &folder.entries {
            if !entry.app.is_empty() {
                hidden.insert(entry.app.clone());
                hidden.insert(lower(&entry.app));
            }
        }
    }
    hidden
}

/// What a grid entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryType {
    App,
    Folder,
}

impl EntryType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Folder => "folder",
        }
    }
}

/// An entry of all apps' grid, each with a unique key (its delegate's identity).
///
/// An app entry is `{ type: "app", key: its id, ...the item }`; a folder `{ type: "folder", key: "folder:" + its id,
/// id: the same key, folderId, name, sortKey, apps: the app items in it, itemIds: their item ids, launched }`.
#[derive(Debug, Clone, PartialEq)]
pub struct GridEntry {
    pub entry_type: EntryType,
    pub key: String,
    /// The item (an app); for a folder its `id` is the key and its `name`, `sort_key` and `launched` the folder's.
    pub item: AppItem,
    pub folder_id: String,
    pub apps: Vec<AppItem>,
    pub item_ids: Vec<String>,
}

impl GridEntry {
    pub fn id(&self) -> &str {
        &self.item.id
    }

    pub fn name(&self) -> &str {
        &self.item.name
    }

    pub fn sort_key(&self) -> &str {
        &self.item.sort_key
    }

    pub fn launched(&self) -> f64 {
        self.item.launched
    }

    /// An app entry made of an item: `{ type: "app", key: its id, ...the item }`.
    pub fn app(item: &AppItem) -> Self {
        Self {
            entry_type: EntryType::App,
            key: item.id.clone(),
            item: item.clone(),
            folder_id: String::new(),
            apps: Vec::new(),
            item_ids: Vec::new(),
        }
    }
}

/// How two entries compare by name and time.
pub type Order<'a> = &'a dyn Fn(&Ranked, &Ranked) -> Ordering;

// apps: appsModel.js items ({ id, name, sortKey, launched, entry, ... }); folders: HomeItems.allAppsFolders() ({ id,
// name, entries: [{ id, kind, app }] }); compare: Launch.compare (by launched, then sortKey, then id); times:
// Settings.appsLaunched, for the folders' own times.
// The result: each app in no folder as { type: "app", key: id, ...the item }, and each folder with at least one
// installed app as { type: "folder", key: "folder:" + folder id, id: the same key, folderId, name, sortKey, apps: the
// app items of its entries in order, itemIds: their item ids, launched }; the folders first, then the apps, each
// sorted by compare, then key. A folder's sortKey is its name's (untitled, its last installed app's), its launched
// Launch.folderTime's.
pub fn with_folders(
    apps: &[AppItem],
    folders: &[Resolved],
    compare: Option<Order>,
    times: &Times,
) -> Vec<GridEntry> {
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (index, app) in apps.iter().enumerate() {
        by_id.insert(app.id.clone(), index);
        by_id.entry(lower(&app.id)).or_insert(index);
    }
    let hidden = hidden_apps(folders);
    let mut entries: Vec<GridEntry> = Vec::new();
    for app in apps {
        if !hidden.contains(&app.id) && !hidden.contains(&lower(&app.id)) {
            entries.push(GridEntry::app(app));
        }
    }
    for folder in folders {
        let mut members: Vec<&AppItem> = Vec::new();
        let mut item_ids: Vec<String> = Vec::new();
        for entry in &folder.entries {
            if let Some(&index) = by_id
                .get(&entry.app)
                .or_else(|| by_id.get(&lower(&entry.app)))
            {
                members.push(&apps[index]);
                item_ids.push(entry.id.clone());
            }
        }
        let Some(last) = members.last() else {
            continue;
        };
        let key = format!("folder:{}", folder.id);
        let mut sort_key = normalize(&folder.name);
        if sort_key.is_empty() {
            sort_key = if last.sort_key.is_empty() {
                normalize(&last.name)
            } else {
                last.sort_key.clone()
            };
        }
        let app_times: Vec<f64> = members.iter().map(|member| member.launched).collect();
        entries.push(GridEntry {
            entry_type: EntryType::Folder,
            key: key.clone(),
            item: AppItem {
                id: key,
                name: folder.name.clone(),
                sort_key,
                launched: launch_order::folder_time(times, &folder.id, &app_times),
                ..AppItem::default()
            },
            folder_id: folder.id.clone(),
            apps: members.into_iter().cloned().collect(),
            item_ids,
        });
    }
    let by_name = |a: &Ranked, b: &Ranked| cmp_utf16(a.sort_key, b.sort_key);
    let order: Order = compare.unwrap_or(&by_name);
    entries.sort_by(|a, b| {
        if a.entry_type != b.entry_type {
            return if a.entry_type == EntryType::Folder {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let ranked = |entry: &GridEntry| -> (f64, String) {
            (entry.launched(), entry.sort_key().to_string())
        };
        let (launched_a, sort_a) = ranked(a);
        let (launched_b, sort_b) = ranked(b);
        let by_name = order(
            &Ranked {
                id: "",
                sort_key: &sort_a,
                launched: launched_a,
            },
            &Ranked {
                id: "",
                sort_key: &sort_b,
                launched: launched_b,
            },
        );
        by_name.then_with(|| cmp_utf16(&a.key, &b.key))
    });
    entries
}

#[cfg(test)]
mod tests {
    use super as all_apps_folders;
    use super::{AppItem, Ordering, Ranked, Resolved, Times};
    use crate::core::launch_order as launch;
    use crate::js::cmp_utf16;
    use std::collections::BTreeMap;

    fn app(id: &str, name: &str) -> AppItem {
        AppItem {
            id: id.to_string(),
            name: name.to_string(),
            sort_key: name.to_lowercase(),
            ..AppItem::default()
        }
    }

    fn compare_apps(a: &Ranked, b: &Ranked) -> Ordering {
        cmp_utf16(a.sort_key, b.sort_key).then_with(|| cmp_utf16(a.id, b.id))
    }

    fn apps() -> Vec<AppItem> {
        vec![
            app("firefox", "Firefox"),
            app("gimp", "GIMP"),
            app("inkscape", "Inkscape"),
            app("org.kde.konsole", "Konsole"),
            app("mpv", "mpv"),
        ]
    }

    fn folder(id: &str, name: &str, members: &[(&str, &str)]) -> Resolved {
        Resolved {
            id: id.to_string(),
            name: name.to_string(),
            entries: members
                .iter()
                .map(|(entry, app)| Resolved {
                    id: entry.to_string(),
                    app: app.to_string(),
                    ..Resolved::default()
                })
                .collect(),
            ..Resolved::default()
        }
    }

    fn keys(entries: &[all_apps_folders::GridEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.key.as_str()).collect()
    }

    #[test]
    fn members_hidden_and_folder_sorted_by_name() {
        let folders = [folder("4", "Graphics", &[("5", "gimp"), ("6", "inkscape")])];
        let entries =
            all_apps_folders::with_folders(&apps(), &folders, Some(&compare_apps), &Times::new());
        assert_eq!(
            keys(&entries),
            ["folder:4", "firefox", "org.kde.konsole", "mpv"]
        );
        let folder = &entries[0];
        assert_eq!(folder.entry_type.as_str(), "folder");
        assert_eq!(folder.id(), "folder:4");
        assert_eq!(folder.folder_id, "4");
        let ids: Vec<&str> = folder.apps.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, ["gimp", "inkscape"]);
        assert_eq!(folder.item_ids, ["5", "6"]);
        assert_eq!(entries[1].entry_type.as_str(), "app");
        assert_eq!(entries[1].name(), "Firefox", "an app keeps its fields");
    }

    // The folders come before the apps, by name among themselves (an untitled one by its last app).
    #[test]
    fn folders_first_by_name() {
        let folders = [
            folder("4", "Zebra", &[("5", "mpv")]),
            folder("7", "", &[("8", "gimp")]),
            folder("9", "Office", &[("10", "inkscape")]),
        ];
        let entries =
            all_apps_folders::with_folders(&apps(), &folders, Some(&compare_apps), &Times::new());
        assert_eq!(
            keys(&entries),
            [
                "folder:7",
                "folder:9",
                "folder:4",
                "firefox",
                "org.kde.konsole"
            ]
        );
    }

    // In launch order: a folder's own time (set as it is made) wins over its apps' latest; without one, the latest.
    #[test]
    fn folders_in_launch_order() {
        let times: BTreeMap<&str, f64> = BTreeMap::from([
            ("firefox", 300.0),
            ("mpv", 900.0),
            ("org.kde.konsole", 100.0),
        ]);
        let launched: Vec<AppItem> = apps()
            .into_iter()
            .map(|item| AppItem {
                launched: times.get(item.id.as_str()).copied().unwrap_or(0.0),
                ..item
            })
            .collect();
        let two_folders = [
            folder("4", "", &[("5", "mpv"), ("6", "gimp")]),
            folder("11", "", &[("12", "inkscape")]),
        ];
        let own: Times = [
            ("folder:4".to_string(), 200.0),
            ("folder:11".to_string(), 500.0),
        ]
        .into_iter()
        .collect();
        let by_own_time =
            all_apps_folders::with_folders(&launched, &two_folders, Some(&launch::compare), &own);
        assert_eq!(
            keys(&by_own_time),
            ["folder:11", "folder:4", "firefox", "org.kde.konsole"]
        );
        let by_latest_app = all_apps_folders::with_folders(
            &launched,
            &two_folders,
            Some(&launch::compare),
            &Times::new(),
        );
        assert_eq!(
            keys(&by_latest_app),
            ["folder:4", "folder:11", "firefox", "org.kde.konsole"],
            "mpv's 900 over nothing"
        );
    }

    #[test]
    fn folder_of_uninstalled_apps_is_left_out() {
        let folders = [folder("4", "Gone", &[("5", "nothing")])];
        assert_eq!(
            all_apps_folders::with_folders(&apps(), &folders, Some(&compare_apps), &Times::new())
                .len(),
            apps().len()
        );
    }

    #[test]
    fn stable_keys_on_equal_names() {
        let folders = [
            folder("4", "Tools", &[("5", "gimp")]),
            folder("13", "Tools", &[("14", "mpv")]),
        ];
        let entries =
            all_apps_folders::with_folders(&apps(), &folders, Some(&compare_apps), &Times::new());
        assert_eq!(
            keys(&entries)[..2],
            ["folder:13", "folder:4"],
            "the same name: by key"
        );
    }

    #[test]
    fn hidden_apps_ignore_case() {
        let hidden = all_apps_folders::hidden_apps(&[folder("1", "", &[("", "Org.Kde.Konsole")])]);
        assert!(hidden.contains("org.kde.konsole"));
        let entries = all_apps_folders::with_folders(
            &apps(),
            &[folder("1", "T", &[("2", "Org.Kde.Konsole")])],
            Some(&compare_apps),
            &Times::new(),
        );
        assert_eq!(
            entries
                .iter()
                .filter(|entry| entry.key == "org.kde.konsole")
                .count(),
            0
        );
    }

    #[test]
    fn without_folders() {
        let entries =
            all_apps_folders::with_folders(&apps(), &[], Some(&compare_apps), &Times::new());
        let expected: Vec<String> = apps().iter().map(|entry| entry.id.clone()).collect();
        assert_eq!(
            keys(&entries),
            expected.iter().map(String::as_str).collect::<Vec<_>>()
        );
    }
}
