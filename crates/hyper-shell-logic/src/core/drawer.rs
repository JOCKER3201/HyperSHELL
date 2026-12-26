// Ported from hyper-shell (Apache-2.0):
//   Core/js/drawer.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the swipe is a `Swipe` struct changed in place by `swipe_press`, `swipe_move`, `swipe_release` and
// `swipe_cancel` (as the JS changes its object); the progress states 0 and 1 are `u8`; the axes `Axis`; curve names
// are strings, as the QML passes them (`CURVES` and `AUTO_MOTION` are looked up by name); `kind` returns allAppsLayout's
// `Mode`, and `auto_motion` takes its name.

use crate::app_drawer::all_apps_layout::{self, Mode};

// All apps led by the dock: how far it is open on a screen, its progress from 0 (closed) to 1 (open), follows a finger or
// a pointer from the touch slop on, and moves by itself when let go or when it is asked for without one. After
// Launcher3 (AOSP android17-qpr2-release): the touch controllers that move all apps
// (src/com/android/launcher3/touch/AbstractStateChangeTouchController.java and AllAppsSwipeController.java,
// quickstep/src/com/android/launcher3/uioverrides/touchcontrollers/PortraitStatesTouchController.java), their swipe
// detector (touch/SingleAxisSwipeDetector.java and BaseSwipeDetector.java), the motion of the state
// (allapps/AllAppsTransitionController.java, quickstep/src/com/android/quickstep/util/RecentsAtomicAnimationFactory.kt)
// and Android's animation library (frameworks/libs/systemui animationlib, Interpolators.java).
//
// Lengths are logical pixels and times milliseconds unless a name says otherwise. A drag's displacement and velocity
// count towards opening as positive: away from the dock's edge, to the left when the dock is on the right, upwards when
// it is at the bottom.

// A drag starts once the finger has moved this far along its axis (ViewConfiguration.TOUCH_SLOP).
pub const TOUCH_SLOP_DP: f64 = 8.0;
// Faster than this when let go, a drag is a fling (base_swift_detector_fling_release_velocity, 1 dp per ms).
pub const FLING_VELOCITY_DP_PER_MS: f64 = 1.0;
// Without a fling, all apps goes on to the other state when the drag took it beyond half of the way, beyond 30 % on a
// large screen (LauncherAnimUtils: SUCCESS_TRANSITION_PROGRESS, TABLET_BOTTOM_SHEET_SUCCESS_TRANSITION_PROGRESS).
pub const SUCCESS_PROGRESS: f64 = 0.5;
pub const LARGE_SCREEN_SUCCESS_PROGRESS: f64 = 0.3;
// The settling after a release: BaseSwipeDetector.calculateDuration's base duration, the speed beyond which it moves on
// the quintic curve instead of the cubic one (Interpolators.FAST_FLING_PX_MS, in device pixels), and the one frame of
// the finger's motion it starts ahead by (AbstractStateChangeTouchController.onDragEnd, getSingleFrameMs at 60 Hz).
pub const SETTLE_BASE_DURATION: f64 = 1200.0;
pub const FAST_FLING_PX_PER_MS: f64 = 10.0;
pub const FRAME_MS: f64 = 16.0;
// The finger's velocity, as Android's VelocityTracker finds it: a least-squares fit over the last 100 ms of its
// positions, a pause of more than 40 ms starting the history again (so a finger that stops before lifting has none).
pub const VELOCITY_HORIZON_MS: f64 = 100.0;
pub const POINTER_STOPPED_MS: f64 = 40.0;

// Android's curves (Interpolators.java), as Qt bezier curves: each segment is two control points and an end point, the
// last one (1, 1).
pub const CURVES: [(&str, &[f64]); 3] = [
    (
        "emphasized",
        &[
            0.05, 0.0, 0.133333, 0.06, 0.166666, 0.4, 0.208333, 0.82, 0.25, 1.0, 1.0, 1.0,
        ],
    ),
    ("emphasizedDecelerate", &[0.05, 0.7, 0.1, 1.0, 1.0, 1.0]),
    ("emphasizedAccelerate", &[0.3, 0.0, 0.8, 0.15, 1.0, 1.0]),
];

/// A curve and how long it takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub curve: &'static str,
    pub duration: f64,
}

const fn motion(curve: &'static str, duration: f64) -> Motion {
    Motion { curve, duration }
}

