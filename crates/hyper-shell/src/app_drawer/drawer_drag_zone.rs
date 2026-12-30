// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/DrawerDragZone.qml
// See LICENSES/Apache-2.0.txt.
//
// A part of all apps that a drag closes it from, towards the dock's edge, all apps following the finger or the pen one
// to one from the touch slop on (a mouse does not swipe: Escape, a click beside all apps or the dock's button close it)
// (ShellState's drawer drag, Launcher3's rules in Core/js/drawer.js): the header and the empty space around the list
// always, the list only while it is scrolled to its top, as Launcher3 closes all apps with a swipe at the top of its
// list (ActivityAllAppsContainerView.shouldContainerScroll). While all apps still moves, a drag here anywhere catches
// it, either way and at any angle, and the list stays still. A drag over the list along the list's own axis that does
// not move all apps scrolls the list, as the list itself would. Once a drag moves all apps, nothing else takes the
// finger until it lifts: the list neither (DrawerContent.qml keeps the list still while all apps is not open).
// Positions are the screen's (the window's): the zone moves with all apps. While an icon is lifted or dragged from all
// apps, or a pointer presses an icon (which a drag past the slop lifts), the zone stands aside: the drag is the icon's
// (Core/DragController.qml).
//
// HyperWM turns a finger resting half a second into a right click, cancelling the touch first: all apps'
// window-level pointer (DrawerContent.qml) keeps every touch on it with HyperWM's `cancellongpress` dispatcher.
//
// The touch cancelled (Qt or the compositor took it) decides nothing: the list stays where it is, all apps settles
// where it is nearest, with no speed (Launcher3 ends a cancelled drag with none).
//
// PORT: the `TouchDragHandler`'s `grabPermissions` (taking over from items and other handler types) are HyperTK's
// interception: what the zone lies over is its descendants (DrawerContent puts the search field in the header zone and
// the grid in the list zone), and an ancestor's drag handler takes the gesture past its threshold from them, as a
// `ViewGroup` intercepts. `centroid.scenePressPosition` is `TouchDragHandler::scene_press_position` (the scene position
// less the handler's translation: the handler has no target). The handler's activation and its moves arrive together
// after HyperTK's input batch: one handler follows both (`followHandler`), press and move on activation, a move on each
// later change; the end is the handler's `lifted` (the release at its last point) or `cancelled`. `swipe` is a binding
// in the QML: a new swipe whenever the axis or the slop change. The list's origin and margins are 0 (HyperTK's views
// have none).
//
// Owner: p3-drawer-navigation.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hyper_shell_logic::core::drawer::{self, Axis, Sample, Swipe};
use hypertk::core::geom::Point;
use hypertk::handlers::DragAxisConfig;
use hypertk::{Flickable, Item, Memo, Prop, Subscription};

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::shell_state::DrawerState;
use crate::widgets::touch_drag_handler::TouchDragHandler;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// What the drag in progress does (`mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZoneMode {
    /// `""`: not known yet.
    #[default]
    Undecided,
    /// `"drawer"`: all apps follows it.
    Drawer,
    /// `"scroll"`: the list follows it.
    Scroll,
    /// `"list"`: it may only scroll the list (a played finger on the list away from its top).
    List,
    /// `"none"`.
    None,
}

/// A part of all apps that a drag closes it from, towards the dock's edge (`DrawerDragZone.qml`): a finger or a pen
/// (touch and stylus, never a mouse) past the slop moves all apps one to one (ShellState's drawer drag); over the list
/// it scrolls the list when the drag goes along the list and does not move all apps. Positions are the screen's.
pub struct DrawerDragZone {
    pub item: Item,
    /// `screenName`.
    pub screen_name: String,
    /// `axis`: `X` with the dock on the right, `Y` with it at the bottom.
    pub axis: Prop<Axis>,
    /// `slop` (px).
    pub slop: Prop<f64>,
    /// `list`: the list this zone lies over, if it does.
    pub list: Option<Flickable>,
    /// `standAside`: an icon's drag has the finger.
    pub stand_aside: Prop<bool>,
    /// `listAtTop`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub list_at_top: Memo<bool>,
    /// `settled`: all apps open and still.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub settled: Memo<bool>,
    /// `takesDrags`: `!standAside && (!settled || Drawer.closesFrom(list ? "list" : "empty", listAtTop))`.
    pub takes_drags: Memo<bool>,
    /// `mode`.
    pub mode: Prop<ZoneMode>,
    /// `swipe`: `Drawer.createSwipe(axis, slop)`.
    swipe: RefCell<Swipe>,
    /// `scrollStart`, `scrollFrom`, `samples`.
    scroll_start: Cell<f64>,
    scroll_from: Cell<f64>,
    samples: RefCell<Vec<Sample>>,
    shell: Shell,
    /// The `TouchDragHandler`.
    handler: Rc<TouchDragHandler>,
    /// The handler was active at its last change.
    handler_active: Cell<bool>,
    _subscriptions: RefCell<Vec<Subscription>>,
    /// `(axis, slop)`, which the swipe follows.
    _params: RefCell<Option<Memo<(Axis, f64)>>>,
}

