// Ported from hyper-shell (Apache-2.0):
//   Modules/Navigation/gesture.js
//   tests/qml/tst_navigation_gesture.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// The thresholds and the pause detection (is_paused) are AOSP Launcher3's (quickstep OtherActivityInputConsumer,
// MotionPauseDetector and dimens.xml; copyright The Android Open Source Project, Apache License 2.0), rewritten and
// changed to fit.
//
// PORT: the gesture is a `Gesture` changed in place by `move_to` (JS `move`, a Rust keyword), `stalled` and `release`;
// a swipe's outcome is an `Outcome`, what it does an `Action`, the compositor's events `Event`s.

use crate::core::drawer::Sample;
use crate::geometry::Point;
use crate::js::string_to_number;

// What a swipe from the bottom edge means. The finger is followed the way Android's gesture navigation follows it: its
// velocity, whether it runs along the edge, whether it has paused. The thresholds and the pause detection (isPaused)
// are AOSP Launcher3's (quickstep OtherActivityInputConsumer, MotionPauseDetector and dimens.xml; copyright The Android
// Open Source Project, Apache License 2.0), rewritten in JavaScript and changed to fit. The compositor reports the
// finger's offset from where it went down (HyperDE's Hyprland, the bottomswipe event). Offsets are in dp (the caller
// converts the compositor's logical pixels), times in milliseconds.
//
// Outcomes: "previous" and "next" (along the edge, to the right and to the left, as on Android); "home" for a quick
// swipe up that never paused (AbsSwipeUpHandler.calculateEndTargetForFlingY: a fling up is HOME), which brings the
// desktop over the windows; otherwise by where the finger is: "recents" (the overview) from RELEASE_MIN_HEIGHT above
// the bottom edge up to the overview point, the travel at which the running desk has reached its place in the overview;
// beyond it the overview stays open only for a finger that rests (AbsSwipeUpHandler.calculateEndTarget: mIsMotionPaused
// gives RECENTS, anything else goes back to the running task, LAST_TASK), and otherwise, and closer to the edge,
// "none": everything springs back to the desk. A swipe up from an app never ends in all apps, as on Android, where it
// takes the home screen's place only through the all apps button or a key.

// quickstep_fling_threshold_speed: a release faster than this, in dp/ms, is a fling.
pub const FLING_SPEED: f64 = 0.5;
// A swipe up released faster than this, in dp/ms, goes home: twice Android's fling, as a release at an ordinary pace
// opens the overview here (on Android, where only a rest gives the overview, any fling up goes home).
pub const HOME_FLING_SPEED: f64 = 1.0;
// motion_pause_detector_speed_*: how slow a pausing finger is, and how fast it moves again once it has paused.
pub const PAUSE_SPEED_VERY_SLOW: f64 = 0.0285;
pub const PAUSE_SPEED_SOMEWHAT_FAST: f64 = 0.285;
pub const PAUSE_SPEED_FAST: f64 = 1.4;
pub const PAUSE_RAPID_DECELERATION: f64 = 0.6;
// motion_pause_detector_min_displacement_from_app: below this much upward travel neither a pause nor a slow swipe
// counts.
pub const MIN_UP_DISTANCE: f64 = 36.0;
// MotionPauseDetector.FORCE_PAUSE_TIMEOUT: a finger that sends no motion for this long has paused.
pub const PAUSE_TIMEOUT: f64 = 300.0;
// OtherActivityInputConsumer.OVERVIEW_MIN_DEGREES: flatter than this, the swipe runs along the edge.
pub const ALONG_EDGE_DEGREES: f64 = 15.0;
// Travel along the edge that switches windows. Android switches once its recent apps have scrolled to the next task;
// here a distance stands in for that.
pub const SWITCH_DISTANCE: f64 = 48.0;
// The samples a velocity is measured over.
pub const VELOCITY_WINDOW: f64 = 80.0;
// The bottom gesture area's height (frameworks/base NavigationBarModeGesturalOverlay, navigation_bar_gesture_height):
// a pull started this close to the bottom edge on the shell's own surfaces is the navigation gesture
// (NavigationPull.qml), as a swipe the compositor takes from its zone at the edge is.
pub const GESTURE_HEIGHT_DP: f64 = 32.0;
// config_viewConfigurationTouchSlop (and HyperDE's bottom swipe slop): how far a finger moves before it drags.
pub const TOUCH_SLOP_DP: f64 = 8.0;
// Released closer to the bottom edge than this, in dp, a swipe comes to nothing.
pub const RELEASE_MIN_HEIGHT: f64 = 10.0;
// From the open overview a swipe up goes back to the desk once it has come this share of the screen's height, or on an
// upward fling: Launcher3's NavBarToHomeTouchController, whose DECELERATE_3 (1 - (1 - x)^6) of the progress over the
// screen's height has to reach SUCCESS_TRANSITION_PROGRESS (0.5); a shorter, slower one leaves the overview open.
// PORT: `1 - Math.pow(0.5, 1 / 6)` written out (a const cannot call `powf`); a test checks it.
pub const OVERVIEW_CLOSE_FRACTION: f64 = 0.10910128185966073;
// The overview point when no overview is drawn to tell it (another overlay is open, a swipe along the edge): this much
// travel, or 60 % of the screen's height when that is less (Launcher3's launcher distance of the swipe-up gesture).
pub const FALLBACK_DISTANCE: f64 = 450.0;
pub const FALLBACK_FRACTION: f64 = 0.6;

