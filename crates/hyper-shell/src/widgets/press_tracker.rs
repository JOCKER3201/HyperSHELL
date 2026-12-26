// Ported from hyper-shell (Apache-2.0):
//   Widgets/PressTracker.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the state follows hyper-shell-logic's `drag_motion` constants; the three QML Timers are `hypertk::Timer`s; the
// internal `PressState` object is a set of private props.
//
// Owner: shell-surfaces.

use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::geometry::Point;
use hypertk::{Memo, Prop, Signal, Timer};

/// `PressState`: what one press has done so far.
struct PressState {
    pressed: Prop<bool>,
    held: Prop<bool>,
    flashing: Prop<bool>,
    touch: Prop<bool>,
    long_pressed: Prop<bool>,
    beyond_slop: Prop<bool>,
    press_position: Prop<Point>,
}

// Some members are read only by later phases (P2, P3) and the tests.
/// One press on an icon, from down to up, as Android's View and Launcher3's CheckLongPressHelper follow it: a finger's
/// press shows only once it has rested `tap_timeout_ms` (held), a pointer's at once; a finger resting `long_press_ms`
/// is a long press; a move past `slop` ends both; a release within the slop before the long press is a tap, and a
/// finger's tap that never showed its press shows it for `pressed_state_ms` (`press_shown`). The surface that owns the
/// icons feeds it from its window-level pointer and from the dev player alike; positions in one coordinate system
/// (usually the screen's logical px), times in ms.
#[allow(dead_code)]
pub struct PressTracker {
    /// `slop`: ViewConfiguration.TOUCH_SLOP in px (set it to `profile.dp(8)`), default 8.
    pub slop: Prop<f64>,
    /// `longPressMs` (`drag_motion::LONG_PRESS_MS`, 375).
    pub long_press_ms: Prop<f64>,
    /// `tapTimeoutMs` (100).
    pub tap_timeout_ms: Prop<f64>,
    /// `pressedStateMs` (64).
    pub pressed_state_ms: Prop<f64>,
    /// Down and not yet up or cancelled.
    pub pressed: Memo<bool>,
    /// The press may show.
    pub held: Memo<bool>,
    /// What an icon shows as pressed.
    pub press_shown: Memo<bool>,
    pub touch: Memo<bool>,
    pub press_position: Memo<Point>,
    /// The long press fired during this press.
    pub long_pressed: Memo<bool>,
    /// The point has gone past the slop during this press.
    pub beyond_slop: Memo<bool>,
    /// `pressedAt(x, y)`.
    pub pressed_at: Signal<(f64, f64)>,
    /// `longPress(x, y)`: a finger rested `long_press_ms` within the slop.
    pub long_press: Signal<(f64, f64)>,
    /// `tap(x, y)`.
    pub tap: Signal<(f64, f64)>,
    /// `moved(x, y, t)`.
    pub moved: Signal<(f64, f64, f64)>,
    /// `released(x, y, t)`.
    pub released: Signal<(f64, f64, f64)>,
    /// `cancelled`.
    pub cancelled: Signal<()>,
    internal: PressState,
    tap_timeout: Timer,
    long_press_timer: Timer,
    flash: Timer,
}

/// A QML `int` interval in ms as a timer's interval.
fn interval(ms: f64) -> Duration {
    Duration::from_millis(ms.max(0.0) as u64)
}

impl PressTracker {
    pub fn new() -> Rc<PressTracker> {
        let internal = PressState {
            pressed: Prop::new(false),
            held: Prop::new(false),
            flashing: Prop::new(false),
            touch: Prop::new(false),
            long_pressed: Prop::new(false),
            beyond_slop: Prop::new(false),
            press_position: Prop::new(Point::new(0.0, 0.0)),
        };
        let slop = Prop::new(8.0);
        let long_press_ms = Prop::new(drag_motion::LONG_PRESS_MS);
        let tap_timeout_ms = Prop::new(drag_motion::TAP_TIMEOUT_MS);
        let pressed_state_ms = Prop::new(drag_motion::PRESSED_STATE_MS);
        let tap_timeout = Timer::new();
        {
            let ms = tap_timeout_ms.clone();
            tap_timeout.interval.bind(move || interval(ms.get()));
        }
        let long_press_timer = Timer::new();
        {
            let ms = long_press_ms.clone();
            long_press_timer.interval.bind(move || interval(ms.get()));
        }
        let flash = Timer::new();
        {
            let ms = pressed_state_ms.clone();
            flash.interval.bind(move || interval(ms.get()));
        }
        let pressed_shown = {
            let (pressed, held, flashing) = (
                internal.pressed.clone(),
                internal.held.clone(),
                internal.flashing.clone(),
            );
            Memo::new(move || (pressed.get() && held.get()) || flashing.get())
        };
        Rc::new_cyclic(|this: &Weak<PressTracker>| {
            let weak = this.clone();
            tap_timeout
                .triggered
                .connect(move |_| {
                    if let Some(tracker) = weak.upgrade() {
                        let state = &tracker.internal;
                        if state.pressed.get_untracked() && !state.beyond_slop.get_untracked() {
                            state.held.set(true);
                        }
                    }
                })
                .detach();
            let weak = this.clone();
            long_press_timer
                .triggered
                .connect(move |_| {
                    if let Some(tracker) = weak.upgrade() {
                        let state = &tracker.internal;
                        if !state.pressed.get_untracked()
                            || state.beyond_slop.get_untracked()
                            || !state.touch.get_untracked()
                        {
                            return;
                        }
                        state.long_pressed.set(true);
                        let at = state.press_position.get_untracked();
                        tracker.long_press.emit((at.x, at.y));
                    }
                })
                .detach();
            let weak = this.clone();
            flash
                .triggered
                .connect(move |_| {
                    if let Some(tracker) = weak.upgrade() {
                        tracker.internal.flashing.set(false);
                    }
                })
                .detach();
            PressTracker {
                slop,
                long_press_ms,
                tap_timeout_ms,
                pressed_state_ms,
                pressed: internal.pressed.read_only(),
                held: internal.held.read_only(),
                press_shown: pressed_shown,
                touch: internal.touch.read_only(),
                press_position: internal.press_position.read_only(),
                long_pressed: internal.long_pressed.read_only(),
                beyond_slop: internal.beyond_slop.read_only(),
                pressed_at: Signal::new(),
                long_press: Signal::new(),
                tap: Signal::new(),
                moved: Signal::new(),
                released: Signal::new(),
                cancelled: Signal::new(),
                internal,
                tap_timeout,
                long_press_timer,
                flash,
            }
        })
    }

