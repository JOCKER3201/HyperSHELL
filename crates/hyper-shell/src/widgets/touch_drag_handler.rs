// Ported from hyper-shell (Apache-2.0):
//   Widgets/TouchDragHandler.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML `DragHandler` it extends is HyperTK's `DragHandler` (`drag`: target none, fingers and pens), whose
// props the users set and read as the QML sets and reads the inherited ones (`enabled`, `x_axis`, `y_axis`,
// `drag_threshold`, `active`, `centroid`, `active_translation`). HyperTK's drag handler has no `canceled` signal and no
// grab transitions; a passive handler on the same item (`LiftWatch`) tells the ends apart instead: HyperTK's passive
// handlers see every event before it is dispatched (`hypertk::handlers`, "Dispatch"), so the watch sees the finger's
// `Up` while the drag is still active, and a drag that ends without that `Up` (an ancestor took the gesture, the
// compositor cancelled the touch, the item went away) was cancelled. The end is therefore settled at once, where Qt
// needs a turn of the event loop (`Qt.callLater`); `lifting` is true only while it is settled. The press that keeps
// the finger (`onGrabChanged` GrabPassive) is the watch's `Down` while the drag is enabled. `centroid.scenePosition`
// and `scenePressPosition` are `scene_position()` and `scene_press_position()`: the centroid mapped to the window,
// less the translation for the press (as dock.rs reads its drag).
//
// PORT: HyperTK's dispatch never lets an ancestor take a gesture from a drag that is already active (an active drag
// answers `Response::Exclusive`, which keeps every ancestor from intercepting, as QML's exclusive grab without
// `grabPermissions` would): an ancestor whose drag passes its threshold first takes the gesture before this drag
// activates, so it gets neither signal, as the QML handler that never turned active. `cancelled` comes from the
// compositor's cancel (HyperTK's `Cancel` motion) and from an item that goes away mid-drag.
//
// PORT: the samples are stamped with `now_ms()` (`Date.now()`) through a private replaceable clock, so that the tests
// know the times the velocity is computed from.
//
// Owner: next-frame-dock (docs/NEXT-PORT.md).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::drawer::{self, Axis, Sample};
use hypertk::core::geom::Point;
use hypertk::handlers::{Handler, PointerEvent, Response};
use hypertk::input::{DeviceSet, MotionAction};
use hypertk::item::WeakItem;
use hypertk::{DragHandler, Item, Memo, Prop, Signal, Subscription};

use crate::core::now_ms;
use crate::services::hyprland::{CANCEL_LONG_PRESS_DISPATCH, HyprlandState};

