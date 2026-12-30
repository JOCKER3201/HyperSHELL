// Ported from hyper-shell (Apache-2.0):
//   Widgets/RoundIconButton.qml
// See LICENSES/Apache-2.0.txt.
//
// Owner: shell-surfaces.

// Hosted by no P1 window (docs/SHELL.md, "Phase seams"): the shade's tile details (P2) host it.
#![allow(dead_code)]

use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::{HoverHandler, Item, Prop, Rectangle, Signal, TapHandler};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::close_button::{CLOSE_BUTTON_DP, CLOSE_ICON_DP};
use crate::widgets::icon::Icon;

/// A round icon button (SystemUI's TileDetails): 48 dp for fingers, 40 dp for a pointer, transparent or filled with
/// the primary colour, with the state layer and the focus ring; Space and Return click it; role Button named `label`.
pub struct RoundIconButton {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `icon`: a Material Symbols name.
    pub icon: Prop<String>,
    pub label: Prop<String>,
    /// `filledButton`.
    pub filled_button: Prop<bool>,
    /// The button is a close button (a cross): [`CLOSE_BUTTON_DP`] across with a [`CLOSE_ICON_DP`] icon whatever the
    /// input devices, as every close button of the shell.
    pub close_button: Prop<bool>,
    /// `clicked`.
    pub clicked: Signal<()>,
    /// `buttonTap`.
    tap: TapHandler,
    /// `buttonHover`.
    hover: HoverHandler,
    /// The state layer (`opacity` 0.12 pressed, 0.08 hovered).
    state_layer: Rectangle,
    /// The focus ring.
    ring: Rectangle,
    glyph: Rc<Icon>,
}