// How all apps moves without a finger, by the kind of screen (allAppsLayout.js has the same three for its grid). Opening,
// Launcher3 takes EMPHASIZED, on a desktop EMPHASIZED_DECELERATE (AllAppsSwipeController.applyNormalToAllAppsAnimConfig),
// for config_allAppsOpenDuration: 600 ms on a phone, 500 on a large screen (values-sw600dp) and
// config_allAppsOpenDurationDesktop's 300 on a desktop. Closing, it goes home in 200 ms on ACCELERATE, on a desktop on
// EMPHASIZED for config_allAppsCloseDurationDesktop's 250 ms (applyAllAppsToNormalConfig).
pub const AUTO_MOTION: [(&str, Motion, Motion); 3] = [
    (
        "phone",
        motion("emphasized", 600.0),
        motion("accelerate", 200.0),
    ),
    (
        "tablet",
        motion("emphasized", 500.0),
        motion("accelerate", 200.0),
    ),
    (
        "desktop",
        motion("emphasizedDecelerate", 300.0),
        motion("emphasized", 250.0),
    ),
];

fn clamp01(value: f64) -> f64 {
    0.0_f64.max(1.0_f64.min(value))
}

// "phone" below a large screen, "tablet" for a large screen used by touch, "desktop" with a pointer.
pub fn kind(large_screen: bool, touch_first: bool) -> Mode {
    all_apps_layout::mode(large_screen, touch_first)
}

pub fn success_progress(large_screen: bool) -> f64 {
    if large_screen {
        LARGE_SCREEN_SUCCESS_PROGRESS
    } else {
        SUCCESS_PROGRESS
    }
}

// The fling velocity in pixels per ms on a screen with pxPerDp pixels to the dp.
pub fn fling_velocity(px_per_dp: f64) -> f64 {
    FLING_VELOCITY_DP_PER_MS * px_per_dp
}

fn curve_named(name: &str) -> Option<&'static [f64]> {
    CURVES
        .iter()
        .find(|(curve, _)| *curve == name)
        .map(|(_, points)| *points)
}

// The path interpolator of a Qt curve: the value at time fraction x. Each segment is a cubic bezier from the end of the
// one before (the first from 0, 0); inside it the time grows with the segment's parameter, which is found by bisection.
pub fn bezier(curve: &[f64], x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let mut x0 = 0.0;
    let mut y0 = 0.0;
    let mut i = 0;
    while i + 5 < curve.len() {
        let x3 = curve[i + 4];
        let y3 = curve[i + 5];
        if x <= x3 {
            let at = |a: f64, b: f64, c: f64, d: f64, u: f64| {
                (1.0 - u) * (1.0 - u) * (1.0 - u) * a
                    + 3.0 * (1.0 - u) * (1.0 - u) * u * b
                    + 3.0 * (1.0 - u) * u * u * c
                    + u * u * u * d
            };
            let mut low = 0.0;
            let mut high = 1.0;
            for _ in 0..24 {
                let mid = (low + high) / 2.0;
                if at(x0, curve[i], curve[i + 2], x3, mid) < x {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            return at(y0, curve[i + 1], curve[i + 3], y3, (low + high) / 2.0);
        }
        x0 = x3;
        y0 = y3;
        i += 6;
    }
    1.0
}

// A curve's value at time fraction t: the bezier ones above, ACCELERATE (AccelerateInterpolator, t²), SCROLL and
// SCROLL_CUBIC (1 + (t - 1)⁵ and 1 + (t - 1)³), or linear.
pub fn ease(curve: &str, t: f64) -> f64 {
    let x = clamp01(t);
    match curve {
        "accelerate" => x * x,
        "scroll" => 1.0 + (x - 1.0).powf(5.0),
        "scrollCubic" => 1.0 + (x - 1.0).powf(3.0),
        "linear" => x,
        _ => bezier(
            curve_named(curve)
                .or_else(|| curve_named("emphasized"))
                .unwrap_or(&[]),
            x,
        ),
    }
}

// The motion of all apps opening (or closing) without a finger: { curve, duration }.
pub fn auto_motion(screen_kind: &str, opening: bool) -> Motion {
    let (_, open, close) = AUTO_MOTION
        .iter()
        .find(|(name, _, _)| *name == screen_kind)
        .unwrap_or(&AUTO_MOTION[0]);
    if opening { *open } else { *close }
}

// While a finger drags it, all apps follows it one to one: the progress pixels (towards opening) past where the drag
// started, travel being the way from closed to open (AbstractStateChangeTouchController.onDrag with the progress
// multiplier of PortraitStatesTouchController.initCurrentAnimation, 1 / shift range), held between closed and open.
pub fn drag_progress(start_progress: f64, pixels: f64, travel: f64) -> f64 {
    clamp01(start_progress + pixels / travel.max(1.0))
}

// Where all apps goes when the finger lets go (AbstractStateChangeTouchController.onDragEnd): with a fling, the way it
// was flung; otherwise to the other state if the drag took it beyond the success progress on its way there from the
// state it left (from: 0 closed, 1 open), else back. velocity towards opening, in pixels per ms. Returns 0 or 1.
pub fn release_target(progress: f64, velocity: f64, from: u8, fling: f64, success: f64) -> u8 {
    if velocity.abs() > fling {
        return u8::from(velocity > 0.0);
    }
    let travelled = if from == 0 { progress } else { 1.0 - progress };
    if travelled > success { 1 - from } else { from }
}

// How long settling takes after a release (BaseSwipeDetector.calculateDuration): the faster the finger, the shorter,
// for a fifth of the way at least and 100 ms at the least. velocity in device pixels per ms, progressNeeded the
// fraction of the way still to go.
pub fn settle_duration(velocity: f64, progress_needed: f64) -> f64 {
    let divisor = 2.0_f64.max((0.5 * velocity).abs());
    let travelled = 0.2_f64.max(progress_needed);
    100.0_f64
        .max(SETTLE_BASE_DURATION / divisor * travelled)
        .trunc()
}

/// All apps settling after a release.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReleaseMotion {
    pub from: f64,
    pub duration: f64,
    pub curve: &'static str,
}

// All apps settling after a release, to target (0 or 1), from progress let go of at velocity (logical pixels per ms
// towards opening) over a way of travel pixels, on a screen of scale device pixels to the logical one
// (AbstractStateChangeTouchController.onDragEnd and updateSwipeCompleteAnimation): it starts one frame of the finger's
// motion ahead, takes settleDuration for the way left, and goes on SCROLL after a fast fling, else SCROLL_CUBIC.
// Returns { from, duration, curve }.
pub fn release_motion(
    progress: f64,
    velocity: f64,
    travel: f64,
    target: u8,
    scale: f64,
) -> ReleaseMotion {
    let now = clamp01(progress);
    let device_velocity = velocity * scale.max(1e-6);
    let curve = if device_velocity.abs() > FAST_FLING_PX_PER_MS {
        "scroll"
    } else {
        "scrollCubic"
    };
    let remaining = (f64::from(target) - now).abs();
    if remaining == 0.0 {
        return ReleaseMotion {
            from: f64::from(target),
            duration: 0.0,
            curve,
        };
    }
    ReleaseMotion {
        from: clamp01(progress + velocity / travel.max(1.0) * FRAME_MS),
        duration: settle_duration(device_velocity, remaining),
        curve,
    }
}

/// The ways a drag may take all apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Directions {
    pub opening: bool,
    pub closing: bool,
}

