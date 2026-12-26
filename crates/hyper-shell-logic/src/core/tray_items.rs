// Ported from hyper-shell (Apache-2.0):
//   Core/js/trayItems.js
//   tests/qml/tst_tray_items.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: an item is a `TrayItem` and a menu entry a `MenuEntry` (the runtime's fields); a missing item or entry (JS
// `null`) is `None`; a menu row's `entry` is the index of its entry in the entries given; what a press does is a
// `PressAction`.

// The system tray: StatusNotifierItem's items (Quickshell's SystemTray), after DankMaterialShell's SystemTrayBar and
// the StatusNotifierItem specification. A Passive item stays hidden, an Active or a NeedsAttention one shows (with its
// attention icon, which the runtime gives as its icon). The tray shows interactive in the toolbar of quick settings,
// and as plain icons in the panel while the shade is closed.

// SystemTray's Status: Passive, Active, NeedsAttention.
pub const PASSIVE: i32 = 0;

// Qt's mouse buttons.
pub const LEFT_BUTTON: i32 = 1;
pub const RIGHT_BUTTON: i32 = 2;
pub const MIDDLE_BUTTON: i32 = 4;

/// A tray item as the runtime gives it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrayItem {
    pub id: String,
    pub status: i32,
    pub title: String,
    pub tooltip_title: String,
}

// The items that show, in the tray's own order.
pub fn shown_items(items: &[Option<TrayItem>]) -> Vec<&TrayItem> {
    items
        .iter()
        .flatten()
        .filter(|item| item.status != PASSIVE)
        .collect()
}

/// How many buttons are shown and how many go to the overflow button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub shown: usize,
    pub overflow: usize,
}

// How many of count buttons, size wide and spacing apart, fit in room; when not all do, one place goes to the button
// that holds the others: { shown, overflow }.
pub fn split(count: usize, room: f64, size: f64, spacing: f64) -> Split {
    if count == 0 || size <= 0.0 {
        return Split {
            shown: 0,
            overflow: 0,
        };
    }
    let width = |n: f64| {
        if n <= 0.0 {
            0.0
        } else {
            n * size + (n - 1.0) * spacing
        }
    };
    if width(count as f64) <= room {
        return Split {
            shown: count,
            overflow: 0,
        };
    }
    let places = ((room + spacing) / (size + spacing)).floor();
    let shown = 0.0_f64.max((count as f64).min(places - 1.0)) as usize;
    Split {
        shown,
        overflow: count - shown,
    }
}

/// What pressing a button on an item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressAction {
    /// Nothing.
    None,
    /// Its main action.
    Activate,
    /// Its menu.
    Menu,
    /// Its secondary action, the middle button's.
    Secondary,
}

// What pressing a button on an item does: "activate" (its main action), "menu" (its menu), "secondary" (its secondary
// action, the middle button's) or "" (nothing). An item that is only a menu (ItemIsMenu) opens it on any click; the
// right button opens the menu where there is one.
pub fn press_action(button: i32, only_menu: bool, has_menu: bool) -> PressAction {
    if button == MIDDLE_BUTTON {
        return if only_menu {
            PressAction::None
        } else {
            PressAction::Secondary
        };
    }
    if button == RIGHT_BUTTON {
        return if has_menu {
            PressAction::Menu
        } else {
            PressAction::None
        };
    }
    if only_menu {
        return if has_menu {
            PressAction::Menu
        } else {
            PressAction::None
        };
    }
    PressAction::Activate
}

// A DBusMenu label as shown: the mnemonic's underscore goes, a doubled one stays as one.
pub fn plain_label(text: Option<&str>) -> String {
    let mut label = String::new();
    let mut chars = text.unwrap_or("").chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                label.push('_');
            }
        } else {
            label.push(c);
        }
    }
    label
}

// QsMenuButtonType and Qt.CheckState.
pub const BUTTON_NONE: i32 = 0;
pub const BUTTON_CHECK_BOX: i32 = 1;
pub const BUTTON_RADIO: i32 = 2;
pub const CHECKED: i32 = 2;

// The Material Symbols icon of a check box or radio button entry in its state, "" for an ordinary entry.
pub fn check_icon(button_type: i32, check_state: i32) -> &'static str {
    if button_type == BUTTON_CHECK_BOX {
        return if check_state == CHECKED {
            "check_box"
        } else {
            "check_box_outline_blank"
        };
    }
    if button_type == BUTTON_RADIO {
        return if check_state == CHECKED {
            "radio_button_checked"
        } else {
            "radio_button_unchecked"
        };
    }
    ""
}

