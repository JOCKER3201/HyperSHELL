// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/notificationModel.js
// See LICENSES/Apache-2.0.txt.
// Sections, group sizes and the age format follow Android's SystemUI (AOSP android17-qpr2-release,
// statusbar/notification/collection/coordinator/NotifCoordinators.kt, stack/NotificationChildrenContainer.java).
//
// PORT: a notification is the `Entry` struct (the fields the JS reads); a group is `Group`; a row borrows its group
// and entry (`Row<'a>`); the sections, row types, group states and age units are enums with `as_str`; `buildRows`'s
// `state` is a map from a group's key to its `GroupState`; `iconPath` is a `&dyn Fn(&str) -> String`.

use std::cmp::Ordering;
use std::collections::HashMap;

// How notifications are ordered and grouped in the shade, and how their age is told. Pure logic, no QML: the store
// turns its entries into groups with these functions. Sections, group sizes and the age format follow Android's
// SystemUI (statusbar/notification/collection/coordinator/NotifCoordinators.kt, stack/NotificationChildrenContainer.java).

/// The shade's sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Alerting,
    Silent,
}

impl Section {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Alerting => "alerting",
            Self::Silent => "silent",
        }
    }
}

pub const SECTION_ALERTING: Section = Section::Alerting;
pub const SECTION_SILENT: Section = Section::Silent;

// Quickshell's urgency levels, as the freedesktop notification specification numbers them.
pub const URGENCY_LOW: i32 = 0;
pub const URGENCY_NORMAL: i32 = 1;
pub const URGENCY_CRITICAL: i32 = 2;

// A group of two or more notifications of one app shows this many of them collapsed and this many expanded
// (NotificationChildrenContainer: NUMBER_OF_CHILDREN_WHEN_COLLAPSED 2, NUMBER_OF_CHILDREN_WHEN_EXPANDED 8).
pub const CHILDREN_COLLAPSED: usize = 2;
pub const CHILDREN_EXPANDED: usize = 8;

// The most notifications one app may keep (NotificationManagerService MAX_PACKAGE_NOTIFICATIONS 50).
pub const MAX_PER_APP: usize = 50;

/// A notification, as far as the grouping looks at it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    pub id: i64,
    pub app_name: String,
    pub desktop_entry: String,
    pub urgency: i32,
    pub time: f64,
}

// Importance low is silent: it neither pops up nor makes a sound. Normal and critical alert (importance default and
// high or more).
pub fn section_of(urgency: i32) -> Section {
    if urgency == URGENCY_LOW {
        Section::Silent
    } else {
        Section::Alerting
    }
}

// The app a notification belongs to: its desktop entry when it names one, else the app's name.
pub fn app_key(entry: &Entry) -> String {
    let named = if entry.desktop_entry.is_empty() {
        &entry.app_name
    } else {
        &entry.desktop_entry
    };
    let key = crate::js::trim(named).to_lowercase();
    if key.is_empty() {
        "unknown".to_string()
    } else {
        key
    }
}

// Newest first; notifications of the same moment, the one that came last first.
pub fn compare_newest_first(a: &Entry, b: &Entry) -> Ordering {
    if a.time != b.time {
        return b.time.partial_cmp(&a.time).unwrap_or(Ordering::Equal);
    }
    b.id.cmp(&a.id)
}

pub fn newest_first(entries: &[Entry]) -> Vec<Entry> {
    let mut sorted = entries.to_vec();
    sorted.sort_by(compare_newest_first);
    sorted
}

/// A group of the shade: `{ key, section, appKey, entries (newest first), time (of its newest), critical }`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Group {
    pub key: String,
    pub section: Section,
    pub app_key: String,
    pub entries: Vec<Entry>,
    pub time: f64,
    pub critical: bool,
}

