// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/transition.js
//   tests/qml/tst_recents_transition.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: rects are `Rect`s and sizes `Size`s; how a swipe ends is a `Target`, the curve of the settling an `Easing`,
// the settling a `Settle`, the resistance a `Resistance`; the optional `dp` of `settle` is an `Option`.

use crate::geometry::{Rect, Size};
use crate::js::round;

// How the overview comes and goes, after Launcher3's swipe-up handler (AOSP android17-qpr2-release, quickstep
// AbsSwipeUpHandler.java and BaseContainerInterface.java). The desk shown on the screen is the running task: its tile
// starts as the whole area windows get, its live picture following the finger, and shrinks into its place in the
// overview as the finger goes up, the whole row of tiles scaled with it, so that the other tiles come in from the
// sides; opening a desk runs the same the other way round. The tiles beside the running one stay out of sight until
// the finger has paused once (mHasMotionEverBeenPaused: recents attaches to the app window), then slide in.
//
// progress is 0 with the running tile filling the view and 1 with every tile in its place; attach 0 with the other
// tiles pushed out of the view, 1 with them beside it.

// AbsSwipeUpHandler: MAX_SWIPE_DURATION, RECENTS_ATOMIC_LAUNCHING_DURATION, RECENTS_ATTACH_DURATION,
// MIN_PROGRESS_FOR_OVERVIEW and SWIPE_DURATION_MULTIPLIER, in ms.
pub const MAX_SWIPE_DURATION: f64 = 350.0;
pub const ATOMIC_DURATION: f64 = 500.0;
pub const ATTACH_DURATION: f64 = 300.0;
pub const MIN_PROGRESS_FOR_OVERVIEW: f64 = 0.7;
pub const SWIPE_DURATION_MULTIPLIER: f64 =
    (1.0 / MIN_PROGRESS_FOR_OVERVIEW).min(1.0 / (1.0 - MIN_PROGRESS_FOR_OVERVIEW));
// quickstep_fling_threshold_speed (quickstep dimens.xml), dp per ms.
pub const FLING_SPEED: f64 = 0.5;
// QuickstepTransitionManager.RECENTS_LAUNCH_DURATION: a tile growing into the screen when its desk opens.
pub const LAUNCH_DURATION: f64 = 336.0;
// Interpolators.EMPHASIZED (frameworks/libs/systemui animationlib): two cubic segments, as a Qt Bézier spline
// (control point, control point, end point for each segment).
pub const EMPHASIZED: [f64; 12] = [
    0.05, 0.0, 0.133333, 0.06, 0.166666, 0.4, 0.208333, 0.82, 0.25, 1.0, 1.0, 1.0,
];

pub fn clamp(value: f64, low: f64, high: f64) -> f64 {
    low.max(high.min(value))
}

pub fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

// How far the finger has to go up for the running tile to reach its place: from the bottom of the screen to the
// bottom of the tile (LayoutUtils.getShelfTrackingDistance). viewHeight and tileBottom in the view, bottomInset the
// room below the view down to the screen's edge.
pub fn drag_length(view_height: f64, tile_bottom: f64, bottom_inset: f64) -> f64 {
    1.0_f64.max(view_height - tile_bottom + 0.0_f64.max(bottom_inset))
}

// The progress of a finger up from the bottom edge by up pixels.
pub fn swipe_progress(up: f64, length: f64) -> f64 {
    clamp(up / 1.0_f64.max(length), 0.0, 1.0)
}

// The finger does not stop at the overview: the shift goes on past 1, up to the top of the screen
// (SwipeUpAnimationLogic: mDragLengthFactor = the screen's height / the drag length; getShiftFromDisplacement).
pub fn max_shift(screen_height: f64, length: f64) -> f64 {
    1.0_f64.max(screen_height / 1.0_f64.max(length))
}

pub fn swipe_shift(up: f64, length: f64, max: f64) -> f64 {
    clamp(up / 1.0_f64.max(length), 0.0, 1.0_f64.max(max))
}

