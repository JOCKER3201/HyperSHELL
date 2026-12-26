// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/allAppsLayout.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: `move` is `move_key` (a Rust keyword); the modes are `Mode`, the dock edge `DockEdge` and the keys `Key`
// (`Key::from_name` for the strings the QML sends); the result's `handleSize` (which does not exist) has no field;
// `dp` and `pxPerDp` are optional as in the JS (`dp` defaults to multiplying by `pxPerDp`).

use crate::geometry::Rect;

// How all apps lays itself out on a screen, after Launcher3 (AOSP android17-qpr2-release): the grid's columns, cell
// and icon sizes and where the header and the grid stand, by the device class. All apps fills the whole work area of
// its screen and comes out from the dock's edge, whatever the screen; what changes with the class is the grid.
// Lengths in, lengths out are logical pixels; dp(value) turns dp into pixels (the screen profile's), so the numbers
// below read as Android's dp.
//
// Three modes, as Launcher3 has three kinds of all apps:
//   "phone"    a screen whose smaller side is under 600 dp: the grid of the phone's display option
//   "tablet"   a large screen for fingers: the tablet's grid, six columns of cells that fill the width left by the
//              sheet's side padding
//   "desktop"  a large screen with a pointer: Android's desktop all apps, a fixed grid of 88 dp cells

/// The kind of all apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Phone,
    Tablet,
    Desktop,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Tablet => "tablet",
            Self::Desktop => "desktop",
        }
    }
}

pub const PHONE: Mode = Mode::Phone;
pub const TABLET: Mode = Mode::Tablet;
pub const DESKTOP: Mode = Mode::Desktop;

/// A display option of a phone's grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhoneGrid {
    pub width: f64,
    pub height: f64,
    pub columns: i32,
}

// A phone's grid is the one whose display option is nearest to the screen's size in dp (Launcher3 res/xml/
// device_profiles.xml: minWidthDps x minHeightDps and the grid's columns; DisplayOption.kt picks by distance).
pub const PHONE_GRIDS: [PhoneGrid; 8] = [
    PhoneGrid {
        width: 255.0,
        height: 300.0,
        columns: 3,
    },
    PhoneGrid {
        width: 255.0,
        height: 400.0,
        columns: 3,
    },
    PhoneGrid {
        width: 275.0,
        height: 420.0,
        columns: 4,
    },
    PhoneGrid {
        width: 255.0,
        height: 450.0,
        columns: 4,
    },
    PhoneGrid {
        width: 296.0,
        height: 491.33,
        columns: 4,
    },
    PhoneGrid {
        width: 359.0,
        height: 567.0,
        columns: 4,
    },
    PhoneGrid {
        width: 335.0,
        height: 567.0,
        columns: 4,
    },
    PhoneGrid {
        width: 406.0,
        height: 694.0,
        columns: 5,
    },
];

// The responsive fallback spec of Launcher3 (spec_fallback_workspace.xml, spec_fallback_all_apps.xml): the cell
// fills the width left by 6.60867583 % of padding on each side and gutters of 1.25 %.
pub const SIDE_PADDING: f64 = 0.0660867583;
pub const GUTTER: f64 = 0.0125;
// The tablet and desktop grids have 6 columns (device_profiles.xml, numAllAppsColumns of 6_by_5 and desktop_6_by_5),
// and 8 from a device width of 2400 dp (spec_desktop_all_apps_size.xml, allAppsColumns of that size). The tablet
// takes the wider grid at the same width, as a large screen for fingers is as wide as a desktop one.
pub const WIDE_COLUMNS: i32 = 6;
pub const EXTRA_WIDE_COLUMNS: i32 = 8;
pub const EXTRA_WIDE_FROM_DP: f64 = 2400.0;
// The least columns the desktop grid keeps when the area is narrow.
pub const MIN_DESKTOP_COLUMNS: i32 = 3;
// Icon of the fallback cell spec (spec_fallback_workspace_cell.xml, iconSize52dp = 57dp), and the desktop's
// (spec_desktop_workspace_cell.xml: 48 dp icon, 12 sp text, 4 dp icon padding).
pub const ICON_DP: f64 = 57.0;
pub const DESKTOP_ICON_DP: f64 = 48.0;
pub const LABEL_DP: f64 = 12.0;
// The widest cell of the tablet grid.
pub const TABLET_CELL_DP: f64 = 144.0;
// The desktop all apps spec (spec_desktop_all_apps.xml): 24 dp padding, 12 dp gutters; cells of 88 dp as the
// desktop workspace's (spec_desktop_workspace.xml, cell 88 dp).
pub const DESKTOP_PADDING_DP: f64 = 24.0;
pub const DESKTOP_GUTTER_DP: f64 = 12.0;
pub const DESKTOP_CELL_DP: f64 = 88.0;