// The groups of the shade, in the order they are listed: the alerting section before the silent one; in a section
// the groups with a critical notification first, then the one with the newest notification first. Each group is
// { key, section, appKey, entries (newest first), time (of its newest), critical }.
pub fn build_groups(entries: &[Entry]) -> Vec<Group> {
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    for entry in newest_first(entries) {
        let section = section_of(entry.urgency);
        let app = app_key(&entry);
        let key = format!("{}|{app}", section.as_str());
        let index = *by_key.entry(key.clone()).or_insert_with(|| {
            groups.push(Group {
                key,
                section,
                app_key: app,
                entries: Vec::new(),
                time: entry.time,
                critical: false,
            });
            groups.len() - 1
        });
        if entry.urgency == URGENCY_CRITICAL {
            groups[index].critical = true;
        }
        groups[index].entries.push(entry);
    }
    groups.sort_by(|a, b| {
        if a.section != b.section {
            return if a.section == Section::Alerting {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        if a.critical != b.critical {
            return if a.critical {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        b.time.partial_cmp(&a.time).unwrap_or(Ordering::Equal)
    });
    groups
}

// How many of a group's notifications show: two when collapsed, eight when expanded, all of them after "show all".
pub fn visible_count(total: usize, expanded: bool, show_all: bool) -> usize {
    if !expanded {
        return total.min(CHILDREN_COLLAPSED);
    }
    if show_all {
        total
    } else {
        total.min(CHILDREN_EXPANDED)
    }
}

/// How a group is shown; a group without a state is collapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupState {
    Expanded,
    All,
}

/// What a row of the shade is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowType {
    Entry,
    Header,
    Child,
    More,
}

impl RowType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Header => "header",
            Self::Child => "child",
            Self::More => "more",
        }
    }
}

/// A row of the shade: `{ key, type, section, group, entry }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row<'a> {
    pub key: String,
    pub row_type: RowType,
    pub section: Section,
    pub group: &'a Group,
    pub entry: Option<&'a Entry>,
}

// The rows of the shade, one under the other, from the groups: a group of one notification is a row of its own; a
// larger one is a header row, its notifications (two when collapsed, eight when expanded, all after "show all") and, when
// some are left out of the expanded group, a row to show them. state maps a group's key to "expanded" or "all"; a group
// without an entry is collapsed. Each row is { key, type: "entry" | "header" | "child" | "more", section, group, entry }.
pub fn build_rows<'a>(groups: &'a [Group], state: &HashMap<String, GroupState>) -> Vec<Row<'a>> {
    let mut rows = Vec::new();
    for group in groups {
        let total = group.entries.len();
        if total == 1 {
            rows.push(Row {
                key: format!("e|{}", group.entries[0].id),
                row_type: RowType::Entry,
                section: group.section,
                group,
                entry: Some(&group.entries[0]),
            });
            continue;
        }
        let mode = state.get(&group.key).copied();
        rows.push(Row {
            key: format!("h|{}", group.key),
            row_type: RowType::Header,
            section: group.section,
            group,
            entry: None,
        });
        let shown = visible_count(total, mode.is_some(), mode == Some(GroupState::All));
        for entry in &group.entries[..shown] {
            rows.push(Row {
                key: format!("c|{}", entry.id),
                row_type: RowType::Child,
                section: group.section,
                group,
                entry: Some(entry),
            });
        }
        if mode == Some(GroupState::Expanded) && total > shown {
            rows.push(Row {
                key: format!("m|{}", group.key),
                row_type: RowType::More,
                section: group.section,
                group,
                entry: None,
            });
        }
    }
    rows
}

// The notifications of an app beyond the limit, oldest first: they are dropped when a new one arrives.
pub fn over_limit(entries: &[Entry], key: &str, limit: Option<usize>) -> Vec<Entry> {
    let own: Vec<Entry> = entries
        .iter()
        .filter(|entry| app_key(entry) == key)
        .cloned()
        .collect();
    let own = newest_first(&own);
    let mut dropped: Vec<Entry> = own.into_iter().skip(limit.unwrap_or(MAX_PER_APP)).collect();
    dropped.reverse();
    dropped
}

/// The unit of a notification's age.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgeUnit {
    Now,
    Minutes,
    Hours,
    Days,
}

impl AgeUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Now => "now",
            Self::Minutes => "minutes",
            Self::Hours => "hours",
            Self::Days => "days",
        }
    }
}

