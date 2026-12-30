// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/SwipeRow.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `default property alias content: surface.data` becomes `content`: the item children go into (the sliding
// surface's content).
// PORT: the springs that bring the row back (QML `SpringAnimation { spring: 3.2; damping: 0.28 }`) are Android's
// spring of SwipeHelper's snap back (AOSP SystemUI `SwipeHelper.java`: `SNAP_BACK_SPRING_STIFFNESS` 550,
// `SNAP_BACK_SPRING_DAMPING_RATIO` 0.52), as PORT-MAP section 3 maps `SpringAnimation`. `Date.now()` of the swipe's
// velocity is the notifications' clock (`notification_store::clock`).
// PORT: the swipe is a `TouchDragHandler` (widgets/touch_drag_handler.rs), which tells a lift from a cancel at once
// (the QML settles the end after the event's delivery); the release takes the row's own smoothed speed, as the QML's
// `onLifted` does, not the handler's. `swipeAxis` is the private `SwipeAxis`.
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 4.3).

use std::cell::Cell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::notifications::swipe;
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Point};
use hypertk::handlers::{DragAxisConfig, TapEvent};
use hypertk::input::{Button, Buttons, DeviceClass, DeviceSet};
use hypertk::{
    Anim, Animation, Behavior, GesturePolicy, HoverHandler, Item, Memo, Prop, PropertyAnimation,
    Rectangle, Signal, TapHandler,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::notifications::notification_store::clock;
use crate::widgets::close_button::{CLOSE_BUTTON_DP, CLOSE_ICON, CLOSE_ICON_DP};
use crate::widgets::icon::Icon;
use crate::widgets::touch_drag_handler::TouchDragHandler;

/// SwipeHelper's snap-back spring: stiffness.
const SNAP_BACK_STIFFNESS: f64 = 550.0;
/// SwipeHelper's snap-back spring: damping ratio.
const SNAP_BACK_DAMPING_RATIO: f64 = 0.52;

/// The swipe's speed, smoothed over the last moves (`lastVelocity`, `lastMoveTime`, `lastAlong`).
#[derive(Clone, Copy, Debug, Default)]
struct SwipeSpeed {
    last_velocity: f64,
    last_move_time: f64,
    last_along: f64,
}

/// The swipe's axis, chosen by its first move past the slop and kept to the end (`swipeAxis`: "", "x", "y").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SwipeAxis {
    /// Before the first move.
    #[default]
    None,
    X,
    Y,
}

/// What the row's content keeps clear right of it besides the button, while the button can show.
const CLOSE_BUTTON_GAP_DP: f64 = 6.0;

/// A row of the notification list or a heads-up card: a surface a finger swipes sideways to dismiss (and up, for a
/// heads-up, to put away), with Android's escape velocities (`swipe.js`), a dismiss button (always shown), a focus ring.
pub struct SwipeRow {
    pub item: Item,
    /// `profile`.
    pub profile: Rc<ScreenProfile>,
    /// `touchFirst`.
    pub touch_first: Memo<bool>,
    /// `contentHeight`.
    pub content_height: Prop<f64>,
    /// `topRadius`.
    pub top_radius: Prop<f64>,
    /// `bottomRadius`.
    pub bottom_radius: Prop<f64>,
    /// `color`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub color: Prop<Color>,
    /// `swipeUpEnabled`.
    pub swipe_up_enabled: Prop<bool>,
    /// `swipeDownEnabled`: a pull down (for a pop-up: the shade opens, as SystemUI's HeadsUpTouchHelper starts the
    /// expansion from it) is reported when the owner asks for it (`pulled_down`).
    pub swipe_down_enabled: Prop<bool>,
    /// `touchEnabled`.
    pub touch_enabled: Prop<bool>,
    /// `collapseWhenDismissed`.
    pub collapse_when_dismissed: Prop<bool>,
    /// `dismissButton`: the cross button shows (default true, for fingers and pointers).
    pub dismiss_button: Prop<bool>,
    /// `buttonSpace`.
    pub button_space: Memo<f64>,
    /// `focusRing`.
    pub focus_ring: Prop<bool>,
    /// `pointerFocus`.
    pub pointer_focus: Prop<bool>,
    /// `hovered`.
    pub hovered: Memo<bool>,
    /// `touched`: a finger or a pen on the row: pressed, swiping, or the swipe just ending (a pop-up waits meanwhile).
    pub touched: Memo<bool>,
    /// `swiping`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub swiping: Memo<bool>,
    /// `offsetX`.
    pub offset_x: Memo<f64>,
    /// `offsetY`.
    pub offset_y: Memo<f64>,
    /// `surfaceOpacity`.
    pub surface_opacity: Memo<f64>,
    /// `openness`: 1 shown, 0 collapsed (the row's height follows it).
    pub openness: Prop<f64>,
    /// The item content goes into (`content`).
    pub content: Item,
    /// `tapped(x, y)`.
    pub tapped: Signal<(f64, f64)>,
    /// `dismissed`.
    pub dismissed: Signal<()>,
    /// `swipedUp`.
    pub swiped_up: Signal<()>,
    /// `pulledDown`.
    pub pulled_down: Signal<()>,
    /// `menuRequested(x, y)`.
    pub menu_requested: Signal<(f64, f64)>,
    /// `middleClicked`.
    pub middle_clicked: Signal<()>,
    /// `leaving`.
    leaving: Prop<bool>,
    /// The swipe is vertical (`verticalSwipe`).
    vertical_swipe: Cell<bool>,
    /// `swipeAxis`.
    swipe_axis: Cell<SwipeAxis>,
    /// `pulledDownNow`: this swipe's pull down has been reported.
    pulled_down_now: Cell<bool>,
    speed: Cell<SwipeSpeed>,
    /// `slider`: the surface and its button, moved by the swipe.
    slider: Item,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the item; the tests read it")
    )]
    surface: Rectangle,
    tap: TapHandler,
    drag: Rc<TouchDragHandler>,
    close_tap: TapHandler,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the item; the tests read it")
    )]
    x_behavior: Behavior,
    slide_out: PropertyAnimation<f32>,
    slide_up: PropertyAnimation<f32>,
    collapse: PropertyAnimation<f64>,
    /// The dismiss button (`closeButton`).
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the row; the tests read it")
    )]
    close_button: Rectangle,
    /// The elements and handlers kept with the row.
    _parts: Parts,
}

