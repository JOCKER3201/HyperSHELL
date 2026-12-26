// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/shadeLayout.js
//   tests/qml/tst_shade_layout.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the shade's mode is `Mode`; `dimensions` returns `Dimensions`; a tile's place is a `Place` (rows, columns and
// spans are `usize`); lists of networks and devices are `Network`s and `Device`s; sorting by name uses
// `js::locale_compare`, which approximates `localeCompare`; `sort_networks` sorts with its own stable insertion sort,
// as its comparator (a tolerance on the signal strength) is not a total order, which `slice::sort_by` may reject.

use std::cmp::Ordering;

use crate::js::{locale_compare, number_to_string, round, string_to_number, trim};

// The shade's layout decisions, from Android 17 SystemUI (AOSP android17-qpr2-release) unless a comment says
// otherwise. Lengths are in logical pixels; pxPerDp converts Android's dp values.

// Which shade a screen gets, decided as SystemUI decides the split shade: config_use_split_notification_shade is true
// from a smallest width of 600 dp in landscape (res/values-sw600dp-land/config.xml, read by ShadeConfigRepository.kt).
// Android's "land" is a screen wider than tall. Android also forces the split shade on every landscape screen with
// force_config_use_split_notification_shade (res/values-land/config.xml), but only behind its lockscreen landscape
// flag, which this shell does not follow: a phone turned sideways keeps the single shade.
pub const SPLIT_SHADE_MIN_SMALLEST_DP: f64 = 600.0;

/// Which shade: quick settings above the notifications, or side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Single,
    Split,
}

// Which shade: "single" (quick settings above the notifications) or "split" (side by side).
pub fn mode(width_dp: f64, height_dp: f64) -> Mode {
    if width_dp > height_dp && width_dp.min(height_dp) >= SPLIT_SHADE_MIN_SMALLEST_DP {
        Mode::Split
    } else {
        Mode::Single
    }
}

// Android's desktop sizing (the desktop_sizing flag in res/values-sw600dp/shade_dimens.xml): smaller tiles, sliders
// and toolbar on a large screen. This shell uses it on large screens laid out for a pointer.
pub fn desktop_sizing(large_screen: bool, touch_first: bool) -> bool {
    large_screen && !touch_first
}

/// The quick settings' sizes in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dimensions {
    pub tile_height: f64,
    pub active_tile_radius: f64,
    pub inactive_tile_radius: f64,
    pub active_icon_radius: f64,
    pub inactive_icon_radius: f64,
    pub icon_size: f64,
    pub large_icon_size: f64,
    pub start_padding: f64,
    pub toggle_target: f64,
    pub slider_icon: f64,
    pub thumb_height: f64,
    pub thumb_width: f64,
    pub track_height: f64,
    pub slider_padding: f64,
    pub toolbar_height: f64,
    pub toolbar_bottom: f64,
    pub toolbar_button: f64,
    pub toolbar_icon: f64,
}

// The quick settings' sizes in dp, normal or with the desktop sizing (res/values/shade_dimens.xml and
// res/values-sw600dp/shade_dimens.xml).
pub fn dimensions(desktop: bool) -> Dimensions {
    if desktop {
        Dimensions {
            tile_height: 56.0,
            active_tile_radius: 18.0,
            inactive_tile_radius: 28.0,
            active_icon_radius: 12.0,
            inactive_icon_radius: 22.0,
            icon_size: 20.0,
            large_icon_size: 24.0,
            start_padding: 6.0,
            toggle_target: 44.0,
            slider_icon: 20.0,
            thumb_height: 40.0,
            thumb_width: 3.0,
            track_height: 32.0,
            slider_padding: 0.0,
            toolbar_height: 36.0,
            toolbar_bottom: 6.0,
            toolbar_button: 36.0,
            toolbar_icon: 20.0,
        }
    } else {
        Dimensions {
            tile_height: 72.0,
            active_tile_radius: 24.0,
            inactive_tile_radius: 50.0,
            active_icon_radius: 16.0,
            inactive_icon_radius: 50.0,
            icon_size: 32.0,
            large_icon_size: 28.0,
            start_padding: 8.0,
            toggle_target: 56.0,
            slider_icon: 28.0,
            thumb_height: 52.0,
            thumb_width: 4.0,
            track_height: 40.0,
            slider_padding: 6.0,
            toolbar_height: 48.0,
            toolbar_bottom: 8.0,
            toolbar_button: 36.0,
            toolbar_icon: 24.0,
        }
    }
}