pub fn fallback_distance(screen_height: f64) -> f64 {
    FALLBACK_DISTANCE.min(1.0_f64.max(screen_height) * FALLBACK_FRACTION)
}

/// What a swipe ends in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Previous,
    Next,
    Home,
    Recents,
    None,
}

/// A swipe from the bottom edge, followed.
#[derive(Debug, Clone, PartialEq)]
pub struct Gesture {
    pub samples: Vec<Sample>,
    pub dx: f64,
    pub dy: f64,
    pub paused: bool,
    pub ever_paused: bool,
    pub previous_velocity: Option<f64>,
    pub along_edge: bool,
}

pub fn create() -> Gesture {
    Gesture {
        samples: Vec::new(),
        dx: 0.0,
        dy: 0.0,
        paused: false,
        ever_paused: false,
        previous_velocity: None,
        along_edge: true,
    }
}

pub fn velocity(state: &Gesture) -> Point {
    let samples = &state.samples;
    if samples.len() < 2 {
        return Point::new(0.0, 0.0);
    }
    let last = samples[samples.len() - 1];
    let mut first = samples[samples.len() - 2];
    let mut i = samples.len() as isize - 3;
    while i >= 0 && last.t - samples[i as usize].t <= VELOCITY_WINDOW {
        first = samples[i as usize];
        i -= 1;
    }
    let dt = last.t - first.t;
    if dt <= 0.0 {
        return Point::new(0.0, 0.0);
    }
    Point::new((last.x - first.x) / dt, (last.y - first.y) / dt)
}

pub fn pause_allowed(state: &Gesture) -> bool {
    -state.dy >= MIN_UP_DISTANCE && !state.along_edge
}

pub fn switching(state: &Gesture) -> bool {
    state.along_edge && state.dx.abs() >= SWITCH_DISTANCE
}

pub fn side(dx: f64) -> Outcome {
    if dx > 0.0 {
        Outcome::Previous
    } else {
        Outcome::Next
    }
}

pub fn is_paused(state: &Gesture, velocity: f64, previous_velocity: f64) -> bool {
    let speed = velocity.abs();
    let previous_speed = previous_velocity.abs();
    if state.paused {
        return speed < PAUSE_SPEED_FAST || previous_speed < PAUSE_SPEED_FAST;
    }
    if (velocity < 0.0) != (previous_velocity < 0.0) {
        return false;
    }
    if speed < PAUSE_SPEED_VERY_SLOW && previous_speed < PAUSE_SPEED_VERY_SLOW {
        return true;
    }
    // The first pause comes sooner: a sharp slowdown short of a fast swipe counts as well.
    !state.ever_paused
        && speed < previous_speed * PAUSE_RAPID_DECELERATION
        && speed < PAUSE_SPEED_SOMEWHAT_FAST
}