// How far past the overview the finger is, 0 at the overview to 1 at the top of the screen
// (AnimatorControllerWithResistance.setProgress's resistance progress, with a damping multiplier of 1).
pub fn resist_fraction(shift: f64, max: f64) -> f64 {
    if shift <= 1.0 || max <= 1.0 {
        0.0
    } else {
        clamp((shift - 1.0) / (max - 1.0), 0.0, 1.0)
    }
}

/// The parameters of the resistance of a kind of screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResistParams {
    pub start_resist: f64,
    pub max_resist: f64,
    pub translation: f64,
    pub stop_at_top: bool,
}

/// What the resistance does to the overview: its scale about the anchor's centre and its move up (negative).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resistance {
    pub scale: f64,
    pub translate_y: f64,
}

// Past the overview the whole overview follows the finger with resistance
// (AnimatorControllerWithResistance.createRecentsResistanceAnim): it moves up in step with the finger until the
// running tile, shrunk to maxResist, touches the top of the view when the finger reaches the top of the screen; and it
// goes on shrinking at the rate it had on the way in, slowed down (DECELERATE) from startResist and never below
// maxResist, on a large screen no more once the tile's top would pass its place (FROM_APP_TABLET; on a phone FROM_APP).
// fraction: resistFraction(); anchor: the running tile's place in the overview; view: {width, height}; length: the
// drag length. Returns the overview's scale about the anchor's centre and its move up (negative).
pub const RESIST_PHONE: ResistParams = ResistParams {
    start_resist: 0.75,
    max_resist: 0.5,
    translation: 1.0,
    stop_at_top: false,
};
pub const RESIST_LARGE: ResistParams = ResistParams {
    start_resist: 1.0,
    max_resist: 0.7,
    translation: 1.0,
    stop_at_top: true,
};

pub fn resistance(
    fraction: f64,
    anchor: &Rect,
    view: &Size,
    length: f64,
    large: bool,
) -> Resistance {
    let t = clamp(fraction, 0.0, 1.0);
    if t <= 0.0 || anchor.height <= 0.0 {
        return Resistance {
            scale: 1.0,
            translate_y: 0.0,
        };
    }
    let params = if large { RESIST_LARGE } else { RESIST_PHONE };
    let centre_y = anchor.y + anchor.height / 2.0;
    let end_top = centre_y - anchor.height * params.max_resist / 2.0;
    // The scale's rate on the way in, per pixel of finger: from the full view down to the overview's tile.
    let rate = (view.height / anchor.height - 1.0) / 1.0_f64.max(length);
    // What the scale would come to at the top of the screen without resistance.
    let end_scale = 1.0 - rate * (anchor.y + anchor.height);
    let progress_of = |scale: f64| {
        if end_scale == 1.0 {
            0.0
        } else {
            (scale - 1.0) / (end_scale - 1.0)
        }
    };
    let start_resist = progress_of(params.start_resist);
    let max_resist = progress_of(params.max_resist);
    let stop_resist = if params.stop_at_top && end_top > 0.0 {
        1.0 - anchor.y / end_top
    } else {
        1.0
    };
    let resisted = if t <= start_resist {
        t
    } else if t >= stop_resist {
        max_resist
    } else {
        let r = (t - start_resist) / (stop_resist - start_resist);
        start_resist + (1.0 - (1.0 - r) * (1.0 - r)) * (max_resist - start_resist)
    };
    Resistance {
        scale: 1.0 + (end_scale - 1.0) * resisted.min(max_resist),
        translate_y: -end_top * params.translation * t,
    }
}

// A rect of the overview under the resistance: scaled about the anchor's centre, then moved up.
pub fn resisted(rect: &Rect, anchor: &Rect, effect: &Resistance) -> Rect {
    if effect.scale == 1.0 && effect.translate_y == 0.0 {
        return *rect;
    }
    let cx = anchor.x + anchor.width / 2.0;
    let cy = anchor.y + anchor.height / 2.0;
    Rect {
        x: cx + (rect.x - cx) * effect.scale,
        y: cy + (rect.y - cy) * effect.scale + effect.translate_y,
        width: rect.width * effect.scale,
        height: rect.height * effect.scale,
    }
}