// The ways a drag may take all apps in its state ("closed", "opening", "open", "closing" or "dragging"), as
// AbstractStateChangeTouchController sets its detector's directions: from closed only towards opening, from open only
// towards closing, and both while it moves.
pub fn directions(state: &str) -> Directions {
    Directions {
        opening: state != "open",
        closing: state != "closed",
    }
}

// Whether all apps holds the keyboard (for its search) in a state, given whether it held it so far: it takes it once it
// comes in or is open, gives it up once it goes or is closed, and keeps what it had while a finger holds it. A finger
// pulling it in from closed thus leaves the keyboard where it was until it lets go: a window losing the keyboard is
// deactivated, and Qt ends every press in a deactivated window (QQuickDeliveryAgent's handleWindowDeactivate), so at home
// the desktop, which holds the keyboard, would lose the very finger pulling all apps in, and all apps would fall back.
pub fn holds_keyboard(state: &str, held: bool) -> bool {
    match state {
        "opening" | "open" => true,
        "closing" | "closed" => false,
        _ => held,
    }
}

// Whether a drag starting on a part of all apps may close it (ActivityAllAppsContainerView.shouldContainerScroll and
// FastScrollRecyclerView.shouldContainerScroll): on the header and the empty space around the list always; on the list
// only while it is scrolled to its top, otherwise the list scrolls. zone: "empty" or "list".
pub fn closes_from(zone: &str, list_at_top: bool) -> bool {
    zone == "empty" || (zone == "list" && list_at_top)
}

/// A sample of the finger's way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub t: f64,
    pub x: f64,
    pub y: f64,
}

// The finger's samples: { t, x, y }, the last VELOCITY_HORIZON_MS of them, a new history after a pause.
pub fn add_sample(samples: &[Sample], t: f64, x: f64, y: f64) -> Vec<Sample> {
    let mut kept: Vec<Sample> = match samples.last() {
        Some(last) if t - last.t > POINTER_STOPPED_MS => Vec::new(),
        _ => samples
            .iter()
            .filter(|sample| t - sample.t <= VELOCITY_HORIZON_MS)
            .copied()
            .collect(),
    };
    kept.push(Sample { t, x, y });
    kept
}

/// An axis of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

impl Sample {
    fn along(&self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
        }
    }
}

