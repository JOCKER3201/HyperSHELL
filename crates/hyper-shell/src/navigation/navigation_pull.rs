// Ported from hyper-shell (Apache-2.0):
//   Modules/Navigation/NavigationPull.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML item sits above the surfaces it takes over from (the dock's drag, the keys) and its DragHandler takes
// no touch before it drags. In HyperTK an item that answers a press becomes its target and hides the press from what
// lies below, and only an ancestor's handler may take a gesture over past its threshold (`hypertk::handlers`,
// "Dispatch"; dock.rs puts its drag on the buttons' ancestor for the same reason). So the pull is a handler attached
// to an ancestor of those surfaces (the window's content item, `host`) that takes only presses inside `zone` (the QML
// item's x, y, width and height, in the host's coordinates): it watches a press there without taking it (it answers
// `Take` only when nothing below took the press and the host is the target itself, as the QML's passive grab ends
// up), takes the gesture over once the finger has moved past the slop (`intercept`; the descendants get `cancel`, as
// the QML's `grabPermissions` let it take over from items and from handlers of either type), keeps the finger on a
// touch press (TouchDragHandler's `hl.dsp.cancel_long_press`), and tells a lift from a cancel (the compositor's
// cancel, an ancestor taking the gesture, the host gone, or the pull disabled while it pulls, which ends Qt's grab).
// The QML's TouchDragHandler activates past `dragThreshold: Math.ceil(slop)`: here once the distance from the press
// (`Math.hypot`) is past `ceil(slop)`; the played fingers keep the QML's own `Math.hypot(...) > slop`. The press, the
// moves and the end are reported at the event's point in the window's coordinates (the QML's `scenePosition`; the
// lift at the last point of the drag, `lastScene`), plus `window_x`, `window_y`. `Date.now() % 4294967296` is
// `core::now_ms()` truncated to whole milliseconds (`Date.now()` is an integer) modulo 2^32, written as a JS number.
//
// Owner: next-p3 (docs/NEXT-PORT.md).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hyper_shell_logic::js::number_to_string;
use hypertk::core::geom::{Point, Rect};
use hypertk::handlers::{Handler, PointerEvent, Response};
use hypertk::input::{DeviceSet, MotionAction};
use hypertk::item::WeakItem;
use hypertk::{Item, Memo, Prop, Subscription};

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::shell_state::{PlayedPointer, PointerPhase, ShellState};
use crate::services::hyprland::{CANCEL_LONG_PRESS_DISPATCH, HyprlandState};

/// A pull from the bottom edge that starts on one of the shell's own surfaces there: the frame's bottom band, a dock at
/// the bottom, the gesture band under the on-screen keyboard. A finger put on the navigation handle may come down a few
/// millimetres above the edge, beyond the compositor's bottom swipe zone (HyperDE's `bottom_swipe_touch_zone`), and a
/// drag of the handle must do what a swipe from the edge does: past the touch slop, up or along the edge, the drag goes
/// to the navigation as the compositor's bottomswipe events do (`ShellState::navigation_swipe`), the first point where
/// the finger went down. A tap stays with what lies below. A touch the compositor takes for its own bottom swipe is
/// cancelled here, and its swipe comes from it.
pub struct NavigationPull {
    /// `screenName`: the output the pull is on.
    pub screen_name: String,
    /// The QML item's `x`, `y`, `width`, `height`: where presses start a pull, in the host item's coordinates.
    pub zone: Prop<Rect>,
    /// `windowX`, `windowY`: where the host's window stands on its output (the screen's logical px), to report
    /// positions as the compositor does.
    pub window_x: Prop<f64>,
    pub window_y: Prop<f64>,
    /// `slop`, logical px (default 8).
    pub slop: Prop<f64>,
    /// `enabled` (default true).
    pub enabled: Prop<bool>,
    /// `playedSurface`: with HYPER_SHELL_DEV=1, the surface name under which `appdrawer drag` plays a finger here
    /// (`ShellState::drawer_pointer_played`), "" for none.
    pub played_surface: Prop<String>,
    /// `pulling`: a pull is under way (the QML's `drag.active`).
    #[allow(
        dead_code,
        reason = "NavigationPull.qml's public property, which no QML file reads either; the tests read it"
    )]
    pub pulling: Memo<bool>,
    pulling_prop: Prop<bool>,
    shell_state: Rc<ShellState>,
    hyprland: Weak<HyprlandState>,
    /// The finger being watched: its pointer id and where it went down (window coordinates), from its press until it
    /// lifts or is cancelled.
    press: Cell<Option<Press>>,
    /// `origin`: the point the pull started at, the screen's logical px.
    origin: Cell<(f64, f64)>,
    /// `lastScene`: the finger's last point while it pulls, window coordinates.
    last_scene: Cell<Point>,
    /// `playedPress`, `playedPulling`.
    played_press: Cell<(f64, f64)>,
    played_pulling: Cell<bool>,
    /// The handler on the host, and the host (to detach it again).
    handler: RefCell<Option<Rc<dyn Handler>>>,
    host: WeakItem,
    /// `Date.now()` (tests set their own clock).
    clock: RefCell<Rc<dyn Fn() -> f64>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// A finger's press: its pointer id and where it went down, in the window's coordinates.