// Where a tile is drawn: rect is its place in the overview (in the view, with the scroll), anchor the running tile's
// place, view {width, height} the view the running tile fills at progress 0. shift moves everything sideways (a
// finger moving along), and the tiles beside the running one are pushed out by offscreen times (1 - attach).
pub fn place(
    rect: &Rect,
    anchor: &Rect,
    view: &Size,
    progress: f64,
    attach: f64,
    shift: f64,
    offscreen: f64,
) -> Rect {
    let sx = if anchor.width > 0.0 {
        view.width / anchor.width
    } else {
        1.0
    };
    let sy = if anchor.height > 0.0 {
        view.height / anchor.height
    } else {
        1.0
    };
    // Past 1 the tiles go on shrinking a little: an overshooting settle (OVERSHOOT_1_2) passes their places.
    let p = clamp(progress, 0.0, 1.5);
    let centre = rect.x + rect.width / 2.0;
    let anchor_centre = anchor.x + anchor.width / 2.0;
    let side = if (centre - anchor_centre).abs() < 0.5 {
        0.0
    } else if centre < anchor_centre {
        -1.0
    } else {
        1.0
    };
    Rect {
        x: lerp((rect.x - anchor.x) * sx, rect.x, p)
            + shift
            + side * (1.0 - clamp(attach, 0.0, 1.0)) * offscreen,
        y: lerp((rect.y - anchor.y) * sy, rect.y, p),
        width: lerp(rect.width * sx, rect.width, p),
        height: lerp(rect.height * sy, rect.height, p),
    }
}

/// How a swipe ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// To the overview.
    Recents,
    /// Back to the screen (the previous desk).
    Previous,
    /// Back to the screen (nothing).
    None,
}

/// The curve of the settling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Easing {
    Emphasized,
    AccelerateDecelerate,
    /// OVERSHOOT_1_2, to the carousel.
    Overshoot,
    Decelerate,
}

/// The settling: the progress it goes to, its duration in ms and its curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settle {
    pub to: f64,
    pub duration: f64,
    pub easing: Easing,
}

// The animation that settles the overview after the finger lifts (AbsSwipeUpHandler.handleNormalGestureEnd): to the
// overview (progress 1) for "recents", back to the screen (progress 0) otherwise. current: the progress now;
// velocity: the finger's, pixels per ms upwards; length: dragLength; large: tiles shown as on a large screen (the
// grid's interpolator); atomic: opened by a key or a command rather than a finger (OverviewCommandHelper).
//
// Returns {to, duration (ms), easing}: easing is "emphasized", "accelerateDecelerate" (grid), "overshoot"
// (OVERSHOOT_1_2, to the carousel) or "decelerate".
pub fn settle(
    target: Target,
    current: f64,
    velocity: f64,
    length: f64,
    large: bool,
    atomic: bool,
    dp: Option<f64>,
) -> Settle {
    let to = if target == Target::Recents { 1.0 } else { 0.0 };
    if atomic && to == 1.0 {
        return Settle {
            to: 1.0,
            duration: ATOMIC_DURATION,
            easing: Easing::Emphasized,
        };
    }
    let mut duration = MAX_SWIPE_DURATION;
    // `dp ?? 1`
    let fling = velocity.abs() > FLING_SPEED * dp.unwrap_or(1.0);
    if !fling {
        duration = MAX_SWIPE_DURATION
            .min(round((to - current) * MAX_SWIPE_DURATION * SWIPE_DURATION_MULTIPLIER).abs());
    } else if length > 0.0 {
        // The page's snap velocity roughly matches the fling's: twice the time the fling would take to cover the
        // distance left.
        let base = round(((to - current) * length / velocity).abs());
        duration = MAX_SWIPE_DURATION.min(2.0 * base);
    }
    let easing = if to == 1.0 {
        if large {
            Easing::AccelerateDecelerate
        } else {
            Easing::Overshoot
        }
    } else {
        Easing::Decelerate
    };
    Settle {
        to,
        duration: 0.0_f64.max(duration),
        easing,
    }
}

#[cfg(test)]
mod tests {
    use super as transition;
    use super::{Easing, Settle, Target};
    use crate::geometry::{Rect, Size};
    use crate::js::round;
    use crate::test_util::{assert_close, assert_fuzzy};