impl DrawerDragZone {
    /// A zone of a screen's all apps, over `list` when given; its `TouchDragHandler` (touch and stylus, the axis only,
    /// threshold `ceil(slop)`, taking over from items) feeds the `pointer_*` functions.
    pub fn new(shell: &Shell, screen_name: &str, list: Option<Flickable>) -> Rc<DrawerDragZone> {
        let item = Item::new();
        item.set_debug_name("DrawerDragZone");
        let axis = Prop::new(Axis::Y);
        let slop = Prop::new(0.0_f64);
        let stand_aside = Prop::new(false);
        let list_at_top = match &list {
            Some(list) => {
                let content_y = list.content_y.clone();
                Memo::new(move || f64::from(content_y.get()) <= 0.5)
            }
            None => Prop::new(true).read_only(),
        };
        let settled = {
            let (state, name) = (shell.shell_state.clone(), screen_name.to_owned());
            Memo::new(move || state.drawer_state(&name) == DrawerState::Open)
        };
        let zone = if list.is_some() { "list" } else { "empty" };
        let takes_drags = cloned!(stand_aside, settled, list_at_top => Memo::new(move || {
            !stand_aside.get() && (!settled.get() || drawer::closes_from(zone, list_at_top.get()))
        }));

        let handler = TouchDragHandler::new(&item, &shell.services.hyperwm);
        {
            let (takes_drags, active, lifting, stand_aside) = (
                takes_drags.clone(),
                handler.drag.active.clone(),
                handler.lifting.clone(),
                stand_aside.clone(),
            );
            handler.drag.enabled.bind(move || {
                (takes_drags.get() || active.get() || lifting.get()) && !stand_aside.get()
            });
        }
        handler
            .drag
            .x_axis
            .bind(cloned!(axis => move || DragAxisConfig {
                enabled: axis.get() == Axis::X,
                ..DragAxisConfig::default()
            }));
        handler
            .drag
            .y_axis
            .bind(cloned!(axis => move || DragAxisConfig {
                enabled: axis.get() == Axis::Y,
                ..DragAxisConfig::default()
            }));
        handler
            .drag
            .drag_threshold
            .bind(cloned!(slop => move || Some(slop.get().ceil() as f32)));

        let zone = Rc::new(DrawerDragZone {
            item,
            screen_name: screen_name.to_owned(),
            swipe: RefCell::new(drawer::create_swipe(Axis::Y, 0.0)),
            axis,
            slop,
            list,
            stand_aside,
            list_at_top,
            settled,
            takes_drags,
            mode: Prop::new(ZoneMode::Undecided),
            scroll_start: Cell::new(0.0),
            scroll_from: Cell::new(0.0),
            samples: RefCell::new(Vec::new()),
            shell: shell.clone(),
            handler,
            handler_active: Cell::new(false),
            _subscriptions: RefCell::new(Vec::new()),
            _params: RefCell::new(None),
        });
        zone.connect();
        zone
    }