// The space between the shade's edge and its content, in dp: notification_side_paddings_split and
// notification_side_paddings_single are 16 dp (res/values/dimens.xml), 40 dp for the single shade of a large screen in
// portrait from a smallest width of 720 dp (res/values-sw720dp-port/dimens.xml).
pub fn content_padding_dp(shade_mode: Mode, landscape: bool, smallest_dp: f64) -> f64 {
    if shade_mode == Mode::Single && !landscape && smallest_dp >= 720.0 {
        return 40.0;
    }
    16.0
}

// Columns of the tile grid: in the split shade 4, and 6 from a width of 1200 dp (quick_settings_split_shade_num_columns,
// res/values/config.xml, res/values-w1200dp/config.xml); in the single shade 4 in portrait, 6 on a large screen in
// portrait (values-sw600dp-port) and 8 in landscape (values-land) (res/values*/config.xml, QSColumnsInteractor.kt).
pub fn qs_columns(shade_mode: Mode, landscape: bool, smallest_dp: f64, width_dp: f64) -> usize {
    if shade_mode == Mode::Split {
        return if width_dp >= 1200.0 { 6 } else { 4 };
    }
    if landscape {
        return 8;
    }
    if smallest_dp >= 600.0 { 6 } else { 4 }
}

// Rows of the quick quick settings above the notifications in the single shade: 2 in portrait, 1 in landscape, 2 on a
// large screen in landscape (quick_qs_paginated_grid_num_rows, res/values*/config.xml).
pub fn qqs_rows(landscape: bool, smallest_dp: f64) -> usize {
    if !landscape {
        return 2;
    }
    if smallest_dp >= 600.0 { 2 } else { 1 }
}

// How far a finger pulls the shade from closed to open: as far as its content reaches, the quick settings and the
// notifications together (SystemUI's panel, PanelViewController.getMaxPanelHeight: the shade is all out once the finger
// has pulled it as far as what it holds), a third of the area at least and the whole area at most.
pub fn drag_span(content_height: f64, area_height: f64) -> f64 {
    (area_height / 3.0).max(area_height.min(content_height))
}

// The shade's expansion, from 0 closed to 1 open, for a finger that has pulled `distance` down from the panel.
pub fn expansion_for_drag(distance: f64, span: f64) -> f64 {
    0.0_f64.max(1.0_f64.min(distance / 1.0_f64.max(span)))
}

// The shade's expansion while a finger drags it up: `moved` is how far the finger has gone up (a negative number).
pub fn expansion_for_close(moved: f64, span: f64) -> f64 {
    0.0_f64.max(1.0_f64.min(1.0 + moved / 1.0_f64.max(span)))
}

// The shade's motion, all by its expansion, which follows the finger, as SystemUI's shade comes over the home screen or
// an app (Android 17 SystemUI: ScrimController.java, ShadeInterpolation.kt, the header translation of
// NotificationPanelViewController.java and the appear translation of NotificationStackScrollLayout.java): the shade's
// surface comes in from 30 % to 75 % and is opaque from there on, as all apps' is; the content comes in from 30 % on,
// its header (the toolbar and the first rows of tiles) sliding a little down into place, the rest further, from under
// the header. The same for both shades.

// ShadeInterpolation.interpolateEaseInOut.
// The literal 3.14159 is the one of the QML shell, kept so that the values are the same.
#[allow(clippy::approx_constant)]
pub fn ease_in_out(fraction: f64) -> f64 {
    let mapped = fraction * 1.2 - 0.2;
    if mapped <= 0.0 {
        return 0.0;
    }
    let rest = 1.0 - mapped;
    1.0 - 0.5 * (1.0 - (3.14159 * rest * rest).cos())
}