// JS `move`.
pub fn move_to(state: &mut Gesture, time: f64, dx: f64, dy: f64) {
    state.samples.push(Sample {
        t: time,
        x: dx,
        y: dy,
    });
    while state.samples.len() > 2 && time - state.samples[0].t > VELOCITY_WINDOW * 2.0 {
        state.samples.remove(0);
    }
    state.dx = dx;
    state.dy = dy;
    // Flat either way: what decides a release is where the finger is, so a finger back below where it went down is
    // no swipe along the edge (Android counts any way down as one).
    state.along_edge =
        dy.abs().atan2(dx.abs()) * 180.0 / std::f64::consts::PI <= ALONG_EDGE_DEGREES;

    let vy = velocity(state).y;
    if !pause_allowed(state) {
        state.paused = false;
    } else if let Some(previous) = state.previous_velocity {
        state.paused = is_paused(state, vy, previous);
        if state.paused {
            state.ever_paused = true;
        }
    }
    state.previous_velocity = Some(vy);
}

// The finger sent no motion for PAUSE_TIMEOUT.
pub fn stalled(state: &mut Gesture) {
    if !pause_allowed(state) {
        return;
    }
    state.paused = true;
    state.ever_paused = true;
}

// What lifting the finger now would do, heightAboveEdge above the bottom edge; overviewDistance is the travel up to
// which a release opens the overview without a rest (Navigation.qml passes Launcher3's launcher distance,
// fallbackDistance), overviewOpen whether the overview is open on the screen (a swipe up from it goes back to the desk
// once past OVERVIEW_CLOSE_FRACTION of screenHeight, in dp, as RecentsView.startHome does), screenHeight the screen's
// height in dp.
//
// PORT: `screen_height` is JS `screenHeight`, which may be undefined (`?? 0`): `None` here.
pub fn predicted(
    state: &Gesture,
    height_above_edge: f64,
    overview_distance: f64,
    overview_open: bool,
    screen_height: Option<f64>,
) -> Outcome {
    if state.along_edge {
        return if switching(state) {
            side(state.dx)
        } else {
            Outcome::None
        };
    }
    if height_above_edge < RELEASE_MIN_HEIGHT {
        return Outcome::None;
    }
    // A swipe up shorter than the pause slop comes to nothing, wherever it started: a finger put on the handle or in the
    // compositor's zone is already above the edge (AbsSwipeUpHandler gives the last task below the motion pause
    // detector's minimum displacement, mCanSlowSwipeGoHome and setDisallowPause in OtherActivityInputConsumer).
    if -state.dy < MIN_UP_DISTANCE {
        return Outcome::None;
    }
    if overview_open {
        return if -state.dy >= OVERVIEW_CLOSE_FRACTION * 1.0_f64.max(screen_height.unwrap_or(0.0)) {
            Outcome::Recents
        } else {
            Outcome::None
        };
    }
    if -state.dy < overview_distance {
        return Outcome::Recents;
    }
    // Beyond it, where a swipe from an app goes home in Launcher3 (and opened all apps here before), the overview stays
    // only if the finger has paused, which is when the other desks came in (mHasMotionEverBeenPaused, the agreed rule:
    // what shows is what stays); a swipe that never paused springs back to the desk and opens nothing.
    // AbsSwipeUpHandler itself asks mIsMotionPaused at the lift, so there a paused finger flung on goes home.
    if state.ever_paused {
        Outcome::Recents
    } else {
        Outcome::None
    }
}

// The finger lifted at (dx, dy), heightAboveEdge above the bottom edge (screenHeight as for predicted).
#[allow(
    clippy::too_many_arguments,
    reason = "the JS function's parameters, one for one"
)]
pub fn release(
    state: &mut Gesture,
    time: f64,
    dx: f64,
    dy: f64,
    height_above_edge: f64,
    overview_distance: f64,
    overview_open: bool,
    screen_height: Option<f64>,
) -> Outcome {
    move_to(state, time, dx, dy);
    // A quick flick along the edge switches windows short of the full distance, as on Android.
    let v = velocity(state);
    if state.along_edge && v.x.abs() > FLING_SPEED && dx.abs() >= SWITCH_DISTANCE / 2.0 {
        return side(dx);
    }
    // A quick swipe up goes home, past the slop and never paused: once the other desks came in, what shows stays, the
    // overview. From the overview a swipe up goes back to the desk, as before.
    if !state.along_edge
        && !overview_open
        && !state.ever_paused
        && -v.y > HOME_FLING_SPEED
        && height_above_edge >= RELEASE_MIN_HEIGHT
    {
        return Outcome::Home;
    }
    // From the overview an upward fling goes back to the desk at any length (NavBarToHomeTouchController).
    if !state.along_edge
        && overview_open
        && -v.y > FLING_SPEED
        && height_above_edge >= RELEASE_MIN_HEIGHT
    {
        return Outcome::Recents;
    }
    predicted(
        state,
        height_above_edge,
        overview_distance,
        overview_open,
        screen_height,
    )
}

