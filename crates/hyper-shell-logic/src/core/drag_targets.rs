// Ported from hyper-shell (Apache-2.0):
//   Core/js/dragTargets.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the zones, the item and the source are typed structs (a zone that is not there is `None`); the fields that
// every producer of a zone sets (`firstSlot`, `slot`, `iconSize`, `pinnedCount` of the dock) are plain, where the JS
// takes defaults for them (`??`); a target is the `Target` enum, whose `kind()` is the JS `kind` string.

use super::home_grid::{self, Dragged, DropMode, Layout, Placement};
use super::home_items::{Container, Kind};
use super::uninstall::Classified;
use crate::geometry::{Point, Rect};
use crate::js::round;

// Where a dragged icon would land: the drop target under the finger, found from the geometry each window publishes for
// its screen (Core/DragController.qml publishZone), never by hit tests across windows (Wayland keeps the touch with the
// window it went down on). After Launcher3's DragController.findDropTarget and its drop targets (AOSP
// android17-qpr2-release: DropTargetBar and ButtonDropTarget, Folder, Hotseat, Workspace with CellLayout, and the
// folder creation of Workspace.willCreateUserFolder).
//
// zones (one screen's, all rects { x, y, width, height } in the screen's logical px; a zone that is not there is
// missing):
//   dropBar      while the bar shows: { buttons: [{ name: "cancel" | "remove" | "desktop" | "uninstall", rect }] }
//   folderPanel  an open folder: { folderId, rect, columns, origin: { x, y }, slot: { w, h }, cells: [{ itemId, rect,
//                iconRect }] }; cells in order (the dragged item, if it is one of them, is skipped), origin the first
//                slot's top-left, slot a cell's step, iconRect (optional) the icon in the cell
//   dock         always: { rect, vertical, firstSlot, slot, iconSize, pinnedCount, items: [{ id, kind, app,
//                center: { x, y } }] }; rect moves with all apps; firstSlot: the coordinate along the edge where the
//                first pinned slot starts (after the all apps button); slot: iconSize + spacing; items: the pinned
//                items with their centres at rest (without the room the dock makes during a drag); optional
//                dropFirstSlot: where the first slot starts once the dragged icon is in the dock (the row is centred,
//                so an icon from outside moves it half a slot), for where a drop lands
//   allApps      while all apps is open: { rect, iconSize, cells: [{ id, kind: "app" | "folder", app, folderId, rect,
//                iconCenter: { x, y } }] }, the visible cells; id is the app id of an app cell, the folder id of a
//                folder
//   desktop      while the desktop shows: { layout (HomeGrid.layout), iconSize, placements: [{ item, col, row, kind,
//                app }] }
//   desktopGrid  always (no drop target itself, not in ORDER): { layout, placements } of the screen's desktop, for the
//                desktop button, which adds an app to the desktop while all apps still hides it
// item: the dragged item { id, kind, app } (id "" for an app lifted from all apps); source: where it comes from
// { container, host, output, folderId, index, col, row, rect }.

/// The zones in the order they are looked at.
pub const ORDER: [&str; 5] = ["dropBar", "folderPanel", "dock", "allApps", "desktop"];

/// A button of the drop target bar.
#[derive(Debug, Clone, PartialEq)]
pub struct DropBarButton {
    pub name: String,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DropBarZone {
    pub buttons: Vec<DropBarButton>,
}

/// A cell of an open folder.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderCell {
    pub item_id: String,
    pub rect: Rect,
    /// The icon in the cell.
    pub icon_rect: Option<Rect>,
}

/// A slot's step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderPanelZone {
    pub folder_id: String,
    pub rect: Rect,
    /// Default 1.
    pub columns: Option<i32>,
    /// The first slot's top-left (default the rect's).
    pub origin: Option<Point>,
    /// A cell's step (default 1 x 1).
    pub slot: Option<Slot>,
    pub cells: Vec<FolderCell>,
}

