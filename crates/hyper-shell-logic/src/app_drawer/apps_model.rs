// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/appsModel.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: a desktop entry is `DesktopEntry` and an item `AppItem` (`launched` is a number, 0 when the item has no time);
// `normalize` is `crate::js::normalize_text`, which needs no `String.prototype.normalize`; `section` takes the sort key
// of the item or entry; grid entries are `GridEntry`; `zone_cell` makes a `drag_targets::AllAppsCell`.

use std::cmp::Ordering;

use crate::core::all_apps_folders::{self, EntryType, GridEntry};
use crate::core::drag_targets::AllAppsCell;
use crate::core::home_items::{Kind, Resolved};
use crate::core::launch_order::{self, Times};
use crate::geometry::{Point, Rect};
use crate::js::{cmp_utf16, normalize_text, words};

// The apps all apps shows: the desktop entries that are meant to be seen, the most recently launched first and by name
// after them (Core/js/launchOrder.js; Launcher3 sorts all apps by name), searched by name, generic name and keywords;
// with the folders made in all apps (Core/js/allAppsFolders.js) before them while nothing is searched. The dock's pins
// are no longer here: they are items of Core/HomeItems.qml.

// Lower case without accents, so that "cafe" finds "Café".
pub fn normalize(text: &str) -> String {
    normalize_text(text)
}

/// A desktop entry (id, name, genericName, keywords, noDisplay and the icon).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DesktopEntry {
    pub id: String,
    pub name: String,
    pub generic_name: String,
    pub keywords: Vec<String>,
    pub no_display: bool,
    pub icon: String,
}

/// An app of all apps: the entry with the texts it is sorted and searched by.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppItem {
    pub id: String,
    pub name: String,
    pub sort_key: String,
    pub generic_name: String,
    pub keywords: Vec<String>,
    /// Each item keeps its entry for launching.
    pub entry: Option<DesktopEntry>,
    /// When the app was last launched (0: never), set by `list_entries`.
    pub launched: f64,
}

// entries: desktop entries (id, name, genericName, keywords, noDisplay). The result is sorted by name; an entry that
// is not meant to be shown, has no name or repeats an id is left out. Each item keeps its entry for launching.
pub fn build(entries: &[DesktopEntry]) -> Vec<AppItem> {
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut items = Vec::new();
    for entry in entries {
        if entry.no_display || entry.name.is_empty() || seen.contains(entry.id.as_str()) {
            continue;
        }
        // `seen[entry.id]` is truthy only for an id that was seen; the empty id is a key like any other.
        seen.insert(&entry.id);
        items.push(AppItem {
            id: entry.id.clone(),
            name: entry.name.clone(),
            sort_key: normalize(&entry.name),
            generic_name: normalize(&entry.generic_name),
            keywords: entry
                .keywords
                .iter()
                .map(|keyword| normalize(keyword))
                .filter(|keyword| !keyword.is_empty())
                .collect(),
            entry: Some(entry.clone()),
            launched: 0.0,
        });
    }
    items.sort_by(compare);
    items
}

pub fn compare(a: &AppItem, b: &AppItem) -> Ordering {
    cmp_utf16(&a.sort_key, &b.sort_key).then_with(|| cmp_utf16(&a.id, &b.id))
}

// How well one search term matches a text: its start is best, the start of a word next, anywhere last; 0 for none.
fn text_score(text: &str, term: &str, start: u32, word: u32, anywhere: u32) -> u32 {
    if text.is_empty() {
        return 0;
    }
    if text.starts_with(term) {
        return start;
    }
    if text.contains(&format!(" {term}")) || text.contains(&format!("-{term}")) {
        return word;
    }
    if text.contains(term) { anywhere } else { 0 }
}

// How well an item matches one term, by the best of its name (the most), generic name and keywords; 0 for no match.
fn term_score(item: &AppItem, term: &str) -> u32 {
    let mut best = text_score(&item.sort_key, term, 100, 80, 60);
    best = best.max(text_score(&item.generic_name, term, 40, 35, 30));
    for keyword in &item.keywords {
        best = best.max(text_score(keyword, term, 25, 22, 20));
    }
    best
}