pub fn mode(large_screen: bool, touch_first: bool) -> Mode {
    if !large_screen {
        return Mode::Phone;
    }
    if touch_first {
        Mode::Tablet
    } else {
        Mode::Desktop
    }
}

// The phone grid nearest to a screen, by its smaller and larger side in dp.
pub fn phone_grid(short_dp: f64, long_dp: f64) -> PhoneGrid {
    let mut best = PHONE_GRIDS[0];
    let mut best_distance = f64::INFINITY;
    for grid in PHONE_GRIDS {
        let distance = (grid.width - short_dp).hypot(grid.height - long_dp);
        if distance < best_distance {
            best = grid;
            best_distance = distance;
        }
    }
    best
}

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    low.max(high.min(value))
}

// The columns a large screen's grid has by the width of the screen in dp.
pub fn wide_columns(screen_width_dp: f64) -> i32 {
    if screen_width_dp >= EXTRA_WIDE_FROM_DP {
        EXTRA_WIDE_COLUMNS
    } else {
        WIDE_COLUMNS
    }
}

/// Where the dock is, and so where all apps comes from and goes back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockEdge {
    Right,
    Bottom,
}

/// dp to px.
pub type Dp<'a> = &'a dyn Fn(f64) -> f64;

// input:
//   mode          "phone", "tablet" or "desktop"
//   areaWidth, areaHeight   the work area, which all apps fills
//   screenWidth, screenHeight   the screen, for the grid's choice
//   pxPerDp, dp   pixels of a dp, and the function that turns dp into pixels (default: multiplying)
//   touchFirst    larger targets
//   dockEdge      "right" or "bottom": where the dock is, and so where all apps comes from and goes back to
//   (areaWidth and areaHeight are all apps' own area when it is open: as large as the work area)
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub mode: Mode,
    pub area_width: f64,
    pub area_height: f64,
    pub screen_width: f64,
    pub screen_height: f64,
    pub px_per_dp: Option<f64>,
    pub dp: Option<Dp<'a>>,
    pub touch_first: bool,
    pub dock_edge: DockEdge,
}

/// How all apps lays itself out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub mode: Mode,
    pub vertical: bool,
    pub label_size: f64,
    pub label_line_height: f64,
    pub label_lines: f64,
    pub search_height: f64,
    pub padding: f64,
    pub icon_size: f64,
    pub columns: i32,
    pub cell_width: f64,
    pub slot_width: f64,
    pub grid_width: f64,
    pub cell_height: f64,
    pub slot_height: f64,
    pub header_width: f64,
    pub header_x: f64,
    pub header_y: f64,
    pub grid_x: f64,
    pub grid_y: f64,
    pub content: Rect,
    pub sheet: Rect,
}

