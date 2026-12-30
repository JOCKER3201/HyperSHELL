// Ported from hyper-shell (Apache-2.0):
//   Core/js/profile.js
//   tests/qml/tst_profile.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the dock's edge is `Edge` (`previous` is an `Option`, the JS empty string being `None`), the size classes are
// `SizeClass`, the optional `keyboardInset` is an `Option<f64>`, the bands are `Bands` and the results are structs.

use super::density::Metrics;
use crate::geometry::Rect;
use crate::js::round;

// The layout decisions for one screen, from its measures (density.js) and the input devices present. The breakpoints
// and sizes are Android's (AOSP android17-qpr2-release) unless a comment says otherwise.

// Material 3 window size classes, as Android's SystemUI uses them (frameworks/base, SystemUI compose
// BouncerOverlayLayout.kt): width compact < 600 dp <= medium < 840 <= expanded < 1200 <= large < 1600 <= extra-large;
// height compact < 480 <= medium < 900 <= expanded < 1200 <= large < 1600 <= extra-large.
pub const WIDTH_BREAKPOINTS: [f64; 4] = [600.0, 840.0, 1200.0, 1600.0];
pub const HEIGHT_BREAKPOINTS: [f64; 4] = [480.0, 900.0, 1200.0, 1600.0];

/// A Material 3 window size class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeClass {
    Compact,
    Medium,
    Expanded,
    Large,
    ExtraLarge,
}

pub const SIZE_CLASSES: [SizeClass; 5] = [
    SizeClass::Compact,
    SizeClass::Medium,
    SizeClass::Expanded,
    SizeClass::Large,
    SizeClass::ExtraLarge,
];

impl SizeClass {
    /// The name the QML and the settings use: "compact", "medium", "expanded", "large", "extraLarge".
    pub fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Medium => "medium",
            Self::Expanded => "expanded",
            Self::Large => "large",
            Self::ExtraLarge => "extraLarge",
        }
    }
}

// A large screen has a smaller side of at least 600 dp (WindowManager.LARGE_SCREEN_SMALLEST_SCREEN_WIDTH_DP).
pub const LARGE_SCREEN_DP: f64 = 600.0;

// The status bar: 24 dp (frameworks/base core/res, status_bar_height_default).
pub const PANEL_HEIGHT_DP: f64 = 24.0;

// The gesture navigation bar: 24 dp (frameworks/base packages/overlays/NavigationBarModeGesturalOverlay,
// navigation_bar_height). On a screen with no frame the gesture handle has a band this tall at the bottom to itself
// (bottomBand), as Android's windows end above the gesture navigation bar, the handle in its middle.
pub const NAVIGATION_BAR_DP: f64 = 24.0;

/// The dock's sizes in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockSize {
    pub thickness: f64,
    pub icon: f64,
    pub spacing: f64,
}

// The dock. With a pointer, Android's persistent taskbar: 56 dp across, 44 dp icons, 12 dp apart (Launcher3
// taskbar dimens). For fingers this shell takes more room: on large screens towards the transient taskbar's 57 dp
// icons, on phones somewhat less.
pub const DOCK_POINTER: DockSize = DockSize {
    thickness: 56.0,
    icon: 44.0,
    spacing: 12.0,
};
pub const DOCK_TOUCH_LARGE: DockSize = DockSize {
    thickness: 68.0,
    icon: 52.0,
    spacing: 14.0,
};
pub const DOCK_TOUCH_PHONE: DockSize = DockSize {
    thickness: 64.0,
    icon: 48.0,
    spacing: 12.0,
};

/// The dock strip's thickness across its edge: the dock's own (`base`, a [`DockSize`]'s thickness) plus the frame's band
/// on that edge. The icons stand in the middle of the strip together with that band, so that the space between them
/// and the windows equals the space between them and the screen's edge, the band included
/// ([`dock_icon_offset`]). The work area and the dock's strip are computed from this thickness, so the windows keep
/// out of all of it.
pub fn dock_strip_thickness(base: f64, frame_band: f64) -> f64 {
    base + frame_band.max(0.0)
}

/// The clear space beside the icons on the strip's screen-edge side (and, beyond the `lead`, on its window side): half
/// of what the strip leaves after the icon and the `lead`.
pub fn dock_icon_margin(thickness: f64, icon: f64, lead: f64) -> f64 {
    ((thickness - lead - icon) / 2.0).max(0.0)
}

/// How far the icons stand from the strip's window-side edge: the `lead` plus the margin. At rest the `lead` is the
/// frame's band on the dock's edge, so the space between the icons and the windows is `margin + band`, exactly the space
/// between them and the screen's edge (the margin in the strip, then the band). While all apps carries the dock across
/// the work area the `lead` shrinks to 0: the icons are then centred in the strip, with no frame band beside it.
pub fn dock_icon_offset(thickness: f64, icon: f64, lead: f64) -> f64 {
    lead + dock_icon_margin(thickness, icon, lead)
}

// The frame (from DankMaterialShell's, with a thickness of its own): none up to a 7-inch diagonal, where only the
// rounded corners remain (and the gesture handle's band at the bottom while the handle shows: bottomBand), then thicker
// with every inch, each inch adding less than the one before (about 1.6 mm at 14 inches, 2.9 mm at 24, 4.8 mm at 55).
// The on-screen keyboard's frame mode (Modules/Keyboard/keyboardSize.js mode) takes the same threshold: up to 7 inches
// the keyboard is part of the frame's bottom band, larger screens get a floating keyboard.
pub const FRAME_FROM_DIAGONAL: f64 = 7.0;
pub const FRAME_GROWTH_MM: f64 = 2.35;
// The cutout's corners follow the windows' rounding in HyperWM (Core/HyprlandDecoration.qml, cutoutCornerRadius).
// Without it they keep DankMaterialShell's proportion of rounding to thickness (23 to 16), never less round than the
// smallest radius, about that of a phone's screen corners.
pub const CORNER_RATIO: f64 = 23.0 / 16.0;
pub const MIN_CORNER_MM: f64 = 3.0;