/// A pinned item of the dock with its centre at rest.
#[derive(Debug, Clone, PartialEq)]
pub struct DockZoneItem {
    pub id: String,
    pub kind: Kind,
    pub app: String,
    pub center: Point,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DockZone {
    pub rect: Rect,
    pub vertical: bool,
    pub first_slot: f64,
    /// Where the first slot starts once the dragged icon is in the dock.
    pub drop_first_slot: Option<f64>,
    /// `iconSize + spacing`.
    pub slot: f64,
    pub icon_size: f64,
    pub pinned_count: usize,
    pub items: Vec<DockZoneItem>,
}

/// A visible cell of all apps.
#[derive(Debug, Clone, PartialEq)]
pub struct AllAppsCell {
    /// The app id of an app cell, the folder id of a folder.
    pub id: String,
    pub kind: Kind,
    pub app: String,
    pub folder_id: String,
    pub rect: Rect,
    /// Default: the rect's centre.
    pub icon_center: Option<Point>,
    pub icon_size: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AllAppsZone {
    pub rect: Rect,
    pub icon_size: Option<f64>,
    pub cells: Vec<AllAppsCell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesktopZone {
    pub layout: Option<Layout>,
    pub icon_size: f64,
    pub placements: Vec<Placement>,
}

/// The screen's desktop, for the desktop button.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopGridZone {
    pub layout: Layout,
    pub placements: Vec<Placement>,
}

/// The zones one screen publishes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Zones {
    pub drop_bar: Option<DropBarZone>,
    pub folder_panel: Option<FolderPanelZone>,
    pub dock: Option<DockZone>,
    pub all_apps: Option<AllAppsZone>,
    pub desktop: Option<DesktopZone>,
    pub desktop_grid: Option<DesktopGridZone>,
}

/// Where the dragged item comes from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source {
    pub container: Container,
    pub host: Container,
    pub output: String,
    pub folder_id: String,
    pub index: Option<i64>,
    pub col: Option<i32>,
    pub row: Option<i32>,
    pub rect: Option<Rect>,
}

impl Source {
    /// A source of a container and its host.
    pub fn new(container: Container, host: Container) -> Self {
        Self {
            container,
            host,
            ..Self::default()
        }
    }
}

// The target under the finger at (x, y), by ORDER (the drop bar over an open folder over the dock over all apps over
// the desktop):
//   { kind: "dropButton", name }
//   { kind: "folderPanel", folderId, index }        index: the cell under the finger, else the slot by position, at
//                                                   most the end (an insertion index without the dragged item)
//   { kind: "dock", index, overItem, folder }       index: insertion index (without the dragged dock item); overItem:
//                                                   the pinned item within the folder radius ("" none); folder: a drop
//                                                   folds onto overItem
//   { kind: "allApps", overEntry, folder }          overEntry: the cell within the folder radius (null none)
//   { kind: "desktop", col, row, occupant, distance, mode }   mode "place" | "reorder" | "folder" (HomeGrid.dropMode)
//   { kind: "none" }
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    DropButton {
        name: String,
    },
    FolderPanel {
        folder_id: String,
        index: usize,
    },
    Dock {
        index: usize,
        over_item: String,
        folder: bool,
    },
    AllApps {
        over_entry: Option<AllAppsCell>,
        folder: bool,
    },
    Desktop(DropMode),
    None,
}

impl Target {
    /// The `kind` of the JS object.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::DropButton { .. } => "dropButton",
            Self::FolderPanel { .. } => "folderPanel",
            Self::Dock { .. } => "dock",
            Self::AllApps { .. } => "allApps",
            Self::Desktop(_) => "desktop",
            Self::None => "none",
        }
    }
}

pub fn folder_radius(icon_size: f64) -> f64 {
    home_grid::folder_radius(icon_size)
}

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    low.max(high.min(value))
}

