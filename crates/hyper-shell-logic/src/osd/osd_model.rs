// Ported from hyper-shell (Apache-2.0):
//   Modules/Osd/osdModel.js
// See LICENSES/Apache-2.0.txt.
// The pill's timing follows Android's volume dialog (AOSP android17-qpr2-release, VolumeDialogVisibilityInteractor).
//
// PORT: `step`'s optional `size`, `min` and `max` are `Option`s; `observe`'s state is `LevelState`; the end edge is
// `EndEdge`; `percent` is an `i32`.

use crate::geometry::{Rect, Size};
use crate::js::round;

// The logic of the volume and brightness indicator: stepping a level, spotting a real change, the icons and where the
// pill goes on a screen. Plain functions on plain numbers, so that they can be tested without a shell.

// What a key press moves a level by: 5 %.
pub const STEP: f64 = 0.05;
// A level that moved less than this is no change (floats read back from PipeWire and sysfs are not exact).
pub const EPSILON: f64 = 0.004;
// How long the pill stays after the last change or touch, as Android's volume dialog (VolumeDialogVisibilityInteractor,
// VOLUME_DIALOG_DISMISS_TIMEOUT 3 s).
pub const TIMEOUT_MS: f64 = 3000.0;

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    low.max(high.min(value))
}

// The level one step up (direction 1) or down (-1) from value, on the grid of multiples of step, kept within [min, max].
// A level between two steps first goes to the next step in the direction pressed: 47 % up is 50 %, 47 % down is 45 %.
pub fn step(
    value: f64,
    direction: i32,
    size: Option<f64>,
    min: Option<f64>,
    max: Option<f64>,
) -> f64 {
    let unit = size.filter(|size| *size > 0.0).unwrap_or(STEP);
    let low = min.unwrap_or(0.0);
    let high = max.unwrap_or(1.0);
    let current = clamp(if value.is_finite() { value } else { 0.0 }, low, high);
    let index = current / unit;
    let nearest = round(index);
    let target = if (index - nearest).abs() < 1e-6 {
        nearest + if direction > 0 { 1.0 } else { -1.0 }
    } else if direction > 0 {
        index.ceil()
    } else {
        index.floor()
    };
    clamp(round(target * unit * 1e6) / 1e6, low, high)
}

/// What was seen of a level: `{ known, level, muted }`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LevelState {
    pub known: bool,
    pub level: f64,
    pub muted: bool,
}

/// A reading against what was seen before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation {
    pub state: LevelState,
    pub changed: bool,
}

// Reads one level against what was seen before. state is {known, level, muted}; the first reading only sets what
// later ones are compared with, so the pill does not show at start-up or when the default output changes.
pub fn observe(state: &LevelState, level: f64, muted: bool) -> Observation {
    let next = LevelState {
        known: true,
        level,
        muted,
    };
    if !state.known {
        return Observation {
            state: next,
            changed: false,
        };
    }
    let changed = (level - state.level).abs() >= EPSILON || muted != state.muted;
    Observation {
        state: next,
        changed,
    }
}

pub fn percent(level: f64) -> i32 {
    round(clamp(level, 0.0, 1.0) * 100.0) as i32
}

// The Material Symbols icon of the volume button, as Android's volume dialog: a speaker with no waves when muted or at
// zero, one wave in the lower half, two above.
pub fn volume_icon(level: f64, muted: bool) -> &'static str {
    if muted {
        return "volume_off";
    }
    if level < 0.005 {
        return "volume_mute";
    }
    if level < 0.5 {
        "volume_down"
    } else {
        "volume_up"
    }
}

pub fn brightness_icon(level: f64) -> &'static str {
    if level < 1.0 / 3.0 {
        "brightness_low"
    } else if level < 2.0 / 3.0 {
        "brightness_medium"
    } else {
        "brightness_high"
    }
}

/// The pill's size in px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillSize {
    pub width: f64,
    pub slider_height: f64,
    pub height: f64,
}

// The pill's size in px: its width, and the slider's height, which is the preferred one unless the room is smaller
// (never below minimum). fixedHeight is everything in the pill that is not the slider.
pub fn pill_size(
    width: f64,
    preferred_slider: f64,
    minimum_slider: f64,
    fixed_height: f64,
    room: f64,
) -> PillSize {
    let slider = clamp(room - fixed_height, minimum_slider, preferred_slider);
    PillSize {
        width,
        slider_height: slider,
        height: slider + fixed_height,
    }
}

