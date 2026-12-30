// Ported from hyper-shell (Apache-2.0):
//   Modules/Osd/OsdPill.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the fill's `layer.effect: MultiEffect { maskSource }` (the fill cut to the track's rounded shape) is a
// `ClippingRectangle` with the track's radius around the fill and the handle; the MouseArea is an exclusive
// `PointHandler` (press, move, release, cancel) with a `WheelHandler` for its `onWheel`. A touchpad's end-of-scroll
// frame (`WheelEvent::stop`, no delta) is not a step: Qt sends no wheel event for it to a MouseArea.
//
// Owner: p2-osd-power-tray-dialogs.

use std::rc::Rc;

use hyper_shell_logic::osd::osd_model;
use hypertk::a11y::Role;
use hypertk::anim::Easing;
use hypertk::core::geom::Color;
use hypertk::{
    Anim, ClippingRectangle, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, Signal,
    TapHandler, WheelHandler,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::widgets::icon::Icon;

/// The vertical pill: a slider (drag, click, wheel) and a button (mute).
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct OsdPill {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `level`.
    pub level: Prop<f64>,
    /// `muted`.
    pub muted: Prop<bool>,
    /// `label`.
    pub label: Prop<String>,
    /// `buttonIcon`.
    pub button_icon: Prop<String>,
    /// `buttonActive`.
    pub button_active: Prop<bool>,
    /// `minimum`.
    pub minimum: Prop<f64>,
    /// `sliderHeight`.
    pub slider_height: Prop<f64>,
    /// `held`.
    pub held: Memo<bool>,
    /// `dragging`.
    pub dragging: Prop<bool>,
    /// `shownLevel`.
    pub shown_level: Memo<f64>,
    /// `levelRequested(level)`.
    pub level_requested: Signal<f64>,
    /// `stepRequested(direction)`.
    pub step_requested: Signal<i32>,
    /// `buttonClicked`.
    pub button_clicked: Signal<()>,
    /// `touched`.
    pub touched: Signal<()>,
    parts: PillParts,
}

/// The pill's children and handlers, kept with it.
#[allow(
    dead_code,
    reason = "the children and handlers live as long as the pill"
)]
struct PillParts {
    drag_level: Prop<f64>,
    background: Rectangle,
    slider: Item,
    track: Rectangle,
    clip: ClippingRectangle,
    fill: Rectangle,
    handle: Rectangle,
    area: Item,
    area_points: PointHandler,
    area_wheel: WheelHandler,
    button: Rectangle,
    glyph: Rc<Icon>,
    state_layer: Rectangle,
    hover: HoverHandler,
    button_hover: HoverHandler,
    button_tap: TapHandler,
}

impl OsdPill {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<OsdPill> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let level = Prop::new(0.0);
        let muted = Prop::new(false);
        let label = Prop::new(String::new());
        let button_icon = Prop::new("volume_up".to_owned());
        let button_active = Prop::new(true);
        let minimum = Prop::new(0.0);
        let slider_height = {
            let profile = profile.clone();
            Prop::bound(move || profile.dp(254.0))
        };
        let dragging = Prop::new(false);
        let drag_level = Prop::new(0.0);
        let level_requested: Signal<f64> = Signal::new();
        let step_requested: Signal<i32> = Signal::new();
        let button_clicked: Signal<()> = Signal::new();
        let touched: Signal<()> = Signal::new();
        let dp = |value: f64| {
            let profile = profile.clone();
            Memo::new(move || profile.dp(value))
        };
        let pad = dp(4.0);
        let slider_width = dp(52.0);
        let button_size = dp(48.0);
        let shown_level = {
            let (dragging, drag_level, level) =
                (dragging.clone(), drag_level.clone(), level.clone());
            Memo::new(move || {
                if dragging.get() {
                    drag_level.get()
                } else {
                    level.get()
                }
            })
        };
        {
            let profile = profile.clone();
            item.implicit_width.bind(move || profile.dp(60.0) as f32);
        }
        {
            let (slider_height, pad, button_size) =
                (slider_height.clone(), pad.clone(), button_size.clone());
            item.implicit_height
                .bind(move || (slider_height.get() + 3.0 * pad.get() + button_size.get()) as f32);
        }

        let hover = HoverHandler::new(&item);

