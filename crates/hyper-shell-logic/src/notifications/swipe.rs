// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/swipe.js
// See LICENSES/Apache-2.0.txt.
// The numbers and the rule are Android's (AOSP android17-qpr2-release, SystemUI SwipeHelper.java).

// When a swipe on a notification dismisses it. Pure logic; the numbers and the rule are Android's
// (SystemUI SwipeHelper.java): the notification goes when it was dragged further than 0.6 of its width, or flung in
// the direction it moved faster than 500 dp/s; otherwise it springs back.

pub const FAR_FRACTION: f64 = 0.6;
pub const ESCAPE_VELOCITY_DP: f64 = 500.0;
pub const MAX_VELOCITY_DP: f64 = 4000.0;
pub const DEFAULT_ESCAPE_MS: f64 = 200.0;
pub const MAX_ESCAPE_MS: f64 = 400.0;

// translation: how far the notification was dragged (dp, signed); velocity: how fast it moved when let go (dp/s,
// signed); size: its width (dp) for a sideways swipe or its height for a swipe up.
pub fn should_dismiss(translation: f64, velocity: f64, size: f64) -> bool {
    let far = translation.abs() > FAR_FRACTION * size;
    let fast = velocity.abs() > ESCAPE_VELOCITY_DP && (velocity > 0.0) == (translation > 0.0);
    far || fast
}

// How long the notification takes to leave: as long as its speed needs for the way left, at most 400 ms, 200 ms when
// it was let go without speed (SwipeHelper.dismissChild).
pub fn escape_duration(distance: f64, velocity: f64) -> f64 {
    if velocity == 0.0 || velocity.is_nan() {
        return DEFAULT_ESCAPE_MS;
    }
    MAX_ESCAPE_MS.min(distance.abs() * 1000.0 / velocity.abs())
}

// A velocity the way Android caps it.
pub fn clamp_velocity(velocity: f64) -> f64 {
    (-MAX_VELOCITY_DP).max(MAX_VELOCITY_DP.min(velocity))
}

// The side a swipe leaves to: the way the notification was dragged, or flung when it sits still.
pub fn direction(translation: f64, velocity: f64) -> i32 {
    if translation != 0.0 {
        return if translation > 0.0 { 1 } else { -1 };
    }
    if velocity >= 0.0 { 1 } else { -1 }
}

#[cfg(test)]
mod tests {
    use super as swipe;
    use crate::test_util::assert_close;

    #[test]
    fn far_enough_dismisses_whatever_the_speed() {
        assert!(swipe::should_dismiss(250.0, 0.0, 400.0));
        assert!(swipe::should_dismiss(-250.0, 0.0, 400.0));
    }

    #[test]
    fn not_far_enough_springs_back() {
        assert!(!swipe::should_dismiss(200.0, 0.0, 400.0));
        assert!(!swipe::should_dismiss(240.0, 0.0, 400.0));
    }

    #[test]
    fn a_fast_fling_in_the_swiped_direction_dismisses() {
        assert!(swipe::should_dismiss(30.0, 600.0, 400.0));
        assert!(swipe::should_dismiss(-30.0, -600.0, 400.0));
    }

    #[test]
    fn a_slow_fling_does_not() {
        assert!(!swipe::should_dismiss(30.0, 400.0, 400.0));
    }

    #[test]
    fn a_fling_backwards_does_not() {
        assert!(!swipe::should_dismiss(100.0, -900.0, 400.0));
        assert!(!swipe::should_dismiss(-100.0, 900.0, 400.0));
    }

    #[test]
    fn escape_duration() {
        assert_close(swipe::escape_duration(400.0, 0.0), 200.0);
        assert_close(swipe::escape_duration(400.0, 4000.0), 100.0);
        assert_close(swipe::escape_duration(400.0, 600.0), 400.0);
        assert_close(swipe::escape_duration(-400.0, -1000.0), 400.0);
    }

    #[test]
    fn clamp_velocity() {
        assert_close(swipe::clamp_velocity(9000.0), 4000.0);
        assert_close(swipe::clamp_velocity(-9000.0), -4000.0);
        assert_close(swipe::clamp_velocity(300.0), 300.0);
    }

    #[test]
    fn direction() {
        assert_eq!(swipe::direction(40.0, -900.0), 1);
        assert_eq!(swipe::direction(-40.0, 900.0), -1);
        assert_eq!(swipe::direction(0.0, -900.0), -1);
        assert_eq!(swipe::direction(0.0, 0.0), 1);
    }
}
