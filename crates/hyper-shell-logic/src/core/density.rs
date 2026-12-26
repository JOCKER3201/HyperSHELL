// Ported from hyper-shell (Apache-2.0):
//   Core/js/density.js
//   tests/qml/tst_density.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: `measure`'s input is `Input`, whose optional numbers are `Option`s (JS `undefined`); its result is `Metrics`.

// How large the shell draws on a screen. Like Android, the shell measures its interface in density-independent pixels
// (dp) and picks layouts by the screen's size in dp. Android gives a phone a dp of about 0.16 mm and an external
// monitor a dp of 0.2167 mm (48 dp = 10.4 mm; AOSP frameworks/base, LogicalDisplay): what a dp measures grows with the
// distance a screen is looked at from. Here a dp is one fixed angle seen from a viewing distance guessed from the
// screen's diagonal, anchored at Android's two choices (phones, 24-inch monitors); the larger screens' anchors are
// assumptions of this shell.
//
// Mode pixels are the monitor's own, before the compositor scales and rotates them; logical pixels are what the shell
// draws in, after that.

// The angle of a dp in radians: Android's phone dp (0.159 mm) seen from 350 mm.
pub const DP_ANGLE: f64 = 0.000454;

// Viewing distance in mm by diagonal in inches, linear between these anchors.
pub const VIEWING_DISTANCE: [(f64, f64); 8] = [
    (7.0, 350.0),
    (11.0, 400.0),
    (13.0, 450.0),
    (24.0, 477.0),
    (32.0, 600.0),
    (43.0, 800.0),
    (65.0, 2800.0),
    (85.0, 3500.0),
];

// The diagonal assumed for a monitor that reports no believable physical size, as Android assumes for external
// displays.
pub const ASSUMED_DIAGONAL: f64 = 24.0;

// Never less than one device pixel per dp: the programs around the shell are drawn at least that large.
pub const MIN_DEVICE_PX_PER_DP: f64 = 1.0;

pub fn viewing_distance(diagonal: f64) -> f64 {
    let anchors = VIEWING_DISTANCE;
    if diagonal <= anchors[0].0 {
        return anchors[0].1;
    }
    for i in 1..anchors.len() {
        let (d1, v1) = anchors[i];
        if diagonal <= d1 {
            let (d0, v0) = anchors[i - 1];
            return v0 + (v1 - v0) * (diagonal - d0) / (d1 - d0);
        }
    }
    anchors[anchors.len() - 1].1
}

// Whether the physical size a monitor reports can be believed: some report none, a placeholder, or one that does not
// fit the shape of their pixels. Both sizes are unrotated.
pub fn plausible_size(mode_width: f64, mode_height: f64, mm_width: f64, mm_height: f64) -> bool {
    if !(mode_width > 0.0 && mode_height > 0.0 && mm_width > 0.0 && mm_height > 0.0) {
        return false;
    }
    let ppi = mode_width.hypot(mode_height) / (mm_width.hypot(mm_height) / 25.4);
    if !(20.0..=800.0).contains(&ppi) {
        return false;
    }
    ((mm_width / mm_height) / (mode_width / mode_height))
        .ln()
        .abs()
        <= 0.1
}

/// What `measure` reads: `mode_width`, `mode_height` (pixels), `mm_width`, `mm_height` (as the monitor reports them,
/// `None` or 0 when unknown), `logical_width`, `logical_height` (as the shell sees the screen), `scale` (the
/// compositor's), and optionally `diagonal` (inches, overriding what the monitor reports) and `user_scale` (the
/// user's display size, 1 by default).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Input {
    pub mode_width: Option<f64>,
    pub mode_height: Option<f64>,
    pub mm_width: Option<f64>,
    pub mm_height: Option<f64>,
    pub logical_width: f64,
    pub logical_height: f64,
    pub scale: Option<f64>,
    pub diagonal: Option<f64>,
    pub user_scale: Option<f64>,
}