    fn connect(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        // swipe: Drawer.createSwipe(axis, slop), again whenever they change.
        let params = {
            let (axis, slop) = (self.axis.clone(), self.slop.clone());
            Memo::new(move || (axis.get(), slop.get()))
        };
        let weak = Rc::downgrade(self);
        subscriptions.push(params.on_change(move |&(axis, slop)| {
            if let Some(zone) = weak.upgrade() {
                *zone.swipe.borrow_mut() = drawer::create_swipe(axis, slop);
            }
        }));
        let (axis, slop) = params.get_untracked();
        *self.swipe.borrow_mut() = drawer::create_swipe(axis, slop);
        // The TouchDragHandler: onActiveChanged, onCentroidChanged, onLifted and onCancelled.
        for change in [
            self.handler.drag.active.on_change({
                let weak = Rc::downgrade(self);
                move |_| {
                    if let Some(zone) = weak.upgrade() {
                        zone.follow_handler();
                    }
                }
            }),
            self.handler.drag.centroid.on_change({
                let weak = Rc::downgrade(self);
                move |_| {
                    if let Some(zone) = weak.upgrade() {
                        zone.follow_handler();
                    }
                }
            }),
            self.handler.lifted.connect({
                let weak = Rc::downgrade(self);
                move |_| {
                    if let Some(zone) = weak.upgrade() {
                        let at = zone.handler.last_scene.get_untracked();
                        zone.pointer_release(f64::from(at.x), f64::from(at.y), now_ms());
                    }
                }
            }),
            self.handler.cancelled.connect({
                let weak = Rc::downgrade(self);
                move |()| {
                    if let Some(zone) = weak.upgrade() {
                        zone.pointer_cancel();
                    }
                }
            }),
        ] {
            subscriptions.push(change);
        }
        *self._subscriptions.borrow_mut() = subscriptions;
        *self._params.borrow_mut() = Some(params);
    }

    /// `onActiveChanged` (press and move) and `onCentroidChanged` (a move while active); the end comes as the handler's
    /// `lifted` or `cancelled`.
    fn follow_handler(&self) {
        let active = self.handler.drag.active.get_untracked();
        let was = self.handler_active.replace(active);
        if !active {
            return;
        }
        let at = self.handler.scene_position();
        let (x, y) = (f64::from(at.x), f64::from(at.y));
        if !was {
            let press = self.handler.scene_press_position();
            self.pointer_press(f64::from(press.x), f64::from(press.y), now_ms(), false);
        }
        self.pointer_move(x, y, now_ms());
    }

    /// `pointerPress(x, y, t, listOnly)`.
    pub fn pointer_press(&self, x: f64, y: f64, t: f64, list_only: bool) {
        self.mode.set(if list_only {
            ZoneMode::List
        } else {
            ZoneMode::Undecided
        });
        drawer::swipe_press(&mut self.swipe.borrow_mut(), x, y, t);
    }

    /// `pointerMove(x, y, t)`.
    pub fn pointer_move(&self, x: f64, y: f64, t: f64) {
        let mode = self.mode.get_untracked();
        if mode == ZoneMode::Scroll {
            self.scroll(x, y, t);
            return;
        }
        if mode == ZoneMode::None {
            return;
        }
        if matches!(mode, ZoneMode::Undecided | ZoneMode::Drawer) {
            let state = self.shell.shell_state.drawer_state(&self.screen_name);
            let step = drawer::swipe_move(
                &mut self.swipe.borrow_mut(),
                x,
                y,
                t,
                drawer::directions(state.name()),
                state != DrawerState::Open,
            );
            if let Some(step) = step {
                if step.begin {
                    if !self.shell.shell_state.begin_drawer_drag(&self.screen_name) {
                        drawer::swipe_cancel(&mut self.swipe.borrow_mut());
                        self.mode.set(ZoneMode::None);
                        return;
                    }
                    self.mode.set(ZoneMode::Drawer);
                }
                self.shell
                    .shell_state
                    .drag_drawer(&self.screen_name, step.pixels);
                return;
            }
            // While all apps moves, the list does not scroll.
            if state != DrawerState::Open {
                return;
            }
        }
        // Not a drag of all apps: over the list, along the list's own axis, it scrolls the list.
        let (start_x, start_y) = {
            let swipe = self.swipe.borrow();
            (swipe.start_x, swipe.start_y)
        };
        let dx = x - start_x;
        let dy = y - start_y;
        let slop = self.slop.get_untracked();
        if let Some(list) = &self.list
            && dy.abs() >= slop
            && dy.abs() >= dx.abs()
        {
            drawer::swipe_cancel(&mut self.swipe.borrow_mut());
            self.mode.set(ZoneMode::Scroll);
            self.scroll_start
                .set(f64::from(list.content_y.get_untracked()));
            self.scroll_from.set(y);
            self.samples.borrow_mut().clear();
            self.scroll(x, y, t);
        }
    }