#[derive(Clone, Copy, Debug)]
struct Press {
    id: i32,
    at: Point,
}

/// The handler on the host item.
struct PullHandler {
    pull: Weak<NavigationPull>,
}

impl Handler for PullHandler {
    fn devices(&self) -> DeviceSet {
        DeviceSet::TOUCH
    }

    fn is_enabled(&self) -> bool {
        self.pull
            .upgrade()
            .is_some_and(|pull| pull.enabled.get_untracked())
    }

    fn handle(&self, event: &PointerEvent<'_>) -> Response {
        let Some(pull) = self.pull.upgrade() else {
            return Response::Ignore;
        };
        pull.on_event(event, false)
    }

    fn intercept(&self, event: &PointerEvent<'_>) -> bool {
        let Some(pull) = self.pull.upgrade() else {
            return false;
        };
        pull.on_event(event, true) == Response::Exclusive
    }

    fn cancel(&self) {
        if let Some(pull) = self.pull.upgrade() {
            pull.cancelled();
        }
    }
}

impl NavigationPull {
    /// The pull on `screen_name`, attached to `host` (an ancestor of every surface it may take a finger over from:
    /// the window's content item).
    pub fn new(shell: &Shell, host: &Item, screen_name: &str) -> Rc<NavigationPull> {
        let pulling_prop = Prop::new(false);
        let pull = Rc::new(NavigationPull {
            screen_name: screen_name.to_owned(),
            zone: Prop::new(Rect::new(0.0, 0.0, 0.0, 0.0)),
            window_x: Prop::new(0.0),
            window_y: Prop::new(0.0),
            slop: Prop::new(8.0),
            enabled: Prop::new(true),
            played_surface: Prop::new(String::new()),
            pulling: pulling_prop.read_only(),
            pulling_prop,
            shell_state: shell.shell_state.clone(),
            hyprland: Rc::downgrade(&shell.services.hyprland),
            press: Cell::new(None),
            origin: Cell::new((0.0, 0.0)),
            last_scene: Cell::new(Point::ZERO),
            played_press: Cell::new((0.0, 0.0)),
            played_pulling: Cell::new(false),
            handler: RefCell::new(None),
            host: host.downgrade(),
            clock: RefCell::new(Rc::new(now_ms)),
            subscriptions: RefCell::new(Vec::new()),
        });
        let handler: Rc<dyn Handler> = Rc::new(PullHandler {
            pull: Rc::downgrade(&pull),
        });
        host.handlers().add(handler.clone());
        *pull.handler.borrow_mut() = Some(handler);

        let mut subscriptions = Vec::new();
        // A pull disabled while it pulls loses its grab, as a disabled item's handler does in Qt: a cancel.
        let weak = Rc::downgrade(&pull);
        subscriptions.push(pull.enabled.on_change(move |&enabled| {
            if !enabled && let Some(pull) = weak.upgrade() {
                pull.cancelled();
            }
        }));
        // The QML's `Connections { target: playedSurface !== "" ? ShellState : null }`.
        let weak = Rc::downgrade(&pull);
        subscriptions.push(
            shell
                .shell_state
                .drawer_pointer_played
                .connect(move |played| {
                    if let Some(pull) = weak.upgrade() {
                        pull.played(played);
                    }
                }),
        );
        *pull.subscriptions.borrow_mut() = subscriptions;
        pull
    }