// Whether the dragged item may fold onto an icon: only apps fold (Launcher3 has no folders in folders), and an app
// does not fold onto an icon of the same app or onto itself.
pub fn foldable(item: Option<&Dragged>, kind: Kind, app: &str, id: &str) -> bool {
    let Some(item) = item else {
        return false;
    };
    if item.kind != Kind::App {
        return false;
    }
    if !id.is_empty() && !item.id.is_empty() && id == item.id {
        return false;
    }
    !(kind == Kind::App && !app.is_empty() && app == item.app)
}

fn resolve_drop_bar(zone: &DropBarZone, x: f64, y: f64) -> Option<Target> {
    zone.buttons
        .iter()
        .find(|button| button.rect.contains(x, y))
        .map(|button| Target::DropButton {
            name: button.name.clone(),
        })
}

fn is_dragged(item: Option<&Dragged>, id: &str) -> bool {
    item.is_some_and(|item| !item.id.is_empty() && item.id == id)
}

fn resolve_folder_panel(
    zone: &FolderPanelZone,
    x: f64,
    y: f64,
    item: Option<&Dragged>,
) -> Option<Target> {
    if !zone.rect.contains(x, y) {
        return None;
    }
    let cells: Vec<&FolderCell> = zone
        .cells
        .iter()
        .filter(|cell| !is_dragged(item, &cell.item_id))
        .collect();
    let index = match cells.iter().position(|cell| cell.rect.contains(x, y)) {
        Some(index) => index,
        None => {
            let columns = f64::from(zone.columns.unwrap_or(1).max(1));
            let slot = zone.slot.unwrap_or(Slot { w: 1.0, h: 1.0 });
            let origin = zone.origin.unwrap_or(Point {
                x: zone.rect.x,
                y: zone.rect.y,
            });
            let col = clamp(
                ((x - origin.x) / slot.w.max(1.0)).floor(),
                0.0,
                columns - 1.0,
            );
            let row = ((y - origin.y) / slot.h.max(1.0)).floor().max(0.0);
            clamp(row * columns + col, 0.0, cells.len() as f64) as usize
        }
    };
    Some(Target::FolderPanel {
        folder_id: zone.folder_id.clone(),
        index,
    })
}

// Hotseat: the insertion index along the edge from the slots at rest (round((along − firstSlot) / slot), so the border
// between two places is an item's centre), in the dock without the dragged item when it comes from the dock; the item
// whose centre is within the folder radius of the finger is the one a drop folds onto.
fn resolve_dock(
    zone: &DockZone,
    x: f64,
    y: f64,
    item: Option<&Dragged>,
    source: Option<&Source>,
) -> Option<Target> {
    if !zone.rect.contains(x, y) {
        return None;
    }
    let along = if zone.vertical { y } else { x };
    let slot = zone.slot.max(1.0);
    let pinned = zone.pinned_count as f64;
    let mut index = clamp(round((along - zone.first_slot) / slot), 0.0, pinned) as usize;
    let from_dock = source.is_some_and(|source| {
        source.container == Container::Dock
            && source
                .index
                .is_some_and(|at| at >= 0 && (at as f64) < pinned)
    });
    if from_dock
        && source
            .and_then(|source| source.index)
            .is_some_and(|at| index as i64 > at)
    {
        index -= 1;
    }
    let mut over_item = "";
    let mut over_kind = Kind::Unknown;
    let mut over_app = "";
    let radius = folder_radius(zone.icon_size);
    let mut best = f64::INFINITY;
    for entry in &zone.items {
        if is_dragged(item, &entry.id) {
            continue;
        }
        let distance = (x - entry.center.x).hypot(y - entry.center.y);
        if distance <= radius && distance < best {
            best = distance;
            over_item = &entry.id;
            over_kind = entry.kind;
            over_app = &entry.app;
        }
    }
    Some(Target::Dock {
        index,
        over_item: over_item.to_string(),
        folder: !over_item.is_empty() && foldable(item, over_kind, over_app, over_item),
    })
}

