// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/KeyPreview.qml
// See LICENSES/Apache-2.0.txt.
// The preview follows LatinIME (AOSP android17-qpr2-release), Apache-2.0, as the QML file describes it.
//
// The key preview: the bubble above a pressed key showing its letter (LatinIME KeyPreviewChoreographer and
// KeyPreviewView with the holo dimensions: config_key_preview_height_holo 80 dp, its bottom
// config_key_preview_offset_holo 8 dp below the key's top edge, 16 dp wider than the key, the text 82 % of the key's
// height, config_key_preview_text_ratio). It shows config_key_preview_show_up_duration (17 ms) after the press and goes
// config_key_preview_dismiss_duration (53 ms) after config_key_preview_linger_timeout (the panel times that).
//
// PORT: the two Behaviors' `duration: root.shown ? 17 : 53` are set on the Behaviors right before `opacity` and
// `scale` follow `shown` (the motion that starts is the one the QML's new duration gives). `layer.effect:
// MultiEffect` is a `MultiEffect` holding the bubble.
//
// Owner: p4-keyboard-phone (docs/SHELL-P4.md).

use std::rc::Rc;

use hyper_shell_logic::keyboard::key_geometry::Key;
use hyper_shell_logic::keyboard::pointer::{KEY_PREVIEW_DISMISS_MS, KEY_PREVIEW_SHOW_MS};
use hypertk::{Anim, Behavior, Item, Memo, MultiEffect, Prop, Rectangle, Text, TransformOrigin};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::widgets::icon;

macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// `previewHeight` and `previewOffset` in dp.
pub const PREVIEW_HEIGHT_DP: f64 = 80.0;
pub const PREVIEW_OFFSET_DP: f64 = 8.0;
/// How much wider than the key the bubble is, in dp.
pub const PREVIEW_EXTRA_WIDTH_DP: f64 = 16.0;
/// The letter's size, a share of the key's height (`config_key_preview_text_ratio`).
pub const PREVIEW_TEXT_RATIO: f64 = 0.82;

/// The Behaviors' motion: `shown ? 17 : 53` ms.
fn motion(shown: bool) -> Anim {
    Anim::duration_ms(if shown {
        KEY_PREVIEW_SHOW_MS as u64
    } else {
        KEY_PREVIEW_DISMISS_MS as u64
    })
}

/// The key preview (`KeyPreview.qml`).
#[allow(
    dead_code,
    reason = "members of KeyPreview.qml's interface and its parts, read by the tests"
)]
pub struct KeyPreview {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `keyData`: the pressed key, kept for the dismiss animation.
    pub key: Prop<Option<Key>>,
    /// `shown`.
    pub shown: Prop<bool>,
    /// `boundsWidth`: where the bubble may stand, [0, boundsWidth).
    pub bounds_width: Prop<f64>,
    /// `previewHeight`.
    pub preview_height: Memo<f64>,
    /// `previewOffset`.
    pub preview_offset: Memo<f64>,
    opacity_behavior: Behavior,
    scale_behavior: Behavior,
    bubble: Rectangle,
    effect: MultiEffect,
    letter: Text,
}

impl KeyPreview {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, parent: &Item) -> Rc<KeyPreview> {
        let theme = shell.theme.clone();
        let item = Item::new();
        parent.add_child(&item);
        let key: Prop<Option<Key>> = Prop::new(None);
        let shown = Prop::new(false);
        let bounds_width = Prop::new(0.0);
        let preview_height = cloned!(profile => Memo::new(move || profile.dp(PREVIEW_HEIGHT_DP)));
        let preview_offset = cloned!(profile => Memo::new(move || profile.dp(PREVIEW_OFFSET_DP)));