/// A notification's age: `{ unit, value }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Age {
    pub unit: AgeUnit,
    pub value: i64,
}

// The age of a notification as Android's header tells it: "now" for the first minute, then minutes, hours, days.
// Returns { unit: "now" | "minutes" | "hours" | "days", value }; the interface words it.
pub fn age(elapsed_ms: f64) -> Age {
    let minutes = (elapsed_ms.max(0.0) / 60000.0).floor() as i64;
    if minutes < 1 {
        return Age {
            unit: AgeUnit::Now,
            value: 0,
        };
    }
    if minutes < 60 {
        return Age {
            unit: AgeUnit::Minutes,
            value: minutes,
        };
    }
    let hours = minutes / 60;
    if hours < 24 {
        return Age {
            unit: AgeUnit::Hours,
            value: hours,
        };
    }
    Age {
        unit: AgeUnit::Days,
        value: hours / 24,
    }
}

// A notification's image as something an Image can load: absolute paths become file URLs, URLs stay, anything else
// is taken for an icon name, which iconPath turns into a path (or "" for an unknown icon).
pub fn image_url(image: &str, icon_path: &dyn Fn(&str) -> String) -> String {
    if image.is_empty() {
        return String::new();
    }
    // Quickshell hands an image path on as a path for its icon provider, which gives a small picture: the file itself
    // is loaded instead.
    if let Some(path) = image
        .strip_prefix("image://icon/")
        .filter(|path| path.starts_with('/'))
    {
        return format!("file://{path}");
    }
    if image.starts_with('/') {
        return format!("file://{image}");
    }
    if image.contains("://") {
        return image.to_string();
    }
    icon_path(image)
}

// Whether a notification's picture is a wide picture (shown big when expanded) rather than an icon or an avatar, which
// are square or nearly so.
pub fn is_big_picture(aspect: f64) -> bool {
    aspect >= 1.3
}

#[cfg(test)]
mod tests {
    use super as model;
    use super::{Age, AgeUnit, Entry, Group, GroupState, Section};
    use std::collections::HashMap;

    fn entry(id: i64, app: &str, urgency: i32, time: f64) -> Entry {
        Entry {
            id,
            app_name: app.to_string(),
            desktop_entry: String::new(),
            urgency,
            time,
        }
    }

    fn ids(entries: &[Entry]) -> Vec<i64> {
        entries.iter().map(|entry| entry.id).collect()
    }

    #[test]
    fn silent_is_its_own_section() {
        assert_eq!(model::section_of(0).as_str(), "silent");
        assert_eq!(model::section_of(1).as_str(), "alerting");
        assert_eq!(model::section_of(2).as_str(), "alerting");
    }

    #[test]
    fn newest_first() {
        let sorted = model::newest_first(&[
            entry(1, "A", 1, 10.0),
            entry(2, "A", 1, 30.0),
            entry(3, "A", 1, 20.0),
        ]);
        assert_eq!(ids(&sorted), [2, 3, 1]);
    }

    #[test]
    fn same_moment_last_comes_first() {
        let sorted = model::newest_first(&[entry(1, "A", 1, 10.0), entry(2, "A", 1, 10.0)]);
        assert_eq!(ids(&sorted), [2, 1]);
    }

    #[test]
    fn groups_by_app_and_section() {
        let groups = model::build_groups(&[
            entry(1, "Mail", 1, 10.0),
            entry(2, "Chat", 1, 20.0),
            entry(3, "Mail", 1, 30.0),
            entry(4, "Mail", 0, 40.0),
        ]);
        let keys: Vec<&str> = groups.iter().map(|group| group.key.as_str()).collect();
        assert_eq!(keys, ["alerting|mail", "alerting|chat", "silent|mail"]);
        assert_eq!(ids(&groups[0].entries), [3, 1]);
        assert_eq!(groups[0].time, 30.0);
    }