/// What the row keeps only so that it lives as long as the row.
struct Parts {
    _icons: Vec<Rc<Icon>>,
    _rectangles: Vec<Rectangle>,
    _behaviors: Vec<Behavior>,
    _hover: HoverHandler,
}

impl SwipeRow {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<SwipeRow> {
        let row = Rc::new_cyclic(|this| SwipeRow::build(shell, profile, this.clone()));
        row.connect();
        row
    }

    fn build(shell: &Shell, profile: Rc<ScreenProfile>, this: Weak<SwipeRow>) -> SwipeRow {
        let theme = shell.theme.clone();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let item = Item::new();
        item.set_debug_name("SwipeRow");
        let touch_first = {
            let touch_first = profile.touch_first.clone();
            Memo::new(move || touch_first.get())
        };
        let content_height = {
            let dp = dp.clone();
            Prop::bound(move || dp(72.0))
        };
        let top_radius = {
            let profile = profile.clone();
            Prop::bound(move || profile.surface_radius(28.0))
        };
        let bottom_radius = {
            let profile = profile.clone();
            Prop::bound(move || profile.surface_radius(28.0))
        };
        let color = {
            let theme = theme.clone();
            Prop::bound(move || theme.surface_container_high.get())
        };
        let swipe_up_enabled = Prop::new(false);
        let swipe_down_enabled = Prop::new(false);
        let touch_enabled = Prop::new(true);
        let collapse_when_dismissed = Prop::new(true);
        // Always there, for a finger as for a pointer: the row's content keeps clear of it (`button_space`).
        let dismiss_button = Prop::new(true);
        let button_space = {
            let (dismiss_button, dp) = (dismiss_button.clone(), dp.clone());
            Memo::new(move || {
                if dismiss_button.get() {
                    dp(CLOSE_BUTTON_DP + CLOSE_BUTTON_GAP_DP)
                } else {
                    0.0
                }
            })
        };
        let focus_ring = Prop::new(false);
        let pointer_focus = Prop::new(false);
        let leaving = Prop::new(false);
        let openness = Prop::new(1.0);

        // implicitHeight: Math.round(contentHeight * openness); height: implicitHeight.
        {
            let (content_height, openness) = (content_height.clone(), openness.clone());
            item.implicit_height.bind(move || {
                hyper_shell_logic::js::round(content_height.get() * openness.get()) as f32
            });
        }
        {
            let (collapse_when_dismissed, openness) =
                (collapse_when_dismissed.clone(), openness.clone());
            item.clip
                .bind(move || collapse_when_dismissed.get() && openness.get() < 1.0);
        }

        let slider = Item::new();
        slider.set_debug_name("SwipeRow.slider");
        {
            let width = item.width.clone();
            slider.width.bind(move || width.get());
        }
        {
            let content_height = content_height.clone();
            slider.height.bind(move || content_height.get() as f32);
        }
        {
            // leavingOpacity()
            let (x, y, width, height, swipe_up_enabled) = (
                slider.x.clone(),
                slider.y.clone(),
                slider.width.clone(),
                slider.height.clone(),
                swipe_up_enabled.clone(),
            );
            slider.opacity.bind(move || {
                let (x, y) = (f64::from(x.get()), f64::from(y.get()));
                if swipe_up_enabled.get() && y.abs() > x.abs() {
                    return (1.0 - y.abs() / f64::from(height.get())).max(0.0) as f32;
                }
                (1.0 - 0.6 * (x.abs() / f64::from(width.get())).min(1.0)) as f32
            });
        }

        // Behind the surface, the way it is going: a bin appears as the row is dragged.
        let bin = Icon::new(shell);
        bin.name.set("delete".to_owned());
        {
            let dp = dp.clone();
            bin.size.bind(move || dp(24.0));
        }
        {
            let theme = theme.clone();
            bin.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let x = slider.x.clone();
            bin.item.visible.bind(move || x.get() != 0.0);
        }
        item.add_child(&bin.item);
        bin.item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let (x, width, bin_width, dp) = (
                slider.x.clone(),
                item.width.clone(),
                bin.item.width.clone(),
                dp.clone(),
            );
            bin.item.x.bind(move || {
                if x.get() > 0.0 {
                    dp(24.0) as f32
                } else {
                    width.get() - bin_width.get() - dp(24.0) as f32
                }
            });
        }
        {
            // progress: min(1, |slider.x| / (width * FAR_FRACTION)).
            let (x, width) = (slider.x.clone(), item.width.clone());
            bin.item.opacity.bind(move || {
                let far = f64::from(width.get()) * swipe::FAR_FRACTION;
                (f64::from(x.get()).abs() / far).min(1.0) as f32
            });
        }
        item.add_child(&slider);

        let surface = Rectangle::new();
        surface.set_debug_name("SwipeRow.surface");
        {
            let width = slider.width.clone();
            surface.width.bind(move || width.get());
        }
        {
            let height = slider.height.clone();
            surface.height.bind(move || height.get());
        }
        {
            let color = color.clone();
            surface.color.bind(move || color.get());
        }
        surface.clip.set(true);
        let mut behaviors = Vec::new();
        for (corner, radius) in [
            (&surface.top_left_radius, &top_radius),
            (&surface.top_right_radius, &top_radius),
            (&surface.bottom_left_radius, &bottom_radius),
            (&surface.bottom_right_radius, &bottom_radius),
        ] {
            let radius = radius.clone();
            corner.bind(move || radius.get() as f32);
            behaviors.push(corner.behavior(Anim::duration_ms(150)));
        }
        slider.add_child(&surface);

        let tap = TapHandler::new(&item);
        let hover = HoverHandler::new(&item);
        hover.accepted_devices.set(DeviceSet::POINTER);
        let hovered = {
            let hovered = hover.hovered.clone();
            Memo::new(move || hovered.get())
        };

        // Pressed or pointed at, a light veil of the text colour (Material's state layers).
        let veil = Rectangle::new();
        veil.z.set(-1.0);
        fill_with_corners(&veil, &surface);
        {
            let theme = theme.clone();
            veil.color.bind(move || theme.surface_text.get());
        }
        {
            let (pressed, hovered) = (tap.pressed.clone(), hovered.clone());
            veil.opacity.bind(move || {
                if pressed.get() {
                    0.1
                } else if hovered.get() {
                    0.06
                } else {
                    0.0
                }
            });
        }
        behaviors.push(veil.opacity.behavior(Anim::duration_ms(100)));
        surface.add_child(&veil);