        // `opacity: shown ? 1 : 0`, `scale: shown ? 1 : 0.94`, each with its Behavior.
        item.opacity.set(0.0);
        item.scale.set(0.94);
        let opacity_behavior = item.opacity.behavior(motion(false));
        let scale_behavior = item.scale.behavior(motion(false));
        {
            let (opacity, scale) = (item.opacity.clone(), item.scale.clone());
            let (opacity_motion, scale_motion) = (opacity_behavior.clone(), scale_behavior.clone());
            shown
                .on_change(move |&shown| {
                    opacity_motion.set_anim(motion(shown));
                    scale_motion.set_anim(motion(shown));
                    opacity.set(if shown { 1.0 } else { 0.0 });
                    scale.set(if shown { 1.0 } else { 0.94 });
                })
                .detach();
        }
        {
            let (opacity, key) = (item.opacity.clone(), key.clone());
            item.visible
                .bind(move || opacity.get() > 0.0 && key.with(Option::is_some));
        }
        cloned!(key, profile => item.width.bind(move || {
            key.with(|key| key.as_ref().map_or(0.0, |key| key.visual_width + profile.dp(PREVIEW_EXTRA_WIDTH_DP)))
                as f32
        }));
        cloned!(preview_height => item.height.bind(move || preview_height.get() as f32));
        {
            let (key, bounds_width, width) =
                (key.clone(), bounds_width.clone(), item.width.clone());
            item.x.bind(move || {
                key.with(|key| {
                    key.as_ref().map_or(0.0, |key| {
                        let width = f64::from(width.get());
                        0.0_f64.max(
                            (bounds_width.get() - width)
                                .min(key.visual_x + key.visual_width / 2.0 - width / 2.0),
                        )
                    })
                }) as f32
            });
        }
        cloned!(key, preview_height, preview_offset => item.y.bind(move || {
            key.with(|key| {
                key.as_ref().map_or(0.0, |key| key.visual_y - preview_height.get() + preview_offset.get())
            }) as f32
        }));
        item.transform_origin.set(TransformOrigin::Bottom);

        let effect = MultiEffect::new();
        item.add_child(&effect);
        effect.anchors().fill(Some(&item));
        effect.shadow_enabled.set(true);
        cloned!(theme => effect.shadow_color.bind(move || Theme::with_alpha(theme.shadow.get(), 0.3)));
        effect.shadow_blur.set(0.6);
        cloned!(profile => effect.shadow_vertical_offset.bind(move || profile.dp(2.0) as f32));
        let bubble = Rectangle::new();
        effect.add_child(&bubble);
        bubble.anchors().fill(Some(&effect));
        cloned!(profile => bubble.radius.bind(move || profile.surface_radius(12.0) as f32));
        cloned!(theme => bubble.color.bind(move || theme.surface_container_highest.get()));

        let letter = icon::text(shell);
        item.add_child(&letter);
        letter
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        // The letter stands in the bubble's part above the key.
        {
            let (height, offset, key, letter_height) = (
                item.height.clone(),
                preview_offset.clone(),
                key.clone(),
                letter.height.clone(),
            );
            letter.y.bind(move || {
                let key_height = key.with(|key| key.as_ref().map_or(0.0, |key| key.visual_height));
                ((f64::from(height.get())
                    - offset.get()
                    - key_height * 0.15
                    - f64::from(letter_height.get()))
                    / 2.0) as f32
            });
        }
        cloned!(key => letter.text.bind(move || key.with(|key| key.as_ref().map(|key| key.spec.label.clone()).unwrap_or_default())));
        cloned!(theme => letter.color.bind(move || theme.surface_text.get()));
        cloned!(key => letter.font_size.bind(move || {
            let key_height = key.with(|key| key.as_ref().map_or(0.0, |key| key.visual_height));
            icon::pixel_size((key_height * PREVIEW_TEXT_RATIO).max(1.0))
        }));