/// The screen's measures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub diagonal: f64,
    pub size_known: bool,
    pub ppi: f64,
    /// Logical pixels per millimetre of the screen.
    pub px_per_mm: f64,
    /// Logical pixels per dp.
    pub px_per_dp: f64,
    pub device_px_per_dp: f64,
    pub scale: f64,
    pub width_dp: f64,
    pub height_dp: f64,
    pub smallest_dp: f64,
    pub largest_dp: f64,
}

// `value > 0` of a number that may be missing.
fn positive(value: Option<f64>) -> Option<f64> {
    value.filter(|value| *value > 0.0)
}

// The screen's measures.
pub fn measure(input: &Input) -> Metrics {
    // `input.scale || 1`: a scale of 0, NaN or none is 1.
    let scale_or_one = input
        .scale
        .filter(|scale| *scale != 0.0 && !scale.is_nan())
        .unwrap_or(1.0);
    let mode_width = positive(input.mode_width).unwrap_or(input.logical_width * scale_or_one);
    let mode_height = positive(input.mode_height).unwrap_or(input.logical_height * scale_or_one);
    let scale = positive(input.scale).unwrap_or(1.0);
    let mut diagonal = ASSUMED_DIAGONAL;
    let mut size_known = false;
    if let Some(given) = positive(input.diagonal) {
        diagonal = given;
        size_known = true;
    } else if let (Some(mm_width), Some(mm_height)) = (input.mm_width, input.mm_height)
        && plausible_size(mode_width, mode_height, mm_width, mm_height)
    {
        diagonal = mm_width.hypot(mm_height) / 25.4;
        size_known = true;
    }
    let ppi = mode_width.hypot(mode_height) / diagonal;
    let mm_per_dp = DP_ANGLE * viewing_distance(diagonal);
    let device_px_per_dp = MIN_DEVICE_PX_PER_DP.max(ppi / 25.4 * mm_per_dp)
        * positive(input.user_scale).unwrap_or(1.0);
    let px_per_dp = device_px_per_dp / scale;
    let width_dp = input.logical_width / px_per_dp;
    let height_dp = input.logical_height / px_per_dp;
    Metrics {
        diagonal,
        size_known,
        ppi,
        px_per_mm: ppi / 25.4 / scale,
        px_per_dp,
        device_px_per_dp,
        scale,
        width_dp,
        height_dp,
        smallest_dp: width_dp.min(height_dp),
        largest_dp: width_dp.max(height_dp),
    }
}

#[cfg(test)]
mod tests {
    use super as density;
    use super::Input;
    use crate::test_util::assert_close;

    // A screen as a monitor reports it: pixels, millimetres, the compositor's scale (rotation swaps the logical size).
    fn screen(width: f64, height: f64, mm_width: f64, mm_height: f64, scale: f64) -> Input {
        Input {
            mode_width: Some(width),
            mode_height: Some(height),
            mm_width: Some(mm_width),
            mm_height: Some(mm_height),
            logical_width: width / scale,
            logical_height: height / scale,
            scale: Some(scale),
            ..Input::default()
        }
    }

    fn mm_for(width: f64, height: f64, diagonal: f64) -> (f64, f64) {
        let k = diagonal * 25.4 / width.hypot(height);
        (width * k, height * k)
    }

    #[test]
    fn phone_is_close_to_android() {
        // 6.1 inches, 1080x2400: Android gives such a phone 2.625 (420 dpi).
        let (w, h) = mm_for(1080.0, 2400.0, 6.1);
        let m = density::measure(&screen(1080.0, 2400.0, w, h, 1.0));
        assert!(
            (m.device_px_per_dp - 2.625).abs() < 0.15,
            "{}",
            m.device_px_per_dp
        );
        assert!(
            m.smallest_dp > 380.0 && m.smallest_dp < 430.0,
            "{}",
            m.smallest_dp
        );
        assert!(m.size_known);
    }