    // How the overview comes and goes: the running desk following the finger and shrinking into its tile, the other
    // tiles coming in from the sides, and the settling once the finger lifts.

    const VIEW: Size = Size {
        width: 1000.0,
        height: 600.0,
    };
    // The running tile in its place: the view at 0.7, in the middle.
    const ANCHOR: Rect = Rect {
        x: 150.0,
        y: 90.0,
        width: 700.0,
        height: 420.0,
    };

    fn assert_rect(actual: Rect, expected: Rect) {
        assert_close(actual.x, expected.x);
        assert_close(actual.y, expected.y);
        assert_close(actual.width, expected.width);
        assert_close(actual.height, expected.height);
    }

    fn place(rect: &Rect, progress: f64, attach: f64, shift: f64) -> Rect {
        transition::place(rect, &ANCHOR, &VIEW, progress, attach, shift, 1000.0)
    }

    #[test]
    fn running_tile_fills_the_view_at_first() {
        assert_rect(
            place(&ANCHOR, 0.0, 0.0, 0.0),
            Rect::new(0.0, 0.0, 1000.0, 600.0),
        );
        assert_rect(place(&ANCHOR, 1.0, 0.0, 0.0), ANCHOR);
        let half = place(&ANCHOR, 0.5, 0.0, 0.0);
        assert_fuzzy(half.width, 850.0, 0.001);
        assert_fuzzy(half.x, 75.0, 0.001);
    }

    #[test]
    fn neighbours_scale_with_the_row() {
        // The next tile to the left, one page (700 + 44) away.
        let left = Rect::new(150.0 - 744.0, 90.0, 700.0, 420.0);
        let full = place(&left, 0.0, 1.0, 0.0);
        // At first it is a whole scaled page away, out of the view.
        assert_fuzzy(full.x, -744.0 * 1000.0 / 700.0, 0.001);
        assert!(full.x + full.width <= 0.0);
        assert_rect(place(&left, 1.0, 1.0, 0.0), left);
    }

    #[test]
    fn unattached_neighbours_stay_out() {
        let left = Rect::new(150.0 - 744.0, 90.0, 700.0, 420.0);
        let right = Rect::new(150.0 + 744.0, 90.0, 700.0, 420.0);
        // Not attached yet, the tiles beside are pushed out; the running one is not.
        assert_fuzzy(place(&left, 1.0, 0.0, 0.0).x, left.x - 1000.0, 0.001);
        assert_fuzzy(place(&right, 1.0, 0.0, 0.0).x, right.x + 1000.0, 0.001);
        assert_fuzzy(place(&ANCHOR, 1.0, 0.0, 0.0).x, ANCHOR.x, 0.001);
        // The finger's sideways offset moves them all.
        assert_fuzzy(place(&ANCHOR, 1.0, 1.0, 30.0).x, ANCHOR.x + 30.0, 0.001);
    }

    #[test]
    fn overshoot_passes_the_place() {
        let past = place(&ANCHOR, 1.1, 1.0, 0.0);
        assert!(past.width < ANCHOR.width);
    }

    #[test]
    fn drag_length_and_progress() {
        // From the screen's bottom edge (40 below the view) to the tile's bottom.
        assert_close(transition::drag_length(600.0, 510.0, 40.0), 130.0);
        assert_close(transition::swipe_progress(65.0, 130.0), 0.5);
        assert_close(transition::swipe_progress(400.0, 130.0), 1.0);
        assert_close(transition::swipe_progress(-10.0, 130.0), 0.0);
    }

    #[test]
    fn settle_to_the_overview() {
        // Lifted slowly half way: the rest of the way at most MAX_SWIPE_DURATION, overshooting into the carousel.
        let carousel =
            transition::settle(Target::Recents, 0.5, 0.0, 300.0, false, false, Some(1.0));
        assert_close(carousel.to, 1.0);
        assert_close(
            carousel.duration,
            350.0_f64.min(round(0.5 * 350.0 * transition::SWIPE_DURATION_MULTIPLIER)),
        );
        assert_eq!(carousel.easing, Easing::Overshoot);
        // On a large screen, the grid's accelerate-decelerate.
        assert_eq!(
            transition::settle(Target::Recents, 0.5, 0.0, 300.0, true, false, Some(1.0)).easing,
            Easing::AccelerateDecelerate
        );
    }