// The result's sheet is the area; vertical whether all apps comes in along x (the dock on the right) rather than y.
// Launcher3's sheet has a drag handle on its leading edge (bottom_sheet_handle_area_height); here the dock leads all
// apps and is what a finger pulls it back by, so the sheet has none, and content is the whole sheet, where the header
// (the search field) and the grid stand, centered in it; the grid has its own place under the header.
pub fn layout(input: &Input) -> Layout {
    let per_dp = input.px_per_dp;
    let scale = |value: f64| value * per_dp.unwrap_or(f64::NAN);
    let dp = |value: f64| match input.dp {
        Some(dp) => dp(value),
        None => scale(value),
    };
    let unit = per_dp.unwrap_or_else(|| dp(1.0));
    let kind = input.mode;
    let width = input.area_width;
    let height = input.area_height;
    let vertical = input.dock_edge != DockEdge::Bottom;
    let short_side = input.screen_width.min(input.screen_height);
    let long_side = input.screen_width.max(input.screen_height);
    let label_lines = if kind == Mode::Desktop { 2.0 } else { 1.0 };
    let label_line_height = dp(16.0);
    let search_height = dp(if input.touch_first { 56.0 } else { 48.0 });
    let padding = dp(if kind == Mode::Desktop {
        DESKTOP_PADDING_DP
    } else {
        16.0
    });
    let label_size = dp(LABEL_DP);

    let content = Rect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };

    let columns: i32;
    let gutter: f64;
    let cell: f64;
    let icon_size: f64;
    if kind == Mode::Desktop {
        gutter = dp(DESKTOP_GUTTER_DP);
        cell = dp(DESKTOP_CELL_DP);
        let fit = ((content.width - 2.0 * padding + gutter) / (cell + gutter)).floor();
        columns = clamp(
            fit,
            f64::from(MIN_DESKTOP_COLUMNS),
            f64::from(wide_columns(input.screen_width / unit)),
        ) as i32;
        icon_size = dp(DESKTOP_ICON_DP);
    } else if kind == Mode::Tablet {
        columns = wide_columns(input.screen_width / unit);
        gutter = content.width * GUTTER;
        cell = dp(TABLET_CELL_DP).min(
            (content.width * (1.0 - 2.0 * SIDE_PADDING) - f64::from(columns - 1) * gutter)
                / f64::from(columns),
        );
        icon_size = dp(ICON_DP).min((cell * 0.9).floor());
    } else {
        // A phone: the grid's columns on the narrower side; turned to landscape, the cells keep their size and more
        // of them fit (Launcher3 keeps the workspace's cells in a vertical bar layout).
        let reference = content.width.min(short_side);
        let grid = phone_grid(short_side / unit, long_side / unit);
        gutter = reference * GUTTER;
        cell = (reference * (1.0 - 2.0 * SIDE_PADDING) - f64::from(grid.columns - 1) * gutter)
            / f64::from(grid.columns);
        columns = if content.width <= content.height {
            grid.columns
        } else {
            grid.columns.max(
                ((content.width * (1.0 - 2.0 * SIDE_PADDING) + gutter) / (cell + gutter)).floor()
                    as i32,
            )
        };
        icon_size = dp(ICON_DP).min((cell * 0.9).floor());
    }
    let slot_width = cell + gutter;
    let grid_width = f64::from(columns) * slot_width;
    // A cell: 12 dp above and below, the icon, 6 dp, the label.
    let cell_height = icon_size + dp(6.0) + label_lines * label_line_height + dp(24.0);

    // The search field takes the grid's width on a large screen (Launcher3's search bar stands over the grid), and the
    // content's less its padding on a phone, a little below the sheet's top.
    let room = (content.width - 2.0 * padding).max(0.0);
    let header_width = if kind == Mode::Phone {
        room
    } else {
        room.min(grid_width - gutter)
    };
    let header_x = content.x + (content.width - header_width) / 2.0;
    let header_y = content.y + dp(16.0);
    let grid_x = content.x + (content.width - grid_width) / 2.0;
    let grid_y = header_y + search_height + dp(8.0);
    Layout {
        mode: kind,
        vertical,
        label_size,
        label_line_height,
        label_lines,
        search_height,
        padding,
        icon_size,
        columns,
        cell_width: cell,
        slot_width,
        grid_width,
        cell_height,
        slot_height: cell_height,
        header_width,
        header_x,
        header_y,
        grid_x,
        grid_y,
        content,
        sheet: Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        },
    }
}

/// A key that moves through the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

impl Key {
    /// The key a name stands for ("left", "pageUp", ...).
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            "pageUp" => Self::PageUp,
            "pageDown" => Self::PageDown,
            "home" => Self::Home,
            "end" => Self::End,
            _ => return None,
        })
    }
}

// The cell a key moves to in a grid of count cells in rows of columns cells: arrows by one cell or row, a page by the
// visible rows; an arrow that finds no cell keeps the place (down into a short last row goes to the last cell).
pub fn move_key(index: i32, key: Key, columns: i32, count: i32, page_rows: i32) -> i32 {
    if count <= 0 {
        return -1;
    }
    let last = count - 1;
    let here = index.clamp(0, last);
    match key {
        Key::Left => (here - 1).max(0),
        Key::Right => last.min(here + 1),
        Key::Up => {
            if here - columns >= 0 {
                here - columns
            } else {
                here
            }
        }
        Key::Down => {
            if here + columns <= last {
                here + columns
            } else if here / columns < last / columns {
                last
            } else {
                here
            }
        }
        Key::PageUp => (here % columns).max(here - columns * page_rows.max(1)),
        Key::PageDown => {
            if move_key(here, Key::Down, columns, count, 1) == here {
                here
            } else {
                last.min(here + columns * page_rows.max(1))
            }
        }
        Key::Home => 0,
        Key::End => last,
    }
}