        Rc::new(KeyPreview {
            item,
            profile,
            key,
            shown,
            bounds_width,
            preview_height,
            preview_offset,
            opacity_behavior,
            scale_behavior,
            bubble,
            effect,
            letter,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::keyboard::content_type::Mode;
    use hyper_shell_logic::keyboard::key_geometry::{self, Paddings};
    use hyper_shell_logic::keyboard::layouts::{self, ElementOptions};
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn key_of(id: &str) -> Key {
        let data = layouts::element("alphabet", Mode::Text, &ElementOptions::default());
        let keyboard = key_geometry::layout(&data, 720.0, 300.0, &Paddings::default());
        key_geometry::key_by_id(&keyboard, id)
            .expect("the key")
            .clone()
    }

    fn fixture() -> (Shell, HeadlessWindow, Rc<KeyPreview>) {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 720.0, 1280.0, 1.0));
        let window = HeadlessWindow::new(Size::new(720.0, 1280.0));
        let preview = KeyPreview::new(&shell, profile, &window.content_item());
        preview.bounds_width.set(720.0);
        (shell, window, preview)
    }

    #[test]
    fn the_bubble_stands_over_its_key_within_the_bounds() {
        let (_shell, _window, preview) = fixture();
        let dp = |value: f64| preview.profile.dp(value);
        assert!(!preview.item.visible.get(), "no key: hidden");
        assert_eq!(preview.item.width.get(), 0.0);
        assert_eq!(preview.preview_height.get(), dp(80.0));
        assert_eq!(preview.preview_offset.get(), dp(8.0));

        let g = key_of("g");
        preview.key.set(Some(g.clone()));
        let width = g.visual_width + dp(16.0);
        assert_eq!(preview.item.width.get(), width as f32);
        assert_eq!(preview.item.height.get(), dp(80.0) as f32);
        assert_eq!(
            preview.item.x.get(),
            (g.visual_x + g.visual_width / 2.0 - width / 2.0) as f32
        );
        assert_eq!(
            preview.item.y.get(),
            (g.visual_y - dp(80.0) + dp(8.0)) as f32
        );
        assert_eq!(
            preview.letter.font_size.get(),
            icon::pixel_size(g.visual_height * 0.82)
        );
        assert_eq!(preview.letter.text.get(), "g");
        assert_eq!(preview.item.transform_origin.get(), TransformOrigin::Bottom);

        // q at the left edge and p at the right edge stay inside [0, boundsWidth).
        preview.key.set(Some(key_of("q")));
        assert_eq!(preview.item.x.get(), 0.0);
        let p = key_of("p");
        preview.key.set(Some(p.clone()));
        let width = p.visual_width + dp(16.0);
        assert_eq!(preview.item.x.get(), (720.0 - width) as f32);
    }

    #[test]
    fn it_shows_in_17_ms_and_goes_in_53_ms() {
        let (_shell, window, preview) = fixture();
        preview.key.set(Some(key_of("g")));
        assert!(!preview.item.visible.get(), "opacity 0 while not shown");
        preview.shown.set(true);
        assert_eq!(
            preview.opacity_behavior.anim().tween_duration(),
            Some(Duration::from_millis(17))
        );
        assert_eq!(
            preview.scale_behavior.anim().tween_duration(),
            Some(Duration::from_millis(17))
        );
        assert_eq!(preview.item.opacity.target_value(), 1.0);
        assert_eq!(preview.item.scale.target_value(), 1.0);
        window.frames(
            Duration::from_millis(1000),
            Duration::from_millis(1100),
            Duration::from_millis(16),
        );
        assert_eq!(preview.item.opacity.get(), 1.0);
        assert!(preview.item.visible.get());

        preview.shown.set(false);
        assert_eq!(
            preview.opacity_behavior.anim().tween_duration(),
            Some(Duration::from_millis(53))
        );
        assert_eq!(preview.item.opacity.target_value(), 0.0);
        assert_eq!(preview.item.scale.target_value(), 0.94);
        assert!(preview.item.visible.get(), "fading out");
        window.frames(
            Duration::from_millis(1200),
            Duration::from_millis(1400),
            Duration::from_millis(16),
        );
        assert_eq!(preview.item.opacity.get(), 0.0);
        assert!(!preview.item.visible.get());
        assert!(
            preview.key.get().is_some(),
            "the key stays for the dismiss animation"
        );
    }
}