/// The edge the pill stands at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndEdge {
    Left,
    Right,
}

impl EndEdge {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// Where the pill goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub end_edge: EndEdge,
    pub inset: f64,
    pub top: f64,
    pub height: f64,
}

// Where the pill goes: at the end edge of the work area, a margin in, in the middle of its height. The work area
// keeps it off the frame and the dock. Distances are in px from the screen's edges; inset is from the end edge
// (the right one, or the left in a right-to-left language).
pub fn placement(work: &Rect, screen_width: f64, size: &Size, margin: f64, rtl: bool) -> Placement {
    let height = size.height.min((work.height - 2.0 * margin).max(0.0));
    Placement {
        end_edge: if rtl { EndEdge::Left } else { EndEdge::Right },
        inset: if rtl {
            work.x + margin
        } else {
            screen_width - (work.x + work.width) + margin
        },
        top: work.y + (work.height - height) / 2.0,
        height,
    }
}

// The level a pointer position on a vertical slider means: the bottom is 0, the top 1.
pub fn level_at(y: f64, height: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    if height <= 0.0 {
        return min.unwrap_or(0.0);
    }
    let low = min.unwrap_or(0.0);
    let high = max.unwrap_or(1.0);
    clamp(low + (1.0 - y / height) * (high - low), low, high)
}

#[cfg(test)]
mod tests {
    use super as osd;
    use super::LevelState;
    use crate::geometry::{Rect, Size};
    use crate::test_util::assert_close;

    fn step(value: f64, direction: i32) -> f64 {
        osd::step(value, direction, None, None, None)
    }

