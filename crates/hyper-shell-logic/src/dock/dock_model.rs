// Ported from hyper-shell (Apache-2.0):
//   Modules/Dock/dockModel.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the windows are any type with an app id and an activated state (`AppWindow`), carried through into the
// entries; `build` takes the dock's items as `Option<Resolved>`s (a broken model may hold a null); `slot_start` and
// `insertion_index` take the scroll as a number (the JS default is 0); `zone` returns `drag_targets::DockZone`.

use std::collections::{HashMap, HashSet};

use crate::core::drag_targets::{DockZone, DockZoneItem};
use crate::core::home_items::{Kind, Resolved};
use crate::core::profile;
use crate::geometry::{Point, Rect};
use crate::js::round;

// The dock's content: its items (Core/HomeItems.qml dock(), Launcher3's hotseat items: apps and folders) in their
// order, then the other apps that have windows, each with its windows; where they stand along the edge, the room the
// dock makes while an icon is held over it, and the drop zone it publishes for drags (Core/js/dragTargets.js).

/// A window of an app (a toplevel), as the dock sees it.
pub trait AppWindow {
    fn app_id(&self) -> &str;
    fn activated(&self) -> bool;
}

/// The key an app is known by (`keyOf`).
pub type KeyOf<'a> = &'a dyn Fn(&str) -> String;

/// A member of a folder of the dock.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub id: String,
    pub app_id: String,
}

/// An entry of the dock: `{ key, id, kind: "app" | "folder", appId, name, members, pinned, windows }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry<W> {
    /// Unique and stable: "item:<id>" for an item, "run:<app key>" for a running app that is in no item of its own.
    pub key: String,
    pub id: String,
    pub kind: Kind,
    pub app_id: String,
    pub name: String,
    pub members: Vec<Member>,
    pub pinned: bool,
    pub windows: Vec<W>,
}

// The dock's entries.
//   dockItems  HomeItems.dock(): resolved items, { id, kind: "app", app } or { id, kind: "folder", name, entries }
//   windows    objects with an appId (toplevels)
//   keyOf      the key an app is known by (HomeItems.keyOf), so that a window and its app meet even when the window's
//              app id is not the desktop entry's id
//   pinnedOnly the items only (tablet mode): an app with windows that is in no item of its own does not show; the
//              items' apps still get their windows
// Returns, pinned items first and in order:
//   { key, id, kind: "app" | "folder", appId, name, members: [{ id, appId }], pinned, windows }
// key is unique and stable ("item:<id>" for an item, "run:<app key>" for a running app that is in no item of its own);
// a folder's windows stay empty, and an app inside a dock folder that has windows shows among the running apps (as
// Launcher3's taskbar shows a running app that is only in a folder). Two items of one app: its windows go to the first.
pub fn build<W: AppWindow + Clone>(
    dock_items: &[Option<Resolved>],
    windows: &[W],
    key_of: Option<KeyOf>,
    pinned_only: bool,
) -> Vec<Entry<W>> {
    let key = |id: &str| -> String {
        let keyed = key_of.map_or_else(|| id.to_string(), |key_of| key_of(id));
        if keyed.is_empty() {
            id.to_lowercase()
        } else {
            keyed
        }
    };
    let mut items: Vec<Entry<W>> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for item in dock_items.iter().flatten() {
        if item.id.is_empty() || seen.contains(item.id.as_str()) {
            continue;
        }
        seen.insert(&item.id);
        if item.kind == Kind::Folder {
            let members = item
                .entries
                .iter()
                .filter(|entry| entry.kind == Kind::App && !entry.app.is_empty())
                .map(|entry| Member {
                    id: entry.id.clone(),
                    app_id: entry.app.clone(),
                })
                .collect();
            items.push(Entry {
                key: format!("item:{}", item.id),
                id: item.id.clone(),
                kind: Kind::Folder,
                app_id: String::new(),
                name: item.name.clone(),
                members,
                pinned: true,
                windows: Vec::new(),
            });
            continue;
        }
        if item.kind != Kind::App || item.app.is_empty() {
            continue;
        }
        items.push(Entry {
            key: format!("item:{}", item.id),
            id: item.id.clone(),
            kind: Kind::App,
            app_id: item.app.clone(),
            name: String::new(),
            members: Vec::new(),
            pinned: true,
            windows: Vec::new(),
        });
        let k = key(&item.app);
        if !k.is_empty() {
            by_key.entry(k).or_insert(items.len() - 1);
        }
    }
    for window in windows {
        let k = key(window.app_id());
        if k.is_empty() {
            continue;
        }
        let index = match by_key.get(&k) {
            Some(&index) => index,
            None => {
                if pinned_only {
                    continue;
                }
                items.push(Entry {
                    key: format!("run:{k}"),
                    id: String::new(),
                    kind: Kind::App,
                    app_id: window.app_id().to_string(),
                    name: String::new(),
                    members: Vec::new(),
                    pinned: false,
                    windows: Vec::new(),
                });
                by_key.insert(k, items.len() - 1);
                items.len() - 1
            }
        };
        items[index].windows.push(window.clone());
    }
    items
}