    /// `stamp()`: `Date.now() % 4294967296`.
    fn stamp(&self) -> String {
        let now = self.clock.borrow().clone();
        number_to_string(now().trunc().rem_euclid(4_294_967_296.0))
    }

    /// `screenPoint(scenePoint)`.
    fn screen_point(&self, scene: Point) -> (f64, f64) {
        (
            f64::from(scene.x) + self.window_x.get_untracked(),
            f64::from(scene.y) + self.window_y.get_untracked(),
        )
    }

    fn send(&self, data: String) {
        self.shell_state.navigation_swipe.emit(data);
    }

    /// `moveTo(scenePoint)`.
    fn move_to(&self, scene: Point) {
        let at = self.screen_point(scene);
        let origin = self.origin.get();
        self.send(format!(
            "move,{},{},{}",
            self.stamp(),
            number_to_string(at.0 - origin.0),
            number_to_string(at.1 - origin.1)
        ));
    }

    /// An event of the host: through `intercept` (a descendant has the press; `true` = take the gesture over, answered
    /// as `Exclusive`) or through `handle` (the host is the target itself).
    fn on_event(&self, event: &PointerEvent<'_>, intercepting: bool) -> Response {
        let motion = event.motion;
        match motion.action {
            MotionAction::Down => {
                let (Some(window), Some(local)) = (motion.pointers.first(), event.pointers.first())
                else {
                    return Response::Ignore;
                };
                // The same press reaches `intercept` first and then `handle` when nothing below took it.
                if let Some(press) = self.press.get()
                    && press.id == window.id
                    && press.at == window.position
                    && !intercepting
                {
                    return Response::Take;
                }
                self.press.set(None);
                if !self.enabled.get_untracked()
                    || !self.zone.get_untracked().contains(local.position)
                {
                    return Response::Ignore;
                }
                self.press.set(Some(Press {
                    id: window.id,
                    at: window.position,
                }));
                // TouchDragHandler: a press keeps the finger from becoming the compositor's right click.
                if let Some(hyprland) = self.hyprland.upgrade() {
                    hyprland.dispatch(CANCEL_LONG_PRESS_DISPATCH);
                }
                if intercepting {
                    Response::Ignore
                } else {
                    Response::Take
                }
            }
            MotionAction::Move => {
                let Some(press) = self.press.get() else {
                    return Response::Ignore;
                };
                let Some(index) = motion.find_pointer(press.id) else {
                    return Response::Ignore;
                };
                let at = motion.pointers[index].position;
                if self.pulling_prop.get_untracked() {
                    self.last_scene.set(at);
                    self.move_to(at);
                    return Response::Take;
                }
                let distance = f64::from(at.x - press.at.x).hypot(f64::from(at.y - press.at.y));
                if distance <= self.slop.get_untracked().ceil() {
                    return if intercepting {
                        Response::Ignore
                    } else {
                        Response::Take
                    };
                }
                // Past the slop: the pull is the navigation's, from the point the finger went down.
                self.pulling_prop.set(true);
                self.last_scene.set(at);
                let origin = self.screen_point(press.at);
                self.origin.set(origin);
                self.send(format!(
                    "begin,{},{},{},{}",
                    self.screen_name,
                    self.stamp(),
                    number_to_string(origin.0),
                    number_to_string(origin.1)
                ));
                self.move_to(at);
                Response::Exclusive
            }
            MotionAction::Up => {
                let press = self.press.take();
                if self.pulling_prop.get_untracked() {
                    self.pulling_prop.set(false);
                    let at = self.screen_point(self.last_scene.get());
                    let origin = self.origin.get();
                    self.send(format!(
                        "end,{},{},{}",
                        self.stamp(),
                        number_to_string(at.0 - origin.0),
                        number_to_string(at.1 - origin.1)
                    ));
                }
                if press.is_some() && !intercepting {
                    Response::Take
                } else {
                    Response::Ignore
                }
            }
            MotionAction::Cancel => {
                self.cancelled();
                Response::Ignore
            }
            _ => Response::Ignore,
        }
    }

    /// The touch was cancelled (the compositor, an ancestor, the host gone, the pull disabled): a pull under way
    /// sends "cancel".
    fn cancelled(&self) {
        self.press.set(None);
        if self.pulling_prop.get_untracked() {
            self.pulling_prop.set(false);
            self.send("cancel".to_owned());
        }
    }