// Close to square, the dock stays on the edge it was on instead of switching sides back and forth.
pub const SQUARE_TOLERANCE: f64 = 0.05;

/// The edge the dock takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Right,
    Bottom,
}

/// The frame's own thickness on each edge (the dock's comes on top).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bands {
    pub top: f64,
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
}

pub fn size_class(dp: f64, breakpoints: &[f64]) -> SizeClass {
    let mut i = 0;
    while i < breakpoints.len() && dp >= breakpoints[i] {
        i += 1;
    }
    SIZE_CLASSES[i]
}

// A phone-sized screen, of FRAME_FROM_DIAGONAL inches and less: one window at a time there, as on a phone
// (Modules/Frame/SmallScreenLayout.qml). An unknown diagonal (0) is none.
pub fn phone_sized(diagonal: f64) -> bool {
    diagonal > 0.0 && diagonal <= FRAME_FROM_DIAGONAL
}

pub fn frame_thickness_mm(diagonal: f64) -> f64 {
    if diagonal <= FRAME_FROM_DIAGONAL {
        0.0
    } else {
        FRAME_GROWTH_MM * (diagonal / FRAME_FROM_DIAGONAL).ln()
    }
}

pub fn corner_radius_mm(diagonal: f64) -> f64 {
    MIN_CORNER_MM.max(frame_thickness_mm(diagonal) * CORNER_RATIO)
}

// The radius of the cutout's corners, in logical pixels. decorationRadius: concentric with the windows' outer corners in
// HyperWM, so that the frame is as far from a window at the corners as along the sides: rounding + gaps_out +
// border_size (core/window_decoration.rs cutout_radius explains why the border adds to the gap's distance, and is
// the one place the rule is stated; this screen's gaps count), -1
// while unknown; ownRadius: the frame's own rounding (cornerRadiusMm). HyperWM's rounding is the one radius of the
// shell (core/rounding.rs), so with the decoration known the corners are exactly concentric with the windows', also
// where they are square (a rounding of 0), and the frame never covers a window's corner. Outside HyperWM the frame's
// own rounding.
pub fn cutout_corner_radius(decoration_radius: f64, own_radius: f64, scale: f64) -> f64 {
    if decoration_radius < 0.0 {
        return own_radius;
    }
    snap(decoration_radius, scale)
}

// The frame's bottom band, in logical pixels: the frame's own thickness there. A screen with no frame at all gives the
// gesture handle a band of its own while the handle shows (touch first: Modules/Navigation/NavigationWindow.qml), the
// gesture navigation bar's height (navigationBar), so that the handle has its place below the windows instead of over
// them.
pub fn bottom_band(frame_thickness: f64, handle_shown: bool, navigation_bar: f64) -> f64 {
    if frame_thickness > 0.0 || !handle_shown {
        frame_thickness
    } else {
        navigation_bar
    }
}

// The built-in panel of a laptop, a tablet or a phone, by its connector's name (eDP, LVDS or DSI): the screen whose
// backlight brightnessctl sets and where a built-in touchscreen lands.
pub fn is_built_in_panel(output: &str) -> bool {
    ["eDP", "LVDS", "DSI"]
        .iter()
        .any(|prefix| output.starts_with(prefix))
}

// The edge the dock takes: the right one on a landscape screen, the bottom one on a portrait one.
pub fn dock_edge(width: f64, height: f64, previous: Option<Edge>) -> Edge {
    let aspect = width / height;
    if let Some(previous) = previous
        && aspect.ln().abs() < (1.0 + SQUARE_TOLERANCE).ln()
    {
        return previous;
    }
    if aspect >= 1.0 {
        Edge::Right
    } else {
        Edge::Bottom
    }
}

// The dock is part of the frame's band on its edge: the band there is thicker by the dock's thickness along the whole
// edge, as Android's taskbar spans the whole width of the screen it stands on. bands: { top, left, right, bottom },
// the frame's own thickness on each edge (the dock's comes on top).
//
// keyboardInset: the logical pixels the on-screen keyboard takes from the bottom of the screen in its frame mode
// (Core/KeyboardState.qml), 0 while it takes none. As Android's windows resize to the IME's insets
// (WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE), the work area ends above it; a dock at the bottom gives way
// while it shows, as Launcher3's taskbar stashes while the IME shows (TaskbarStashController.FLAG_STASHED_IME),
// and a dock on the right stays, its icons centred on the shorter work area.
pub fn dock_gives_way(edge: Edge, keyboard_inset: Option<f64>) -> bool {
    edge == Edge::Bottom && keyboard_inset.unwrap_or(0.0) > 0.0
}

// What the bottom band and the keyboard take from the bottom of the screen together. The keyboard lies over the band:
// the gesture area under its keys is where the band's gesture handle is, as Android draws the gesture navigation bar
// below the input method's keys within the IME's own inset (config_imeDrawsImeNavBar). So the higher of the two counts.
pub fn bottom_inset(bands: &Bands, keyboard_inset: Option<f64>) -> f64 {
    bands.bottom.max(0.0_f64.max(keyboard_inset.unwrap_or(0.0)))
}

// The area left for windows and overlays, which is exactly the frame's rounded cutout.
pub fn work_area(
    width: f64,
    height: f64,
    bands: &Bands,
    edge: Edge,
    dock_thickness: f64,
    keyboard_inset: Option<f64>,
) -> Rect {
    let inset = 0.0_f64.max(keyboard_inset.unwrap_or(0.0));
    let right = bands.right
        + if edge == Edge::Right {
            dock_thickness
        } else {
            0.0
        };
    let bottom = bottom_inset(bands, Some(inset))
        + if edge == Edge::Bottom && !dock_gives_way(edge, Some(inset)) {
            dock_thickness
        } else {
            0.0
        };
    Rect {
        x: bands.left,
        y: bands.top,
        width: 0.0_f64.max(width - bands.left - right),
        height: 0.0_f64.max(height - bands.top - bottom),
    }
}

