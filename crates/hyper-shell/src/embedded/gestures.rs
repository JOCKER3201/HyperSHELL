//! hyper-shell, no QML counterpart: the embedded shell's single gesture router (docs/SHELL-P7.md section 5,
//! "Gestures"; HyperTK's docs/EMBEDDED.md section 5.6).
//!
//! HyperWM offers every gesture to the shell before its own handling; the router answers at `Begin`:
//!
//! - `Pass` for gestures from the bottom edge band: HyperWM's navigation (home, overview, previous and next app);
//! - `Consume` for the pull from the top edge that brings the shade down (it replaces the removed client-side strip
//!   over fullscreen windows): past the touch slop it opens the shade on the gesture's output;
//! - otherwise it asks the hooks of P7 section 7.8 in order, the on-screen keyboard's handle first, then the desktop's
//!   own gestures, and consumes when one answers `Some(Consume)`; when all answer `None` (or `Some(Pass)`) the gesture
//!   goes to the compositor.
//!
//! The rest of a consumed gesture (updates, its end or cancellation) goes to whoever took it, and is consumed.

use hyper_shell_logic::core::drag_motion;
use hypertk::embedded::contract::InputDisposition;
use hypertk::embedded::contract::OutputId;
use hypertk::embedded::contract::gesture::{GestureEvent, GestureKind, GesturePhase, ScreenEdge};

/// A hook of P7 section 7.8: `None` means "not mine".
pub type GestureHook = fn(&GestureEvent) -> Option<InputDisposition>;

/// The on-screen keyboard's hook (the handle drag; unit shell-media).
fn keyboard_gesture(event: &GestureEvent) -> Option<InputDisposition> {
    crate::keyboard::embedded_gesture(event)
}

/// The desktop's hook (the wallpaper's own gestures; unit shell-media).
fn wallpaper_gesture(event: &GestureEvent) -> Option<InputDisposition> {
    crate::wallpaper::embedded_gesture(event)
}

/// The hooks, in the order the router asks them (keyboard, then desktop).
pub const HOOKS: [GestureHook; 2] = [keyboard_gesture, wallpaper_gesture];

/// Who took a consumed gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taker {
    /// The pull from the top edge (the shade).
    ShadePull,
    /// The hook at this index of the router's hooks.
    Hook(usize),
}

/// Opens the shade on an output (`None`: the focused one), called once per pull.
pub type ShadePull = Box<dyn FnMut(Option<OutputId>)>;

/// The router: one per embedded shell, installed with `EmbeddedContext::set_gesture_handler`.
pub struct GestureRouter {
    hooks: Vec<GestureHook>,
    shade_pull: ShadePull,
    /// The consumed gesture in progress: its id and who took it.
    taken: Option<(u64, Taker)>,
    /// The current pull has opened the shade.
    pulled: bool,
}

impl GestureRouter {
    /// A router asking `hooks` in order, opening the shade with `shade_pull`.
    pub fn new(hooks: &[GestureHook], shade_pull: ShadePull) -> GestureRouter {
        GestureRouter {
            hooks: hooks.to_vec(),
            shade_pull,
            taken: None,
            pulled: false,
        }
    }

    /// The router of the shell: the hooks of [`HOOKS`].
    pub fn with_default_hooks(shade_pull: ShadePull) -> GestureRouter {
        GestureRouter::new(&HOOKS, shade_pull)
    }

    /// Routes one gesture event (the handler's body).
    pub fn route(&mut self, event: &GestureEvent) -> InputDisposition {
        if event.phase == GesturePhase::Begin {
            self.taken = None;
            self.pulled = false;
            let taker = self.decide(event);
            let Some(taker) = taker else {
                return InputDisposition::Pass;
            };
            self.taken = Some((event.id, taker));
            if taker == Taker::ShadePull {
                self.pull(event);
            }
            return InputDisposition::Consume;
        }
        let Some((id, taker)) = self.taken else {
            return InputDisposition::Pass;
        };
        if id != event.id {
            return InputDisposition::Pass;
        }
        match taker {
            Taker::ShadePull => self.pull(event),
            Taker::Hook(index) => {
                let _ = (self.hooks[index])(event);
            }
        }
        if matches!(event.phase, GesturePhase::End | GesturePhase::Cancel) {
            self.taken = None;
        }
        InputDisposition::Consume
    }