// Whether the overview's running desk follows the finger (AbsSwipeUpHandler's live tile): the swipe goes up, not along
// the edge.
pub fn follows_overview(state: &Gesture) -> bool {
    !state.along_edge && state.dy < 0.0
}

// Whether the overview comes in for a swipe up now. It is held back while the swipe may still be a quick one: a quick
// swipe up goes home without the overview showing at all, as on Android, where the home screen comes over the app.
// It comes in once the finger has risen past the pause slop (MIN_UP_DISTANCE) and moves up slower than a home fling
// (HOME_FLING_SPEED), or has paused; then it stays for the rest of the swipe.
pub fn shows_overview(state: &Gesture) -> bool {
    if !follows_overview(state) || -state.dy < MIN_UP_DISTANCE {
        return false;
    }
    if state.ever_paused {
        return true;
    }
    // Its speed needs two samples: until then the swipe may still be a quick one.
    state.samples.len() >= 2 && -velocity(state).y < HOME_FLING_SPEED
}

/// What a swipe's outcome does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    OpenOverview,
    /// The previous or the next window.
    Switch,
    /// A swipe up from the overview goes home, which in desktop windowing is the desk the overview was opened from.
    CloseOverview,
    /// The desktop over the windows.
    Home,
    None,
}

// What a swipe's outcome does, given whether the overview was open on that screen when the finger went down:
// "openOverview", "switch" (the previous or the next window), "closeOverview" (a swipe up from the overview goes home,
// which in desktop windowing is the desk the overview was opened from: RecentsView.startHome returning to the desk),
// "home" (the desktop over the windows) or "none".
pub fn overview_action(outcome: Outcome, overview_open: bool) -> Action {
    match outcome {
        Outcome::Home => {
            if overview_open {
                Action::CloseOverview
            } else {
                Action::Home
            }
        }
        Outcome::Recents => {
            if overview_open {
                Action::CloseOverview
            } else {
                Action::OpenOverview
            }
        }
        Outcome::Previous | Outcome::Next => Action::Switch,
        Outcome::None => Action::None,
    }
}

/// A compositor event of the bottom swipe.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Begin {
        monitor: String,
        time: f64,
        x: f64,
        y: f64,
    },
    Move {
        time: f64,
        dx: f64,
        dy: f64,
    },
    End {
        time: f64,
        dx: f64,
        dy: f64,
    },
    Cancel,
}

