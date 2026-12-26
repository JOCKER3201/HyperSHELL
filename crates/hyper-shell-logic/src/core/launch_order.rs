// Ported from hyper-shell (Apache-2.0):
//   Core/js/launchOrder.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: `times` is a `BTreeMap<String, f64>` (the keys are not ordered in the model, and a dconf dictionary is not
// either); `Number(x) || 0` is `nan_to_zero`; `keyOf` is an optional `&dyn Fn(&str) -> String`; the objects `compare`
// takes (`{ id, sortKey, launched }`) are `Ranked`.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::home_items::{Kind, Resolved};
use crate::js::cmp_utf16;

// The order of the most recently launched apps first: all apps lists its folders (before its apps) and its apps so,
// and a folder its apps (at its top left, and in its icon's preview). Launcher3 sorts all apps by name and keeps a
// folder's order as placed; here the apps the user starts most recently come first, as Android's overview puts the
// most recent task first. Only launches through the shell count (all apps, the dock, the desktop, folders, an app's
// menu actions).
//
// times: { "<desktop entry id>": ms since the epoch of the last launch, "folder:<id>": the same for a folder of all
// apps } (Settings.appsLaunched). An app never launched has time 0 and comes after the others.

/// The last launch of each app and of each folder of all apps (`Settings.appsLaunched`), in ms since the epoch.
pub type Times = BTreeMap<String, f64>;

/// The key an app is known by, given its id (the desktop entry's id).
pub type KeyOf<'a> = &'a dyn Fn(&str) -> String;

fn lower(id: &str) -> String {
    id.to_lowercase()
}

fn nan_to_zero(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value }
}

// When an app was last launched: by its id as given, else in lower case, else under the key keyOf gives it (the
// desktop entry's id); 0 never.
pub fn time_of(times: &Times, app_id: &str, key_of: Option<KeyOf>) -> f64 {
    if app_id.is_empty() {
        return 0.0;
    }
    if let Some(exact) = times.get(app_id).or_else(|| times.get(&lower(app_id))) {
        return nan_to_zero(*exact);
    }
    if let Some(key_of) = key_of {
        let key = key_of(app_id);
        if let Some(keyed) = times.get(&key).or_else(|| times.get(&lower(&key))) {
            return nan_to_zero(*keyed);
        }
    }
    0.0
}

// When a folder of all apps was last used: its own time (set as it is made and at every launch of one of its apps),
// else the latest of its apps' times.
pub fn folder_time(times: &Times, folder_id: &str, app_times: &[f64]) -> f64 {
    if let Some(own) = times.get(&format!("folder:{folder_id}")) {
        return nan_to_zero(*own);
    }
    app_times.iter().fold(0.0, |latest, time| latest.max(*time))
}

// A folder's entries ({ app, ... }), the most recently launched first; those launched at the same time, and those never
// launched, keep their order.
pub fn sort_entries(entries: &[Resolved], times: &Times, key_of: Option<KeyOf>) -> Vec<Resolved> {
    let mut timed: Vec<(f64, &Resolved)> = entries
        .iter()
        .map(|entry| {
            (
                if entry.kind == Kind::App {
                    time_of(times, &entry.app, key_of)
                } else {
                    0.0
                },
                entry,
            )
        })
        .collect();
    // A stable sort keeps the index order among equal times.
    timed.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    timed.into_iter().map(|(_, entry)| entry.clone()).collect()
}

/// What `compare` looks at of an app (or of a folder in all apps).
#[derive(Debug, Clone, Copy)]
pub struct Ranked<'a> {
    pub id: &'a str,
    pub sort_key: &'a str,
    /// An entry's time (0 when it has none).
    pub launched: f64,
}

// For all apps: the most recently launched first (launched: an entry's time), by name among equal times (sortKey, then
// id, as Modules/AppDrawer/appsModel.js compares).
pub fn compare(a: &Ranked, b: &Ranked) -> Ordering {
    if a.launched != b.launched {
        return b
            .launched
            .partial_cmp(&a.launched)
            .unwrap_or(Ordering::Equal);
    }
    cmp_utf16(a.sort_key, b.sort_key).then_with(|| cmp_utf16(a.id, b.id))
}

