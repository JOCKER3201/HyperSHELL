// Ported from hyper-shell (Apache-2.0):
//   Core/js/homeGrid.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: a placement's cell is an `i32` column and row (the JS checks `Math.floor(col) === col` in `fit`, which the
// type guarantees); the cells taken are a `HashSet` of `(col, row)` rather than an object keyed "col,row"; the
// functions that take `{ id, kind, app }` or a bare id as the dragged item take `Dragged`; `Math.hypot` is `f64::hypot`
// (V8 may differ from the C library's in the last bit).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::home_items::Kind;
use crate::geometry::{Point, Rect};
use crate::js::round;

// The desktop: a home screen grid of icons per screen, as Launcher3's workspace (AOSP android17-qpr2-release): its
// grid option (res/xml/device_profiles.xml, DisplayOption.kt), its cells inside the work area (CellLayout), the cell a
// dragged icon lands in (CellLayout.findNearestArea), the folder creation radius (Workspace), the reorder that moves an
// occupant out of the way (Workspace.ReorderAlarmListener, CellLayout.performReorder) and the fitting of items into a
// grid that changed with the screen. One page, 1x1 items only.
//
// A placement is { item, col, row } (an item id of Core/js/homeItems.js and its cell); it may carry kind and app for
// the drop rules (dropMode). Lengths are logical pixels; layout() takes dp(value) for dp.

/// A phone display option of device_profiles.xml.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhoneOption {
    pub width: f64,
    pub height: f64,
    pub columns: i32,
    pub rows: i32,
}

// The phone display options of device_profiles.xml (minWidthDps x minHeightDps), each with the grid option it belongs
// to: 3_by_3, 4_by_4 or 5_by_5, as many rows as columns (the same table as Modules/AppDrawer/allAppsLayout.js).
pub const PHONE_OPTIONS: [PhoneOption; 8] = [
    PhoneOption {
        width: 255.0,
        height: 300.0,
        columns: 3,
        rows: 3,
    },
    PhoneOption {
        width: 255.0,
        height: 400.0,
        columns: 3,
        rows: 3,
    },
    PhoneOption {
        width: 275.0,
        height: 420.0,
        columns: 4,
        rows: 4,
    },
    PhoneOption {
        width: 255.0,
        height: 450.0,
        columns: 4,
        rows: 4,
    },
    PhoneOption {
        width: 296.0,
        height: 491.33,
        columns: 4,
        rows: 4,
    },
    PhoneOption {
        width: 359.0,
        height: 567.0,
        columns: 4,
        rows: 4,
    },
    PhoneOption {
        width: 335.0,
        height: 567.0,
        columns: 4,
        rows: 4,
    },
    PhoneOption {
        width: 406.0,
        height: 694.0,
        columns: 5,
        rows: 5,
    },
];
// A large screen: 6_by_5 (deviceCategory tablet) or desktop_6_by_5 (desktop), both 6 columns by 5 rows.
pub const LARGE_COLUMNS: i32 = 6;
pub const LARGE_ROWS: i32 = 5;
// A cell's content, as all apps draws an app (Launcher3's BubbleTextView in a cell): 12 dp above the icon, 6 dp between
// the icon and its label (Modules/AppDrawer/allAppsLayout.js).
pub const ICON_TOP_DP: f64 = 12.0;
pub const LABEL_GAP_DP: f64 = 6.0;
// The drop target bar's band at the top of the work area, which the grid stays below (DeviceProfile:
// dropTargetBarTopMarginPx + dropTargetBarSizePx + dropTargetBarBottomMarginPx, dimens drop_target_top_margin 16 dp,
// dynamic_grid_drop_target_size 56 dp, drop_target_bottom_margin 16 dp).
pub const DROP_BAR_BAND_DP: f64 = 16.0 + 56.0 + 16.0;
// The radius around an occupant's icon centre where a drop makes a folder: the agreed 0.55 x the icon size (earlier
// Launcher3's Workspace.mMaxDistanceForFolderCreation = 0.55f * iconSizePx). Today's CellLayout.getFolderCreationRadius
// takes the midpoint of the reorder radius and ICON_VISIBLE_AREA_FACTOR 0.92 x the icon / 2 instead.
pub const FOLDER_RADIUS_FACTOR: f64 = 0.55;

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    low.max(high.min(value))
}