// The items matching every word of the query, best first, alphabetical among equals. An empty query is every item.
pub fn filter(items: &[AppItem], query: &str) -> Vec<AppItem> {
    let normalized = normalize(query);
    let terms = words(&normalized);
    if terms.is_empty() {
        return items.to_vec();
    }
    let whole = terms.join(" ");
    let mut scored: Vec<(u32, &AppItem)> = Vec::new();
    for item in items {
        let mut score = 0;
        for term in &terms {
            let term_value = term_score(item, term);
            if term_value == 0 {
                score = 0;
                break;
            }
            score += term_value;
        }
        if score > 0 {
            if item.sort_key == whole {
                score += 50;
            }
            scored.push((score, item));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| compare(a.1, b.1)));
    scored.into_iter().map(|(_, item)| item.clone()).collect()
}

// The letter an item's name starts under, "#" for a digit or a symbol.
pub fn section(sort_key: &str) -> String {
    let letter = sort_key
        .chars()
        .next()
        .map(|first| first.to_uppercase().collect::<String>())
        .unwrap_or_default();
    if letter.chars().any(|c| c.is_ascii_uppercase()) {
        letter
    } else {
        "#".to_string()
    }
}

// What the grid shows (each entry with a unique key, its delegate's identity): without a query the folders of all apps
// first, then the apps that are in no folder, each the most recently used first (times, Settings.appsLaunched;
// Launch.compare; AllAppsFolders.withFolders); with one the apps matching it, best
// first, those in folders too, and no folders (a search finds every app, as Launcher3's does).
//   items    build()'s items
//   folders  HomeItems.allAppsFolders(): [{ id, name, entries: [{ id, kind, app }] }]
// An app entry is { type: "app", key: its id, ...the item }; a folder { type: "folder", key: "folder:" + its id, id:
// the same key, folderId, name, sortKey, apps: the app items in it, itemIds: their item ids }.
pub fn list_entries(
    items: &[AppItem],
    folders: &[Resolved],
    query: &str,
    times: &Times,
) -> Vec<GridEntry> {
    if !normalize(query).is_empty() {
        return filter(items, query).iter().map(GridEntry::app).collect();
    }
    let launched: Vec<AppItem> = items
        .iter()
        .map(|item| AppItem {
            launched: launch_order::time_of(times, &item.id, None),
            ..item.clone()
        })
        .collect();
    let by_launch =
        |a: &launch_order::Ranked, b: &launch_order::Ranked| launch_order::compare(a, b);
    all_apps_folders::with_folders(&launched, folders, Some(&by_launch), times)
}

/// What a folder's preview draws of an app: `{ id: the item id, kind: "app", app, iconName, name }`.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewItem {
    pub id: String,
    pub kind: Kind,
    pub app: String,
    pub icon_name: String,
    pub name: String,
}

// The app entries a folder's preview draws (Widgets/AppIcon.qml folderItems, ClippedFolderIconLayoutRule):
// [{ id: the item id, kind: "app", app, iconName, name }].
pub fn folder_preview(entry: Option<&GridEntry>) -> Vec<PreviewItem> {
    let Some(entry) = entry else {
        return Vec::new();
    };
    entry
        .apps
        .iter()
        .enumerate()
        .map(|(index, app)| PreviewItem {
            id: entry.item_ids.get(index).cloned().unwrap_or_default(),
            kind: Kind::App,
            app: app.id.clone(),
            icon_name: app
                .entry
                .as_ref()
                .map(|entry| entry.icon.clone())
                .unwrap_or_default(),
            name: app.name.clone(),
        })
        .collect()
}

/// What Core/DragController.qml begin() takes for an entry lifted from all apps.
#[derive(Debug, Clone, PartialEq)]
pub struct DragItem {
    pub id: String,
    pub kind: Kind,
    pub app: String,
    pub name: String,
    pub items: Vec<PreviewItem>,
}

