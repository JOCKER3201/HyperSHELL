// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/keyboardSize.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the screen's `metrics` (Core/js/density.js) are the `Metrics` struct of the five numbers this module reads;
// the mode is the `Mode` enum, the style the `KeyboardStyle` enum; `placement`'s preference (a value of
// Settings.keyboardModes, absent when the screen has none) is an `Option<&str>`; the desktop keyboard's objects are the
// `DesktopKeyMetrics` and `DesktopFloatingSize` structs; `rows` is a count (`desktop_layout::ROWS`).
//
// Owner (fleet 3): p4-keyboard-core (docs/SHELL-P4.md). The desktop keyboard's functions are complete in the contract's
// stub; their tests (tst_keyboard_desktop's `whichScreensGetIt` and `sizes`) are the owner's to port.

use crate::js::round;

use super::key_geometry::Paddings;

// Which keyboard a screen gets, how large it is and where it goes. Screens under DESKTOP_FROM_DIAGONAL get LatinIME's
// keyboard: in the frame's bottom band on small screens, floating on larger ones. The heights are LatinIME's
// (ResourceUtils.getDefaultKeyboardHeight with values/config.xml, values-land and values-sw600dp); the floating
// keyboard's size is this shell's own, after Gboard's floating mode (AOSP has none): a phone-sized keyboard with a
// handle bar below the keys. Larger screens get the desktop keyboard (desktopLayout.js, after Onboard's Compact
// layout), docked in the frame's bottom band or floating as the user switches it, per screen.

// The keyboard is part of the frame on screens of this diagonal and less: hyper-shell's Profile.FRAME_FROM_DIAGONAL
// (Core/js/profile.js), up to which the frame has no band, as a phone has none.
pub const FRAME_FROM_DIAGONAL: f64 = 7.0;

// config_default_keyboard_height (portrait phone, landscape phone, sw600dp) and config_max_keyboard_height (46 %p).
pub const KEYBOARD_HEIGHT_DP: f64 = 205.6;
pub const KEYBOARD_HEIGHT_LAND_DP: f64 = 176.0;
pub const KEYBOARD_HEIGHT_SW600_DP: f64 = 302.4;
pub const MAX_HEIGHT_FRACTION: f64 = 0.46;
// Ours: the gesture area under the keys in frame mode, where the navigation handle is drawn (Android keeps the
// gesture navigation bar below the input method).
pub const BOTTOM_PADDING_DP: f64 = 24.0;
// config_keyboard_top_padding_holo, config_keyboard_bottom_padding_holo (of the keyboard's height),
// config_key_vertical_gap_holo (of its height) and config_key_horizontal_gap_holo (of its width). LatinIME's LXX theme
// zeroes them and pads its key drawables instead; here they are the visible gaps.
pub const TOP_PADDING_FRACTION: f64 = 0.02335;
pub const BOTTOM_PADDING_FRACTION: f64 = 0.04669;
pub const VERTICAL_GAP_FRACTION: f64 = 0.06127;
pub const HORIZONTAL_GAP_FRACTION: f64 = 0.01739;
// The floating keyboard: its width, its margin from the work area's edges and its handle bar.
pub const FLOATING_WIDTH_DP: f64 = 420.0;
pub const FLOATING_MARGIN_DP: f64 = 16.0;
pub const HANDLE_HEIGHT_DP: f64 = 24.0;

// The desktop keyboard takes the screens of this diagonal and more (Onboard is made for tablets and laptops).
pub const DESKTOP_FROM_DIAGONAL: f64 = 10.0;
// Ours: its rows' pitch, about a finger's width (9.5 mm), less where the rows would take more than
// DESKTOP_MAX_HEIGHT_FRACTION of the height; a letter key at most DESKTOP_MAX_KEY_ASPECT times as wide as the pitch,
// so that the keys of a wide screen keep their shape and the keyboard stands in the middle of the band; the padding
// around the keys and the gap between them (of the pitch); floating, at most this share of the work area's width.
pub const DESKTOP_ROW_PITCH_DP: f64 = 60.0;
pub const DESKTOP_MAX_HEIGHT_FRACTION: f64 = 0.4;
pub const DESKTOP_MAX_KEY_ASPECT: f64 = 1.5;
pub const DESKTOP_PADDING_DP: f64 = 6.0;
pub const DESKTOP_GAP_FRACTION: f64 = 0.1;
pub const DESKTOP_FLOATING_WIDTH_FRACTION: f64 = 0.75;

/// Where the keyboard goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Frame,
    Floating,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::Floating => "floating",
        }
    }
}