    /// Who takes a gesture at its `Begin`, `None` when it goes to the compositor.
    fn decide(&self, event: &GestureEvent) -> Option<Taker> {
        if from_bottom_edge(event) {
            return None;
        }
        if is_shade_pull(event) {
            return Some(Taker::ShadePull);
        }
        self.hooks
            .iter()
            .position(|hook| hook(event) == Some(InputDisposition::Consume))
            .map(Taker::Hook)
    }

    /// A pull past the touch slop opens the shade once.
    fn pull(&mut self, event: &GestureEvent) {
        if self.pulled || event.phase == GesturePhase::Cancel {
            return;
        }
        if event.offset.y >= drag_motion::TOUCH_SLOP_DP {
            self.pulled = true;
            (self.shade_pull)(event.output);
        }
    }
}

/// A gesture from the bottom edge band: HyperWM's gesture navigation.
fn from_bottom_edge(event: &GestureEvent) -> bool {
    event.navigation.is_some()
        || matches!(
            event.kind,
            GestureKind::EdgeSwipe {
                edge: ScreenEdge::Bottom,
                ..
            }
        )
}

/// A one-finger swipe from the top edge: the shade's pull.
fn is_shade_pull(event: &GestureEvent) -> bool {
    matches!(
        event.kind,
        GestureKind::EdgeSwipe {
            edge: ScreenEdge::Top,
            fingers: 1
        }
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use hypertk::embedded::contract::geometry::Point;
    use hypertk::embedded::contract::gesture::{GestureSource, NavigationInfo};

    use super::*;

    fn event(kind: GestureKind, phase: GesturePhase, id: u64) -> GestureEvent {
        let mut event = GestureEvent::new(0, GestureSource::Touchscreen, kind, phase);
        event.id = id;
        event.output = Some(OutputId(1));
        event
    }

    fn edge(edge: ScreenEdge) -> GestureKind {
        GestureKind::EdgeSwipe { edge, fingers: 1 }
    }

    fn router(hooks: &[GestureHook]) -> (GestureRouter, Rc<RefCell<Vec<Option<OutputId>>>>) {
        let pulls = Rc::new(RefCell::new(Vec::new()));
        let recorded = pulls.clone();
        let router = GestureRouter::new(
            hooks,
            Box::new(move |output| recorded.borrow_mut().push(output)),
        );
        (router, pulls)
    }

    #[test]
    fn the_bottom_edge_goes_to_the_compositors_navigation() {
        let (mut router, pulls) = router(&HOOKS);
        let begin = event(edge(ScreenEdge::Bottom), GesturePhase::Begin, 1);
        assert_eq!(router.route(&begin), InputDisposition::Pass);
        let update = event(edge(ScreenEdge::Bottom), GesturePhase::Update, 1);
        assert_eq!(router.route(&update), InputDisposition::Pass);
        // A navigation swipe is HyperWM's whatever its kind.
        let mut swipe = event(GestureKind::Swipe { fingers: 1 }, GesturePhase::Begin, 2);
        swipe.navigation = Some(NavigationInfo::default());
        assert_eq!(router.route(&swipe), InputDisposition::Pass);
        assert!(pulls.borrow().is_empty());
    }

    #[test]
    fn the_top_edge_pull_is_consumed_and_opens_the_shade_once_past_the_slop() {
        let (mut router, pulls) = router(&HOOKS);
        let kind = edge(ScreenEdge::Top);
        assert_eq!(
            router.route(&event(kind, GesturePhase::Begin, 7)),
            InputDisposition::Consume
        );
        let mut update = event(kind, GesturePhase::Update, 7);
        update.offset = Point {
            x: 0.0,
            y: drag_motion::TOUCH_SLOP_DP / 2.0,
        };
        assert_eq!(router.route(&update), InputDisposition::Consume);
        assert!(pulls.borrow().is_empty());
        update.offset = Point {
            x: 0.0,
            y: drag_motion::TOUCH_SLOP_DP * 3.0,
        };
        assert_eq!(router.route(&update), InputDisposition::Consume);
        assert_eq!(router.route(&update), InputDisposition::Consume);
        assert_eq!(
            router.route(&event(kind, GesturePhase::End, 7)),
            InputDisposition::Consume
        );
        assert_eq!(*pulls.borrow(), [Some(OutputId(1))]);
        // After its end the rest of nothing is consumed.
        assert_eq!(
            router.route(&event(kind, GesturePhase::Update, 7)),
            InputDisposition::Pass
        );
    }

    thread_local! {
        static SEEN: RefCell<Vec<(&'static str, GesturePhase)>> = const { RefCell::new(Vec::new()) };
    }

    fn keyboard_takes_two_fingers(event: &GestureEvent) -> Option<InputDisposition> {
        SEEN.with(|seen| seen.borrow_mut().push(("keyboard", event.phase)));
        matches!(event.kind, GestureKind::Swipe { fingers: 2 }).then_some(InputDisposition::Consume)
    }

    fn desktop_takes_pinches(event: &GestureEvent) -> Option<InputDisposition> {
        SEEN.with(|seen| seen.borrow_mut().push(("desktop", event.phase)));
        matches!(event.kind, GestureKind::Pinch { .. }).then_some(InputDisposition::Consume)
    }

    #[test]
    fn the_hooks_are_asked_in_order_and_the_taker_gets_the_rest() {
        let (mut router, _) = router(&[keyboard_takes_two_fingers, desktop_takes_pinches]);
        let take = || SEEN.with(|seen| std::mem::take(&mut *seen.borrow_mut()));

        // Nobody's: both asked, passed.
        let three = GestureKind::Swipe { fingers: 3 };
        assert_eq!(
            router.route(&event(three, GesturePhase::Begin, 1)),
            InputDisposition::Pass
        );
        assert_eq!(
            take(),
            [
                ("keyboard", GesturePhase::Begin),
                ("desktop", GesturePhase::Begin)
            ]
        );

        // The keyboard's: the desktop is not asked, the rest goes to the keyboard.
        let two = GestureKind::Swipe { fingers: 2 };
        assert_eq!(
            router.route(&event(two, GesturePhase::Begin, 2)),
            InputDisposition::Consume
        );
        assert_eq!(
            router.route(&event(two, GesturePhase::Update, 2)),
            InputDisposition::Consume
        );
        assert_eq!(
            router.route(&event(two, GesturePhase::Cancel, 2)),
            InputDisposition::Consume
        );
        assert_eq!(
            take(),
            [
                ("keyboard", GesturePhase::Begin),
                ("keyboard", GesturePhase::Update),
                ("keyboard", GesturePhase::Cancel)
            ]
        );

        // The desktop's, after the keyboard said no.
        let pinch = GestureKind::Pinch { fingers: 2 };
        assert_eq!(
            router.route(&event(pinch, GesturePhase::Begin, 3)),
            InputDisposition::Consume
        );
        assert_eq!(
            router.route(&event(pinch, GesturePhase::End, 3)),
            InputDisposition::Consume
        );
        assert_eq!(
            take(),
            [
                ("keyboard", GesturePhase::Begin),
                ("desktop", GesturePhase::Begin),
                ("desktop", GesturePhase::End)
            ]
        );
    }

    #[test]
    fn the_shells_hooks_are_the_keyboards_then_the_desktops() {
        let expected: [GestureHook; 2] = [keyboard_gesture, wallpaper_gesture];
        for (index, (hook, expected)) in HOOKS.iter().zip(expected).enumerate() {
            assert!(std::ptr::fn_addr_eq(*hook, expected), "hook {index}");
        }
        assert!(!std::ptr::fn_addr_eq(HOOKS[0], HOOKS[1]));
    }

    #[test]
    fn outside_an_embedded_app_the_shells_hooks_take_nothing() {
        // Both real hooks need `hypertk::embedded::current()`: without it they answer `None` and the router passes.
        let (mut router, pulls) = router(&HOOKS);
        let gestures = [
            GestureKind::Swipe { fingers: 3 },
            GestureKind::LongPress { fingers: 1 },
            GestureKind::Pinch { fingers: 2 },
        ];
        for (id, kind) in (1..).zip(gestures) {
            assert_eq!(
                router.route(&event(kind, GesturePhase::Begin, id)),
                InputDisposition::Pass,
                "{kind:?}"
            );
            assert_eq!(
                router.route(&event(kind, GesturePhase::End, id)),
                InputDisposition::Pass,
                "the rest of a passed {kind:?}"
            );
        }
        assert!(pulls.borrow().is_empty());
    }
}
