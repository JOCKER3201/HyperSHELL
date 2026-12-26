// Ported from hyper-shell (Apache-2.0):
//   Modules/Wallpaper/shadePull.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: the pull is a `ShadePull` struct changed in place by `press`, `move_to`, `release` and `cancel`.

use crate::core::drawer::{self, Axis, Sample};

// A drag down on the desktop pulls the shade, as a swipe down on Android's home screen opens the notification shade
// (Launcher3, AOSP android17-qpr2-release: quickstep/src/com/android/launcher3/uioverrides/touchcontrollers/
// StatusBarTouchController.java). It takes the finger only on the plain desktop (the launcher in its normal state),
// once it has gone down past twice the touch slop, which keeps taps out, and further down than across; a finger that
// first goes across further than that slop is not a pull. From then on the shade follows the finger one to one, past
// the slop. Lengths are logical pixels and times milliseconds.

// StatusBarTouchController's slop: twice ViewConfiguration.TOUCH_SLOP (Drawer.TOUCH_SLOP_DP), "to guard against taps".
pub const SLOP_DP: f64 = 2.0 * drawer::TOUCH_SLOP_DP;

/// A pull of the shade by a finger.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadePull {
    pub slop: f64,
    pub pressed: bool,
    pub pulling: bool,
    pub start_x: f64,
    pub start_y: f64,
    pub samples: Vec<Sample>,
}

pub fn create(slop: f64) -> ShadePull {
    ShadePull {
        slop,
        pressed: false,
        pulling: false,
        start_x: 0.0,
        start_y: 0.0,
        samples: Vec::new(),
    }
}

// The finger went down at (x, y) at t; allowed: whether the desktop may pull the shade now.
pub fn press(pull: &mut ShadePull, x: f64, y: f64, t: f64, allowed: bool) {
    pull.pressed = allowed;
    pull.pulling = false;
    pull.start_x = x;
    pull.start_y = y;
    pull.samples = if allowed {
        drawer::add_sample(&[], t, x, y)
    } else {
        Vec::new()
    };
}

/// A step of the pull that has started: `begin` on the move that starts it, `distance` how far down the finger has
/// come past the slop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PullStep {
    pub begin: bool,
    pub distance: f64,
}

// The finger moved to (x, y) at t. Before the pull starts returns null, checked again at every move until the finger
// has gone across past the slop; from then on { begin: true on the move that starts it, distance: how far down the
// finger has come past the slop }.
pub fn move_to(pull: &mut ShadePull, x: f64, y: f64, t: f64) -> Option<PullStep> {
    if !pull.pressed {
        return None;
    }
    pull.samples = drawer::add_sample(&pull.samples, t, x, y);
    let dx = x - pull.start_x;
    let dy = y - pull.start_y;
    let mut begin = false;
    if !pull.pulling {
        if !(dy > pull.slop && dy > dx.abs()) {
            if dx.abs() > pull.slop {
                pull.pressed = false;
            }
            return None;
        }
        pull.pulling = true;
        begin = true;
    }
    Some(PullStep {
        begin,
        distance: (dy - pull.slop).max(0.0),
    })
}

/// How a pull ended: whether it pulled the shade, and its velocity downwards, pixels per ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PullEnd {
    pub pulled: bool,
    pub velocity: f64,
}

// The finger lifted at (x, y) at t: { pulled: whether it pulled the shade, velocity: downwards, pixels per ms }.
pub fn release(pull: &mut ShadePull, x: f64, y: f64, t: f64) -> PullEnd {
    if pull.pressed {
        pull.samples = drawer::add_sample(&pull.samples, t, x, y);
    }
    cancel(pull)
}

// The pull ends without a release of its own (the touch was cancelled, or all apps took the finger).
pub fn cancel(pull: &mut ShadePull) -> PullEnd {
    let pulled = pull.pressed && pull.pulling;
    let result = PullEnd {
        pulled,
        velocity: if pulled {
            drawer::velocity(&pull.samples, Axis::Y)
        } else {
            0.0
        },
    };
    pull.pressed = false;
    pull.pulling = false;
    result
}

