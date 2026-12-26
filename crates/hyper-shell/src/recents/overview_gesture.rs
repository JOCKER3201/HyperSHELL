// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/OverviewGesture.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML singleton is created once by the shell's context (`ShellContext::overview_gesture`, docs/SHELL-P3.md
// "Requests to the shared files") and handed to the Navigation and Recents modules; the outcome is the logic's
// `gesture::Outcome`.
//
// Owner: p3-recents. Complete in the contract (docs/SHELL-P3.md); its owner keeps and tests it.

use std::rc::Rc;

use hyper_shell_logic::navigation::gesture::Outcome;
use hypertk::{Prop, Signal};

/// What gesture navigation shares with the overview: a swipe up from the bottom edge under way, which the overview on
/// that screen draws as Launcher3 does (AbsSwipeUpHandler's live tile). Navigation reports the finger here; the
/// overview follows it, and settles when the finger lifts.
pub struct OverviewGesture {
    /// `screen`: the output the swipe is on, "" between swipes.
    pub screen: Prop<String>,
    /// `dx`, `up`: how far the finger has moved sideways and up from where it went down, logical px.
    pub dx: Prop<f64>,
    pub up: Prop<f64>,
    /// `attached`: the finger has paused once (the other tiles are beside the running one from then on).
    pub attached: Prop<bool>,
    /// `follows`: the desk follows the finger (the swipe goes up, not along the edge).
    pub follows: Prop<bool>,
    /// `length`: how far the finger has to go up for the running desk to reach its place in the overview, logical px;
    /// 0 while the overview does not follow a swipe. The overview sets it, navigation judges the release by it.
    pub length: Prop<f64>,
    /// `began(screen)`.
    pub began: Signal<String>,
    /// `released(screen, outcome, velocity)`: velocity in logical px per ms upwards.
    pub released: Signal<(String, Outcome, f64)>,
}

impl OverviewGesture {
    /// Between swipes.
    pub fn new() -> Rc<OverviewGesture> {
        Rc::new(OverviewGesture {
            screen: Prop::new(String::new()),
            dx: Prop::new(0.0),
            up: Prop::new(0.0),
            attached: Prop::new(false),
            follows: Prop::new(false),
            length: Prop::new(0.0),
            began: Signal::new(),
            released: Signal::new(),
        })
    }

    /// `begin(name)`: the values reset, then `screen`, then `began`.
    pub fn begin(&self, name: &str) {
        self.dx.set(0.0);
        self.up.set(0.0);
        self.attached.set(false);
        self.follows.set(false);
        self.length.set(0.0);
        self.screen.set(name.to_owned());
        self.began.emit(name.to_owned());
    }

    /// `update(dx, up, attached, follows)`, in that order.
    pub fn update(&self, dx: f64, up: f64, attached: bool, follows: bool) {
        self.dx.set(dx);
        self.up.set(up);
        self.attached.set(attached);
        self.follows.set(follows);
    }

    /// `release(outcome, velocity)`: `screen` becomes "", then `released` (nothing when no swipe was on).
    pub fn release(&self, outcome: Outcome, velocity: f64) {
        let name = self.screen.get_untracked();
        self.screen.set(String::new());
        if !name.is_empty() {
            self.released.emit((name, outcome, velocity));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn a_swipe_begins_updates_and_is_released_as_the_qml_singleton_does() {
        // OverviewGesture.qml: begin resets dx, up, attached, follows and length, sets screen, emits began; release
        // clears screen and emits released only when a swipe was on.
        let gesture = OverviewGesture::new();
        let began: Rc<RefCell<Vec<String>>> = Rc::default();
        let released: Rc<RefCell<Vec<(String, Outcome, f64)>>> = Rc::default();
        let _began = {
            let began = began.clone();
            gesture
                .began
                .connect(move |name| began.borrow_mut().push(name.clone()))
        };
        let _released = {
            let released = released.clone();
            gesture
                .released
                .connect(move |value| released.borrow_mut().push(value.clone()))
        };
        gesture.length.set(450.0);
        gesture.update(3.0, 4.0, true, true);
        gesture.begin("DP-1");
        assert_eq!(gesture.screen.get(), "DP-1");
        assert_eq!(
            (gesture.dx.get(), gesture.up.get(), gesture.length.get()),
            (0.0, 0.0, 0.0)
        );
        assert!(!gesture.attached.get() && !gesture.follows.get());
        assert_eq!(*began.borrow(), ["DP-1"]);
        gesture.update(-12.0, 80.0, false, true);
        assert_eq!((gesture.dx.get(), gesture.up.get()), (-12.0, 80.0));
        assert!(gesture.follows.get() && !gesture.attached.get());
        gesture.release(Outcome::Recents, 1.5);
        assert_eq!(gesture.screen.get(), "");
        assert_eq!(
            *released.borrow(),
            [("DP-1".to_owned(), Outcome::Recents, 1.5)]
        );
        gesture.release(Outcome::None, 0.0);
        assert_eq!(released.borrow().len(), 1, "no swipe was on");
    }
}