// The velocity along an axis ("x" or "y") of the samples, by least squares, in pixels per ms; 0 without two of them
// apart in time.
pub fn velocity(samples: &[Sample], axis: Axis) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let mut mean_t = 0.0;
    let mut mean_v = 0.0;
    for sample in samples {
        mean_t += sample.t;
        mean_v += sample.along(axis);
    }
    mean_t /= samples.len() as f64;
    mean_v /= samples.len() as f64;
    let mut covariance = 0.0;
    let mut variance = 0.0;
    for sample in samples {
        covariance += (sample.t - mean_t) * (sample.along(axis) - mean_v);
        variance += (sample.t - mean_t) * (sample.t - mean_t);
    }
    if variance > 0.0 {
        covariance / variance
    } else {
        0.0
    }
}

/// A swipe that may drag all apps.
#[derive(Debug, Clone, PartialEq)]
pub struct Swipe {
    pub axis: Axis,
    pub slop: f64,
    pub pressed: bool,
    pub dragging: bool,
    pub start_x: f64,
    pub start_y: f64,
    pub sign: i32,
    pub samples: Vec<Sample>,
}

// A swipe that may drag all apps (SingleAxisSwipeDetector): along axis "x" (the dock on the right) or "y" (at the
// bottom), starting once past slop pixels. Positions are the screen's, so that a surface that moves with all apps (the
// dock, the drawer) still measures the finger's way.
pub fn create_swipe(axis: Axis, slop: f64) -> Swipe {
    Swipe {
        axis,
        slop,
        pressed: false,
        dragging: false,
        start_x: 0.0,
        start_y: 0.0,
        sign: 0,
        samples: Vec::new(),
    }
}

pub fn swipe_press(swipe: &mut Swipe, x: f64, y: f64, t: f64) {
    swipe.pressed = true;
    swipe.dragging = false;
    swipe.start_x = x;
    swipe.start_y = y;
    swipe.sign = 0;
    swipe.samples = add_sample(&[], t, x, y);
}

/// The displacement towards opening and across the axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Displacement {
    pub along: f64,
    pub across: f64,
}

// The displacement towards opening, and across the axis, since the press.
pub fn displacement(swipe: &Swipe, x: f64, y: f64) -> Displacement {
    let dx = x - swipe.start_x;
    let dy = y - swipe.start_y;
    match swipe.axis {
        Axis::X => Displacement {
            along: -dx,
            across: dy,
        },
        Axis::Y => Displacement {
            along: -dy,
            across: dx,
        },
    }
}

// Whether a swipe starts (SingleAxisSwipeDetector.shouldScrollStart): past the slop along its axis, at least as far
// along it as across it, and a way the drag may go (directions()). anyAngle: however far across, as a finger catches
// all apps while it moves (Launcher3 takes such a finger from its press, whichever way it then goes:
// AbstractStateChangeTouchController's ignoreSlopWhenSettling).
pub fn starts_drag(
    along: f64,
    across: f64,
    slop: f64,
    allowed: Directions,
    any_angle: bool,
) -> bool {
    if along == 0.0 || along.abs() < slop.max(if any_angle { 0.0 } else { across.abs() }) {
        return false;
    }
    if along > 0.0 {
        allowed.opening
    } else {
        allowed.closing
    }
}

/// A step of a swipe that has started: `begin` on the move that starts it, `pixels` the drag towards opening past
/// the slop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwipeStep {
    pub begin: bool,
    pub pixels: f64,
}

// The finger moved to (x, y) at t. Before the drag starts, returns null (checked again at every move, as the detector
// does); from then on { begin: true on the move that starts it, pixels: the drag towards opening past the slop }
// (BaseSwipeDetector subtracts the slop, so the drag follows the finger from there). anyAngle: see startsDrag.
pub fn swipe_move(
    swipe: &mut Swipe,
    x: f64,
    y: f64,
    t: f64,
    allowed: Directions,
    any_angle: bool,
) -> Option<SwipeStep> {
    if !swipe.pressed {
        return None;
    }
    swipe.samples = add_sample(&swipe.samples, t, x, y);
    let moved = displacement(swipe, x, y);
    let mut begin = false;
    if !swipe.dragging {
        if !starts_drag(moved.along, moved.across, swipe.slop, allowed, any_angle) {
            return None;
        }
        swipe.dragging = true;
        swipe.sign = if moved.along > 0.0 { 1 } else { -1 };
        begin = true;
    }
    Some(SwipeStep {
        begin,
        pixels: moved.along - f64::from(swipe.sign) * swipe.slop,
    })
}

/// How a swipe ended: whether it dragged, and its velocity towards opening, pixels per ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwipeEnd {
    pub dragged: bool,
    pub velocity: f64,
}

