// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/floating.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the remembered places (`Settings.keyboardPositions`) are a `BTreeMap<String, Point>`, in dp.

use std::collections::BTreeMap;

use crate::geometry::{Point, Rect, Size};
use crate::js::round;

// Where the floating keyboard stands, as Gboard's floating keyboard (AOSP has none): first at the bottom centre of the
// work area, then wherever its handle takes it, kept whole inside the work area, and remembered per output. The place
// is kept in dp from the work area's top-left corner, so that it survives a change of the display size or of the
// work area. Rects and places are { x, y } / { x, y, width, height } in the screen's logical pixels.

// The default place's distance above the work area's bottom edge.
pub const BOTTOM_MARGIN_DP: f64 = 16.0;

/// The places remembered per output, in dp from the work area's top-left corner.
pub type Positions = BTreeMap<String, Point>;

pub fn default_place(work_area: &Rect, size: &Size, px_per_dp: f64) -> Point {
    clamp(
        Point {
            x: work_area.x + (work_area.width - size.width) / 2.0,
            y: work_area.y + work_area.height - size.height - BOTTOM_MARGIN_DP * px_per_dp,
        },
        work_area,
        size,
    )
}

pub fn clamp(place: Point, work_area: &Rect, size: &Size) -> Point {
    let max_x = work_area.x + (work_area.width - size.width).max(0.0);
    let max_y = work_area.y + (work_area.height - size.height).max(0.0);
    Point {
        x: work_area.x.max(max_x.min(place.x)),
        y: work_area.y.max(max_y.min(place.y)),
    }
}

pub fn to_dp(place: Point, work_area: &Rect, px_per_dp: f64) -> Point {
    Point {
        x: (place.x - work_area.x) / px_per_dp,
        y: (place.y - work_area.y) / px_per_dp,
    }
}

pub fn from_dp(stored: Point, work_area: &Rect, px_per_dp: f64) -> Point {
    Point {
        x: work_area.x + stored.x * px_per_dp,
        y: work_area.y + stored.y * px_per_dp,
    }
}

// The place for an output: the remembered one (positions: Settings.keyboardPositions) clamped into the work area, or
// the default.
pub fn place_for(
    positions: &Positions,
    output: &str,
    work_area: &Rect,
    size: &Size,
    px_per_dp: f64,
) -> Point {
    if let Some(stored) = positions.get(output)
        && stored.x.is_finite()
        && stored.y.is_finite()
    {
        return clamp(from_dp(*stored, work_area, px_per_dp), work_area, size);
    }
    default_place(work_area, size, px_per_dp)
}

// A new positions object with the output's place (in dp) remembered.
pub fn remember(positions: &Positions, output: &str, place_dp: Point) -> Positions {
    let mut all = positions.clone();
    all.insert(
        output.to_string(),
        Point {
            x: round(place_dp.x * 10.0) / 10.0,
            y: round(place_dp.y * 10.0) / 10.0,
        },
    );
    all
}

#[cfg(test)]
mod tests {
    use super as floating;
    use super::{Point, Positions, Rect, Size};
    use crate::test_util::assert_close;

    fn area() -> Rect {
        Rect::new(10.0, 40.0, 1900.0, 1000.0)
    }

    fn size() -> Size {
        Size::new(600.0, 340.0)
    }

    fn assert_point(actual: Point, x: f64, y: f64) {
        assert_close(actual.x, x);
        assert_close(actual.y, y);
    }

    #[test]
    fn default_is_centred_at_the_bottom() {
        let place = floating::default_place(&area(), &size(), 1.5);
        assert_close(place.x, 10.0 + (1900.0 - 600.0) / 2.0);
        assert_close(place.y, 40.0 + 1000.0 - 340.0 - 24.0);
    }

    #[test]
    fn clamp() {
        assert_point(
            floating::clamp(Point::new(-100.0, -100.0), &area(), &size()),
            10.0,
            40.0,
        );
        assert_point(
            floating::clamp(Point::new(5000.0, 5000.0), &area(), &size()),
            10.0 + 1300.0,
            40.0 + 660.0,
        );
    }

    #[test]
    fn remember_and_restore() {
        let positions = floating::remember(
            &Positions::new(),
            "DP-1",
            floating::to_dp(Point::new(110.0, 340.0), &area(), 2.0),
        );
        assert_eq!(positions["DP-1"], Point::new(50.0, 150.0));
        assert_point(
            floating::place_for(&positions, "DP-1", &area(), &size(), 2.0),
            110.0,
            340.0,
        );
        // Another output has none: the default.
        assert_eq!(
            floating::place_for(&positions, "DP-2", &area(), &size(), 2.0),
            floating::default_place(&area(), &size(), 2.0)
        );
    }

    #[test]
    fn remembered_place_clamped_into_a_smaller_area() {
        let positions: Positions = [("DP-1".to_string(), Point::new(800.0, 400.0))]
            .into_iter()
            .collect();
        let small = Rect::new(0.0, 0.0, 1000.0, 600.0);
        assert_point(
            floating::place_for(&positions, "DP-1", &small, &size(), 2.0),
            400.0,
            260.0,
        );
    }
}
