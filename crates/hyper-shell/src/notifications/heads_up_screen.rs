// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/HeadsUpScreen.qml
// See LICENSES/Apache-2.0.txt.
//
// The pop-up's place, slide and touch delay are Android's (AOSP SystemUI statusbar/notification/headsup and
// res/values/dimens.xml, through `headsUp.js`).
//
// PORT: the window is a `LayerWindow` (overlay layer, all anchors, exclusive zone -1, keyboard none, namespace
// `hyper-shell:notifications`, transparent, mapped while `entry` is set); its input region is the card's holder, and
// while the menu shows the whole window minus the keyboard's rectangle (the QML's `mask` Region).
// PORT: what the QML's `PanelWindow` holds is a private `HeadsUpContent` on the window's content item, so that it also
// lives in a headless window for the tests; the window binds its visibility and input region to the content's. The
// shadow's `MultiEffect` over an invisible `caster` is a `MultiEffect` with the caster as its child (HyperTK's
// MultiEffect applies to its children). The `Loader` of the card makes a new card for every notification shown.
// PORT: `onHeldChanged` is a subscription to the `held` memo.
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 4.3).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::notifications::heads_up::{self, Align};
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Rect, Size};
use hypertk::{
    Anchors, Anim, Animation, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions,
    Memo, MultiEffect, ParallelAnimation, Prop, PropertyAnimation, Rectangle, Screen, Timer,
};

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::notifications::notification_card::NotificationCard;
use crate::notifications::notification_entry::NotificationEntry;
use crate::notifications::notifications::Notifications;
use crate::widgets::item_menu::ItemMenu;
use crate::widgets::keep_touch::KeepTouch;

/// The namespace of the heads-up windows.
pub const NAMESPACE: &str = "hyper-shell:notifications";

/// The pop-up of one screen (made by `Notifications` for every screen).
pub struct HeadsUpScreen {
    pub window: LayerWindow,
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub profile: Rc<ScreenProfile>,
    /// The screen's name.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub screen_name: String,
    /// `wanted`: the manager's current notification when its screen is this one.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub wanted: Memo<Option<Rc<NotificationEntry>>>,
    /// `entry`: the card shown (stays while it slides out).
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub entry: Prop<Option<Rc<NotificationEntry>>>,
    /// `cardWidth`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub card_width: Memo<f64>,
    /// `cardHovered`: the pointer rests on the card.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub card_hovered: Prop<bool>,
    /// `cardTouched`: a finger or a pen is on the card.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/NEXT-PORT.md section 4.3) that no file reads yet"
    )]
    pub card_touched: Prop<bool>,
    /// `held`: the pointer rests on the card, a finger is on it or its menu shows: the pop-up waits, neither timing
    /// out nor giving its place to the next one, as SystemUI keeps a heads-up that is touched or tracked.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/NEXT-PORT.md section 4.3) that no file reads yet"
    )]
    pub held: Memo<bool>,
    /// `menuShown`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub menu_shown: Memo<bool>,
    content: Rc<HeadsUpContent>,
}

impl HeadsUpScreen {
    pub fn new(
        shell: &Shell,
        screen: &Screen,
        manager: &Rc<Notifications>,
    ) -> Result<Rc<HeadsUpScreen>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        let screen_name = profile.screen.name.clone();
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(screen_name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        let content = HeadsUpContent::new(shell, profile.clone(), &window.content_item(), manager);
        {
            let visible = content.visible.clone();
            window.visible().bind(move || visible.get());
        }
        {
            let region = content.input_region.clone();
            window.input_region().bind(move || Some(region.get()));
        }
        Ok(Rc::new(HeadsUpScreen {
            window,
            profile,
            screen_name,
            wanted: content.wanted.clone(),
            entry: content.entry.clone(),
            card_width: content.card_width.clone(),
            card_hovered: content.card_hovered.clone(),
            card_touched: content.card_touched.clone(),
            held: content.held.clone(),
            menu_shown: content.menu_shown.clone(),
            content,
        }))
    }

    pub fn close(&self) {
        self.content.close();
        self.window.close();
    }
}