// One bottomswipe event's data ("begin,MONITOR,T,X,Y", "move,T,DX,DY", "end,T,DX,DY" or "cancel") as an object:
// {kind, monitor, time, x, y, dx, dy}; null for anything else.
pub fn parse(data: &str) -> Option<Event> {
    let fields: Vec<&str> = data.split(',').collect();
    let number = |i: usize| {
        let value = fields
            .get(i)
            .map_or(f64::NAN, |field| string_to_number(field));
        if value.is_finite() { value } else { 0.0 }
    };
    match fields[0] {
        "begin" => Some(Event::Begin {
            monitor: fields.get(1).copied().unwrap_or("").to_string(),
            time: number(2),
            x: number(3),
            y: number(4),
        }),
        "move" => Some(Event::Move {
            time: number(1),
            dx: number(2),
            dy: number(3),
        }),
        "end" => Some(Event::End {
            time: number(1),
            dx: number(2),
            dy: number(3),
        }),
        "cancel" => Some(Event::Cancel),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super as gesture;
    use super::{Action, Event, Outcome};
    use crate::js::round;
    use crate::test_util::assert_close;

    // Gesture navigation: what a swipe from the bottom edge does, and the compositor's events.

    // Plays a straight swipe to (dx, dy) over ms milliseconds in steps of 16 ms and lifts the finger there; the finger
    // went down 5 dp above the bottom edge. hold_ms: how long the finger rests there, sending no motion, before it
    // lifts (the pause timer fires after 300 ms).
    fn swipe_with(
        dx: f64,
        dy: f64,
        ms: f64,
        overview: f64,
        hold_ms: f64,
        overview_open: bool,
    ) -> Outcome {
        let mut state = gesture::create();
        let steps = 1.0_f64.max(round(ms / 16.0));
        let mut i = 1.0;
        while i < steps {
            gesture::move_to(&mut state, i * 16.0, dx * i / steps, dy * i / steps);
            i += 1.0;
        }
        let mut end = steps * 16.0;
        if hold_ms != 0.0 {
            gesture::move_to(&mut state, end, dx, dy);
            if hold_ms >= gesture::PAUSE_TIMEOUT {
                gesture::stalled(&mut state);
            }
            end += hold_ms;
        }
        gesture::release(
            &mut state,
            end,
            dx,
            dy,
            5.0 - dy,
            overview,
            overview_open,
            None,
        )
    }

    fn swipe(dx: f64, dy: f64, ms: f64) -> Outcome {
        swipe_with(dx, dy, ms, 450.0, 0.0, false)
    }

    #[test]
    fn short_swipe_up_opens_recents() {
        assert_eq!(swipe(0.0, -200.0, 300.0), Outcome::Recents);
    }

    // A finger put on the handle or in the compositor's zone starts above the edge: a slow slip of it shorter than the
    // pause slop (36 dp) comes to nothing, as on Android, where it gives the last task back; a quick flick still goes home.
    #[test]
    fn short_slow_slip_from_above_the_edge_does_nothing() {
        for dy in [-12.0, -20.0, -30.0] {
            let mut state = gesture::create();
            for i in 1..=10 {
                let i = f64::from(i);
                gesture::move_to(&mut state, i * 40.0, 0.0, dy * i / 10.0);
            }
            assert_eq!(
                gesture::release(
                    &mut state,
                    440.0,
                    0.0,
                    dy,
                    30.0 - dy,
                    450.0,
                    false,
                    Some(900.0)
                ),
                Outcome::None,
                "{dy} dp from 30 dp above the edge"
            );
        }
        let mut flick = gesture::create();
        gesture::move_to(&mut flick, 8.0, 0.0, -10.0);
        gesture::move_to(&mut flick, 16.0, 0.0, -20.0);
        assert_eq!(
            gesture::release(
                &mut flick,
                24.0,
                0.0,
                -30.0,
                60.0,
                450.0,
                false,
                Some(900.0)
            ),
            Outcome::Home,
            "a quick flick of 30 dp"
        );
    }

    // From the open overview, a swipe up goes back to the desk once past about 11 % of the screen's height or on an
    // upward fling (Launcher3's NavBarToHomeTouchController); a shorter, slower one leaves the overview open.
    #[test]
    fn overview_closes_only_past_its_threshold() {
        // fuzzyCompare(OVERVIEW_CLOSE_FRACTION, 0.109, 0.001)
        assert!((gesture::OVERVIEW_CLOSE_FRACTION - 0.109).abs() <= 0.001);
        let slow = |dy: f64| {
            let mut state = gesture::create();
            for i in 1..=20 {
                let i = f64::from(i);
                gesture::move_to(&mut state, i * 50.0, 0.0, dy * i / 20.0);
            }
            gesture::release(
                &mut state,
                1050.0,
                0.0,
                dy,
                5.0 - dy,
                450.0,
                true,
                Some(900.0),
            )
        };
        assert_eq!(slow(-60.0), Outcome::None, "60 dp of a 900 dp screen");
        assert_eq!(slow(-120.0), Outcome::Recents, "120 dp");
        let mut flick = gesture::create();
        gesture::move_to(&mut flick, 16.0, 0.0, -20.0);
        gesture::move_to(&mut flick, 32.0, 0.0, -45.0);
        assert_eq!(
            gesture::release(&mut flick, 48.0, 0.0, -60.0, 65.0, 450.0, true, Some(900.0)),
            Outcome::Recents,
            "an upward fling at any length"
        );
        assert_eq!(
            gesture::overview_action(Outcome::Recents, true),
            Action::CloseOverview
        );
    }

    // The written-out constant is gesture.js's `1 - Math.pow(0.5, 1 / 6)`.
    #[test]
    fn overview_close_fraction_is_written_out_exactly() {
        assert_eq!(
            gesture::OVERVIEW_CLOSE_FRACTION,
            1.0 - 0.5_f64.powf(1.0 / 6.0)
        );
    }

    #[test]
    fn swipe_up_never_ends_in_all_apps() {
        // Past the overview point and still moving slowly, everything springs back to the desk; no outcome opens all
        // apps.
        assert_eq!(swipe(0.0, -500.0, 600.0), Outcome::None);
        assert_eq!(swipe(0.0, -900.0, 1000.0), Outcome::None);
        // A rest that began only after the point has been passed keeps it open.
        assert_eq!(
            swipe_with(0.0, -500.0, 300.0, 450.0, 400.0, false),
            Outcome::Recents
        );
        for dy in [-60.0, -200.0, -440.0, -460.0, -700.0] {
            for ms in [100.0, 300.0, 1200.0] {
                for hold in [0.0, 400.0] {
                    let outcome = swipe_with(0.0, dy, ms, 450.0, hold, false);
                    assert!(
                        [Outcome::Recents, Outcome::None, Outcome::Home].contains(&outcome),
                        "{dy} {ms} {hold}: {outcome:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn past_the_overview_point_keeps_the_overview_only_for_a_resting_finger() {
        // Just short of the point a release opens the overview, moving or not (at an ordinary pace).
        assert_eq!(swipe(0.0, -440.0, 600.0), Outcome::Recents);
        // Beyond it, only a finger that has stopped.
        assert_eq!(swipe(0.0, -460.0, 600.0), Outcome::None);
        assert_eq!(
            swipe_with(0.0, -460.0, 300.0, 450.0, 400.0, false),
            Outcome::Recents
        );
        // The point is the overview's own where it draws one.
        assert_eq!(
            swipe_with(0.0, -300.0, 600.0, 250.0, 0.0, false),
            Outcome::None
        );
        assert_eq!(
            swipe_with(0.0, -300.0, 300.0, 250.0, 400.0, false),
            Outcome::Recents
        );
        assert_eq!(
            swipe_with(0.0, -300.0, 600.0, 350.0, 0.0, false),
            Outcome::Recents
        );
    }

    #[test]
    fn quick_swipe_up_goes_home() {
        // Faster than HOME_FLING_SPEED (1 dp/ms) at the lift, short of the overview point or beyond it.
        assert_eq!(swipe(0.0, -200.0, 100.0), Outcome::Home);
        assert_eq!(swipe(0.0, -600.0, 300.0), Outcome::Home);
        // At an ordinary pace a short swipe still opens the overview.
        assert_eq!(swipe(0.0, -200.0, 300.0), Outcome::Recents);
        // A finger that rested has the overview, however it lifts; one barely off the edge does nothing.
        assert_eq!(
            swipe_with(0.0, -500.0, 300.0, 450.0, 400.0, false),
            Outcome::Recents
        );
        let mut state = gesture::create();
        gesture::move_to(&mut state, 16.0, 0.0, -1.0);
        assert_eq!(
            gesture::release(&mut state, 20.0, 0.0, -2.0, 5.0 + 2.0, 450.0, false, None),
            Outcome::None
        );
        // From the open overview a quick swipe up goes back to the desk, as any swipe up does.
        assert_eq!(
            swipe_with(0.0, -300.0, 100.0, 450.0, 0.0, true),
            Outcome::Recents
        );
    }

    // A quick swipe up never brings the overview in on its way: it goes home with nothing else showing.
    #[test]
    fn quick_swipe_up_never_shows_the_overview() {
        let mut state = gesture::create();
        let mut shown = false;
        for i in 1..=6 {
            let i = f64::from(i);
            gesture::move_to(&mut state, i * 16.0, 0.0, -40.0 * i);
            shown = shown || gesture::shows_overview(&state);
        }
        assert!(!shown);
        assert_eq!(
            gesture::release(
                &mut state,
                7.0 * 16.0,
                0.0,
                -280.0,
                5.0 + 280.0,
                450.0,
                false,
                None
            ),
            Outcome::Home
        );
    }

    // A swipe up at an ordinary pace brings the overview in past the pause slop, not before.
    #[test]
    fn slow_swipe_up_shows_the_overview() {
        let mut state = gesture::create();
        gesture::move_to(&mut state, 16.0, 0.0, -8.0);
        gesture::move_to(&mut state, 32.0, 0.0, -16.0);
        assert!(!gesture::shows_overview(&state));
        for i in 3..=10 {
            let i = f64::from(i);
            gesture::move_to(&mut state, i * 16.0, 0.0, -8.0 * i);
        }
        assert!(gesture::shows_overview(&state));
    }

    // A finger that rested brings the overview in, and the overview stays when it moves fast again.
    #[test]
    fn resting_finger_shows_the_overview() {
        let mut state = gesture::create();
        let mut t = 0.0;
        let mut y = 0.0;
        for _ in 0..4 {
            t += 16.0;
            y -= 40.0;
            gesture::move_to(&mut state, t, 0.0, y);
        }
        assert!(!gesture::shows_overview(&state));
        gesture::stalled(&mut state);
        assert!(gesture::shows_overview(&state));
        t += 16.0;
        y -= 60.0;
        gesture::move_to(&mut state, t, 0.0, y);
        assert!(gesture::shows_overview(&state));
    }

    #[test]
    fn moving_fast_after_a_pause_keeps_the_overview() {
        // The finger rested, the other desks came in, then it flung on past the point: the overview that showed stays.
        let mut state = gesture::create();
        let mut t = 0.0;
        let mut y = 0.0;
        for _ in 0..6 {
            t += 16.0;
            y -= 12.0;
            gesture::move_to(&mut state, t, 0.0, y);
        }
        gesture::stalled(&mut state);
        assert!(state.paused);
        for _ in 0..12 {
            t += 16.0;
            y -= 36.0;
            gesture::move_to(&mut state, t, 0.0, y);
        }
        assert!(!state.paused);
        assert!(state.ever_paused);
        assert_eq!(
            gesture::release(
                &mut state,
                t + 16.0,
                0.0,
                y - 36.0,
                5.0 - y + 36.0,
                450.0,
                false,
                None
            ),
            Outcome::Recents
        );
    }

    #[test]
    fn from_the_open_overview_a_swipe_up_goes_back_to_the_desk() {
        // Wherever it ends: the outcome closes the overview, it never opens all apps.
        assert_eq!(
            swipe_with(0.0, -300.0, 300.0, 450.0, 0.0, true),
            Outcome::Recents
        );
        assert_eq!(
            swipe_with(0.0, -700.0, 300.0, 450.0, 0.0, true),
            Outcome::Recents
        );
        assert_eq!(
            gesture::overview_action(Outcome::Recents, true),
            Action::CloseOverview
        );
    }

    #[test]
    fn fallback_distance_follows_the_screen() {
        assert_close(gesture::fallback_distance(1000.0), 450.0);
        assert_close(gesture::fallback_distance(500.0), 300.0);
        assert_eq!(
            swipe_with(
                0.0,
                -320.0,
                600.0,
                gesture::fallback_distance(500.0),
                0.0,
                false
            ),
            Outcome::None
        );
        assert_eq!(
            swipe_with(
                0.0,
                -280.0,
                600.0,
                gesture::fallback_distance(500.0),
                0.0,
                false
            ),
            Outcome::Recents
        );
    }

    #[test]
    fn released_near_the_edge_does_nothing() {
        let mut state = gesture::create();
        gesture::move_to(&mut state, 16.0, 0.0, -40.0);
        assert_eq!(
            gesture::release(&mut state, 32.0, 0.0, -2.0, 5.0 + 2.0, 450.0, false, None),
            Outcome::None
        );
    }

    #[test]
    fn along_the_edge_switches_windows() {
        // Slowly, the full distance: to the right the previous window, to the left the next.
        assert_eq!(swipe(120.0, -10.0, 1200.0), Outcome::Previous);
        assert_eq!(swipe(-120.0, -10.0, 1200.0), Outcome::Next);
        // Too short and slow: nothing.
        assert_eq!(swipe(30.0, 0.0, 1200.0), Outcome::None);
    }

    #[test]
    fn quick_flick_along_the_edge() {
        // Half the distance is enough when flung.
        assert_eq!(swipe(30.0, 0.0, 40.0), Outcome::Previous);
    }

    #[test]
    fn steep_swipe_is_not_along_the_edge() {
        // 20 degrees up from the edge is no longer along it.
        assert_eq!(swipe(100.0, -40.0, 300.0), Outcome::Recents);
    }

    #[test]
    fn pause_after_rising_is_detected() {
        let mut state = gesture::create();
        let mut t = 0.0;
        for i in 1..=10 {
            t += 16.0;
            gesture::move_to(&mut state, t, 0.0, -12.0 * f64::from(i));
        }
        assert!(!state.paused);
        // The finger stops sending motion: a pause.
        gesture::stalled(&mut state);
        assert!(state.paused);
        assert_eq!(
            gesture::predicted(&state, 125.0, 450.0, false, None),
            Outcome::Recents
        );
    }

    #[test]
    fn no_pause_close_to_the_edge() {
        let mut state = gesture::create();
        gesture::move_to(&mut state, 16.0, 0.0, -10.0);
        gesture::stalled(&mut state);
        assert!(!state.paused);
    }

    #[test]
    fn slowdown_counts_as_pause() {
        let mut state = gesture::create();
        let mut y = 0.0;
        let mut t = 0.0;
        // Fast up, then nearly still.
        for _ in 0..8 {
            t += 16.0;
            y -= 20.0;
            gesture::move_to(&mut state, t, 0.0, y);
        }
        for _ in 0..8 {
            t += 16.0;
            y -= 0.2;
            gesture::move_to(&mut state, t, 0.0, y);
        }
        assert!(state.ever_paused);
    }

    #[test]
    fn overview_follows_an_upward_swipe() {
        let mut state = gesture::create();
        gesture::move_to(&mut state, 16.0, 2.0, -30.0);
        assert!(gesture::follows_overview(&state));
        // Along the edge, the desk does not follow.
        gesture::move_to(&mut state, 32.0, 80.0, -5.0);
        assert!(!gesture::follows_overview(&state));
    }

    #[test]
    fn overview_actions() {
        assert_eq!(
            gesture::overview_action(Outcome::Recents, false),
            Action::OpenOverview
        );
        assert_eq!(gesture::overview_action(Outcome::Home, false), Action::Home);
        assert_eq!(
            gesture::overview_action(Outcome::Previous, false),
            Action::Switch
        );
        assert_eq!(
            gesture::overview_action(Outcome::Next, true),
            Action::Switch
        );
        assert_eq!(gesture::overview_action(Outcome::None, false), Action::None);
        // From an open overview, a swipe up goes back to the desk.
        assert_eq!(
            gesture::overview_action(Outcome::Recents, true),
            Action::CloseOverview
        );
        assert_eq!(
            gesture::overview_action(Outcome::Home, true),
            Action::CloseOverview
        );
        assert_eq!(gesture::overview_action(Outcome::None, true), Action::None);
    }

    #[test]
    fn parse() {
        assert_eq!(
            gesture::parse("begin,eDP-1,100,960,1072"),
            Some(Event::Begin {
                monitor: "eDP-1".to_string(),
                time: 100.0,
                x: 960.0,
                y: 1072.0
            })
        );
        assert_eq!(
            gesture::parse("move,16,0,-40"),
            Some(Event::Move {
                time: 16.0,
                dx: 0.0,
                dy: -40.0
            })
        );
        assert!(matches!(
            gesture::parse("end,200,3,-160"),
            Some(Event::End { dy, .. }) if dy == -160.0
        ));
        assert_eq!(gesture::parse("cancel"), Some(Event::Cancel));
        assert_eq!(gesture::parse("bogus"), None);
        assert!(matches!(
            gesture::parse("move,x,y,z"),
            Some(Event::Move { dx, .. }) if dx == 0.0
        ));
    }
}
