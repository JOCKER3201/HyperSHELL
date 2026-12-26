// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/motion.js
//   tests/qml/tst_recents_motion.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: a spring is a `Spring`; `step` returns a `SpringState`; samples are `drawer::Sample`s and a velocity a `Point`;
// the desk "-1 for none" of `carry_outcome` is `None`, its result a `CarryOutcome`.

use crate::core::drawer::Sample;
use crate::geometry::Point;

// Springs as Android describes them (androidx SpringForce, used by Launcher3's overview): a stiffness and a damping
// ratio, with a mass of 1. A step solves the damped spring exactly for the time passed, so the motion does not depend
// on the frame rate. Values in any unit, velocities in that unit per second, time in milliseconds.

/// A spring's stiffness and damping ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub stiffness: f64,
    pub damping_ratio: f64,
}

// The springs of Launcher3's overview (quickstep/res/values/config.xml, expressive_dismiss_*; RecentsViewScrollEffects).
pub const DISMISS: Spring = Spring {
    stiffness: 850.0,
    damping_ratio: 0.65,
};
pub const REFLOW: Spring = Spring {
    stiffness: 2800.0,
    damping_ratio: 0.8,
};
pub const EFFECTS: Spring = Spring {
    stiffness: 1600.0,
    damping_ratio: 1.0,
};
// A desk made with the add-desk button springs in from beyond the screen's edge, newly_created_desktop_offscreen_position
// (40 dp) further out (quickstep dimens.xml, newly_created_desktop_spring_*; RecentsViewUtils.animateDesktopTaskViewSpringIn).
pub const NEW_DESK: Spring = Spring {
    stiffness: 380.0,
    damping_ratio: 0.8,
};
pub const NEW_DESK_OFFSCREEN_DP: f64 = 40.0;
// Scrolling to a page: PagedView animates over about a third of a second; a critically damped spring of this
// stiffness settles in that time and carries a fling's velocity.
pub const SCROLL: Spring = Spring {
    stiffness: 300.0,
    damping_ratio: 1.0,
};

/// A spring's value and velocity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringState {
    pub value: f64,
    pub velocity: f64,
}

// The state after dt ms of a spring at value moving with velocity towards target.
pub fn step(
    value: f64,
    velocity: f64,
    target: f64,
    stiffness: f64,
    damping_ratio: f64,
    dt: f64,
) -> SpringState {
    let t = 0.0_f64.max(dt) / 1000.0;
    let w = 1e-6_f64.max(stiffness).sqrt();
    let z = 0.0_f64.max(damping_ratio);
    let x0 = value - target;
    let v0 = velocity;
    let (x, v);
    if z > 1.0 {
        let root = w * (z * z - 1.0).sqrt();
        let g_plus = -z * w + root;
        let g_minus = -z * w - root;
        let b = (g_minus * x0 - v0) / (g_minus - g_plus);
        let a = x0 - b;
        x = a * (g_minus * t).exp() + b * (g_plus * t).exp();
        v = a * g_minus * (g_minus * t).exp() + b * g_plus * (g_plus * t).exp();
    } else if z == 1.0 {
        let a = x0;
        let b = v0 + w * x0;
        let e = (-w * t).exp();
        x = (a + b * t) * e;
        v = (b - w * (a + b * t)) * e;
    } else {
        let wd = w * (1.0 - z * z).sqrt();
        let e = (-z * w * t).exp();
        let c = (v0 + z * w * x0) / wd;
        let cos = (wd * t).cos();
        let sin = (wd * t).sin();
        x = e * (x0 * cos + c * sin);
        v = -z * w * x + e * (-x0 * wd * sin + c * wd * cos);
    }
    SpringState {
        value: target + x,
        velocity: v,
    }
}

// Whether a spring is close enough to rest at target to stop: within threshold of it and slower than ten thresholds
// per second.
pub fn settled(value: f64, velocity: f64, target: f64, threshold: f64) -> bool {
    (value - target).abs() < threshold && velocity.abs() < threshold * 10.0
}

// The velocity of a finger from its last samples ({t, x, y}, t in ms), measured over the last window ms; pixels per ms.
pub fn velocity(samples: &[Sample], window: f64) -> Point {
    if samples.len() < 2 {
        return Point::new(0.0, 0.0);
    }
    let last = samples[samples.len() - 1];
    let mut first = samples[samples.len() - 2];
    let mut i = samples.len() as isize - 3;
    while i >= 0 && last.t - samples[i as usize].t <= window {
        first = samples[i as usize];
        i -= 1;
    }
    let dt = last.t - first.t;
    if dt <= 0.0 {
        return Point::new(0.0, 0.0);
    }
    Point::new((last.x - first.x) / dt, (last.y - first.y) / dt)
}