#[cfg(test)]
mod tests {
    use super as shade_pull;
    use crate::test_util::assert_close;

    #[test]
    fn slop_is_twice_the_touch_slop() {
        assert_close(shade_pull::SLOP_DP, 16.0);
    }

    #[test]
    fn a_drag_down_starts_past_the_slop_and_follows_from_there() {
        let mut pull = shade_pull::create(16.0);
        shade_pull::press(&mut pull, 100.0, 100.0, 0.0, true);
        assert_eq!(
            shade_pull::move_to(&mut pull, 102.0, 110.0, 16.0),
            None,
            "within the slop"
        );
        assert_eq!(
            shade_pull::move_to(&mut pull, 102.0, 116.0, 32.0),
            None,
            "at the slop, not past it"
        );
        let step = shade_pull::move_to(&mut pull, 103.0, 120.0, 48.0).unwrap();
        assert!(step.begin);
        assert_close(step.distance, 4.0);
        let next = shade_pull::move_to(&mut pull, 104.0, 160.0, 64.0).unwrap();
        assert!(!next.begin);
        assert_close(next.distance, 44.0);
        // Never above where it started.
        assert_close(
            shade_pull::move_to(&mut pull, 104.0, 90.0, 80.0)
                .unwrap()
                .distance,
            0.0,
        );
    }

    #[test]
    fn more_across_than_down_is_no_pull() {
        let mut pull = shade_pull::create(16.0);
        shade_pull::press(&mut pull, 100.0, 100.0, 0.0, true);
        assert_eq!(
            shade_pull::move_to(&mut pull, 120.0, 118.0, 16.0),
            None,
            "further across than down"
        );
        assert_eq!(
            shade_pull::move_to(&mut pull, 121.0, 200.0, 32.0),
            None,
            "gone across past the slop first: no pull for this finger"
        );
        assert!(!shade_pull::release(&mut pull, 121.0, 220.0, 48.0).pulled);
    }

    #[test]
    fn up_is_no_pull() {
        let mut pull = shade_pull::create(16.0);
        shade_pull::press(&mut pull, 100.0, 300.0, 0.0, true);
        assert_eq!(shade_pull::move_to(&mut pull, 100.0, 200.0, 16.0), None);
        assert!(!shade_pull::release(&mut pull, 100.0, 150.0, 32.0).pulled);
    }

    #[test]
    fn not_allowed_never_pulls() {
        let mut pull = shade_pull::create(16.0);
        shade_pull::press(&mut pull, 100.0, 100.0, 0.0, false);
        assert_eq!(shade_pull::move_to(&mut pull, 100.0, 300.0, 16.0), None);
        assert!(!shade_pull::release(&mut pull, 100.0, 300.0, 32.0).pulled);
    }

    #[test]
    fn release_gives_the_downward_velocity() {
        let mut pull = shade_pull::create(16.0);
        shade_pull::press(&mut pull, 100.0, 100.0, 0.0, true);
        let mut t = 10.0;
        while t <= 80.0 {
            shade_pull::move_to(&mut pull, 100.0, 100.0 + 2.0 * t, t);
            t += 10.0;
        }
        let end = shade_pull::release(&mut pull, 100.0, 280.0, 90.0);
        assert!(end.pulled);
        assert!((end.velocity - 2.0).abs() <= 1e-6);
        assert_eq!(
            shade_pull::move_to(&mut pull, 100.0, 400.0, 100.0),
            None,
            "released"
        );
    }

    #[test]
    fn cancel_ends_the_pull() {
        let mut pull = shade_pull::create(16.0);
        shade_pull::press(&mut pull, 100.0, 100.0, 0.0, true);
        shade_pull::move_to(&mut pull, 100.0, 150.0, 16.0);
        assert!(shade_pull::cancel(&mut pull).pulled);
        assert_eq!(shade_pull::move_to(&mut pull, 100.0, 200.0, 32.0), None);
    }
}