// The number of pinned items (they come first).
pub fn pinned_count<W>(items: &[Entry<W>]) -> usize {
    items.iter().take_while(|item| item.pinned).count()
}

// The window to show after a click on an app: the next one after the active one, or the first.
pub fn next_window<W: AppWindow>(windows: &[W]) -> Option<&W> {
    if windows.is_empty() {
        return None;
    }
    let next = windows
        .iter()
        .position(|window| window.activated())
        .map_or(0, |active| (active + 1) % windows.len());
    windows.get(next)
}

// The dock's content along its edge: its buttons (all apps and the overview; none in tablet mode, and one where the
// count is not given), then the apps, spaced.
pub fn content_length(icon_size: f64, spacing: f64, apps: i32, buttons: Option<i32>) -> f64 {
    let count = apps + buttons.unwrap_or(1);
    if count > 0 {
        f64::from(count) * icon_size + f64::from(count - 1) * spacing
    } else {
        0.0
    }
}

// Where the dock's content stands, in screen coordinates, as Launcher3's taskbar centres its hotseat: centred along
// the edge on the window area, so that it keeps clear of the panel and the corners where the strip meets the other
// bands; across the edge, centred in the strip. Content longer than the room left scrolls.
//   vertical    the dock is a column on the right edge, else a row on the bottom one
//   strip       the dock's strip (a rect: x, y, width, height)
//   span        the window area (a rect): its extent along the edge is the room for the content
//   iconSize, spacing, apps (the number of slots after the buttons)
//   buttons     the buttons before the apps (all apps, then the overview), 1 when not given
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaceInput {
    pub vertical: bool,
    /// What the strip adds on its window side beyond the dock's own thickness: the frame's band on the dock's edge.
    /// The icons stand `lead` plus their margin from the strip's window-side edge (`profile::dock_icon_offset`).
    pub lead: f64,
    pub strip: Rect,
    pub span: Rect,
    pub icon_size: f64,
    pub spacing: f64,
    pub apps: i32,
    pub buttons: Option<i32>,
}

// Returns { content: the rect of the list, button: the rect of the first button (the first item at rest), overflow:
// whether the content scrolls, vertical, iconSize, spacing, slot: one slot's step along the edge, buttons }.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub content: Rect,
    pub button: Rect,
    pub overflow: bool,
    pub vertical: bool,
    pub icon_size: f64,
    pub spacing: f64,
    pub slot: f64,
    pub buttons: i32,
}

pub fn place(input: &PlaceInput) -> Placement {
    let vertical = input.vertical;
    let across = if vertical {
        input.strip.width
    } else {
        input.strip.height
    };
    // The clear space beside the icons, which the along-axis room keeps clear at the ends.
    let padding = profile::dock_icon_margin(across, input.icon_size, input.lead);
    let offset = profile::dock_icon_offset(across, input.icon_size, input.lead);
    let buttons = input.buttons.unwrap_or(1);
    let wanted = content_length(input.icon_size, input.spacing, input.apps, Some(buttons));
    let span_start = if vertical { input.span.y } else { input.span.x };
    let span_length = if vertical {
        input.span.height
    } else {
        input.span.width
    };
    let room = input.icon_size.max(span_length - 2.0 * padding);
    let length = wanted.min(room);
    let start = span_start + (span_length - length) / 2.0;
    let content = if vertical {
        Rect {
            x: input.strip.x + offset,
            y: start,
            width: input.icon_size,
            height: length,
        }
    } else {
        Rect {
            x: start,
            y: input.strip.y + offset,
            width: length,
            height: input.icon_size,
        }
    };
    Placement {
        content,
        button: Rect {
            x: content.x,
            y: content.y,
            width: input.icon_size,
            height: input.icon_size,
        },
        overflow: wanted > room,
        vertical,
        icon_size: input.icon_size,
        spacing: input.spacing,
        slot: input.icon_size + input.spacing,
        buttons,
    }
}

// The coordinate along the edge (screen px) where the entry at index starts, the list not scrolled (scroll: how far
// it is scrolled, subtracted): after the buttons.
pub fn slot_start(placement: &Placement, index: i32, scroll: f64) -> f64 {
    let start = if placement.vertical {
        placement.content.y
    } else {
        placement.content.x
    };
    start + f64::from(index + placement.buttons) * placement.slot - scroll
}