/// What the QML's `PanelWindow` holds, with the screen's state: on a window's content item.
pub(crate) struct HeadsUpContent {
    shell: Weak<crate::context::ShellContext>,
    profile: Rc<ScreenProfile>,
    manager: Weak<Notifications>,
    pub(crate) wanted: Memo<Option<Rc<NotificationEntry>>>,
    pub(crate) entry: Prop<Option<Rc<NotificationEntry>>>,
    pub(crate) card_width: Memo<f64>,
    /// `slide`.
    slide: Memo<f64>,
    pub(crate) card_hovered: Prop<bool>,
    pub(crate) card_touched: Prop<bool>,
    pub(crate) menu_shown: Memo<bool>,
    pub(crate) held: Memo<bool>,
    /// `window.visible`.
    pub(crate) visible: Memo<bool>,
    /// `window.mask`.
    pub(crate) input_region: Memo<Vec<Rect>>,
    /// `holder` and its `lift`.
    pub(crate) holder: Item,
    lift: Prop<f64>,
    /// `loader.active`.
    loader_active: Prop<bool>,
    /// `loader.item`.
    pub(crate) card: Prop<Option<Rc<NotificationCard>>>,
    pub(crate) menu: Rc<ItemMenu>,
    touch_delay: Timer,
    enter: PropertyAnimation<f64>,
    leave: ParallelAnimation,
    /// The shadow (`caster` in the `MultiEffect`).
    _shadow: (MultiEffect, Rectangle),
    /// A finger resting on a heads-up before it swipes keeps its touch, and its long press is the shell's.
    _keep_touch: KeepTouch,
    subscriptions: RefCell<Vec<hypertk::Subscription>>,
}

/// `rect` minus `hole`: up to four disjoint rectangles (the bands above and below the hole, then its sides).
fn subtract(rect: Rect, hole: Rect) -> Vec<Rect> {
    let (left, top, right, bottom) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    let hole_left = hole.x.max(left);
    let hole_top = hole.y.max(top);
    let hole_right = (hole.x + hole.width).min(right);
    let hole_bottom = (hole.y + hole.height).min(bottom);
    if hole_left >= hole_right || hole_top >= hole_bottom {
        return vec![rect];
    }
    let mut parts = Vec::with_capacity(4);
    if hole_top > top {
        parts.push(Rect::new(left, top, rect.width, hole_top - top));
    }
    if bottom > hole_bottom {
        parts.push(Rect::new(
            left,
            hole_bottom,
            rect.width,
            bottom - hole_bottom,
        ));
    }
    if hole_left > left {
        parts.push(Rect::new(
            left,
            hole_top,
            hole_left - left,
            hole_bottom - hole_top,
        ));
    }
    if right > hole_right {
        parts.push(Rect::new(
            hole_right,
            hole_top,
            right - hole_right,
            hole_bottom - hole_top,
        ));
    }
    parts
}

/// The input region: the holder; while the menu shows, the whole window minus the keyboard (its rectangle's pixels
/// rounded outwards).
pub(crate) fn input_region(
    holder: Rect,
    window: Size,
    menu_shown: bool,
    keyboard: &hyper_shell_logic::geometry::Rect,
) -> Vec<Rect> {
    if !menu_shown {
        return vec![holder];
    }
    let whole = Rect::new(0.0, 0.0, window.width, window.height);
    let hole = Rect::new(
        keyboard.x.floor() as f32,
        keyboard.y.floor() as f32,
        keyboard.width.ceil() as f32,
        keyboard.height.ceil() as f32,
    );
    if hole.width <= 0.0 || hole.height <= 0.0 {
        return vec![whole];
    }
    subtract(whole, hole)
}

