// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/Spring.qml
// See LICENSES/Apache-2.0.txt.
//
// The springs are Android's (androidx SpringForce) as hyper-shell-logic's `recents::motion` steps them.
//
// PORT: Qt's `FrameAnimation.start()` does nothing while it runs and `restart()` starts it over; HyperTK's
// `FrameAnimation::start` always starts over, so `start` here is "start unless running" and `restart` is
// `FrameAnimation::start`. HyperTK's first `FrameTick` has a zero delta where Qt's first `frameTime` is the time since
// `start()`: the first tick after a (re)start steps by one frame of 60 Hz (16.67 ms). `onTargetChanged` is an
// `on_change` handler of `target` (it runs when the change settles, as every HyperTK handler does).
//
// Owner: p3-recents.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::recents::motion::{self, Spring as SpringParams};
use hypertk::{FrameAnimation, FrameTick, Memo, Prop, Signal, Subscription};

/// The step of a spring's first tick after a (re)start, ms (one frame at 60 Hz; see the PORT line).
pub const FIRST_STEP_MS: f64 = 1000.0 / 60.0;

/// The longest step of one tick, ms (`Math.min(64, frameTime * 1000)`).
pub const MAX_STEP_MS: f64 = 64.0;

/// A value that moves to its target on an Android spring (`Spring.qml`): set `target` to animate (or, with `animated`
/// off, to be there at once), `jump` to be at the target at once. `velocity` is in units per second. Each frame of a
/// `FrameAnimation` steps it with `motion::step(value, velocity, target, stiffness, dampingRatio, min(64, frame ms))`
/// until `motion::settled(.., threshold)`, then it is the target, the velocity 0, and `settled` is emitted.
pub struct Spring {
    /// `value`.
    pub value: Prop<f64>,
    /// `target` (a binding the owner sets with `Prop::bind`).
    pub target: Prop<f64>,
    /// `velocity`, units per second.
    pub velocity: Prop<f64>,
    /// `stiffness` (default `REFLOW`'s).
    pub stiffness: Prop<f64>,
    /// `dampingRatio` (default `REFLOW`'s).
    pub damping_ratio: Prop<f64>,
    /// `threshold`: close enough to stop, in the value's units (default 0.5).
    pub threshold: Prop<f64>,
    /// `animated`: off, a new target is reached at once (default true).
    pub animated: Prop<bool>,
    /// `running`.
    #[allow(
        dead_code,
        reason = "Spring.qml's running, part of the contract (read by the tests)"
    )]
    pub running: Memo<bool>,
    /// `settled`.
    pub settled: Signal<()>,
    frames: FrameAnimation,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl Spring {
    /// At 0, `REFLOW`'s spring.
    pub fn new() -> Rc<Spring> {
        let frames = FrameAnimation::new();
        let spring = Rc::new(Spring {
            value: Prop::new(0.0),
            target: Prop::new(0.0),
            velocity: Prop::new(0.0),
            stiffness: Prop::new(motion::REFLOW.stiffness),
            damping_ratio: Prop::new(motion::REFLOW.damping_ratio),
            threshold: Prop::new(0.5),
            animated: Prop::new(true),
            running: frames.running(),
            settled: Signal::new(),
            frames,
            subscriptions: RefCell::new(Vec::new()),
        });
        let weak = Rc::downgrade(&spring);
        let tick = {
            let weak: Weak<Spring> = weak.clone();
            spring.frames.triggered.connect(move |tick| {
                if let Some(spring) = weak.upgrade() {
                    spring.tick(tick);
                }
            })
        };
        // onTargetChanged
        let target = spring.target.on_change(move |_| {
            if let Some(spring) = weak.upgrade() {
                spring.target_changed();
            }
        });
        spring.subscriptions.borrow_mut().extend([tick, target]);
        spring
    }

    /// `jump(to)`: at the target at once, or at `to` (which then is the target, replacing a binding).
    pub fn jump(&self, to: Option<f64>) {
        if let Some(to) = to {
            self.target.set(to);
        }
        self.frames.stop();
        self.value.set(self.target.get_untracked());
        self.velocity.set(0.0);
    }

    /// `animate(to, v)`: to `to`, starting with velocity `v` (units per second) when given.
    pub fn animate(&self, to: f64, velocity: Option<f64>) {
        if let Some(velocity) = velocity {
            self.velocity.set(velocity);
        }
        self.target.set(to);
        // frames.restart()
        self.frames.start();
    }

    /// `offset(delta)`: moves the value by `delta` and lets it spring back to the target from there.
    pub fn offset(&self, delta: f64) {
        self.value.set(self.value.get_untracked() + delta);
        if !self.at_rest() {
            self.start();
        }
    }

    /// `use(spring)`: its stiffness and damping ratio.
    pub fn use_spring(&self, spring: SpringParams) {
        self.stiffness.set(spring.stiffness);
        self.damping_ratio.set(spring.damping_ratio);
    }

    /// `Motion.settled(value, velocity, target, threshold)` now.
    fn at_rest(&self) -> bool {
        motion::settled(
            self.value.get_untracked(),
            self.velocity.get_untracked(),
            self.target.get_untracked(),
            self.threshold.get_untracked(),
        )
    }

    /// Qt's `frames.start()`: nothing while it runs.
    fn start(&self) {
        if !self.frames.running().get_untracked() {
            self.frames.start();
        }
    }

    /// `onTargetChanged`.
    fn target_changed(&self) {
        if !self.animated.get_untracked() {
            self.jump(None);
        } else if !self.at_rest() {
            self.start();
        }
    }

    /// `frames.onTriggered`.
    fn tick(&self, tick: &FrameTick) {
        let dt = if tick.count <= 1 {
            FIRST_STEP_MS
        } else {
            MAX_STEP_MS.min(tick.delta.as_secs_f64() * 1000.0)
        };
        let target = self.target.get_untracked();
        let next = motion::step(
            self.value.get_untracked(),
            self.velocity.get_untracked(),
            target,
            self.stiffness.get_untracked(),
            self.damping_ratio.get_untracked(),
            dt,
        );
        if motion::settled(
            next.value,
            next.velocity,
            target,
            self.threshold.get_untracked(),
        ) {
            self.value.set(target);
            self.velocity.set(0.0);
            self.frames.stop();
            self.settled.emit(());
        } else {
            self.value.set(next.value);
            self.velocity.set(next.velocity);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// The frames of a headless window tick the thread's app clock, which runs the springs.
    fn window() -> HeadlessWindow {
        let window = HeadlessWindow::new(Size::new(100.0, 100.0));
        window.frame(ms(1000));
        window
    }

    #[test]
    fn a_new_target_steps_frame_by_frame_as_motion_step_with_the_first_frame_one_60th() {
        // Spring.qml: each frame Motion.step(value, velocity, target, stiffness, dampingRatio, min(64, frameTime)).
        let window = window();
        let spring = Spring::new();
        assert_eq!(spring.stiffness.get(), motion::REFLOW.stiffness);
        assert_eq!(spring.damping_ratio.get(), motion::REFLOW.damping_ratio);
        assert_eq!(spring.threshold.get(), 0.5);
        spring.target.set(100.0);
        assert!(
            spring.running.get(),
            "a target away from the value starts the frames"
        );
        assert_eq!(spring.value.get(), 0.0);
        // The first tick after the start steps by 16.67 ms (PORT line), whatever the clock's delta.
        window.frame(ms(1010));
        let first = motion::step(0.0, 0.0, 100.0, 2800.0, 0.8, FIRST_STEP_MS);
        assert_eq!(spring.value.get(), first.value);
        assert_eq!(spring.velocity.get(), first.velocity);
        // Then the frame's own time.
        window.frame(ms(1030));
        let second = motion::step(first.value, first.velocity, 100.0, 2800.0, 0.8, 20.0);
        assert_eq!(spring.value.get(), second.value);
        // A long frame steps by 64 ms at most.
        window.frame(ms(1230));
        let third = motion::step(second.value, second.velocity, 100.0, 2800.0, 0.8, 64.0);
        if motion::settled(third.value, third.velocity, 100.0, 0.5) {
            assert_eq!(spring.value.get(), 100.0);
        } else {
            assert_eq!(spring.value.get(), third.value);
        }
    }

    #[test]
    fn it_settles_at_the_threshold_on_the_target_and_emits_once() {
        let window = window();
        let spring = Spring::new();
        let settled = Rc::new(Cell::new(0));
        let _s = {
            let settled = settled.clone();
            spring
                .settled
                .connect(move |()| settled.set(settled.get() + 1))
        };
        spring.target.set(10.0);
        // Expected: step the same way until motion::settled holds.
        let (mut value, mut velocity) = (0.0, 0.0);
        let mut t = 1000;
        let mut first = true;
        let mut frames = 0;
        loop {
            t += 16;
            window.frame(ms(t));
            frames += 1;
            let dt = if first { FIRST_STEP_MS } else { 16.0 };
            first = false;
            let next = motion::step(value, velocity, 10.0, 2800.0, 0.8, dt);
            if motion::settled(next.value, next.velocity, 10.0, 0.5) {
                break;
            }
            (value, velocity) = (next.value, next.velocity);
            assert_eq!(spring.value.get(), value);
            assert!(frames < 200, "it settles");
        }
        assert_eq!(spring.value.get(), 10.0);
        assert_eq!(spring.velocity.get(), 0.0);
        assert!(!spring.running.get());
        assert_eq!(settled.get(), 1);
        window.frame(ms(t + 16));
        assert_eq!(settled.get(), 1, "emitted once");
    }

    #[test]
    fn jump_animate_offset_and_animated_off() {
        let window = window();
        let spring = Spring::new();
        // jump(to): the target replaces a binding, the value is there at once.
        let bound = Prop::new(5.0);
        {
            let bound = bound.clone();
            spring.target.bind(move || bound.get());
        }
        spring.jump(None);
        assert_eq!(spring.value.get(), 5.0);
        spring.jump(Some(30.0));
        assert!(!spring.target.is_bound());
        assert_eq!((spring.value.get(), spring.velocity.get()), (30.0, 0.0));
        assert!(!spring.running.get());
        bound.set(7.0);
        assert_eq!(spring.target.get(), 30.0, "the binding is gone");

        // animate(to, v): starts with the velocity given (units per second).
        spring.use_spring(motion::SCROLL);
        assert_eq!(spring.stiffness.get(), 300.0);
        assert_eq!(spring.damping_ratio.get(), 1.0);
        spring.animate(0.0, Some(-500.0));
        assert_eq!(spring.velocity.get(), -500.0);
        window.frame(ms(1016));
        let step = motion::step(30.0, -500.0, 0.0, 300.0, 1.0, FIRST_STEP_MS);
        assert_eq!(spring.value.get(), step.value);
        spring.jump(None);

        // offset(delta): the value moves and springs back to the target.
        spring.offset(40.0);
        assert_eq!(spring.value.get(), 40.0);
        assert!(spring.running.get());
        window.frame(ms(1032));
        let back = motion::step(40.0, 0.0, 0.0, 300.0, 1.0, FIRST_STEP_MS);
        assert_eq!(spring.value.get(), back.value);
        spring.jump(None);
        // A small offset within the threshold does not start it.
        spring.offset(0.2);
        assert!(!spring.running.get());
        spring.jump(None);

        // animated off: a new target is reached at once.
        spring.animated.set(false);
        spring.target.set(12.0);
        assert_eq!(spring.value.get(), 12.0);
        assert!(!spring.running.get());
    }
}