// A card swiped up (TaskViewDismissTouchController, RecentsDismissUtils): dismissed when it has travelled half of the
// way out (DEFAULT_DISMISS_THRESHOLD_FRACTION) or is flung up faster than 1 dp per ms
// (base_swift_detector_fling_release_velocity); a fling downwards keeps it. offset and dismissLength in pixels
// (upwards negative), velocity in pixels per ms.
pub fn dismiss_commits(offset: f64, velocity: f64, dismiss_length: f64, dp: f64) -> bool {
    let fling = velocity.abs() > dp;
    if fling {
        return velocity < 0.0;
    }
    -offset > 0.5 * dismiss_length
}

/// What letting go of a carried window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarryOutcome {
    /// Onto the desk it is over.
    Move,
    /// Onto the next desk the way it was thrown.
    Throw,
    /// Closed.
    Close,
    /// Back to its desk.
    Back,
}

// Letting go of a window carried in the overview (picked up by a long press): onto the desk it is over; thrown
// sideways (a fling faster than 1 dp per ms, base_swift_detector_fling_release_velocity, more sideways than up or down)
// towards a desk that way, onto that desk; raised half of the way out of the overview, or flung up once past the touch
// slop, closed, as a card swiped up is dismissed (dismissCommits); else back to its desk. overDesk: the desk under the
// finger, None for none; velocity in pixels per ms (upwards negative); rise: how far it was raised, in pixels;
// dismissLength: how far it goes up to leave the overview; canThrow: whether there is a desk the way it is thrown.
pub fn carry_outcome(
    over_desk: Option<usize>,
    velocity: &Point,
    rise: f64,
    dismiss_length: f64,
    dp: f64,
    slop: f64,
    can_throw: bool,
) -> CarryOutcome {
    if over_desk.is_some() {
        return CarryOutcome::Move;
    }
    if can_throw && velocity.x.abs() > dp && velocity.x.abs() > velocity.y.abs() {
        return CarryOutcome::Throw;
    }
    if rise > slop && dismiss_commits(-rise, velocity.y, dismiss_length, dp) {
        return CarryOutcome::Close;
    }
    CarryOutcome::Back
}

// While a window is carried, how near letting go of it comes to closing it: 0 at its place, 1 from half of the way out
// of the overview (where carryOutcome closes it without a fling).
pub fn carry_close_progress(rise: f64, dismiss_length: f64) -> f64 {
    if dismiss_length > 0.0 {
        0.0_f64.max(1.0_f64.min(rise / (0.5 * dismiss_length)))
    } else {
        0.0
    }
}

// How far a card follows a finger dragging it by offset (upwards negative): fully upwards, and downwards only a little,
// resisting up to 25 dp (TaskViewDismissTouchController's undershoot).
pub fn dismiss_drag(offset: f64, dp: f64) -> f64 {
    if offset <= 0.0 {
        return offset;
    }
    let limit = 25.0 * dp;
    limit * (1.0 - (-offset / (limit * 2.0)).exp())
}

#[cfg(test)]
mod tests {
    use super as motion;
    use super::{CarryOutcome, Spring, SpringState};
    use crate::core::drawer::Sample;
    use crate::geometry::Point;
    use crate::test_util::{assert_close, assert_fuzzy};

    // Recents' motion: Android's springs, finger velocity and when a swiped card is dismissed.

    fn run(spring: Spring, from: f64, to: f64, ms: f64) -> SpringState {
        let mut state = SpringState {
            value: from,
            velocity: 0.0,
        };
        let mut t = 0.0;
        while t < ms {
            state = motion::step(
                state.value,
                state.velocity,
                to,
                spring.stiffness,
                spring.damping_ratio,
                16.0,
            );
            t += 16.0;
        }
        state
    }

    #[test]
    fn springs_settle_at_the_target() {
        for spring in [
            motion::DISMISS,
            motion::REFLOW,
            motion::EFFECTS,
            motion::SCROLL,
            Spring {
                stiffness: 200.0,
                damping_ratio: 1.5,
            },
        ] {
            let end = run(spring, 0.0, 100.0, 3000.0);
            assert_fuzzy(end.value, 100.0, 0.01);
            assert!(motion::settled(end.value, end.velocity, 100.0, 0.5));
        }
    }

    #[test]
    fn underdamped_spring_overshoots() {
        let mut state = SpringState {
            value: 0.0,
            velocity: 0.0,
        };
        let mut peak = 0.0_f64;
        let mut t = 0.0;
        while t < 1000.0 {
            state = motion::step(state.value, state.velocity, 100.0, 850.0, 0.65, 4.0);
            peak = peak.max(state.value);
            t += 4.0;
        }
        assert!(peak > 100.0);
    }

    #[test]
    fn critical_spring_does_not_overshoot() {
        let mut state = SpringState {
            value: 0.0,
            velocity: 0.0,
        };
        let mut t = 0.0;
        while t < 1000.0 {
            state = motion::step(state.value, state.velocity, 100.0, 1600.0, 1.0, 4.0);
            assert!(state.value <= 100.0001);
            t += 4.0;
        }
    }