/// A finger's or a pen's drag for the shell's swipes, which tells the three ways a drag ends apart and keeps the
/// finger:
/// - `lifted(velocity_x, velocity_y)`: the finger lifted; its speed over the last moves only (`drawer::velocity`'s
///   horizon and stop detection, logical px per ms), none for a finger that rested before it lifted, as Android's
///   VelocityTracker gives;
/// - `cancelled`: the compositor or another handler took the touch: nothing is to be decided, the swipe goes back as
///   Android's ACTION_CANCEL has it;
/// - a touch press keeps HyperDE's Hyprland from turning a finger that rests half a second into a right click (which
///   cancels the touch): a slow drag that starts with a rest still drags (`hl.dsp.cancel_long_press`).
pub struct TouchDragHandler {
    /// The drag (HyperTK's `DragHandler` on the item, `target` none, `accepted_devices` `DeviceSet::TOUCH`).
    pub drag: DragHandler,
    /// `lifting`: the drag has ended and its end is being settled (keeps `enabled` bindings true meanwhile).
    pub lifting: Memo<bool>,
    /// `lastScene`: the finger's last point while it dragged, in the window's coordinates.
    pub last_scene: Memo<Point>,
    /// `lifted(velocityX, velocityY)`, logical px per ms.
    pub lifted: Signal<(f64, f64)>,
    /// `cancelled`.
    pub cancelled: Signal<()>,
    item: WeakItem,
    lifting_prop: Prop<bool>,
    last_scene_prop: Prop<Point>,
    /// `samples`: the finger's way while it drags, window coordinates, ms.
    samples: RefCell<Vec<Sample>>,
    watch: Rc<LiftWatch>,
    /// `Date.now()`.
    clock: RefCell<Rc<dyn Fn() -> f64>>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// The passive handler beside the drag: it sees the finger's `Up` before the drag does, and keeps the finger on a
/// touch press.
struct LiftWatch {
    drag: DragHandler,
    hyprland: Weak<HyprlandState>,
    /// The finger lifted while the drag was active.
    lifted: Cell<bool>,
}

impl Handler for LiftWatch {
    fn devices(&self) -> DeviceSet {
        DeviceSet::TOUCH
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn is_passive(&self) -> bool {
        true
    }

    fn handle(&self, event: &PointerEvent<'_>) -> Response {
        match event.motion.action {
            MotionAction::Down => {
                self.lifted.set(false);
                // onGrabChanged: GrabPassive && !active → the compositor keeps this touch.
                if self.drag.enabled.get_untracked()
                    && !self.drag.active.get_untracked()
                    && let Some(hyprland) = self.hyprland.upgrade()
                {
                    hyprland.dispatch(CANCEL_LONG_PRESS_DISPATCH);
                }
                Response::Take
            }
            MotionAction::Up => {
                if self.drag.active.get_untracked() {
                    self.lifted.set(true);
                }
                Response::Take
            }
            _ => Response::Take,
        }
    }

    fn cancel(&self) {}
}

impl TouchDragHandler {
    /// A drag on `item` (fingers and pens, no target); a touch press dispatches `CANCEL_LONG_PRESS_DISPATCH` to
    /// `hyprland`.
    pub fn new(item: &Item, hyprland: &Rc<HyprlandState>) -> Rc<TouchDragHandler> {
        let drag = DragHandler::new(item);
        drag.target.set(None);
        drag.accepted_devices.set(DeviceSet::TOUCH);
        let watch = Rc::new(LiftWatch {
            drag: drag.clone(),
            hyprland: Rc::downgrade(hyprland),
            lifted: Cell::new(false),
        });
        item.handlers().add(watch.clone());
        let lifting_prop = Prop::new(false);
        let last_scene_prop = Prop::new(Point::ZERO);
        let handler = Rc::new(TouchDragHandler {
            drag,
            lifting: lifting_prop.read_only(),
            last_scene: last_scene_prop.read_only(),
            lifted: Signal::new(),
            cancelled: Signal::new(),
            item: item.downgrade(),
            lifting_prop,
            last_scene_prop,
            samples: RefCell::new(Vec::new()),
            watch,
            clock: RefCell::new(Rc::new(now_ms)),
            _subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        let weak = Rc::downgrade(&handler);
        subscriptions.push(handler.drag.active.on_change(move |&active| {
            if let Some(handler) = weak.upgrade() {
                handler.active_changed(active);
            }
        }));
        let weak = Rc::downgrade(&handler);
        subscriptions.push(handler.drag.centroid.on_change(move |_| {
            if let Some(handler) = weak.upgrade() {
                handler.centroid_changed();
            }
        }));
        *handler._subscriptions.borrow_mut() = subscriptions;
        handler
    }

    /// `Date.now()`.
    fn now(&self) -> f64 {
        let clock = self.clock.borrow().clone();
        clock()
    }

    /// Replaces the clock that stamps the samples (tests).
    #[cfg(test)]
    pub fn set_clock(&self, now: impl Fn() -> f64 + 'static) {
        *self.clock.borrow_mut() = Rc::new(now);
    }

    /// `centroid.scenePosition`: the drag's point in the window's coordinates (untracked).
    pub fn scene_position(&self) -> Point {
        let centroid = self.drag.centroid.get_untracked();
        self.item
            .upgrade()
            .map_or(centroid, |item| item.map_to_item(centroid, None))
    }

    /// `centroid.scenePressPosition`: where the finger went down, in the window's coordinates (untracked).
    pub fn scene_press_position(&self) -> Point {
        self.scene_position() - self.drag.translation.get_untracked()
    }

    /// `onActiveChanged`.
    fn active_changed(&self, active: bool) {
        if active {
            self.lifting_prop.set(false);
            let at = self.scene_position();
            self.last_scene_prop.set(at);
            *self.samples.borrow_mut() =
                drawer::add_sample(&[], self.now(), f64::from(at.x), f64::from(at.y));
            return;
        }
        // settle(): the watch saw the finger lift while the drag was active, or the drag was cancelled.
        self.lifting_prop.set(true);
        let lifted = self.watch.lifted.replace(false);
        self.lifting_prop.set(false);
        if !lifted {
            self.cancelled.emit(());
            return;
        }
        let at = self.last_scene_prop.get_untracked();
        let samples = drawer::add_sample(
            &self.samples.borrow(),
            self.now(),
            f64::from(at.x),
            f64::from(at.y),
        );
        let velocity = (
            drawer::velocity(&samples, Axis::X),
            drawer::velocity(&samples, Axis::Y),
        );
        *self.samples.borrow_mut() = samples;
        self.lifted.emit(velocity);
    }

    /// `onCentroidChanged`.
    fn centroid_changed(&self) {
        if !self.drag.active.get_untracked() {
            return;
        }
        let at = self.scene_position();
        self.last_scene_prop.set(at);
        let samples = drawer::add_sample(
            &self.samples.borrow(),
            self.now(),
            f64::from(at.x),
            f64::from(at.y),
        );
        *self.samples.borrow_mut() = samples;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::Item;
    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use hyper_shell_logic::core::drawer::{self, Axis};

    use super::TouchDragHandler;
    use crate::services::hyprland::{CANCEL_LONG_PRESS_DISPATCH, HyprlandState};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A finger dragging down from (100, 100) by 20 px a step, `steps` times, from `t`.
    fn drag(window: &HeadlessWindow, device: DeviceClass, t: u64, steps: u64) {
        window.motion(MotionAction::Down, device, Point::new(100.0, 100.0), ms(t));
        for step in 1..=steps {
            window.motion(
                MotionAction::Move,
                device,
                Point::new(100.0, 100.0 + 20.0 * step as f32),
                ms(t + 16 * step),
            );
        }
    }

    // The contract phase's smoke test: a lift, a cancel by the compositor and a mouse are told apart, and a touch
    // press asks the compositor to keep the finger (next-frame-dock adds the velocity, an ancestor's take-over and the
    // rest).
    #[test]
    fn a_lift_a_cancel_and_a_mouse_are_told_apart() {
        let window = HeadlessWindow::new(Size::new(400.0, 400.0));
        let item = Item::new();
        window.content_item().add_child(&item);
        item.width.set(400.0);
        item.height.set(400.0);
        let hyprland = HyprlandState::headless();
        let handler = TouchDragHandler::new(&item, &hyprland);
        let ends = Rc::new(RefCell::new(Vec::<&str>::new()));
        {
            let ends = ends.clone();
            handler
                .lifted
                .connect(move |_| ends.borrow_mut().push("lifted"))
                .detach();
        }
        {
            let ends = ends.clone();
            handler
                .cancelled
                .connect(move |()| ends.borrow_mut().push("cancelled"))
                .detach();
        }
        window.frame(ms(16));

        drag(&window, DeviceClass::TouchScreen, 100, 5);
        assert_eq!(hyprland.dispatched(), [CANCEL_LONG_PRESS_DISPATCH]);
        assert!(handler.drag.active.get());
        window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            Point::new(100.0, 200.0),
            ms(200),
        );
        assert!(!handler.drag.active.get());
        assert_eq!(*ends.borrow(), ["lifted"]);
        assert_eq!(handler.last_scene.get(), Point::new(100.0, 200.0));

        drag(&window, DeviceClass::TouchScreen, 300, 5);
        assert!(handler.drag.active.get());
        window.motion(
            MotionAction::Cancel,
            DeviceClass::TouchScreen,
            Point::new(100.0, 200.0),
            ms(400),
        );
        assert!(!handler.drag.active.get());
        assert_eq!(*ends.borrow(), ["lifted", "cancelled"]);

        drag(&window, DeviceClass::Mouse, 500, 5);
        window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            Point::new(100.0, 200.0),
            ms(600),
        );
        assert_eq!(
            *ends.borrow(),
            ["lifted", "cancelled"],
            "a mouse does not swipe"
        );
        assert_eq!(
            hyprland.dispatched().len(),
            2,
            "one dispatch per touch press"
        );
    }

    /// An item filling a 400 × 400 headless window with a handler on it, and the ends it signalled.
    struct Fixture {
        window: HeadlessWindow,
        item: Item,
        hyprland: Rc<HyprlandState>,
        handler: Rc<TouchDragHandler>,
        ends: Rc<RefCell<Vec<String>>>,
        velocities: Rc<RefCell<Vec<(f64, f64)>>>,
        clock: Rc<std::cell::Cell<f64>>,
    }

    fn fixture() -> Fixture {
        let window = HeadlessWindow::new(Size::new(400.0, 400.0));
        let item = Item::new();
        window.content_item().add_child(&item);
        item.width.set(400.0);
        item.height.set(400.0);
        let hyprland = HyprlandState::headless();
        let handler = TouchDragHandler::new(&item, &hyprland);
        let clock = Rc::new(std::cell::Cell::new(0.0));
        {
            let clock = clock.clone();
            handler.set_clock(move || clock.get());
        }
        let ends = Rc::new(RefCell::new(Vec::new()));
        let velocities = Rc::new(RefCell::new(Vec::new()));
        {
            let (ends, velocities) = (ends.clone(), velocities.clone());
            handler
                .lifted
                .connect(move |&velocity| {
                    ends.borrow_mut().push("lifted".to_owned());
                    velocities.borrow_mut().push(velocity);
                })
                .detach();
        }
        {
            let ends = ends.clone();
            handler
                .cancelled
                .connect(move |()| ends.borrow_mut().push("cancelled".to_owned()))
                .detach();
        }
        window.frame(ms(16));
        Fixture {
            window,
            item,
            hyprland,
            handler,
            ends,
            velocities,
            clock,
        }
    }

    impl Fixture {
        /// A finger's event at `at`, the clock at `t` ms.
        fn touch(&self, action: MotionAction, at: (f32, f32), t: u64) {
            self.clock.set(t as f64);
            self.window.motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(at.0, at.1),
                ms(t),
            );
        }
    }

