// Ported from hyper-shell (Apache-2.0):
//   Modules/PowerMenu/PowerMenuButton.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `font.weight: armed ? Font.Medium : Font.Normal` draws both at wght 400, as the QML runtime shows Google Sans
// Flex's `Font.Medium` (widgets/icon.rs, `MEDIUM`).
//
// Owner: p2-osd-power-tray-dialogs.

use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::text::{Elide, Wrap};
use hypertk::{
    Anim, HAlign, HoverHandler, Item, Memo, Prop, Rectangle, Signal, TapHandler, Text, VAlign,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::icon::{self, Icon};

/// A round button of the power menu with its label (the armed label after a first tap).
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct PowerMenuButton {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `icon`.
    pub icon: Prop<String>,
    /// `label`.
    pub label: Prop<String>,
    /// `armedLabel`.
    pub armed_label: Prop<String>,
    /// `armed`.
    pub armed: Prop<bool>,
    /// `focused`.
    pub focused: Prop<bool>,
    /// `buttonDp`.
    pub button_dp: Prop<f64>,
    /// `paddingDp`.
    pub padding_dp: Prop<f64>,
    /// `buttonSize`.
    pub button_size: Memo<f64>,
    /// `labelHeight`.
    pub label_height: Memo<f64>,
    /// `hovered`.
    pub hovered: Memo<bool>,
    /// `activated`.
    pub activated: Signal<()>,
    /// `hoverEntered`.
    pub hover_entered: Signal<()>,
    parts: ButtonParts,
}

#[allow(
    dead_code,
    reason = "the children and handlers live as long as the button"
)]
struct ButtonParts {
    circle: Rectangle,
    glyph: Rc<Icon>,
    state_layer: Rectangle,
    ring: Rectangle,
    text: Text,
    hover: HoverHandler,
    tap: TapHandler,
}

impl PowerMenuButton {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<PowerMenuButton> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let icon = Prop::new(String::new());
        let label = Prop::new(String::new());
        let armed_label = Prop::new(String::new());
        let armed = Prop::new(false);
        let focused = Prop::new(false);
        let button_dp = Prop::new(96.0);
        let padding_dp = Prop::new(38.0);
        let activated: Signal<()> = Signal::new();
        let hover_entered: Signal<()> = Signal::new();
        let button_size = {
            let (profile, button_dp) = (profile.clone(), button_dp.clone());
            Memo::new(move || profile.dp(button_dp.get()))
        };
        let label_height = {
            let profile = profile.clone();
            Memo::new(move || 2.0 * (profile.dp(14.0) * 1.25).ceil())
        };
        {
            let (profile, button_size) = (profile.clone(), button_size.clone());
            item.implicit_width
                .bind(move || button_size.get().max(profile.dp(120.0)) as f32);
        }
        {
            let (profile, button_size, label_height) =
                (profile.clone(), button_size.clone(), label_height.clone());
            item.implicit_height
                .bind(move || (button_size.get() + profile.dp(8.0) + label_height.get()) as f32);
        }
        {
            let accessible = item.accessible();
            accessible.role.set(Role::Button);
            let (armed, label, armed_label) = (armed.clone(), label.clone(), armed_label.clone());
            accessible.name.bind(move || {
                if armed.get() {
                    armed_label.get()
                } else {
                    label.get()
                }
            });
        }

        let circle = Rectangle::new();
        item.add_child(&circle);
        {
            let (width, button_size) = (item.width.clone(), button_size.clone());
            circle
                .x
                .bind(move || (f64::from(width.get()) - button_size.get()) as f32 / 2.0);
        }
        {
            let button_size = button_size.clone();
            circle.width.bind(move || button_size.get() as f32);
        }
        {
            let button_size = button_size.clone();
            circle.height.bind(move || button_size.get() as f32);
        }
        {
            let width = circle.width.clone();
            circle.radius.bind(move || width.get() / 2.0);
        }
        {
            let (theme, armed) = (theme.clone(), armed.clone());
            circle.color.bind(move || {
                if armed.get() {
                    theme.error.get()
                } else {
                    theme.surface_container_highest.get()
                }
            });
        }
        let _ = circle.color.behavior(Anim::duration_ms(120));

        let glyph = Icon::new(shell);
        circle.add_child(&glyph.item);
        glyph.item.anchors().center_in(Some(&circle));
        {
            let icon = icon.clone();
            glyph.name.bind(move || icon.get());
        }
        {
            let (profile, button_dp, padding_dp) =
                (profile.clone(), button_dp.clone(), padding_dp.clone());
            glyph.size.bind(move || {
                profile
                    .dp(24.0)
                    .max(profile.dp(button_dp.get() - 2.0 * padding_dp.get()))
            });
        }
        {
            let (theme, armed) = (theme.clone(), armed.clone());
            glyph.color.bind(move || {
                if armed.get() {
                    theme.error_text.get()
                } else {
                    theme.surface_text.get()
                }
            });
        }

        // Material's state layers: 8 % hovered, 12 % pressed.
        let state_layer = Rectangle::new();
        circle.add_child(&state_layer);
        state_layer.anchors().fill(Some(&circle));
        {
            let width = state_layer.width.clone();
            state_layer.radius.bind(move || width.get() / 2.0);
        }
        {
            let (theme, armed) = (theme.clone(), armed.clone());
            state_layer.color.bind(move || {
                if armed.get() {
                    theme.error_text.get()
                } else {
                    theme.surface_text.get()
                }
            });
        }