/// An item and its cell on a desktop, with the kind and app the drop rules look at when the placement carries them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub item: String,
    pub col: i32,
    pub row: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

impl Placement {
    pub fn new(item: &str, col: i32, row: i32) -> Self {
        Self {
            item: item.to_string(),
            col,
            row,
            kind: None,
            app: None,
        }
    }

    /// The placement with a kind and an app.
    pub fn with_app(mut self, kind: Kind, app: &str) -> Self {
        self.kind = Some(kind);
        self.app = Some(app.to_string());
        self
    }
}

/// A grid: columns and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridOption {
    pub columns: i32,
    pub rows: i32,
}

// The grid of the screen's display option: { columns, rows }. A phone takes the option nearest to its size in dp (by
// its smaller and larger side); a large screen 6 x 5. A phone-class screen wider than tall swaps them (Launcher3's
// vertical bar layout keeps the workspace's cells upright). touchFirst does not change the grid (6_by_5 and
// desktop_6_by_5 have the same size) and is taken for symmetry with allAppsLayout.js.
pub fn grid_option(
    screen_width_dp: f64,
    screen_height_dp: f64,
    large_screen: bool,
    _touch_first: bool,
) -> GridOption {
    if large_screen {
        return GridOption {
            columns: LARGE_COLUMNS,
            rows: LARGE_ROWS,
        };
    }
    let short_dp = screen_width_dp.min(screen_height_dp);
    let long_dp = screen_width_dp.max(screen_height_dp);
    let mut best = PHONE_OPTIONS[0];
    let mut best_distance = f64::INFINITY;
    for option in PHONE_OPTIONS {
        let distance = (option.width - short_dp).hypot(option.height - long_dp);
        if distance < best_distance {
            best = option;
            best_distance = distance;
        }
    }
    if screen_width_dp > screen_height_dp {
        GridOption {
            columns: best.rows,
            rows: best.columns,
        }
    } else {
        GridOption {
            columns: best.columns,
            rows: best.rows,
        }
    }
}

/// `dp(value)`: dp to px.
pub type Dp<'a> = &'a dyn Fn(f64) -> f64;

/// What `layout` takes.
///
/// - `area`: the work area (x, y, width, height), the grid fills it
/// - `columns`, `rows`: the grid option
/// - `icon_size`: px, all apps' icon size (the desktop and all apps share it)
/// - `label_lines`: lines of a label (default 1); `label_line_height` px (default dp(16))
/// - `dp`: dp to px (default `value => value`)
/// - `top_inset`: px kept free at the top for the drop target bar (default dp(DROP_BAR_BAND_DP))
#[derive(Clone, Copy)]
pub struct LayoutInput<'a> {
    pub area: Rect,
    pub columns: i32,
    pub rows: i32,
    pub icon_size: f64,
    pub label_lines: Option<f64>,
    pub label_line_height: Option<f64>,
    pub dp: Option<Dp<'a>>,
    pub top_inset: Option<f64>,
}

impl LayoutInput<'_> {
    /// An input with the defaults of everything but the area, the grid and the icon size.
    pub fn new(area: Rect, columns: i32, rows: i32, icon_size: f64) -> Self {
        Self {
            area,
            columns,
            rows,
            icon_size,
            label_lines: None,
            label_line_height: None,
            dp: None,
            top_inset: None,
        }
    }
}

/// The grid in the work area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub origin_x: f64,
    pub origin_y: f64,
    pub width: f64,
    pub height: f64,
    pub cell_width: f64,
    pub cell_height: f64,
    pub columns: i32,
    pub rows: i32,
    pub icon_size: f64,
    pub label_lines: f64,
    pub label_line_height: f64,
    pub icon_top: f64,
    pub label_gap: f64,
    /// An icon with its label (12 dp, the icon, 6 dp, the label), centred in the cell.
    pub content_height: f64,
}