/// A menu entry as the runtime gives it; a field the entry lacks is `None` (or false).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MenuEntry {
    pub is_separator: bool,
    pub enabled: Option<bool>,
    pub text: Option<String>,
    pub icon: Option<String>,
    pub button_type: Option<i32>,
    pub check_state: Option<i32>,
    pub has_children: bool,
}

/// One row of hyper-shell's item menu, without its action. A separator row has only `separator` set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MenuRow {
    pub label: String,
    pub icon: String,
    pub icon_source: String,
    pub enabled: bool,
    pub separator: bool,
    pub submenu: bool,
    /// The index of the entry the row is made of, set by `menu_rows`.
    pub entry: usize,
}

// One row of hyper-shell's item menu (Widgets/ItemMenu.qml) for a menu entry ({ isSeparator, enabled, text, icon,
// buttonType, checkState, hasChildren }), without its action: { label, icon, iconSource, enabled, separator, submenu }.
// A check box or radio button shows its state instead of the entry's own icon.
pub fn menu_row(entry: Option<&MenuEntry>) -> MenuRow {
    let Some(entry) = entry.filter(|entry| !entry.is_separator) else {
        return MenuRow {
            separator: true,
            ..MenuRow::default()
        };
    };
    let check = check_icon(
        entry.button_type.unwrap_or(BUTTON_NONE),
        entry.check_state.unwrap_or(0),
    );
    MenuRow {
        label: plain_label(entry.text.as_deref()),
        icon: check.to_string(),
        icon_source: if check.is_empty() {
            entry.icon.clone().unwrap_or_default()
        } else {
            String::new()
        },
        enabled: entry.enabled != Some(false),
        separator: false,
        submenu: entry.has_children,
        entry: 0,
    }
}

// The rows of a menu's entries: dividers at the start or the end, and two in a row, are left out.
pub fn menu_rows(entries: &[Option<MenuEntry>]) -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let mut row = menu_row(entry.as_ref());
        if row.separator && rows.last().is_none_or(|last| last.separator) {
            continue;
        }
        row.entry = index;
        rows.push(row);
    }
    while rows.last().is_some_and(|last| last.separator) {
        rows.pop();
    }
    rows
}

// The tooltip of an item: its tooltip's title, else its title, else its id.
pub fn tooltip(item: Option<&TrayItem>) -> String {
    item.map_or(String::new(), |item| {
        [&item.tooltip_title, &item.title, &item.id]
            .into_iter()
            .find(|text| !text.is_empty())
            .cloned()
            .unwrap_or_default()
    })
}

