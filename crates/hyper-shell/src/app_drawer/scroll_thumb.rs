// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/ScrollThumb.qml
// See LICENSES/Apache-2.0.txt.
//
// A scroll bar for the grid, in the sheet's right edge: it shows while the grid moves or is pointed at, and can be
// dragged (Launcher3's fast scroller), with the letter the visible apps start with beside it while it is held.
//
// PORT: `view.visibleArea` is computed from the flickable's height, content height and position as Qt computes it
// (`QQuickFlickableVisibleArea::updateVisible`: `heightRatio = height / max(contentHeight, height)`, `yPosition =
// contentY / max(contentHeight, height)`; the grid has no origin offset and HyperTK's views no margins); the
// `MouseArea` is an exclusive `PointHandler` (the left button, as a `MouseArea`'s default); the opacity's `Behavior`,
// whose duration follows `engaged`, is set when `engaged` changes, the duration first.
//
// Owner: p3-drawer-navigation.

use std::rc::Rc;

use hypertk::input::{Button, Buttons, DeviceSet};
use hypertk::{
    Anim, Behavior, Flickable, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, Text,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::icon;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The thumb fades in (ms).
const SHOW_MS: u64 = 100;
/// The thumb fades out (ms).
const HIDE_MS: u64 = 400;
/// The thumb's width changes (ms).
const WIDTH_MS: u64 = 100;

/// A scroll bar for the grid (`ScrollThumb.qml`, Launcher3's fast scroller): in the sheet's right edge, `dp(24)` wide;
/// the thumb shows (opacity 0.9, in 100 ms; out in 400 ms) while the grid moves, is pointed at or dragged, is
/// `dp(4)` wide (`dp(8)` hovered or held, 100 ms) and at least `dp(48)` long; a press on it scrolls the list to it.
pub struct ScrollThumb {
    pub item: Item,
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub profile: Rc<ScreenProfile>,
    /// `view`.
    pub view: Flickable,
    /// `letter`: shown beside the thumb while it is dragged (all apps gives none).
    pub letter: Prop<String>,
    /// `scrollable`: `contentHeight > height + 1`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub scrollable: Memo<bool>,
    /// `range`: `max(1, track height - thumb height)`.
    pub range: Memo<f64>,
    /// `engaged`: moving, hovered or held.
    pub engaged: Memo<bool>,
    /// `thumb`.
    thumb: Rectangle,
    /// The thumb's opacity behaviour (its duration follows `engaged`).
    opacity_behavior: Behavior,
    /// `hover`, `drag` (the `MouseArea`).
    _hover: HoverHandler,
    _drag: PointHandler,
    /// The letter's bubble.
    _bubble: Rectangle,
    _letter_text: Text,
}

/// `visibleArea.heightRatio` and `visibleArea.yPosition` of a flickable (no origin offset, no top margin): Qt's
/// bounds are `minYExtent - maxYExtent + height`, the content and the bottom margin, at least the view's height.
fn visible_area(
    height: f64,
    content_height: f64,
    bottom_margin: f64,
    content_y: f64,
) -> (f64, f64) {
    let bounds = (content_height + bottom_margin.max(0.0)).max(height);
    if bounds == 0.0 {
        return (0.0, 0.0);
    }
    (height / bounds, content_y / bounds)
}

/// The thumb's height: `max(dp(48), track height * heightRatio)`.
fn thumb_height(min: f64, track: f64, ratio: f64) -> f64 {
    min.max(track * ratio)
}

/// The thumb's y: `range * (yPosition / max(0.0001, 1 - heightRatio))`.
fn thumb_y(range: f64, ratio: f64, position: f64) -> f64 {
    range * (position / 0.0001_f64.max(1.0 - ratio))
}

impl ScrollThumb {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, view: Flickable) -> Rc<ScrollThumb> {
        let theme = shell.theme.clone();
        let item = Item::new();
        item.set_debug_name("ScrollThumb");
        let letter = Prop::new(String::new());
        let view_item = view.item.clone();
        let content_height = view.content_height.clone();
        let content_y = view.content_y.clone();
        let bottom_margin = view.bottom_margin.clone();

        let scrollable = cloned!(view_item, content_height => Memo::new(move || {
            content_height.get() > view_item.height.get() + 1.0
        }));
        item.visible
            .bind(cloned!(scrollable => move || scrollable.get()));
        item.width
            .bind(cloned!(profile => move || profile.dp(24.0) as f32));

        let hover = HoverHandler::new(&item);
        hover.accepted_devices.set(DeviceSet::POINTER);
        // The MouseArea: only the thumb takes a press, once it is there to see.
        let drag = PointHandler::new(&item);
        drag.exclusive.set(true);
        drag.accepted_devices.set(DeviceSet::ALL);
        drag.accepted_buttons
            .set(Buttons::default().with(Button::Primary));
        let moving = view.moving.clone();
        let (hovered, pressed) = (hover.hovered.clone(), drag.active.clone());
        let engaged = cloned!(moving, hovered, pressed => Memo::new(move || {
            moving.get() || hovered.get() || pressed.get()
        }));
        drag.enabled
            .bind(cloned!(engaged, scrollable => move || engaged.get() && scrollable.get()));

        // The track fills the item; the thumb at its right edge.
        let thumb = Rectangle::new();
        item.add_child(&thumb);
        thumb
            .width
            .bind(cloned!(profile, pressed, hovered => move || {
                profile.dp(if pressed.get() || hovered.get() { 8.0 } else { 4.0 }) as f32
            }));
        let _ = thumb.width.behavior(Anim::duration_ms(WIDTH_MS));
        {
            let (item, width, profile) = (item.clone(), thumb.width.clone(), profile.clone());
            thumb
                .x
                .bind(move || item.width.get() - profile.dp(4.0) as f32 - width.get());
        }
        let ratio = cloned!(view_item, content_height, content_y => Memo::new(move || {
            visible_area(
                f64::from(view_item.height.get()),
                f64::from(content_height.get()),
                f64::from(bottom_margin.get()),
                f64::from(content_y.get()),
            )
        }));
        thumb.height.bind(cloned!(profile, item, ratio => move || {
            thumb_height(profile.dp(48.0), f64::from(item.height.get()), ratio.get().0) as f32
        }));
        let range = cloned!(item => {
            let height = thumb.height.clone();
            Memo::new(move || 1.0_f64.max(f64::from(item.height.get() - height.get())))
        });
        thumb.y.bind(cloned!(range, ratio => move || {
            let (ratio, position) = ratio.get();
            thumb_y(range.get(), ratio, position) as f32
        }));
        {
            let (width, profile) = (thumb.width.clone(), profile.clone());
            thumb
                .radius
                .bind(move || profile.pill(f64::from(width.get())) as f32);
        }
        thumb.color.bind(cloned!(theme, pressed => move || {
            if pressed.get() {
                theme.primary.get()
            } else {
                theme.outline.get()
            }
        }));
        thumb.opacity.set(0.0);
        let opacity_behavior = thumb.opacity.behavior(Anim::duration_ms(HIDE_MS));

        // The letter beside the thumb while it is held.
        let bubble = Rectangle::new();
        item.add_child(&bubble);
        bubble
            .visible
            .bind(cloned!(pressed, letter => move || pressed.get() && !letter.get().is_empty()));
        bubble
            .width
            .bind(cloned!(profile => move || profile.dp(48.0) as f32));
        {
            let width = bubble.width.clone();
            bubble.height.bind(move || width.get());
            let width = bubble.width.clone();
            bubble.radius.bind(move || width.get() / 2.0);
        }
        {
            let (thumb_x, width, profile) =
                (thumb.x.clone(), bubble.width.clone(), profile.clone());
            bubble
                .x
                .bind(move || thumb_x.get() - profile.dp(8.0) as f32 - width.get());
            let (thumb_y, thumb_h, height) =
                (thumb.y.clone(), thumb.height.clone(), bubble.height.clone());
            bubble
                .y
                .bind(move || thumb_y.get() + thumb_h.get() / 2.0 - height.get() / 2.0);
        }
        bubble
            .color
            .bind(cloned!(theme => move || theme.primary_container.get()));
        let letter_text = icon::text(shell);
        bubble.add_child(&letter_text);
        letter_text.anchors().center_in(Some(&bubble));
        letter_text
            .text
            .bind(cloned!(letter => move || letter.get()));
        letter_text
            .color
            .bind(cloned!(theme => move || theme.primary_container_text.get()));
        letter_text
            .font_size
            .bind(cloned!(profile => move || icon::pixel_size(profile.dp(24.0))));
        letter_text.font_weight.set(icon::MEDIUM);

        let thumb_handle = Rc::new(ScrollThumb {
            item,
            profile,
            view,
            letter,
            scrollable,
            range,
            engaged,
            thumb,
            opacity_behavior,
            _hover: hover,
            _drag: drag,
            _bubble: bubble,
            _letter_text: letter_text,
        });
        thumb_handle.connect();
        thumb_handle
    }

    /// The handlers that need the finished bar, held in its item's scope.
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        // opacity: engaged ? 0.9 : 0, with `Behavior { NumberAnimation { duration: engaged ? 100 : 400 } }`.
        let weak = Rc::downgrade(self);
        scope.add(self.engaged.on_change(move |&engaged| {
            if let Some(bar) = weak.upgrade() {
                bar.opacity_behavior.set_anim(Anim::duration_ms(if engaged {
                    SHOW_MS
                } else {
                    HIDE_MS
                }));
                bar.thumb.opacity.set(if engaged { 0.9 } else { 0.0 });
            }
        }));
        // onPressed / onPositionChanged (while pressed): scrollTo(mouse.y).
        let weak = Rc::downgrade(self);
        scope.add(self._drag.pressed.connect(move |point| {
            if let Some(bar) = weak.upgrade() {
                bar.scroll_to(f64::from(point.position.y));
            }
        }));
        let weak = Rc::downgrade(self);
        scope.add(self._drag.moved.connect(move |point| {
            if let Some(bar) = weak.upgrade() {
                bar.scroll_to(f64::from(point.position.y));
            }
        }));
    }

    /// `scrollTo(y)`: the list's position for a press at `y` on the track.
    pub fn scroll_to(&self, y: f64) {
        let height = f64::from(self.thumb.height.get_untracked());
        let range = self.range.get_untracked();
        let fraction = ((y - height / 2.0) / range).clamp(0.0, 1.0);
        let content = f64::from(self.view.content_height.get_untracked());
        let view = f64::from(self.view.item.height.get_untracked());
        self.view
            .content_y
            .set((fraction * (content - view)) as f32);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn the_visible_area_is_qt_s() {
        // QQuickFlickableVisibleArea: pageSize = height / max(contentHeight, height), pagePos = contentY / the same.
        assert_eq!(visible_area(400.0, 1600.0, 0.0, 400.0), (0.25, 0.25));
        assert_eq!(visible_area(400.0, 200.0, 0.0, 0.0), (1.0, 0.0));
        assert_eq!(visible_area(0.0, 0.0, 0.0, 0.0), (0.0, 0.0));
        // The grid's bottomMargin counts (Qt's maxYExtent includes it): 400 / (1584 + 16).
        assert_eq!(visible_area(400.0, 1584.0, 16.0, 400.0), (0.25, 0.25));
    }

    #[test]
    fn the_thumb_is_at_least_48_dp_and_moves_with_the_list() {
        assert_eq!(thumb_height(48.0, 400.0, 0.25), 100.0);
        assert_eq!(thumb_height(48.0, 400.0, 0.05), 48.0);
        // range * yPosition / (1 - heightRatio): at the end of the list the thumb is at the end of its range.
        assert_eq!(thumb_y(300.0, 0.25, 0.75), 300.0);
        assert_eq!(thumb_y(300.0, 0.25, 0.0), 0.0);
        assert_eq!(thumb_y(1.0, 1.0, 0.0), 0.0);
    }

    struct Fixture {
        window: HeadlessWindow,
        list: Flickable,
        bar: Rc<ScrollThumb>,
        profile: Rc<ScreenProfile>,
    }

    /// A 400 px list of 1600 px of content, the bar beside it.
    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let list = Flickable::new();
        window.content_item().add_child(&list);
        list.item.width.set(300.0);
        list.item.height.set(400.0);
        list.content_height.set(1600.0);
        let bar = ScrollThumb::new(&shell, profile.clone(), list.clone());
        window.content_item().add_child(&bar.item);
        bar.item.x.set(300.0);
        bar.item.height.set(400.0);
        window.frame(ms(1000));
        Fixture {
            window,
            list,
            bar,
            profile,
        }
    }

    #[test]
    fn the_thumb_follows_the_list_and_a_press_scrolls_to_it() {
        let f = fixture();
        assert!(f.bar.scrollable.get());
        assert_eq!(f64::from(f.bar.item.width.get()), f.profile.dp(24.0));
        let height = 100.0_f64.max(f.profile.dp(48.0));
        assert_eq!(f64::from(f.bar.thumb.height.get()), height);
        assert_eq!(f.bar.range.get(), 400.0 - height);
        f.list.content_y.set(600.0);
        f.window.frame(ms(1016));
        assert_eq!(
            f64::from(f.bar.thumb.y.get()),
            ((400.0 - height) * (600.0 / 1600.0) / 0.75) as f32 as f64
        );
        // scrollTo: the fraction of the range under the thumb's middle.
        f.bar.scroll_to(height / 2.0 + (400.0 - height) / 2.0);
        assert_eq!(f.list.content_y.get(), 600.0);
        f.bar.scroll_to(-50.0);
        assert_eq!(f.list.content_y.get(), 0.0);
        f.bar.scroll_to(1000.0);
        assert_eq!(f.list.content_y.get(), 1200.0);
        // Not scrollable: hidden.
        f.list.content_height.set(400.5);
        assert!(!f.bar.scrollable.get());
        assert!(!f.bar.item.visible.get());
    }

    #[test]
    fn the_thumb_shows_in_100_ms_and_goes_in_400_ms() {
        let f = fixture();
        assert_eq!(f.bar.thumb.opacity.get(), 0.0);
        // Pointed at: engaged (a hover of the bar).
        let at = hypertk::core::geom::Point::new(310.0, 50.0);
        f.window.motion(
            hypertk::input::MotionAction::HoverEnter,
            hypertk::input::DeviceClass::Mouse,
            at,
            ms(1000),
        );
        f.window.frame(ms(1001));
        assert!(f.bar.engaged.get());
        f.window.frame(ms(1051));
        let mid = f.bar.thumb.opacity.get();
        assert!(mid > 0.0 && mid < 0.9, "half way in: {mid}");
        f.window.frame(ms(1110));
        assert_eq!(f.bar.thumb.opacity.get(), 0.9);
        f.window.motion(
            hypertk::input::MotionAction::HoverExit,
            hypertk::input::DeviceClass::Mouse,
            at,
            ms(1200),
        );
        f.window.frame(ms(1201));
        assert!(!f.bar.engaged.get());
        f.window.frame(ms(1401));
        let mid = f.bar.thumb.opacity.get();
        assert!(
            mid > 0.0 && mid < 0.9,
            "half way out after 200 of 400 ms: {mid}"
        );
        f.window.frame(ms(1610));
        assert_eq!(f.bar.thumb.opacity.get(), 0.0);
    }
}