impl RoundIconButton {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<RoundIconButton> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let icon = Prop::new(String::new());
        let label = Prop::new(String::new());
        let filled_button = Prop::new(false);
        let close_button = Prop::new(false);
        let clicked: Signal<()> = Signal::new();
        {
            let (profile, close_button) = (profile.clone(), close_button.clone());
            item.width.bind(move || {
                profile.dp(if close_button.get() {
                    CLOSE_BUTTON_DP
                } else if profile.touch_first.get() {
                    48.0
                } else {
                    40.0
                }) as f32
            });
        }
        {
            let width = item.width.clone();
            item.height.bind(move || width.get());
        }
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        {
            let label = label.clone();
            accessible.name.bind(move || label.get());
        }
        {
            let clicked = clicked.clone();
            item.on_key(move |event| {
                if is_press(event)
                    && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN)
                {
                    clicked.emit(());
                    return true;
                }
                false
            })
            .detach();
        }

        let background = Rectangle::new();
        item.add_child(&background);
        background.anchors().fill(Some(&item));
        {
            let (width, profile, close_button) = (
                background.width.clone(),
                profile.clone(),
                close_button.clone(),
            );
            background
                .radius
                .bind(move || corner_radius(&profile, close_button.get(), width.get()));
        }
        {
            let (theme, filled) = (theme.clone(), filled_button.clone());
            background.color.bind(move || {
                if filled.get() {
                    theme.primary.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }

        let state_layer = Rectangle::new();
        item.add_child(&state_layer);
        state_layer.anchors().fill(Some(&item));
        {
            let (width, profile, close_button) = (
                state_layer.width.clone(),
                profile.clone(),
                close_button.clone(),
            );
            state_layer
                .radius
                .bind(move || corner_radius(&profile, close_button.get(), width.get()));
        }
        {
            let (theme, filled) = (theme.clone(), filled_button.clone());
            state_layer.color.bind(move || {
                if filled.get() {
                    theme.primary_text.get()
                } else {
                    theme.surface_text.get()
                }
            });
        }

        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().fill(Some(&item));
        {
            let (width, profile, close_button) =
                (ring.width.clone(), profile.clone(), close_button.clone());
            ring.radius
                .bind(move || corner_radius(&profile, close_button.get(), width.get()));
        }
        ring.color.set(Color::TRANSPARENT);
        {
            let profile = profile.clone();
            ring.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            ring.border_color.bind(move || theme.secondary.get());
        }
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let glyph = Icon::new(shell);
        item.add_child(&glyph.item);
        glyph.item.anchors().center_in(Some(&item));
        {
            let icon = icon.clone();
            glyph.name.bind(move || icon.get());
        }
        {
            let (profile, close_button) = (profile.clone(), close_button.clone());
            glyph.size.bind(move || {
                profile.dp(if close_button.get() {
                    CLOSE_ICON_DP
                } else {
                    24.0
                })
            });
        }
        {
            let (theme, filled) = (theme.clone(), filled_button.clone());
            glyph.color.bind(move || {
                if filled.get() {
                    theme.primary_text.get()
                } else {
                    theme.surface_text.get()
                }
            });
        }

        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        {
            let clicked = clicked.clone();
            tap.tapped.connect(move |_| clicked.emit(())).detach();
        }
        {
            let (pressed, hovered) = (tap.pressed.clone(), hover.hovered.clone());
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

        Rc::new(RoundIconButton {
            item,
            profile,
            icon,
            label,
            filled_button,
            close_button,
            clicked,
            tap,
            hover,
            state_layer,
            ring,
            glyph,
        })
    }
}

/// The corner radius of the button, `width` px wide: a close button (X) stays a circle, every other button follows
/// HyperWM's rounding as a pill does (`ScreenProfile::pill`: a circle while the rounding is unknown).
fn corner_radius(profile: &ScreenProfile, close_button: bool, width: f32) -> f32 {
    if close_button {
        width / 2.0
    } else {
        profile.pill(f64::from(width)) as f32
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn setup(input: &str) -> (Shell, Rc<ScreenProfile>) {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        (shell, profile)
    }

    #[test]
    fn size_follows_touch_first() {
        let (shell, profile) = setup(r#"{"touch": true, "tabletMode": true}"#);
        let button = RoundIconButton::new(&shell, profile.clone());
        assert!(profile.touch_first.get());
        assert_eq!(button.item.width.get() as f64, profile.dp(48.0));
        assert_eq!(button.item.height.get(), button.item.width.get());

        let (shell, profile) = setup(r#"{"pointer": true}"#);
        let button = RoundIconButton::new(&shell, profile.clone());
        assert!(!profile.touch_first.get());
        assert_eq!(button.item.width.get() as f64, profile.dp(40.0));
    }

    #[test]
    fn a_button_follows_the_rounding_and_a_close_button_stays_a_circle() {
        let (shell, profile) = setup(r#"{"pointer": true}"#);
        let window = HeadlessWindow::new(Size::new(200.0, 200.0));
        let button = RoundIconButton::new(&shell, profile);
        window.content_item().add_child(&button.item);
        for rounding in [0.0, 8.0, 24.0] {
            shell.window_decoration.rounding.set(rounding);
            button.close_button.set(false);
            let width = button.item.width.get();
            let expected = rounding.min(f64::from(width) / 2.0) as f32;
            assert_eq!(button.state_layer.radius.get(), expected);
            assert_eq!(button.ring.radius.get(), expected);
            button.close_button.set(true);
            let width = button.item.width.get();
            assert_eq!(button.state_layer.radius.get(), width / 2.0);
            assert_eq!(button.ring.radius.get(), width / 2.0);
        }
    }

    #[test]
    fn a_close_button_is_the_shells_close_size_whatever_the_devices() {
        for input in [
            r#"{"pointer": true}"#,
            r#"{"touch": true, "tabletMode": true}"#,
        ] {
            let (shell, profile) = setup(input);
            let button = RoundIconButton::new(&shell, profile.clone());
            button.icon.set("close".into());
            button.close_button.set(true);
            assert_eq!(
                f64::from(button.item.width.get()),
                profile.dp(CLOSE_BUTTON_DP)
            );
            assert_eq!(button.item.height.get(), button.item.width.get());
            assert_eq!(button.glyph.size.get(), profile.dp(CLOSE_ICON_DP));
            button.close_button.set(false);
            assert_eq!(button.glyph.size.get(), profile.dp(24.0));
        }
    }

    #[test]
    fn keys_and_taps_click() {
        let (shell, profile) = setup(r#"{"pointer": true}"#);
        let window = HeadlessWindow::new(Size::new(200.0, 200.0));
        let button = RoundIconButton::new(&shell, profile);
        window.content_item().add_child(&button.item);
        button.label.set("Back".into());
        assert_eq!(button.item.accessible().role.get(), Role::Button);
        assert_eq!(button.item.accessible().name.get(), "Back");
        let clicks = Rc::new(std::cell::Cell::new(0));
        {
            let clicks = clicks.clone();
            button
                .clicked
                .connect(move |_| clicks.set(clicks.get() + 1))
                .detach();
        }
        window.frame(ms(1000));
        button.item.force_active_focus();
        window.frame(ms(1016));
        assert!(button.ring.visible.get());
        window.press_key(Keysym::SPACE, 0, Some(" "), ms(1020));
        window.press_key(Keysym::RETURN, 0, None, ms(1030));
        assert_eq!(clicks.get(), 2);
        let at = Point::new(10.0, 10.0);
        window.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1100));
        assert_eq!(button.state_layer.opacity.get(), 0.12);
        window.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1150));
        assert_eq!(clicks.get(), 3);
        assert_eq!(button.state_layer.opacity.get(), 0.0);
        // Filled: the primary colour, the glyph in primaryText.
        button.filled_button.set(true);
        assert_eq!(button.glyph.color.get(), shell.theme.primary_text.get());
    }
}
