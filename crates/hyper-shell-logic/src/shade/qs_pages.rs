// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/qsPages.js
//   tests/qml/tst_qs_pages.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: pages and tiles are indexes (`usize`); a tile's place is `shade_layout::Place`; a wheel's `angleDelta` is an
// `Option<&Point>`; the dots are `DotsGeometry`; `dots_geometry`'s optional `position` is an `Option<f64>`.

use super::shade_layout::Place;
use crate::geometry::Point;

// Quick settings in pages, as Android 17's SystemUI pages them (qs/panels/ui/compose/PaginatedGridLayout.kt with
// InfiniteGridViewModel.splitIntoPages) and DankMaterialShell's control center swipes between them
// (Modules/ControlCenter/Components/CcPager.qml, CcPageDots.qml, CcMetrics.qml). Pure functions, tested in
// tst_qs_pages.qml; lengths in px unless a name says dp.

// PaginatedGridLayout's InterPageSpacing.
pub const INTER_PAGE_DP: f64 = 16.0;
// CcPager.settle: a release faster than CcMetrics.pageSwipeVelocity flicks to the next page, else one that has come
// further than pageSwipeDistance of a page (pageWheelDistance for a touchpad's two fingers).
pub const FLICK_PX_PER_S: f64 = 500.0;
pub const SWIPE_FRACTION: f64 = 0.2;
pub const TOUCHPAD_FRACTION: f64 = 0.15;
// CcPager.wheelBy: one page per wheel notch, the notches of one turn within pageWheelQuietMs counting once.
pub const WHEEL_QUIET_MS: f64 = 150.0;
// CcPager.overscrolled: past the first and the last page the pages follow the finger at this rate.
pub const OVERSCROLL_RATE: f64 = 0.3;
// CcPageDots: 8 dp dots, the current one a 24 dp pill, in a footer of its own (PaginatedGridLayout's FooterBar has
// PagerDots with spaceSize 4 dp between them).
pub const DOT_DP: f64 = 8.0;
pub const ACTIVE_DOT_DP: f64 = 24.0;
pub const DOT_GAP_DP: f64 = 4.0;
pub const DOTS_HEIGHT_DP: f64 = 24.0;
// Launcher3's workspace turns the page while a dragged icon rests at its side (Workspace's edge scroll, DMS
// CcPageEdge): this close to the pager's side, for this long.
pub const EDGE_DP: f64 = 24.0;
pub const EDGE_HOLD_MS: f64 = 500.0;

// quick_settings_paginated_grid_num_rows: 4 rows a page, 2 in landscape (values-land), 3 from a smallest width of
// 600 dp in either orientation (values-sw600dp-port, values-sw600dp-land).
pub fn rows_per_page(landscape: bool, smallest_dp: f64) -> usize {
    if smallest_dp >= 600.0 {
        return 3;
    }
    if landscape { 2 } else { 4 }
}

// How many rows of tiles fit in `roomPx`, one at least.
pub fn fit_rows(room_px: f64, tile_height_px: f64, spacing_px: f64) -> usize {
    1.0_f64.max(((room_px + spacing_px) / (tile_height_px + spacing_px)).floor()) as usize
}

// The rows of a page: the resource's count, fewer when the shade has less room for them (a laptop's split shade with
// the desktop sizing). A room of 0 or less is not known yet: the resource's count.
pub fn page_rows(
    resource_rows: usize,
    room_px: f64,
    tile_height_px: f64,
    spacing_px: f64,
) -> usize {
    if room_px > 0.0 {
        resource_rows.min(fit_rows(room_px, tile_height_px, spacing_px))
    } else {
        resource_rows
    }
}

// The tiles of each page: `placement` is shadeLayout.gridPlacement's [{row, column, span}]; whole rows go to a page,
// `rows` of them each (splitInRows(...).chunked(rows)). Returns [[indexes of page 0], [page 1], ...], always one page
// at least (an empty one without tiles).
pub fn paginate(placement: &[Place], rows: usize) -> Vec<Vec<usize>> {
    let per_page = rows.max(1);
    let mut pages: Vec<Vec<usize>> = Vec::new();
    for (i, place) in placement.iter().enumerate() {
        let page = place.row / per_page;
        while pages.len() <= page {
            pages.push(Vec::new());
        }
        pages[page].push(i);
    }
    if pages.is_empty() {
        vec![Vec::new()]
    } else {
        pages
    }
}