#[cfg(test)]
mod tests {
    use super as all_apps;
    use super::{DockEdge, Input, Layout, Mode};
    use crate::geometry::Rect;
    use crate::test_util::assert_close;

    #[test]
    fn phone_grids() {
        assert_eq!(all_apps::phone_grid(411.0, 845.0).columns, 5);
        assert_eq!(all_apps::phone_grid(320.0, 568.0).columns, 4);
        assert_eq!(all_apps::phone_grid(255.0, 300.0).columns, 3);
    }

    #[test]
    fn modes() {
        assert_eq!(all_apps::mode(false, true).as_str(), "phone");
        assert_eq!(all_apps::mode(false, false).as_str(), "phone");
        assert_eq!(all_apps::mode(true, true).as_str(), "tablet");
        assert_eq!(all_apps::mode(true, false).as_str(), "desktop");
    }

    // What the QML test's `extra` replaces.
    #[derive(Default)]
    struct Extra {
        dock_edge: Option<DockEdge>,
        screen: Option<(f64, f64)>,
        /// pxPerDp and dp together (default 1: a pixel is a dp).
        scale: Option<f64>,
    }

    // The QML test's `layout(mode, width, height, extra)`: the screen is the area, the dock is on the right of a wide
    // area and at the bottom of a tall one.
    fn layout_with(mode: Mode, width: f64, height: f64, extra: Extra) -> Layout {
        let scale = extra.scale.unwrap_or(1.0);
        let dp = move |value: f64| value * scale;
        let (screen_width, screen_height) = extra.screen.unwrap_or((width, height));
        all_apps::layout(&Input {
            mode,
            area_width: width,
            area_height: height,
            screen_width,
            screen_height,
            px_per_dp: Some(scale),
            dp: Some(&dp),
            touch_first: mode != Mode::Desktop,
            dock_edge: extra.dock_edge.unwrap_or(if width >= height {
                DockEdge::Right
            } else {
                DockEdge::Bottom
            }),
        })
    }

    fn layout(mode: Mode, width: f64, height: f64) -> Layout {
        layout_with(mode, width, height, Extra::default())
    }

    fn at_edge(dock_edge: DockEdge) -> Extra {
        Extra {
            dock_edge: Some(dock_edge),
            ..Extra::default()
        }
    }

    // All apps fills its area in every mode, and goes in and out along the dock's axis.
    #[test]
    fn sheet_fills_the_area_in_every_mode() {
        for mode in [Mode::Phone, Mode::Tablet, Mode::Desktop] {
            for edge in [DockEdge::Right, DockEdge::Bottom] {
                let l = layout_with(mode, 1200.0, 700.0, at_edge(edge));
                assert_eq!(
                    l.sheet,
                    Rect::new(0.0, 0.0, 1200.0, 700.0),
                    "{} {edge:?}",
                    mode.as_str()
                );
                assert_eq!(l.vertical, edge == DockEdge::Right);
            }
        }
    }

    // No drag handle (the dock is what a finger pulls all apps by): the content is the whole sheet, the search field a
    // little below its top, with either edge and any input.
    #[test]
    fn no_handle_strip() {
        let right = layout_with(Mode::Tablet, 1200.0, 700.0, at_edge(DockEdge::Right));
        // `handleSize` is undefined in the JS result; the result type has no such field.
        assert_eq!(right.content, Rect::new(0.0, 0.0, 1200.0, 700.0));
        let bottom = layout_with(Mode::Tablet, 700.0, 1200.0, at_edge(DockEdge::Bottom));
        assert_eq!(bottom.content, Rect::new(0.0, 0.0, 700.0, 1200.0));
        assert_close(bottom.header_y, 16.0);
        assert_close(right.header_y, 16.0);
        let desktop = layout(Mode::Desktop, 1200.0, 700.0);
        assert_eq!(desktop.content, Rect::new(0.0, 0.0, 1200.0, 700.0));
    }

    #[test]
    fn phone_fills_the_area_with_its_grid() {
        let l = layout(Mode::Phone, 411.0, 800.0);
        assert_eq!(l.columns, 5);
        assert!(l.grid_width <= l.content.width);
        assert!(l.icon_size <= 57.0);
        assert_close(l.label_lines, 1.0);
        // The search field is the content's width less its padding.
        assert_close(l.header_width, 411.0 - 32.0);
        assert_close(l.header_x, 16.0);
    }