fn resolve_all_apps(zone: &AllAppsZone, x: f64, y: f64, item: Option<&Dragged>) -> Option<Target> {
    if !zone.rect.contains(x, y) {
        return None;
    }
    let mut over_entry: Option<&AllAppsCell> = None;
    let mut best = f64::INFINITY;
    for cell in &zone.cells {
        let icon_size = zone
            .icon_size
            .or(cell.icon_size)
            .unwrap_or_else(|| cell.rect.width.min(cell.rect.height) / 2.0);
        let center = cell.icon_center.unwrap_or(Point {
            x: cell.rect.x + cell.rect.width / 2.0,
            y: cell.rect.y + cell.rect.height / 2.0,
        });
        let distance = (x - center.x).hypot(y - center.y);
        if distance <= folder_radius(icon_size) && distance < best {
            best = distance;
            over_entry = Some(cell);
        }
    }
    let own_id = |cell: &AllAppsCell| {
        if cell.folder_id.is_empty() {
            cell.id.clone()
        } else {
            cell.folder_id.clone()
        }
    };
    // The dragged folder's own cell is not something to drop on.
    if let Some(cell) = over_entry
        && cell.kind == Kind::Folder
        && let Some(item) = item
        && item.kind == Kind::Folder
        && own_id(cell) == item.id
    {
        over_entry = None;
    }
    let folder = over_entry.is_some_and(|cell| {
        let id = if cell.kind == Kind::Folder {
            own_id(cell)
        } else {
            String::new()
        };
        foldable(item, cell.kind, &cell.app, &id)
    });
    Some(Target::AllApps {
        over_entry: over_entry.cloned(),
        folder,
    })
}

fn resolve_desktop(zone: &DesktopZone, x: f64, y: f64, item: Option<&Dragged>) -> Option<Target> {
    let layout = zone.layout.as_ref()?;
    if !home_grid::contains(layout, x, y) {
        return None;
    }
    let fallback = Dragged::from_id("");
    let drop = home_grid::drop_mode(layout, &zone.placements, item.unwrap_or(&fallback), x, y);
    Some(Target::Desktop(drop))
}

pub fn resolve(
    zones: Option<&Zones>,
    x: f64,
    y: f64,
    item: Option<&Dragged>,
    source: Option<&Source>,
) -> Target {
    let Some(all) = zones else {
        return Target::None;
    };
    for name in ORDER {
        let target = match name {
            "dropBar" => all
                .drop_bar
                .as_ref()
                .and_then(|zone| resolve_drop_bar(zone, x, y)),
            "folderPanel" => all
                .folder_panel
                .as_ref()
                .and_then(|zone| resolve_folder_panel(zone, x, y, item)),
            "dock" => all
                .dock
                .as_ref()
                .and_then(|zone| resolve_dock(zone, x, y, item, source)),
            "allApps" => all
                .all_apps
                .as_ref()
                .and_then(|zone| resolve_all_apps(zone, x, y, item)),
            _ => all
                .desktop
                .as_ref()
                .and_then(|zone| resolve_desktop(zone, x, y, item)),
        };
        if let Some(target) = target {
            return target;
        }
    }
    Target::None
}

// The buttons of the drop target bar for a drag: DeleteDropTarget says "cancel" for an item that is not on the home
// screen (from all apps: dropping it there only cancels the drag) and "remove" for one on the desktop, in the dock or
// in a folder; SecondaryDropTarget adds "uninstall" when the app can be uninstalled (uninstallInfo: Uninstall.classify
// of its desktop entry, null for a folder or an app that cannot). An icon lifted in all apps (from its cells or one of
// its folders) also gets "desktop", which Launcher3 has no need of (its all apps closes as the drag starts, and has no
// folders to make): all apps stays open for folders, and this is the way from it to the desktop. Hovered, it closes all
// apps as SpringLoadedDragController's hover does and the desktop shows for the drop; dropped on, it adds the app to the
// desktop's first free cell, where Launcher3 adds an app put on the home screen (WorkspaceItemSpaceFinder).
pub fn drop_buttons(
    source: Option<&Source>,
    uninstall_info: Option<&Classified>,
) -> Vec<&'static str> {
    let mut buttons = vec![
        if source.is_some_and(|source| source.container == Container::AllApps) {
            "cancel"
        } else {
            "remove"
        },
    ];
    if source.is_some_and(|source| source.host == Container::AllApps) {
        buttons.push("desktop");
    }
    if uninstall_info.is_some() {
        buttons.push("uninstall");
    }
    buttons
}