        let background = Rectangle::new();
        item.add_child(&background);
        background.anchors().fill(Some(&item));
        {
            let (width, profile) = (background.width.clone(), profile.clone());
            background
                .radius
                .bind(move || profile.pill(f64::from(width.get())) as f32);
        }
        {
            let theme = theme.clone();
            background
                .color
                .bind(move || theme.surface_container_high.get());
        }
        background.border_width.set(1.0);
        {
            let theme = theme.clone();
            background
                .border_color
                .bind(move || Theme::with_alpha(theme.outline_variant.get(), 0.5));
        }

        // The slider: a rounded track filled from the bottom up to the level.
        let slider = Item::new();
        item.add_child(&slider);
        {
            let (width, slider_width) = (item.width.clone(), slider_width.clone());
            slider
                .x
                .bind(move || (f64::from(width.get()) - slider_width.get()) as f32 / 2.0);
        }
        {
            let pad = pad.clone();
            slider.y.bind(move || pad.get() as f32);
        }
        {
            let slider_width = slider_width.clone();
            slider.width.bind(move || slider_width.get() as f32);
        }
        {
            let slider_height = slider_height.clone();
            slider.height.bind(move || slider_height.get() as f32);
        }
        {
            let accessible = slider.accessible();
            accessible.role.set(Role::Slider);
            let label = label.clone();
            accessible.name.bind(move || label.get());
            let shown_level = shown_level.clone();
            accessible
                .description
                .bind(move || format!("{} percent", osd_model::percent(shown_level.get())));
        }

        let track = Rectangle::new();
        slider.add_child(&track);
        track.anchors().fill(Some(&slider));
        {
            let (width, profile) = (track.width.clone(), profile.clone());
            track
                .radius
                .bind(move || profile.pill(f64::from(width.get())) as f32);
        }
        {
            let theme = theme.clone();
            track.color.bind(move || theme.secondary_container.get());
        }

        // The fill is cut to the track's rounded shape.
        let clip = ClippingRectangle::new();
        slider.add_child(&clip);
        clip.anchors().fill(Some(&slider));
        clip.color.set(Color::TRANSPARENT);
        {
            let (width, profile) = (clip.width.clone(), profile.clone());
            clip.radius
                .bind(move || profile.pill(f64::from(width.get())) as f32);
        }

        let fill = Rectangle::new();
        clip.add_child(&fill);
        fill.anchors().bottom(Some(clip.bottom()));
        {
            let width = clip.width.clone();
            fill.width.bind(move || width.get());
        }
        {
            let (height, shown_level) = (clip.height.clone(), shown_level.clone());
            fill.height
                .bind(move || (f64::from(height.get()) * shown_level.get()) as f32);
        }
        {
            let (theme, muted) = (theme.clone(), muted.clone());
            fill.color.bind(move || {
                if muted.get() {
                    theme.outline.get()
                } else {
                    theme.primary.get()
                }
            });
        }
        {
            let behavior = fill
                .height
                .behavior(Anim::duration_ms(120).easing(Easing::OutCubic));
            let dragging = dragging.clone();
            behavior.enabled.bind(move || !dragging.get());
        }

        // The handle: a short bar inside the end of the fill, where a finger would hold it.
        let handle = Rectangle::new();
        clip.add_child(&handle);
        {
            let profile = profile.clone();
            handle.width.bind(move || profile.dp(20.0) as f32);
        }
        {
            let profile = profile.clone();
            handle.height.bind(move || profile.dp(4.0) as f32);
        }
        {
            let (width, handle_width) = (clip.width.clone(), handle.width.clone());
            handle
                .x
                .bind(move || (width.get() - handle_width.get()) / 2.0);
        }
        {
            let (fill_y, profile) = (fill.y.clone(), profile.clone());
            handle.y.bind(move || fill_y.get() + profile.dp(8.0) as f32);
        }
        {
            let (height, profile) = (handle.height.clone(), profile.clone());
            handle
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let (theme, muted) = (theme.clone(), muted.clone());
            handle.color.bind(move || {
                if muted.get() {
                    theme.surface.get()
                } else {
                    theme.primary_text.get()
                }
            });
        }
        {
            let (fill_height, profile) = (fill.height.clone(), profile.clone());
            handle.opacity.bind(move || {
                if f64::from(fill_height.get()) > profile.dp(24.0) {
                    0.8
                } else {
                    0.0
                }
            });
        }