    #[test]
    fn phone_landscape_keeps_cells_and_adds_columns() {
        let l = layout_with(
            Mode::Phone,
            800.0,
            360.0,
            Extra {
                screen: Some((800.0, 360.0)),
                ..at_edge(DockEdge::Right)
            },
        );
        assert!(l.columns > 5);
        assert!(l.grid_width <= l.content.width);
    }

    #[test]
    fn tablet_grid_is_centered_in_the_content() {
        let l = layout(Mode::Tablet, 1200.0, 700.0);
        assert_eq!(l.columns, 6);
        assert!(l.grid_width < l.content.width);
        assert_close(
            l.grid_x * 2.0 + l.grid_width,
            2.0 * l.content.x + l.content.width,
        );
        // The search field has the grid's width, without the gutter after the last cell.
        assert!(l.header_width <= l.grid_width);
        assert_close(l.grid_y, l.header_y + l.search_height + 8.0);
    }

    #[test]
    fn desktop_grid_has_fixed_cells() {
        let l = layout(Mode::Desktop, 1500.0, 800.0);
        assert_close(l.label_lines, 2.0);
        assert_eq!(l.columns, 6);
        assert_close(l.cell_width, 88.0);
        assert_close(l.icon_size, 48.0);
        assert_close(l.slot_width, 100.0);
        assert_close(l.padding, 24.0);
        assert_close(l.grid_x * 2.0 + l.grid_width, 1500.0);
    }

    // Launcher3 takes the columns from the width of the device in dp: eight from 2400 dp.
    #[test]
    fn wide_screens_have_more_columns() {
        assert_eq!(layout(Mode::Desktop, 2399.0, 1200.0).columns, 6);
        assert_eq!(layout(Mode::Desktop, 2600.0, 1300.0).columns, 8);
        assert_eq!(layout(Mode::Tablet, 2600.0, 1300.0).columns, 8);
        assert_eq!(layout(Mode::Tablet, 2399.0, 1200.0).columns, 6);
        // The width is the screen's in dp, not pixels.
        let l = layout_with(
            Mode::Desktop,
            2600.0,
            1300.0,
            Extra {
                scale: Some(2.0),
                ..Extra::default()
            },
        );
        assert_eq!(l.columns, 6);
    }

    #[test]
    fn desktop_loses_columns_in_a_narrow_area() {
        let l = layout(Mode::Desktop, 420.0, 800.0);
        assert!(l.columns < 6);
        assert!(l.columns >= 3);
        assert!(l.grid_width <= 420.0);
    }

    #[test]
    fn desktop_above_a_bottom_dock_keeps_the_grid_inside() {
        let l = layout_with(Mode::Desktop, 900.0, 1200.0, at_edge(DockEdge::Bottom));
        assert!(l.grid_x >= 0.0);
        assert!(l.grid_x + l.grid_width <= 900.0);
        assert!(!l.vertical);
    }

    #[test]
    fn keys_move_through_the_grid() {
        let go = |index, key, columns, count, rows| {
            all_apps::move_key(
                index,
                all_apps::Key::from_name(key).unwrap(),
                columns,
                count,
                rows,
            )
        };
        assert_eq!(go(0, "right", 5, 12, 3), 1);
        assert_eq!(go(0, "left", 5, 12, 3), 0);
        assert_eq!(go(11, "right", 5, 12, 3), 11);
        assert_eq!(go(2, "down", 5, 12, 3), 7);
        // Down into a shorter last row goes to its last cell; at the last row it stays.
        assert_eq!(go(4, "down", 5, 12, 3), 9);
        assert_eq!(go(9, "down", 5, 12, 3), 11);
        assert_eq!(go(11, "down", 5, 12, 3), 11);
        assert_eq!(go(2, "up", 5, 12, 3), 2);
        assert_eq!(go(7, "up", 5, 12, 3), 2);
        assert_eq!(go(1, "pageDown", 5, 30, 2), 11);
        assert_eq!(go(11, "pageUp", 5, 30, 2), 1);
        assert_eq!(go(3, "end", 5, 12, 3), 11);
        assert_eq!(go(3, "home", 5, 12, 3), 0);
        assert_eq!(go(0, "down", 5, 0, 3), -1);
    }
}