pub fn layout(input: &LayoutInput) -> Layout {
    let identity = |value: f64| value;
    let dp: Dp = input.dp.unwrap_or(&identity);
    let area = input.area;
    let top_inset = input.top_inset.unwrap_or_else(|| dp(DROP_BAR_BAND_DP));
    let columns = input.columns.max(1);
    let rows = input.rows.max(1);
    let width = area.width.max(0.0);
    let height = (area.height - top_inset).max(0.0);
    let label_lines = input.label_lines.unwrap_or(1.0);
    let label_line_height = input.label_line_height.unwrap_or_else(|| dp(16.0));
    let icon_top = dp(ICON_TOP_DP);
    let label_gap = dp(LABEL_GAP_DP);
    Layout {
        origin_x: area.x,
        origin_y: area.y + top_inset,
        width,
        height,
        cell_width: width / f64::from(columns),
        cell_height: height / f64::from(rows),
        columns,
        rows,
        icon_size: input.icon_size,
        label_lines,
        label_line_height,
        icon_top,
        label_gap,
        content_height: icon_top + input.icon_size + label_gap + label_lines * label_line_height,
    }
}

pub fn cell_rect(layout: &Layout, col: i32, row: i32) -> Rect {
    Rect {
        x: layout.origin_x + f64::from(col) * layout.cell_width,
        y: layout.origin_y + f64::from(row) * layout.cell_height,
        width: layout.cell_width,
        height: layout.cell_height,
    }
}

// Where an item's icon with its label stands in a cell: the cell's width, the content's height, centred.
pub fn content_rect(layout: &Layout, col: i32, row: i32) -> Rect {
    let cell = cell_rect(layout, col, row);
    Rect {
        x: cell.x,
        y: cell.y + (cell.height - layout.content_height) / 2.0,
        width: cell.width,
        height: layout.content_height,
    }
}

// The icon itself in a cell (the outline, the drop animation's end, the grab offset).
pub fn icon_rect(layout: &Layout, col: i32, row: i32) -> Rect {
    let content = content_rect(layout, col, row);
    Rect {
        x: content.x + (content.width - layout.icon_size) / 2.0,
        y: content.y + layout.icon_top,
        width: layout.icon_size,
        height: layout.icon_size,
    }
}

// CellLayout.getWorkspaceCellVisualCenter: the icon's centre.
pub fn icon_center(layout: &Layout, col: i32, row: i32) -> Point {
    let icon = icon_rect(layout, col, row);
    Point {
        x: icon.x + icon.width / 2.0,
        y: icon.y + icon.height / 2.0,
    }
}

// Whether a point is on the grid (the drop target bar's band and the frame are not).
pub fn contains(layout: &Layout, x: f64, y: f64) -> bool {
    x >= layout.origin_x
        && x < layout.origin_x + layout.width
        && y >= layout.origin_y
        && y < layout.origin_y + layout.height
}

/// The cell nearest to a point and the distance to its centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NearestCell {
    pub col: i32,
    pub row: i32,
    pub distance: f64,
}

// CellLayout.findNearestArea for a 1x1 item: the cell whose icon centre is nearest to the point, clamped to the grid,
// and the distance to that centre.
pub fn nearest_cell(layout: &Layout, x: f64, y: f64) -> NearestCell {
    let first = icon_center(layout, 0, 0);
    let col = clamp(
        round((x - first.x) / layout.cell_width),
        0.0,
        f64::from(layout.columns - 1),
    ) as i32;
    let row = clamp(
        round((y - first.y) / layout.cell_height),
        0.0,
        f64::from(layout.rows - 1),
    ) as i32;
    let center = icon_center(layout, col, row);
    NearestCell {
        col,
        row,
        distance: (x - center.x).hypot(y - center.y),
    }
}

pub fn folder_radius(icon_size: f64) -> f64 {
    FOLDER_RADIUS_FACTOR * icon_size
}

pub fn placement_at<'a>(
    placements: &'a [Placement],
    col: i32,
    row: i32,
    ignore_id: Option<&str>,
) -> Option<&'a Placement> {
    placements.iter().find(|placement| {
        placement.col == col && placement.row == row && Some(placement.item.as_str()) != ignore_id
    })
}

/// The dragged item: `{ id, kind, app }` (or its id alone).
#[derive(Debug, Clone, PartialEq)]
pub struct Dragged {
    pub id: String,
    pub kind: Kind,
    pub app: String,
}

impl Dragged {
    /// The dragged item given by its id alone.
    pub fn from_id(id: &str) -> Self {
        Self {
            id: id.to_string(),
            kind: Kind::Unknown,
            app: String::new(),
        }
    }
}

