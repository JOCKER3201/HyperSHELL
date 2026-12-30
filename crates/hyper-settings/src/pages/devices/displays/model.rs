// Ported from DankMaterialShell (MIT):
//   quickshell/Common/OutputModel.js (logicalSize, checkOverlap, snapToEdges, formatScaleLabel, scale presets) and
//   quickshell/Modules/Settings/DisplayConfig/DisplayConfigState.qml (transform labels)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the pure model of the Displays page: HyperWM's mode strings, the choices of resolution, refresh rate, scale
// and orientation, the logical size of an output and the snapping of a dragged output to its neighbours' edges. DMS
// reads these from its own output model; here they come from HyperWM's `j/monitors all` and the rules of its monitor
// list, stored in dconf (docs/SETTINGS.md section 5.5).
//
// Owner: settings-devices.

/// One mode of an output (`2560x1440@143.97Hz` in HyperWM's `availableModes`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Refresh rate in Hz.
    pub rate: f64,
}

/// Rates closer than this (in Hz) are one choice (`59.94` and `59.9401`).
pub const RATE_TOLERANCE: f64 = 0.005;

/// The mode of HyperWM's text `WxH@RATE[Hz]`; `None` for anything else (`preferred`, `highres`, …).
pub fn parse_mode(text: &str) -> Option<Mode> {
    let (size, rate) = text.trim().split_once('@')?;
    let (width, height) = size.split_once('x')?;
    let rate = rate.trim_end_matches("Hz").trim();
    let mode = Mode {
        width: width.trim().parse().ok()?,
        height: height.trim().parse().ok()?,
        rate: rate.parse().ok()?,
    };
    (mode.width > 0 && mode.height > 0 && mode.rate.is_finite() && mode.rate > 0.0).then_some(mode)
}

/// The modes of an output's `availableModes`, those that parse, in their order.
pub fn modes_of(available: &[String]) -> Vec<Mode> {
    available
        .iter()
        .filter_map(|text| parse_mode(text))
        .collect()
}

/// The distinct sizes of the modes, largest first (by area, then width).
pub fn sizes(modes: &[Mode]) -> Vec<(u32, u32)> {
    let mut sizes: Vec<(u32, u32)> = Vec::new();
    for mode in modes {
        let size = (mode.width, mode.height);
        if !sizes.contains(&size) {
            sizes.push(size);
        }
    }
    sizes.sort_by(|a, b| {
        let area = |s: &(u32, u32)| u64::from(s.0) * u64::from(s.1);
        area(b).cmp(&area(a)).then(b.0.cmp(&a.0))
    });
    sizes
}

/// The distinct refresh rates of a size, highest first.
pub fn rates(modes: &[Mode], size: (u32, u32)) -> Vec<f64> {
    let mut rates: Vec<f64> = Vec::new();
    for mode in modes.iter().filter(|m| (m.width, m.height) == size) {
        if !rates
            .iter()
            .any(|known| (known - mode.rate).abs() < RATE_TOLERANCE)
        {
            rates.push(mode.rate);
        }
    }
    rates.sort_by(|a, b| b.total_cmp(a));
    rates
}

/// The rate of `rates` nearest to `wanted` (the first when `wanted` is not a number); `None` for no rates.
pub fn closest_rate(rates: &[f64], wanted: f64) -> Option<f64> {
    rates
        .iter()
        .copied()
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
}

/// A number with at most `decimals` decimals, trailing zeros (and a bare point) removed.
pub fn trim_number(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// HyperWM's mode text of a size and rate: `2560x1440@143.97`.
pub fn mode_text(size: (u32, u32), rate: f64) -> String {
    format!("{}x{}@{}", size.0, size.1, trim_number(rate, 3))
}

/// The label of a size: `2560 × 1440`.
pub fn size_label(size: (u32, u32)) -> String {
    format!("{} × {}", size.0, size.1)
}

/// The label of a rate: `144 Hz`, `59.94 Hz`.
pub fn rate_label(rate: f64) -> String {
    format!("{} Hz", trim_number(rate, 2))
}

/// The scales offered: 100 % to 300 % in 25 % steps and the current one, ascending, without near-duplicates.
pub fn scale_options(current: f64) -> Vec<f64> {
    let mut scales: Vec<f64> = (4..=12).map(|step| f64::from(step) * 0.25).collect();
    if current.is_finite() && current > 0.0 {
        let rounded = (current * 1e4).round() / 1e4;
        if !scales.iter().any(|known| (known - rounded).abs() < 0.001) {
            scales.push(rounded);
        }
    }
    scales.sort_by(f64::total_cmp);
    scales
}

/// The label of a scale: `125 %`, `133.33 %`.
pub fn scale_label(scale: f64) -> String {
    format!("{} %", trim_number(scale * 100.0, 2))
}

/// The text of a scale in a monitor rule (`1.25`, `2`).
pub fn scale_text(scale: f64) -> String {
    trim_number(scale, 6)
}

/// The orientations in the order of the dropdown: wl_output's transform numbers and their labels (GNOME's names for
/// the four rotations, then the mirrored ones).
pub const TRANSFORMS: [(i64, &str); 8] = [
    (0, "Landscape"),
    (1, "Portrait right"),
    (3, "Portrait left"),
    (2, "Landscape flipped"),
    (4, "Mirrored"),
    (5, "Mirrored, portrait right"),
    (7, "Mirrored, portrait left"),
    (6, "Mirrored, landscape flipped"),
];

/// The four rotations of [`TRANSFORMS`]: what the orientation dropdown lists itself.
pub fn rotations() -> &'static [(i64, &'static str)] {
    &TRANSFORMS[..4]
}