    fn near(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1e-9,
            "{actual} against {expected}"
        );
    }

    #[test]
    fn step_on_the_grid() {
        near(step(0.5, 1), 0.55);
        near(step(0.5, -1), 0.45);
        near(step(0.0, 1), 0.05);
    }

    #[test]
    fn step_from_between_steps_goes_to_the_next_one() {
        near(step(0.47, 1), 0.5);
        near(step(0.47, -1), 0.45);
        near(step(0.501, 1), 0.55);
    }

    #[test]
    fn step_stays_in_range() {
        assert_close(step(1.0, 1), 1.0);
        assert_close(step(0.0, -1), 0.0);
        assert_close(step(0.02, -1), 0.0);
        // Over-amplified volume from another program comes back to 100 % and then down.
        near(step(1.5, -1), 0.95);
        assert_close(step(1.5, 1), 1.0);
        // Brightness does not go to a black screen.
        near(osd::step(0.05, -1, Some(0.05), Some(0.01), Some(1.0)), 0.01);
        assert_close(osd::step(0.01, -1, Some(0.05), Some(0.01), Some(1.0)), 0.01);
    }

    #[test]
    fn step_ignores_garbage() {
        // `undefined` and NaN are both not finite.
        near(step(f64::NAN, 1), 0.05);
        near(step(f64::INFINITY, 1), 0.05);
    }

    #[test]
    fn first_reading_is_no_change() {
        let first = osd::observe(&LevelState::default(), 0.3, false);
        assert!(!first.changed);
        assert!(first.state.known);
        let again = osd::observe(&first.state, 0.3, false);
        assert!(!again.changed);
    }

    #[test]
    fn change_of_level_or_mute() {
        let base = LevelState {
            known: true,
            level: 0.3,
            muted: false,
        };
        assert!(osd::observe(&base, 0.35, false).changed);
        assert!(osd::observe(&base, 0.3, true).changed);
        // Noise below half a percent is not a change.
        assert!(!osd::observe(&base, 0.3001, false).changed);
        assert!(!osd::observe(&base, 0.3, false).changed);
    }

    #[test]
    fn observe_keeps_the_latest_as_base() {
        let result = osd::observe(
            &LevelState {
                known: true,
                level: 0.3,
                muted: false,
            },
            0.6,
            false,
        );
        assert_close(result.state.level, 0.6);
        assert!(!osd::observe(&result.state, 0.6, false).changed);
    }

    #[test]
    fn percent() {
        assert_eq!(osd::percent(0.5), 50);
        assert_eq!(osd::percent(0.004), 0);
        assert_eq!(osd::percent(1.4), 100);
        assert_eq!(osd::percent(-1.0), 0);
    }

    #[test]
    fn volume_icons() {
        assert_eq!(osd::volume_icon(0.8, true), "volume_off");
        assert_eq!(osd::volume_icon(0.0, false), "volume_mute");
        assert_eq!(osd::volume_icon(0.3, false), "volume_down");
        assert_eq!(osd::volume_icon(0.5, false), "volume_up");
        assert_eq!(osd::volume_icon(1.0, false), "volume_up");
    }

    #[test]
    fn brightness_icons() {
        assert_eq!(osd::brightness_icon(0.1), "brightness_low");
        assert_eq!(osd::brightness_icon(0.5), "brightness_medium");
        assert_eq!(osd::brightness_icon(0.9), "brightness_high");
    }

    #[test]
    fn slider_shrinks_on_a_low_screen() {
        // 254 dp slider and 60 dp around it, in px at scale 1.
        let mut size = osd::pill_size(60.0, 254.0, 96.0, 60.0, 800.0);
        assert_close(size.slider_height, 254.0);
        assert_close(size.height, 314.0);
        size = osd::pill_size(60.0, 254.0, 96.0, 60.0, 250.0);
        assert_close(size.slider_height, 190.0);
        assert_close(size.height, 250.0);
        size = osd::pill_size(60.0, 254.0, 96.0, 60.0, 100.0);
        assert_close(size.slider_height, 96.0);
    }

    #[test]
    fn placement_at_the_end_edge_of_the_work_area() {
        // A 1920x1080 landscape screen: bands of 12, panel 24 at the top, dock 56 on the right.
        let work = Rect::new(
            12.0,
            24.0,
            1920.0 - 12.0 - 12.0 - 56.0,
            1080.0 - 24.0 - 12.0,
        );
        let place = osd::placement(&work, 1920.0, &Size::new(60.0, 314.0), 12.0, false);
        assert_eq!(place.end_edge.as_str(), "right");
        // The pill's right side is a margin left of the dock: 12 + 56 + 12 px from the screen's edge.
        assert_close(place.inset, 12.0 + 56.0 + 12.0);
        assert_close(place.height, 314.0);
        assert_close(place.top, 24.0 + (1044.0 - 314.0) / 2.0);
    }

    #[test]
    fn placement_on_a_portrait_screen_has_no_dock_at_the_end() {
        // The dock is at the bottom: the work area reaches the right band.
        let work = Rect::new(8.0, 20.0, 360.0 - 16.0, 800.0 - 20.0 - 8.0 - 48.0);
        let place = osd::placement(&work, 360.0, &Size::new(60.0, 314.0), 12.0, false);
        assert_close(place.inset, 8.0 + 12.0);
        assert_close(place.top, 20.0 + (work.height - 314.0) / 2.0);
    }

    #[test]
    fn placement_shrinks_to_the_work_area() {
        let work = Rect::new(0.0, 0.0, 400.0, 200.0);
        let place = osd::placement(&work, 400.0, &Size::new(60.0, 314.0), 12.0, false);
        assert_close(place.height, 176.0);
        assert_close(place.top, 12.0);
    }

    #[test]
    fn placement_right_to_left_goes_to_the_left() {
        let work = Rect::new(12.0, 24.0, 1800.0, 1000.0);
        let place = osd::placement(&work, 1920.0, &Size::new(60.0, 300.0), 12.0, true);
        assert_eq!(place.end_edge.as_str(), "left");
        assert_close(place.inset, 12.0 + 12.0);
    }

    #[test]
    fn level_at_pointer() {
        assert_close(osd::level_at(0.0, 200.0, None, None), 1.0);
        assert_close(osd::level_at(200.0, 200.0, None, None), 0.0);
        assert_close(osd::level_at(100.0, 200.0, None, None), 0.5);
        assert_close(osd::level_at(-50.0, 200.0, None, None), 1.0);
        assert_close(osd::level_at(400.0, 200.0, None, None), 0.0);
        near(osd::level_at(200.0, 200.0, Some(0.01), Some(1.0)), 0.01);
        assert_close(osd::level_at(10.0, 0.0, None, None), 0.0);
    }
}