/// What a drop does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropKind {
    Place,
    Reorder,
    Folder,
}

impl DropKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Place => "place",
            Self::Reorder => "reorder",
            Self::Folder => "folder",
        }
    }
}

/// What a drop at a point would do.
#[derive(Debug, Clone, PartialEq)]
pub struct DropMode {
    pub col: i32,
    pub row: i32,
    /// The item at the nearest cell, "" when the cell is free or holds the dragged item itself.
    pub occupant: String,
    pub distance: f64,
    pub mode: DropKind,
}

// What a drop at (x, y) would do: { col, row, occupant, distance, mode }. occupant is the item at the nearest cell, ""
// when the cell is free or holds the dragged item itself (its own cell counts as free). mode "folder" within the
// folder radius of an occupant (Workspace.willCreateUserFolder / willAddToExistingUserFolder), "reorder" elsewhere on
// an occupied cell, "place" on a free one. dragged: the dragged item { id, kind, app } (or its id): a folder never
// folds into anything, and an app does not fold onto another item of the same app (when the placements carry kind and
// app).
pub fn drop_mode(
    layout: &Layout,
    placements: &[Placement],
    dragged: &Dragged,
    x: f64,
    y: f64,
) -> DropMode {
    let cell = nearest_cell(layout, x, y);
    let occupant = if dragged.id.is_empty() {
        placement_at(placements, cell.col, cell.row, None)
    } else {
        placement_at(placements, cell.col, cell.row, Some(&dragged.id))
    };
    let mut result = DropMode {
        col: cell.col,
        row: cell.row,
        occupant: occupant.map_or(String::new(), |placement| placement.item.clone()),
        distance: cell.distance,
        mode: DropKind::Place,
    };
    let Some(occupant) = occupant else {
        return result;
    };
    let same_app = occupant.kind == Some(Kind::App)
        && !dragged.app.is_empty()
        && occupant.app.as_deref() == Some(dragged.app.as_str());
    let foldable = dragged.kind != Kind::Folder && !same_app;
    result.mode = if foldable && cell.distance <= folder_radius(layout.icon_size) {
        DropKind::Folder
    } else {
        DropKind::Reorder
    };
    result
}

fn occupied_cells(
    placements: &[Placement],
    ignore: impl Fn(&Placement) -> bool,
) -> HashSet<(i32, i32)> {
    placements
        .iter()
        .filter(|placement| !ignore(placement))
        .map(|placement| (placement.col, placement.row))
        .collect()
}

/// A cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub col: i32,
    pub row: i32,
}

// The free cell nearest to (col, row): Euclidean on cells, ties in reading order; null when the grid is full.
fn nearest_free_cell(
    taken: &HashSet<(i32, i32)>,
    col: i32,
    row: i32,
    columns: i32,
    rows: i32,
) -> Option<Cell> {
    let mut best = None;
    let mut best_distance = f64::INFINITY;
    for r in 0..rows {
        for c in 0..columns {
            if taken.contains(&(c, r)) {
                continue;
            }
            let distance = f64::from(c - col).hypot(f64::from(r - row));
            if distance < best_distance {
                best = Some(Cell { col: c, row: r });
                best_distance = distance;
            }
        }
    }
    best
}

// Workspace.ReorderAlarmListener -> CellLayout.performReorder for 1x1 items: the occupant leaves its cell (where the
// dragged item will land) for the free cell nearest to it. The dragged item's own cell counts as free (draggedId, when
// it comes from this grid). Without a free cell the placements are returned unchanged. A new array; the dragged item's
// own placement is left where it is (the drop moves it).
pub fn reorder(
    placements: &[Placement],
    occupant_id: &str,
    columns: i32,
    rows: i32,
    dragged_id: Option<&str>,
) -> Vec<Placement> {
    let Some(occupant) = placements
        .iter()
        .find(|placement| placement.item == occupant_id)
    else {
        return placements.to_vec();
    };
    let dragged_id = dragged_id.filter(|id| !id.is_empty());
    let mut taken = occupied_cells(placements, |placement| {
        placement.item == occupant_id || dragged_id.is_some_and(|id| placement.item == id)
    });
    taken.insert((occupant.col, occupant.row));
    let Some(free) = nearest_free_cell(&taken, occupant.col, occupant.row, columns, rows) else {
        return placements.to_vec();
    };
    placements
        .iter()
        .map(|placement| {
            if placement.item == occupant_id {
                Placement {
                    col: free.col,
                    row: free.row,
                    ..placement.clone()
                }
            } else {
                placement.clone()
            }
        })
        .collect()
}