// The name of an item, for its menu's heading and its row in the list of the items that do not fit: its title, else
// its tooltip's title, else its id.
pub fn name(item: Option<&TrayItem>) -> String {
    item.map_or(String::new(), |item| {
        [&item.title, &item.tooltip_title, &item.id]
            .into_iter()
            .find(|text| !text.is_empty())
            .cloned()
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super as tray;
    use super::{MenuEntry, PressAction, Split, TrayItem};

    fn item(id: &str, status: i32) -> Option<TrayItem> {
        Some(TrayItem {
            id: id.to_string(),
            status,
            ..TrayItem::default()
        })
    }

    #[test]
    fn passive_items_hide() {
        let items = [item("a", 1), item("b", 0), item("c", 2), None];
        let ids: Vec<&str> = tray::shown_items(&items)
            .into_iter()
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(ids, ["a", "c"]);
        assert_eq!(tray::shown_items(&[]), Vec::<&TrayItem>::new());
    }

    #[test]
    fn split() {
        let split = |shown, overflow| Split { shown, overflow };
        // 24 px buttons 8 px apart.
        assert_eq!(tray::split(3, 88.0, 24.0, 8.0), split(3, 0));
        assert_eq!(tray::split(4, 88.0, 24.0, 8.0), split(2, 2));
        assert_eq!(tray::split(5, 30.0, 24.0, 8.0), split(0, 5));
        assert_eq!(tray::split(0, 100.0, 24.0, 8.0), split(0, 0));
        assert_eq!(tray::split(2, 0.0, 24.0, 8.0), split(0, 2));
    }

    #[test]
    fn press_action() {
        assert_eq!(
            tray::press_action(tray::LEFT_BUTTON, false, true),
            PressAction::Activate
        );
        assert_eq!(
            tray::press_action(tray::LEFT_BUTTON, true, true),
            PressAction::Menu
        );
        assert_eq!(
            tray::press_action(tray::LEFT_BUTTON, true, false),
            PressAction::None
        );
        assert_eq!(
            tray::press_action(tray::RIGHT_BUTTON, false, true),
            PressAction::Menu
        );
        assert_eq!(
            tray::press_action(tray::RIGHT_BUTTON, false, false),
            PressAction::None
        );
        assert_eq!(
            tray::press_action(tray::MIDDLE_BUTTON, false, true),
            PressAction::Secondary
        );
        assert_eq!(
            tray::press_action(tray::MIDDLE_BUTTON, true, true),
            PressAction::None
        );
        // A finger's tap comes with no button.
        assert_eq!(tray::press_action(0, false, true), PressAction::Activate);
    }

    #[test]
    fn plain_label() {
        assert_eq!(tray::plain_label(Some("_Quit")), "Quit");
        assert_eq!(tray::plain_label(Some("Save __as")), "Save _as");
        assert_eq!(tray::plain_label(None), "");
    }

    #[test]
    fn menu_rows() {
        let separator = || {
            Some(MenuEntry {
                is_separator: true,
                ..MenuEntry::default()
            })
        };
        let text = |text: &str| MenuEntry {
            text: Some(text.to_string()),
            ..MenuEntry::default()
        };
        let entries = [
            separator(),
            Some(MenuEntry {
                icon: Some("image://icon/document-open".to_string()),
                enabled: Some(true),
                ..text("_Open")
            }),
            separator(),
            separator(),
            Some(MenuEntry {
                button_type: Some(tray::BUTTON_CHECK_BOX),
                check_state: Some(tray::CHECKED),
                icon: Some("image://icon/x".to_string()),
                ..text("Mute")
            }),
            Some(MenuEntry {
                button_type: Some(tray::BUTTON_RADIO),
                check_state: Some(0),
                ..text("Low")
            }),
            Some(MenuEntry {
                has_children: true,
                ..text("More")
            }),
            Some(MenuEntry {
                enabled: Some(false),
                ..text("Busy")
            }),
            separator(),
        ];
        let rows = tray::menu_rows(&entries);
        let labels: Vec<&str> = rows
            .iter()
            .map(|row| {
                if row.separator {
                    "-"
                } else {
                    row.label.as_str()
                }
            })
            .collect();
        assert_eq!(labels, ["Open", "-", "Mute", "Low", "More", "Busy"]);
        assert_eq!(rows[0].icon_source, "image://icon/document-open");
        assert_eq!(rows[0].icon, "");
        assert_eq!(rows[2].icon, "check_box");
        assert_eq!(rows[2].icon_source, "");
        assert_eq!(rows[3].icon, "radio_button_unchecked");
        assert!(rows[4].submenu);
        assert!(!rows[5].enabled);
        assert_eq!(rows[0].entry, 1);
    }

    #[test]
    fn tooltip() {
        let item = |tooltip_title: &str, title: &str, id: &str| TrayItem {
            id: id.to_string(),
            title: title.to_string(),
            tooltip_title: tooltip_title.to_string(),
            status: 0,
        };
        assert_eq!(
            tray::tooltip(Some(&item("Updates", "App", "app"))),
            "Updates"
        );
        assert_eq!(tray::tooltip(Some(&item("", "App", "app"))), "App");
        assert_eq!(tray::tooltip(Some(&item("", "", "app"))), "app");
        assert_eq!(tray::tooltip(None), "");
    }

    #[test]
    fn name() {
        let item = |tooltip_title: &str, title: &str, id: &str| TrayItem {
            id: id.to_string(),
            title: title.to_string(),
            tooltip_title: tooltip_title.to_string(),
            status: 0,
        };
        assert_eq!(tray::name(Some(&item("Updates", "App", "app"))), "App");
        assert_eq!(tray::name(Some(&item("Updates", "", "app"))), "Updates");
        assert_eq!(tray::name(Some(&item("", "", "app"))), "app");
        assert_eq!(tray::name(None), "");
    }
}