// Two targets mean the same place (no need to restart a timer or to republish).
pub fn same(a: Option<&Target>, b: Option<&Target>) -> bool {
    a == b
}

#[cfg(test)]
mod tests {
    use super as drag_targets;
    use super::{
        AllAppsCell, AllAppsZone, Container, DesktopZone, DockZone, DockZoneItem, DropBarButton,
        DropBarZone, FolderCell, FolderPanelZone, Slot, Source, Target, Zones,
    };
    use super::{Classified, Dragged, Kind, Layout, Placement, Point, Rect};
    use crate::core::home_grid::{self, DropKind, LayoutInput};
    use crate::test_util::assert_close;

    fn dragged(id: &str, kind: Kind, app: &str) -> Dragged {
        Dragged {
            id: id.to_string(),
            kind,
            app: app.to_string(),
        }
    }

    fn app() -> Dragged {
        dragged("", Kind::App, "mpv")
    }

    fn app_item() -> Dragged {
        dragged("7", Kind::App, "mpv")
    }

    fn folder_item() -> Dragged {
        dragged("8", Kind::Folder, "")
    }

    fn from_all_apps() -> Source {
        Source::new(Container::AllApps, Container::AllApps)
    }

    fn resolve(zones: &Zones, x: f64, y: f64, item: &Dragged, source: &Source) -> Target {
        drag_targets::resolve(Some(zones), x, y, Some(item), Some(source))
    }

    // A vertical dock at x 1300..1356: the all apps button, then three items from y 200 every 56 px (44 px icons).
    fn dock() -> DockZone {
        let item = |id: &str, kind: Kind, app: &str, y: f64| DockZoneItem {
            id: id.to_string(),
            kind,
            app: app.to_string(),
            center: Point::new(1328.0, y),
        };
        DockZone {
            rect: Rect::new(1300.0, 0.0, 56.0, 1080.0),
            vertical: true,
            first_slot: 200.0,
            drop_first_slot: None,
            slot: 56.0,
            icon_size: 44.0,
            pinned_count: 3,
            items: vec![
                item("1", Kind::App, "firefox", 222.0),
                item("2", Kind::Folder, "", 278.0),
                item("7", Kind::App, "mpv", 334.0),
            ],
        }
    }

    fn all_apps() -> AllAppsZone {
        let cell =
            |id: &str, kind: Kind, app: &str, folder_id: &str, x: f64, center_x: f64| AllAppsCell {
                id: id.to_string(),
                kind,
                app: app.to_string(),
                folder_id: folder_id.to_string(),
                rect: Rect::new(x, 100.0, 120.0, 120.0),
                icon_center: Some(Point::new(center_x, 140.0)),
                icon_size: None,
            };
        AllAppsZone {
            rect: Rect::new(0.0, 0.0, 1300.0, 1080.0),
            icon_size: Some(56.0),
            cells: vec![
                cell(
                    "org.gnome.Nautilus",
                    Kind::App,
                    "org.gnome.Nautilus",
                    "",
                    100.0,
                    160.0,
                ),
                cell("9", Kind::Folder, "", "9", 220.0, 280.0),
                cell("mpv", Kind::App, "mpv", "", 340.0, 400.0),
            ],
        }
    }

    fn desktop() -> DesktopZone {
        let layout = home_grid::layout(&LayoutInput::new(
            Rect::new(0.0, 30.0, 1200.0, 1050.0),
            6,
            5,
            60.0,
        ));
        DesktopZone {
            layout: Some(layout),
            icon_size: 60.0,
            placements: vec![Placement::new("3", 0, 0).with_app(Kind::App, "gimp")],
        }
    }