    #[test]
    fn step_is_frame_rate_independent() {
        let coarse = motion::step(0.0, 500.0, 100.0, 850.0, 0.65, 64.0);
        let mut fine = SpringState {
            value: 0.0,
            velocity: 500.0,
        };
        for _ in 0..16 {
            fine = motion::step(fine.value, fine.velocity, 100.0, 850.0, 0.65, 4.0);
        }
        assert_fuzzy(coarse.value, fine.value, 0.001);
        assert_fuzzy(coarse.velocity, fine.velocity, 0.01);
    }

    #[test]
    fn velocity() {
        let sample = |t, x, y| Sample { t, x, y };
        let samples = [
            sample(0.0, 0.0, 0.0),
            sample(10.0, 5.0, -10.0),
            sample(20.0, 10.0, -20.0),
        ];
        let v = motion::velocity(&samples, 80.0);
        assert_fuzzy(v.x, 0.5, 0.0001);
        assert_fuzzy(v.y, -1.0, 0.0001);
        assert_close(motion::velocity(&samples[..1], 80.0).x, 0.0);
    }

    #[test]
    fn dismiss_thresholds() {
        // Half way out commits; less does not.
        assert!(motion::dismiss_commits(-160.0, 0.0, 300.0, 1.0));
        assert!(!motion::dismiss_commits(-140.0, 0.0, 300.0, 1.0));
        // A fling up commits early; one down keeps the card even far out.
        assert!(motion::dismiss_commits(-20.0, -1.5, 300.0, 1.0));
        assert!(!motion::dismiss_commits(-200.0, 1.5, 300.0, 1.0));
        // The threshold is in dp.
        assert!(!motion::dismiss_commits(-20.0, -1.5, 300.0, 2.0));
    }

    #[test]
    fn drag_down_resists() {
        assert_close(motion::dismiss_drag(-50.0, 1.0), -50.0);
        assert!(motion::dismiss_drag(500.0, 1.0) < 25.0);
        assert!(motion::dismiss_drag(10.0, 1.0) > 0.0);
    }

    // A carried window let go: onto the desk under it; thrown sideways onto the next desk that way; raised half of the
    // way out or flung up, closed; else back.
    #[test]
    fn carry_outcome() {
        let still = Point::new(0.0, 0.0);
        let v = Point::new;
        let outcome = |over, velocity: &Point, rise, dp, can_throw| {
            motion::carry_outcome(over, velocity, rise, 1000.0, dp, 10.0, can_throw)
        };
        // Over a desk, it goes there whatever the hand did.
        assert_eq!(
            outcome(Some(2), &v(0.0, -5.0), 900.0, 1.0, true),
            CarryOutcome::Move
        );
        // Thrown sideways faster than 1 dp per ms, more sideways than up.
        assert_eq!(
            outcome(None, &v(1.5, -0.5), 0.0, 1.0, true),
            CarryOutcome::Throw
        );
        assert_eq!(
            outcome(None, &v(-3.0, 1.0), 0.0, 2.0, true),
            CarryOutcome::Throw
        );
        // ... but not with no desk that way, nor slower than the fling speed in dp.
        assert_eq!(
            outcome(None, &v(1.5, 0.0), 0.0, 1.0, false),
            CarryOutcome::Back
        );
        assert_eq!(
            outcome(None, &v(1.5, 0.0), 0.0, 2.0, true),
            CarryOutcome::Back
        );
        // Raised half of the way out, closed; less, back.
        assert_eq!(outcome(None, &still, 501.0, 1.0, true), CarryOutcome::Close);
        assert_eq!(outcome(None, &still, 499.0, 1.0, true), CarryOutcome::Back);
        // Flung up once past the slop, closed; flung down, kept; a flick within the slop does nothing.
        assert_eq!(
            outcome(None, &v(0.0, -1.5), 40.0, 1.0, true),
            CarryOutcome::Close
        );
        assert_eq!(
            outcome(None, &v(0.0, 1.5), 600.0, 1.0, true),
            CarryOutcome::Back
        );
        assert_eq!(
            outcome(None, &v(0.0, -1.5), 5.0, 1.0, true),
            CarryOutcome::Back
        );
        // An upward fling beats a slower sideways movement.
        assert_eq!(
            outcome(None, &v(1.2, -2.0), 40.0, 1.0, true),
            CarryOutcome::Close
        );
    }

    #[test]
    fn carry_close_progress() {
        assert_close(motion::carry_close_progress(0.0, 1000.0), 0.0);
        assert_close(motion::carry_close_progress(-50.0, 1000.0), 0.0);
        assert_close(motion::carry_close_progress(250.0, 1000.0), 0.5);
        assert_close(motion::carry_close_progress(500.0, 1000.0), 1.0);
        assert_close(motion::carry_close_progress(900.0, 1000.0), 1.0);
        assert_close(motion::carry_close_progress(100.0, 0.0), 0.0);
    }
}