        // The keyboard focus.
        let ring = Rectangle::new();
        ring.z.set(10.0);
        fill_with_corners(&ring, &surface);
        {
            let focus_ring = focus_ring.clone();
            ring.visible.bind(move || focus_ring.get());
        }
        ring.color.set(Color::TRANSPARENT);
        {
            let dp = dp.clone();
            ring.border_width.bind(move || dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            ring.border_color.bind(move || theme.primary.get());
        }
        surface.add_child(&ring);

        let drag = TouchDragHandler::new(&item, &shell.services.hyperwm);
        let x_behavior = slider
            .x
            .behavior(Anim::spring(SNAP_BACK_STIFFNESS, SNAP_BACK_DAMPING_RATIO));
        let y_behavior = slider
            .y
            .behavior(Anim::spring(SNAP_BACK_STIFFNESS, SNAP_BACK_DAMPING_RATIO));
        for behavior in [&x_behavior, &y_behavior] {
            let (active, leaving) = (drag.drag.active.clone(), leaving.clone());
            behavior
                .enabled
                .bind(move || !active.get() && !leaving.get());
        }
        let settling = x_behavior.animating.clone();
        let swiping = {
            let (active, settling) = (drag.drag.active.clone(), settling.clone());
            Memo::new(move || active.get() || settling.get())
        };
        let touched = {
            let (active, lifting, pressed) = (
                drag.drag.active.clone(),
                drag.lifting.clone(),
                tap.pressed.clone(),
            );
            Memo::new(move || active.get() || lifting.get() || pressed.get())
        };

        // The dismiss button: always shown, a cross in a circle of the shell's
        // close button size ([`CLOSE_BUTTON_DP`]).
        let close_button = Rectangle::new();
        close_button.set_debug_name("SwipeRow.closeButton");
        let side = {
            let dp = dp.clone();
            Memo::new(move || dp(CLOSE_BUTTON_DP))
        };
        {
            let dismiss_button = dismiss_button.clone();
            close_button.visible.bind(move || dismiss_button.get());
        }
        {
            let (width, side, dp) = (item.width.clone(), side.clone(), dp.clone());
            close_button
                .x
                .bind(move || width.get() - side.get() as f32 - dp(8.0) as f32);
        }
        {
            let dp = dp.clone();
            close_button.y.bind(move || dp(8.0) as f32);
        }
        {
            let side = side.clone();
            close_button.width.bind(move || side.get() as f32);
        }
        {
            let side = side.clone();
            close_button.height.bind(move || side.get() as f32);
        }
        {
            let side = side.clone();
            close_button.radius.bind(move || (side.get() / 2.0) as f32);
        }
        close_button.z.set(20.0);
        let close_tap = TapHandler::new(&close_button);
        close_tap.gesture_policy.set(GesturePolicy::WithinBounds);
        {
            let (theme, pressed) = (theme.clone(), close_tap.pressed.clone());
            // The circle is the secondary container: unlike the row's surface (and its state veil, which is the text
            // colour at 6 to 10 %) it stays a visible circle in every state; a little of its text colour makes it
            // stronger while pressed.
            close_button.color.bind(move || {
                let color = theme.secondary_container.get();
                if pressed.get() {
                    color.mix(theme.secondary_container_text.get(), 0.12)
                } else {
                    color
                }
            });
        }
        let close_icon = Icon::new(shell);
        close_icon.name.set(CLOSE_ICON.to_owned());
        {
            let dp = dp.clone();
            close_icon.size.bind(move || dp(CLOSE_ICON_DP));
        }
        {
            let theme = theme.clone();
            close_icon
                .color
                .bind(move || theme.secondary_container_text.get());
        }
        close_button.add_child(&close_icon.item);
        close_icon
            .item
            .anchors()
            .center_in(Some(&close_button.item));
        slider.add_child(&close_button);

        // The tap: left, middle and right buttons; a finger only while touches are accepted.
        tap.accepted_buttons.set(
            Buttons::default()
                .with(Button::Primary)
                .with(Button::Tertiary)
                .with(Button::Secondary),
        );
        {
            let touch_enabled = touch_enabled.clone();
            tap.accepted_devices.bind(move || {
                let touch = if touch_enabled.get() {
                    DeviceSet::of(DeviceClass::TouchScreen)
                } else {
                    DeviceSet::NONE
                };
                DeviceSet::POINTER | touch
            });
        }
        {
            let leaving = leaving.clone();
            tap.enabled.bind(move || !leaving.get());
        }

        // A finger's or a pen's swipe; a mouse dismisses with the button. A
        // cancelled touch (Qt or the compositor took it) dismisses nothing: the row springs back, as SwipeHelper does
        // on ACTION_CANCEL (TouchDragHandler).
        {
            let (leaving, touch_enabled, active, lifting) = (
                leaving.clone(),
                touch_enabled.clone(),
                drag.drag.active.clone(),
                drag.lifting.clone(),
            );
            drag.drag.enabled.bind(move || {
                (!leaving.get() && touch_enabled.get()) || active.get() || lifting.get()
            });
        }
        drag.drag.x_axis.set(DragAxisConfig::default());
        {
            let (swipe_up_enabled, swipe_down_enabled) =
                (swipe_up_enabled.clone(), swipe_down_enabled.clone());
            drag.drag.y_axis.bind(move || DragAxisConfig {
                enabled: swipe_up_enabled.get() || swipe_down_enabled.get(),
                ..DragAxisConfig::default()
            });
        }

        let slide_out = PropertyAnimation::new(
            &slider.x,
            Anim::duration_ms(swipe::DEFAULT_ESCAPE_MS as u64).easing(Easing::OutCubic),
        );
        let slide_up =
            PropertyAnimation::new(&slider.y, Anim::duration_ms(200).easing(Easing::OutCubic));
        let collapse =
            PropertyAnimation::new(&openness, Anim::duration_ms(200).easing(Easing::OutCubic));
        collapse.set_to(0.0);

        let offset_x = {
            let x = slider.x.clone();
            Memo::new(move || f64::from(x.get()))
        };
        let offset_y = {
            let y = slider.y.clone();
            Memo::new(move || f64::from(y.get()))
        };
        let surface_opacity = {
            let opacity = slider.opacity.clone();
            Memo::new(move || f64::from(opacity.get()))
        };
        let content = surface.item.clone();
        let _ = this;
        let rectangles = vec![veil, ring];
        SwipeRow {
            item,
            profile,
            touch_first,
            content_height,
            top_radius,
            bottom_radius,
            color,
            swipe_up_enabled,
            swipe_down_enabled,
            touch_enabled,
            collapse_when_dismissed,
            dismiss_button,
            button_space,
            focus_ring,
            pointer_focus,
            hovered,
            touched,
            swiping,
            offset_x,
            offset_y,
            surface_opacity,
            openness,
            content,
            tapped: Signal::new(),
            dismissed: Signal::new(),
            swiped_up: Signal::new(),
            pulled_down: Signal::new(),
            menu_requested: Signal::new(),
            middle_clicked: Signal::new(),
            leaving,
            vertical_swipe: Cell::new(false),
            swipe_axis: Cell::new(SwipeAxis::None),
            pulled_down_now: Cell::new(false),
            speed: Cell::new(SwipeSpeed::default()),
            slider,
            surface,
            tap,
            drag,
            close_tap,
            x_behavior,
            slide_out,
            slide_up,
            collapse,
            close_button,
            _parts: Parts {
                _icons: vec![bin, close_icon],
                _rectangles: rectangles,
                _behaviors: {
                    behaviors.push(y_behavior);
                    behaviors
                },
                _hover: hover,
            },
        }
    }