    #[test]
    fn a_lift_gives_the_velocity_of_the_last_moves() {
        let f = fixture();
        // Down at (100, 100), then up by 20 px every 16 ms: the first move passes the touch slop (8 dp at 1 px/dp) and
        // activates the drag there; the finger lifts where it last moved, 16 ms later.
        f.touch(MotionAction::Down, (100.0, 100.0), 1000);
        assert_eq!(f.hyprland.dispatched(), [CANCEL_LONG_PRESS_DISPATCH]);
        for step in 1..=5u64 {
            f.touch(
                MotionAction::Move,
                (100.0, 100.0 - 20.0 * step as f32),
                1000 + 16 * step,
            );
        }
        assert!(f.handler.drag.active.get());
        assert!(!f.handler.lifting.get());
        f.touch(MotionAction::Up, (100.0, 0.0), 1096);
        assert_eq!(*f.ends.borrow(), ["lifted"]);
        // The samples TouchDragHandler.qml takes: the point where it turned active, every change of the centroid
        // while active, and the last point again at the lift (Drawer.addSample, Date.now()).
        let mut samples = drawer::add_sample(&[], 1016.0, 100.0, 80.0);
        for step in 2..=5u64 {
            samples = drawer::add_sample(
                &samples,
                (1000 + 16 * step) as f64,
                100.0,
                100.0 - 20.0 * step as f64,
            );
        }
        samples = drawer::add_sample(&samples, 1096.0, 100.0, 0.0);
        let expected = (
            drawer::velocity(&samples, Axis::X),
            drawer::velocity(&samples, Axis::Y),
        );
        assert_eq!(*f.velocities.borrow(), [expected]);
        assert!(expected.1 < -1.0, "up at 1.25 px/ms: {expected:?}");
        assert_eq!(f.handler.last_scene.get(), Point::new(100.0, 0.0));
        assert!(!f.handler.lifting.get(), "settled at once");
    }