    fn desktop_layout(zones: &Zones) -> Layout {
        zones.desktop.as_ref().and_then(|zone| zone.layout).unwrap()
    }

    #[test]
    fn nothing_is_none() {
        assert_eq!(
            resolve(&Zones::default(), 10.0, 10.0, &app(), &from_all_apps()),
            Target::None
        );
        assert_eq!(
            drag_targets::resolve(None, 10.0, 10.0, Some(&app()), Some(&from_all_apps())).kind(),
            "none"
        );
    }

    #[test]
    fn zone_priority() {
        let mut zones = Zones {
            drop_bar: Some(DropBarZone {
                buttons: vec![DropBarButton {
                    name: "cancel".to_string(),
                    rect: Rect::new(500.0, 40.0, 120.0, 56.0),
                }],
            }),
            all_apps: Some(all_apps()),
            desktop: Some(desktop()),
            ..Zones::default()
        };
        let at = |zones: &Zones, x, y| resolve(zones, x, y, &app(), &from_all_apps());
        assert_eq!(
            at(&zones, 550.0, 60.0),
            Target::DropButton {
                name: "cancel".to_string()
            },
            "the bar over all apps"
        );
        assert_eq!(
            at(&zones, 700.0, 500.0).kind(),
            "allApps",
            "all apps over the desktop"
        );
        zones.all_apps = None;
        assert_eq!(at(&zones, 700.0, 500.0).kind(), "desktop");
        assert_eq!(
            at(&zones, 700.0, 40.0).kind(),
            "none",
            "the band above the grid is nothing"
        );
    }

    fn dock_index(target: Target) -> usize {
        match target {
            Target::Dock { index, .. } => index,
            other => panic!("not the dock: {other:?}"),
        }
    }

    fn dock_over(target: Target) -> (String, bool) {
        match target {
            Target::Dock {
                over_item, folder, ..
            } => (over_item, folder),
            other => panic!("not the dock: {other:?}"),
        }
    }

    #[test]
    fn dock_insertion_index() {
        let zones = Zones {
            dock: Some(dock()),
            ..Zones::default()
        };
        let index = |y: f64| dock_index(resolve(&zones, 1328.0, y, &app(), &from_all_apps()));
        assert_eq!(index(100.0), 0, "before the first");
        assert_eq!(index(245.0), 1, "past the first item's centre");
        assert_eq!(index(700.0), 3, "at the end");
    }

    #[test]
    fn dock_index_past_the_dragged_item() {
        let zones = Zones {
            dock: Some(dock()),
            ..Zones::default()
        };
        let source = Source {
            container: Container::Dock,
            host: Container::Dock,
            index: Some(0),
            ..Source::default()
        };
        let first = dragged("1", Kind::App, "firefox");
        let index = |y: f64| dock_index(resolve(&zones, 1328.0, y, &first, &source));
        assert_eq!(index(300.0), 1, "its own slot does not count");
        assert_eq!(index(700.0), 2, "the end without it");
        assert_eq!(index(222.0), 0);
    }

    #[test]
    fn dock_folder_targets() {
        let zones = Zones {
            dock: Some(dock()),
            ..Zones::default()
        };
        let over = |x: f64, y: f64, item: &Dragged, source: &Source| {
            dock_over(resolve(&zones, x, y, item, source))
        };
        assert_eq!(
            over(1330.0, 224.0, &app(), &from_all_apps()),
            ("1".to_string(), true)
        );
        assert_eq!(
            over(1328.0, 278.0, &app(), &from_all_apps()),
            ("2".to_string(), true)
        );
        assert_eq!(
            over(1328.0, 334.0, &app(), &from_all_apps()),
            ("7".to_string(), false),
            "an app does not fold onto the same app"
        );
        let on_itself = over(
            1328.0,
            334.0,
            &app_item(),
            &Source {
                container: Container::Dock,
                index: Some(2),
                ..Source::default()
            },
        );
        assert_eq!(on_itself.0, "", "nor onto itself");
        let desktop = Source::new(Container::Desktop, Container::Unplaced);
        assert!(
            !over(1328.0, 222.0, &folder_item(), &desktop).1,
            "a folder never folds"
        );
        assert_eq!(
            over(1328.0, 250.0, &app(), &from_all_apps()).0,
            "",
            "between two items"
        );
    }