// The dock's strip: the part of the band between the window area and the frame's own band, the whole length of the
// screen's edge (corners included, where it meets the other bands). While the dock gives way to the keyboard, the strip
// is just below the screen, where the dock goes and comes back from; it is never moved up above the keyboard, which
// spans the whole width.
pub fn dock_strip(
    width: f64,
    height: f64,
    bands: &Bands,
    edge: Edge,
    dock_thickness: f64,
    keyboard_inset: Option<f64>,
) -> Rect {
    if edge == Edge::Right {
        return Rect {
            x: width - bands.right - dock_thickness,
            y: 0.0,
            width: dock_thickness,
            height,
        };
    }
    if dock_gives_way(edge, keyboard_inset) {
        return Rect {
            x: 0.0,
            y: height,
            width,
            height: dock_thickness,
        };
    }
    Rect {
        x: 0.0,
        y: height - bands.bottom - dock_thickness,
        width,
        height: dock_thickness,
    }
}

// The rect the on-screen keyboard takes in its frame mode: the bottom of the screen, the whole width, over the bottom
// band (bottomInset).
// PORT: profile.js keeps the bands parameter, which it no longer reads; so does the port (`_bands`).
pub fn keyboard_band(width: f64, height: f64, _bands: &Bands, keyboard_inset: Option<f64>) -> Rect {
    let inset = 0.0_f64.max(keyboard_inset.unwrap_or(0.0));
    Rect {
        x: 0.0,
        y: height - inset,
        width,
        height: inset,
    }
}

// The cutout's corners are as round as the frame asks, never more than half of the cutout's smaller side.
pub fn cutout_radius(frame_radius: f64, area: &Rect) -> f64 {
    0.0_f64.max(frame_radius.min((area.width.min(area.height) / 2.0).floor()))
}

/// The rects of all apps coming in: where the dock, the windows' cutout and all apps' cutout are, and `travel`, the way
/// the dock goes from closed to open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawerGeometry {
    pub dock: Rect,
    pub windows: Rect,
    pub drawer: Rect,
    pub travel: f64,
}

// All apps comes in led by the dock (Modules/AppDrawer). As it opens, by progress from 0 (closed) to 1 (open), the dock
// moves from its edge across the work area to the opposite side, and all apps comes in right behind it, between the
// dock and the dock's own edge. Fully open, the dock stands just inside the opposite band (the left one in landscape,
// under the panel in portrait) and all apps fills everything from the dock to the dock's edge: the work area and the
// dock's strip, less the dock. On either side of the dock the frame has a cutout: the windows' (the work area, shrinking
// towards the opposite side) and all apps' (growing from the dock's edge); windows are never resized, the dock and all
// apps cover them. At progress 0 the windows' cutout is the work area and the dock is on its strip, as without all
// apps. The dock's place is rounded to whole device pixels (scale per logical pixel), so that it stays sharp.
// With the keyboard in the frame (keyboardInset), both cutouts end above it; a dock at the bottom that gives way comes
// from below the screen, and travel stays the way it goes without the keyboard, so that a finger moves all apps as far
// as ever.
// Returns { dock, windows, drawer } (rects; a cutout with nothing to show has no width or no height) and travel, the
// way the dock goes from closed to open.
#[allow(clippy::too_many_arguments)]
pub fn drawer_geometry(
    width: f64,
    height: f64,
    bands: &Bands,
    edge: Edge,
    dock_thickness: f64,
    progress: f64,
    scale: f64,
    keyboard_inset: Option<f64>,
) -> DrawerGeometry {
    let p = 0.0_f64.max(1.0_f64.min(progress));
    // `scale || 1`
    let scale = if scale == 0.0 || scale.is_nan() {
        1.0
    } else {
        scale
    };
    let area = work_area(width, height, bands, edge, dock_thickness, keyboard_inset);
    let strip = dock_strip(width, height, bands, edge, dock_thickness, keyboard_inset);
    let area_bottom = area.y + area.height;
    if edge == Edge::Right {
        let travel = 0.0_f64.max(strip.x - bands.left);
        let x = snap(strip.x - travel * p, scale);
        let drawer_x = x + dock_thickness;
        return DrawerGeometry {
            dock: Rect {
                x,
                y: 0.0,
                width: dock_thickness,
                height,
            },
            windows: Rect {
                x: area.x,
                y: area.y,
                width: 0.0_f64.max(x - area.x),
                height: area.height,
            },
            drawer: Rect {
                x: drawer_x,
                y: area.y,
                width: 0.0_f64.max(width - bands.right - drawer_x),
                height: area.height,
            },
            travel,
        };
    }
    let travel = 0.0_f64
        .max(dock_strip(width, height, bands, edge, dock_thickness, Some(0.0)).y - bands.top);
    let y = snap(strip.y - (strip.y - bands.top) * p, scale);
    let drawer_y = y + dock_thickness;
    // All apps reaches the dock's edge, the keyboard's top while it shows.
    let drawer_bottom = height - bottom_inset(bands, keyboard_inset);
    DrawerGeometry {
        dock: Rect {
            x: 0.0,
            y,
            width,
            height: dock_thickness,
        },
        windows: Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 0.0_f64.max(y.min(area_bottom) - area.y),
        },
        drawer: Rect {
            x: area.x,
            y: drawer_y,
            width: area.width,
            height: 0.0_f64.max(drawer_bottom - drawer_y),
        },
        travel,
    }
}

// The whole pixels inside a rect, its edges rounded inwards: where a cutout meets the band, the pixels it covers only in
// part are the band's (they take its input).
pub fn pixels_inside(rect: &Rect) -> Rect {
    let x = rect.x.ceil();
    let y = rect.y.ceil();
    Rect {
        x,
        y,
        width: 0.0_f64.max((rect.x + rect.width).floor() - x),
        height: 0.0_f64.max((rect.y + rect.height).floor() - y),
    }
}

/// The input devices present.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Inputs {
    pub touch: bool,
    pub pointer: bool,
    pub keyboard: bool,
    pub tablet_mode: bool,
}

// Touch first, as on a phone or a tablet: a touchscreen, and no mouse with a keyboard, or the convertible folded into a
// tablet. Android goes to its desktop when a touchpad and a full keyboard are attached (WMShell
// DesktopDisplayModeController); without a touchscreen there is nothing else.
pub fn touch_first(inputs: &Inputs) -> bool {
    if !inputs.touch {
        return false;
    }
    inputs.tablet_mode || !(inputs.pointer && inputs.keyboard)
}