// Hotseat's insertion index for a point along the edge, as Core/js/dragTargets.js resolves it from the zone: the border
// between two places is an item's centre.
pub fn insertion_index(placement: &Placement, along: f64, count: i32, scroll: f64) -> i32 {
    let index = round((along - slot_start(placement, 0, scroll)) / placement.slot);
    0.0_f64.max(f64::from(count).min(index)) as i32
}

/// The slot each entry stands in, the slots taken and where the room is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slots {
    pub slots: Vec<i32>,
    pub total: i32,
    pub room: i32,
}

// The slot each entry stands in (0 the first after the buttons), while the dock makes room for a held
// icon as Launcher3's hotseat moves its items aside for the drop (CellLayout's reorder, REORDER_ANIMATION_DURATION):
//   count          the entries (pinned and running)
//   pinned         the pinned entries among them (first)
//   draggedIndex   the pinned entry being dragged out of the dock, -1 for an icon from elsewhere
//   roomIndex      where the room is (an insertion index among the pinned entries without the dragged one), -1 none
// Without room every entry keeps its slot, the dragged one's too (hidden, its place kept until the drop). With room
// the dragged entry leaves its place, the others close up and open the room at roomIndex; an icon from elsewhere
// takes one more slot, which moves the running apps on by one. Returns { slots: [slot per entry], total: the slots
// taken, room: roomIndex }.
pub fn layout_slots(count: i32, pinned: i32, dragged_index: i32, room_index: i32) -> Slots {
    let mut slots = Vec::new();
    let dragged = if dragged_index >= 0 && dragged_index < pinned {
        dragged_index
    } else {
        -1
    };
    let room = if room_index >= 0 {
        room_index.min(if dragged >= 0 { pinned - 1 } else { pinned })
    } else {
        -1
    };
    for k in 0..count {
        if room < 0 {
            slots.push(k);
        } else if k < pinned {
            if k == dragged {
                slots.push(room);
                continue;
            }
            let p = if dragged >= 0 && k > dragged {
                k - 1
            } else {
                k
            };
            slots.push(if p >= room { p + 1 } else { p });
        } else {
            slots.push(if dragged >= 0 { k } else { k + 1 });
        }
    }
    Slots {
        slots,
        total: count + i32::from(room >= 0 && dragged < 0),
        room,
    }
}

// The zone "dock" the dock publishes for drags (Core/js/dragTargets.js), all in screen px:
//   rect          the dock's rect where it is now (it moves with all apps), cut along the edge to the window area
//   firstSlot     where the first pinned slot starts along the edge, the list scrolled as it is
//   dropFirstSlot the same once the dragged icon is in the dock (the content, centred, starts half a slot earlier when
//                 it grows by one), for where a drop lands
//   items         the pinned entries with their centres at rest
// input: { vertical, dock (rect), span (the window area), padding, placement (at rest), dropPlacement, scroll,
// entries (the pinned ones) }.
pub struct ZoneInput<'a, W> {
    pub vertical: bool,
    pub dock: Rect,
    pub span: Rect,
    pub padding: f64,
    pub placement: Placement,
    pub drop_placement: Option<Placement>,
    pub scroll: f64,
    pub entries: &'a [Entry<W>],
}

pub fn zone<W>(input: &ZoneInput<W>) -> DockZone {
    let placement = &input.placement;
    let vertical = input.vertical;
    let dock = input.dock;
    let span = input.span;
    let rect = if vertical {
        Rect {
            x: dock.x,
            y: span.y,
            width: dock.width,
            height: span.height,
        }
    } else {
        Rect {
            x: span.x,
            y: dock.y,
            width: span.width,
            height: dock.height,
        }
    };
    let first_slot = slot_start(placement, 0, input.scroll);
    let drop_first_slot = slot_start(
        input.drop_placement.as_ref().unwrap_or(placement),
        0,
        input.scroll,
    );
    let across =
        (if vertical { dock.x } else { dock.y }) + input.padding + placement.icon_size / 2.0;
    let items: Vec<DockZoneItem> = input
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let along = first_slot + index as f64 * placement.slot + placement.icon_size / 2.0;
            DockZoneItem {
                id: entry.id.clone(),
                kind: entry.kind,
                app: entry.app_id.clone(),
                center: if vertical {
                    Point {
                        x: across,
                        y: along,
                    }
                } else {
                    Point {
                        x: along,
                        y: across,
                    }
                },
            }
        })
        .collect();
    DockZone {
        rect,
        vertical,
        first_slot,
        drop_first_slot: Some(drop_first_slot),
        slot: placement.slot,
        icon_size: placement.icon_size,
        pinned_count: items.len(),
        items,
    }
}