// The first free cell in reading order, null when the grid is full; ignoreId's cell counts as free.
pub fn first_free_cell(
    placements: &[Placement],
    columns: i32,
    rows: i32,
    ignore_id: Option<&str>,
) -> Option<Cell> {
    let taken = occupied_cells(placements, |placement| {
        ignore_id.is_some_and(|id| placement.item == id)
    });
    for r in 0..rows {
        for c in 0..columns {
            if !taken.contains(&(c, r)) {
                return Some(Cell { col: c, row: r });
            }
        }
    }
    None
}

// The placements in a grid that changed (another screen size): items inside the grid keep their cells, the first one
// on a cell keeps it; items beyond the grid or sharing a cell go to the first free cells in reading order. Items that
// find no free cell (more items than cells) keep their place beyond the grid, shown again when the grid grows.
pub fn fit(placements: &[Placement], columns: i32, rows: i32) -> Vec<Placement> {
    let mut taken: HashSet<(i32, i32)> = HashSet::new();
    let mut result: Vec<Placement> = Vec::new();
    let mut homeless: Vec<usize> = Vec::new();
    for placement in placements {
        let inside = placement.col >= 0
            && placement.col < columns
            && placement.row >= 0
            && placement.row < rows;
        if inside && !taken.contains(&(placement.col, placement.row)) {
            taken.insert((placement.col, placement.row));
        } else {
            homeless.push(result.len());
        }
        result.push(placement.clone());
    }
    for index in homeless {
        let mut free = None;
        'rows: for r in 0..rows {
            for c in 0..columns {
                if !taken.contains(&(c, r)) {
                    free = Some(Cell { col: c, row: r });
                    break 'rows;
                }
            }
        }
        let Some(free) = free else {
            continue;
        };
        taken.insert((free.col, free.row));
        result[index].col = free.col;
        result[index].row = free.row;
    }
    result
}

// Whether fit() would change anything.
pub fn fits(placements: &[Placement], columns: i32, rows: i32) -> bool {
    let fitted = fit(placements, columns, rows);
    fitted
        .iter()
        .zip(placements)
        .all(|(fitted, placement)| fitted.col == placement.col && fitted.row == placement.row)
}

#[cfg(test)]
mod tests {
    use super as home_grid;
    use super::{Dragged, DropKind, GridOption, Kind, LayoutInput, Placement, Rect};
    use crate::geometry::Point;

    // A 6 x 5 grid in a 1200 x 788 work area at (20, 30), 60 px icons, dp = px, the bar's band 88 px.
    fn grid() -> home_grid::Layout {
        home_grid::layout(&LayoutInput::new(
            Rect::new(20.0, 30.0, 1200.0, 788.0),
            6,
            5,
            60.0,
        ))
    }

    fn option(columns: i32, rows: i32) -> GridOption {
        GridOption { columns, rows }
    }

    #[test]
    fn grid_options() {
        assert_eq!(
            home_grid::grid_option(1280.0, 800.0, true, true),
            option(6, 5),
            "a large screen for fingers"
        );
        assert_eq!(
            home_grid::grid_option(1920.0, 1080.0, true, false),
            option(6, 5),
            "a desktop"
        );
        assert_eq!(
            home_grid::grid_option(411.0, 731.0, false, true),
            option(5, 5),
            "a large phone"
        );
        assert_eq!(
            home_grid::grid_option(340.0, 570.0, false, true),
            option(4, 4)
        );
        assert_eq!(
            home_grid::grid_option(255.0, 300.0, false, true),
            option(3, 3)
        );
    }

    #[test]
    fn landscape_phone_swaps() {
        let first = home_grid::PHONE_OPTIONS[0];
        assert!(first.columns == first.rows, "the table's grids are square");
        // Square grids look the same either way; the swap is what a non-square one would get.
        assert_eq!(
            home_grid::grid_option(731.0, 411.0, false, true),
            option(5, 5)
        );
    }

