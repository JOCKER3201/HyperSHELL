// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsSlider.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the MouseArea is an exclusive `PointHandler` (with `preventStealing`'s effect: an exclusive point is not
// intercepted) and a `HoverHandler` for the cursor; the WheelHandler takes mice and touchpads (`angleDelta.y ||
// angleDelta.x`).
//
// Owner: p2-quick-settings.

use std::cell::Cell;
use std::rc::Rc;

use hyper_shell_logic::shade::shade_layout::{self, Dimensions};
use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceSet, Keysym};
use hypertk::{HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, Signal, WheelHandler};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::quick_settings_model::cloned;
use crate::widgets::icon::Icon;

/// Quick settings' slider (brightness, volume): a track with the icon at its start and a thumb.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsSlider {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `value`.
    pub value: Prop<f64>,
    /// `icon`.
    pub icon: Prop<String>,
    /// `iconClickable`.
    pub icon_clickable: Prop<bool>,
    /// `accessibleName`.
    pub accessible_name: Prop<String>,
    /// `trackHeight`.
    pub track_height: Memo<f64>,
    /// `thumbX`.
    pub thumb_x: Memo<f64>,
    /// `moved(value)`.
    pub moved: Signal<f64>,
    /// `iconClicked`.
    pub icon_clicked: Signal<()>,
    icon_area: Memo<f64>,
    thumb_width: Memo<f64>,
    travel: Memo<f64>,
    _parts: Vec<Rectangle>,
    _glyph: Rc<Icon>,
    _area: PointHandler,
    _hover: HoverHandler,
    _wheel: WheelHandler,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsSlider>>>` changes when the object does).
impl PartialEq for QsSlider {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsSlider {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, dims: Memo<Dimensions>) -> Rc<QsSlider> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let value = Prop::new(0.0_f64);
        let icon = Prop::new(String::new());
        let icon_clickable = Prop::new(false);
        let accessible_name = Prop::new(String::new());
        let moved: Signal<f64> = Signal::new();
        let icon_clicked: Signal<()> = Signal::new();

        let track_height =
            Memo::new(cloned!(profile, dims => move || profile.dp(dims.get().track_height)));
        let thumb_width =
            Memo::new(cloned!(profile, dims => move || profile.dp(dims.get().thumb_width)));
        let thumb_height =
            Memo::new(cloned!(profile, dims => move || profile.dp(dims.get().thumb_height)));
        // Material 3's expressive slider leaves a gap on each side of the thumb.
        let gap =
            Memo::new(cloned!(profile, dims => move || profile.dp(dims.get().thumb_width + 2.0)));
        let icon_area = track_height.clone();
        let travel = {
            let (width, icon_area, thumb_width) =
                (item.width.clone(), icon_area.clone(), thumb_width.clone());
            Memo::new(move || {
                (f64::from(width.get()) - icon_area.get() - thumb_width.get()).max(1.0)
            })
        };
        let thumb_x = Memo::new(cloned!(icon_area, value, travel => move || {
            icon_area.get() + value.get().clamp(0.0, 1.0) * travel.get()
        }));

        item.implicit_height.bind(cloned!(track_height, thumb_height, profile, dims => move || {
            (track_height.get().max(thumb_height.get()) + 2.0 * profile.dp(dims.get().slider_padding)) as f32
        }));
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Slider);
        accessible
            .name
            .bind(cloned!(accessible_name => move || accessible_name.get()));
        {
            let (moved, value) = (moved.clone(), value.clone());
            item.on_key(move |event| {
                if !is_press(event) {
                    return false;
                }
                let delta = match event.keysym {
                    Keysym::LEFT | Keysym::DOWN => -0.05,
                    Keysym::RIGHT | Keysym::UP => 0.05,
                    _ => return false,
                };
                moved.emit((value.get_untracked() + delta).clamp(0.0, 1.0));
                true
            })
            .detach();
        }

        // The filled part, up to the gap before the thumb: rounded outside, nearly square at the thumb.
        let active = Rectangle::new();
        item.add_child(&active);
        active
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        active
            .width
            .bind(cloned!(track_height, thumb_x, gap => move || {
                track_height.get().max(thumb_x.get() - gap.get()) as f32
            }));
        active
            .height
            .bind(cloned!(track_height => move || track_height.get() as f32));
        active
            .color
            .bind(cloned!(theme => move || theme.primary.get()));
        active.top_left_radius.bind(
            cloned!(track_height, profile => move || profile.pill(track_height.get()) as f32),
        );
        active.bottom_left_radius.bind(
            cloned!(track_height, profile => move || profile.pill(track_height.get()) as f32),
        );
        active
            .top_right_radius
            .bind(cloned!(profile => move || profile.group_radius(false) as f32));
        active
            .bottom_right_radius
            .bind(cloned!(profile => move || profile.group_radius(false) as f32));

        let rest = Rectangle::new();
        item.add_child(&rest);
        rest.anchors().vertical_center(Some(item.vertical_center()));
        rest.x.bind(cloned!(thumb_x, thumb_width, gap => move || {
            (thumb_x.get() + thumb_width.get() + gap.get()) as f32
        }));
        {
            let (width, x) = (item.width.clone(), rest.x.clone());
            rest.width.bind(move || (width.get() - x.get()).max(0.0));
        }
        rest.height
            .bind(cloned!(track_height => move || track_height.get() as f32));
        rest.color
            .bind(cloned!(theme => move || theme.secondary_container.get()));
        rest.top_right_radius.bind(
            cloned!(track_height, profile => move || profile.pill(track_height.get()) as f32),
        );
        rest.bottom_right_radius.bind(
            cloned!(track_height, profile => move || profile.pill(track_height.get()) as f32),
        );
        rest.top_left_radius
            .bind(cloned!(profile => move || profile.group_radius(false) as f32));
        rest.bottom_left_radius
            .bind(cloned!(profile => move || profile.group_radius(false) as f32));

        let thumb = Rectangle::new();
        item.add_child(&thumb);
        thumb
            .x
            .bind(cloned!(thumb_x => move || thumb_x.get() as f32));
        thumb
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        thumb
            .width
            .bind(cloned!(thumb_width => move || thumb_width.get() as f32));
        thumb
            .height
            .bind(cloned!(thumb_height => move || thumb_height.get() as f32));
        thumb
            .radius
            .bind(cloned!(thumb_width, profile => move || profile.pill(thumb_width.get()) as f32));
        thumb
            .color
            .bind(cloned!(theme => move || theme.primary.get()));

        let glyph = Icon::new(shell);
        item.add_child(&glyph.item);
        {
            let (icon_area, width) = (icon_area.clone(), glyph.item.width.clone());
            glyph
                .item
                .x
                .bind(move || (icon_area.get() as f32 - width.get()) / 2.0);
        }
        glyph
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        glyph.name.bind(cloned!(icon => move || icon.get()));
        glyph
            .size
            .bind(cloned!(profile, dims => move || profile.dp(dims.get().slider_icon)));
        glyph
            .color
            .bind(cloned!(theme => move || theme.primary_text.get()));
        glyph.filled.set(true);

        // The keyboard focus ring.
        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().fill(Some(&item));
        {
            let (profile, margins) = (profile.clone(), ring.anchors().margins.clone());
            margins.bind(move || -profile.dp(3.0) as f32);
        }
        {
            let (height, profile) = (ring.height.clone(), profile.clone());
            ring.radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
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

        let value_at = {
            let (icon_area, thumb_width, travel) =
                (icon_area.clone(), thumb_width.clone(), travel.clone());
            move |x: f64| {
                shade_layout::slider_value(
                    x - icon_area.get_untracked() - thumb_width.get_untracked() / 2.0,
                    travel.get_untracked(),
                )
            }
        };
        let area = PointHandler::new(&item);
        area.exclusive.set(true);
        let press_x = Rc::new(Cell::new(0.0_f64));
        let dragging = Rc::new(Cell::new(false));
        {
            let (press_x, dragging) = (press_x.clone(), dragging.clone());
            area.pressed
                .connect(move |event| {
                    press_x.set(f64::from(event.position.x));
                    dragging.set(false);
                })
                .detach();
        }
        {
            let (press_x, dragging, moved, profile, active) = (
                press_x.clone(),
                dragging.clone(),
                moved.clone(),
                profile.clone(),
                area.active.clone(),
            );
            let value_at = value_at.clone();
            area.moved
                .connect(move |event| {
                    if !active.get_untracked() {
                        return;
                    }
                    let x = f64::from(event.position.x);
                    if !dragging.get() && (x - press_x.get()).abs() > profile.dp(4.0) {
                        dragging.set(true);
                    }
                    if dragging.get() {
                        moved.emit(value_at(x));
                    }
                })
                .detach();
        }
        {
            let (dragging, moved, icon_clicked, icon_clickable, icon_area) = (
                dragging.clone(),
                moved.clone(),
                icon_clicked.clone(),
                icon_clickable.clone(),
                icon_area.clone(),
            );
            let value_at = value_at.clone();
            area.released
                .connect(move |event| {
                    if dragging.get() {
                        return;
                    }
                    let x = f64::from(event.position.x);
                    if icon_clickable.get_untracked() && x < icon_area.get_untracked() {
                        icon_clicked.emit(());
                    } else {
                        moved.emit(value_at(x));
                    }
                })
                .detach();
        }
        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let wheel = WheelHandler::new(&item);
        wheel.accepted_devices.set(DeviceSet::POINTER);
        {
            let (moved, value) = (moved.clone(), value.clone());
            wheel
                .wheel
                .connect(move |event| {
                    if event.stop {
                        return;
                    }
                    let notches = if event.angle_delta.1 != 0 {
                        event.angle_delta.1
                    } else {
                        event.angle_delta.0
                    };
                    let delta = f64::from(notches) / 120.0 * 0.05;
                    moved.emit((value.get_untracked() + delta).clamp(0.0, 1.0));
                })
                .detach();
        }

        Rc::new(QsSlider {
            item,
            profile,
            dims,
            value,
            icon,
            icon_clickable,
            accessible_name,
            track_height,
            thumb_x,
            moved,
            icon_clicked,
            icon_area,
            thumb_width,
            travel,
            _parts: vec![active, rest, thumb, ring],
            _glyph: glyph,
            _area: area,
            _hover: hover,
            _wheel: wheel,
        })
    }

    /// `step(delta)`.
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub fn step(&self, delta: f64) {
        self.moved
            .emit((self.value.get_untracked() + delta).clamp(0.0, 1.0));
    }

    /// `valueAt(x)`.
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub fn value_at(&self, x: f64) -> f64 {
        shade_layout::slider_value(
            x - self.icon_area.get_untracked() - self.thumb_width.get_untracked() / 2.0,
            self.travel.get_untracked(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, Keysym, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::QsSlider;
    use crate::shade::quick_settings_model::test_support::{dims, profile, shell};

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn geometry_and_values() {
        let shell = shell();
        let profile = profile(&shell);
        let slider = QsSlider::new(&shell, profile.clone(), dims());
        slider.item.width.set(400.0);
        // Phone sizes: a 40 dp track, a 4 x 52 dp thumb, 6 dp of padding.
        assert!(close(slider.track_height.get(), profile.dp(40.0)));
        assert_eq!(
            slider.item.implicit_height.get(),
            (profile.dp(52.0) + 2.0 * profile.dp(6.0)) as f32
        );
        let icon_area = profile.dp(40.0);
        let travel = 400.0 - icon_area - profile.dp(4.0);
        slider.value.set(0.5);
        assert!(close(slider.thumb_x.get(), icon_area + 0.5 * travel));
        slider.value.set(2.0);
        assert!(close(slider.thumb_x.get(), icon_area + travel));
        // valueAt: shadeLayout.sliderValue(x - iconArea - thumbWidth / 2, travel).
        let x = icon_area + profile.dp(2.0) + 0.25 * travel;
        assert!(close(slider.value_at(x), 0.25));
        assert_eq!(slider.value_at(0.0), 0.0);
        assert_eq!(slider.value_at(1000.0), 1.0);
    }

    #[test]
    fn clicks_drags_keys_and_the_icon() {
        let shell = shell();
        let profile = profile(&shell);
        let slider = QsSlider::new(&shell, profile.clone(), dims());
        let window = HeadlessWindow::new(Size::new(500.0, 200.0));
        window.content_item().add_child(&slider.item);
        slider.item.width.set(400.0);
        slider.item.y.set(20.0);
        slider.value.set(0.5);
        window.frame(Duration::from_millis(16));
        let moved = Rc::new(RefCell::new(Vec::new()));
        {
            let moved = moved.clone();
            slider
                .moved
                .connect(move |value| moved.borrow_mut().push(*value))
                .detach();
        }
        let clicked = Rc::new(RefCell::new(0));
        {
            let clicked = clicked.clone();
            slider
                .icon_clicked
                .connect(move |_| *clicked.borrow_mut() += 1)
                .detach();
        }
        let icon_area = profile.dp(40.0);
        let travel = 400.0 - icon_area - profile.dp(4.0);
        let at =
            |value: f64| Point::new((icon_area + profile.dp(2.0) + value * travel) as f32, 40.0);
        // A click sets the value there.
        let t = |ms: u64| Duration::from_millis(ms);
        window.mouse(MotionAction::Down, Button::Primary, at(0.75), t(100));
        window.mouse(MotionAction::Up, Button::Primary, at(0.75), t(150));
        // A drag past 4 dp follows the pointer, and its release sets nothing more.
        window.mouse(MotionAction::Down, Button::Primary, at(0.2), t(300));
        window.motion(
            MotionAction::Move,
            hypertk::input::DeviceClass::Mouse,
            at(0.4),
            t(320),
        );
        window.mouse(MotionAction::Up, Button::Primary, at(0.4), t(340));
        let values = moved.borrow().clone();
        assert_eq!(values.len(), 2);
        assert!(close(values[0], 0.75));
        assert!(close(values[1], 0.4));
        // The icon of a slider whose icon is clickable.
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            Point::new(10.0, 40.0),
            t(500),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            Point::new(10.0, 40.0),
            t(520),
        );
        assert_eq!(*clicked.borrow(), 0);
        assert!(close(*moved.borrow().last().unwrap(), 0.0));
        slider.icon_clickable.set(true);
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            Point::new(10.0, 40.0),
            t(700),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            Point::new(10.0, 40.0),
            t(720),
        );
        assert_eq!(*clicked.borrow(), 1);
        // Arrows step by 5 %.
        moved.borrow_mut().clear();
        slider.item.force_active_focus();
        window.press_key(Keysym::RIGHT, 0, None, t(800));
        window.press_key(Keysym::DOWN, 0, None, t(820));
        slider.step(0.6);
        assert_eq!(moved.borrow().len(), 3);
        assert!(close(moved.borrow()[0], 0.55));
        assert!(close(moved.borrow()[1], 0.45));
        assert!(close(moved.borrow()[2], 1.0));
    }
}