    /// `press(x, y, t, isTouch)`.
    pub fn press(&self, x: f64, y: f64, t: f64, is_touch: bool) {
        let _ = t;
        let state = &self.internal;
        state.pressed.set(true);
        state.touch.set(is_touch);
        state.press_position.set(Point::new(x, y));
        state.beyond_slop.set(false);
        state.long_pressed.set(false);
        state.flashing.set(false);
        state.held.set(!state.touch.get_untracked());
        self.flash.stop();
        if state.touch.get_untracked() {
            self.tap_timeout.restart();
            self.long_press_timer.restart();
        } else {
            self.tap_timeout.stop();
            self.long_press_timer.stop();
        }
        self.pressed_at.emit((x, y));
    }

    /// `move(x, y, t)`: CheckLongPressHelper.onTouchEvent: past the slop the long press is off, and so is the press's
    /// look.
    pub fn move_to(&self, x: f64, y: f64, t: f64) {
        let state = &self.internal;
        if !state.pressed.get_untracked() {
            return;
        }
        let at = state.press_position.get_untracked();
        if !state.beyond_slop.get_untracked()
            && (x - at.x).hypot(y - at.y) > self.slop.get_untracked()
        {
            state.beyond_slop.set(true);
            state.held.set(false);
            self.tap_timeout.stop();
            self.long_press_timer.stop();
        }
        self.moved.emit((x, y, t));
    }

    /// `release(x, y, t)`.
    pub fn release(&self, x: f64, y: f64, t: f64) {
        let state = &self.internal;
        if !state.pressed.get_untracked() {
            return;
        }
        self.move_to(x, y, t);
        let was_tap = !state.beyond_slop.get_untracked() && !state.long_pressed.get_untracked();
        let showed_press = state.held.get_untracked();
        state.pressed.set(false);
        state.held.set(false);
        self.tap_timeout.stop();
        self.long_press_timer.stop();
        if was_tap && state.touch.get_untracked() && !showed_press {
            state.flashing.set(true);
            self.flash.restart();
        }
        if was_tap {
            self.tap.emit((x, y));
        }
        self.released.emit((x, y, t));
    }

    /// `cancel()`.
    pub fn cancel(&self) {
        let state = &self.internal;
        let was = state.pressed.get_untracked();
        state.pressed.set(false);
        state.held.set(false);
        state.flashing.set(false);
        self.tap_timeout.stop();
        self.long_press_timer.stop();
        self.flash.stop();
        if was {
            self.cancelled.emit(());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Instant;

    use hyper_shell_logic::core::drag_motion::{PressEvent, PressTracker as LogicTracker};
    use hypertk::core::EventLoop;

    use super::*;

    /// The thread's loop (tests run on their own threads).
    fn event_loop() -> EventLoop {
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
    }

    /// Runs the loop for `ms` milliseconds of real time.
    fn run_for(event_loop: &EventLoop, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            let now = Instant::now();
            if now >= end {
                break;
            }
            event_loop.dispatch(Some(end - now)).expect("dispatch");
        }
    }

    /// The tracker's signals as P0's `PressEvent`s.
    fn record(tracker: &PressTracker) -> Rc<RefCell<Vec<PressEvent>>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let e = events.clone();
        tracker
            .pressed_at
            .connect(move |&(x, y)| e.borrow_mut().push(PressEvent::PressedAt(x, y)))
            .detach();
        let e = events.clone();
        tracker
            .long_press
            .connect(move |&(x, y)| e.borrow_mut().push(PressEvent::LongPress(x, y)))
            .detach();
        let e = events.clone();
        tracker
            .tap
            .connect(move |&(x, y)| e.borrow_mut().push(PressEvent::Tap(x, y)))
            .detach();
        let e = events.clone();
        tracker
            .moved
            .connect(move |&(x, y, t)| e.borrow_mut().push(PressEvent::Moved(x, y, t)))
            .detach();
        let e = events.clone();
        tracker
            .released
            .connect(move |&(x, y, t)| e.borrow_mut().push(PressEvent::Released(x, y, t)))
            .detach();
        let e = events.clone();
        tracker
            .cancelled
            .connect(move |_| e.borrow_mut().push(PressEvent::Cancelled))
            .detach();
        events
    }