// What Core/DragController.qml begin() takes for an entry lifted from all apps: an app has no item yet (id ""; the drop
// makes one, as Launcher3 makes a WorkspaceItemInfo of an AppInfo dragged from all apps), a folder is its item.
pub fn drag_item(entry: Option<&GridEntry>) -> Option<DragItem> {
    let entry = entry?;
    if entry.entry_type == EntryType::Folder {
        return Some(DragItem {
            id: entry.folder_id.clone(),
            kind: Kind::Folder,
            app: String::new(),
            name: entry.name().to_string(),
            items: folder_preview(Some(entry)),
        });
    }
    Some(DragItem {
        id: String::new(),
        kind: Kind::App,
        app: entry.id().to_string(),
        name: entry.name().to_string(),
        items: Vec::new(),
    })
}

// An entry as a cell of the "allApps" drop zone (Core/js/dragTargets.js): id is the app id of an app, the folder id of
// a folder; rect and iconCenter in the screen's px.
pub fn zone_cell(entry: &GridEntry, rect: Rect, icon_center: Point) -> AllAppsCell {
    let folder = entry.entry_type == EntryType::Folder;
    AllAppsCell {
        id: if folder {
            entry.folder_id.clone()
        } else {
            entry.id().to_string()
        },
        kind: if folder { Kind::Folder } else { Kind::App },
        app: if folder {
            String::new()
        } else {
            entry.id().to_string()
        },
        folder_id: if folder {
            entry.folder_id.clone()
        } else {
            String::new()
        },
        rect,
        icon_center: Some(icon_center),
        icon_size: None,
    }
}

/// The indices of the grid's cells that show at least partly; `last` is below `first` for none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleRange {
    pub first: i64,
    pub last: i64,
}

// The indices of the grid's cells that show at least partly: the list scrolled to contentY (from originY) in a view
// height high, rows of cellHeight with `columns` cells. { first, last }, last < first for none.
pub fn visible_range(
    content_y: f64,
    origin_y: f64,
    height: f64,
    cell_height: f64,
    columns: i32,
    count: i32,
) -> VisibleRange {
    if count <= 0 || cell_height <= 0.0 || columns <= 0 || height <= 0.0 {
        return VisibleRange { first: 0, last: -1 };
    }
    let top = 0.0_f64.max(content_y - origin_y);
    let first_row = (top / cell_height).floor();
    let last_row = ((top + height) / cell_height).ceil() - 1.0;
    let columns = f64::from(columns);
    let count = f64::from(count);
    VisibleRange {
        first: count.min(first_row * columns) as i64,
        last: (count - 1.0).min((last_row + 1.0) * columns - 1.0) as i64,
    }
}

// Whether a pointer's press, dragged from (fromX, fromY) to (x, y), has gone past the touch slop on either axis: a
// mouse dragging an icon starts its drag there, without a long press or a popup (Launcher3's CustomEventsTouchHandler
// shouldStartMouseDrag, DragOptions.isMouseDrag).
pub fn starts_mouse_drag(from_x: f64, from_y: f64, x: f64, y: f64, slop: f64) -> bool {
    (x - from_x).abs() > slop || (y - from_y).abs() > slop
}

#[cfg(test)]
mod tests {
    use super as apps;
    use super::{AppItem, DesktopEntry, DragItem, PreviewItem, VisibleRange};
    use crate::core::all_apps_folders::GridEntry;
    use crate::core::drag_targets::AllAppsCell;
    use crate::core::home_items::{Kind, Resolved};
    use crate::core::launch_order::Times;
    use crate::geometry::{Point, Rect};

    fn entry(id: &str, name: &str) -> DesktopEntry {
        DesktopEntry {
            id: id.to_string(),
            name: name.to_string(),
            ..DesktopEntry::default()
        }
    }