    #[test]
    fn a_finger_that_rested_before_it_lifted_has_no_speed() {
        let f = fixture();
        f.touch(MotionAction::Down, (100.0, 300.0), 1000);
        for step in 1..=4u64 {
            f.touch(
                MotionAction::Move,
                (100.0, 300.0 - 30.0 * step as f32),
                1000 + 16 * step,
            );
        }
        // Resting 200 ms (past POINTER_STOPPED_MS) before the lift: a new history of one sample, no speed.
        f.touch(MotionAction::Up, (100.0, 180.0), 1264);
        assert_eq!(*f.ends.borrow(), ["lifted"]);
        assert_eq!(*f.velocities.borrow(), [(0.0, 0.0)]);
    }

    #[test]
    fn a_drag_taken_by_an_ancestor_before_it_turns_active_is_never_a_lift() {
        // The ancestor's drag (threshold 4 px) passes its threshold before this one's (ceil of 40 px): it takes the
        // gesture over, and this drag, never active, says nothing.
        let window = HeadlessWindow::new(Size::new(400.0, 400.0));
        let parent = Item::new();
        window.content_item().add_child(&parent);
        parent.width.set(400.0);
        parent.height.set(400.0);
        let ancestor = hypertk::DragHandler::new(&parent);
        ancestor.target.set(None);
        ancestor.drag_threshold.set(Some(4.0));
        let item = Item::new();
        parent.add_child(&item);
        item.width.set(400.0);
        item.height.set(400.0);
        let hyprland = HyprlandState::headless();
        let handler = TouchDragHandler::new(&item, &hyprland);
        handler.drag.drag_threshold.set(Some(40.0));
        let ends = Rc::new(RefCell::new(Vec::<&str>::new()));
        {
            let ends = ends.clone();
            handler
                .lifted
                .connect(move |_| ends.borrow_mut().push("lifted"))
                .detach();
        }
        {
            let ends = ends.clone();
            handler
                .cancelled
                .connect(move |()| ends.borrow_mut().push("cancelled"))
                .detach();
        }
        window.frame(ms(16));
        let touch = |action, y: f32, t: u64| {
            window.motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(100.0, y),
                ms(t),
            );
        };
        touch(MotionAction::Down, 300.0, 1000);
        for step in 1..=10u64 {
            touch(
                MotionAction::Move,
                300.0 - 10.0 * step as f32,
                1000 + 16 * step,
            );
        }
        assert!(ancestor.active.get(), "the ancestor took the gesture");
        assert!(!handler.drag.active.get());
        touch(MotionAction::Up, 200.0, 1200);
        assert!(
            ends.borrow().is_empty(),
            "neither signal: {:?}",
            ends.borrow()
        );
        // The other way round: this drag turns active first and keeps the gesture (no ancestor intercepts an active
        // drag); it lifts.
        ancestor.drag_threshold.set(Some(60.0));
        handler.drag.drag_threshold.set(Some(4.0));
        touch(MotionAction::Down, 300.0, 2000);
        for step in 1..=10u64 {
            touch(
                MotionAction::Move,
                300.0 - 10.0 * step as f32,
                2000 + 16 * step,
            );
        }
        assert!(handler.drag.active.get());
        assert!(!ancestor.active.get());
        touch(MotionAction::Up, 200.0, 2200);
        assert_eq!(*ends.borrow(), ["lifted"]);
    }