    /// `pointerRelease(x, y, t)`: a scroll ends in a fling of the list; a drag of all apps ends with its velocity.
    pub fn pointer_release(&self, x: f64, y: f64, t: f64) {
        let was = self.mode.get_untracked();
        self.mode.set(ZoneMode::Undecided);
        if was == ZoneMode::Scroll {
            let samples = drawer::add_sample(&self.samples.borrow(), t, x, y);
            let velocity = drawer::velocity(&samples, Axis::Y) * 1000.0;
            *self.samples.borrow_mut() = samples;
            // Flickable.flick takes the finger's velocity in pixels per second, downwards positive.
            if let Some(list) = &self.list {
                list.flick(Point::new(0.0, velocity as f32));
            }
            return;
        }
        let end = drawer::swipe_release(&mut self.swipe.borrow_mut(), x, y, t);
        if end.dragged {
            self.shell
                .shell_state
                .end_drawer_drag(&self.screen_name, end.velocity);
        }
    }

    /// `pointerCancel()`: the touch was cancelled (Qt or the compositor took it): the list stays where it is, all apps
    /// settles where it is nearest, with no speed (Launcher3 ends a cancelled drag with none).
    pub fn pointer_cancel(&self) {
        self.mode.set(ZoneMode::Undecided);
        let end = drawer::swipe_cancel(&mut self.swipe.borrow_mut());
        if end.dragged {
            self.shell
                .shell_state
                .end_drawer_drag(&self.screen_name, 0.0);
        }
    }

    /// `scroll(x, y, t)`: the list follows the finger within its bounds.
    fn scroll(&self, x: f64, y: f64, t: f64) {
        let samples = drawer::add_sample(&self.samples.borrow(), t, x, y);
        *self.samples.borrow_mut() = samples;
        let Some(list) = &self.list else {
            return;
        };
        // originY - topMargin, and originY + contentHeight + bottomMargin - height (originY and topMargin are 0).
        let top = 0.0;
        let bottom = f64::max(
            top,
            f64::from(list.content_height.get_untracked())
                + f64::from(list.bottom_margin.get_untracked())
                - f64::from(list.item.height.get_untracked()),
        );
        let position = (self.scroll_start.get() - (y - self.scroll_from.get())).clamp(top, bottom);
        list.content_y.set(position as f32);
    }

    /// The swipe gives up the drag it may have begun (DrawerContent's `standPlayedZoneAside`).
    pub(crate) fn cancel_swipe(&self) {
        drawer::swipe_cancel(&mut self.swipe.borrow_mut());
    }

    /// `contains(mapFromItem(null, x, y))`: the zone holds a screen point.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        let point = self
            .item
            .map_from_item(Point::new(x as f32, y as f32), None);
        self.item.contains(point)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::shell_state::DrawerMetrics;