// LatinIME's keyboard's place: "frame" (part of the frame's bottom band) up to FRAME_FROM_DIAGONAL, "floating" above.
pub fn mode(diagonal_inches: f64) -> Mode {
    if diagonal_inches > 0.0 && diagonal_inches <= FRAME_FROM_DIAGONAL {
        Mode::Frame
    } else {
        Mode::Floating
    }
}

/// Which keyboard a screen gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardStyle {
    /// LatinIME's keyboard.
    Android,
    /// The desktop keyboard (desktopLayout.js).
    Desktop,
}

impl KeyboardStyle {
    /// "android" or "desktop".
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Desktop => "desktop",
        }
    }
}

// The keyboard a screen of that diagonal gets: "desktop" from DESKTOP_FROM_DIAGONAL, else "android" (LatinIME's; a
// screen of unknown diagonal, 0, too).
pub fn style(diagonal_inches: f64) -> KeyboardStyle {
    if diagonal_inches >= DESKTOP_FROM_DIAGONAL {
        KeyboardStyle::Desktop
    } else {
        KeyboardStyle::Android
    }
}

// Where the keyboard goes: "frame" (docked: part of the frame's bottom band, the windows resized above it) or
// "floating". LatinIME's keyboard by mode(); the desktop keyboard docked unless the user made it float on that screen
// (preference: "floating" or "docked", Settings.keyboardModes).
pub fn placement(diagonal_inches: f64, preference: Option<&str>) -> Mode {
    if style(diagonal_inches) == KeyboardStyle::Desktop {
        return if preference == Some("floating") {
            Mode::Floating
        } else {
            Mode::Frame
        };
    }
    mode(diagonal_inches)
}

/// The desktop keyboard's keys (`desktopKeys`'s object): the row pitch, a letter key's width, the keys' size and the
/// padding around them, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DesktopKeyMetrics {
    pub pitch: f64,
    pub unit: f64,
    pub keys_width: f64,
    pub keys_height: f64,
    pub padding: f64,
}

// The desktop keyboard's keys in availablePx of width on a screen (or work area) heightPx tall, in logical pixels:
// { pitch, unit, keysWidth, keysHeight, padding }, unit being a letter key's width for a layout units wide and rows
// tall (desktopLayout.js UNITS, ROWS).
pub fn desktop_keys(
    available_px: f64,
    height_px: f64,
    px_per_dp: f64,
    rows: usize,
    units: f64,
) -> DesktopKeyMetrics {
    let rows = rows as f64;
    let padding = DESKTOP_PADDING_DP * px_per_dp;
    let pitch = 0.0_f64.max(
        (DESKTOP_ROW_PITCH_DP * px_per_dp)
            .min((DESKTOP_MAX_HEIGHT_FRACTION * height_px - 2.0 * padding) / rows),
    );
    let unit =
        0.0_f64.max(((available_px - 2.0 * padding) / units).min(DESKTOP_MAX_KEY_ASPECT * pitch));
    DesktopKeyMetrics {
        pitch,
        unit,
        keys_width: unit * units,
        keys_height: pitch * rows,
        padding,
    }
}

// What the docked desktop keyboard takes from the bottom of the screen: its keys, the padding around them and the
// gesture area under them (gesturePx: the band of the navigation handle), snapped to device pixels.
pub fn desktop_frame_inset_px(keys: &DesktopKeyMetrics, gesture_px: f64, scale: f64) -> f64 {
    snap(
        keys.keys_height + 2.0 * keys.padding + 0.0_f64.max(gesture_px),
        scale,
    )
}

/// The floating desktop keyboard's size (`desktopFloatingSize`'s object).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DesktopFloatingSize {
    pub width: f64,
    pub height: f64,
    /// The keys with their padding.
    pub keys_height: f64,
    pub handle_height: f64,
    pub keys: DesktopKeyMetrics,
}

// The floating desktop keyboard in a work area: { width, height, keysHeight, handleHeight, keys }, keysHeight being
// the keys with their padding.
pub fn desktop_floating_size(
    work_area_width: f64,
    work_area_height: f64,
    px_per_dp: f64,
    rows: usize,
    units: f64,
) -> DesktopFloatingSize {
    let keys = desktop_keys(
        DESKTOP_FLOATING_WIDTH_FRACTION * work_area_width,
        work_area_height,
        px_per_dp,
        rows,
        units,
    );
    let handle_height = HANDLE_HEIGHT_DP * px_per_dp;
    let keys_height = keys.keys_height + 2.0 * keys.padding;
    DesktopFloatingSize {
        width: keys.keys_width + 2.0 * keys.padding,
        height: keys_height + handle_height,
        keys_height,
        handle_height,
        keys,
    }
}