// The page that holds the tile `index`; an index past the last tile is on the last page.
pub fn page_of(pages: &[Vec<usize>], index: usize) -> usize {
    pages
        .iter()
        .position(|page| page.contains(&index))
        .unwrap_or(pages.len().saturating_sub(1))
}

// The places of one page's tiles, their rows counted from the page's first row, in the page's order.
pub fn page_placement(placement: &[Place], pages: &[Vec<usize>], page: usize) -> Vec<Place> {
    let Some(indexes) = pages.get(page).filter(|indexes| !indexes.is_empty()) else {
        return Vec::new();
    };
    let first_row = placement[indexes[0]].row;
    indexes
        .iter()
        .map(|index| Place {
            row: placement[*index].row - first_row,
            column: placement[*index].column,
            span: placement[*index].span,
        })
        .collect()
}

// The page a released swipe settles on (CcPager.settle): a flick goes on in its direction, a swipe that came further
// than `distanceFraction` of the stride goes on in the direction it came, anything else stays. A finger moving right
// (positive travel or velocity) goes back a page. Clamped to the pages there are.
pub fn settle_target(
    current: usize,
    count: usize,
    travel_px: f64,
    velocity_px_per_s: f64,
    stride_px: f64,
    distance_fraction: f64,
) -> usize {
    let last = count.saturating_sub(1) as f64;
    let flick = velocity_px_per_s.abs() > FLICK_PX_PER_S;
    let far = travel_px.abs() > 1.0_f64.max(stride_px) * distance_fraction;
    if !flick && !far {
        return 0.0_f64.max(last.min(current as f64)) as usize;
    }
    let direction = sign(if flick { velocity_px_per_s } else { travel_px });
    0.0_f64.max(last.min(current as f64 - direction)) as usize
}

// `Math.sign`
fn sign(value: f64) -> f64 {
    if value.is_nan() || value == 0.0 {
        value
    } else {
        value.signum()
    }
}

// The page a wheel notch turns to: one page towards the notch (up or left goes back), as Launcher3's PagedView turns
// pages on a mouse wheel's vertical or horizontal scroll (onGenericMotionEvent, ACTION_SCROLL). `angleDelta` is the
// event's {x, y}; the larger axis decides.
pub fn wheel_target(current: usize, count: usize, angle_delta: Option<&Point>) -> usize {
    let dx = angle_delta.map_or(0.0, |delta| delta.x);
    let dy = angle_delta.map_or(0.0, |delta| delta.y);
    let delta = if dx.abs() > dy.abs() { dx } else { dy };
    let last = count.saturating_sub(1) as f64;
    if delta == 0.0 {
        return 0.0_f64.max(last.min(current as f64)) as usize;
    }
    0.0_f64.max(last.min(current as f64 + if delta > 0.0 { -1.0 } else { 1.0 })) as usize
}

// The pages' position while a finger drags them: `base` page minus the travel in strides, slowed past either end.
pub fn follow_position(base: f64, count: usize, travel_px: f64, stride_px: f64) -> f64 {
    let value = base - travel_px / 1.0_f64.max(stride_px);
    let last = count.saturating_sub(1) as f64;
    if value < 0.0 {
        return value * OVERSCROLL_RATE;
    }
    if value > last {
        return last + (value - last) * OVERSCROLL_RATE;
    }
    value
}

/// One dot of the page dots: where it is from the row's start and how wide, in dp, and how lit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub x: f64,
    pub width: f64,
    pub lit: f64,
}

/// The page dots and the width of their row.
#[derive(Debug, Clone, PartialEq)]
pub struct DotsGeometry {
    pub width: f64,
    pub dots: Vec<Dot>,
}