    fn all_apps_over(target: Target) -> (Option<AllAppsCell>, bool) {
        match target {
            Target::AllApps { over_entry, folder } => (over_entry, folder),
            other => panic!("not all apps: {other:?}"),
        }
    }

    #[test]
    fn all_apps_targets() {
        let zones = Zones {
            all_apps: Some(all_apps()),
            ..Zones::default()
        };
        let over = |x: f64, y: f64, item: &Dragged| {
            all_apps_over(resolve(&zones, x, y, item, &from_all_apps()))
        };
        let (entry, folder) = over(165.0, 145.0, &app());
        assert_eq!(
            (entry.unwrap().id.as_str(), folder),
            ("org.gnome.Nautilus", true)
        );
        let (entry, folder) = over(280.0, 140.0, &app());
        assert_eq!((entry.unwrap().folder_id.as_str(), folder), ("9", true));
        let (entry, folder) = over(400.0, 140.0, &app());
        assert_eq!(
            (entry.unwrap().id.as_str(), folder),
            ("mpv", false),
            "an app may not fold onto itself"
        );
        let target = resolve(&zones, 800.0, 600.0, &app(), &from_all_apps());
        assert_eq!(
            (target.kind(), all_apps_over(target)),
            ("allApps", (None, false))
        );
        let (entry, _) = over(280.0, 140.0, &dragged("9", Kind::Folder, ""));
        assert_eq!(entry, None, "a folder's own cell");
    }

    #[test]
    fn all_apps_empty_space_with_a_folder_source() {
        let source = Source {
            container: Container::Folder,
            host: Container::AllApps,
            folder_id: "9".to_string(),
            ..Source::default()
        };
        let zones = Zones {
            all_apps: Some(all_apps()),
            ..Zones::default()
        };
        let target = resolve(
            &zones,
            800.0,
            600.0,
            &dragged("12", Kind::App, "gimp"),
            &source,
        );
        assert_eq!(target.kind(), "allApps");
        assert!(!all_apps_over(target).1);
    }

    #[test]
    fn desktop_targets() {
        let zones = Zones {
            desktop: Some(desktop()),
            ..Zones::default()
        };
        let layout = desktop_layout(&zones);
        let c = home_grid::icon_center(&layout, 0, 0);
        let mode = |x: f64, y: f64, item: &Dragged, source: &Source| match resolve(
            &zones, x, y, item, source,
        ) {
            Target::Desktop(drop) => drop,
            other => panic!("not the desktop: {other:?}"),
        };
        let on_gimp = mode(c.x, c.y, &app(), &from_all_apps());
        assert_eq!(
            (on_gimp.mode, on_gimp.occupant.as_str()),
            (DropKind::Folder, "3")
        );
        assert_eq!(
            mode(c.x + 50.0, c.y, &app(), &from_all_apps()).mode,
            DropKind::Reorder
        );
        assert_eq!(
            mode(c.x, c.y, &dragged("", Kind::App, "gimp"), &from_all_apps()).mode,
            DropKind::Reorder
        );
        let desktop = Source::new(Container::Desktop, Container::Unplaced);
        assert_eq!(
            mode(c.x, c.y, &dragged("3", Kind::App, "gimp"), &desktop).mode,
            DropKind::Place,
            "its own cell"
        );
        let free = home_grid::icon_center(&layout, 2, 3);
        let placed = mode(free.x, free.y, &app(), &from_all_apps());
        assert_eq!(
            (placed.mode, placed.col, placed.row),
            (DropKind::Place, 2, 3)
        );
    }