// The desktop keyboard's gaps: DESKTOP_GAP_FRACTION of the row pitch both ways, no padding (its window pads the keys).
pub fn desktop_paddings(height_px: f64, rows: usize) -> Paddings {
    let gap = DESKTOP_GAP_FRACTION * height_px / (rows.max(1) as f64);
    Paddings {
        top_padding: 0.0,
        bottom_padding: 0.0,
        vertical_gap: gap,
        horizontal_gap: gap,
    }
}

pub fn snap(length: f64, scale: f64) -> f64 {
    let s = if scale > 0.0 { scale } else { 1.0 };
    round(length * s) / s
}

// The keys' height in dp for a screen of widthDp × heightDp (smallestDp its smaller side).
pub fn keys_height_dp(width_dp: f64, height_dp: f64, smallest_dp: f64) -> f64 {
    let preferred = if smallest_dp >= 600.0 {
        KEYBOARD_HEIGHT_SW600_DP
    } else if width_dp > height_dp {
        KEYBOARD_HEIGHT_LAND_DP
    } else {
        KEYBOARD_HEIGHT_DP
    };
    preferred.min(MAX_HEIGHT_FRACTION * height_dp)
}

/// A screen's metrics as Core/js/density.js measures them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub width_dp: f64,
    pub height_dp: f64,
    pub smallest_dp: f64,
    pub px_per_dp: f64,
    pub scale: f64,
}

// What the keyboard takes from the bottom of a screen in frame mode, in logical pixels snapped to device pixels:
// metrics as Core/js/density.js measures them ({ widthDp, heightDp, smallestDp, pxPerDp, scale }).
pub fn frame_inset_px(metrics: &Metrics) -> f64 {
    let dp = keys_height_dp(metrics.width_dp, metrics.height_dp, metrics.smallest_dp)
        + BOTTOM_PADDING_DP;
    snap(dp * metrics.px_per_dp, metrics.scale)
}

// The paddings and gaps of keys heightPx tall and widthPx wide, in pixels.
pub fn paddings(width_px: f64, height_px: f64) -> Paddings {
    Paddings {
        top_padding: TOP_PADDING_FRACTION * height_px,
        bottom_padding: BOTTOM_PADDING_FRACTION * height_px,
        vertical_gap: VERTICAL_GAP_FRACTION * height_px,
        horizontal_gap: HORIZONTAL_GAP_FRACTION * width_px,
    }
}

/// The floating keyboard's size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatingSize {
    pub width: f64,
    pub height: f64,
    pub keys_height: f64,
    pub handle_height: f64,
}

// The floating keyboard's size within a work area (logical pixels): { width, height, keysHeight, handleHeight }.
pub fn floating_size(work_area_width: f64, work_area_height: f64, px_per_dp: f64) -> FloatingSize {
    let dp = |value: f64| value * px_per_dp;
    let width =
        0.0_f64.max(dp(FLOATING_WIDTH_DP).min(work_area_width - 2.0 * dp(FLOATING_MARGIN_DP)));
    let keys_height =
        0.0_f64.max(dp(KEYBOARD_HEIGHT_DP).min(MAX_HEIGHT_FRACTION * work_area_height));
    let handle_height = dp(HANDLE_HEIGHT_DP);
    FloatingSize {
        width,
        height: keys_height + handle_height,
        keys_height,
        handle_height,
    }
}

#[cfg(test)]
mod tests {
    use super as size;
    use super::Metrics;
    use crate::test_util::assert_close;

    #[test]
    fn mode_by_diagonal() {
        assert_eq!(size::mode(6.5).as_str(), "frame");
        assert_eq!(size::mode(7.0).as_str(), "frame");
        assert_eq!(size::mode(7.1).as_str(), "floating");
        assert_eq!(size::mode(14.0).as_str(), "floating");
    }

    #[test]
    fn keys_height() {
        // A portrait phone, a landscape phone, a tablet; never more than 46 % of the height.
        assert_close(size::keys_height_dp(411.0, 914.0, 411.0), 205.6);
        assert_close(size::keys_height_dp(914.0, 411.0, 411.0), 176.0);
        assert_close(size::keys_height_dp(800.0, 1280.0, 800.0), 302.4);
        assert_close(size::keys_height_dp(800.0, 600.0, 600.0), 0.46 * 600.0);
    }

    #[test]
    fn frame_inset() {
        // A 1080 × 2400 phone at 2.625 device pixels per dp, scale 2.625: 411 × 914 dp logical at 1 px per dp.
        let inset = size::frame_inset_px(&Metrics {
            width_dp: 411.4,
            height_dp: 914.3,
            smallest_dp: 411.4,
            px_per_dp: 1.0,
            scale: 2.625,
        });
        assert_close(inset, crate::js::round((205.6 + 24.0) * 2.625) / 2.625);
    }