// Rounds a length to whole device pixels so that edges stay sharp.
pub fn snap(length: f64, scale: f64) -> f64 {
    round(length * scale) / scale
}

/// The layout decisions for one screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    pub width_class: SizeClass,
    pub height_class: SizeClass,
    pub large_screen: bool,
    pub touch_first: bool,
    pub panel_height: f64,
    /// `navigationBarHeight`: the gesture navigation bar's height (NAVIGATION_BAR_DP).
    pub navigation_bar_height: f64,
    pub dock_thickness: f64,
    pub dock_icon_size: f64,
    pub dock_spacing: f64,
    pub frame_thickness: f64,
    pub frame_radius: f64,
}

// metrics: from density::measure(); inputs: { touch, pointer, keyboard, tabletMode }.
pub fn profile(metrics: &Metrics, inputs: &Inputs) -> Profile {
    let large = metrics.smallest_dp >= LARGE_SCREEN_DP;
    let touch = touch_first(inputs);
    let dock = if !touch {
        DOCK_POINTER
    } else if large {
        DOCK_TOUCH_LARGE
    } else {
        DOCK_TOUCH_PHONE
    };
    let dp = |value: f64| snap(value * metrics.px_per_dp, metrics.scale);
    let mm = |value: f64| snap(value * metrics.px_per_mm, metrics.scale);
    Profile {
        width_class: size_class(metrics.width_dp, &WIDTH_BREAKPOINTS),
        height_class: size_class(metrics.height_dp, &HEIGHT_BREAKPOINTS),
        large_screen: large,
        touch_first: touch,
        panel_height: dp(PANEL_HEIGHT_DP),
        navigation_bar_height: dp(NAVIGATION_BAR_DP),
        dock_thickness: dp(dock.thickness),
        dock_icon_size: dp(dock.icon),
        dock_spacing: dp(dock.spacing),
        frame_thickness: mm(frame_thickness_mm(metrics.diagonal)),
        frame_radius: mm(corner_radius_mm(metrics.diagonal)),
    }
}

#[cfg(test)]
mod tests {
    use super as profile;
    use super::{Bands, Edge, Inputs, SizeClass};
    use crate::core::density::{self, Input, Metrics};
    use crate::geometry::Rect;
    use crate::test_util::{assert_close, assert_fuzzy};

    // The layout decisions: size classes, the frame by diagonal, the dock's edge and strip, the window area, touch first
    // or not.

    fn measure(width: f64, height: f64, diagonal: f64, scale: f64) -> Metrics {
        density::measure(&Input {
            mode_width: Some(width),
            mode_height: Some(height),
            logical_width: width / scale,
            logical_height: height / scale,
            scale: Some(scale),
            diagonal: Some(diagonal),
            ..Input::default()
        })
    }

    const DESK: Inputs = Inputs {
        touch: false,
        pointer: true,
        keyboard: true,
        tablet_mode: false,
    };
    const TABLET: Inputs = Inputs {
        touch: true,
        pointer: false,
        keyboard: false,
        tablet_mode: false,
    };

    // A 14-inch laptop's frame: 20 px bands, the panel's 30 px on top.
    const BANDS: Bands = Bands {
        top: 30.0,
        left: 20.0,
        right: 20.0,
        bottom: 20.0,
    };