        // The keyboard's focus ring.
        let ring = Rectangle::new();
        circle.add_child(&ring);
        ring.anchors().fill(Some(&circle));
        {
            let profile = profile.clone();
            ring.anchors().margins.bind(move || -profile.dp(4.0) as f32);
        }
        {
            let width = ring.width.clone();
            ring.radius.bind(move || width.get() / 2.0);
        }
        ring.color.set(Color::TRANSPARENT);
        {
            let profile = profile.clone();
            ring.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            ring.border_color.bind(move || theme.primary.get());
        }
        {
            let focused = focused.clone();
            ring.visible.bind(move || focused.get());
        }

        let text = icon::text(shell);
        item.add_child(&text);
        {
            let (button_size, profile) = (button_size.clone(), profile.clone());
            text.y
                .bind(move || (button_size.get() + profile.dp(8.0)) as f32);
        }
        {
            let width = item.width.clone();
            text.width.bind(move || width.get());
        }
        {
            let label_height = label_height.clone();
            text.height.bind(move || label_height.get() as f32);
        }
        text.horizontal_alignment.set(HAlign::Center);
        text.vertical_alignment.set(VAlign::Top);
        text.wrap_mode.set(Wrap::Word);
        text.maximum_line_count.set(Some(2));
        text.elide.set(Elide::End);
        {
            let (armed, label, armed_label) = (armed.clone(), label.clone(), armed_label.clone());
            text.text.bind(move || {
                if armed.get() {
                    armed_label.get()
                } else {
                    label.get()
                }
            });
        }
        {
            let (theme, armed) = (theme.clone(), armed.clone());
            text.color.bind(move || {
                if armed.get() {
                    theme.error.get()
                } else {
                    theme.surface_text.get()
                }
            });
        }
        {
            let profile = profile.clone();
            text.font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        text.font_weight.set(icon::MEDIUM);

        let hover = HoverHandler::new(&item);
        {
            let hover_entered = hover_entered.clone();
            hover
                .hovered
                .on_change(move |&hovered| {
                    if hovered {
                        hover_entered.emit(());
                    }
                })
                .detach();
        }
        let tap = TapHandler::new(&item);
        {
            let activated = activated.clone();
            tap.tapped.connect(move |_| activated.emit(())).detach();
        }
        let hovered = {
            let hovered = hover.hovered.clone();
            Memo::new(move || hovered.get())
        };
        {
            let (pressed, hovered) = (tap.pressed.clone(), hovered.clone());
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

        Rc::new(PowerMenuButton {
            item,
            profile,
            icon,
            label,
            armed_label,
            armed,
            focused,
            button_dp,
            padding_dp,
            button_size,
            label_height,
            hovered,
            activated,
            hover_entered,
            parts: ButtonParts {
                circle,
                glyph,
                state_layer,
                ring,
                text,
                hover,
                tap,
            },
        })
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

    #[test]
    fn sizes_texts_and_taps() {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(400.0, 400.0));
        let button = PowerMenuButton::new(&shell, profile.clone());
        window.content_item().add_child(&button.item);
        button.icon.set("power_settings_new".into());
        button.label.set("Power off".into());
        button.armed_label.set("Tap again to power off".into());
        window.frame(ms(1000));
        let dp = |value: f64| profile.dp(value);
        // implicitWidth max(buttonSize, dp(120)), implicitHeight buttonSize + dp(8) + labelHeight.
        let label_height = 2.0 * (dp(14.0) * 1.25).ceil();
        assert_eq!(button.label_height.get(), label_height);
        assert_eq!(button.item.width.get(), dp(96.0).max(dp(120.0)) as f32);
        assert_eq!(
            button.item.height.get(),
            (dp(96.0) + dp(8.0) + label_height) as f32
        );
        // The icon: max(dp(24), dp(96 - 2 × 38)) = dp(24) at the default sizes; dp(64 - 2 × 20) on a small one.
        assert_eq!(button.parts.glyph.size.get(), dp(24.0).max(dp(20.0)));
        button.button_dp.set(64.0);
        button.padding_dp.set(20.0);
        assert_eq!(button.parts.glyph.size.get(), dp(24.0));
        button.button_dp.set(96.0);
        button.padding_dp.set(38.0);
        assert_eq!(button.parts.text.text.get(), "Power off");
        assert_eq!(button.item.accessible().name.get(), "Power off");
        button.armed.set(true);
        assert_eq!(button.parts.text.text.get(), "Tap again to power off");
        assert_eq!(button.parts.text.color.get(), shell.theme.error.get());
        assert_eq!(button.parts.glyph.color.get(), shell.theme.error_text.get());
        assert_eq!(
            button.item.accessible().name.get(),
            "Tap again to power off"
        );
        assert!(!button.parts.ring.visible.get());
        button.focused.set(true);
        assert!(button.parts.ring.visible.get());
        let activations = Rc::new(std::cell::Cell::new(0));
        {
            let activations = activations.clone();
            button
                .activated
                .connect(move |_| activations.set(activations.get() + 1))
                .detach();
        }
        let at = Point::new(button.item.width.get() / 2.0, 40.0);
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(1100));
        assert_eq!(button.parts.state_layer.opacity.get(), 0.12);
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(1150));
        assert_eq!(activations.get(), 1);
    }
}
