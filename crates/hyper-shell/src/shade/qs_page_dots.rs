// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsPageDots.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `Qt.tint(a, b)` is the source-over blend of `b` on `a`; the Repeater over the dots keeps one target per dot,
// remade when the count changes.
//
// Owner: p2-quick-settings.

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::shade::qs_pages::{self as pages, DotsGeometry};
use hypertk::a11y::{Role, States};
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::{
    GesturePolicy, HoverHandler, Item, Memo, Prop, Rectangle, Signal, Subscription, TapHandler,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::shade::quick_settings_model::cloned;

/// `Qt.tint(base, tint)`: the tint's colour mixed into the base by the tint's alpha; the alpha is the sum of both,
/// at most 1 (Qt's documented "tint applied over base", as Qt 6 computes it per channel).
pub(crate) fn tint(base: Color, over: Color) -> Color {
    if over.a >= 1.0 {
        return over;
    }
    if over.a <= 0.0 {
        return base;
    }
    let mix = |b: f32, o: f32| o * over.a + b * (1.0 - over.a);
    Color {
        r: mix(base.r, over.r),
        g: mix(base.g, over.g),
        b: mix(base.b, over.b),
        a: (base.a + over.a).min(1.0),
    }
}

/// One dot's target and its pill.
struct DotItem {
    target: Item,
    _pill: Rectangle,
    _tap: TapHandler,
    _hover: HoverHandler,
}

/// The page dots under the pages (`qsPages.dotsGeometry`).
pub struct QsPageDots {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `count`.
    pub count: Prop<usize>,
    /// `currentPage`.
    pub current_page: Prop<usize>,
    /// `position`.
    pub position: Prop<f64>,
    /// `geometry`.
    pub geometry: Memo<DotsGeometry>,
    /// `pageRequested(page)`.
    pub page_requested: Signal<usize>,
    row: Item,
    dots: RefCell<Vec<DotItem>>,
    _ring: Rectangle,
    _footer_tap: TapHandler,
    _count_watch: RefCell<Option<Subscription>>,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsPageDots>>>` changes when the object does).
impl PartialEq for QsPageDots {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsPageDots {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<QsPageDots> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let count = Prop::new(1_usize);
        let current_page = Prop::new(0_usize);
        let position = Prop::bound(cloned!(current_page => move || current_page.get() as f64));
        let geometry = Memo::new(cloned!(count, current_page, position => move || {
            pages::dots_geometry(count.get(), current_page.get(), Some(position.get()))
        }));
        let page_requested: Signal<usize> = Signal::new();

        item.visible.bind(cloned!(count => move || count.get() > 1));
        item.implicit_height
            .bind(cloned!(count, profile => move || {
                if count.get() > 1 {
                    profile.dp(pages::DOTS_HEIGHT_DP) as f32
                } else {
                    0.0
                }
            }));
        item.active_focus_on_tab()
            .bind(cloned!(count => move || count.get() > 1));
        let accessible = item.accessible();
        accessible.role.set(Role::TabList);
        accessible
            .name
            .bind(cloned!(count, current_page => move || {
                format!("Page {} of {}", current_page.get() + 1, count.get())
            }));

        // A row centred in the footer, as wide as the dots.
        let row = Item::new();
        item.add_child(&row);
        row.anchors().center_in(Some(&item));
        row.width
            .bind(cloned!(profile, geometry => move || profile.dp(geometry.get().width) as f32));
        row.height
            .bind(cloned!(profile => move || profile.dp(pages::DOT_DP) as f32));

        // The focus ring around the dots.
        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().center_in(Some(&row));
        {
            let (row_width, profile) = (row.width.clone(), profile.clone());
            ring.width
                .bind(move || row_width.get() + profile.dp(16.0) as f32);
        }
        {
            let (row_height, profile) = (row.height.clone(), profile.clone());
            ring.height
                .bind(move || row_height.get() + profile.dp(12.0) as f32);
        }
        {
            let height = ring.height.clone();
            ring.radius.bind(move || height.get() / 2.0);
        }
        ring.color.set(Color::TRANSPARENT);
        ring.border_width
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        ring.border_color
            .bind(cloned!(theme => move || theme.secondary.get()));
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        // Taps between the dots stay here.
        let footer_tap = TapHandler::new(&item);
        footer_tap.gesture_policy.set(GesturePolicy::WithinBounds);

        let dots = Rc::new_cyclic(|this: &std::rc::Weak<QsPageDots>| {
            {
                let this = this.clone();
                item.on_key(move |event| {
                    let Some(dots) = this.upgrade() else {
                        return false;
                    };
                    if !is_press(event) {
                        return false;
                    }
                    let current = dots.current_page.get_untracked() as i64;
                    let last = dots.count.get_untracked() as i64 - 1;
                    let target = match event.keysym {
                        Keysym::LEFT => current - 1,
                        Keysym::RIGHT => current + 1,
                        Keysym::HOME => 0,
                        Keysym::END => last,
                        _ => return false,
                    };
                    dots.request_index(target);
                    true
                })
                .detach();
            }
            QsPageDots {
                item,
                profile,
                count,
                current_page,
                position,
                geometry,
                page_requested,
                row,
                dots: RefCell::new(Vec::new()),
                _ring: ring,
                _footer_tap: footer_tap,
                _count_watch: RefCell::new(None),
            }
        });
        // The Repeater: one target per dot of the geometry.
        let rebuild = {
            let weak = Rc::downgrade(&dots);
            move |count: usize| {
                if let Some(dots) = weak.upgrade() {
                    dots.make_dots(&theme, count);
                }
            }
        };
        rebuild(dots.geometry.get_untracked().dots.len());
        let watch = dots
            .geometry
            .on_change(move |geometry| rebuild(geometry.dots.len()));
        *dots._count_watch.borrow_mut() = Some(watch);
        dots
    }

    fn make_dots(self: &Rc<Self>, theme: &Rc<Theme>, count: usize) {
        let mut dots = self.dots.borrow_mut();
        while dots.len() > count {
            if let Some(dot) = dots.pop() {
                dot.target.destroy();
            }
        }
        while dots.len() < count {
            let index = dots.len();
            dots.push(self.make_dot(theme, index));
        }
    }

    fn make_dot(self: &Rc<Self>, theme: &Rc<Theme>, index: usize) -> DotItem {
        let profile = self.profile.clone();
        let geometry = self.geometry.clone();
        let dot = Memo::new(cloned!(geometry => move || {
            geometry.with(|g| g.dots.get(index).copied()).unwrap_or(pages::Dot {
                x: 0.0,
                width: pages::DOT_DP,
                lit: 0.0,
            })
        }));
        // Each dot's target reaches halfway to its neighbours and over the footer's height.
        let target = Item::new();
        self.row.add_child(&target);
        target.x.bind(cloned!(profile, dot => move || profile.dp(dot.get().x - pages::DOT_GAP_DP / 2.0) as f32));
        target.width.bind(
            cloned!(profile, dot => move || profile.dp(dot.get().width + pages::DOT_GAP_DP) as f32),
        );
        target
            .height
            .bind(cloned!(profile => move || profile.dp(pages::DOTS_HEIGHT_DP) as f32));
        {
            let (row_height, height) = (self.row.height.clone(), target.height.clone());
            target
                .y
                .bind(move || (row_height.get() - height.get()) / 2.0);
        }
        let accessible = target.accessible();
        accessible.role.set(Role::Tab);
        {
            let current_page = self.current_page.clone();
            accessible.states.bind(move || {
                if current_page.get() == index {
                    States(States::SELECTABLE.0 | States::SELECTED.0)
                } else {
                    States::SELECTABLE
                }
            });
        }
        {
            let count = self.count.clone();
            accessible
                .name
                .bind(move || format!("Page {} of {}", index + 1, count.get()));
        }

        let pill = Rectangle::new();
        target.add_child(&pill);
        pill.anchors().center_in(Some(&target));
        pill.width
            .bind(cloned!(profile, dot => move || profile.dp(dot.get().width) as f32));
        pill.height
            .bind(cloned!(profile => move || profile.dp(pages::DOT_DP) as f32));
        {
            let height = pill.height.clone();
            pill.radius.bind(move || height.get() / 2.0);
        }
        pill.color.bind(cloned!(theme, dot => move || {
            tint(
                Theme::with_alpha(theme.surface_variant_text.get(), 0.4),
                Theme::with_alpha(theme.primary.get(), dot.get().lit as f32),
            )
        }));

        let tap = TapHandler::new(&target);
        {
            let this = Rc::downgrade(self);
            tap.tapped
                .connect(move |_| {
                    if let Some(dots) = this.upgrade() {
                        dots.request(index);
                    }
                })
                .detach();
        }
        let hover = HoverHandler::new(&target);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        DotItem {
            target,
            _pill: pill,
            _tap: tap,
            _hover: hover,
        }
    }

    fn request_index(&self, page: i64) {
        let last = self.count.get_untracked() as i64 - 1;
        let target = page.min(last).max(0) as usize;
        if target != self.current_page.get_untracked() {
            self.page_requested.emit(target);
        }
    }

    /// `request(page)`.
    pub fn request(&self, page: usize) {
        self.request_index(page as i64);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use hyper_shell_logic::shade::qs_pages as pages;
    use hypertk::core::geom::{Color, Point, Size};
    use hypertk::input::{DeviceClass, Keysym, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::{QsPageDots, tint};
    use crate::shade::quick_settings_model::test_support::{profile, shell};

    #[test]
    fn tint_mixes_by_the_tint_alpha() {
        let base = Color::new(1.0, 0.0, 0.0, 0.4);
        assert_eq!(tint(base, Color::new(0.0, 0.0, 1.0, 0.0)), base);
        assert_eq!(
            tint(base, Color::new(0.0, 0.0, 1.0, 1.0)),
            Color::new(0.0, 0.0, 1.0, 1.0)
        );
        let half = tint(base, Color::new(0.0, 0.0, 1.0, 0.5));
        assert_eq!(half, Color::new(0.5, 0.0, 0.5, 0.9));
    }

    #[test]
    fn dots_geometry_taps_and_keys() {
        let shell = shell();
        let profile = profile(&shell);
        let dots = QsPageDots::new(&shell, profile.clone());
        // One page: hidden, without height.
        assert!(!dots.item.visible.get());
        assert_eq!(dots.item.implicit_height.get(), 0.0);
        dots.count.set(3);
        dots.current_page.set(1);
        assert!(dots.item.visible.get());
        assert_eq!(
            f64::from(dots.item.implicit_height.get()),
            f64::from(profile.dp(24.0) as f32)
        );
        // qsPages.dotsGeometry(3, 1): 8, 24 and 8 dp with 4 dp gaps; position follows the current page.
        assert_eq!(dots.geometry.get(), pages::dots_geometry(3, 1, Some(1.0)));
        assert_eq!(dots.geometry.get().width, 8.0 + 4.0 + 24.0 + 4.0 + 8.0);
        assert_eq!(dots.item.accessible().name.get(), "Page 2 of 3");
        let window = HeadlessWindow::new(Size::new(400.0, 100.0));
        window.content_item().add_child(&dots.item);
        dots.item.width.set(400.0);
        dots.item.height.set(profile.dp(24.0) as f32);
        window.frame(Duration::from_millis(16));
        let requested = Rc::new(RefCell::new(Vec::new()));
        {
            let requested = requested.clone();
            dots.page_requested
                .connect(move |page| requested.borrow_mut().push(*page))
                .detach();
        }
        // A tap on the third dot: the row is centred, its dots start at (400 - width) / 2.
        let row_x = (400.0 - profile.dp(48.0)) / 2.0;
        let third = Point::new(
            (row_x + profile.dp(8.0 + 4.0 + 24.0 + 4.0 + 4.0)) as f32,
            profile.dp(12.0) as f32,
        );
        window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            third,
            Duration::from_millis(100),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            third,
            Duration::from_millis(150),
        );
        // A tap on the current page's dot asks nothing.
        let second = Point::new(
            (row_x + profile.dp(8.0 + 4.0 + 12.0)) as f32,
            profile.dp(12.0) as f32,
        );
        window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            second,
            Duration::from_millis(400),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            second,
            Duration::from_millis(450),
        );
        assert_eq!(*requested.borrow(), [2]);
        dots.item.force_active_focus();
        window.press_key(Keysym::LEFT, 0, None, Duration::from_millis(600));
        window.press_key(Keysym::END, 0, None, Duration::from_millis(620));
        window.press_key(Keysym::HOME, 0, None, Duration::from_millis(640));
        dots.request(7);
        assert_eq!(*requested.borrow(), [2, 0, 2, 0, 2]);
    }
}