    /// The handlers that need the finished row (held in the item's scope).
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak = Rc::downgrade(self);
        scope.add(self.item.active_focus().on_change({
            let weak = weak.clone();
            move |&focus| {
                if let Some(row) = weak.upgrade()
                    && !focus
                {
                    row.pointer_focus.set(false);
                }
            }
        }));
        scope.add(self.tap.tapped.connect({
            let weak = weak.clone();
            move |event: &TapEvent| {
                if let Some(row) = weak.upgrade() {
                    row.pointer_focus.set(true);
                    let (x, y) = (f64::from(event.position.x), f64::from(event.position.y));
                    match event.button {
                        Button::Secondary => row.menu_requested.emit((x, y)),
                        Button::Tertiary => row.middle_clicked.emit(()),
                        _ => row.tapped.emit((x, y)),
                    }
                }
            }
        }));
        scope.add(self.tap.long_pressed.connect({
            let weak = weak.clone();
            move |event: &TapEvent| {
                if let Some(row) = weak.upgrade() {
                    row.menu_requested
                        .emit((f64::from(event.position.x), f64::from(event.position.y)));
                }
            }
        }));
        scope.add(self.close_tap.tapped.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(row) = weak.upgrade() {
                    row.dismiss(1);
                }
            }
        }));
        // `onActiveChanged` before `onActiveTranslationChanged`: a new swipe starts its speed afresh before its first move.
        scope.add(self.drag.drag.active.on_change({
            let weak = weak.clone();
            move |&active| {
                if let Some(row) = weak.upgrade() {
                    row.drag_active_changed(active);
                }
            }
        }));
        scope.add(self.drag.cancelled.connect({
            let weak = weak.clone();
            move |()| {
                if let Some(row) = weak.upgrade() {
                    row.slider.x.set(0.0);
                    row.slider.y.set(0.0);
                }
            }
        }));
        scope.add(self.drag.lifted.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(row) = weak.upgrade() {
                    row.drag_lifted();
                }
            }
        }));
        scope.add(self.drag.drag.active_translation.on_change({
            let weak = weak.clone();
            move |&translation| {
                if let Some(row) = weak.upgrade() {
                    row.drag_moved(translation);
                }
            }
        }));
        scope.add(self.slide_out.finished().connect({
            let weak = weak.clone();
            move |_| {
                if let Some(row) = weak.upgrade() {
                    row.finished();
                }
            }
        }));
        scope.add(self.slide_up.finished().connect({
            let weak = weak.clone();
            move |_| {
                if let Some(row) = weak.upgrade() {
                    row.swiped_up.emit(());
                }
            }
        }));
        scope.add(self.collapse.finished().connect(move |_| {
            if let Some(row) = weak.upgrade() {
                row.dismissed.emit(());
            }
        }));
    }

    fn dp(&self, value: f64) -> f64 {
        self.profile.dp(value)
    }

    /// `onActiveTranslationChanged`: a swipe is a movement along one axis, chosen by its first move past the slop and
    /// kept: the other axis decides when the first started a scroll of the list.
    fn drag_moved(&self, translation: Point) {
        let (tx, ty) = (f64::from(translation.x), f64::from(translation.y));
        let up = self.swipe_up_enabled.get_untracked();
        let down = self.swipe_down_enabled.get_untracked();
        if self.swipe_axis.get() == SwipeAxis::None {
            self.swipe_axis.set(if (up || down) && ty.abs() > tx.abs() {
                SwipeAxis::Y
            } else {
                SwipeAxis::X
            });
        }
        if self.swipe_axis.get() == SwipeAxis::X {
            self.slider.x.set(tx as f32);
            self.slider.y.set(0.0);
            self.vertical_swipe.set(false);
        } else {
            self.slider.x.set(0.0);
            self.slider.y.set(if up { ty.min(0.0) as f32 } else { 0.0 });
            self.vertical_swipe.set(true);
            // A pull down hands the finger's way over to the shade once (the owner opens it).
            if down && ty > self.dp(16.0) && !self.pulled_down_now.get() {
                self.pulled_down_now.set(true);
                self.pulled_down.emit(());
            }
        }
        // The speed along the swipe, smoothed over the last few moves (the pointer's own velocity is not given for
        // every device).
        let now = clock();
        let along = if self.vertical_swipe.get() { ty } else { tx };
        let mut speed = self.speed.get();
        let dt = now - speed.last_move_time;
        if speed.last_move_time > 0.0 && dt >= 4.0 {
            let instant = (along - speed.last_along) * 1000.0 / dt;
            speed.last_velocity = if speed.last_velocity == 0.0 {
                instant
            } else {
                0.5 * speed.last_velocity + 0.5 * instant
            };
        }
        if speed.last_move_time == 0.0 || dt >= 4.0 {
            speed.last_along = along;
            speed.last_move_time = now;
        }
        self.speed.set(speed);
    }

    /// `onActiveChanged`: a new swipe starts its speed, its axis and its pull down afresh.
    fn drag_active_changed(&self, active: bool) {
        if !active {
            return;
        }
        let mut speed = self.speed.get();
        speed.last_velocity = 0.0;
        speed.last_move_time = 0.0;
        self.speed.set(speed);
        self.swipe_axis.set(SwipeAxis::None);
        self.pulled_down_now.set(false);
    }

    /// `onLifted`: after a pull down the row springs back; else a swipe far or quick enough dismisses (sideways) or
    /// puts the pop-up away (up), anything else springs back.
    fn drag_lifted(&self) {
        if self.pulled_down_now.get() {
            self.slider.x.set(0.0);
            self.slider.y.set(0.0);
            return;
        }
        let px_per_dp = self.dp(1.0);
        let speed = self.speed.get();
        let recent = clock() - speed.last_move_time < 120.0;
        let velocity = if recent {
            swipe::clamp_velocity(speed.last_velocity / px_per_dp)
        } else {
            0.0
        };
        if self.vertical_swipe.get() {
            let moved = f64::from(self.slider.y.get_untracked()) / px_per_dp;
            let height = self.content_height.get_untracked() / px_per_dp;
            if swipe::should_dismiss(moved, velocity, height) && moved < 0.0 {
                self.leave_up();
            } else {
                self.slider.y.set(0.0);
            }
            return;
        }
        let moved = f64::from(self.slider.x.get_untracked()) / px_per_dp;
        let width = f64::from(self.item.width.get_untracked());
        if swipe::should_dismiss(moved, velocity, width / px_per_dp) {
            let way = f64::from(swipe::direction(moved, velocity));
            let to = way * (width + self.dp(16.0));
            let distance = (to - f64::from(self.slider.x.get_untracked())).abs() / px_per_dp;
            let duration = swipe::escape_duration(distance, velocity);
            self.slide_out.set_to(to as f32);
            self.slide_out.set_anim(
                Anim::duration(std::time::Duration::from_secs_f64(duration / 1000.0))
                    .easing(Easing::OutCubic),
            );
            self.leaving.set(true);
            self.slide_out.start();
        } else {
            self.slider.x.set(0.0);
        }
    }

    /// `dismiss(direction)`: slides out (-1 left, 1 right), then `dismissed`.
    pub fn dismiss(&self, direction: i32) {
        if self.leaving.get_untracked() {
            return;
        }
        self.leaving.set(true);
        let way = if direction == 0 { 1 } else { direction };
        let width = f64::from(self.item.width.get_untracked());
        let duration = swipe::escape_duration(width, 0.0);
        self.slide_out
            .set_to((f64::from(way) * (width + self.dp(16.0))) as f32);
        self.slide_out.set_anim(
            Anim::duration(std::time::Duration::from_secs_f64(duration / 1000.0))
                .easing(Easing::OutCubic),
        );
        self.slide_out.start();
    }

    /// `leaveUp()`: slides up, then `swipedUp`.
    pub fn leave_up(&self) {
        if self.leaving.get_untracked() {
            return;
        }
        self.leaving.set(true);
        self.slide_up
            .set_to(-(self.content_height.get_untracked() + self.dp(24.0)) as f32);
        self.slide_up.start();
    }

    /// `finished()`: slid out of sight: the row closes up (a list), and the owner is told once it has.
    fn finished(&self) {
        if !self.collapse_when_dismissed.get_untracked() {
            self.dismissed.emit(());
            return;
        }
        self.collapse.start();
    }

    /// `leaving` (tests and owners that look whether the row is on its way out).
    #[cfg(test)]
    pub(crate) fn is_leaving(&self) -> bool {
        self.leaving.get_untracked()
    }

    /// The slider's item (tests).
    #[cfg(test)]
    pub(crate) fn slider(&self) -> &Item {
        &self.slider
    }

    /// Whether the dismiss button shows (tests).
    #[cfg(test)]
    #[cfg(test)]
    pub(crate) fn close_icon_color(&self) -> Color {
        self._parts._icons[1].color.get()
    }

    #[cfg(test)]
    pub(crate) fn close_button_shown(&self) -> bool {
        self.close_button.visible.get()
    }

    /// The x spring's Behavior (tests).
    #[cfg(test)]
    pub(crate) fn settling(&self) -> bool {
        self.x_behavior.animating.get()
    }

    /// The surface (tests).
    #[cfg(test)]
    pub(crate) fn surface(&self) -> &Rectangle {
        &self.surface
    }
}

