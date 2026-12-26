// Ported from hyper-shell (Apache-2.0):
//   Core/js/folderPreview.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: counts are `usize` (negative counts are 0), columns and rows `i32`.

use std::f64::consts::PI;

// A folder's icon and panel, after Launcher3 (AOSP android17-qpr2-release, src/com/android/launcher3/folder/):
// ClippedFolderIconLayoutRule places up to four app icons in the folder's circle, and FolderGridOrganizer sizes the
// open folder's grid for its items.

pub const MAX_NUM_ITEMS_IN_PREVIEW: usize = 4;
pub const MIN_NUM_ITEMS_IN_PREVIEW: usize = 2;
pub const MIN_SCALE: f64 = 0.44;
pub const MAX_SCALE: f64 = 0.51;
pub const MAX_RADIUS_DILATION: f64 = 0.25;
pub const ITEM_RADIUS_SCALE_FACTOR: f64 = 1.15;
// DeviceProfile: the folder icon's circle is the icon's visible area (IconNormalizer.ICON_VISIBLE_AREA_FACTOR),
// centred in the icon's square (FolderProfile.folderIconSizePx, folderIconOffsetYPx).
pub const ICON_VISIBLE_AREA_FACTOR: f64 = 0.92;

// ClippedFolderIconLayoutRule.scaleForItem: the preview icons' scale of the available space.
pub fn scale_for_item(count: usize) -> f64 {
    if count <= 3 { MAX_SCALE } else { MIN_SCALE }
}

// ClippedFolderIconLayoutRule.getRadius: from the base radius up to MAX_RADIUS_DILATION more as items are added.
pub fn radius(count: usize, available_space: f64) -> f64 {
    let n = count.max(MIN_NUM_ITEMS_IN_PREVIEW) as f64;
    ITEM_RADIUS_SCALE_FACTOR * available_space / 2.0
        * (1.0
            + MAX_RADIUS_DILATION * (n - MIN_NUM_ITEMS_IN_PREVIEW as f64)
                / (MAX_NUM_ITEMS_IN_PREVIEW - MIN_NUM_ITEMS_IN_PREVIEW) as f64)
}

/// A preview icon: its top-left corner in the preview's coordinates, its scale and its side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub size: f64,
}

// ClippedFolderIconLayoutRule.getPosition (left to right): the preview icons of a folder of count items in a circle of
// availableSpace px, [{ x, y, scale, size }] for the first min(count, 4): x, y the top-left of each icon in the
// preview's coordinates, size its side (scale × availableSpace, the icon drawn at the available space's size scaled).
// The icons sit on a circle starting in the upper left quadrant, clockwise; with four, the third and fourth swap so
// that they read in order.
pub fn layout(count: usize, available_space: f64) -> Vec<Position> {
    let shown = count.min(MAX_NUM_ITEMS_IN_PREVIEW);
    let n = count.max(MIN_NUM_ITEMS_IN_PREVIEW);
    let scale = scale_for_item(count);
    let size = scale * available_space;
    let half = size / 2.0;
    let r = radius(count, available_space);
    let mut theta0 = PI;
    if n == 3 {
        theta0 -= PI / 2.0;
    } else if n >= 4 {
        theta0 -= PI / 4.0;
    }
    let step = 2.0 * PI / n.min(MAX_NUM_ITEMS_IN_PREVIEW) as f64;
    let mut positions = Vec::new();
    for i in 0..shown {
        let index = if n >= 4 && i == 2 {
            3
        } else if n >= 4 && i == 3 {
            2
        } else {
            i
        };
        let theta = theta0 - index as f64 * step;
        positions.push(Position {
            x: available_space / 2.0 + r * theta.cos() / 2.0 - half,
            y: available_space / 2.0 - r * theta.sin() / 2.0 - half,
            scale,
            size,
        });
    }
    positions
}

/// A folder panel's grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelGrid {
    pub columns: i32,
    pub rows: i32,
}

// FolderGridOrganizer.calculateGridSize from an empty grid: columns and rows grow alternately (columns first) until
// count fits, never beyond maxColumns x maxRows; at least 1 x 1. device_profiles.xml numFolderColumns x numFolderRows:
// 3 x 2 for 3_by_3, 4 x 3 for 4_by_4, 4 x 4 for 5_by_5, 3 x 3 for 6_by_5 and desktop_6_by_5.
pub fn panel_grid(count: i32, max_columns: i32, max_rows: i32) -> PanelGrid {
    let max_x = max_columns.max(1);
    let max_y = max_rows.max(1);
    let wanted = count.max(1);
    if wanted >= max_x * max_y {
        return PanelGrid {
            columns: max_x,
            rows: max_y,
        };
    }
    let mut x = 0;
    let mut y = 0;
    loop {
        let old_x = x;
        let old_y = y;
        if x * y < wanted {
            if (x <= y || y == max_y) && x < max_x {
                x += 1;
            } else if y < max_y {
                y += 1;
            }
            if y == 0 {
                y += 1;
            }
        } else if (y - 1) * x >= wanted && y >= x {
            y = (y - 1).max(0);
        } else if (x - 1) * y >= wanted {
            x = (x - 1).max(0);
        }
        if x == old_x && y == old_y {
            break;
        }
    }
    PanelGrid {
        columns: x.max(1),
        rows: y.max(1),
    }
}