    fn entry_of(id: &str, name: &str, generic_name: &str, keywords: &[&str]) -> DesktopEntry {
        DesktopEntry {
            generic_name: generic_name.to_string(),
            keywords: keywords.iter().map(ToString::to_string).collect(),
            ..entry(id, name)
        }
    }

    fn entries() -> Vec<DesktopEntry> {
        vec![
            entry("org.zeta", "Zeta Player"),
            entry_of("firefox", "Firefox", "Web Browser", &["Internet", "WWW"]),
            DesktopEntry {
                no_display: true,
                ..entry("hidden", "Hidden Helper")
            },
            entry("cafe", "Café"),
            entry("alpha", "alpha tool"),
            entry("dup", "Duplicate"),
            entry("dup", "Duplicate again"),
            entry("nameless", ""),
            entry_of("konsole", "Konsole", "Terminal", &["shell", "prompt"]),
            entry_of("chrome", "Chromium", "Web Browser", &[]),
        ]
    }

    fn ids(items: &[AppItem]) -> Vec<&str> {
        items.iter().map(|item| item.id.as_str()).collect()
    }

    fn keys(entries: &[GridEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.key.as_str()).collect()
    }

    fn folder(id: &str, name: &str, members: &[(&str, &str)]) -> Resolved {
        Resolved {
            id: id.to_string(),
            name: name.to_string(),
            entries: members
                .iter()
                .map(|(entry, app)| Resolved {
                    id: entry.to_string(),
                    kind: Kind::App,
                    app: app.to_string(),
                    ..Resolved::default()
                })
                .collect(),
            ..Resolved::default()
        }
    }

    fn internet() -> Resolved {
        folder("7", "Internet", &[("8", "firefox"), ("9", "chrome")])
    }

    #[test]
    fn build_sorts_and_skips() {
        let items = apps::build(&entries());
        assert_eq!(
            ids(&items),
            [
                "alpha", "cafe", "chrome", "dup", "firefox", "konsole", "org.zeta"
            ]
        );
    }

    #[test]
    fn empty_query_is_everything() {
        let items = apps::build(&entries());
        assert_eq!(apps::filter(&items, "  ").len(), items.len());
    }

    #[test]
    fn search_by_name() {
        let items = apps::build(&entries());
        assert_eq!(ids(&apps::filter(&items, "fire")), ["firefox"]);
        // Accents and case do not matter.
        assert_eq!(ids(&apps::filter(&items, "CAFE")), ["cafe"]);
        assert_eq!(ids(&apps::filter(&items, "café")), ["cafe"]);
    }

    #[test]
    fn search_by_generic_name_and_keywords() {
        let items = apps::build(&entries());
        assert_eq!(ids(&apps::filter(&items, "terminal")), ["konsole"]);
        assert_eq!(ids(&apps::filter(&items, "prom")), ["konsole"]);
        assert_eq!(ids(&apps::filter(&items, "www")), ["firefox"]);
    }

    #[test]
    fn name_matches_before_generic_name() {
        // "web": both are Web Browsers by generic name, so alphabetical; an app named for it comes first.
        let mut all = entries();
        all.push(entry("webapp", "Web Notes"));
        let items = apps::build(&all);
        assert_eq!(
            ids(&apps::filter(&items, "web")),
            ["webapp", "chrome", "firefox"]
        );
    }

    #[test]
    fn every_word_must_match() {
        let items = apps::build(&entries());
        assert_eq!(ids(&apps::filter(&items, "web fire")), ["firefox"]);
        assert_eq!(apps::filter(&items, "fire nothing").len(), 0);
    }

    #[test]
    fn start_of_name_before_middle() {
        let items = apps::build(&[
            entry("a", "Zebra Chrome"),
            entry("b", "Chrome Zebra"),
            entry("c", "Archrome"),
        ]);
        assert_eq!(ids(&apps::filter(&items, "chrome")), ["b", "a", "c"]);
    }