#[cfg(test)]
mod tests {
    use super as dock_model;
    use super::{AppWindow, Entry, Member, PlaceInput, Placement, ZoneInput};
    use crate::core::drag_targets::{self, Source, Target, Zones};
    use crate::core::home_grid::Dragged;
    use crate::core::home_items::{Container, Kind, Resolved};
    use crate::geometry::{Point, Rect};
    use crate::test_util::assert_close;

    #[derive(Debug, Clone, PartialEq)]
    struct Win {
        app_id: String,
        activated: bool,
    }

    impl AppWindow for Win {
        fn app_id(&self) -> &str {
            &self.app_id
        }

        fn activated(&self) -> bool {
            self.activated
        }
    }

    fn win(app_id: &str) -> Win {
        Win {
            app_id: app_id.to_string(),
            activated: false,
        }
    }

    fn active(app_id: &str) -> Win {
        Win {
            app_id: app_id.to_string(),
            activated: true,
        }
    }

    fn app(id: &str, app_id: &str) -> Resolved {
        Resolved {
            id: id.to_string(),
            kind: Kind::App,
            app: app_id.to_string(),
            ..Resolved::default()
        }
    }

    fn folder(id: &str, name: &str, members: Vec<Resolved>) -> Resolved {
        Resolved {
            id: id.to_string(),
            kind: Kind::Folder,
            name: name.to_string(),
            items: members.iter().map(|member| member.id.clone()).collect(),
            entries: members,
            ..Resolved::default()
        }
    }

    fn items(list: Vec<Resolved>) -> Vec<Option<Resolved>> {
        list.into_iter().map(Some).collect()
    }

    fn build(dock_items: Vec<Resolved>, windows: &[Win]) -> Vec<Entry<Win>> {
        dock_model::build(&items(dock_items), windows, None, false)
    }

    fn keys(entries: &[Entry<Win>]) -> Vec<&str> {
        entries.iter().map(|entry| entry.key.as_str()).collect()
    }

    #[test]
    fn pinned_first_then_running() {
        let items = build(
            vec![app("1", "firefox"), app("2", "org.kde.konsole")],
            &[win("mpv"), win("firefox")],
        );
        assert_eq!(keys(&items), ["item:1", "item:2", "run:mpv"]);
        let app_ids: Vec<&str> = items.iter().map(|item| item.app_id.as_str()).collect();
        assert_eq!(app_ids, ["firefox", "org.kde.konsole", "mpv"]);
        assert_eq!(items[0].windows.len(), 1);
        assert_eq!(items[1].windows.len(), 0);
        assert!(!items[2].pinned);
        assert_eq!(items[2].id, "", "a running app has no item");
        assert_eq!(items[0].id, "1");
        assert_eq!(items[0].kind, Kind::App);
    }