        // The whole width of the pill takes the pointer, a little more than the slider shows, for fingers.
        let area = Item::new();
        item.add_child(&area);
        {
            let slider_y = slider.y.clone();
            area.y.bind(move || slider_y.get());
        }
        {
            let width = item.width.clone();
            area.width.bind(move || width.get());
        }
        {
            let height = slider.height.clone();
            area.height.bind(move || height.get());
        }
        let area_points = PointHandler::new(&area);
        area_points.exclusive.set(true);
        let level_for = {
            let (area, minimum) = (area.clone(), minimum.clone());
            move |y: f32| {
                osd_model::level_at(
                    f64::from(y),
                    f64::from(area.height.get_untracked()),
                    Some(minimum.get_untracked()),
                    Some(1.0),
                )
            }
        };
        {
            let (dragging, drag_level, level_requested, touched, level_for) = (
                dragging.clone(),
                drag_level.clone(),
                level_requested.clone(),
                touched.clone(),
                level_for.clone(),
            );
            area_points
                .pressed
                .connect(move |event| {
                    dragging.set(true);
                    let value = level_for(event.position.y);
                    drag_level.set(value);
                    level_requested.emit(value);
                    touched.emit(());
                })
                .detach();
        }
        {
            let (active, drag_level, level_requested, touched) = (
                area_points.active.clone(),
                drag_level.clone(),
                level_requested.clone(),
                touched.clone(),
            );
            area_points
                .moved
                .connect(move |event| {
                    if !active.get_untracked() {
                        return;
                    }
                    let value = level_for(event.position.y);
                    drag_level.set(value);
                    level_requested.emit(value);
                    touched.emit(());
                })
                .detach();
        }
        {
            let (dragging, touched) = (dragging.clone(), touched.clone());
            area_points
                .released
                .connect(move |_| {
                    dragging.set(false);
                    touched.emit(());
                })
                .detach();
        }
        {
            let dragging = dragging.clone();
            area_points
                .canceled
                .connect(move |_| dragging.set(false))
                .detach();
        }
        let area_wheel = WheelHandler::new(&area);
        {
            let (step_requested, touched) = (step_requested.clone(), touched.clone());
            area_wheel
                .wheel
                .connect(move |event| {
                    if event.stop {
                        return;
                    }
                    step_requested.emit(if event.angle_delta.1 > 0 { 1 } else { -1 });
                    touched.emit(());
                })
                .detach();
        }