    #[test]
    fn section() {
        let items = apps::build(&[
            entry("a", "Zed"),
            entry("b", "3D Viewer"),
            entry("c", "Émile"),
        ]);
        let sections: Vec<String> = items
            .iter()
            .map(|item| apps::section(&item.sort_key))
            .collect();
        assert_eq!(sections, ["#", "E", "Z"]);
    }

    // Nothing launched yet: the folders of all apps first, then the apps by name; a folder's apps leave the list; a
    // search finds every app and no folder.
    #[test]
    fn list_entries_with_folders() {
        let items = apps::build(&entries());
        let folders = [internet()];
        let list = apps::list_entries(&items, &folders, "", &Times::new());
        assert_eq!(
            keys(&list),
            ["folder:7", "alpha", "cafe", "dup", "konsole", "org.zeta"]
        );
        let folder = &list[0];
        assert_eq!(folder.entry_type.as_str(), "folder");
        assert_eq!(folder.folder_id, "7");
        let apps_of: Vec<&str> = folder.apps.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(apps_of, ["firefox", "chrome"]);
        assert_eq!(list[1].entry_type.as_str(), "app");
        // Keys are unique: the grid's delegates keep their identity.
        let unique: std::collections::HashSet<&str> =
            list.iter().map(|entry| entry.key.as_str()).collect();
        assert_eq!(unique.len(), list.len());
        let found = apps::list_entries(&items, &folders, "web", &Times::new());
        assert_eq!(keys(&found), ["chrome", "firefox"]);
        assert!(found.iter().all(|entry| entry.entry_type.as_str() == "app"));
        assert_eq!(
            apps::list_entries(&items, &[], "", &Times::new()).len(),
            items.len()
        );
    }

    // The folders first (by their own time), then the launched apps, the most recent first, then the others by name.
    #[test]
    fn list_entries_in_launch_order() {
        let items = apps::build(&entries());
        let times: Times = [("konsole", 300.0), ("dup", 500.0), ("folder:7", 400.0)]
            .iter()
            .map(|(key, time)| (key.to_string(), *time))
            .collect();
        let list = apps::list_entries(&items, &[internet()], "", &times);
        assert_eq!(
            keys(&list),
            ["folder:7", "dup", "konsole", "alpha", "cafe", "org.zeta"]
        );
    }

    #[test]
    fn section_of_a_folder() {
        let items = apps::build(&entries());
        let list = apps::list_entries(
            &items,
            &[folder("3", "Web", &[("4", "firefox")])],
            "",
            &Times::new(),
        );
        let found = list
            .iter()
            .find(|entry| entry.entry_type.as_str() == "folder")
            .unwrap();
        assert_eq!(apps::section(found.sort_key()), "W", "by its name");
    }

    #[test]
    fn folder_preview() {
        let items = apps::build(&[
            DesktopEntry {
                icon: "alpha-icon".to_string(),
                ..entry("a", "Alpha")
            },
            entry("b", "Beta"),
        ]);
        let list = apps::list_entries(
            &items,
            &[folder("5", "", &[("6", "b"), ("7", "a")])],
            "",
            &Times::new(),
        );
        assert_eq!(list.len(), 1);
        let preview = |id: &str, app: &str, icon_name: &str, name: &str| PreviewItem {
            id: id.to_string(),
            kind: Kind::App,
            app: app.to_string(),
            icon_name: icon_name.to_string(),
            name: name.to_string(),
        };
        assert_eq!(
            apps::folder_preview(Some(&list[0])),
            [
                preview("6", "b", "", "Beta"),
                preview("7", "a", "alpha-icon", "Alpha")
            ]
        );
        // An untitled folder sorts by its last app, the one it was made on.
        assert_eq!(list[0].sort_key(), "alpha");
        assert_eq!(apps::folder_preview(None), []);
    }