    #[test]
    fn layout_cells() {
        let grid = grid();
        assert_eq!(grid.origin_x, 20.0);
        assert_eq!(grid.origin_y, 30.0 + 88.0);
        assert_eq!(grid.cell_width, 200.0);
        assert_eq!(grid.cell_height, 140.0);
        assert_eq!(grid.content_height, 12.0 + 60.0 + 6.0 + 16.0);
        assert_eq!(
            home_grid::cell_rect(&grid, 2, 1),
            Rect::new(420.0, 258.0, 200.0, 140.0)
        );
        let icon = home_grid::icon_rect(&grid, 0, 0);
        assert_eq!(icon.x, 20.0 + 70.0);
        assert_eq!(icon.y, 118.0 + (140.0 - 94.0) / 2.0 + 12.0);
        assert_eq!(
            home_grid::icon_center(&grid, 0, 0),
            Point::new(120.0, icon.y + 30.0)
        );
        let double = |value: f64| 2.0 * value;
        let topless = home_grid::layout(&LayoutInput {
            top_inset: Some(0.0),
            dp: Some(&double),
            ..LayoutInput::new(Rect::new(0.0, 0.0, 100.0, 100.0), 2, 2, 10.0)
        });
        assert_eq!(topless.origin_y, 0.0);
        assert_eq!(
            topless.content_height,
            24.0 + 10.0 + 12.0 + 32.0,
            "dp scales the insets"
        );
    }

    #[test]
    fn contains() {
        let grid = grid();
        assert!(home_grid::contains(&grid, 21.0, 119.0));
        assert!(
            !home_grid::contains(&grid, 100.0, 100.0),
            "the bar's band is not the grid"
        );
        assert!(!home_grid::contains(&grid, 1220.0, 500.0));
    }

    #[test]
    fn nearest_cell_clamps() {
        let grid = grid();
        let center = home_grid::icon_center(&grid, 3, 2);
        let cell = home_grid::nearest_cell(&grid, center.x + 5.0, center.y);
        assert_eq!((cell.col, cell.row, cell.distance), (3, 2, 5.0));
        let outside = home_grid::nearest_cell(&grid, -500.0, 5000.0);
        assert_eq!((outside.col, outside.row), (0, 4));
    }

    #[test]
    fn folder_radius() {
        crate::test_util::assert_close(home_grid::folder_radius(100.0), 55.0);
    }

    #[test]
    fn drop_modes() {
        let grid = grid();
        let placements = vec![
            Placement::new("1", 0, 0).with_app(Kind::App, "a"),
            Placement {
                kind: Some(Kind::Folder),
                ..Placement::new("2", 1, 0)
            },
        ];
        let dragged = |id: &str, kind: Kind, app: &str| Dragged {
            id: id.to_string(),
            kind,
            app: app.to_string(),
        };
        let c0 = home_grid::icon_center(&grid, 0, 0);
        let mode = |dragged: &Dragged, x: f64, y: f64| {
            home_grid::drop_mode(&grid, &placements, dragged, x, y)
        };
        assert_eq!(
            mode(&dragged("9", Kind::App, "b"), c0.x + 10.0, c0.y).mode,
            DropKind::Folder
        );
        assert_eq!(
            mode(&dragged("9", Kind::App, "b"), c0.x + 40.0, c0.y).mode,
            DropKind::Reorder,
            "beyond 0.55 x 60 = 33 px"
        );
        assert_eq!(
            mode(&dragged("9", Kind::Folder, ""), c0.x, c0.y).mode,
            DropKind::Reorder,
            "a folder never folds"
        );
        assert_eq!(
            mode(&dragged("9", Kind::App, "a"), c0.x, c0.y).mode,
            DropKind::Reorder,
            "not onto the same app"
        );
        let c1 = home_grid::icon_center(&grid, 1, 0);
        let on_folder = mode(&dragged("9", Kind::App, "b"), c1.x, c1.y);
        assert_eq!(
            (on_folder.mode, on_folder.occupant.as_str()),
            (DropKind::Folder, "2")
        );
        let own = mode(&Dragged::from_id("1"), c0.x, c0.y);
        assert_eq!(
            (own.mode, own.occupant.as_str()),
            (DropKind::Place, ""),
            "its own cell counts as free"
        );
        let c44 = home_grid::icon_center(&grid, 4, 4);
        let free = mode(&dragged("", Kind::App, "z"), c44.x, c44.y);
        assert_eq!((free.mode, free.col, free.row), (DropKind::Place, 4, 4));
    }