    /// `onDrawerPointerPlayed(screen, surface, phase, x, y)`: a finger played by IPC (screen positions): it pulls once
    /// past the slop, as a real one; one that does not is a tap, which is nothing here.
    fn played(&self, played: &PlayedPointer) {
        let surface = self.played_surface.get_untracked();
        if surface.is_empty() || played.screen != self.screen_name || played.surface != surface {
            return;
        }
        match played.phase {
            PointerPhase::Press => {
                self.played_press.set((played.x, played.y));
                self.played_pulling.set(false);
            }
            PointerPhase::Move => {
                let press = self.played_press.get();
                if !self.played_pulling.get()
                    && (played.x - press.0).hypot(played.y - press.1) > self.slop.get_untracked()
                {
                    self.played_pulling.set(true);
                    self.origin.set(press);
                    self.send(format!(
                        "begin,{},{},{},{}",
                        self.screen_name,
                        self.stamp(),
                        number_to_string(press.0),
                        number_to_string(press.1)
                    ));
                }
                if self.played_pulling.get() {
                    let origin = self.origin.get();
                    self.send(format!(
                        "move,{},{},{}",
                        self.stamp(),
                        number_to_string(played.x - origin.0),
                        number_to_string(played.y - origin.1)
                    ));
                }
            }
            PointerPhase::Release | PointerPhase::Cancel => {
                if self.played_pulling.replace(false) {
                    let data = if played.phase == PointerPhase::Cancel {
                        "cancel".to_owned()
                    } else {
                        let origin = self.origin.get();
                        format!(
                            "end,{},{},{}",
                            self.stamp(),
                            number_to_string(played.x - origin.0),
                            number_to_string(played.y - origin.1)
                        )
                    };
                    self.send(data);
                }
            }
        }
    }

    /// Replaces `Date.now()` (tests).
    #[cfg(test)]
    fn set_clock(&self, now: impl Fn() -> f64 + 'static) {
        *self.clock.borrow_mut() = Rc::new(now);
    }
}