    #[test]
    fn alerting_before_silent_whatever_the_time() {
        let groups = model::build_groups(&[entry(1, "A", 0, 100.0), entry(2, "B", 1, 1.0)]);
        let sections: Vec<&str> = groups.iter().map(|group| group.section.as_str()).collect();
        assert_eq!(sections, ["alerting", "silent"]);
    }

    #[test]
    fn critical_group_first_in_its_section() {
        let groups = model::build_groups(&[
            entry(1, "A", 1, 100.0),
            entry(2, "B", 2, 1.0),
            entry(3, "C", 1, 50.0),
        ]);
        let apps: Vec<&str> = groups.iter().map(|group| group.app_key.as_str()).collect();
        assert_eq!(apps, ["b", "a", "c"]);
        assert!(groups[0].critical);
        assert!(!groups[1].critical);
    }

    #[test]
    fn desktop_entry_joins_apps_of_different_names() {
        let a = Entry {
            id: 1,
            app_name: "Firefox".to_string(),
            desktop_entry: "org.mozilla.firefox".to_string(),
            urgency: 1,
            time: 1.0,
        };
        let b = Entry {
            id: 2,
            app_name: "firefox-esr".to_string(),
            desktop_entry: "Org.Mozilla.Firefox".to_string(),
            urgency: 1,
            time: 2.0,
        };
        assert_eq!(model::build_groups(&[a, b]).len(), 1);
    }

    #[test]
    fn no_name_is_an_unknown_app() {
        assert_eq!(model::app_key(&Entry::default()), "unknown");
    }

    #[test]
    fn empty_list_has_no_groups() {
        assert_eq!(model::build_groups(&[]), Vec::<Group>::new());
    }

    #[test]
    fn build_groups_leaves_its_input_alone() {
        let input = [entry(1, "A", 1, 1.0), entry(2, "A", 1, 2.0)];
        model::build_groups(&input);
        assert_eq!(ids(&input), [1, 2]);
    }

    #[test]
    fn visible_count() {
        assert_eq!(model::visible_count(1, false, false), 1);
        assert_eq!(model::visible_count(5, false, false), 2);
        assert_eq!(model::visible_count(5, true, false), 5);
        assert_eq!(model::visible_count(12, true, false), 8);
        assert_eq!(model::visible_count(12, true, true), 12);
    }

    #[test]
    fn oldest_of_an_app_go_first_when_over_the_limit() {
        let entries = [
            entry(1, "A", 1, 1.0),
            entry(2, "A", 1, 2.0),
            entry(3, "A", 1, 3.0),
            entry(4, "B", 1, 4.0),
        ];
        assert_eq!(ids(&model::over_limit(&entries, "a", Some(2))), [1]);
        assert_eq!(
            ids(&model::over_limit(&entries, "a", Some(3))),
            Vec::<i64>::new()
        );
        assert_eq!(
            ids(&model::over_limit(&entries, "b", Some(2))),
            Vec::<i64>::new()
        );
    }

    #[test]
    fn age() {
        let age = |unit, value| Age { unit, value };
        assert_eq!(model::age(0.0).unit, AgeUnit::Now);
        assert_eq!(model::age(59999.0).unit, AgeUnit::Now);
        assert_eq!(model::age(-5.0).unit, AgeUnit::Now);
        assert_eq!(model::age(60000.0), age(AgeUnit::Minutes, 1));
        assert_eq!(
            model::age(59.0 * 60000.0 + 59000.0),
            age(AgeUnit::Minutes, 59)
        );
        assert_eq!(model::age(60.0 * 60000.0), age(AgeUnit::Hours, 1));
        assert_eq!(model::age(23.0 * 3600000.0), age(AgeUnit::Hours, 23));
        assert_eq!(model::age(48.0 * 3600000.0), age(AgeUnit::Days, 2));
    }