    #[test]
    fn monitor_of24_inches_matches_androids_external_displays() {
        // Android: ppi * 1.3648 dpi; for 24 inches at 3840x2160 that is 251 dpi, 1.57 px/dp.
        let (w, h) = mm_for(3840.0, 2160.0, 24.0);
        let m = density::measure(&screen(3840.0, 2160.0, w, h, 1.0));
        assert!(
            (m.device_px_per_dp - 1.57).abs() < 0.02,
            "{}",
            m.device_px_per_dp
        );
    }

    #[test]
    fn low_density_monitor_is_not_drawn_smaller_than_its_pixels() {
        // 24 inches at 1920x1080 would be 0.79 px/dp on Android.
        let (w, h) = mm_for(1920.0, 1080.0, 24.0);
        let m = density::measure(&screen(1920.0, 1080.0, w, h, 1.0));
        assert_close(m.device_px_per_dp, 1.0);
    }

    #[test]
    fn compositor_scale_is_taken_out() {
        // The same 27-inch 4K monitor at scale 1 and 1.5: the same physical size, fewer logical pixels per dp.
        let (w, h) = mm_for(3840.0, 2160.0, 27.0);
        let a = density::measure(&screen(3840.0, 2160.0, w, h, 1.0));
        let b = density::measure(&screen(3840.0, 2160.0, w, h, 1.5));
        assert_close(a.device_px_per_dp, b.device_px_per_dp);
        assert_close(b.px_per_dp, a.px_per_dp / 1.5);
        assert_close(a.width_dp, b.width_dp);
    }

    #[test]
    fn unknown_size_assumes24_inches() {
        let m = density::measure(&screen(1920.0, 1080.0, 0.0, 0.0, 1.0));
        assert!(!m.size_known);
        assert_close(m.diagonal, 24.0);
    }

    #[test]
    fn placeholder_sizes_are_not_believed() {
        // Projector-like placeholders and sizes that do not fit the pixels' shape.
        assert!(!density::plausible_size(1920.0, 1080.0, 16.0, 9.0));
        assert!(!density::plausible_size(1920.0, 1080.0, 600.0, 600.0));
        assert!(density::plausible_size(1920.0, 1080.0, 309.0, 174.0));
    }

    #[test]
    fn diagonal_override_wins() {
        let input = Input {
            diagonal: Some(6.1),
            ..screen(1920.0, 1080.0, 0.0, 0.0, 1.0)
        };
        let m = density::measure(&input);
        assert!(m.size_known);
        assert_close(m.diagonal, 6.1);
    }

    #[test]
    fn rotation_keeps_the_density() {
        let (w, h) = mm_for(1200.0, 1920.0, 10.0);
        let portrait = density::measure(&screen(1200.0, 1920.0, w, h, 1.0));
        let landscape = density::measure(&Input {
            logical_width: 1920.0,
            logical_height: 1200.0,
            ..screen(1200.0, 1920.0, w, h, 1.0)
        });
        assert_close(portrait.px_per_dp, landscape.px_per_dp);
        assert_close(portrait.smallest_dp, landscape.smallest_dp);
        assert!(
            portrait.smallest_dp >= 600.0,
            "a 10-inch tablet is a large screen: {}",
            portrait.smallest_dp
        );
    }

    #[test]
    fn user_scale() {
        let (w, h) = mm_for(2560.0, 1600.0, 14.0);
        let a = density::measure(&screen(2560.0, 1600.0, w, h, 2.0));
        let b = density::measure(&Input {
            user_scale: Some(1.15),
            ..screen(2560.0, 1600.0, w, h, 2.0)
        });
        assert_close(b.px_per_dp, a.px_per_dp * 1.15);
    }

    #[test]
    fn viewing_distance_grows_with_the_screen() {
        let mut last = 0.0;
        for d in [
            4.0, 7.0, 10.0, 13.0, 15.6, 24.0, 27.0, 32.0, 43.0, 55.0, 65.0, 85.0, 120.0,
        ] {
            let v = density::viewing_distance(d);
            assert!(v >= last, "{d} inches: {v}");
            last = v;
        }
    }
}