// The finger lifted at (x, y) at t: { dragged: whether it dragged, velocity: towards opening, pixels per ms }.
pub fn swipe_release(swipe: &mut Swipe, x: f64, y: f64, t: f64) -> SwipeEnd {
    if !swipe.pressed {
        return SwipeEnd {
            dragged: false,
            velocity: 0.0,
        };
    }
    swipe.samples = add_sample(&swipe.samples, t, x, y);
    let result = SwipeEnd {
        dragged: swipe.dragging,
        velocity: if swipe.dragging {
            -velocity(&swipe.samples, swipe.axis)
        } else {
            0.0
        },
    };
    swipe.pressed = false;
    swipe.dragging = false;
    result
}

// The swipe ends without a release of its own (the touch was cancelled, or all apps was taken from it).
pub fn swipe_cancel(swipe: &mut Swipe) -> SwipeEnd {
    let result = SwipeEnd {
        dragged: swipe.dragging,
        velocity: if swipe.dragging {
            -velocity(&swipe.samples, swipe.axis)
        } else {
            0.0
        },
    };
    swipe.pressed = false;
    swipe.dragging = false;
    result
}

#[cfg(test)]
mod tests {
    use super as drawer;
    use super::{Axis, Directions, Sample};
    use crate::app_drawer::all_apps_layout as all_apps;
    use crate::test_util::assert_close;

    const BOTH: Directions = Directions {
        opening: true,
        closing: true,
    };
    const OPENING_ONLY: Directions = Directions {
        opening: true,
        closing: false,
    };
    const CLOSING_ONLY: Directions = Directions {
        opening: false,
        closing: true,
    };

    #[test]
    fn kinds_match_the_grids_modes() {
        for large in [false, true] {
            for touch in [false, true] {
                assert_eq!(drawer::kind(large, touch), all_apps::mode(large, touch));
            }
        }
    }

    // A drag follows the finger one to one over the dock's way, held between closed and open.
    #[test]
    fn drag_follows_the_finger() {
        assert_close(drawer::drag_progress(0.0, 300.0, 1200.0), 0.25);
        assert_close(drawer::drag_progress(1.0, -600.0, 1200.0), 0.5);
        assert_close(drawer::drag_progress(0.5, 1200.0, 1200.0), 1.0);
        assert_close(drawer::drag_progress(0.2, -1000.0, 1200.0), 0.0);
        assert_close(drawer::drag_progress(0.0, 10.0, 0.0), 1.0);
    }

    // Launcher3's release: a fling (faster than 1 dp per ms) goes the way it was flung, from anywhere and either way.
    #[test]
    fn fling_goes_the_way_it_was_flung() {
        let fling = drawer::fling_velocity(2.0);
        assert_close(fling, 2.0);
        assert_eq!(
            drawer::release_target(0.1, 2.5, 0, fling, 0.5),
            1,
            "a fling open from barely open"
        );
        assert_eq!(
            drawer::release_target(0.9, -2.5, 0, fling, 0.5),
            0,
            "a fling back while opening"
        );
        assert_eq!(
            drawer::release_target(0.95, -2.5, 1, fling, 0.5),
            0,
            "a fling closed from nearly open"
        );
        assert_eq!(
            drawer::release_target(0.1, 2.5, 1, fling, 0.5),
            1,
            "a fling open again while closing"
        );
        // Exactly the fling velocity is not a fling.
        assert_eq!(drawer::release_target(0.1, 2.0, 0, fling, 0.5), 0);
    }

    // Without a fling, past the success progress on the way from the state it left: half on a phone, 30 % on a large
    // screen, so the large screen's threshold is not the same on the way in and out.
    #[test]
    fn without_a_fling_the_position_decides() {
        assert_close(drawer::success_progress(false), 0.5);
        assert_close(drawer::success_progress(true), 0.3);
        assert_eq!(drawer::release_target(0.51, 0.0, 0, 1.0, 0.5), 1);
        assert_eq!(drawer::release_target(0.49, 0.0, 0, 1.0, 0.5), 0);
        assert_eq!(
            drawer::release_target(0.49, 0.0, 1, 1.0, 0.5),
            0,
            "closing past half closes"
        );
        assert_eq!(drawer::release_target(0.51, 0.0, 1, 1.0, 0.5), 1);
        assert_eq!(
            drawer::release_target(0.31, 0.0, 0, 1.0, 0.3),
            1,
            "a large screen opens from 30 %"
        );
        assert_eq!(
            drawer::release_target(0.69, 0.0, 1, 1.0, 0.3),
            0,
            "and closes 30 % of the way down"
        );
        assert_eq!(drawer::release_target(0.71, 0.0, 1, 1.0, 0.3), 1);
        // Slow movement either way does not count as a fling.
        assert_eq!(drawer::release_target(0.6, -0.5, 0, 1.0, 0.5), 1);
    }