/// The four mirrored transforms of [`TRANSFORMS`]: listed under "More" in the orientation dropdown.
pub fn mirrored() -> &'static [(i64, &'static str)] {
    &TRANSFORMS[4..]
}

/// Whether the transform number is one of the mirrored ones.
pub fn is_mirrored(transform: i64) -> bool {
    mirrored().iter().any(|(number, _)| *number == transform)
}

/// The label of a transform number (`Landscape` for unknown numbers).
pub fn transform_label(transform: i64) -> &'static str {
    TRANSFORMS
        .iter()
        .find(|(number, _)| *number == transform)
        .map_or("Landscape", |(_, label)| label)
}

/// Whether the transform turns the output by a quarter (its width and height swap).
pub fn transform_swaps(transform: i64) -> bool {
    matches!(transform, 1 | 3 | 5 | 7)
}

/// The size of an output in the compositor's layout: its mode's size turned by the transform and divided by the
/// scale, rounded (HyperWM's layout uses whole logical pixels).
pub fn logical_size(width: i32, height: i32, scale: f64, transform: i64) -> (i32, i32) {
    let (width, height) = if transform_swaps(transform) {
        (height, width)
    } else {
        (width, height)
    };
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        (f64::from(width) / scale).round() as i32,
        (f64::from(height) / scale).round() as i32,
    )
}

/// An output placed in the layout (logical pixels).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The output's name.
    pub name: String,
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

/// DMS's snap distance in logical pixels.
pub const SNAP_THRESHOLD: i32 = 200;

/// Whether a rectangle overlaps any of the placed outputs (touching edges do not overlap).
pub fn overlaps(others: &[Placed], x: i32, y: i32, width: i32, height: i32) -> bool {
    others.iter().any(|other| {
        !(x + width <= other.x
            || x >= other.x + other.width
            || y + height <= other.y
            || y >= other.y + other.height)
    })
}

/// The four edge alignments of a dragged extent against a neighbour's edge: (position, distance).
fn axis_snaps(edge: i32, extent: i32, position: i32, test_extent: i32) -> [(i32, i32); 4] {
    let far = edge + extent;
    let test_far = position + test_extent;
    [
        (far, (position - far).abs()),
        (edge - test_extent, (test_far - edge).abs()),
        (edge, (position - edge).abs()),
        (far - test_extent, (test_far - far).abs()),
    ]
}

/// The nearest of the snaps under `best` (DMS's `nearestSnap`: the first of equal distances wins).
fn nearest(snaps: [(i32, i32); 4], value: i32, best: i32) -> (i32, i32) {
    let (mut value, mut best) = (value, best);
    for (candidate, distance) in snaps {
        if distance < best {
            best = distance;
            value = candidate;
        }
    }
    (value, best)
}

/// Where a dragged output of `width` × `height` dropped at (`x`, `y`) lands: its edges snap to the neighbours' edges
/// within [`SNAP_THRESHOLD`] on each axis; when the snapped position overlaps a neighbour, one axis is kept as dropped,
/// else both (DMS's `snapToEdges`).
pub fn snap(others: &[Placed], x: i32, y: i32, width: i32, height: i32) -> (i32, i32) {
    let (mut snapped_x, mut snapped_y) = (x, y);
    let (mut best_x, mut best_y) = (SNAP_THRESHOLD, SNAP_THRESHOLD);
    for other in others {
        (snapped_x, best_x) = nearest(
            axis_snaps(other.x, other.width, x, width),
            snapped_x,
            best_x,
        );
        (snapped_y, best_y) = nearest(
            axis_snaps(other.y, other.height, y, height),
            snapped_y,
            best_y,
        );
    }
    if !overlaps(others, snapped_x, snapped_y, width, height) {
        (snapped_x, snapped_y)
    } else if !overlaps(others, snapped_x, y, width, height) {
        (snapped_x, y)
    } else if !overlaps(others, x, snapped_y, width, height) {
        (x, snapped_y)
    } else {
        (x, y)
    }
}