    #[test]
    fn defaults_are_p0s_constants() {
        let tracker = PressTracker::new();
        assert_eq!(tracker.slop.get(), 8.0);
        assert_eq!(tracker.long_press_ms.get(), 375.0);
        assert_eq!(tracker.tap_timeout_ms.get(), 100.0);
        assert_eq!(tracker.pressed_state_ms.get(), 64.0);
    }

    #[test]
    fn pointer_press_shows_at_once_and_taps() {
        let _loop = event_loop();
        let tracker = PressTracker::new();
        let events = record(&tracker);
        let mut logic = LogicTracker::new(8.0);
        tracker.press(10.0, 10.0, 0.0, false);
        logic.press(10.0, 10.0, 0.0, false);
        assert_eq!(tracker.held.get(), logic.held());
        assert!(tracker.press_shown.get());
        tracker.release(12.0, 11.0, 50.0);
        logic.release(12.0, 11.0, 50.0);
        assert_eq!(*events.borrow(), logic.events());
        assert!(!tracker.press_shown.get());
    }

    #[test]
    fn finger_timings_follow_p0() {
        let event_loop = event_loop();
        // Held at 100 ms, the long press at 375 ms.
        let tracker = PressTracker::new();
        let events = record(&tracker);
        let mut logic = LogicTracker::new(8.0);
        tracker.press(5.0, 5.0, 0.0, true);
        logic.press(5.0, 5.0, 0.0, true);
        assert!(!tracker.held.get() && !logic.held());
        run_for(&event_loop, 60);
        assert!(!tracker.held.get(), "not held before the tap timeout");
        run_for(&event_loop, 90);
        logic.advance(150.0);
        assert!(tracker.held.get() && logic.held());
        assert!(tracker.press_shown.get());
        assert!(!tracker.long_pressed.get());
        run_for(&event_loop, 300);
        logic.advance(300.0);
        assert!(tracker.long_pressed.get() && logic.long_pressed());
        tracker.release(5.0, 5.0, 500.0);
        logic.release(5.0, 5.0, 500.0);
        assert_eq!(*events.borrow(), logic.events());
        assert!(!tracker.press_shown.get());

        // A quick tap flashes its press for 64 ms.
        let tracker = PressTracker::new();
        let events = record(&tracker);
        let mut logic = LogicTracker::new(8.0);
        tracker.press(5.0, 5.0, 0.0, true);
        logic.press(5.0, 5.0, 0.0, true);
        tracker.release(5.0, 5.0, 30.0);
        logic.release(5.0, 5.0, 30.0);
        assert!(tracker.press_shown.get() && logic.press_shown());
        run_for(&event_loop, 30);
        assert!(tracker.press_shown.get(), "still flashing at 30 ms");
        run_for(&event_loop, 80);
        logic.advance(110.0);
        assert!(!tracker.press_shown.get() && !logic.press_shown());
        assert_eq!(*events.borrow(), logic.events());
    }

    #[test]
    fn slop_cancels_the_long_press() {
        let event_loop = event_loop();
        let tracker = PressTracker::new();
        tracker.slop.set(8.0);
        let events = record(&tracker);
        let mut logic = LogicTracker::new(8.0);
        tracker.press(0.0, 0.0, 0.0, true);
        logic.press(0.0, 0.0, 0.0, true);
        tracker.move_to(5.0, 5.0, 10.0);
        logic.move_to(5.0, 5.0, 10.0);
        assert!(!tracker.beyond_slop.get(), "hypot 7.07 is within 8");
        tracker.move_to(6.0, 6.0, 20.0);
        logic.move_to(6.0, 6.0, 20.0);
        assert!(tracker.beyond_slop.get() && logic.beyond_slop());
        run_for(&event_loop, 420);
        logic.advance(420.0);
        assert!(!tracker.long_pressed.get() && !tracker.held.get());
        tracker.release(6.0, 6.0, 450.0);
        logic.release(6.0, 6.0, 450.0);
        assert_eq!(*events.borrow(), logic.events());

        // A cancel ends the press without a tap.
        tracker.press(0.0, 0.0, 0.0, true);
        logic.press(0.0, 0.0, 0.0, true);
        tracker.cancel();
        logic.cancel();
        tracker.cancel();
        logic.cancel();
        assert_eq!(*events.borrow(), logic.events());
        assert!(!tracker.pressed.get());
    }
}