impl Drop for NavigationPull {
    fn drop(&mut self) {
        if let (Some(host), Some(handler)) = (self.host.upgrade(), self.handler.borrow_mut().take())
        {
            host.handlers().remove(&handler);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::geom::{Point, Rect, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;
    use hypertk::{DragHandler, Item, TapHandler};

    use super::NavigationPull;
    use crate::context::{HeadlessOptions, Shell, ShellContext};
    use crate::core::shell_state::{PlayedPointer, PointerPhase};
    use crate::services::hyprland::CANCEL_LONG_PRESS_DISPATCH;

    const SCREEN: &str = "HEADLESS-1";

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        pull: Rc<NavigationPull>,
        /// The child's taps and its tap's cancels.
        taps: Rc<Cell<u32>>,
        tap_cancels: Rc<Cell<u32>>,
        child_drag: DragHandler,
        sent: Rc<RefCell<Vec<String>>>,
    }

    /// A 400 × 800 window whose content item hosts the pull over its lowest 40 px (zone (0, 760, 400, 40)), with a
    /// child over the whole window that takes presses (a tap handler and a drag with a 20 px threshold, as the dock's).
    /// The window stands at (10, 1000) on its output; the clock says 4294967296 + 1234.5.
    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec![SCREEN.to_owned()],
            ..HeadlessOptions::default()
        });
        let window = HeadlessWindow::new(Size::new(400.0, 800.0));
        let host = window.content_item();
        let child = Item::new();
        host.add_child(&child);
        child.width.set(400.0);
        child.height.set(800.0);
        let tap = TapHandler::new(&child);
        let taps = Rc::new(Cell::new(0));
        {
            let taps = taps.clone();
            tap.tapped
                .connect(move |_| taps.set(taps.get() + 1))
                .detach();
        }
        let tap_cancels = Rc::new(Cell::new(0));
        {
            let tap_cancels = tap_cancels.clone();
            tap.canceled
                .connect(move |()| tap_cancels.set(tap_cancels.get() + 1))
                .detach();
        }
        let child_drag = DragHandler::new(&child);
        child_drag.target.set(None);
        child_drag.drag_threshold.set(Some(20.0));
        let pull = NavigationPull::new(&shell, &host, SCREEN);
        pull.zone.set(Rect::new(0.0, 760.0, 400.0, 40.0));
        pull.window_x.set(10.0);
        pull.window_y.set(1000.0);
        pull.slop.set(7.5);
        pull.set_clock(|| 4_294_967_296.0 + 1234.5);
        let sent = Rc::new(RefCell::new(Vec::new()));
        {
            let sent = sent.clone();
            shell
                .shell_state
                .navigation_swipe
                .connect(move |data| sent.borrow_mut().push(data.clone()))
                .detach();
        }
        window.frame(ms(16));
        Fixture {
            shell,
            window,
            pull,
            taps,
            tap_cancels,
            child_drag,
            sent,
        }
    }

    fn touch(f: &Fixture, action: MotionAction, x: f32, y: f32, t: u64) {
        f.window
            .motion(action, DeviceClass::TouchScreen, Point::new(x, y), ms(t));
    }

    #[test]
    fn a_tap_in_the_zone_reaches_the_child_and_keeps_the_finger() {
        let f = fixture();
        touch(&f, MotionAction::Down, 200.0, 780.0, 100);
        assert_eq!(
            f.shell.services.hyprland.dispatched(),
            [CANCEL_LONG_PRESS_DISPATCH],
            "the press keeps the finger"
        );
        touch(&f, MotionAction::Move, 203.0, 776.0, 116);
        touch(&f, MotionAction::Up, 203.0, 776.0, 132);
        assert_eq!(f.taps.get(), 1, "the tap stays with what lies below");
        assert!(f.sent.borrow().is_empty());
        assert!(!f.pull.pulling.get());
        // Above the zone the pull does nothing at all.
        touch(&f, MotionAction::Down, 200.0, 700.0, 200);
        touch(&f, MotionAction::Move, 200.0, 600.0, 216);
        touch(&f, MotionAction::Up, 200.0, 600.0, 232);
        assert!(f.sent.borrow().is_empty());
        assert_eq!(f.shell.services.hyprland.dispatched().len(), 1);
    }

    #[test]
    fn a_pull_past_the_slop_sends_the_swipe_and_cancels_the_child() {
        let f = fixture();
        touch(&f, MotionAction::Down, 200.0, 790.0, 100);
        // Within ceil(7.5) = 8 px: nothing yet.
        touch(&f, MotionAction::Move, 200.0, 782.0, 116);
        assert!(f.sent.borrow().is_empty());
        assert!(!f.pull.pulling.get());
        // Past it: begin at the press point and a move to here, in the screen's px; the child's press is cancelled.
        touch(&f, MotionAction::Move, 203.0, 780.0, 132);
        assert!(f.pull.pulling.get());
        touch(&f, MotionAction::Move, 206.0, 700.0, 148);
        touch(&f, MotionAction::Up, 206.0, 700.0, 164);
        assert!(!f.pull.pulling.get());
        assert_eq!(
            *f.sent.borrow(),
            [
                "begin,HEADLESS-1,1234,210,1790",
                "move,1234,3,-10",
                "move,1234,6,-90",
                "end,1234,6,-90",
            ]
        );
        assert_eq!(f.taps.get(), 0);
        assert_eq!(f.tap_cancels.get(), 1, "the child's press was cancelled");
        assert!(!f.child_drag.active.get(), "the child never dragged");
    }

    #[test]
    fn the_pull_takes_over_before_a_childs_drag_of_the_same_threshold() {
        let f = fixture();
        f.child_drag.drag_threshold.set(Some(8.0));
        touch(&f, MotionAction::Down, 200.0, 790.0, 100);
        touch(&f, MotionAction::Move, 200.0, 770.0, 116);
        assert!(f.pull.pulling.get());
        assert!(!f.child_drag.active.get());
        touch(&f, MotionAction::Up, 200.0, 760.0, 132);
        assert_eq!(f.sent.borrow().len(), 3);
        assert_eq!(f.sent.borrow()[2], "end,1234,0,-20");
    }

    #[test]
    fn a_compositor_cancel_sends_cancel() {
        let f = fixture();
        touch(&f, MotionAction::Down, 100.0, 790.0, 100);
        touch(&f, MotionAction::Move, 100.0, 760.0, 116);
        assert!(f.pull.pulling.get());
        touch(&f, MotionAction::Cancel, 100.0, 760.0, 132);
        assert!(!f.pull.pulling.get());
        assert_eq!(
            *f.sent.borrow(),
            [
                "begin,HEADLESS-1,1234,110,1790",
                "move,1234,0,-30",
                "cancel"
            ]
        );
        // A cancel before the slop sends nothing.
        touch(&f, MotionAction::Down, 100.0, 790.0, 200);
        touch(&f, MotionAction::Cancel, 100.0, 790.0, 216);
        assert_eq!(f.sent.borrow().len(), 3);
    }

    #[test]
    fn disabled_it_takes_nothing_and_a_mouse_never_pulls() {
        let f = fixture();
        f.pull.enabled.set(false);
        touch(&f, MotionAction::Down, 100.0, 790.0, 100);
        touch(&f, MotionAction::Move, 100.0, 700.0, 116);
        touch(&f, MotionAction::Up, 100.0, 700.0, 132);
        assert!(f.sent.borrow().is_empty());
        assert!(f.shell.services.hyprland.dispatched().is_empty());
        f.pull.enabled.set(true);
        f.window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            Point::new(100.0, 790.0),
            ms(200),
        );
        f.window.motion(
            MotionAction::Move,
            DeviceClass::Mouse,
            Point::new(100.0, 700.0),
            ms(216),
        );
        f.window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            Point::new(100.0, 700.0),
            ms(232),
        );
        assert!(f.sent.borrow().is_empty());
        // Disabled while it pulls: a cancel.
        touch(&f, MotionAction::Down, 100.0, 790.0, 300);
        touch(&f, MotionAction::Move, 100.0, 750.0, 316);
        assert!(f.pull.pulling.get());
        f.pull.enabled.set(false);
        assert!(!f.pull.pulling.get());
        assert_eq!(f.sent.borrow().last().map(String::as_str), Some("cancel"));
    }

    #[test]
    fn played_fingers_pull_past_the_slop() {
        let f = fixture();
        let play = |surface: &str, phase: PointerPhase, x: f64, y: f64| {
            f.shell
                .shell_state
                .drawer_pointer_played
                .emit(PlayedPointer {
                    screen: SCREEN.to_owned(),
                    surface: surface.to_owned(),
                    phase,
                    x,
                    y,
                });
        };
        // No played surface: nothing.
        play("navigation", PointerPhase::Press, 100.0, 1790.0);
        play("navigation", PointerPhase::Move, 100.0, 1700.0);
        play("navigation", PointerPhase::Release, 100.0, 1700.0);
        assert!(f.sent.borrow().is_empty());
        f.pull.played_surface.set("navigation".to_owned());
        // A tap: nothing.
        play("navigation", PointerPhase::Press, 100.0, 1790.0);
        play("navigation", PointerPhase::Move, 104.0, 1785.0);
        play("navigation", PointerPhase::Release, 104.0, 1785.0);
        assert!(f.sent.borrow().is_empty());
        // Another surface: nothing.
        play("dock", PointerPhase::Press, 100.0, 1790.0);
        play("dock", PointerPhase::Move, 100.0, 1700.0);
        assert!(f.sent.borrow().is_empty());
        // A pull: begin at the press, moves, end.
        play("navigation", PointerPhase::Press, 100.0, 1790.0);
        play("navigation", PointerPhase::Move, 100.0, 1782.0);
        play("navigation", PointerPhase::Move, 100.0, 1700.5);
        play("navigation", PointerPhase::Release, 100.0, 1600.0);
        // A pull cancelled.
        play("navigation", PointerPhase::Press, 10.0, 1790.0);
        play("navigation", PointerPhase::Move, 30.0, 1790.0);
        play("navigation", PointerPhase::Cancel, 30.0, 1790.0);
        assert_eq!(
            *f.sent.borrow(),
            [
                "begin,HEADLESS-1,1234,100,1790",
                "move,1234,0,-8",
                "move,1234,0,-89.5",
                "end,1234,0,-190",
                "begin,HEADLESS-1,1234,10,1790",
                "move,1234,20,0",
                "cancel",
            ]
        );
    }

    #[test]
    fn dropped_it_detaches_from_the_host() {
        let f = fixture();
        let host = f.window.content_item();
        let before = host.handlers().len();
        let Fixture {
            window, pull, sent, ..
        } = f;
        drop(pull);
        assert_eq!(host.handlers().len(), before - 1);
        for (action, y, t) in [
            (MotionAction::Down, 790.0, 100),
            (MotionAction::Move, 700.0, 116),
        ] {
            window.motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(100.0, y),
                ms(t),
            );
        }
        assert!(sent.borrow().is_empty());
    }
}