// The dots of CcPageDots for `count` pages at `position` (a real page number that follows the finger; `current` when
// not given): each dot's x and width in dp from the row's start and how lit it is (1 for the page shown, fading with
// the distance), the dot widening into the pill as its page comes; with the row's width. Empty for one page or none.
pub fn dots_geometry(count: usize, current: usize, position: Option<f64>) -> DotsGeometry {
    if count < 2 {
        return DotsGeometry {
            width: 0.0,
            dots: Vec::new(),
        };
    }
    let at = position
        .filter(|position| !position.is_nan())
        .unwrap_or(current as f64);
    let settled = 0.0_f64.max(((count - 1) as f64).min(at));
    let mut dots = Vec::with_capacity(count);
    let mut x = 0.0;
    for i in 0..count {
        let lit = 0.0_f64.max(1.0 - (i as f64 - settled).abs());
        let width = DOT_DP + (ACTIVE_DOT_DP - DOT_DP) * lit;
        dots.push(Dot { x, width, lit });
        x += width + DOT_GAP_DP;
    }
    DotsGeometry {
        width: x - DOT_GAP_DP,
        dots,
    }
}

// Which side of the pager a point rests at during a drag (Launcher3's edge scroll): -1 the start, 1 the end, 0 neither;
// `x` in the pager's coordinates, `edgePx` the band's width.
pub fn edge_at(x: f64, width: f64, edge_px: f64) -> i32 {
    if x < edge_px {
        return -1;
    }
    if x > width - edge_px {
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super as pages;
    use super::{Dot, Place};
    use crate::geometry::Point;
    use crate::shade::shade_layout;
    use crate::test_util::assert_close;

    // Quick settings in pages: rows per page, the split into pages, swipes and wheels between them, the dots.

    #[test]
    fn rows_per_page() {
        assert_eq!(pages::rows_per_page(false, 411.0), 4);
        assert_eq!(pages::rows_per_page(true, 411.0), 2);
        assert_eq!(pages::rows_per_page(false, 800.0), 3);
        assert_eq!(pages::rows_per_page(true, 800.0), 3);
    }

    #[test]
    fn page_rows_by_room() {
        assert_eq!(pages::fit_rows(300.0, 72.0, 8.0), 3);
        assert_eq!(pages::fit_rows(312.0, 72.0, 8.0), 4);
        assert_eq!(pages::fit_rows(10.0, 72.0, 8.0), 1);
        assert_eq!(pages::page_rows(4, 1000.0, 72.0, 8.0), 4);
        assert_eq!(pages::page_rows(4, 150.0, 72.0, 8.0), 1);
        assert_eq!(pages::page_rows(3, 0.0, 56.0, 8.0), 3);
    }

    // Whole rows go to a page: internet, bt, dnd large in 4 columns make rows of 2, 1 + small tiles, ...
    #[test]
    fn paginate_by_rows() {
        let placement = shade_layout::grid_placement(&[2, 2, 2, 1, 1, 1, 1, 1, 1], 4);
        // Rows: [0, 1], [2, 3, 4], [5, 6, 7, 8].
        assert_eq!(
            pages::paginate(&placement, 2),
            [vec![0, 1, 2, 3, 4], vec![5, 6, 7, 8]]
        );
        assert_eq!(
            pages::paginate(&placement, 4),
            [vec![0, 1, 2, 3, 4, 5, 6, 7, 8]]
        );
        assert_eq!(
            pages::paginate(&placement, 1),
            [vec![0, 1], vec![2, 3, 4], vec![5, 6, 7, 8]]
        );
        assert_eq!(pages::paginate(&[], 4), [Vec::<usize>::new()]);
    }

    #[test]
    fn page_of_and_placement() {
        let placement = shade_layout::grid_placement(&[2, 2, 2, 1, 1, 1, 1, 1, 1], 4);
        let all = pages::paginate(&placement, 1);
        assert_eq!(pages::page_of(&all, 0), 0);
        assert_eq!(pages::page_of(&all, 4), 1);
        assert_eq!(pages::page_of(&all, 99), 2);
        let place = |row, column, span| Place { row, column, span };
        assert_eq!(
            pages::page_placement(&placement, &all, 1),
            [place(0, 0, 2), place(0, 2, 1), place(0, 3, 1)]
        );
        assert_eq!(pages::page_placement(&placement, &all, 7), []);
    }

    // CcPager.settle: a flick over 500 px/s or a fifth of the page goes on; a finger moving right goes back.
    #[test]
    fn settle_target() {
        let target = |current, count, travel, velocity, fraction| {
            pages::settle_target(current, count, travel, velocity, 400.0, fraction)
        };
        assert_eq!(target(1, 3, -50.0, 0.0, pages::SWIPE_FRACTION), 1);
        assert_eq!(target(1, 3, -90.0, 0.0, pages::SWIPE_FRACTION), 2);
        assert_eq!(target(1, 3, 90.0, 0.0, pages::SWIPE_FRACTION), 0);
        assert_eq!(target(1, 3, -10.0, -600.0, pages::SWIPE_FRACTION), 2);
        // The flick's direction wins over the travel.
        assert_eq!(target(1, 3, -90.0, 700.0, pages::SWIPE_FRACTION), 0);
        // Never past either end.
        assert_eq!(target(2, 3, -300.0, -900.0, pages::SWIPE_FRACTION), 2);
        assert_eq!(target(0, 3, 300.0, 900.0, pages::SWIPE_FRACTION), 0);
        // A touchpad goes on from 15 %.
        assert_eq!(target(0, 2, -65.0, 0.0, pages::TOUCHPAD_FRACTION), 1);
    }

    #[test]
    fn wheel_target() {
        let at = |x, y| Point::new(x, y);
        assert_eq!(pages::wheel_target(0, 3, Some(&at(0.0, -120.0))), 1);
        assert_eq!(pages::wheel_target(1, 3, Some(&at(0.0, 120.0))), 0);
        assert_eq!(pages::wheel_target(1, 3, Some(&at(-120.0, 10.0))), 2);
        assert_eq!(pages::wheel_target(2, 3, Some(&at(0.0, -120.0))), 2);
        assert_eq!(pages::wheel_target(1, 3, Some(&at(0.0, 0.0))), 1);
        assert_eq!(pages::wheel_target(1, 3, None), 1);
    }

    #[test]
    fn follow_position() {
        assert_close(pages::follow_position(1.0, 3, -200.0, 400.0), 1.5);
        assert_close(pages::follow_position(0.0, 3, 400.0, 400.0), -0.3);
        assert_close(pages::follow_position(2.0, 3, -400.0, 400.0), 2.3);
    }

    #[test]
    fn dots_geometry() {
        assert_eq!(pages::dots_geometry(1, 0, Some(0.0)).dots, []);
        let two = pages::dots_geometry(2, 0, Some(0.0));
        assert_eq!(
            two.dots,
            [
                Dot {
                    x: 0.0,
                    width: 24.0,
                    lit: 1.0
                },
                Dot {
                    x: 28.0,
                    width: 8.0,
                    lit: 0.0
                }
            ]
        );
        assert_close(two.width, 36.0);
        // Halfway, both half lit and the row keeps its width.
        let half = pages::dots_geometry(2, 0, Some(0.5));
        assert_close(half.dots[0].lit, 0.5);
        assert_close(half.dots[1].width, 16.0);
        assert_close(half.width, 36.0);
        // Overscroll does not dim the dot shown; no position means the current page.
        assert_close(pages::dots_geometry(3, 0, Some(-0.4)).dots[0].lit, 1.0);
        assert_close(pages::dots_geometry(3, 2, None).dots[2].lit, 1.0);
    }

    #[test]
    fn edge_at() {
        assert_eq!(pages::edge_at(10.0, 400.0, 24.0), -1);
        assert_eq!(pages::edge_at(200.0, 400.0, 24.0), 0);
        assert_eq!(pages::edge_at(390.0, 400.0, 24.0), 1);
    }
}