    // The on-screen keyboard in the frame (Core/KeyboardState.qml): a phone of 1080x2400 at 2.625 is 411x914 logical
    // px.
    const PHONE_BANDS: Bands = Bands {
        top: 24.0,
        left: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    fn rect(r: &Rect) -> [f64; 4] {
        [r.x, r.y, r.width, r.height]
    }

    fn assert_rect(actual: &Rect, expected: [f64; 4]) {
        let actual = rect(actual);
        for (a, e) in actual.iter().zip(expected) {
            assert_close(*a, e);
        }
    }

    fn assert_same_rect(actual: &Rect, expected: &Rect) {
        assert_rect(actual, rect(expected));
    }

    fn area_of(width: f64, height: f64) -> Rect {
        Rect::new(0.0, 0.0, width, height)
    }

    #[test]
    fn size_classes() {
        let w = &profile::WIDTH_BREAKPOINTS;
        let h = &profile::HEIGHT_BREAKPOINTS;
        assert_eq!(profile::size_class(599.0, w), SizeClass::Compact);
        assert_eq!(profile::size_class(600.0, w), SizeClass::Medium);
        assert_eq!(profile::size_class(840.0, w), SizeClass::Expanded);
        assert_eq!(profile::size_class(1200.0, w), SizeClass::Large);
        assert_eq!(profile::size_class(1600.0, w), SizeClass::ExtraLarge);
        assert_eq!(profile::size_class(479.0, h), SizeClass::Compact);
        assert_eq!(profile::size_class(900.0, h), SizeClass::Expanded);
        assert_eq!(SizeClass::ExtraLarge.name(), "extraLarge");
    }

    // Phone-sized up to 7 inches, where the frame is gone too; an unknown diagonal is not.
    #[test]
    fn phone_sized() {
        assert!(profile::phone_sized(5.5));
        assert!(profile::phone_sized(7.0));
        assert!(!profile::phone_sized(7.1));
        assert!(!profile::phone_sized(13.3));
        assert!(!profile::phone_sized(0.0));
    }

    #[test]
    fn no_frame_up_to7_inches() {
        assert_close(profile::frame_thickness_mm(4.0), 0.0);
        assert_close(profile::frame_thickness_mm(7.0), 0.0);
        assert!(profile::frame_thickness_mm(7.5) > 0.0);
        assert!(
            profile::corner_radius_mm(6.1) >= profile::MIN_CORNER_MM,
            "the corners stay rounded"
        );
    }

    // A screen with no frame gives the gesture handle a band of its own at the bottom while the handle shows, as tall as
    // Android's gesture navigation bar; with a frame the handle sits in the frame's band.
    #[test]
    fn no_frame_keeps_a_band_for_the_handle() {
        assert_close(profile::NAVIGATION_BAR_DP, 24.0);
        // no frame, the handle shows
        assert_close(profile::bottom_band(0.0, true, 63.0), 63.0);
        // no frame and no handle: no band
        assert_close(profile::bottom_band(0.0, false, 63.0), 0.0);
        // the frame's band holds the handle
        assert_close(profile::bottom_band(9.0, true, 63.0), 9.0);
        assert_close(profile::bottom_band(9.0, false, 63.0), 9.0);
    }

    // The corners follow the windows' rounding concentrically (no gap on a phone: rounding + border), square windows
    // included; outside HyperWM the frame has its own rounding.
    #[test]
    fn cutout_corners_follow_the_windows() {
        // rounding 10, border 2, gaps 10
        assert_close(profile::cutout_corner_radius(22.0, 14.0, 1.0), 22.0);
        // a phone: no gaps, concentric with the rounded windows
        assert_close(profile::cutout_corner_radius(12.0, 19.0, 1.0), 12.0);
        // square windows, no gaps: the border only
        assert_close(profile::cutout_corner_radius(2.0, 19.0, 1.0), 2.0);
        // square windows with gaps
        assert_close(profile::cutout_corner_radius(21.0, 14.0, 1.0), 21.0);
        // outside HyperWM
        assert_close(profile::cutout_corner_radius(-1.0, 19.0, 1.0), 19.0);
        // on whole device pixels
        assert_close(profile::cutout_corner_radius(12.3, 19.0, 2.0), 12.5);
    }

    #[test]
    fn frame_grows_more_slowly_with_every_inch() {
        let mut last = profile::frame_thickness_mm(8.0);
        let mut last_step = f64::INFINITY;
        let mut d = 12.0;
        while d <= 100.0 {
            let t = profile::frame_thickness_mm(d);
            assert!(t > last, "{d} inches: thicker");
            assert!(
                t - last < last_step,
                "{d} inches: each step smaller than the one before"
            );
            last_step = t - last;
            last = t;
            d += 4.0;
        }
        // On a 14-inch laptop about 1.6 mm, on 24 inches about 2.9 mm, on 55 inches under 5 mm.
        assert!((profile::frame_thickness_mm(14.0) - 1.63).abs() < 0.05);
        assert!((profile::frame_thickness_mm(24.0) - 2.90).abs() < 0.05);
        assert!(profile::frame_thickness_mm(55.0) < 5.0);
    }

    #[test]
    fn dock_goes_right_in_landscape_and_down_in_portrait() {
        assert_eq!(profile::dock_edge(1920.0, 1080.0, None), Edge::Right);
        assert_eq!(profile::dock_edge(1080.0, 1920.0, None), Edge::Bottom);
        assert_eq!(
            profile::dock_edge(1920.0, 1080.0, Some(Edge::Bottom)),
            Edge::Right
        );
    }

    #[test]
    fn nearly_square_keeps_the_dock_where_it_was() {
        assert_eq!(
            profile::dock_edge(1024.0, 1000.0, Some(Edge::Bottom)),
            Edge::Bottom
        );
        assert_eq!(
            profile::dock_edge(1000.0, 1024.0, Some(Edge::Right)),
            Edge::Right
        );
        assert_eq!(profile::dock_edge(1000.0, 1000.0, None), Edge::Right);
    }

    #[test]
    fn dock_strip_spans_the_whole_edge() {
        let right = profile::dock_strip(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, None);
        assert_close(right.x, 1920.0 - 20.0 - 70.0); // the strip stands inside the frame's own band
        assert_close(right.y, 0.0);
        assert_close(right.width, 70.0);
        assert_close(right.height, 1080.0); // the full height of the edge
        let bottom = profile::dock_strip(1080.0, 1920.0, &BANDS, Edge::Bottom, 70.0, None);
        assert_close(bottom.x, 0.0);
        assert_close(bottom.y, 1920.0 - 20.0 - 70.0);
        assert_close(bottom.width, 1080.0); // the full width of the edge
        assert_close(bottom.height, 70.0);
    }

    #[test]
    fn the_cutout_is_the_work_area_and_the_dock_is_part_of_the_band() {
        let right = profile::work_area(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, None);
        assert_close(right.x, 20.0);
        assert_close(right.y, 30.0);
        assert_close(right.width, 1920.0 - 20.0 - 20.0 - 70.0);
        assert_close(right.height, 1080.0 - 30.0 - 20.0);
        // The window area ends where the dock's strip begins, with nothing in between.
        assert_close(
            right.x + right.width,
            profile::dock_strip(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, None).x,
        );
        let bottom = profile::work_area(1080.0, 1920.0, &BANDS, Edge::Bottom, 70.0, None);
        assert_close(bottom.width, 1080.0 - 20.0 - 20.0);
        assert_close(bottom.height, 1920.0 - 30.0 - 20.0 - 70.0);
        assert_close(
            bottom.y + bottom.height,
            profile::dock_strip(1080.0, 1920.0, &BANDS, Edge::Bottom, 70.0, None).y,
        );
    }

    #[test]
    fn no_frame_leaves_the_dock_alone() {
        // On a phone the frame has no thickness of its own: the dock is the only band besides the panel's.
        let area = profile::work_area(1080.0, 2400.0, &PHONE_BANDS, Edge::Bottom, 64.0, None);
        assert_close(area.x, 0.0);
        assert_close(area.width, 1080.0);
        assert_close(area.y, 24.0);
        assert_close(area.height, 2400.0 - 24.0 - 64.0);
    }

    #[test]
    fn work_area_never_goes_negative() {
        let area = profile::work_area(50.0, 40.0, &BANDS, Edge::Right, 70.0, None);
        assert_close(area.width, 0.0);
        assert!(area.height >= 0.0);
    }

    #[test]
    fn cutout_corners_are_round_on_all_sides() {
        let area = profile::work_area(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, None);
        assert_close(profile::cutout_radius(23.0, &area), 23.0);
        assert_close(
            profile::cutout_radius(23.0, &area_of(30.0, 500.0)),
            15.0, // never more than half of the smaller side
        );
        assert_close(profile::cutout_radius(23.0, &area_of(0.0, 0.0)), 0.0);
    }

    // Closed, all apps changes nothing: the dock on its strip, the windows' cutout the work area, no cutout of its own.
    #[test]
    fn drawer_closed_is_the_frame_as_it_was() {
        for edge in [Edge::Right, Edge::Bottom] {
            let (w, h) = if edge == Edge::Right {
                (1920.0, 1080.0)
            } else {
                (1080.0, 1920.0)
            };
            let g = profile::drawer_geometry(w, h, &BANDS, edge, 70.0, 0.0, 1.0, None);
            assert_same_rect(
                &g.dock,
                &profile::dock_strip(w, h, &BANDS, edge, 70.0, None),
            );
            assert_same_rect(
                &g.windows,
                &profile::work_area(w, h, &BANDS, edge, 70.0, None),
            );
            assert!(
                g.drawer.width == 0.0 || g.drawer.height == 0.0,
                "{edge:?}: no cutout for all apps"
            );
        }
    }

    // Open in landscape: the dock just inside the left band, all apps from it to the dock's edge, as large as the work
    // area; the windows' cutout is gone.
    #[test]
    fn drawer_open_in_landscape() {
        let g = profile::drawer_geometry(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, 1.0, 1.0, None);
        assert_rect(&g.dock, [20.0, 0.0, 70.0, 1080.0]);
        assert_close(g.windows.width, 0.0);
        assert_rect(
            &g.drawer,
            [90.0, 30.0, 1920.0 - 20.0 - 90.0, 1080.0 - 30.0 - 20.0],
        );
        let area = profile::work_area(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, None);
        assert_close(g.drawer.width, area.width);
        assert_close(g.drawer.height, area.height);
        assert_close(g.travel, area.width); // the dock crosses the work area
    }

    // Open in portrait: the dock just under the panel, all apps from it to the bottom band.
    #[test]
    fn drawer_open_in_portrait() {
        let g =
            profile::drawer_geometry(1080.0, 1920.0, &BANDS, Edge::Bottom, 70.0, 1.0, 1.0, None);
        assert_rect(&g.dock, [0.0, 30.0, 1080.0, 70.0]);
        assert_close(g.windows.height, 0.0);
        assert_rect(
            &g.drawer,
            [20.0, 100.0, 1080.0 - 40.0, 1920.0 - 20.0 - 100.0],
        );
        assert_close(
            g.travel,
            profile::work_area(1080.0, 1920.0, &BANDS, Edge::Bottom, 70.0, None).height,
        );
    }

    // Halfway, the two cutouts lie on either side of the dock, with the dock's bar between them; the windows keep their
    // place.
    #[test]
    fn drawer_halfway() {
        let g = profile::drawer_geometry(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, 0.5, 1.0, None);
        let area = profile::work_area(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, None);
        assert_close(g.dock.x, crate::js::round(1830.0 - area.width / 2.0));
        assert_close(g.windows.x, area.x);
        assert_close(g.windows.x + g.windows.width, g.dock.x);
        assert_close(g.drawer.x, g.dock.x + 70.0);
        assert_close(g.drawer.x + g.drawer.width, 1920.0 - 20.0); // all apps reaches the dock's edge
        assert_close(g.windows.y, area.y);
        assert_close(g.drawer.height, area.height);
        // Progress beyond either end is held there.
        assert_rect(
            &profile::drawer_geometry(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, 2.0, 1.0, None)
                .dock,
            [20.0, 0.0, 70.0, 1080.0],
        );
        assert_rect(
            &profile::drawer_geometry(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, -1.0, 1.0, None)
                .dock,
            [1830.0, 0.0, 70.0, 1080.0],
        );
    }

    // The dock moves in whole device pixels.
    #[test]
    fn drawer_dock_stays_on_device_pixels() {
        let mut p = 0.0;
        while p <= 1.0 {
            let g = profile::drawer_geometry(
                1080.0 / 2.5,
                2400.0 / 2.5,
                &PHONE_BANDS,
                Edge::Bottom,
                64.0,
                p,
                2.5,
                None,
            );
            let device = g.dock.y * 2.5;
            assert_fuzzy(device, crate::js::round(device), 1e-6);
            p += 0.0731;
        }
    }

    // Windows resize to the keyboard as to Android's IME insets (SOFT_INPUT_ADJUST_RESIZE): the work area ends above
    // it.
    #[test]
    fn keyboard_shrinks_the_work_area() {
        let right = profile::work_area(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, Some(300.0));
        assert_close(right.x, 20.0);
        // a dock on the right keeps its strip
        assert_close(right.width, 1920.0 - 20.0 - 20.0 - 70.0);
        // the keyboard lies over the bottom band
        assert_close(right.height, 1080.0 - 30.0 - 300.0);
        let phone = profile::work_area(411.0, 914.0, &PHONE_BANDS, Edge::Bottom, 64.0, Some(230.0));
        assert_close(phone.y, 24.0);
        // the dock at the bottom gives way: its thickness is not taken
        assert_close(phone.height, 914.0 - 24.0 - 230.0);
        // the work area ends on the keyboard
        assert_close(
            phone.y + phone.height,
            profile::keyboard_band(411.0, 914.0, &PHONE_BANDS, Some(230.0)).y,
        );
    }

    // Launcher3's taskbar stashes while the IME shows (FLAG_STASHED_IME): a dock at the bottom goes below the
    // screen; one on the right stays.
    #[test]
    fn dock_at_the_bottom_gives_way_to_the_keyboard() {
        assert!(profile::dock_gives_way(Edge::Bottom, Some(230.0)));
        assert!(!profile::dock_gives_way(Edge::Bottom, Some(0.0)));
        assert!(!profile::dock_gives_way(Edge::Right, Some(230.0)));
        let strip =
            profile::dock_strip(411.0, 914.0, &PHONE_BANDS, Edge::Bottom, 64.0, Some(230.0));
        assert_rect(&strip, [0.0, 914.0, 411.0, 64.0]); // below the screen
        let right = profile::dock_strip(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, Some(300.0));
        // the right strip keeps its place
        assert_same_rect(
            &right,
            &profile::dock_strip(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, None),
        );
    }

    #[test]
    fn keyboard_band_is_the_bottom_of_the_screen() {
        assert_rect(
            &profile::keyboard_band(411.0, 914.0, &PHONE_BANDS, Some(230.0)),
            [0.0, 914.0 - 230.0, 411.0, 230.0],
        );
        assert_close(
            profile::keyboard_band(411.0, 914.0, &PHONE_BANDS, Some(0.0)).height,
            0.0,
        );
        assert_close(
            profile::keyboard_band(411.0, 914.0, &PHONE_BANDS, Some(-5.0)).height,
            0.0, // never negative
        );
    }

    // All apps and the windows' cutout never reach into the keyboard's band; travel stays what it is without it.
    #[test]
    fn drawer_cutouts_end_above_the_keyboard() {
        let band = profile::keyboard_band(411.0, 914.0, &PHONE_BANDS, Some(230.0));
        let mut p = 0.0;
        while p <= 1.0 {
            let g = profile::drawer_geometry(
                411.0,
                914.0,
                &PHONE_BANDS,
                Edge::Bottom,
                64.0,
                p,
                2.625,
                Some(230.0),
            );
            assert!(
                g.windows.y + g.windows.height <= band.y + 1e-9,
                "{p}: the windows' cutout ends above the keyboard"
            );
            assert!(
                g.drawer.height == 0.0 || g.drawer.y + g.drawer.height <= band.y + 1e-9,
                "{p}: all apps' too"
            );
            assert_close(
                g.travel,
                profile::drawer_geometry(
                    411.0,
                    914.0,
                    &PHONE_BANDS,
                    Edge::Bottom,
                    64.0,
                    p,
                    2.625,
                    Some(0.0),
                )
                .travel,
            );
            p += 0.25;
        }
        let closed = profile::drawer_geometry(
            411.0,
            914.0,
            &PHONE_BANDS,
            Edge::Bottom,
            64.0,
            0.0,
            1.0,
            Some(230.0),
        );
        assert_close(closed.dock.y, 914.0); // closed, the dock is below the screen
        assert_same_rect(
            &closed.windows,
            &profile::work_area(411.0, 914.0, &PHONE_BANDS, Edge::Bottom, 64.0, Some(230.0)),
        );
        let open = profile::drawer_geometry(
            411.0,
            914.0,
            &PHONE_BANDS,
            Edge::Bottom,
            64.0,
            1.0,
            1.0,
            Some(230.0),
        );
        assert_close(open.dock.y, 24.0); // open, the dock stands under the panel as ever
        assert_rect(
            &open.drawer,
            [0.0, 24.0 + 64.0, 411.0, 914.0 - 230.0 - 24.0 - 64.0],
        );
        let right = profile::drawer_geometry(
            1920.0,
            1080.0,
            &BANDS,
            Edge::Right,
            70.0,
            0.5,
            1.0,
            Some(300.0),
        );
        assert_close(right.windows.height, 1080.0 - 30.0 - 300.0);
        assert_close(right.drawer.height, 1080.0 - 30.0 - 300.0);
        assert_close(
            right.travel,
            profile::drawer_geometry(1920.0, 1080.0, &BANDS, Edge::Right, 70.0, 0.5, 1.0, None)
                .travel,
        );
    }

    // A phone with the gesture handle's band: windows end above the band and the dock; the keyboard, its gesture area
    // over the band, takes the bottom of the screen and the windows end on its top, as on Android, where the IME draws
    // the gesture navigation bar under its keys.
    #[test]
    fn keyboard_lies_over_the_handle_band() {
        let handle_bands = Bands {
            top: 24.0,
            left: 0.0,
            right: 0.0,
            bottom: 24.0,
        };
        assert_close(profile::bottom_inset(&handle_bands, Some(0.0)), 24.0);
        assert_close(profile::bottom_inset(&handle_bands, Some(254.0)), 254.0);
        // never less than the band
        assert_close(profile::bottom_inset(&handle_bands, Some(-5.0)), 24.0);
        let free = profile::work_area(411.0, 914.0, &handle_bands, Edge::Bottom, 64.0, None);
        // above the dock, which stands on the band
        assert_close(free.y + free.height, 914.0 - 24.0 - 64.0);
        assert_close(
            profile::dock_strip(411.0, 914.0, &handle_bands, Edge::Bottom, 64.0, None).y,
            914.0 - 24.0 - 64.0,
        );
        let typing =
            profile::work_area(411.0, 914.0, &handle_bands, Edge::Bottom, 64.0, Some(254.0));
        let keyboard = profile::keyboard_band(411.0, 914.0, &handle_bands, Some(254.0));
        // the bottom of the screen, over the band
        assert_rect(&keyboard, [0.0, 914.0 - 254.0, 411.0, 254.0]);
        // the work area ends on the keyboard
        assert_close(typing.y + typing.height, keyboard.y);
        let open = profile::drawer_geometry(
            411.0,
            914.0,
            &handle_bands,
            Edge::Bottom,
            64.0,
            1.0,
            1.0,
            Some(254.0),
        );
        // all apps ends on the keyboard
        assert_close(open.drawer.y + open.drawer.height, keyboard.y);
        let landscape =
            profile::work_area(914.0, 411.0, &handle_bands, Edge::Right, 64.0, Some(200.0));
        // a dock on the right: the keyboard over the band
        assert_close(landscape.y + landscape.height, 411.0 - 200.0);
    }

    // Without the keyboard nothing changes: the inset is optional and 0 is the same as leaving it out.
    #[test]
    fn no_keyboard_changes_nothing() {
        for edge in [Edge::Right, Edge::Bottom] {
            let (w, h) = if edge == Edge::Right {
                (1920.0, 1080.0)
            } else {
                (1080.0, 1920.0)
            };
            assert_same_rect(
                &profile::work_area(w, h, &BANDS, edge, 70.0, Some(0.0)),
                &profile::work_area(w, h, &BANDS, edge, 70.0, None),
            );
            assert_same_rect(
                &profile::dock_strip(w, h, &BANDS, edge, 70.0, Some(0.0)),
                &profile::dock_strip(w, h, &BANDS, edge, 70.0, None),
            );
            let mut p = 0.0;
            while p <= 1.0 {
                let with0 = profile::drawer_geometry(w, h, &BANDS, edge, 70.0, p, 1.0, Some(0.0));
                let without = profile::drawer_geometry(w, h, &BANDS, edge, 70.0, p, 1.0, None);
                assert_same_rect(&with0.dock, &without.dock);
                assert_same_rect(&with0.windows, &without.windows);
                assert_same_rect(&with0.drawer, &without.drawer);
                assert_close(with0.travel, without.travel);
                p += 0.5;
            }
        }
    }

    #[test]
    fn pixels_inside() {
        assert_rect(
            &profile::pixels_inside(&Rect::new(20.4, 30.0, 100.2, 50.7)),
            [21.0, 30.0, 99.0, 50.0],
        );
        assert_rect(
            &profile::pixels_inside(&Rect::new(5.0, 5.0, 0.5, 10.0)),
            [5.0, 5.0, 0.0, 10.0],
        );
        assert_rect(
            &profile::pixels_inside(&Rect::new(5.2, 5.0, 0.5, 10.0)),
            [6.0, 5.0, 0.0, 10.0], // never negative
        );
    }

    #[test]
    fn built_in_panels_by_connector_name() {
        for name in ["eDP-1", "LVDS-1", "DSI-1"] {
            assert!(profile::is_built_in_panel(name), "{name}");
        }
        for name in ["DP-3", "HDMI-A-1", "HEADLESS-1", ""] {
            assert!(!profile::is_built_in_panel(name), "{name}");
        }
    }

    #[test]
    fn touch_first() {
        assert!(!profile::touch_first(&DESK));
        assert!(profile::touch_first(&TABLET));
        // a convertible folded over
        assert!(profile::touch_first(&Inputs {
            touch: true,
            pointer: true,
            keyboard: true,
            tablet_mode: true,
        }));
        // a touch laptop with its keyboard
        assert!(!profile::touch_first(&Inputs {
            touch: true,
            pointer: true,
            keyboard: true,
            tablet_mode: false,
        }));
    }

    #[test]
    fn phone() {
        let p = profile::profile(&measure(1080.0, 2400.0, 6.1, 1.0), &TABLET);
        assert!(!p.large_screen);
        assert_eq!(p.width_class, SizeClass::Compact);
        assert_close(p.frame_thickness, 0.0);
        assert!(p.frame_radius > 0.0);
        let m = measure(1080.0, 2400.0, 6.1, 1.0);
        // the gesture navigation bar's 24 dp
        assert_close(
            p.navigation_bar_height,
            profile::snap(24.0 * m.px_per_dp, m.scale),
        );
    }

    #[test]
    fn tablet_is_large() {
        let p = profile::profile(&measure(2560.0, 1600.0, 11.0, 2.0), &TABLET);
        assert!(p.large_screen);
        assert!(
            p.dock_icon_size
                > profile::profile(&measure(2560.0, 1600.0, 11.0, 2.0), &DESK).dock_icon_size,
            "bigger icons for fingers"
        );
    }

    // The same space on both sides of the dock's icons: between them and the windows, and between them and the edge of
    // the screen (the dock's margin and the frame's band).
    #[test]
    fn the_dock_icons_have_equal_space_on_both_sides() {
        let (base, icon, band) = (56.0, 44.0, 20.0);
        let thickness = profile::dock_strip_thickness(base, band);
        assert_close(thickness, 76.0);
        let bands = Bands {
            top: 30.0,
            left: band,
            right: band,
            bottom: band,
        };
        let offset = profile::dock_icon_offset(thickness, icon, band);
        // Right edge (landscape): x runs across the strip.
        let (width, height) = (1920.0, 1080.0);
        let strip = profile::dock_strip(width, height, &bands, Edge::Right, thickness, None);
        let area = profile::work_area(width, height, &bands, Edge::Right, thickness, None);
        assert_close(area.x + area.width, strip.x);
        let icon_x = strip.x + offset;
        let to_windows = icon_x - (area.x + area.width);
        let to_edge = width - (icon_x + icon);
        assert_close(to_windows, to_edge);
        assert_close(to_windows, (base - icon) / 2.0 + band);
        // Bottom edge (portrait): y runs across the strip.
        let (width, height) = (1080.0, 1920.0);
        let strip = profile::dock_strip(width, height, &bands, Edge::Bottom, thickness, None);
        let area = profile::work_area(width, height, &bands, Edge::Bottom, thickness, None);
        assert_close(area.y + area.height, strip.y);
        let icon_y = strip.y + offset;
        assert_close(icon_y - (area.y + area.height), height - (icon_y + icon));
        // No frame: the dock is what it was, its icons centred.
        let plain = profile::dock_strip_thickness(base, 0.0);
        assert_close(plain, base);
        assert_close(
            profile::dock_icon_offset(plain, icon, 0.0),
            (base - icon) / 2.0,
        );
        // A negative band counts as none.
        assert_close(profile::dock_strip_thickness(base, -3.0), base);
        // With all apps open the lead is gone and the icons are centred in the strip.
        assert_close(
            profile::dock_icon_offset(thickness, icon, 0.0),
            (thickness - icon) / 2.0,
        );
        // Midway the offset follows the lead.
        let lead = band / 2.0;
        assert_close(
            profile::dock_icon_offset(thickness, icon, lead),
            lead + (thickness - lead - icon) / 2.0,
        );
    }

    #[test]
    fn lengths_are_whole_device_pixels() {
        let p = profile::profile(&measure(2880.0, 1800.0, 14.0, 1.75), &DESK);
        for length in [
            p.panel_height,
            p.navigation_bar_height,
            p.dock_thickness,
            p.dock_icon_size,
            p.frame_thickness,
            p.frame_radius,
        ] {
            let device = length * 1.75;
            assert_fuzzy(device, crate::js::round(device), 1e-9);
        }
    }
}