// MathUtils.constrainedMap: value from [valueMin, valueMax] onto [rangeMin, rangeMax], held at both ends.
pub fn constrained_map(
    range_min: f64,
    range_max: f64,
    value_min: f64,
    value_max: f64,
    value: f64,
) -> f64 {
    let t = 0.0_f64.max(1.0_f64.min((value - value_min) / (value_max - value_min)));
    range_min + (range_max - range_min) * t
}

// The opacity of the shade's surface, from 0 to 1 (ScrimController: the notifications scrim of the unlocked shade, "to
// coincide with the view starting to fade in"): it comes in from 30 % to 75 % of the expansion and is opaque from there
// on, as all apps' surface is.
pub fn surface_alpha(expansion: f64) -> f64 {
    constrained_map(0.0, 1.0, 0.3, 0.75, expansion)
}

// The opacity of the system tray's icons in the panel while the shade comes in: they fade out as it opens and are gone
// the moment it is all the way open (their place is then in the shade's toolbar), and come back the same way.
pub fn tray_alpha(expansion: f64) -> f64 {
    1.0 - constrained_map(0.0, 1.0, 0.0, 1.0, expansion)
}

// The content's opacity (ShadeInterpolation.getContentAlpha).
pub fn content_alpha(expansion: f64) -> f64 {
    ease_in_out(constrained_map(0.0, 1.0, 0.3, 1.0, expansion))
}

// The header's shift: it comes down into place from a little above, 17.5 % of its height (QS_PARALLAX_AMOUNT).
pub const HEADER_PARALLAX: f64 = 0.175;

pub fn header_shift(expansion: f64, header_height: f64) -> f64 {
    -HEADER_PARALLAX * header_height * (1.0 - 0.0_f64.max(1.0_f64.min(expansion)))
}

// The rest of the content (the notifications; in the split shade the quick settings too) comes down into place from
// under the header, from half of the header's height above.
pub const BODY_OFFSET: f64 = 0.5;

pub fn body_shift(expansion: f64, header_height: f64) -> f64 {
    -BODY_OFFSET * header_height * (1.0 - 0.0_f64.max(1.0_f64.min(expansion)))
}

// The time a shade takes to settle from one expansion to another: the transitions' 500 ms (DefaultDuration) for the
// whole way, in proportion for a part of it, at least 150 ms.
pub const TRANSITION_MS: f64 = 500.0;

pub fn settle_duration(from: f64, to: f64) -> f64 {
    150.0_f64.max(round(TRANSITION_MS * (to - from).abs()))
}

/// Where a tile stands in the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub row: usize,
    pub column: usize,
    pub span: usize,
}

// Places tiles in rows, in order: each tile spans `span` columns (a large tile 2, a small one 1, never more than the
// grid has); a tile that does not fit in what is left of a row starts the next one (InfiniteGridLayout.kt).
// Returns [{row, column, span}] in the tiles' order.
pub fn grid_placement(spans: &[usize], columns: usize) -> Vec<Place> {
    let cols = columns.max(1);
    let mut placed = Vec::with_capacity(spans.len());
    let mut row = 0;
    let mut column = 0;
    for wanted in spans {
        let span = (*wanted).min(cols).max(1);
        if column + span > cols {
            row += 1;
            column = 0;
        }
        placed.push(Place { row, column, span });
        column += span;
        if column >= cols {
            row += 1;
            column = 0;
        }
    }
    placed
}

pub fn row_count(placement: &[Place]) -> usize {
    placement
        .iter()
        .fold(0, |rows, tile| rows.max(tile.row + 1))
}

// The tiles that fit in the first `rows` rows: the quick quick settings.
pub fn first_rows(placement: &[Place], rows: usize) -> Vec<usize> {
    placement
        .iter()
        .enumerate()
        .filter(|(_, tile)| tile.row < rows)
        .map(|(index, _)| index)
        .collect()
}

// Whether a shade let go at `expansion` (0 closed, 1 open) while moving at `velocityDp` dp/s (positive downwards)
// settles open. A fling decides by its direction; otherwise a shade being opened stays open past a third, one being
// closed closes below two thirds.
pub const FLING_DP_PER_S: f64 = 500.0;