    // BaseSwipeDetector.calculateDuration: 1200 ms over the velocity's half (at least 2), times the way left (at least a
    // fifth), 100 ms at the least.
    #[test]
    fn settle_duration() {
        assert_close(drawer::settle_duration(0.0, 1.0), 600.0);
        assert_close(drawer::settle_duration(0.0, 0.05), 120.0);
        assert_close(drawer::settle_duration(20.0, 1.0), 120.0);
        assert_close(drawer::settle_duration(-20.0, 1.0), 120.0);
        assert_close(drawer::settle_duration(100.0, 0.2), 100.0);
        assert_close(drawer::settle_duration(4.0, 0.5), 300.0);
    }

    // The settling starts one frame of the finger's motion ahead, lasts by the device pixels' velocity and the way left,
    // and takes SCROLL after a fling faster than 10 device pixels per ms, else SCROLL_CUBIC.
    #[test]
    fn release_motion() {
        let slow = drawer::release_motion(0.6, 0.5, 1000.0, 1, 1.0);
        assert!((slow.from - (0.6 + 0.5 / 1000.0 * 16.0)).abs() <= 1e-9);
        assert_close(slow.duration, drawer::settle_duration(0.5, 0.4));
        assert_eq!(slow.curve, "scrollCubic");
        let fast = drawer::release_motion(0.3, 6.0, 1000.0, 1, 2.0);
        assert_eq!(fast.curve, "scroll", "12 device pixels per ms");
        assert_close(fast.duration, drawer::settle_duration(12.0, 0.7));
        // The head start stays between closed and open.
        assert_close(drawer::release_motion(0.99, 40.0, 100.0, 1, 1.0).from, 1.0);
        assert_close(drawer::release_motion(0.01, -40.0, 100.0, 0, 1.0).from, 0.0);
        // Already there: nothing to animate.
        assert_close(
            drawer::release_motion(1.0, 0.0, 1000.0, 1, 1.0).duration,
            0.0,
        );
        assert_close(drawer::release_motion(0.0, 0.0, 1000.0, 0, 1.0).from, 0.0);
    }

    // Without a finger: Launcher3's open on EMPHASIZED (a desktop's on EMPHASIZED_DECELERATE) for 600, 500 and 300 ms,
    // the close on ACCELERATE in 200 ms (a desktop's on EMPHASIZED in 250).
    #[test]
    fn auto_motion() {
        let motion = |curve, duration| drawer::Motion { curve, duration };
        assert_eq!(
            drawer::auto_motion("phone", true),
            motion("emphasized", 600.0)
        );
        assert_eq!(
            drawer::auto_motion("tablet", true),
            motion("emphasized", 500.0)
        );
        assert_eq!(
            drawer::auto_motion("desktop", true),
            motion("emphasizedDecelerate", 300.0)
        );
        assert_eq!(
            drawer::auto_motion("phone", false),
            motion("accelerate", 200.0)
        );
        assert_eq!(
            drawer::auto_motion("tablet", false),
            motion("accelerate", 200.0)
        );
        assert_eq!(
            drawer::auto_motion("desktop", false),
            motion("emphasized", 250.0)
        );
        assert_close(drawer::auto_motion("unknown", true).duration, 600.0);
    }

    #[test]
    fn curves_end_at_one() {
        for (name, curve) in drawer::CURVES {
            assert_eq!(curve.len() % 6, 0, "{name}");
            assert_close(curve[curve.len() - 2], 1.0);
            assert_close(curve[curve.len() - 1], 1.0);
        }
    }

    #[test]
    fn ease_starts_at_zero_ends_at_one_and_never_goes_back() {
        for curve in [
            "emphasized",
            "emphasizedDecelerate",
            "emphasizedAccelerate",
            "accelerate",
            "scroll",
            "scrollCubic",
            "linear",
        ] {
            assert_close(drawer::ease(curve, 0.0), 0.0);
            assert_close(drawer::ease(curve, 1.0), 1.0);
            assert_close(drawer::ease(curve, -1.0), 0.0);
            assert_close(drawer::ease(curve, 2.0), 1.0);
            let mut last = 0.0;
            let mut t = 0.02;
            while t <= 1.0 {
                let value = drawer::ease(curve, t);
                assert!(value >= last - 1e-9, "{curve} at {t}");
                last = value;
                t += 0.02;
            }
        }
    }