    // An app lifted from all apps has no item yet (the drop makes one); a folder is its item.
    #[test]
    fn drag_item() {
        let items = apps::build(&[entry("a", "Alpha"), entry("b", "Beta")]);
        let app = &apps::list_entries(&items, &[], "", &Times::new())[0];
        assert_eq!(
            apps::drag_item(Some(app)),
            Some(DragItem {
                id: String::new(),
                kind: Kind::App,
                app: "a".to_string(),
                name: "Alpha".to_string(),
                items: Vec::new()
            })
        );
        let folder = &apps::list_entries(
            &items,
            &[folder("12", "Pair", &[("13", "a"), ("14", "b")])],
            "",
            &Times::new(),
        )[0];
        let lifted = apps::drag_item(Some(folder)).unwrap();
        assert_eq!(lifted.id, "12");
        assert_eq!(lifted.kind, Kind::Folder);
        assert_eq!(lifted.name, "Pair");
        let lifted_apps: Vec<&str> = lifted.items.iter().map(|item| item.app.as_str()).collect();
        assert_eq!(lifted_apps, ["a", "b"]);
        assert_eq!(apps::drag_item(None), None);
    }

    // The drop zone's cells: an app by its app id, a folder by its folder id (Core/js/dragTargets.js).
    #[test]
    fn zone_cell() {
        let items = apps::build(&[entry("a", "Alpha"), entry("b", "Beta")]);
        let app = &apps::list_entries(&items, &[], "", &Times::new())[0];
        assert_eq!(
            apps::zone_cell(
                app,
                Rect::new(10.0, 20.0, 100.0, 120.0),
                Point::new(60.0, 50.0)
            ),
            AllAppsCell {
                id: "a".to_string(),
                kind: Kind::App,
                app: "a".to_string(),
                folder_id: String::new(),
                rect: Rect::new(10.0, 20.0, 100.0, 120.0),
                icon_center: Some(Point::new(60.0, 50.0)),
                icon_size: None,
            }
        );
        let list = apps::list_entries(
            &items,
            &[folder("3", "F", &[("4", "a")])],
            "",
            &Times::new(),
        );
        let folder = list
            .iter()
            .find(|entry| entry.entry_type.as_str() == "folder")
            .unwrap();
        let cell = apps::zone_cell(folder, Rect::new(0.0, 0.0, 1.0, 1.0), Point::new(0.0, 0.0));
        assert_eq!(cell.id, "3");
        assert_eq!(cell.kind, Kind::Folder);
        assert_eq!(cell.folder_id, "3");
        assert_eq!(cell.app, "");
    }

    #[test]
    fn visible_range() {
        let range = |first, last| VisibleRange { first, last };
        // Rows of 100 px, 4 columns, a view 250 px high.
        assert_eq!(
            apps::visible_range(0.0, 0.0, 250.0, 100.0, 4, 30),
            range(0, 11)
        );
        // Scrolled 150 px: rows 1 (half) to 3 (part).
        assert_eq!(
            apps::visible_range(150.0, 0.0, 250.0, 100.0, 4, 30),
            range(4, 15)
        );
        // The end of the list.
        assert_eq!(
            apps::visible_range(600.0, 0.0, 250.0, 100.0, 4, 30),
            range(24, 29)
        );
        // A list that starts above its origin (a top margin).
        assert_eq!(
            apps::visible_range(-20.0, -20.0, 100.0, 100.0, 4, 30),
            range(0, 3)
        );
        assert!(apps::visible_range(0.0, 0.0, 250.0, 100.0, 4, 0).last < 0);
    }

    // A mouse drags an icon once past the slop on either axis (CustomEventsTouchHandler.shouldStartMouseDrag).
    #[test]
    fn starts_mouse_drag() {
        assert!(!apps::starts_mouse_drag(0.0, 0.0, 8.0, 0.0, 8.0));
        assert!(apps::starts_mouse_drag(0.0, 0.0, 9.0, 0.0, 8.0));
        assert!(!apps::starts_mouse_drag(0.0, 0.0, 7.0, -7.0, 8.0));
        assert!(apps::starts_mouse_drag(10.0, 10.0, 10.0, 1.0, 8.0));
    }
}