pub fn settles_open(expansion: f64, velocity_dp: f64, opening: bool) -> bool {
    if velocity_dp >= FLING_DP_PER_S {
        return true;
    }
    if velocity_dp <= -FLING_DP_PER_S {
        return false;
    }
    if opening {
        expansion >= 1.0 / 3.0
    } else {
        expansion >= 2.0 / 3.0
    }
}

/// A Wi-Fi network of the details list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Network {
    pub name: Option<String>,
    pub connected: bool,
    pub known: bool,
    pub signal_strength: Option<f64>,
}

// A stable insertion sort with a JavaScript comparator's contract: the result for a comparator that is not a total
// order is some order, never a panic.
fn insertion_sort<T>(items: &mut [T], mut compare: impl FnMut(&T, &T) -> Ordering) {
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && compare(&items[j - 1], &items[j]) == Ordering::Greater {
            items.swap(j - 1, j);
            j -= 1;
        }
    }
}

// Wi-Fi networks for the details list: the connected one first, then the known ones, then by signal strength and name.
// Networks without a name are left out. Input: [{name, connected, known, signalStrength}].
pub fn sort_networks(networks: &[Network]) -> Vec<Network> {
    let mut sorted: Vec<Network> = networks
        .iter()
        .filter(|network| network.name.as_deref().is_some_and(|name| !name.is_empty()))
        .cloned()
        .collect();
    insertion_sort(&mut sorted, |a, b| {
        if a.connected != b.connected {
            return if a.connected {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        if a.known != b.known {
            return if a.known {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let strength = b.signal_strength.unwrap_or(0.0) - a.signal_strength.unwrap_or(0.0);
        if strength.abs() > 0.001 {
            return if strength > 0.0 {
                Ordering::Greater
            } else {
                Ordering::Less
            };
        }
        locale_compare(
            a.name.as_deref().unwrap_or(""),
            b.name.as_deref().unwrap_or(""),
        )
    });
    sorted
}

// The Material Symbols icon for a Wi-Fi signal strength from 0 to 1.
pub fn wifi_icon(strength: f64) -> &'static str {
    if strength > 0.75 {
        return "signal_wifi_4_bar";
    }
    if strength > 0.5 {
        return "network_wifi_3_bar";
    }
    if strength > 0.25 {
        return "network_wifi_2_bar";
    }
    "network_wifi_1_bar"
}

/// A Bluetooth device of the details list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Device {
    pub name: Option<String>,
    pub connected: bool,
    pub paired: bool,
}

// Bluetooth devices for the details list: connected ones first, then paired ones, then the rest by name. Devices
// without a name are left out. Input: [{name, connected, paired}].
pub fn sort_devices(devices: &[Device]) -> Vec<Device> {
    let mut sorted: Vec<Device> = devices
        .iter()
        .filter(|device| device.name.as_deref().is_some_and(|name| !name.is_empty()))
        .cloned()
        .collect();
    sorted.sort_by(|a, b| {
        if a.connected != b.connected {
            return if a.connected {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        if a.paired != b.paired {
            return if a.paired {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        locale_compare(
            a.name.as_deref().unwrap_or(""),
            b.name.as_deref().unwrap_or(""),
        )
    });
    sorted
}

/// brightnessctl's machine-readable line.
#[derive(Debug, Clone, PartialEq)]
pub struct Brightness {
    pub device: String,
    pub current: f64,
    pub max: f64,
    pub fraction: f64,
}

// brightnessctl's machine-readable line ("device,class,current,percent%,max") as {device, current, max, fraction},
// or null when it is not one.
pub fn parse_brightness(text: &str) -> Option<Brightness> {
    let line = trim(text).split('\n').next().unwrap_or("");
    let fields: Vec<&str> = line.split(',').collect();
    if fields.len() < 5 {
        return None;
    }
    let current = string_to_number(fields[2]);
    let max = string_to_number(fields[4]);
    if max.is_nan() || max <= 0.0 || current.is_nan() || current < 0.0 {
        return None;
    }
    Some(Brightness {
        device: fields[0].to_string(),
        current,
        max,
        fraction: 1.0_f64.min(current / max),
    })
}

// A slider's value for a pointer at x on a track of width, from 0 to 1.
pub fn slider_value(x: f64, width: f64) -> f64 {
    if width.is_nan() || width <= 0.0 {
        return 0.0;
    }
    0.0_f64.max(1.0_f64.min(x / width))
}

// "1:05" or "1:02:03" for a number of seconds.
pub fn format_duration(seconds: f64) -> String {
    // `Math.max(0, Math.floor(seconds || 0))`
    let total = 0.0_f64.max(if seconds.is_nan() { 0.0 } else { seconds }.floor());
    let h = (total / 3600.0).floor();
    let m = (total / 60.0).floor() % 60.0;
    let s = total % 60.0;
    let ss = if s < 10.0 {
        format!("0{}", number_to_string(s))
    } else {
        number_to_string(s)
    };
    if h > 0.0 {
        let mm = if m < 10.0 {
            format!("0{}", number_to_string(m))
        } else {
            number_to_string(m)
        };
        return format!("{}:{mm}:{ss}", number_to_string(h));
    }
    format!("{}:{ss}", number_to_string(m))
}

#[cfg(test)]
mod tests {
    use super as layout;
    use super::{Device, Mode, Network, Place};
    use crate::test_util::{assert_close, assert_fuzzy};

    // The shade's layout: single or split shade, the tile grid, how a pull of the shade moves it.

    // The tray's icons in the panel fade out with the shade and are gone exactly when it is all the way open.
    #[test]
    fn tray_fades_out_as_the_shade_opens() {
        assert_close(layout::tray_alpha(0.0), 1.0);
        assert_close(layout::tray_alpha(0.5), 0.5);
        assert_close(layout::tray_alpha(1.0), 0.0);
        assert!(layout::tray_alpha(0.99) > 0.0);
        assert_close(layout::tray_alpha(-0.2), 1.0);
        assert_close(layout::tray_alpha(1.3), 0.0);
    }

    #[test]
    fn mode_follows_split_shade_resources() {
        // sw600dp-land: a smallest width of 600 dp, wider than tall.
        assert_eq!(layout::mode(1280.0, 800.0), Mode::Split);
        assert_eq!(layout::mode(600.5, 600.0), Mode::Split);
        assert_eq!(layout::mode(2560.0, 1440.0), Mode::Split);
        // A phone, upright or sideways, and a tablet upright, keep the single shade.
        assert_eq!(layout::mode(411.0, 891.0), Mode::Single);
        assert_eq!(layout::mode(891.0, 411.0), Mode::Single);
        assert_eq!(layout::mode(800.0, 1280.0), Mode::Single);
        assert_eq!(layout::mode(1000.0, 599.9), Mode::Single);
        // Square is not landscape.
        assert_eq!(layout::mode(700.0, 700.0), Mode::Single);
    }

    #[test]
    fn desktop_sizing() {
        assert!(layout::desktop_sizing(true, false));
        assert!(!layout::desktop_sizing(true, true));
        assert!(!layout::desktop_sizing(false, false));
        assert_close(layout::dimensions(true).tile_height, 56.0);
        assert_close(layout::dimensions(false).tile_height, 72.0);
    }

    #[test]
    fn content_padding() {
        assert_close(layout::content_padding_dp(Mode::Single, false, 411.0), 16.0);
        assert_close(layout::content_padding_dp(Mode::Single, false, 719.0), 16.0);
        assert_close(layout::content_padding_dp(Mode::Single, false, 720.0), 40.0);
        assert_close(layout::content_padding_dp(Mode::Single, true, 411.0), 16.0);
        assert_close(layout::content_padding_dp(Mode::Split, true, 800.0), 16.0);
    }

    #[test]
    fn columns() {
        assert_eq!(layout::qs_columns(Mode::Split, true, 800.0, 1024.0), 4);
        assert_eq!(layout::qs_columns(Mode::Split, true, 800.0, 1199.0), 4);
        assert_eq!(layout::qs_columns(Mode::Split, true, 800.0, 1280.0), 6);
        assert_eq!(layout::qs_columns(Mode::Single, false, 400.0, 400.0), 4);
        assert_eq!(layout::qs_columns(Mode::Single, false, 700.0, 700.0), 6);
        assert_eq!(layout::qs_columns(Mode::Single, true, 400.0, 891.0), 8);
    }

    #[test]
    fn qqs_rows() {
        assert_eq!(layout::qqs_rows(false, 400.0), 2);
        assert_eq!(layout::qqs_rows(true, 400.0), 1);
        assert_eq!(layout::qqs_rows(true, 700.0), 2);
    }

    // The finger pulls the shade as far as its content reaches, between a third of the area and all of it.
    #[test]
    fn drag_span() {
        assert_close(layout::drag_span(500.0, 900.0), 500.0);
        assert_close(layout::drag_span(100.0, 900.0), 300.0);
        assert_close(layout::drag_span(2000.0, 900.0), 900.0);
    }

    #[test]
    fn expansion_follows_the_finger() {
        assert_close(layout::expansion_for_drag(0.0, 900.0), 0.0);
        assert_close(layout::expansion_for_drag(450.0, 900.0), 0.5);
        assert_close(layout::expansion_for_drag(2000.0, 900.0), 1.0);
        assert_close(layout::expansion_for_drag(-10.0, 900.0), 0.0);
        // A zero span does not divide by zero.
        assert_close(layout::expansion_for_drag(10.0, 0.0), 1.0);
        assert_close(layout::expansion_for_close(0.0, 900.0), 1.0);
        assert_close(layout::expansion_for_close(-225.0, 900.0), 0.75);
        assert_close(layout::expansion_for_close(-2000.0, 900.0), 0.0);
    }

    // SystemUI's interpolations: the shade's surface comes in from 30 % to 75 % and is opaque from there on, the
    // content from 30 % on.
    #[test]
    fn motion_by_the_expansion() {
        assert_close(layout::surface_alpha(0.0), 0.0);
        assert_close(layout::surface_alpha(0.3), 0.0);
        assert_fuzzy(layout::surface_alpha(0.525), 0.5, 1e-9);
        assert_close(layout::surface_alpha(0.75), 1.0);
        assert_close(layout::surface_alpha(1.0), 1.0); // opaque, as all apps' surface
        assert_close(layout::content_alpha(0.3), 0.0);
        assert_close(layout::content_alpha(1.0), 1.0);
        assert!(layout::content_alpha(0.7) > 0.0 && layout::content_alpha(0.7) < 1.0);
        let mut e = 0.0;
        while e < 1.0 {
            assert!(
                layout::surface_alpha(e + 0.05) >= layout::surface_alpha(e),
                "the surface only comes in"
            );
            assert!(
                layout::content_alpha(e + 0.05) >= layout::content_alpha(e),
                "the content only comes in"
            );
            e += 0.05;
        }
    }

    // The header comes down 17.5 % of its height into place, the rest from half of the header's height above.
    #[test]
    fn content_comes_down_into_place() {
        assert_fuzzy(layout::header_shift(0.0, 200.0), -35.0, 1e-9);
        assert_close(layout::header_shift(1.0, 200.0), 0.0);
        assert_fuzzy(layout::header_shift(0.5, 200.0), -17.5, 1e-9);
        assert_close(layout::body_shift(0.0, 200.0), -100.0);
        assert_close(layout::body_shift(1.0, 200.0), 0.0);
        assert_close(layout::body_shift(2.0, 200.0), 0.0); // never below its place
    }

    #[test]
    fn settle_duration() {
        assert_close(layout::settle_duration(0.0, 1.0), 500.0);
        assert_close(layout::settle_duration(1.0, 0.0), 500.0);
        assert_close(layout::settle_duration(0.5, 1.0), 250.0);
        assert_close(layout::settle_duration(0.95, 1.0), 150.0);
        assert_close(layout::settle_duration(1.0, 1.0), 150.0);
    }

    #[test]
    fn grid_wraps_large_tiles() {
        let placed = layout::grid_placement(&[2, 2, 2, 1, 1], 4);
        let cells: Vec<(usize, usize)> =
            placed.iter().map(|tile| (tile.row, tile.column)).collect();
        assert_eq!(cells, [(0, 0), (0, 2), (1, 0), (1, 2), (1, 3)]);
        assert_eq!(layout::row_count(&placed), 2);
        // A large tile does not fit after three small ones.
        let wrapped = layout::grid_placement(&[1, 1, 1, 2], 4);
        assert_eq!(wrapped[3].row, 1);
        assert_eq!(wrapped[3].column, 0);
        assert_eq!(layout::row_count(&wrapped), 2);
    }

    #[test]
    fn grid_clamps_spans() {
        let placed = layout::grid_placement(&[3, 1], 2);
        assert_eq!(placed[0].span, 2);
        assert_eq!(placed[1].row, 1);
        assert_eq!(
            placed[1],
            Place {
                row: 1,
                column: 0,
                span: 1
            }
        );
    }

    #[test]
    fn first_rows() {
        let placed = layout::grid_placement(&[2, 2, 2, 1, 1, 1], 4);
        assert_eq!(layout::first_rows(&placed, 1), [0, 1]);
        assert_eq!(layout::first_rows(&placed, 2).len(), 5);
    }

    #[test]
    fn settles_open() {
        assert!(layout::settles_open(0.1, 800.0, true));
        assert!(!layout::settles_open(0.9, -800.0, false));
        assert!(layout::settles_open(0.4, 0.0, true));
        assert!(!layout::settles_open(0.2, 0.0, true));
        assert!(!layout::settles_open(0.6, 0.0, false));
        assert!(layout::settles_open(0.8, 0.0, false));
    }

    #[test]
    fn sort_networks() {
        let network = |name: &str, connected, known, strength| Network {
            name: Some(name.to_string()),
            connected,
            known,
            signal_strength: Some(strength),
        };
        let sorted = layout::sort_networks(&[
            network("weak", false, false, 0.2),
            network("", false, false, 0.9),
            network("strong", false, false, 0.9),
            network("home", true, true, 0.5),
            network("office", false, true, 0.1),
        ]);
        let names: Vec<&str> = sorted
            .iter()
            .map(|network| network.name.as_deref().unwrap())
            .collect();
        assert_eq!(names, ["home", "office", "strong", "weak"]);
    }

    #[test]
    fn sort_devices() {
        let device = |name: &str, connected, paired| Device {
            name: Some(name.to_string()),
            connected,
            paired,
        };
        let sorted = layout::sort_devices(&[
            device("b", false, false),
            device("a", false, true),
            device("z", true, true),
        ]);
        let names: Vec<&str> = sorted
            .iter()
            .map(|device| device.name.as_deref().unwrap())
            .collect();
        assert_eq!(names, ["z", "a", "b"]);
    }

    #[test]
    fn wifi_icon() {
        assert_eq!(layout::wifi_icon(1.0), "signal_wifi_4_bar");
        assert_eq!(layout::wifi_icon(0.6), "network_wifi_3_bar");
        assert_eq!(layout::wifi_icon(0.3), "network_wifi_2_bar");
        assert_eq!(layout::wifi_icon(0.0), "network_wifi_1_bar");
    }

    #[test]
    fn parse_brightness() {
        let value = layout::parse_brightness("intel_backlight,backlight,1200,50%,2400\n").unwrap();
        assert_eq!(value.device, "intel_backlight");
        assert_close(value.fraction, 0.5);
        assert_eq!(layout::parse_brightness(""), None);
        assert_eq!(layout::parse_brightness("a,b,c"), None);
        assert_eq!(layout::parse_brightness("x,backlight,5,0%,0"), None);
    }

    #[test]
    fn slider_value() {
        assert_close(layout::slider_value(-5.0, 100.0), 0.0);
        assert_close(layout::slider_value(25.0, 100.0), 0.25);
        assert_close(layout::slider_value(150.0, 100.0), 1.0);
        assert_close(layout::slider_value(10.0, 0.0), 0.0);
    }

    #[test]
    fn format_duration() {
        assert_eq!(layout::format_duration(65.0), "1:05");
        assert_eq!(layout::format_duration(3723.0), "1:02:03");
        assert_eq!(layout::format_duration(-3.0), "0:00");
    }
}