/// `anchors.fill: parent` with the parent's four corner radii.
fn fill_with_corners(rectangle: &Rectangle, surface: &Rectangle) {
    {
        let width = surface.width.clone();
        rectangle.width.bind(move || width.get());
    }
    {
        let height = surface.height.clone();
        rectangle.height.bind(move || height.get());
    }
    for (corner, source) in [
        (&rectangle.top_left_radius, &surface.top_left_radius),
        (&rectangle.top_right_radius, &surface.top_right_radius),
        (&rectangle.bottom_left_radius, &surface.bottom_left_radius),
        (&rectangle.bottom_right_radius, &surface.bottom_right_radius),
    ] {
        let source = source.clone();
        corner.bind(move || source.get());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::input::MotionAction;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::notifications::notification_store::set_clock;
    use crate::notifications::notification_store::testing::T0;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        _shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        row: Rc<SwipeRow>,
        dismissed: Rc<Cell<u32>>,
        swiped_up: Rc<Cell<u32>>,
        taps: Rc<RefCell<Vec<String>>>,
    }

    /// A row 400 px wide at y 100 in a headless window.
    fn fixture(input: &str) -> Fixture {
        set_clock(T0);
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let row = SwipeRow::new(&shell, profile.clone());
        row.item.width.set(400.0);
        row.item.y.set(100.0);
        window.content_item().add_child(&row.item);
        let (dismissed, swiped_up) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let taps = Rc::new(RefCell::new(Vec::new()));
        {
            let dismissed = dismissed.clone();
            row.dismissed
                .connect(move |_| dismissed.set(dismissed.get() + 1))
                .detach();
        }
        {
            let swiped_up = swiped_up.clone();
            row.swiped_up
                .connect(move |_| swiped_up.set(swiped_up.get() + 1))
                .detach();
        }
        {
            let taps = taps.clone();
            row.tapped
                .connect(move |&(x, y)| taps.borrow_mut().push(format!("tap {x} {y}")))
                .detach();
        }
        {
            let taps = taps.clone();
            row.menu_requested
                .connect(move |&(x, y)| taps.borrow_mut().push(format!("menu {x} {y}")))
                .detach();
        }
        {
            let taps = taps.clone();
            row.middle_clicked
                .connect(move |_| taps.borrow_mut().push("middle".into()))
                .detach();
        }
        window.frame(ms(0));
        Fixture {
            _shell: shell,
            profile,
            window,
            row,
            dismissed,
            swiped_up,
            taps,
        }
    }

    /// A finger's event at `t` ms (the notifications' clock follows the events).
    fn touch(f: &Fixture, action: MotionAction, x: f32, y: f32, t: u64) {
        set_clock(T0 + t as f64);
        f.window
            .motion(action, DeviceClass::TouchScreen, Point::new(x, y), ms(t));
    }

    #[test]
    fn the_rows_corners_follow_the_windows_rounding() {
        let f = fixture(r#"{"pointer": true}"#);
        // Unknown rounding: the designed 28 dp.
        assert_eq!(f.row.top_radius.get(), f.profile.dp(28.0));
        assert_eq!(f.row.bottom_radius.get(), f.profile.dp(28.0));
        // HyperWM's rounding is the one radius.
        f._shell.window_decoration.rounding.set(9.0);
        assert_eq!(f.row.top_radius.get(), 9.0);
        assert_eq!(f.row.bottom_radius.get(), 9.0);
        f._shell.window_decoration.rounding.set(0.0);
        assert_eq!(f.row.top_radius.get(), 0.0);
    }

    #[test]
    fn the_rows_defaults() {
        let f = fixture(r#"{"pointer": true}"#);
        let dp = |v: f64| f.profile.dp(v);
        assert_eq!(f.row.content_height.get(), dp(72.0));
        assert_eq!(f.row.item.height.get(), js_round(dp(72.0)) as f32);
        assert_eq!(f.row.top_radius.get(), dp(28.0));
        assert!(!f.row.touch_first.get());
        assert!(f.row.dismiss_button.get());
        assert_eq!(
            f.row.button_space.get(),
            dp(CLOSE_BUTTON_DP + CLOSE_BUTTON_GAP_DP)
        );
        // Collapsing: the row's height follows `openness`, and it clips while it closes.
        f.row.openness.set(0.5);
        assert_eq!(f.row.item.height.get(), js_round(dp(72.0) * 0.5) as f32);
        assert!(f.row.item.clip.get());
        f.row.collapse_when_dismissed.set(false);
        assert!(!f.row.item.clip.get());
        let touch = fixture(r#"{"touch": true, "pointer": false, "keyboard": false}"#);
        assert!(touch.row.touch_first.get());
        // The dismiss button is there for a finger too, and the content keeps clear of it.
        assert!(touch.row.dismiss_button.get());
        assert!(touch.row.close_button_shown());
        assert_eq!(
            touch.row.button_space.get(),
            dp(CLOSE_BUTTON_DP + CLOSE_BUTTON_GAP_DP)
        );
    }

    fn js_round(value: f64) -> f64 {
        hyper_shell_logic::js::round(value)
    }

    #[test]
    fn a_swipe_past_six_tenths_dismisses() {
        let f = fixture(r#"{"touch": true}"#);
        touch(&f, MotionAction::Down, 100.0, 130.0, 1000);
        let mut x = 100.0;
        let mut t = 1000;
        for _ in 0..15 {
            x += 20.0;
            t += 16;
            touch(&f, MotionAction::Move, x, 130.0, t);
        }
        assert!(f.row.swiping.get());
        let moved = f.row.offset_x.get();
        assert!(moved > 0.6 * 400.0, "{moved}");
        // The bin shows the way the row goes.
        assert!(f.row.surface_opacity.get() < 1.0);
        // Let go after standing still: no speed, but far enough.
        t += 200;
        touch(&f, MotionAction::Up, x, 130.0, t);
        assert!(f.row.is_leaving());
        assert_eq!(f.dismissed.get(), 0);
        // Out (200 ms without speed), then the row closes up (200 ms), then `dismissed`.
        f.window.frames(ms(t), ms(t + 900), ms(16));
        assert_eq!(f.row.offset_x.get(), 400.0 + f.profile.dp(16.0));
        assert_eq!(f.row.openness.get(), 0.0);
        assert_eq!(f.row.item.height.get(), 0.0);
        assert_eq!(f.dismissed.get(), 1);
    }

    #[test]
    fn a_fling_dismisses() {
        let f = fixture(r#"{"touch": true}"#);
        touch(&f, MotionAction::Down, 100.0, 130.0, 1000);
        let mut x = 100.0;
        let mut t = 1000;
        for _ in 0..5 {
            x -= 20.0;
            t += 8;
            touch(&f, MotionAction::Move, x, 130.0, t);
        }
        let moved = f.row.offset_x.get();
        assert!(moved < 0.0 && moved.abs() < 0.6 * 400.0, "{moved}");
        // 20 px per 8 ms is 2500 px/s, far past 500 dp/s.
        touch(&f, MotionAction::Up, x, 130.0, t + 8);
        assert!(f.row.is_leaving());
        f.window.frames(ms(t), ms(t + 900), ms(16));
        assert_eq!(f.row.offset_x.get(), -(400.0 + f.profile.dp(16.0)));
        assert_eq!(f.dismissed.get(), 1);
    }

    #[test]
    fn a_short_slow_swipe_springs_back() {
        let f = fixture(r#"{"touch": true}"#);
        touch(&f, MotionAction::Down, 100.0, 130.0, 1000);
        let mut t = 1000;
        for step in 1..=4 {
            t += 100;
            touch(&f, MotionAction::Move, 100.0 + 20.0 * step as f32, 130.0, t);
        }
        assert!(f.row.offset_x.get() > 0.0);
        t += 200;
        touch(&f, MotionAction::Up, 180.0, 130.0, t);
        assert!(!f.row.is_leaving());
        assert_eq!(f.row.slider().x.target_value(), 0.0);
        f.window.frame(ms(t));
        assert!(f.row.settling());
        assert!(f.row.swiping.get());
        f.window.frames(ms(t), ms(t + 3000), ms(16));
        assert_eq!(f.row.offset_x.get(), 0.0);
        assert!(!f.row.swiping.get());
        assert_eq!(f.dismissed.get(), 0);
    }

    #[test]
    fn a_swipe_up_only_when_enabled() {
        let f = fixture(r#"{"touch": true}"#);
        let swipe_up = |t0: u64| {
            touch(&f, MotionAction::Down, 200.0, 150.0, t0);
            let mut t = t0;
            for step in 1..=6 {
                t += 100;
                touch(&f, MotionAction::Move, 200.0, 150.0 - 15.0 * step as f32, t);
            }
            t += 200;
            touch(&f, MotionAction::Up, 200.0, 60.0, t);
            t
        };
        let t = swipe_up(1000);
        assert_eq!(f.row.offset_y.get(), 0.0);
        assert!(!f.row.is_leaving());
        f.row.swipe_up_enabled.set(true);
        let t = swipe_up(t + 100);
        assert!(f.row.is_leaving());
        f.window.frames(ms(t), ms(t + 400), ms(16));
        assert_eq!(
            f.row.offset_y.get(),
            -(f.profile.dp(72.0) + f.profile.dp(24.0))
        );
        assert_eq!(f.swiped_up.get(), 1);
        assert_eq!(f.dismissed.get(), 0);
    }

    #[test]
    fn a_swipe_keeps_the_axis_it_started_on() {
        let f = fixture(r#"{"touch": true}"#);
        f.row.swipe_up_enabled.set(true);
        // It starts sideways, then the finger goes up more than sideways: still a sideways swipe.
        touch(&f, MotionAction::Down, 200.0, 150.0, 1000);
        for step in 1..=4 {
            touch(
                &f,
                MotionAction::Move,
                200.0 + 20.0 * step as f32,
                150.0 - step as f32,
                1000 + 16 * step,
            );
        }
        touch(&f, MotionAction::Move, 285.0, 60.0, 1080);
        assert!(f.row.offset_x.get() > 0.0);
        assert_eq!(f.row.offset_y.get(), 0.0);
        touch(&f, MotionAction::Up, 285.0, 60.0, 1400);
        assert!(!f.row.is_leaving());
        f.window.frames(ms(1400), ms(4400), ms(16));
        assert_eq!(f.row.offset_x.get(), 0.0);
        // It starts up, then the finger goes sideways more than up: still a swipe up.
        touch(&f, MotionAction::Down, 200.0, 150.0, 5000);
        for step in 1..=3 {
            touch(
                &f,
                MotionAction::Move,
                200.0 + step as f32,
                150.0 - 10.0 * step as f32,
                5000 + 16 * step,
            );
        }
        touch(&f, MotionAction::Move, 300.0, 125.0, 5064);
        assert_eq!(f.row.offset_x.get(), 0.0);
        assert!(f.row.offset_y.get() < 0.0);
        touch(&f, MotionAction::Up, 300.0, 125.0, 5400);
        assert!(!f.row.is_leaving());
        assert_eq!(f.dismissed.get(), 0);
        assert_eq!(f.swiped_up.get(), 0);
    }

    #[test]
    fn a_pull_down_is_reported_once_and_springs_back() {
        let f = fixture(r#"{"touch": true}"#);
        let pulled = Rc::new(Cell::new(0));
        {
            let pulled = pulled.clone();
            f.row
                .pulled_down
                .connect(move |()| pulled.set(pulled.get() + 1))
                .detach();
        }
        let pull = |t0: u64| {
            touch(&f, MotionAction::Down, 200.0, 120.0, t0);
            let mut t = t0;
            for step in 1..=8 {
                t += 16;
                touch(&f, MotionAction::Move, 200.0, 120.0 + 10.0 * step as f32, t);
            }
            t += 16;
            touch(&f, MotionAction::Up, 200.0, 200.0, t);
            t
        };
        // Not asked for: the row does not swipe down.
        let t = pull(1000);
        assert_eq!(pulled.get(), 0);
        f.row.swipe_down_enabled.set(true);
        let mut t = t + 100;
        touch(&f, MotionAction::Down, 200.0, 120.0, t);
        let mut before = 0.0;
        let mut reported = None;
        for step in 1..=10 {
            t += 16;
            touch(&f, MotionAction::Move, 200.0, 120.0 + 5.0 * step as f32, t);
            let now = f64::from(f.row.drag.drag.active_translation.get().y);
            if reported.is_none() && pulled.get() == 1 {
                reported = Some((before, now));
            }
            before = now;
        }
        // Past 16 dp of this swipe's travel it is reported, once, and the row does not move down.
        let (before, at) = reported.expect("the pull down is reported");
        let dp16 = f.profile.dp(16.0);
        assert!(before <= dp16 && at > dp16, "{before} {at} {dp16}");
        assert_eq!(pulled.get(), 1);
        assert_eq!(f.row.offset_y.get(), 0.0, "a pop-up does not slide down");
        // A quick lift after the pull down dismisses nothing.
        touch(&f, MotionAction::Up, 200.0, 170.0, t + 16);
        assert!(!f.row.is_leaving());
        assert_eq!(f.dismissed.get(), 0);
        assert_eq!(f.swiped_up.get(), 0);
        // The next swipe may report again.
        pull(t + 200);
        assert_eq!(pulled.get(), 2);
    }

    #[test]
    fn a_cancelled_swipe_dismisses_nothing() {
        let f = fixture(r#"{"touch": true}"#);
        touch(&f, MotionAction::Down, 100.0, 130.0, 1000);
        let mut x = 100.0;
        let mut t = 1000;
        for _ in 0..15 {
            x += 20.0;
            t += 8;
            touch(&f, MotionAction::Move, x, 130.0, t);
        }
        assert!(f.row.offset_x.get() > 0.6 * 400.0);
        assert!(f.row.touched.get());
        // Far and quick: lifted here it would go; the compositor takes the touch instead.
        touch(&f, MotionAction::Cancel, x, 130.0, t + 8);
        assert!(!f.row.is_leaving());
        assert!(!f.row.touched.get());
        assert_eq!(f.row.slider().x.target_value(), 0.0, "it springs back");
        f.window.frames(ms(t), ms(t + 3000), ms(16));
        assert_eq!(f.row.offset_x.get(), 0.0);
        assert_eq!(f.dismissed.get(), 0);
    }

    #[test]
    fn a_finger_on_the_row_touches_it() {
        let f = fixture(r#"{"touch": true}"#);
        assert!(!f.row.touched.get());
        touch(&f, MotionAction::Down, 100.0, 130.0, 1000);
        assert!(f.row.touched.get(), "pressed");
        touch(&f, MotionAction::Move, 140.0, 130.0, 1016);
        assert!(f.row.touched.get(), "swiping");
        touch(&f, MotionAction::Up, 140.0, 130.0, 1300);
        assert!(!f.row.touched.get());
        let mouse = fixture(r#"{"pointer": true}"#);
        mouse.window.mouse(
            MotionAction::Down,
            Button::Primary,
            Point::new(100.0, 130.0),
            ms(1000),
        );
        assert!(
            mouse.row.touched.get(),
            "a pressed button too (tap.pressed)"
        );
        mouse.window.mouse(
            MotionAction::Up,
            Button::Primary,
            Point::new(100.0, 130.0),
            ms(1050),
        );
        assert!(!mouse.row.touched.get());
    }

    /// The circle's colour against the row's surface with a state veil of the text colour over it.
    fn contrast(a: Color, b: Color) -> f32 {
        (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs()
    }

    #[test]
    fn the_close_circle_contrasts_with_the_row_in_every_state() {
        let f = fixture(r#"{"pointer": true}"#);
        let theme = &f._shell.theme;
        let row = f.row.color.get();
        let text = theme.surface_text.get();
        // The row's colour as drawn: normal, hovered (veil 6 %) and pressed (veil 10 %).
        let states = [row, row.mix(text, 0.06), row.mix(text, 0.1)];
        let circle = f.row.close_button.color.get();
        assert_eq!(circle, theme.secondary_container.get());
        for background in states {
            assert!(
                contrast(circle, background) > 0.05,
                "circle {circle:?} against {background:?}"
            );
        }
        // The cross stays readable on it.
        assert!(contrast(f.row.close_icon_color(), circle) > 0.5);
        // Pointing at the row does not change the circle; pressing it makes it stronger.
        f.window.mouse(
            MotionAction::HoverMove,
            Button::Primary,
            Point::new(100.0, 130.0),
            ms(4000),
        );
        f.window.frames(ms(4000), ms(4200), ms(16));
        assert!(f.row.hovered.get());
        assert_eq!(f.row.close_button.color.get(), circle);
        assert!(f.row.close_button_shown());
    }

    #[test]
    fn a_mouse_taps_and_uses_the_dismiss_button() {
        let f = fixture(r#"{"pointer": true}"#);
        let click = |button: Button, x: f32, y: f32, t: u64| {
            f.window
                .mouse(MotionAction::Down, button, Point::new(x, y), ms(t));
            f.window
                .mouse(MotionAction::Up, button, Point::new(x, y), ms(t + 50));
        };
        click(Button::Primary, 50.0, 130.0, 1000);
        click(Button::Secondary, 60.0, 140.0, 2000);
        click(Button::Tertiary, 60.0, 140.0, 3000);
        assert_eq!(*f.taps.borrow(), ["tap 50 30", "menu 60 40", "middle"]);
        assert!(f.row.pointer_focus.get());
        // The dismiss button is there before the pointer rests on the row; a mouse drag does not swipe.
        assert!(f.row.close_button_shown());
        f.window.mouse(
            MotionAction::HoverMove,
            Button::Primary,
            Point::new(100.0, 130.0),
            ms(4000),
        );
        assert!(f.row.hovered.get());
        f.window.frames(ms(4000), ms(4200), ms(16));
        assert!(f.row.close_button_shown());
        f.window.mouse(
            MotionAction::Down,
            Button::Primary,
            Point::new(100.0, 130.0),
            ms(4300),
        );
        f.window.mouse(
            MotionAction::Move,
            Button::Primary,
            Point::new(350.0, 130.0),
            ms(4400),
        );
        f.window.mouse(
            MotionAction::Up,
            Button::Primary,
            Point::new(350.0, 130.0),
            ms(4500),
        );
        assert_eq!(f.row.offset_x.get(), 0.0);
        assert!(!f.row.is_leaving());
        // The button: CLOSE_BUTTON_DP (48 dp) across, 8 dp from the top and the end; its centre.
        let dp = |v: f64| f.profile.dp(v) as f32;
        let half = dp(CLOSE_BUTTON_DP) / 2.0;
        let (bx, by) = (
            400.0 - dp(CLOSE_BUTTON_DP) - dp(8.0) + half,
            100.0 + dp(8.0) + half,
        );
        f.window.mouse(
            MotionAction::HoverMove,
            Button::Primary,
            Point::new(bx, by),
            ms(4600),
        );
        click(Button::Primary, bx, by, 4700);
        assert!(f.row.is_leaving());
        f.window.frames(ms(4800), ms(5600), ms(16));
        assert_eq!(f.dismissed.get(), 1);
        // A row on its way out takes no taps.
        click(Button::Primary, 50.0, 130.0, 6000);
        assert_eq!(f.taps.borrow().len(), 3, "{:?}", f.taps.borrow());
    }

    #[test]
    fn dismiss_and_leave_up_without_collapse() {
        let f = fixture(r#"{"pointer": true}"#);
        f.row.collapse_when_dismissed.set(false);
        f.row.dismiss(-1);
        f.row.dismiss(1);
        f.window.frames(ms(100), ms(400), ms(16));
        assert_eq!(f.row.offset_x.get(), -(400.0 + f.profile.dp(16.0)));
        assert_eq!(f.row.openness.get(), 1.0, "a pop-up does not close up");
        assert_eq!(f.dismissed.get(), 1);
        f.row.leave_up();
        f.window.frames(ms(500), ms(800), ms(16));
        assert_eq!(f.swiped_up.get(), 0, "already leaving");
        // The surface's corners follow the radii (150 ms).
        f.row.top_radius.set(4.0);
        f.window.frames(ms(900), ms(1100), ms(16));
        assert_eq!(f.row.surface().top_left_radius.get(), 4.0);
    }
}