    #[test]
    fn ease_shapes() {
        // EMPHASIZED passes (0.166666, 0.4), where its first segment ends; most of the way by a quarter of the time.
        assert!((drawer::ease("emphasized", 0.166666) - 0.4).abs() <= 1e-6);
        assert!(drawer::ease("emphasized", 0.25) > 0.75);
        assert!((drawer::ease("accelerate", 0.5) - 0.25).abs() <= 1e-9);
        assert!((drawer::ease("scroll", 0.5) - (1.0 - 0.5_f64.powi(5))).abs() <= 1e-9);
        assert!((drawer::ease("scrollCubic", 0.5) - (1.0 - 0.5_f64.powi(3))).abs() <= 1e-9);
        assert!(
            drawer::ease("emphasizedDecelerate", 0.1) > 0.5,
            "decelerating: fast at first"
        );
    }

    // From closed only towards opening, from open only towards closing, both ways while it moves.
    #[test]
    fn directions() {
        assert_eq!(drawer::directions("closed"), OPENING_ONLY);
        assert_eq!(drawer::directions("open"), CLOSING_ONLY);
        for state in ["opening", "closing", "dragging"] {
            assert_eq!(drawer::directions(state), BOTH, "{state}");
        }
    }

    // On the header and around the list always; on the list only at its top.
    #[test]
    fn closes_from() {
        assert!(drawer::closes_from("empty", false));
        assert!(drawer::closes_from("list", true));
        assert!(!drawer::closes_from("list", false));
        assert!(!drawer::closes_from("thumb", true));
    }

    // The dock on the right: the swipe is along x, opening to the left.
    #[test]
    fn swipe_starts_past_the_slop_towards_opening() {
        let mut swipe = drawer::create_swipe(Axis::X, 8.0);
        drawer::swipe_press(&mut swipe, 500.0, 300.0, 0.0);
        assert_eq!(
            drawer::swipe_move(&mut swipe, 494.0, 300.0, 16.0, OPENING_ONLY, false),
            None,
            "within the slop"
        );
        let start =
            drawer::swipe_move(&mut swipe, 490.0, 301.0, 32.0, OPENING_ONLY, false).unwrap();
        assert!(start.begin);
        assert_close(start.pixels, 2.0);
        let next = drawer::swipe_move(&mut swipe, 400.0, 330.0, 48.0, OPENING_ONLY, false).unwrap();
        assert!(!next.begin);
        assert_close(next.pixels, 92.0);
        // Back past where it started: the drag goes negative, the slop subtracted as at the start.
        assert_close(
            drawer::swipe_move(&mut swipe, 520.0, 300.0, 64.0, OPENING_ONLY, false)
                .unwrap()
                .pixels,
            -28.0,
        );
    }

    #[test]
    fn swipe_waits_for_its_axis_and_its_direction() {
        let mut swipe = drawer::create_swipe(Axis::X, 8.0);
        drawer::swipe_press(&mut swipe, 500.0, 300.0, 0.0);
        assert_eq!(
            drawer::swipe_move(&mut swipe, 490.0, 320.0, 16.0, OPENING_ONLY, false),
            None,
            "more across than along"
        );
        assert_eq!(
            drawer::swipe_move(&mut swipe, 510.0, 300.0, 32.0, OPENING_ONLY, false),
            None,
            "towards the edge while closed"
        );
        // Checked again at each move: turning towards opening starts it.
        let start =
            drawer::swipe_move(&mut swipe, 470.0, 310.0, 48.0, OPENING_ONLY, false).unwrap();
        assert!(start.begin);
        assert_close(start.pixels, 22.0);
        // Closing the open drawer: along y with the dock at the bottom, downwards.
        let mut down = drawer::create_swipe(Axis::Y, 8.0);
        drawer::swipe_press(&mut down, 200.0, 100.0, 0.0);
        assert_eq!(
            drawer::swipe_move(&mut down, 200.0, 80.0, 16.0, CLOSING_ONLY, false),
            None,
            "upwards does not close"
        );
        let closing =
            drawer::swipe_move(&mut down, 200.0, 130.0, 32.0, CLOSING_ONLY, false).unwrap();
        assert_close(closing.pixels, -22.0);
    }

    // While all apps moves, a finger on it catches it past the slop along the axis however far across it went, either
    // way (Launcher3's ignoreSlopWhenSettling).
    #[test]
    fn a_moving_drawer_is_caught_at_any_angle() {
        let both = drawer::directions("closing");
        let mut swipe = drawer::create_swipe(Axis::X, 8.0);
        drawer::swipe_press(&mut swipe, 500.0, 300.0, 0.0);
        assert_eq!(
            drawer::swipe_move(&mut swipe, 495.0, 330.0, 16.0, both, true),
            None,
            "within the slop along the axis"
        );
        let caught = drawer::swipe_move(&mut swipe, 490.0, 340.0, 32.0, both, true);
        assert!(
            caught.is_some_and(|step| step.begin),
            "more across than along, still caught"
        );
        assert_close(caught.unwrap().pixels, 2.0);
        let mut settled = drawer::create_swipe(Axis::X, 8.0);
        drawer::swipe_press(&mut settled, 500.0, 300.0, 0.0);
        assert_eq!(
            drawer::swipe_move(
                &mut settled,
                490.0,
                340.0,
                32.0,
                drawer::directions("open"),
                false
            ),
            None,
            "open and still: by the angle"
        );
    }