    #[test]
    fn reorder_to_the_nearest_free_cell() {
        // 3 x 2: a b c / d . .  — b moves out of its cell: to (1, 1) right below it.
        let placements = vec![
            Placement::new("a", 0, 0),
            Placement::new("b", 1, 0),
            Placement::new("c", 2, 0),
            Placement::new("d", 0, 1),
        ];
        let result = home_grid::reorder(&placements, "b", 3, 2, None);
        assert_eq!(
            result.iter().find(|entry| entry.item == "b"),
            Some(&Placement::new("b", 1, 1))
        );
        assert_eq!(
            result
                .iter()
                .find(|entry| entry.item == "a")
                .map(|entry| entry.col),
            Some(0)
        );
        assert_eq!(placements[1].row, 0, "the argument stays as it was");
    }

    #[test]
    fn reorder_ties_go_in_reading_order() {
        // 3 x 3 with only the middle taken: four cells at distance 1, the first in reading order is (1, 0).
        let result = home_grid::reorder(&[Placement::new("m", 1, 1)], "m", 3, 3, None);
        assert_eq!(result[0], Placement::new("m", 1, 0));
    }

    #[test]
    fn reorder_may_use_the_dragged_items_cell() {
        let placements = vec![Placement::new("a", 0, 0), Placement::new("b", 1, 0)];
        assert_eq!(
            home_grid::reorder(&placements, "b", 2, 1, Some("a"))[1],
            Placement::new("b", 0, 0)
        );
        assert_eq!(
            home_grid::reorder(&placements, "b", 2, 1, None),
            placements,
            "a full grid: nothing moves"
        );
        assert_eq!(
            home_grid::reorder(&placements, "zz", 2, 1, None),
            placements
        );
    }

    #[test]
    fn a_full_grid_leaves_the_target_cell_taken() {
        // DragController keeps no reorder preview (the drop cancels) while the target cell is still taken afterwards.
        let placements = vec![Placement::new("a", 0, 0), Placement::new("b", 1, 0)];
        assert!(
            home_grid::placement_at(
                &home_grid::reorder(&placements, "b", 2, 1, Some("new")),
                1,
                0,
                Some("new")
            )
            .is_some()
        );
        assert_eq!(
            home_grid::placement_at(
                &home_grid::reorder(&placements, "b", 2, 1, Some("a")),
                1,
                0,
                Some("a")
            ),
            None
        );
        assert_eq!(
            home_grid::placement_at(
                &home_grid::reorder(&placements, "b", 3, 1, None),
                1,
                0,
                None
            ),
            None
        );
    }

    #[test]
    fn first_free_cell() {
        let placements = vec![Placement::new("a", 0, 0), Placement::new("b", 1, 0)];
        let cell = |col, row| Some(home_grid::Cell { col, row });
        assert_eq!(
            home_grid::first_free_cell(&placements, 2, 2, None),
            cell(0, 1)
        );
        assert_eq!(home_grid::first_free_cell(&placements, 2, 1, None), None);
        assert_eq!(
            home_grid::first_free_cell(&placements, 2, 1, Some("a")),
            cell(0, 0)
        );
    }

    #[test]
    fn fit() {
        let placements = vec![
            Placement::new("a", 0, 0),
            Placement::new("b", 0, 0),
            Placement::new("c", 7, 1),
            Placement::new("d", 1, 0),
        ];
        let fitted = home_grid::fit(&placements, 2, 2);
        let cells: Vec<(&str, i32, i32)> = fitted
            .iter()
            .map(|entry| (entry.item.as_str(), entry.col, entry.row))
            .collect();
        assert_eq!(cells, [("a", 0, 0), ("b", 0, 1), ("c", 1, 1), ("d", 1, 0)]);
        assert!(home_grid::fits(&fitted, 2, 2));
        assert!(!home_grid::fits(&placements, 2, 2));
        let crowded = home_grid::fit(
            &[Placement::new("a", 0, 0), Placement::new("b", 3, 0)],
            1,
            1,
        );
        assert_eq!(crowded[1].col, 3, "no free cell: kept beyond the grid");
    }
}