    #[test]
    fn folder_panel_targets() {
        let cell = |item_id: &str, x: f64| FolderCell {
            item_id: item_id.to_string(),
            rect: Rect::new(x, 216.0, 90.0, 100.0),
            icon_rect: None,
        };
        let zones = Zones {
            folder_panel: Some(FolderPanelZone {
                folder_id: "9".to_string(),
                rect: Rect::new(400.0, 200.0, 300.0, 300.0),
                columns: Some(3),
                origin: Some(Point::new(410.0, 216.0)),
                slot: Some(Slot { w: 90.0, h: 100.0 }),
                cells: vec![cell("20", 410.0), cell("21", 500.0), cell("22", 590.0)],
            }),
            all_apps: Some(all_apps()),
            ..Zones::default()
        };
        let index =
            |x: f64, y: f64, item: &Dragged| match resolve(&zones, x, y, item, &from_all_apps()) {
                Target::FolderPanel { index, .. } => index,
                other => panic!("not the folder panel: {other:?}"),
            };
        assert_eq!(
            resolve(&zones, 520.0, 250.0, &app(), &from_all_apps()),
            Target::FolderPanel {
                folder_id: "9".to_string(),
                index: 1
            }
        );
        assert_eq!(index(450.0, 350.0, &app()), 3, "an empty slot appends");
        let folder = Source::new(Container::Folder, Container::Unplaced);
        let member = dragged("20", Kind::App, "x");
        assert_eq!(
            match resolve(&zones, 520.0, 250.0, &member, &folder) {
                Target::FolderPanel { index, .. } => index,
                _ => 99,
            },
            0,
            "without the dragged item"
        );
        assert_eq!(
            resolve(&zones, 800.0, 600.0, &app(), &from_all_apps()).kind(),
            "allApps",
            "outside the panel"
        );
    }

    #[test]
    fn drop_buttons() {
        let source = |container, host| Source::new(container, host);
        let flatpak = Classified::Flatpak {
            app_id: "org.a.B".to_string(),
        };
        let appimage = Classified::AppImage {
            path: "/x.AppImage".to_string(),
        };
        let buttons = |source: &Source, info: Option<&Classified>| {
            drag_targets::drop_buttons(Some(source), info)
        };
        assert_eq!(
            buttons(&source(Container::AllApps, Container::Unplaced), None),
            ["cancel"]
        );
        assert_eq!(
            buttons(
                &source(Container::AllApps, Container::Unplaced),
                Some(&flatpak)
            ),
            ["cancel", "uninstall"]
        );
        assert_eq!(
            buttons(&source(Container::Desktop, Container::Unplaced), None),
            ["remove"]
        );
        assert_eq!(
            buttons(
                &source(Container::Dock, Container::Unplaced),
                Some(&appimage)
            ),
            ["remove", "uninstall"]
        );
        assert_eq!(
            buttons(&source(Container::Folder, Container::Unplaced), None),
            ["remove"]
        );
        // An icon lifted in all apps, from its cells or one of its folders, also gets the desktop button.
        assert_eq!(
            buttons(&source(Container::AllApps, Container::AllApps), None),
            ["cancel", "desktop"]
        );
        assert_eq!(
            buttons(
                &source(Container::AllApps, Container::AllApps),
                Some(&flatpak)
            ),
            ["cancel", "desktop", "uninstall"]
        );
        assert_eq!(
            buttons(&source(Container::Folder, Container::AllApps), None),
            ["remove", "desktop"]
        );
        assert_eq!(
            buttons(&source(Container::Folder, Container::Desktop), None),
            ["remove"]
        );
        assert_eq!(
            buttons(&source(Container::Dock, Container::Dock), None),
            ["remove"]
        );
    }

    #[test]
    fn folder_radius_and_same() {
        assert_close(drag_targets::folder_radius(100.0), 55.0);
        let dock = |index| Target::Dock {
            index,
            over_item: String::new(),
            folder: false,
        };
        assert!(drag_targets::same(Some(&dock(1)), Some(&dock(1))));
        assert!(!drag_targets::same(Some(&dock(1)), Some(&dock(2))));
    }
}