    #[test]
    fn paddings() {
        let pads = size::paddings(1000.0, 400.0);
        assert_close(pads.horizontal_gap, 17.39);
        assert!((pads.vertical_gap - 24.508).abs() < 1e-6);
    }

    #[test]
    fn floating_size() {
        let floating = size::floating_size(1900.0, 1000.0, 1.5);
        assert_close(floating.width, 630.0);
        assert_close(floating.keys_height, 205.6 * 1.5);
        assert_close(floating.height, 205.6 * 1.5 + 36.0);
        // Narrow work area: 16 dp margins on both sides.
        assert_close(size::floating_size(500.0, 1000.0, 1.5).width, 500.0 - 48.0);
    }

    // tst_keyboard_desktop.qml test_whichScreensGetIt.
    #[test]
    fn which_screens_get_it() {
        assert_eq!(size::style(9.9).as_str(), "android");
        assert_eq!(size::style(10.0).as_str(), "desktop");
        assert_eq!(size::style(13.3).as_str(), "desktop");
        // An unknown diagonal keeps LatinIME's keyboard.
        assert_eq!(size::style(0.0).as_str(), "android");
        // Docked by default.
        assert_eq!(size::placement(13.0, None).as_str(), "frame");
        assert_eq!(size::placement(13.0, Some("docked")).as_str(), "frame");
        assert_eq!(size::placement(13.0, Some("floating")).as_str(), "floating");
        // LatinIME's keyboard keeps its place.
        assert_eq!(size::placement(6.5, Some("floating")).as_str(), "frame");
        assert_eq!(size::placement(8.0, Some("docked")).as_str(), "floating");
    }

    // `placement` without a preference, for every kind of screen.
    #[test]
    fn placement_without_preference() {
        assert_eq!(size::placement(6.5, None).as_str(), "frame");
        assert_eq!(size::placement(7.0, None).as_str(), "frame");
        assert_eq!(size::placement(8.0, None).as_str(), "floating");
        assert_eq!(size::placement(9.9, None).as_str(), "floating");
        assert_eq!(size::placement(10.0, None).as_str(), "frame");
        // An unknown diagonal: LatinIME's keyboard, floating (mode() needs a known diagonal for the frame).
        assert_eq!(size::placement(0.0, None).as_str(), "floating");
        // Anything but "floating" docks the desktop keyboard.
        assert_eq!(size::placement(13.3, Some("")).as_str(), "frame");
    }

    // tst_keyboard_desktop.qml test_sizes.
    #[test]
    fn sizes() {
        use crate::keyboard::desktop_layout::{ROWS, UNITS};
        // A 13-inch 1366 × 768 screen at 0.75 px per dp: the rows a finger's pitch, the keys no wider than 1.5 of it.
        let keys = size::desktop_keys(1366.0, 768.0, 0.75, ROWS, UNITS);
        assert!((keys.pitch - 45.0).abs() <= 1e-9);
        assert!((keys.unit - 67.5).abs() <= 1e-9);
        assert!((keys.keys_width - 67.5 * 16.25).abs() <= 1e-9);
        assert!((keys.keys_height - 225.0).abs() <= 1e-9);
        assert!(keys.keys_width <= 1366.0 - 2.0 * keys.padding);
        // A short screen: the rows shrink so that the keyboard takes at most 40 % of the height.
        let short = size::desktop_keys(1920.0, 400.0, 1.0, ROWS, UNITS);
        assert!(short.keys_height + 2.0 * short.padding <= 0.4 * 400.0 + 1e-9);
        // Narrow: the width decides the unit.
        let narrow = size::desktop_keys(800.0, 1280.0, 1.0, ROWS, UNITS);
        assert!((narrow.unit - (800.0 - 12.0) / 16.25).abs() <= 1e-9);
        // Docked: the keys, their padding and the gesture band, on device pixels.
        assert_close(
            size::desktop_frame_inset_px(&keys, 7.0, 1.0),
            crate::js::round(225.0 + 2.0 * keys.padding + 7.0),
        );
        // Floating: at most three quarters of the work area's width, with the handle bar under the keys.
        let floating = size::desktop_floating_size(1366.0, 700.0, 0.75, ROWS, UNITS);
        assert!(floating.width <= 0.75 * 1366.0 + 1e-9);
        assert!((floating.height - (floating.keys_height + floating.handle_height)).abs() <= 1e-9);
        let paddings = size::desktop_paddings(225.0, ROWS);
        assert_close(paddings.top_padding, 0.0);
        assert!((paddings.vertical_gap - 4.5).abs() <= 1e-9);
    }
}