    #[test]
    fn swipe_release_velocity() {
        let mut swipe = drawer::create_swipe(Axis::X, 8.0);
        drawer::swipe_press(&mut swipe, 500.0, 300.0, 0.0);
        let mut t = 16.0;
        while t <= 160.0 {
            drawer::swipe_move(&mut swipe, 500.0 - t * 2.0, 300.0, t, OPENING_ONLY, false);
            t += 16.0;
        }
        let end = drawer::swipe_release(&mut swipe, 180.0, 300.0, 160.0);
        assert!(end.dragged);
        assert!(
            (end.velocity - 2.0).abs() <= 0.05,
            "2 px per ms to the left: towards opening"
        );
        assert!(!swipe.pressed);
        // A release after no drag is no drag.
        let mut tap = drawer::create_swipe(Axis::Y, 8.0);
        drawer::swipe_press(&mut tap, 10.0, 10.0, 0.0);
        let none = drawer::SwipeEnd {
            dragged: false,
            velocity: 0.0,
        };
        assert_eq!(drawer::swipe_release(&mut tap, 11.0, 12.0, 100.0), none);
        assert_eq!(
            drawer::swipe_release(&mut tap, 11.0, 12.0, 100.0),
            none,
            "not pressed any more"
        );
    }

    // A finger that stops before lifting has no velocity left: a pause of more than 40 ms starts the history again.
    #[test]
    fn a_finger_that_stopped_has_no_velocity() {
        let mut swipe = drawer::create_swipe(Axis::Y, 8.0);
        drawer::swipe_press(&mut swipe, 100.0, 500.0, 0.0);
        let mut t = 16.0;
        while t <= 96.0 {
            drawer::swipe_move(&mut swipe, 100.0, 500.0 - t * 3.0, t, OPENING_ONLY, false);
            t += 16.0;
        }
        let end = drawer::swipe_release(&mut swipe, 100.0, 212.0, 200.0);
        assert!(end.dragged);
        assert_close(end.velocity, 0.0);
    }

    #[test]
    fn samples_keep_the_last_hundred_milliseconds() {
        let mut samples: Vec<Sample> = Vec::new();
        let mut t = 0.0;
        while t <= 200.0 {
            samples = drawer::add_sample(&samples, t, t, 0.0);
            t += 10.0;
        }
        assert!(samples[0].t >= 100.0);
        assert_close(samples[samples.len() - 1].t, 200.0);
        assert!((drawer::velocity(&samples, Axis::X) - 1.0).abs() <= 1e-9);
        assert_close(drawer::velocity(&samples, Axis::Y), 0.0);
        assert_close(
            drawer::velocity(
                &[Sample {
                    t: 5.0,
                    x: 1.0,
                    y: 1.0,
                }],
                Axis::X,
            ),
            0.0,
        );
        let two = [
            Sample {
                t: 5.0,
                x: 1.0,
                y: 1.0,
            },
            Sample {
                t: 5.0,
                x: 9.0,
                y: 1.0,
            },
        ];
        assert_close(drawer::velocity(&two, Axis::X), 0.0);
    }

    // All apps takes the keyboard once it comes in or is open, gives it up once it goes, and keeps what it had while a
    // finger holds it: a finger pulling it in from closed leaves the keyboard with the window it went down on (the desktop
    // at home), whose press Qt would end if that window lost the keyboard.
    #[test]
    fn keyboard_waits_for_the_finger_pulling_all_apps_in() {
        let mut held = false;
        let steps = [
            ("dragging", false),
            ("opening", true),
            ("dragging", true),
            ("open", true),
            ("dragging", true),
            ("closing", false),
            ("dragging", false),
            ("closed", false),
        ];
        for (state, expected) in steps {
            held = drawer::holds_keyboard(state, held);
            assert_eq!(held, expected, "{state}");
        }
    }

    #[test]
    fn swipe_cancel_ends_the_drag() {
        let mut swipe = drawer::create_swipe(Axis::X, 8.0);
        drawer::swipe_press(&mut swipe, 500.0, 300.0, 0.0);
        drawer::swipe_move(&mut swipe, 450.0, 300.0, 16.0, BOTH, false);
        let end = drawer::swipe_cancel(&mut swipe);
        assert!(end.dragged);
        assert!(!swipe.dragging);
        assert_eq!(
            drawer::swipe_move(&mut swipe, 400.0, 300.0, 32.0, BOTH, false),
            None,
            "nothing after it"
        );
    }
}