/// The bounding box (x, y, width, height) of placed outputs; a 1920 × 1080 box at the origin without any (DMS's
/// default).
pub fn bounds(placed: &[Placed]) -> (i32, i32, i32, i32) {
    let Some(first) = placed.first() else {
        return (0, 0, 1920, 1080);
    };
    let (mut min_x, mut min_y) = (first.x, first.y);
    let (mut max_x, mut max_y) = (first.x + first.width, first.y + first.height);
    for output in placed {
        min_x = min_x.min(output.x);
        min_y = min_y.min(output.y);
        max_x = max_x.max(output.x + output.width);
        max_y = max_y.max(output.y + output.height);
    }
    (min_x, min_y, max_x - min_x, max_y - min_y)
}

/// The canvas mapping of the arrangement view: the scale factor and the offset that fit `bounds` into a canvas of
/// `width` × `height` with `padding` all around, centred (DMS's `MonitorCanvas`).
pub fn canvas_fit(
    bounds: (i32, i32, i32, i32),
    width: f32,
    height: f32,
    padding: f32,
) -> (f32, (f32, f32)) {
    let (min_x, min_y, bounds_width, bounds_height) = bounds;
    if bounds_width <= 0 || bounds_height <= 0 || width <= 0.0 || height <= 0.0 {
        return (0.1, (0.0, 0.0));
    }
    let factor = ((width - 2.0 * padding) / bounds_width as f32)
        .min((height - 2.0 * padding) / bounds_height as f32)
        .max(0.001);
    let offset = (
        (width - bounds_width as f32 * factor) / 2.0 - min_x as f32 * factor,
        (height - bounds_height as f32 * factor) / 2.0 - min_y as f32 * factor,
    );
    (factor, offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(name: &str, x: i32, y: i32, width: i32, height: i32) -> Placed {
        Placed {
            name: name.to_owned(),
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn hyperwm_mode_strings_parse_with_and_without_the_unit() {
        // The format of HyperWM's `availableModes`: width x height @ rate Hz.
        assert_eq!(
            parse_mode("2560x1440@143.97Hz"),
            Some(Mode {
                width: 2560,
                height: 1440,
                rate: 143.97
            })
        );
        assert_eq!(parse_mode("1920x1080@60").map(|m| m.rate), Some(60.0));
        assert_eq!(parse_mode("preferred"), None);
        assert_eq!(parse_mode("0x0@60"), None);
        assert_eq!(parse_mode("1920x1080@x"), None);
    }

    #[test]
    fn sizes_and_rates_are_distinct_and_ordered() {
        let modes = modes_of(&[
            "1920x1080@60.00Hz".to_owned(),
            "2560x1440@144.00Hz".to_owned(),
            "2560x1440@59.95Hz".to_owned(),
            "2560x1440@59.9501Hz".to_owned(),
            "1280x1024@75.02Hz".to_owned(),
            "junk".to_owned(),
        ]);
        assert_eq!(modes.len(), 5);
        assert_eq!(sizes(&modes), [(2560, 1440), (1920, 1080), (1280, 1024)]);
        assert_eq!(rates(&modes, (2560, 1440)), [144.0, 59.95]);
        assert_eq!(rates(&modes, (800, 600)), Vec::<f64>::new());
    }

    #[test]
    fn the_nearest_rate_is_kept_when_the_size_changes() {
        assert_eq!(closest_rate(&[144.0, 60.0], 59.94), Some(60.0));
        assert_eq!(closest_rate(&[75.0], 144.0), Some(75.0));
        assert_eq!(closest_rate(&[], 60.0), None);
    }

    #[test]
    fn labels_and_mode_texts() {
        assert_eq!(mode_text((2560, 1440), 143.97), "2560x1440@143.97");
        assert_eq!(mode_text((1920, 1080), 60.0), "1920x1080@60");
        assert_eq!(size_label((2560, 1440)), "2560 × 1440");
        assert_eq!(rate_label(144.0), "144 Hz");
        assert_eq!(rate_label(59.94), "59.94 Hz");
        assert_eq!(scale_label(1.25), "125 %");
        assert_eq!(scale_label(1.0 + 1.0 / 3.0), "133.33 %");
        assert_eq!(scale_text(2.0), "2");
        assert_eq!(scale_text(1.25), "1.25");
    }

    #[test]
    fn scale_options_are_100_to_300_in_quarters_plus_the_current() {
        let options = scale_options(1.0);
        assert_eq!(options.len(), 9);
        assert_eq!(options.first(), Some(&1.0));
        assert_eq!(options.last(), Some(&3.0));
        let with_current = scale_options(1.6667);
        assert_eq!(with_current.len(), 10);
        assert!(with_current.contains(&1.6667));
        // 1.7497 is within a thousandth of nothing, 1.75 is a step: no duplicate.
        assert_eq!(scale_options(1.7501).len(), 9);
    }

    #[test]
    fn transforms_have_gnomes_names_and_the_quarter_turns_swap() {
        assert_eq!(transform_label(0), "Landscape");
        assert_eq!(transform_label(1), "Portrait right");
        assert_eq!(transform_label(3), "Portrait left");
        assert_eq!(transform_label(2), "Landscape flipped");
        assert_eq!(transform_label(99), "Landscape");
        assert!(
            transform_swaps(1) && transform_swaps(3) && transform_swaps(5) && transform_swaps(7)
        );
        assert!(
            !transform_swaps(0)
                && !transform_swaps(2)
                && !transform_swaps(4)
                && !transform_swaps(6)
        );
        let numbers: Vec<i64> = TRANSFORMS.iter().map(|(n, _)| *n).collect();
        let mut sorted = numbers.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn the_logical_size_divides_by_the_scale_after_the_turn() {
        assert_eq!(logical_size(2560, 1440, 1.0, 0), (2560, 1440));
        assert_eq!(logical_size(2560, 1440, 1.25, 0), (2048, 1152));
        assert_eq!(logical_size(2560, 1440, 2.0, 1), (720, 1280));
        assert_eq!(logical_size(1920, 1080, 1.5, 6), (1280, 720));
        // A broken scale counts as 1.
        assert_eq!(logical_size(1920, 1080, 0.0, 0), (1920, 1080));
    }

    #[test]
    fn touching_edges_do_not_overlap() {
        let others = [placed("A", 0, 0, 1920, 1080)];
        assert!(!overlaps(&others, 1920, 0, 1280, 720));
        assert!(overlaps(&others, 1919, 0, 1280, 720));
        assert!(!overlaps(&others, 0, 1080, 100, 100));
        assert!(overlaps(&others, 100, 100, 10, 10));
    }

    #[test]
    fn a_dropped_output_snaps_to_the_edge_of_its_neighbour() {
        let others = [placed("A", 0, 0, 1920, 1080)];
        // Dropped 30 px right of A's far edge and 50 px down: snaps to the edge, the vertical edges follow A's top.
        assert_eq!(snap(&others, 1950, 50, 1280, 720), (1920, 0));
        // Dropped below A with a small horizontal offset: flush below, left aligned.
        assert_eq!(snap(&others, 40, 1100, 1280, 720), (0, 1080));
        // Far away (beyond the threshold on both axes): as dropped.
        assert_eq!(snap(&others, 5000, 5000, 100, 100), (5000, 5000));
    }

    #[test]
    fn a_snap_that_would_overlap_keeps_one_axis_as_dropped() {
        let others = [placed("A", 0, 0, 1000, 1000)];
        // Dropped inside A near its left edge: x snaps to A's near edge less the width (-100 → flush left), y snaps
        // to 0, which overlaps nothing at x = -100 ... the result must not overlap A.
        let (x, y) = snap(&others, -90, 10, 100, 100);
        assert!(!overlaps(&others, x, y, 100, 100), "{x},{y}");
    }

    #[test]
    fn the_bounds_and_the_canvas_fit() {
        assert_eq!(bounds(&[]), (0, 0, 1920, 1080));
        let both = [
            placed("A", 0, 0, 1920, 1080),
            placed("B", 1920, -200, 1280, 720),
        ];
        assert_eq!(bounds(&both), (0, -200, 3200, 1280));
        let (factor, (offset_x, offset_y)) = canvas_fit((0, 0, 1000, 500), 520.0, 280.0, 10.0);
        // (520 - 20) / 1000 = 0.5, (280 - 20) / 500 = 0.52: the width limits.
        assert!((factor - 0.5).abs() < 1e-6);
        assert!((offset_x - 10.0).abs() < 1e-4);
        assert!((offset_y - 15.0).abs() < 1e-4);
    }
}