    #[test]
    fn image_url() {
        let icon_path = |name: &str| {
            if name == "mail" {
                "/icons/mail.png".to_string()
            } else {
                String::new()
            }
        };
        assert_eq!(model::image_url("", &icon_path), "");
        assert_eq!(
            model::image_url("/pictures/a.png", &icon_path),
            "file:///pictures/a.png"
        );
        assert_eq!(
            model::image_url("file:///pictures/a.png", &icon_path),
            "file:///pictures/a.png"
        );
        assert_eq!(
            model::image_url("image://qsimage/3", &icon_path),
            "image://qsimage/3"
        );
        assert_eq!(
            model::image_url("image://icon//pictures/a.png", &icon_path),
            "file:///pictures/a.png"
        );
        assert_eq!(
            model::image_url("image://icon/mail", &icon_path),
            "image://icon/mail"
        );
        assert_eq!(model::image_url("mail", &icon_path), "/icons/mail.png");
        assert_eq!(model::image_url("nothing", &icon_path), "");
    }

    #[test]
    fn big_picture() {
        assert!(model::is_big_picture(2.0));
        assert!(model::is_big_picture(1.3));
        assert!(!model::is_big_picture(1.0));
        assert!(!model::is_big_picture(0.75));
    }

    fn group(app: i64, count: i64, section: Option<Section>) -> Group {
        let section = section.unwrap_or(Section::Alerting);
        Group {
            key: format!("{}|{app}", section.as_str()),
            section,
            entries: (0..count)
                .map(|i| Entry {
                    id: app * 100 + i,
                    ..Entry::default()
                })
                .collect(),
            ..Group::default()
        }
    }

    fn keys<'a>(rows: &'a [model::Row]) -> Vec<&'a str> {
        rows.iter().map(|row| row.key.as_str()).collect()
    }

    fn types(rows: &[model::Row]) -> Vec<&'static str> {
        rows.iter().map(|row| row.row_type.as_str()).collect()
    }

    fn state(key: &str, mode: GroupState) -> HashMap<String, GroupState> {
        HashMap::from([(key.to_string(), mode)])
    }

    #[test]
    fn a_lone_notification_is_one_row() {
        let groups = [group(1, 1, None)];
        let rows = model::build_rows(&groups, &HashMap::new());
        assert_eq!(keys(&rows), ["e|100"]);
        assert_eq!(rows[0].row_type.as_str(), "entry");
    }

    #[test]
    fn a_collapsed_group_is_a_header_and_two_children() {
        let groups = [group(1, 5, None)];
        let rows = model::build_rows(&groups, &HashMap::new());
        assert_eq!(types(&rows), ["header", "child", "child"]);
        assert_eq!(keys(&rows), ["h|alerting|1", "c|100", "c|101"]);
    }

    #[test]
    fn an_expanded_group_shows_eight_and_a_more_row() {
        let groups = [group(1, 12, None)];
        let rows = model::build_rows(&groups, &state("alerting|1", GroupState::Expanded));
        assert_eq!(
            rows.iter()
                .filter(|row| row.row_type.as_str() == "child")
                .count(),
            8
        );
        assert_eq!(rows[rows.len() - 1].row_type.as_str(), "more");
    }

    #[test]
    fn an_expanded_group_of_five_has_no_more_row() {
        let groups = [group(1, 5, None)];
        let rows = model::build_rows(&groups, &state("alerting|1", GroupState::Expanded));
        assert_eq!(
            types(&rows),
            ["header", "child", "child", "child", "child", "child"]
        );
    }

    #[test]
    fn show_all_shows_every_notification() {
        let groups = [group(1, 12, None)];
        let rows = model::build_rows(&groups, &state("alerting|1", GroupState::All));
        assert_eq!(
            rows.iter()
                .filter(|row| row.row_type.as_str() == "child")
                .count(),
            12
        );
        assert_eq!(
            rows.iter()
                .filter(|row| row.row_type.as_str() == "more")
                .count(),
            0
        );
    }

    #[test]
    fn rows_follow_the_groups_in_order() {
        let groups = [group(1, 1, None), group(2, 2, Some(Section::Silent))];
        let rows = model::build_rows(&groups, &HashMap::new());
        let sections: Vec<&str> = rows.iter().map(|row| row.section.as_str()).collect();
        assert_eq!(sections, ["alerting", "silent", "silent", "silent"]);
    }
}