// The folder grid of a home screen grid option (by its columns, as device_profiles.xml pairs them).
pub fn max_panel_grid(grid_columns: i32, large_screen: bool) -> PanelGrid {
    if large_screen {
        return PanelGrid {
            columns: 3,
            rows: 3,
        };
    }
    let columns = grid_columns.min(5);
    if columns <= 3 {
        return PanelGrid {
            columns: 3,
            rows: 2,
        };
    }
    if columns == 4 {
        PanelGrid {
            columns: 4,
            rows: 3,
        }
    } else {
        PanelGrid {
            columns: 4,
            rows: 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super as folder_preview;
    use super::{PanelGrid, Position};
    use crate::geometry::Point;
    use crate::test_util::assert_close;

    fn center(position: &Position) -> Point {
        Point {
            x: position.x + position.size / 2.0,
            y: position.y + position.size / 2.0,
        }
    }

    fn grid(columns: i32, rows: i32) -> PanelGrid {
        PanelGrid { columns, rows }
    }

    #[test]
    fn scales() {
        for count in [1, 2, 3] {
            assert_close(folder_preview::layout(count, 100.0)[0].scale, 0.51);
        }
        assert_close(folder_preview::layout(4, 100.0)[0].scale, 0.44);
        assert_close(folder_preview::layout(9, 100.0)[0].scale, 0.44);
        assert_close(folder_preview::layout(4, 100.0)[0].size, 44.0);
    }

    #[test]
    fn at_most_four() {
        assert_eq!(folder_preview::layout(0, 100.0).len(), 0);
        assert_eq!(folder_preview::layout(3, 100.0).len(), 3);
        assert_eq!(folder_preview::layout(7, 100.0).len(), 4);
    }

    #[test]
    fn two_side_by_side() {
        let two = folder_preview::layout(2, 100.0);
        let a = center(&two[0]);
        let b = center(&two[1]);
        assert_close(a.y, 50.0);
        assert_close(b.y, 50.0);
        // radius 1.15 x 50 = 57.5, half of it on each side of the centre.
        assert_close(a.x, 50.0 - 28.75);
        assert_close(b.x, 50.0 + 28.75);
        assert_eq!(
            folder_preview::layout(1, 100.0)[0],
            two[0],
            "one item stands where the first of two does"
        );
    }

    #[test]
    fn three_from_the_top() {
        let three: Vec<Point> = folder_preview::layout(3, 100.0)
            .iter()
            .map(center)
            .collect();
        assert_close(three[0].x, 50.0);
        assert!(three[0].y < 50.0, "the first on top");
        assert!(
            three[1].x > 50.0 && three[1].y > 50.0,
            "then clockwise, bottom right"
        );
        assert!(three[2].x < 50.0 && three[2].y > 50.0, "then bottom left");
        assert_close(three[1].y, three[2].y);
    }

    #[test]
    fn four_read_in_order() {
        let four: Vec<Point> = folder_preview::layout(4, 100.0)
            .iter()
            .map(center)
            .collect();
        assert!(four[0].x < 50.0 && four[0].y < 50.0, "top left");
        assert!(four[1].x > 50.0 && four[1].y < 50.0, "top right");
        assert!(four[2].x < 50.0 && four[2].y > 50.0, "bottom left");
        assert!(four[3].x > 50.0 && four[3].y > 50.0, "bottom right");
        assert_close(four[0].x + four[1].x, 100.0);
        assert_close(four[0].y + four[2].y, 100.0);
        // radius 1.15 x 50 x 1.25, at 45 degrees, halved.
        assert_close(
            50.0 - four[0].x,
            1.15 * 50.0 * 1.25 * (std::f64::consts::PI / 4.0).cos() / 2.0,
        );
    }

    #[test]
    fn panel_grid_grows() {
        assert_eq!(folder_preview::panel_grid(1, 3, 3), grid(1, 1));
        assert_eq!(folder_preview::panel_grid(2, 3, 3), grid(2, 1));
        assert_eq!(folder_preview::panel_grid(3, 3, 3), grid(2, 2));
        assert_eq!(folder_preview::panel_grid(5, 3, 3), grid(3, 2));
        assert_eq!(folder_preview::panel_grid(7, 3, 3), grid(3, 3));
        assert_eq!(folder_preview::panel_grid(5, 4, 4), grid(3, 2));
    }

    #[test]
    fn panel_grid_maxima() {
        assert_eq!(folder_preview::panel_grid(20, 3, 3), grid(3, 3));
        assert_eq!(folder_preview::panel_grid(5, 3, 2), grid(3, 2));
        assert_eq!(folder_preview::panel_grid(0, 3, 3), grid(1, 1));
    }

    #[test]
    fn max_panel_grid() {
        assert_eq!(folder_preview::max_panel_grid(6, true), grid(3, 3));
        assert_eq!(folder_preview::max_panel_grid(3, false), grid(3, 2));
        assert_eq!(folder_preview::max_panel_grid(4, false), grid(4, 3));
        assert_eq!(folder_preview::max_panel_grid(5, false), grid(4, 4));
    }
}