    const SCREEN: &str = "HEADLESS-1";

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        zone: Rc<DrawerDragZone>,
        list: Flickable,
    }

    /// All apps open on a screen with the dock at the bottom (travel 600 px), a zone over a 400 px list of 1600 px.
    fn fixture(over_list: bool) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec![SCREEN.to_owned()],
            ..HeadlessOptions::default()
        });
        shell.shell_state.set_drawer_metrics(
            SCREEN,
            DrawerMetrics {
                edge: hyper_shell_logic::core::profile::Edge::Bottom,
                travel: 600.0,
                ..DrawerMetrics::default()
            },
        );
        open(&shell);
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let list = Flickable::new();
        list.content_height.set(1600.0);
        let zone = DrawerDragZone::new(&shell, SCREEN, over_list.then(|| list.clone()));
        window.content_item().add_child(&zone.item);
        zone.item.x.set(100.0);
        zone.item.y.set(100.0);
        zone.item.width.set(400.0);
        zone.item.height.set(400.0);
        zone.item.add_child(&list);
        list.item.anchors().fill(Some(&zone.item));
        zone.axis.set(Axis::Y);
        zone.slop.set(8.0);
        window.frame(ms(1000));
        Fixture {
            shell,
            window,
            zone,
            list,
        }
    }

    /// Opens all apps on the screen at once (a drag to the end, let go still).
    fn open(shell: &Shell) {
        let state = &shell.shell_state;
        assert!(state.begin_drawer_drag(SCREEN));
        state.drag_drawer(SCREEN, 600.0);
        state.end_drawer_drag(SCREEN, 0.0);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Open);
    }

    #[test]
    fn takes_drags_follows_the_qml_rule() {
        let f = fixture(true);
        assert!(f.zone.settled.get());
        assert!(f.zone.list_at_top.get());
        assert!(f.zone.takes_drags.get(), "the list at its top closes");
        f.list.content_y.set(100.0);
        assert!(!f.zone.list_at_top.get());
        assert!(
            !f.zone.takes_drags.get(),
            "away from its top the list scrolls"
        );
        f.zone.stand_aside.set(true);
        f.list.content_y.set(0.0);
        assert!(!f.zone.takes_drags.get(), "standing aside");
        let empty = fixture(false);
        assert!(empty.zone.takes_drags.get());
        empty.shell.shell_state.close_app_drawer(SCREEN);
        assert!(!empty.zone.settled.get());
        assert!(
            empty.zone.takes_drags.get(),
            "a moving drawer is caught anywhere"
        );
    }

    #[test]
    fn a_finger_past_the_slop_drags_all_apps_one_to_one() {
        let f = fixture(false);
        let state = &f.shell.shell_state;
        let at = |y: f32| Point::new(300.0, y);
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            at(200.0),
            ms(1100),
        );
        f.window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(205.0),
            ms(1110),
        );
        assert_eq!(
            state.drawer_state(SCREEN),
            DrawerState::Open,
            "within the slop"
        );
        f.window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(212.0),
            ms(1120),
        );
        assert_eq!(f.zone.mode.get(), ZoneMode::Drawer);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Dragging);
        f.window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(320.0),
            ms(1140),
        );
        // drag_progress(1, -(120 - 8), 600): the drag towards closing past the slop.
        let progress = state.drawer_progress.get()[SCREEN];
        assert_eq!(progress, drawer::drag_progress(1.0, -(120.0 - 8.0), 600.0));
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            at(320.0),
            ms(1150),
        );
        assert_eq!(f.zone.mode.get(), ZoneMode::Undecided);
        assert_ne!(state.drawer_state(SCREEN), DrawerState::Dragging);
    }

    #[test]
    fn a_cancel_settles_with_no_speed() {
        let f = fixture(false);
        let state = &f.shell.shell_state;
        let at = |y: f32| Point::new(300.0, y);
        let touch = |action, y, t| {
            f.window
                .motion(action, DeviceClass::TouchScreen, at(y), ms(t));
        };
        // A quick drag towards closing (a lift here would fling all apps closed), then the compositor takes the touch.
        touch(MotionAction::Down, 200.0, 1100);
        touch(MotionAction::Move, 212.0, 1104);
        touch(MotionAction::Move, 300.0, 1112);
        touch(MotionAction::Move, 400.0, 1120);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Dragging);
        let progress = state.drawer_progress.get()[SCREEN];
        assert_eq!(progress, drawer::drag_progress(1.0, -(200.0 - 8.0), 600.0));
        touch(MotionAction::Cancel, 400.0, 1124);
        assert_eq!(f.zone.mode.get(), ZoneMode::Undecided);
        // endDrawerDrag(screen, 0): no fling, the nearer state from where it is (68 % open: back to open).
        assert!(
            matches!(
                state.drawer_state(SCREEN),
                DrawerState::Opening | DrawerState::Open
            ),
            "{:?}",
            state.drawer_state(SCREEN)
        );
        // A cancel of a press that never dragged does nothing.
        f.zone.pointer_press(300.0, 200.0, 0.0, false);
        f.zone.pointer_cancel();
        assert_eq!(f.zone.mode.get(), ZoneMode::Undecided);
    }

    #[test]
    fn a_mouse_never_swipes() {
        let f = fixture(false);
        let at = |y: f32| Point::new(300.0, y);
        f.window.mouse(
            MotionAction::Down,
            hypertk::input::Button::Primary,
            at(200.0),
            ms(1100),
        );
        f.window.mouse(
            MotionAction::Move,
            hypertk::input::Button::Primary,
            at(320.0),
            ms(1140),
        );
        f.window.mouse(
            MotionAction::Up,
            hypertk::input::Button::Primary,
            at(320.0),
            ms(1150),
        );
        assert_eq!(f.shell.shell_state.drawer_state(SCREEN), DrawerState::Open);
    }

    #[test]
    fn a_refused_begin_gives_up() {
        // ShellState refuses a drawer drag on no screen: the zone gives up for the rest of the drag.
        let f = fixture(false);
        let zone = DrawerDragZone::new(&f.shell, "", None);
        zone.axis.set(Axis::Y);
        zone.slop.set(8.0);
        zone.pointer_press(300.0, 300.0, 0.0, false);
        zone.pointer_move(300.0, 240.0, 16.0);
        assert_eq!(zone.mode.get(), ZoneMode::None);
        zone.pointer_move(300.0, 100.0, 32.0);
        assert_eq!(zone.mode.get(), ZoneMode::None);
        assert_eq!(f.shell.shell_state.drawer_state(""), DrawerState::Closed);
    }

    #[test]
    fn on_the_list_away_from_its_top_it_scrolls_and_flings() {
        let f = fixture(true);
        f.list.content_y.set(500.0);
        // Played as list-only (the list keeps such drags).
        f.zone.pointer_press(300.0, 300.0, 0.0, true);
        f.zone.pointer_move(300.0, 296.0, 8.0);
        assert_eq!(f.zone.mode.get(), ZoneMode::List, "within the slop");
        f.zone.pointer_move(300.0, 250.0, 16.0);
        assert_eq!(f.zone.mode.get(), ZoneMode::Scroll);
        // The list follows from where the scroll began (scrollFrom), not by the slop before it.
        assert_eq!(f.list.content_y.get(), 500.0);
        f.zone.pointer_move(300.0, 200.0, 24.0);
        assert_eq!(f.list.content_y.get(), 550.0);
        f.zone.pointer_move(300.0, -2000.0, 32.0);
        assert_eq!(f.list.content_y.get(), 1200.0, "clamped to the bottom");
        f.zone.pointer_move(300.0, 3000.0, 48.0);
        assert_eq!(f.list.content_y.get(), 0.0, "clamped to the top");
        f.zone.pointer_release(300.0, 3000.0, 56.0);
        assert_eq!(f.zone.mode.get(), ZoneMode::Undecided);
        assert!(f.list.flicking.get() || f.list.content_y.get() == 0.0);
    }

    #[test]
    fn a_scroll_reaches_the_bottom_margin() {
        // DrawerDragZone.qml scroll(): bottom = originY + contentHeight + bottomMargin - height; the grid's
        // bottomMargin is dp(16) (regression: the end was 16 px short).
        let f = fixture(true);
        f.list.bottom_margin.set(16.0);
        f.list.content_y.set(500.0);
        f.zone.pointer_press(300.0, 300.0, 0.0, true);
        f.zone.pointer_move(300.0, 250.0, 16.0);
        assert_eq!(f.zone.mode.get(), ZoneMode::Scroll);
        f.zone.pointer_move(300.0, -2000.0, 32.0);
        assert_eq!(f.list.content_y.get(), 1216.0);
        f.zone.pointer_release(300.0, -2000.0, 40.0);
    }

    #[test]
    fn on_the_list_at_its_top_a_drag_down_closes() {
        let f = fixture(true);
        let state = &f.shell.shell_state;
        f.zone.pointer_press(300.0, 200.0, 0.0, false);
        f.zone.pointer_move(300.0, 260.0, 16.0);
        assert_eq!(f.zone.mode.get(), ZoneMode::Drawer);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Dragging);
        f.zone.pointer_release(300.0, 400.0, 32.0);
        // A fling towards closing: velocity -(200 / 32) px/ms from the samples.
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Closing);
    }

    #[test]
    fn contains_is_in_screen_coordinates() {
        let f = fixture(false);
        assert!(f.zone.contains(100.0, 100.0));
        assert!(f.zone.contains(499.0, 499.0));
        assert!(!f.zone.contains(99.0, 300.0));
        assert!(!f.zone.contains(300.0, 500.5));
    }
}