    #[test]
    fn settle_back() {
        // Any other outcome takes the desk back to the screen, decelerating.
        let back = transition::settle(Target::Previous, 0.2, 0.0, 300.0, false, false, Some(1.0));
        assert_close(back.to, 0.0);
        assert_eq!(back.easing, Easing::Decelerate);
        assert_close(
            back.duration,
            round(0.2 * 350.0 * transition::SWIPE_DURATION_MULTIPLIER),
        );
        assert_close(
            transition::settle(Target::None, 0.9, 0.0, 300.0, true, false, Some(1.0)).duration,
            350.0,
        );
    }

    #[test]
    fn fling_settles_faster() {
        // 2 dp/ms up, 150 px left to go: twice the time the fling takes, 150 ms.
        assert_close(
            transition::settle(Target::Recents, 0.5, 2.0, 300.0, false, false, Some(1.0)).duration,
            150.0,
        );
    }

    #[test]
    fn atomic_opening() {
        // From a key or a command: RECENTS_ATOMIC_LAUNCHING_DURATION with the emphasized curve.
        assert_eq!(
            transition::settle(Target::Recents, 0.0, 0.0, 300.0, false, true, Some(1.0)),
            Settle {
                to: 1.0,
                duration: 500.0,
                easing: Easing::Emphasized
            }
        );
    }

    // Past the overview the finger goes on to the top of the screen, and the overview follows it with resistance.
    #[test]
    fn shift_goes_past_the_overview() {
        assert_close(transition::max_shift(1080.0, 180.0), 6.0);
        assert_close(transition::max_shift(100.0, 180.0), 1.0);
        assert_close(transition::swipe_shift(360.0, 180.0, 6.0), 2.0);
        assert_close(transition::swipe_shift(5000.0, 180.0, 6.0), 6.0);
        assert_close(transition::swipe_shift(-5.0, 180.0, 6.0), 0.0);
        assert_close(transition::resist_fraction(1.0, 6.0), 0.0);
        assert_close(transition::resist_fraction(3.5, 6.0), 0.5);
        assert_close(transition::resist_fraction(6.0, 6.0), 1.0);
    }

    #[test]
    fn resistance_moves_up_and_shrinks_slowly() {
        let anchor = Rect::new(300.0, 150.0, 1260.0, 720.0);
        let view = Size::new(1800.0, 1030.0);
        let none = transition::resistance(0.0, &anchor, &view, 180.0, true);
        assert_close(none.scale, 1.0);
        assert_close(none.translate_y, 0.0);
        let half = transition::resistance(0.5, &anchor, &view, 180.0, true);
        let end = transition::resistance(1.0, &anchor, &view, 180.0, true);
        // It goes up in step with the finger, so that the tile shrunk to 0.7 touches the top at the end.
        assert_fuzzy(end.translate_y, -(150.0 + 360.0 - 720.0 * 0.7 / 2.0), 1e-6);
        assert_fuzzy(half.translate_y, end.translate_y / 2.0, 1e-6);
        // It shrinks, never below 0.7 on a large screen, and is there before the end (stopping at the top).
        assert!(half.scale < 1.0);
        assert!(half.scale >= 0.7 - 1e-9);
        assert_fuzzy(end.scale, 0.7, 1e-9);
        // A phone resists later and further, down to half.
        assert!(transition::resistance(1.0, &anchor, &view, 180.0, false).scale >= 0.5 - 1e-9);
    }

    #[test]
    fn resisted_rect() {
        let anchor = Rect::new(100.0, 100.0, 200.0, 100.0);
        let same = transition::Resistance {
            scale: 1.0,
            translate_y: 0.0,
        };
        assert_rect(transition::resisted(&anchor, &anchor, &same), anchor);
        let effect = transition::Resistance {
            scale: 0.5,
            translate_y: -20.0,
        };
        assert_rect(
            transition::resisted(&anchor, &anchor, &effect),
            Rect::new(150.0, 105.0, 100.0, 50.0),
        );
    }
}