    #[test]
    fn a_drag_that_never_passed_its_threshold_says_nothing() {
        let f = fixture();
        f.touch(MotionAction::Down, (100.0, 100.0), 1000);
        f.touch(MotionAction::Move, (100.0, 104.0), 1016);
        f.touch(MotionAction::Up, (100.0, 104.0), 1032);
        f.touch(MotionAction::Down, (100.0, 100.0), 1100);
        f.touch(MotionAction::Move, (103.0, 100.0), 1116);
        f.touch(MotionAction::Cancel, (103.0, 100.0), 1132);
        assert!(f.ends.borrow().is_empty(), "{:?}", f.ends.borrow());
        assert!(!f.handler.drag.active.get());
        // Each touch press kept the finger.
        assert_eq!(f.hyprland.dispatched().len(), 2);
    }

    #[test]
    fn a_disabled_handler_neither_drags_nor_keeps_the_finger() {
        let f = fixture();
        f.handler.drag.enabled.set(false);
        f.touch(MotionAction::Down, (100.0, 100.0), 1000);
        for step in 1..=5u64 {
            f.touch(
                MotionAction::Move,
                (100.0, 100.0 + 20.0 * step as f32),
                1000 + 16 * step,
            );
        }
        f.touch(MotionAction::Up, (100.0, 200.0), 1100);
        assert!(f.hyprland.dispatched().is_empty(), "no dispatch");
        assert!(f.ends.borrow().is_empty());
        // Enabled while it drags already: the press of a drag under way keeps nothing more.
        f.handler.drag.enabled.set(true);
        f.touch(MotionAction::Down, (100.0, 100.0), 2000);
        f.touch(MotionAction::Move, (100.0, 140.0), 2016);
        assert!(f.handler.drag.active.get());
        assert_eq!(f.hyprland.dispatched(), [CANCEL_LONG_PRESS_DISPATCH]);
        f.touch(MotionAction::Up, (100.0, 140.0), 2032);
        assert_eq!(*f.ends.borrow(), ["lifted"]);
    }