    #[test]
    fn windows_of_one_app_stay_together() {
        let items = build(vec![], &[win("foot"), win("mpv"), win("foot")]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].windows.len(), 2);
    }

    #[test]
    fn window_meets_its_pinned_app_through_the_key() {
        // A window's app id can differ from the desktop entry's id.
        let key_of = |id: &str| {
            if id == "org.mozilla.firefox" {
                "firefox".to_string()
            } else {
                id.to_string()
            }
        };
        let items = dock_model::build(
            &items(vec![app("1", "firefox")]),
            &[win("org.mozilla.firefox")],
            Some(&key_of),
            false,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].windows.len(), 1);
    }

    #[test]
    fn an_item_is_shown_once() {
        assert_eq!(
            build(vec![app("1", "a"), app("1", "a"), app("2", "b")], &[]).len(),
            2
        );
    }

    #[test]
    fn two_items_of_one_app_give_the_windows_to_the_first() {
        // Launcher3 allows several shortcuts of one app; the running line goes to the first.
        let items = build(vec![app("1", "a"), app("2", "a")], &[win("a")]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].windows.len(), 1);
        assert_eq!(items[1].windows.len(), 0);
    }

    #[test]
    fn folder_entry() {
        let items = build(
            vec![folder(
                "3",
                "Internet",
                vec![app("4", "firefox"), app("5", "thunderbird")],
            )],
            &[],
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].key, "item:3");
        assert_eq!(items[0].kind, Kind::Folder);
        assert_eq!(items[0].name, "Internet");
        assert_eq!(items[0].app_id, "");
        let member = |id: &str, app_id: &str| Member {
            id: id.to_string(),
            app_id: app_id.to_string(),
        };
        assert_eq!(
            items[0].members,
            [member("4", "firefox"), member("5", "thunderbird")]
        );
        assert!(items[0].pinned);
    }

    #[test]
    fn an_app_in_a_dock_folder_with_windows_shows_as_running() {
        let items = build(
            vec![
                folder("3", "", vec![app("4", "firefox"), app("5", "mpv")]),
                app("6", "foot"),
            ],
            &[win("firefox"), win("foot")],
        );
        assert_eq!(keys(&items), ["item:3", "item:6", "run:firefox"]);
        assert_eq!(
            items[0].windows.len(),
            0,
            "a folder has no windows of its own"
        );
        assert_eq!(items[2].windows.len(), 1);
        assert_eq!(items[1].windows.len(), 1);
    }

    #[test]
    fn broken_items_are_skipped() {
        let widget = Resolved {
            id: "3".to_string(),
            kind: Kind::Unknown,
            ..Resolved::default()
        };
        let listed = vec![
            None,
            Some(app("", "x")),
            Some(Resolved {
                id: "2".to_string(),
                kind: Kind::App,
                ..Resolved::default()
            }),
            Some(widget),
            Some(app("4", "y")),
        ];
        let items = dock_model::build::<Win>(&listed, &[], None, false);
        assert_eq!(keys(&items), ["item:4"]);
    }

    #[test]
    fn pinned_count() {
        assert_eq!(
            dock_model::pinned_count(&build(vec![app("1", "a"), app("2", "b")], &[win("c")])),
            2
        );
        assert_eq!(dock_model::pinned_count(&build(vec![], &[win("c")])), 0);
        assert_eq!(dock_model::pinned_count::<Win>(&[]), 0);
    }

    #[test]
    fn next_window_cycles() {
        let windows = [win("a"), active("a"), win("a")];
        assert!(std::ptr::eq(
            dock_model::next_window(&windows).unwrap(),
            &windows[2]
        ));
        let none_active = [win("a"), win("a")];
        assert!(std::ptr::eq(
            dock_model::next_window(&none_active).unwrap(),
            &none_active[0]
        ));
        assert_eq!(dock_model::next_window::<Win>(&[]), None);
        let last = [win("a"), active("a")];
        assert!(std::ptr::eq(
            dock_model::next_window(&last).unwrap(),
            &last[0]
        ));
    }

    // A 14-inch laptop's dock: a 56 px strip along the right edge, 44 px icons 12 px apart; the window area has the
    // frame's bands around it.
    fn column() -> PlaceInput {
        PlaceInput {
            vertical: true,
            lead: 0.0,
            strip: Rect::new(1844.0, 0.0, 56.0, 1080.0),
            span: Rect::new(20.0, 30.0, 1824.0, 1030.0),
            icon_size: 44.0,
            spacing: 12.0,
            apps: 3,
            buttons: None,
        }
    }

    #[test]
    fn content_length() {
        assert_close(dock_model::content_length(44.0, 12.0, 0, None), 44.0);
        assert_close(
            dock_model::content_length(44.0, 12.0, 3, None),
            4.0 * 44.0 + 3.0 * 12.0,
        );
    }

    #[test]
    fn column_is_centred_along_the_window_area() {
        let placed = dock_model::place(&column());
        let length = dock_model::content_length(44.0, 12.0, 3, None);
        assert_close(placed.content.height, length);
        assert_close(placed.content.y, 30.0 + (1030.0 - length) / 2.0);
        assert_close(placed.content.x, 1844.0 + 6.0);
        assert_close(placed.content.width, 44.0);
        assert!(!placed.overflow);
    }

    #[test]
    fn the_all_apps_button_is_first() {
        let placed = dock_model::place(&column());
        assert_close(placed.button.x, placed.content.x);
        assert_close(placed.button.y, placed.content.y);
        assert_close(placed.button.width, 44.0);
        assert_close(placed.button.height, 44.0);
    }

    #[test]
    fn row_at_the_bottom() {
        let placed = dock_model::place(&PlaceInput {
            vertical: false,
            lead: 0.0,
            strip: Rect::new(0.0, 1850.0, 1080.0, 64.0),
            span: Rect::new(0.0, 24.0, 1080.0, 1826.0),
            icon_size: 48.0,
            spacing: 12.0,
            apps: 2,
            buttons: None,
        });
        let length = 3.0 * 48.0 + 2.0 * 12.0;
        assert_close(placed.content.x, (1080.0 - length) / 2.0);
        assert_close(placed.content.width, length);
        assert_close(placed.content.y, 1850.0 + 8.0);
        assert_close(placed.content.height, 48.0);
        assert_close(placed.button.x, placed.content.x);
    }

    #[test]
    fn content_longer_than_the_room_scrolls() {
        let placed = dock_model::place(&PlaceInput {
            apps: 40,
            ..column()
        });
        assert!(placed.overflow);
        // It keeps a padding clear of the window area's ends, the room of the corners.
        assert_close(placed.content.y, 30.0 + 6.0);
        assert_close(placed.content.height, 1030.0 - 12.0);
    }

    #[test]
    fn one_app_fits_exactly_without_scrolling() {
        let placed = dock_model::place(&PlaceInput {
            apps: 0,
            ..column()
        });
        assert!(!placed.overflow);
        assert_close(placed.content.height, 44.0);
    }

    #[test]
    fn placement_carries_its_slot() {
        let placed = dock_model::place(&column());
        assert_close(placed.slot, 56.0);
        assert_close(placed.icon_size, 44.0);
        assert!(placed.vertical);
    }

    #[test]
    fn slot_start_after_the_all_apps_button() {
        let placed = dock_model::place(&column());
        assert_close(
            dock_model::slot_start(&placed, 0, 0.0),
            placed.content.y + 56.0,
        );
        assert_close(
            dock_model::slot_start(&placed, 2, 0.0),
            placed.content.y + 3.0 * 56.0,
        );
        assert_close(
            dock_model::slot_start(&placed, 0, 20.0),
            placed.content.y + 56.0 - 20.0,
        );
    }

    #[test]
    fn tablet_mode_shows_the_items_only() {
        // Tablet mode: the items keep their windows, the apps with windows that are in no item stay out.
        let dock_items = items(vec![
            app("1", "firefox"),
            folder("3", "", vec![app("4", "mpv")]),
        ]);
        let items = dock_model::build(
            &dock_items,
            &[active("firefox"), win("foot"), win("mpv")],
            None,
            true,
        );
        assert_eq!(keys(&items), ["item:1", "item:3"]);
        assert_eq!(items[0].windows.len(), 1);
        assert_eq!(
            items[1].windows.len(),
            0,
            "a folder has no windows of its own"
        );
        assert_eq!(
            dock_model::build::<Win>(&[], &[win("foot")], None, true).len(),
            0
        );
    }

    #[test]
    fn the_buttons_before_the_apps() {
        assert_close(
            dock_model::content_length(44.0, 12.0, 3, Some(2)),
            5.0 * 44.0 + 4.0 * 12.0,
        );
        assert_close(
            dock_model::content_length(44.0, 12.0, 3, Some(0)),
            3.0 * 44.0 + 2.0 * 12.0,
        );
        assert_close(dock_model::content_length(44.0, 12.0, 0, Some(0)), 0.0);
        assert_close(
            dock_model::content_length(44.0, 12.0, 0, Some(2)),
            2.0 * 44.0 + 12.0,
        );
        let two = dock_model::place(&PlaceInput {
            buttons: Some(2),
            ..column()
        });
        assert_close(two.content.height, 5.0 * 44.0 + 4.0 * 12.0);
        assert_eq!(two.buttons, 2);
        assert_close(
            dock_model::slot_start(&two, 0, 0.0),
            two.content.y + 2.0 * 56.0,
        );
        let none = dock_model::place(&PlaceInput {
            buttons: Some(0),
            ..column()
        });
        assert_close(none.content.height, 3.0 * 44.0 + 2.0 * 12.0);
        assert_close(dock_model::slot_start(&none, 0, 0.0), none.content.y);
        assert_eq!(
            dock_model::insertion_index(&none, none.content.y + 10.0, 3, 0.0),
            0
        );
        assert_eq!(
            dock_model::insertion_index(&none, none.content.y + 56.0 + 30.0, 3, 0.0),
            2
        );
        assert_eq!(
            dock_model::place(&column()).buttons,
            1,
            "one where the count is not given"
        );
    }

    #[test]
    fn insertion_index_borders_are_the_items_centres() {
        let placed = dock_model::place(&column());
        let first = dock_model::slot_start(&placed, 0, 0.0);
        assert_eq!(
            dock_model::insertion_index(&placed, first - 100.0, 3, 0.0),
            0,
            "before the first: 0"
        );
        assert_eq!(
            dock_model::insertion_index(&placed, first + 10.0, 3, 0.0),
            0
        );
        // Past the first item's centre (22 px in) plus half the spacing, the place after it.
        assert_eq!(
            dock_model::insertion_index(&placed, first + 29.0, 3, 0.0),
            1
        );
        assert_eq!(
            dock_model::insertion_index(&placed, first + 2.0 * 56.0 + 5.0, 3, 0.0),
            2
        );
        assert_eq!(
            dock_model::insertion_index(&placed, first + 1000.0, 3, 0.0),
            3,
            "after the last: the end"
        );
    }

    #[test]
    fn no_room_keeps_every_slot() {
        let layout = dock_model::layout_slots(4, 3, 1, -1);
        assert_eq!(
            layout.slots,
            [0, 1, 2, 3],
            "the dragged item keeps its place until the drop"
        );
        assert_eq!(layout.total, 4);
        assert_eq!(layout.room, -1);
    }

    #[test]
    fn room_for_an_icon_from_elsewhere() {
        // Three pinned, one running; an icon from all apps held at index 1.
        let layout = dock_model::layout_slots(4, 3, -1, 1);
        assert_eq!(layout.slots, [0, 2, 3, 4]);
        assert_eq!(layout.total, 5, "one slot more");
        assert_eq!(dock_model::layout_slots(4, 3, -1, 0).slots, [1, 2, 3, 4]);
        assert_eq!(
            dock_model::layout_slots(4, 3, -1, 3).slots,
            [0, 1, 2, 4],
            "at the end of the pinned ones: the running app moves on"
        );
        assert_eq!(
            dock_model::layout_slots(4, 3, -1, 9).room,
            3,
            "clamped to the end"
        );
    }

    #[test]
    fn room_for_an_item_moved_in_the_dock() {
        // The item at 0 dragged to index 2 (an index without it): the others close up and open the room after them.
        let forward = dock_model::layout_slots(4, 3, 0, 2);
        assert_eq!(forward.slots, [2, 0, 1, 3]);
        assert_eq!(forward.total, 4, "the dock keeps its length");
        let back = dock_model::layout_slots(4, 3, 2, 0);
        assert_eq!(back.slots, [1, 2, 0, 3]);
        assert_eq!(
            dock_model::layout_slots(3, 3, 1, 1).slots,
            [0, 1, 2],
            "back at its own place nothing moves"
        );
        assert_eq!(
            dock_model::layout_slots(3, 3, 1, 5).room,
            2,
            "clamped to the last place without it"
        );
    }

    #[test]
    fn dropped_item_lands_where_the_room_was() {
        // After the drop the model has the item at the room's index and no room: the slots match the room's, so
        // nothing jumps.
        let during = dock_model::layout_slots(3, 2, -1, 1);
        let after = dock_model::layout_slots(4, 3, -1, -1);
        assert_eq!(during.slots[0], after.slots[0]);
        assert_eq!(during.slots[1], after.slots[2], "the item after the room");
        assert_eq!(during.slots[2], after.slots[3], "the running app");
        assert_eq!(during.total, after.total);
    }

    fn zone_parts(entries: &[Entry<Win>]) -> (Placement, Placement) {
        let apps = i32::try_from(entries.len()).unwrap();
        (
            dock_model::place(&PlaceInput { apps, ..column() }),
            dock_model::place(&PlaceInput {
                apps: apps + 1,
                ..column()
            }),
        )
    }

    fn zone_input(entries: &[Entry<Win>]) -> ZoneInput<'_, Win> {
        let (placement, drop_placement) = zone_parts(entries);
        ZoneInput {
            vertical: true,
            dock: Rect::new(1844.0, 0.0, 56.0, 1080.0),
            span: column().span,
            padding: 6.0,
            placement,
            drop_placement: Some(drop_placement),
            scroll: 0.0,
            entries,
        }
    }

    #[test]
    fn zone() {
        let entries = build(
            vec![
                app("1", "a"),
                folder("2", "F", vec![app("3", "b"), app("4", "c")]),
                app("5", "d"),
            ],
            &[],
        );
        let input = zone_input(&entries);
        let zone = dock_model::zone(&input);
        assert_eq!(
            zone.rect,
            Rect::new(1844.0, 30.0, 56.0, 1030.0),
            "the dock's column along the window area"
        );
        assert!(zone.vertical);
        assert_close(zone.slot, 56.0);
        assert_close(zone.icon_size, 44.0);
        assert_eq!(zone.pinned_count, 3);
        assert_close(zone.first_slot, input.placement.content.y + 56.0);
        assert_close(zone.drop_first_slot.unwrap(), zone.first_slot - 28.0);
        let ids: Vec<&str> = zone.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "5"]);
        assert_eq!(zone.items[1].kind, Kind::Folder);
        assert_eq!(zone.items[0].app, "a");
        assert_eq!(
            zone.items[0].center,
            Point::new(1844.0 + 6.0 + 22.0, zone.first_slot + 22.0)
        );
        assert_close(zone.items[2].center.y, zone.first_slot + 2.0 * 56.0 + 22.0);
    }

    #[test]
    fn zone_moves_with_the_dock_and_the_scroll() {
        let entries = build(vec![app("1", "a")], &[]);
        let mut input = zone_input(&entries);
        let at_rest = dock_model::slot_start(&input.placement, 0, 0.0);
        input.dock = Rect::new(600.0, 0.0, 56.0, 1080.0);
        input.scroll = 10.0;
        let zone = dock_model::zone(&input);
        assert_close(zone.rect.x, 600.0);
        assert_close(zone.items[0].center.x, 600.0 + 6.0 + 22.0);
        assert_close(zone.first_slot, at_rest - 10.0);
    }

    #[test]
    fn zone_of_a_row() {
        let placement = dock_model::place(&PlaceInput {
            vertical: false,
            lead: 0.0,
            strip: Rect::new(0.0, 1216.0, 800.0, 64.0),
            span: Rect::new(10.0, 24.0, 780.0, 1192.0),
            icon_size: 48.0,
            spacing: 12.0,
            apps: 2,
            buttons: None,
        });
        let entries = build(vec![app("1", "a"), app("2", "b")], &[]);
        let zone = dock_model::zone(&ZoneInput {
            vertical: false,
            dock: Rect::new(0.0, 1216.0, 800.0, 64.0),
            span: Rect::new(10.0, 24.0, 780.0, 1192.0),
            padding: 8.0,
            placement,
            drop_placement: None,
            scroll: 0.0,
            entries: &entries,
        });
        assert_eq!(zone.rect, Rect::new(10.0, 1216.0, 780.0, 64.0));
        assert_eq!(
            zone.items[1].center,
            Point::new(
                placement.content.x + 60.0 + 60.0 + 24.0,
                1216.0 + 8.0 + 24.0
            )
        );
        assert_close(zone.drop_first_slot.unwrap(), zone.first_slot);
    }

    // The zone resolves (Core/js/dragTargets.js) to the index insertionIndex gives, and to a fold on an item's centre.
    #[test]
    fn zone_resolves_as_the_dock_places_it() {
        let entries = build(vec![app("1", "a"), app("2", "b"), app("3", "c")], &[]);
        let input = zone_input(&entries);
        let zone = dock_model::zone(&input);
        let x = zone.items[0].center.x;
        let first_slot = zone.first_slot;
        let second_y = zone.items[1].center.y;
        let zones = Zones {
            dock: Some(zone),
            ..Zones::default()
        };
        let dragged = Dragged {
            id: String::new(),
            kind: Kind::App,
            app: "z".to_string(),
        };
        let from_all_apps = Source::new(Container::AllApps, Container::Unplaced);
        for along in [
            first_slot - 40.0,
            first_slot + 30.0,
            first_slot + 90.0,
            first_slot + 140.0,
            first_slot + 300.0,
        ] {
            let target =
                drag_targets::resolve(Some(&zones), x, along, Some(&dragged), Some(&from_all_apps));
            let Target::Dock { index, .. } = target else {
                panic!("not the dock: {target:?}");
            };
            assert_eq!(
                index as i32,
                dock_model::insertion_index(&input.placement, along, 3, 0.0),
                "at {along}"
            );
        }
        let on_second = drag_targets::resolve(
            Some(&zones),
            x,
            second_y,
            Some(&dragged),
            Some(&from_all_apps),
        );
        assert!(
            matches!(&on_second, Target::Dock { over_item, folder: true, .. } if over_item == "2"),
            "{on_second:?}"
        );
        // The dragged dock item does not count: its own place is the same index on either side of it.
        let own = Dragged {
            id: "2".to_string(),
            kind: Kind::App,
            app: "b".to_string(),
        };
        let source = Source {
            container: Container::Dock,
            index: Some(1),
            ..Source::default()
        };
        let before =
            drag_targets::resolve(Some(&zones), x, second_y - 20.0, Some(&own), Some(&source));
        let after =
            drag_targets::resolve(Some(&zones), x, second_y + 20.0, Some(&own), Some(&source));
        let Target::Dock {
            index: before_index,
            folder: before_folder,
            ..
        } = before
        else {
            panic!("not the dock: {before:?}");
        };
        let Target::Dock {
            index: after_index, ..
        } = after
        else {
            panic!("not the dock: {after:?}");
        };
        assert_eq!(before_index, 1);
        assert_eq!(after_index, 1);
        assert!(!before_folder);
        // Its room: no slot moves.
        assert_eq!(
            dock_model::layout_slots(3, 3, 1, after_index as i32).slots,
            [0, 1, 2]
        );
    }
}