impl HeadsUpContent {
    pub(crate) fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        root: &Item,
        manager: &Rc<Notifications>,
    ) -> Rc<HeadsUpContent> {
        let theme = shell.theme.clone();
        let screen_name = profile.screen.name.clone();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let wanted = {
            let (current, current_screen, name) = (
                manager.current.clone(),
                manager.current_screen.clone(),
                screen_name.clone(),
            );
            Memo::new(move || {
                if current_screen.with(|screen| *screen == name) {
                    current.get()
                } else {
                    None
                }
            })
        };
        let entry: Prop<Option<Rc<NotificationEntry>>> = Prop::new(None);
        let place = {
            let (metrics, work_area, px_per_dp) = (
                profile.metrics.clone(),
                profile.work_area.clone(),
                profile.px_per_dp.clone(),
            );
            Memo::new(move || {
                heads_up::layout(
                    metrics.get().width_dp,
                    work_area.get().width / px_per_dp.get(),
                )
            })
        };
        let card_width = {
            let (place, dp) = (place.clone(), dp.clone());
            Memo::new(move || dp(place.get().width))
        };
        let pad = {
            let dp = dp.clone();
            Memo::new(move || dp(24.0))
        };
        let slide = {
            let dp = dp.clone();
            Memo::new(move || dp(heads_up::APPEAR_OFFSET_DP))
        };
        let card_x = {
            let (place, work_area, card_width, dp) = (
                place.clone(),
                profile.work_area.clone(),
                card_width.clone(),
                dp.clone(),
            );
            Memo::new(move || {
                let place = place.get();
                let area = work_area.get();
                if place.align == Align::Center {
                    area.x + (area.width - card_width.get()) / 2.0
                } else {
                    area.x + dp(place.margin)
                }
            })
        };
        let room = {
            let (card_x, pad, slide, work_area, dp) = (
                card_x.clone(),
                pad.clone(),
                slide.clone(),
                profile.work_area.clone(),
                dp.clone(),
            );
            Memo::new(move || {
                let room_x = (card_x.get() - pad.get()).max(0.0);
                let room_y =
                    (work_area.get().y + dp(heads_up::TOP_MARGIN_DP) - pad.get() - slide.get())
                        .max(0.0);
                (room_x, room_y)
            })
        };
        let card_hovered = Prop::new(false);
        let card_touched = Prop::new(false);

        let holder = Item::new();
        holder.set_debug_name("HeadsUpScreen.holder");
        let lift = Prop::new(0.0);
        {
            let slide = slide.clone();
            lift.set(-slide.get_untracked());
        }
        let loader_active = Prop::new(false);
        let card: Prop<Option<Rc<NotificationCard>>> = Prop::new(None);
        {
            let (room, pad) = (room.clone(), pad.clone());
            holder.x.bind(move || (room.get().0 + pad.get()) as f32);
        }
        {
            let (room, pad, slide, lift) = (room.clone(), pad.clone(), slide.clone(), lift.clone());
            holder
                .y
                .bind(move || (room.get().1 + pad.get() + slide.get() + lift.get()) as f32);
        }
        {
            let card_width = card_width.clone();
            holder.width.bind(move || card_width.get() as f32);
        }
        {
            let card = card.clone();
            holder.height.bind(move || {
                card.with(|card| card.as_ref().map_or(0.0, |card| card.item.height.get()))
            });
        }
        {
            let loader_active = loader_active.clone();
            holder.visible.bind(move || loader_active.get());
        }
        root.add_child(&holder);

        // The shadow: a shape a little smaller than the card, so that only its blur shows beyond the edge.
        let effect = MultiEffect::new();
        let caster = Rectangle::new();
        {
            let (card, dp) = (card.clone(), dp.clone());
            effect.x.bind(move || {
                let offset =
                    card.with(|card| card.as_ref().map_or(0.0, |card| card.row.offset_x.get()));
                (offset + dp(2.0)) as f32
            });
        }
        {
            let (card, dp) = (card.clone(), dp.clone());
            effect.y.bind(move || {
                let offset =
                    card.with(|card| card.as_ref().map_or(0.0, |card| card.row.offset_y.get()));
                (offset + dp(2.0)) as f32
            });
        }
        {
            let (width, dp) = (holder.width.clone(), dp.clone());
            effect.width.bind(move || width.get() - dp(4.0) as f32);
        }
        {
            let (height, dp) = (holder.height.clone(), dp.clone());
            effect.height.bind(move || height.get() - dp(4.0) as f32);
        }
        effect.shadow_enabled.set(true);
        {
            let theme = theme.clone();
            effect.shadow_color.bind(move || theme.shadow.get());
        }
        {
            let card = card.clone();
            effect.shadow_opacity.bind(move || {
                let opacity = card.with(|card| {
                    card.as_ref()
                        .map_or(1.0, |card| card.row.surface_opacity.get())
                });
                (0.45 * opacity) as f32
            });
        }
        effect.shadow_blur.set(1.0);
        {
            let dp = dp.clone();
            effect.shadow_vertical_offset.bind(move || dp(4.0) as f32);
        }
        effect.auto_padding_enabled.set(true);
        {
            let opacity = holder.opacity.clone();
            effect.opacity.bind(move || opacity.get());
        }
        {
            let width = effect.width.clone();
            caster.width.bind(move || width.get());
        }
        {
            let height = effect.height.clone();
            caster.height.bind(move || height.get());
        }
        {
            let profile = profile.clone();
            caster
                .radius
                .bind(move || profile.surface_radius(26.0) as f32);
        }
        caster.color.set(Color::BLACK);
        effect.add_child(&caster);
        holder.add_child(&effect);

        // The notification's menu (ShellState.requestItemMenu from NotificationCard, in this window's coordinates).
        let menu = ItemMenu::new(shell, profile.clone());
        {
            let inset = profile.keyboard_inset.clone();
            menu.reserved_bottom.bind(move || inset.get());
        }
        root.add_child(&menu.item);
        let menu_shown = {
            let opened = menu.opened.clone();
            Memo::new(move || opened.get())
        };
        let held = {
            let (card_hovered, card_touched, menu_shown) = (
                card_hovered.clone(),
                card_touched.clone(),
                menu_shown.clone(),
            );
            Memo::new(move || card_hovered.get() || card_touched.get() || menu_shown.get())
        };

        let touch_delay = Timer::with_interval(std::time::Duration::from_millis(
            heads_up::TOUCH_DELAY_MS as u64,
        ));
        let enter = PropertyAnimation::new(&lift, Anim::duration_ms(220).easing(Easing::OutCubic));
        enter.set_to(0.0);
        let leave = ParallelAnimation::new();
        let leave_lift =
            PropertyAnimation::new(&lift, Anim::duration_ms(160).easing(Easing::InCubic));
        {
            let dp = dp.clone();
            leave_lift.set_to(-dp(16.0));
        }
        let leave_opacity = PropertyAnimation::new(&holder.opacity, Anim::duration_ms(160));
        leave_opacity.set_to(0.0);
        leave.add(leave_lift);
        leave.add(leave_opacity);

        let visible = {
            let entry = entry.clone();
            Memo::new(move || entry.with(Option::is_some))
        };
        let input_region = {
            let (x, y, width, height) = (
                holder.x.clone(),
                holder.y.clone(),
                holder.width.clone(),
                holder.height.clone(),
            );
            let (root_width, root_height) = (root.width.clone(), root.height.clone());
            let (menu_shown, keyboard) = (menu_shown.clone(), profile.keyboard_rect.clone());
            Memo::new(move || {
                input_region(
                    Rect::new(x.get(), y.get(), width.get(), height.get()),
                    Size::new(root_width.get(), root_height.get()),
                    menu_shown.get(),
                    &keyboard.get(),
                )
            })
        };

        // A finger resting on a heads-up before it swipes keeps its touch, and its long press is the shell's
        // (KeepTouch), last in the window.
        let keep_touch = KeepTouch::new(root, &shell.services.hyperwm);

        let content = Rc::new(HeadsUpContent {
            shell: Rc::downgrade(shell),
            profile,
            manager: Rc::downgrade(manager),
            wanted,
            entry,
            card_width,
            slide,
            card_hovered,
            card_touched,
            menu_shown,
            held,
            visible,
            input_region,
            holder,
            lift,
            loader_active,
            card,
            menu,
            touch_delay,
            enter,
            leave,
            _shadow: (effect, caster),
            _keep_touch: keep_touch,
            subscriptions: RefCell::new(Vec::new()),
        });
        content.connect(shell, &screen_name);
        content
    }

    fn connect(self: &Rc<Self>, shell: &Shell, screen_name: &str) {
        let weak = Rc::downgrade(self);
        let mut subscriptions = self.subscriptions.borrow_mut();
        subscriptions.push(self.wanted.on_change({
            let weak = weak.clone();
            move |wanted| {
                if let Some(content) = weak.upgrade() {
                    content.wanted_changed(wanted.clone());
                }
            }
        }));
        // The pop-up waits while it is held (the manager forgets the hold by itself when the card goes).
        subscriptions.push(self.held.on_change({
            let weak = weak.clone();
            move |&held| {
                if let Some(manager) = weak.upgrade().and_then(|content| content.manager.upgrade())
                {
                    manager.set_hovered(held);
                }
            }
        }));
        // A new card (or none): the old card's hover, touch and menu go with it.
        subscriptions.push(self.entry.on_change({
            let weak = weak.clone();
            move |_| {
                if let Some(content) = weak.upgrade() {
                    content.card_hovered.set(false);
                    content.card_touched.set(false);
                    content.menu.close();
                }
            }
        }));
        subscriptions.push(self.leave.finished().connect({
            let weak = weak.clone();
            move |_| {
                if let Some(content) = weak.upgrade() {
                    content.set_loader_active(false);
                    content.entry.set(None);
                    content.holder.opacity.set(1.0);
                }
            }
        }));
        let name = screen_name.to_owned();
        subscriptions.push(
            shell
                .shell_state
                .item_menu_requested
                .connect(move |request| {
                    let Some(content) = weak.upgrade() else {
                        return;
                    };
                    if request.screen != name || request.source.host != "headsUp" {
                        return;
                    }
                    content.menu.title.set(request.source.title.clone());
                    content
                        .menu
                        .open(request.source.actions.clone(), request.source.rect, false);
                }),
        );
    }

    /// `onWantedChanged`.
    fn wanted_changed(self: &Rc<Self>, wanted: Option<Rc<NotificationEntry>>) {
        if let Some(wanted) = wanted {
            self.leave.stop();
            self.holder.opacity.set(1.0);
            self.lift.set(-self.slide.get_untracked());
            self.set_loader_active(false);
            self.entry.set(Some(wanted));
            self.set_loader_active(true);
        } else if self.entry.with(Option::is_some) {
            self.leave.start();
        }
    }

    /// `loader.active`: true makes the card for `entry` (its `Component.onCompleted` starts the touch delay and the
    /// slide in), false destroys it.
    fn set_loader_active(self: &Rc<Self>, active: bool) {
        if self.loader_active.get_untracked() == active {
            return;
        }
        if !active {
            self.loader_active.set(false);
            if let Some(card) = self.card.get_untracked() {
                self.card.set(None);
                card.item.destroy();
            }
            return;
        }
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let card = NotificationCard::new(&shell, self.profile.clone());
        {
            let entry = self.entry.clone();
            card.entry.bind(move || entry.get());
        }
        card.heads_up.set(true);
        {
            // For 700 ms after it appeared, a finger does not reach it.
            let running = self.touch_delay.running.clone();
            card.row.touch_enabled.bind(move || !running.get());
        }
        {
            let width = self.holder.width.clone();
            card.item.width.bind(move || width.get());
        }
        let scope = card.item.scope();
        let weak = Rc::downgrade(self);
        scope.add(card.activated.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(content) = weak.upgrade()
                    && let Some(manager) = content.manager.upgrade()
                {
                    manager.finish(content.entry.get_untracked().as_ref());
                }
            }
        }));
        scope.add(card.row.swiped_up.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(content) = weak.upgrade()
                    && let Some(manager) = content.manager.upgrade()
                    && let Some(entry) = content.entry.get_untracked()
                {
                    manager.hide_and_snooze(&entry);
                }
            }
        }));
        // A pull down opens the shade, where the notification is, and the pop-up goes (HeadsUpTouchHelper).
        scope.add(card.row.pulled_down.connect({
            let weak = weak.clone();
            move |()| {
                let Some(content) = weak.upgrade() else {
                    return;
                };
                if let Some(manager) = content.manager.upgrade() {
                    manager.finish(content.entry.get_untracked().as_ref());
                }
                if let Some(shell) = content.shell.upgrade() {
                    shell
                        .shell_state
                        .open_shade(&content.profile.screen.name, "notifications");
                }
            }
        }));
        scope.add(card.row.hovered.on_change({
            let weak = weak.clone();
            move |&hovered| {
                if let Some(content) = weak.upgrade() {
                    content.card_hovered.set(hovered);
                }
            }
        }));
        scope.add(card.row.touched.on_change(move |&touched| {
            if let Some(content) = weak.upgrade() {
                content.card_touched.set(touched);
            }
        }));
        self.holder.add_child(&card.item);
        self.card.set(Some(card));
        self.loader_active.set(true);
        // Component.onCompleted.
        self.touch_delay.restart();
        self.enter.start();
    }

    /// The window's closing: the card goes with it.
    pub(crate) fn close(&self) {
        self.leave.stop();
        self.enter.stop();
        self.subscriptions.borrow_mut().clear();
    }

    /// `lift` (tests).
    #[cfg(test)]
    pub(crate) fn lift(&self) -> f64 {
        self.lift.get()
    }

    /// Whether the touch delay runs (tests).
    #[cfg(test)]
    pub(crate) fn touch_delay_running(&self) -> bool {
        self.touch_delay.running.get()
    }

    /// Ends the touch delay as its timer would (tests).
    #[cfg(test)]
    pub(crate) fn end_touch_delay(&self) {
        self.touch_delay.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::notifications::heads_up;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::notifications::notification_store::set_clock;
    use crate::notifications::notification_store::testing::{T0, arrive, source};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        manager: Rc<Notifications>,
        content: Rc<HeadsUpContent>,
    }

    fn fixture(width: f64, height: f64) -> Fixture {
        set_clock(T0);
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", width, height, 1.0));
        let window = HeadlessWindow::new(Size::new(width as f32, height as f32));
        let manager = Notifications::new(&shell).unwrap();
        let content =
            HeadsUpContent::new(&shell, profile.clone(), &window.content_item(), &manager);
        window.frame(ms(0));
        Fixture {
            shell,
            profile,
            window,
            manager,
            content,
        }
    }

    /// Where the card stands: `headsUp.js`'s layout in the work area, 8 dp below its top.
    fn expected_card(f: &Fixture) -> (f64, f64, f64) {
        let area = f.profile.work_area.get();
        let px_per_dp = f.profile.px_per_dp.get();
        let place = heads_up::layout(f.profile.metrics.get().width_dp, area.width / px_per_dp);
        let width = f.profile.dp(place.width);
        let x = if place.align == heads_up::Align::Center {
            area.x + (area.width - width) / 2.0
        } else {
            area.x + f.profile.dp(place.margin)
        };
        let pad = f.profile.dp(24.0);
        let slide = f.profile.dp(heads_up::APPEAR_OFFSET_DP);
        let room_y = (area.y + f.profile.dp(heads_up::TOP_MARGIN_DP) - pad - slide).max(0.0);
        let room_x = (x - pad).max(0.0);
        (room_x + pad, room_y + pad + slide, width)
    }

    #[test]
    fn the_card_slides_in_at_its_place() {
        let f = fixture(1280.0, 720.0);
        assert!(!f.content.visible.get());
        arrive(&f.shell, &source(1, "Mail", 1));
        assert_eq!(f.manager.current.get().map(|entry| entry.id), Some(1));
        assert!(f.content.visible.get());
        let card = f.content.card.get().expect("a card");
        assert!(card.heads_up.get());
        assert!(!card.row.touch_enabled.get(), "700 ms without touches");
        assert!(f.content.touch_delay_running());
        let (x, y, width) = expected_card(&f);
        assert_eq!(f.content.card_width.get(), width);
        assert_eq!(f.content.holder.width.get(), width as f32);
        assert_eq!(f.content.holder.x.get(), x as f32);
        // It starts 32 dp above its place and slides down in 220 ms.
        let slide = f.profile.dp(32.0);
        assert_eq!(f.content.lift(), -slide);
        assert_eq!(f.content.holder.y.get(), (y - slide) as f32);
        f.window.frames(ms(16), ms(400), ms(16));
        assert_eq!(f.content.lift(), 0.0);
        assert_eq!(f.content.holder.y.get(), y as f32);
        // Only the card takes input.
        let holder = f.content.holder.geometry();
        assert_eq!(f.content.input_region.get(), [holder]);
        assert!(holder.height > 0.0);
        f.content.end_touch_delay();
        assert!(card.row.touch_enabled.get());
    }

    #[test]
    fn a_compact_screen_centres_the_card() {
        let f = fixture(300.0, 640.0);
        arrive(&f.shell, &source(1, "Mail", 1));
        let place = heads_up::layout(
            f.profile.metrics.get().width_dp,
            f.profile.work_area.get().width / f.profile.px_per_dp.get(),
        );
        assert!(place.compact);
        let (x, _, width) = expected_card(&f);
        assert_eq!(f.content.holder.x.get(), x as f32);
        assert_eq!(f.content.card_width.get(), width);
    }

    #[test]
    fn the_menu_takes_the_whole_window_but_the_keyboard() {
        let holder = Rect::new(24.0, 40.0, 412.0, 90.0);
        let window = Size::new(1280.0, 720.0);
        let none = hyper_shell_logic::geometry::Rect::new(0.0, 0.0, 0.0, 0.0);
        assert_eq!(input_region(holder, window, false, &none), [holder]);
        assert_eq!(
            input_region(holder, window, true, &none),
            [Rect::new(0.0, 0.0, 1280.0, 720.0)]
        );
        // The keyboard's pixels, rounded outwards, are left out.
        let keyboard = hyper_shell_logic::geometry::Rect::new(0.0, 420.4, 1280.0, 299.6);
        assert_eq!(
            input_region(holder, window, true, &keyboard),
            [Rect::new(0.0, 0.0, 1280.0, 420.0)]
        );
        let floating = hyper_shell_logic::geometry::Rect::new(100.5, 300.0, 600.0, 200.0);
        assert_eq!(
            input_region(holder, window, true, &floating),
            [
                Rect::new(0.0, 0.0, 1280.0, 300.0),
                Rect::new(0.0, 500.0, 1280.0, 220.0),
                Rect::new(0.0, 300.0, 100.0, 200.0),
                Rect::new(700.0, 300.0, 580.0, 200.0),
            ]
        );
    }

    #[test]
    fn the_menu_holds_the_pop_up_and_goes_with_the_card() {
        let f = fixture(1280.0, 720.0);
        arrive(&f.shell, &source(1, "Mail", 1));
        let card = f.content.card.get().unwrap();
        card.open_menu(10.0, 10.0, false);
        assert!(f.content.menu_shown.get());
        assert!(
            f.manager.hovered.get(),
            "the pop-up waits while its menu shows"
        );
        assert_eq!(
            f.content.input_region.get(),
            [Rect::new(0.0, 0.0, 1280.0, 720.0)]
        );
        // A menu asked for the shade is not this window's.
        f.content.menu.close();
        assert!(!f.manager.hovered.get());
        card.heads_up.set(false);
        card.open_menu(10.0, 10.0, false);
        assert!(!f.content.menu_shown.get());
        card.heads_up.set(true);
        card.open_menu(10.0, 10.0, false);
        assert!(f.content.menu_shown.get());
        // The next notification takes the card's place: the menu closes.
        f.manager.finish(None);
        arrive(&f.shell, &source(2, "Chat", 1));
        assert!(!f.content.menu_shown.get());
        assert_eq!(f.content.entry.get().map(|entry| entry.id), Some(2));
    }

    /// A finger's event on the window at `t` ms (the notifications' clock follows).
    fn touch(f: &Fixture, action: hypertk::input::MotionAction, x: f32, y: f32, t: u64) {
        set_clock(T0 + t as f64);
        f.window.motion(
            action,
            hypertk::input::DeviceClass::TouchScreen,
            hypertk::core::geom::Point::new(x, y),
            ms(t),
        );
    }

    /// The card's middle, once it has come in and takes touches.
    fn card_middle(f: &Fixture) -> (f32, f32) {
        f.window.frames(ms(16), ms(400), ms(16));
        f.content.end_touch_delay();
        let holder = f.content.holder.geometry();
        (
            holder.x + holder.width / 2.0,
            holder.y + holder.height / 2.0,
        )
    }

    #[test]
    fn a_touched_card_holds_the_pop_up() {
        use hypertk::input::MotionAction;
        let f = fixture(1280.0, 720.0);
        arrive(&f.shell, &source(1, "Mail", 1));
        let (hide, _) = f.manager.timers();
        let (x, y) = card_middle(&f);
        assert!(hide.running.get());
        let before = f.shell.services.hyperwm.dispatched().len();
        touch(&f, MotionAction::Down, x, y, 1000);
        assert!(f.content.card_touched.get());
        assert!(f.content.held.get());
        assert!(f.manager.hovered.get(), "the pop-up waits under a finger");
        assert!(!hide.running.get());
        assert!(
            f.shell.services.hyperwm.dispatched().len() > before,
            "the finger keeps its touch (KeepTouch)"
        );
        // A short sideways move, too short to dismiss: still held while it lasts.
        touch(&f, MotionAction::Move, x + 30.0, y, 1016);
        touch(&f, MotionAction::Move, x + 40.0, y, 1032);
        assert!(f.manager.hovered.get());
        touch(&f, MotionAction::Up, x + 40.0, y, 1400);
        assert!(!f.content.card_touched.get());
        assert!(!f.manager.hovered.get());
        assert!(hide.running.get(), "the timeout starts over");
        assert_eq!(hide.interval.get(), Duration::from_millis(5000));
        assert_eq!(f.manager.current.get().map(|entry| entry.id), Some(1));
        // A new card clears the touch.
        f.content.card_touched.set(true);
        f.manager.finish(None);
        arrive(&f.shell, &source(2, "Chat", 1));
        assert!(!f.content.card_touched.get());
        assert!(!f.content.held.get());
    }

    #[test]
    fn a_pull_down_opens_the_shade_and_puts_the_pop_up_away() {
        use hypertk::input::MotionAction;
        let f = fixture(1280.0, 720.0);
        let mail = source(1, "Mail", 1);
        arrive(&f.shell, &mail);
        let (x, y) = card_middle(&f);
        touch(&f, MotionAction::Down, x, y, 1000);
        for step in 1..=8 {
            touch(
                &f,
                MotionAction::Move,
                x,
                y + 10.0 * step as f32,
                1000 + 16 * step,
            );
        }
        assert_eq!(f.manager.current.get(), None, "the pop-up is over");
        assert!(
            mail.recorded().is_empty(),
            "the notification stays, in the shade"
        );
        assert_eq!(f.shell.shell_state.shade_screen.get(), "HEADLESS-1");
        assert_eq!(f.shell.shell_state.shade_panel.get(), "notifications");
        touch(&f, MotionAction::Up, x, y + 80.0, 1200);
        assert!(!f.content.card_touched.get());
        assert!(!f.manager.hovered.get());
    }

    #[test]
    fn the_card_leaves_when_the_pop_up_is_over() {
        let f = fixture(1280.0, 720.0);
        let mail = source(1, "Mail", 1);
        arrive(&f.shell, &mail);
        f.window.frames(ms(16), ms(400), ms(16));
        let card = f.content.card.get().unwrap();
        // A tap on the card opens it and ends the pop-up.
        card.activate();
        assert_eq!(mail.recorded(), ["dismiss"]);
        assert_eq!(f.manager.current.get(), None);
        // The card stays while it slides up 16 dp and fades (160 ms).
        assert!(f.content.entry.get().is_some());
        f.window.frames(ms(416), ms(700), ms(16));
        assert_eq!(f.content.entry.get(), None);
        assert!(!f.content.visible.get());
        assert!(f.content.card.get().is_none());
        assert_eq!(f.content.holder.opacity.get(), 1.0);
        // A swipe up puts it away and snoozes the app.
        arrive(&f.shell, &source(2, "Chat", 1));
        let card = f.content.card.get().unwrap();
        card.row.swiped_up.emit(());
        assert_eq!(f.manager.current.get(), None);
        assert!(f.manager.snoozed.get().contains_key("Chat"));
        // Another screen's pop-up is not this screen's.
        arrive(&f.shell, &source(3, "News", 1));
        f.manager.current_screen.set("OTHER-1".into());
        assert_eq!(f.content.wanted.get(), None);
    }
}