    #[test]
    fn an_item_destroyed_mid_drag_cancels_it() {
        let f = fixture();
        f.touch(MotionAction::Down, (100.0, 100.0), 1000);
        f.touch(MotionAction::Move, (100.0, 140.0), 1016);
        assert!(f.handler.drag.active.get());
        f.item.destroy();
        f.touch(MotionAction::Move, (100.0, 160.0), 1032);
        assert!(!f.handler.drag.active.get());
        assert_eq!(*f.ends.borrow(), ["cancelled"]);
    }

    #[test]
    fn the_scene_positions_are_in_the_window() {
        let window = HeadlessWindow::new(Size::new(400.0, 400.0));
        let item = Item::new();
        window.content_item().add_child(&item);
        item.x.set(50.0);
        item.y.set(60.0);
        item.width.set(200.0);
        item.height.set(200.0);
        let hyprland = HyprlandState::headless();
        let handler = TouchDragHandler::new(&item, &hyprland);
        window.frame(ms(16));
        let touch = |action, at: Point, t: u64| {
            window.motion(action, DeviceClass::TouchScreen, at, ms(t));
        };
        touch(MotionAction::Down, Point::new(100.0, 100.0), 1000);
        touch(MotionAction::Move, Point::new(100.0, 130.0), 1016);
        touch(MotionAction::Move, Point::new(110.0, 150.0), 1032);
        assert!(handler.drag.active.get());
        assert_eq!(handler.scene_position(), Point::new(110.0, 150.0));
        assert_eq!(handler.scene_press_position(), Point::new(100.0, 100.0));
        assert_eq!(handler.last_scene.get(), Point::new(110.0, 150.0));
        touch(MotionAction::Up, Point::new(110.0, 150.0), 1048);
    }
}