        // The button under the slider.
        let button = Rectangle::new();
        item.add_child(&button);
        {
            let button_size = button_size.clone();
            button.width.bind(move || button_size.get() as f32);
        }
        {
            let button_size = button_size.clone();
            button.height.bind(move || button_size.get() as f32);
        }
        {
            let (width, button_width) = (item.width.clone(), button.width.clone());
            button
                .x
                .bind(move || (width.get() - button_width.get()) / 2.0);
        }
        {
            let (slider_y, slider_h, pad) = (slider.y.clone(), slider.height.clone(), pad.clone());
            button
                .y
                .bind(move || slider_y.get() + slider_h.get() + pad.get() as f32);
        }
        {
            let width = button.width.clone();
            button.radius.bind(move || width.get() / 2.0);
        }
        {
            let (theme, muted) = (theme.clone(), muted.clone());
            button.color.bind(move || {
                if muted.get() {
                    theme.surface_container_highest.get()
                } else {
                    theme.primary_container.get()
                }
            });
        }
        let glyph = Icon::new(shell);
        button.add_child(&glyph.item);
        glyph.item.anchors().center_in(Some(&button));
        {
            let button_icon = button_icon.clone();
            glyph.name.bind(move || button_icon.get());
        }
        {
            let profile = profile.clone();
            glyph.size.bind(move || profile.dp(24.0));
        }
        {
            let muted = muted.clone();
            glyph.filled.bind(move || !muted.get());
        }
        {
            let (theme, muted) = (theme.clone(), muted.clone());
            glyph.color.bind(move || {
                if muted.get() {
                    theme.surface_variant_text.get()
                } else {
                    theme.primary_container_text.get()
                }
            });
        }
        // Pointer feedback of Material's state layers: 8 % when hovered, 12 % when pressed.
        let state_layer = Rectangle::new();
        button.add_child(&state_layer);
        state_layer.anchors().fill(Some(&button));
        {
            let width = state_layer.width.clone();
            state_layer.radius.bind(move || width.get() / 2.0);
        }
        {
            let button_active = button_active.clone();
            state_layer.visible.bind(move || button_active.get());
        }
        {
            let theme = theme.clone();
            state_layer
                .color
                .bind(move || theme.primary_container_text.get());
        }
        {
            let accessible = button.accessible();
            accessible.role.set(Role::Button);
            let muted = muted.clone();
            accessible.name.bind(move || {
                if muted.get() {
                    "Unmute".to_owned()
                } else {
                    "Mute".to_owned()
                }
            });
        }
        let button_hover = HoverHandler::new(&button);
        {
            let button_active = button_active.clone();
            button_hover.enabled.bind(move || button_active.get());
        }
        let button_tap = TapHandler::new(&button);
        {
            let button_active = button_active.clone();
            button_tap.enabled.bind(move || button_active.get());
        }
        {
            let (button_clicked, touched) = (button_clicked.clone(), touched.clone());
            button_tap
                .tapped
                .connect(move |_| {
                    button_clicked.emit(());
                    touched.emit(());
                })
                .detach();
        }
        {
            let (pressed, hovered) = (button_tap.pressed.clone(), button_hover.hovered.clone());
            state_layer.opacity.bind(move || {
                if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }

        // The slider is being dragged, or the pointer is on the pill: the pill stays while it is.
        let held = {
            let (dragging, hovered, button_hovered) = (
                dragging.clone(),
                hover.hovered.clone(),
                button_hover.hovered.clone(),
            );
            Memo::new(move || dragging.get() || hovered.get() || button_hovered.get())
        };

        Rc::new(OsdPill {
            item,
            profile,
            level,
            muted,
            label,
            button_icon,
            button_active,
            minimum,
            slider_height,
            held,
            dragging,
            shown_level,
            level_requested,
            step_requested,
            button_clicked,
            touched,
            parts: PillParts {
                drag_level,
                background,
                slider,
                track,
                clip,
                fill,
                handle,
                area,
                area_points,
                area_wheel,
                button,
                glyph,
                state_layer,
                hover,
                button_hover,
                button_tap,
            },
        })
    }

    /// The level a press at `y` (the pill's px) asks for: `levelAt(y − slider.y, slider.height, minimum, 1)`.
    #[cfg(test)]
    pub fn level_at(&self, y: f64) -> f64 {
        osd_model::level_at(
            y - f64::from(self.parts.area.y.get()),
            f64::from(self.parts.area.height.get()),
            Some(self.minimum.get()),
            Some(1.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction, Scroll, ScrollSource};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn notch(value120: i32) -> Scroll {
        Scroll {
            source: ScrollSource::Wheel,
            delta: Point::new(0.0, value120 as f32 / 8.0),
            value120: (0, value120),
            stop: false,
            inverted: false,
        }
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        pill: Rc<OsdPill>,
    }

    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let pill = OsdPill::new(&shell, profile);
        window.content_item().add_child(&pill.item);
        window.frame(ms(1000));
        Fixture {
            shell,
            window,
            pill,
        }
    }

    #[test]
    fn sizes_follow_the_android_dimens() {
        let f = fixture();
        let profile = &f.pill.profile;
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} against {b}");
        near(f64::from(f.pill.item.width.get()), profile.dp(60.0));
        near(
            f64::from(f.pill.item.height.get()),
            profile.dp(254.0) + 3.0 * profile.dp(4.0) + profile.dp(48.0),
        );
        near(f64::from(f.pill.parts.slider.width.get()), profile.dp(52.0));
        near(f64::from(f.pill.parts.slider.y.get()), profile.dp(4.0));
        near(
            f64::from(f.pill.parts.slider.x.get()),
            (profile.dp(60.0) - profile.dp(52.0)) / 2.0,
        );
        near(
            f64::from(f.pill.parts.button.y.get()),
            profile.dp(4.0) + profile.dp(254.0) + profile.dp(4.0),
        );
        near(f64::from(f.pill.parts.button.width.get()), profile.dp(48.0));
        // The track and the clip are fully round.
        near(
            f64::from(f.pill.parts.clip.radius.get()),
            profile.dp(52.0) / 2.0,
        );
        assert_eq!(f.pill.parts.glyph.name.get(), "volume_up");
    }

    #[test]
    fn level_at_y_and_the_fill() {
        let f = fixture();
        let slider_y = f64::from(f.pill.parts.slider.y.get());
        let height = f64::from(f.pill.parts.slider.height.get());
        // The bottom is 0, the top 1, the middle 0.5 (osdModel.levelAt).
        assert!((f.pill.level_at(slider_y + height) - 0.0).abs() < 1e-9);
        assert!((f.pill.level_at(slider_y) - 1.0).abs() < 1e-9);
        assert!((f.pill.level_at(slider_y + height / 2.0) - 0.5).abs() < 1e-9);
        f.pill.minimum.set(0.01);
        assert!((f.pill.level_at(slider_y + height + 50.0) - 0.01).abs() < 1e-9);
        f.pill.level.set(0.25);
        // The fill's Behavior: 120 ms.
        f.window.frame(ms(2000));
        f.window.frame(ms(2200));
        assert!(
            (f64::from(f.pill.parts.fill.height.get()) - height * 0.25).abs() < 0.01,
            "{}",
            f.pill.parts.fill.height.get()
        );
        f.pill.muted.set(true);
        assert_eq!(f.pill.parts.fill.color.get(), f.shell.theme.outline.get());
        assert_eq!(
            f.pill.parts.button.color.get(),
            f.shell.theme.surface_container_highest.get()
        );
        assert!(!f.pill.parts.glyph.filled.get());
        assert_eq!(f.pill.parts.button.accessible().name.get(), "Unmute");
    }

    #[test]
    fn a_drag_asks_for_levels_and_holds() {
        let f = fixture();
        let requested = Rc::new(RefCell::new(Vec::new()));
        {
            let requested = requested.clone();
            f.pill
                .level_requested
                .connect(move |level| requested.borrow_mut().push(*level))
                .detach();
        }
        let touches = Rc::new(std::cell::Cell::new(0));
        {
            let touches = touches.clone();
            f.pill
                .touched
                .connect(move |_| touches.set(touches.get() + 1))
                .detach();
        }
        let slider_y = f.pill.parts.slider.y.get();
        let height = f.pill.parts.slider.height.get();
        let x = 30.0;
        f.window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            Point::new(x, slider_y + height * 0.75),
            ms(1100),
        );
        assert!(f.pill.dragging.get());
        assert!(f.pill.held.get());
        f.window.motion(
            MotionAction::Move,
            DeviceClass::Mouse,
            Point::new(x, slider_y + height * 0.5),
            ms(1120),
        );
        assert!((f.pill.shown_level.get() - 0.5).abs() < 1e-6);
        f.window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            Point::new(x, slider_y + height * 0.5),
            ms(1140),
        );
        assert!(!f.pill.dragging.get());
        let requested = requested.borrow();
        assert_eq!(requested.len(), 2, "{requested:?}");
        assert!((requested[0] - 0.25).abs() < 1e-6);
        assert!((requested[1] - 0.5).abs() < 1e-6);
        assert_eq!(touches.get(), 3);
    }

    #[test]
    fn the_wheel_steps_and_the_button_mutes() {
        let f = fixture();
        let steps = Rc::new(RefCell::new(Vec::new()));
        {
            let steps = steps.clone();
            f.pill
                .step_requested
                .connect(move |direction| steps.borrow_mut().push(*direction))
                .detach();
        }
        let clicks = Rc::new(std::cell::Cell::new(0));
        {
            let clicks = clicks.clone();
            f.pill
                .button_clicked
                .connect(move |_| clicks.set(clicks.get() + 1))
                .detach();
        }
        let at = Point::new(30.0, 100.0);
        // A notch away from the user (value120 −120: QML's angleDelta.y +120) steps up.
        f.window
            .scroll(DeviceClass::Mouse, at, notch(-120), ms(1100));
        f.window
            .scroll(DeviceClass::Mouse, at, notch(120), ms(1200));
        assert_eq!(*steps.borrow(), [1, -1]);
        let button = &f.pill.parts.button;
        let center = Point::new(
            button.x.get() + button.width.get() / 2.0,
            button.y.get() + button.height.get() / 2.0,
        );
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            center,
            ms(1300),
        );
        f.window
            .motion(MotionAction::Up, DeviceClass::TouchScreen, center, ms(1350));
        assert_eq!(clicks.get(), 1);
        // The brightness pill's button does nothing.
        f.pill.button_active.set(false);
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            center,
            ms(1500),
        );
        f.window
            .motion(MotionAction::Up, DeviceClass::TouchScreen, center, ms(1550));
        assert_eq!(clicks.get(), 1);
        assert!(!f.pill.parts.state_layer.visible.get());
    }
}