// times with appId launched at now, and with it the folders of all apps holding it (folderIds); a new object.
pub fn recorded(times: &Times, app_id: &str, folder_ids: &[&str], now: f64) -> Times {
    let mut next = times.clone();
    if !app_id.is_empty() {
        next.insert(app_id.to_string(), now);
    }
    for folder_id in folder_ids {
        next.insert(format!("folder:{folder_id}"), now);
    }
    next
}

#[cfg(test)]
mod tests {
    use super as launch;
    use super::{Kind, Resolved, Times};

    fn times(pairs: &[(&str, f64)]) -> Times {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), *value))
            .collect()
    }

    fn app_entry(app: &str) -> Resolved {
        Resolved {
            kind: Kind::App,
            app: app.to_string(),
            ..Resolved::default()
        }
    }

    #[test]
    fn time_of() {
        let times = times(&[("org.kde.Dolphin", 500.0), ("firefox", 300.0)]);
        assert_eq!(launch::time_of(&times, "org.kde.Dolphin", None), 500.0);
        assert_eq!(
            launch::time_of(&times, "Firefox", None),
            300.0,
            "in lower case"
        );
        assert_eq!(
            launch::time_of(&times, "brave", None),
            0.0,
            "never launched"
        );
        let key_of = |id: &str| {
            if id == "dolphin" {
                "org.kde.Dolphin".to_string()
            } else {
                id.to_string()
            }
        };
        assert_eq!(
            launch::time_of(&times, "dolphin", Some(&key_of)),
            500.0,
            "by the entry's id"
        );
        assert_eq!(launch::time_of(&Times::new(), "firefox", None), 0.0);
    }

    #[test]
    fn folder_time() {
        assert_eq!(
            launch::folder_time(&times(&[("folder:3", 50.0)]), "3", &[100.0, 200.0]),
            50.0,
            "its own time first"
        );
        assert_eq!(
            launch::folder_time(&times(&[("folder:3", 0.0)]), "3", &[100.0, 200.0]),
            0.0,
            "an own time of 0 too"
        );
        assert_eq!(
            launch::folder_time(&Times::new(), "3", &[100.0, 200.0]),
            200.0,
            "else its apps' latest"
        );
        assert_eq!(launch::folder_time(&Times::new(), "3", &[]), 0.0);
    }

    #[test]
    fn sort_entries_keeps_the_order_among_equals() {
        let entries: Vec<Resolved> = ["a", "b", "c", "d"]
            .iter()
            .map(|app| app_entry(app))
            .collect();
        let sorted = launch::sort_entries(&entries, &times(&[("c", 20.0), ("d", 10.0)]), None);
        let apps: Vec<&str> = sorted.iter().map(|entry| entry.app.as_str()).collect();
        assert_eq!(apps, ["c", "d", "a", "b"]);
    }

    #[test]
    fn compare() {
        struct Item(&'static str, &'static str, f64);
        let mut items = [
            Item("b", "beta", 0.0),
            Item("a", "alpha", 0.0),
            Item("z", "zulu", 50.0),
            Item("y", "yankee", 90.0),
        ];
        items.sort_by(|a, b| {
            launch::compare(
                &launch::Ranked {
                    id: a.0,
                    sort_key: a.1,
                    launched: a.2,
                },
                &launch::Ranked {
                    id: b.0,
                    sort_key: b.1,
                    launched: b.2,
                },
            )
        });
        let ids: Vec<&str> = items.iter().map(|item| item.0).collect();
        assert_eq!(ids, ["y", "z", "a", "b"], "launched first, then by name");
    }

    #[test]
    fn recorded() {
        let before = times(&[("a", 1.0)]);
        let after = launch::recorded(&before, "b", &["4", "7"], 99.0);
        assert_eq!(
            after,
            times(&[
                ("a", 1.0),
                ("b", 99.0),
                ("folder:4", 99.0),
                ("folder:7", 99.0)
            ])
        );
        assert_eq!(before, times(&[("a", 1.0)]), "a new object");
    }

    // A folder made now counts as used now (no app with it).
    #[test]
    fn folder_used() {
        assert_eq!(
            launch::recorded(&times(&[("a", 1.0)]), "", &["9"], 70.0),
            times(&[("a", 1.0), ("folder:9", 70.0)])
        );
    }
}
