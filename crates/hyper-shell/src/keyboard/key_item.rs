// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/KeyItem.qml
// See LICENSES/Apache-2.0.txt.
// The key's look follows LatinIME (AOSP android17-qpr2-release), Apache-2.0, as the QML file describes it.
//
// One key, drawn as LatinIME's LXX theme draws it in Material colours (KeyboardView.onDrawKeyTopVisuals with
// keyboard_view_lxx styles): its background by backgroundType, the label or the icon, the hint letter at the top end,
// the popup hint at the bottom end. Sizes follow the key's height as LatinIME's KeyDrawParams do: letters 55 %
// (config_key_letter_ratio_lxx), labels 34 % (config_key_label_ratio_lxx), hints 25 %
// (config_key_hint_letter_ratio_lxx), the number pages' large letters 65 % (config_key_large_letter_ratio_holo: the
// LXX ratio, 90 %, counts on the padding of LXX's key drawables, which these keys do not have). The desktop keyboard's
// modifiers add a third sticky state, locked ("stickyLocked", filled with the primary colour), to the latched one
// ("stickyOn"), as Onboard shows its latched and locked keys apart.
//
// PORT: `fontSizeMode: Text.HorizontalFit` with `minimumPixelSize` is the label's size shrunk to the width
// (`fitted_size`), as Qt's horizontal fit does: the largest whole pixel size from `minimumPixelSize` to `pixelSize`
// at which the label fits; the label's width at `pixelSize` is measured by a hidden text of the same font (`FittedText`,
// shared with the panel of more keys), and a text's width grows in proportion to its size. The Repeater's delegate
// is reused for another key by setting `key` (the panel keeps one item per place in its list of keys).
//
// Owner: p4-keyboard-phone (docs/SHELL-P4.md).

use std::rc::Rc;

use hyper_shell_logic::keyboard::key_geometry::Key;
use hyper_shell_logic::keyboard::layouts::Style;
use hypertk::core::geom::Color;
use hypertk::text::Weight;
use hypertk::{HAlign, Item, Memo, Prop, Rectangle, Text, VAlign};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::widgets::icon::{self, Icon};

macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The letter ratio (`config_key_letter_ratio_lxx`).
pub const LETTER_RATIO: f64 = 0.55;
/// The label ratio (`config_key_label_ratio_lxx`).
pub const LABEL_RATIO: f64 = 0.34;
/// The hint letter ratio (`config_key_hint_letter_ratio_lxx`).
pub const HINT_RATIO: f64 = 0.25;
/// The number pages' large letters (`config_key_large_letter_ratio_holo`).
pub const LARGE_RATIO: f64 = 0.65;
/// `minimumPixelSize`: a fifth of the key's height.
pub const MINIMUM_RATIO: f64 = 0.2;

/// The label's size before fitting: `max(1, keyHeight * (large ? 0.65 : letterLike ? 0.55 : 0.34))`.
pub fn label_size(key_height: f64, large: bool, letter_like: bool) -> f64 {
    let ratio = if large {
        LARGE_RATIO
    } else if letter_like {
        LETTER_RATIO
    } else {
        LABEL_RATIO
    };
    (key_height * ratio).max(1.0)
}

/// Qt's `Text.HorizontalFit`: the largest whole pixel size from `minimum` to `size` (both QML `int`s) at which a text
/// `natural` pixels wide at `size` fits into `available`; `size` when it fits or was not measured.
pub fn fitted_size(size: f32, minimum: f32, natural: f32, available: f32) -> f32 {
    if natural <= available || natural <= 0.0 {
        return size;
    }
    let fitting = (size * available.max(0.0) / natural).floor();
    fitting.clamp(minimum.min(size), size)
}

/// A `Text` with `fontSizeMode: Text.HorizontalFit` (see the PORT note): `size` is `font.pixelSize`, `minimum`
/// `minimumPixelSize`, both in pixels as the QML computes them; the text's width is the width it fits into.
#[allow(
    dead_code,
    reason = "the measuring text is read by the tests; the label holds it"
)]
pub(crate) struct FittedText {
    pub text: Text,
    pub size: Prop<f64>,
    pub minimum: Prop<f64>,
    /// The hidden text measuring the label at `size`.
    metrics: Text,
}

impl FittedText {
    /// A fitted text on `parent` (the measuring text beside it, hidden).
    pub(crate) fn new(shell: &Shell, parent: &Item) -> FittedText {
        let text = icon::text(shell);
        parent.add_child(&text);
        let metrics = icon::text(shell);
        parent.add_child(&metrics);
        metrics.visible.set(false);
        let size = Prop::new(1.0);
        let minimum = Prop::new(1.0);
        cloned!(text => metrics.text.bind(move || text.text.get()));
        cloned!(text => metrics.font_weight.bind(move || text.font_weight.get()));
        cloned!(size => metrics.font_size.bind(move || icon::pixel_size(size.get())));
        {
            let (size, minimum, natural, width) = (
                size.clone(),
                minimum.clone(),
                metrics.implicit_width.clone(),
                text.width.clone(),
            );
            text.font_size.bind(move || {
                fitted_size(
                    icon::pixel_size(size.get()),
                    icon::pixel_size(minimum.get()),
                    natural.get(),
                    width.get(),
                )
            });
        }
        FittedText {
            text,
            size,
            minimum,
            metrics,
        }
    }
}

/// The background's colour of a style: the primary colour for action keys and locked modifiers, the primary
/// container for latched ones, `surfaceContainerHigh` for functional keys, `surfaceContainerHighest` for the rest.
fn background_color(theme: &Theme, style: Style) -> Color {
    if is_action(style) {
        theme.primary.get()
    } else if style == Style::StickyOn {
        theme.primary_container.get()
    } else if is_functional(style) {
        theme.surface_container_high.get()
    } else {
        theme.surface_container_highest.get()
    }
}

fn is_functional(style: Style) -> bool {
    matches!(
        style,
        Style::Functional | Style::StickyOff | Style::StickyOn | Style::StickyLocked
    )
}

fn is_action(style: Style) -> bool {
    matches!(style, Style::Action | Style::StickyLocked)
}

/// One key (`KeyItem.qml`), placed at the key's visual rect.
#[allow(
    dead_code,
    reason = "members of KeyItem.qml's interface and its parts, read by the tests"
)]
pub struct KeyItem {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `keyData`.
    pub key: Prop<Key>,
    /// `pressed`.
    pub pressed: Prop<bool>,
    /// `functional`: style functional, stickyOff, stickyOn or stickyLocked.
    pub functional: Memo<bool>,
    /// `action`: style action or stickyLocked (filled with the primary colour).
    pub action: Memo<bool>,
    /// `sticky`: style stickyOn.
    pub sticky: Memo<bool>,
    /// `textLabel`.
    pub text_label: Memo<bool>,
    /// `letterLike`.
    pub letter_like: Memo<bool>,
    background: Rectangle,
    pressed_layer: Rectangle,
    label: FittedText,
    glyph: Rc<Icon>,
    hint: Text,
    popup_hint: Text,
}

impl KeyItem {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, key: Key, parent: &Item) -> Rc<KeyItem> {
        let theme = shell.theme.clone();
        let item = Item::new();
        parent.add_child(&item);
        let key = Prop::new(key);
        let pressed = Prop::new(false);
        let style = cloned!(key => Memo::new(move || key.with(|key| key.spec.style)));
        let functional = cloned!(style => Memo::new(move || is_functional(style.get())));
        let action = cloned!(style => Memo::new(move || is_action(style.get())));
        let sticky = cloned!(style => Memo::new(move || style.get() == Style::StickyOn));
        let text_label = cloned!(key => Memo::new(move || {
            key.with(|key| !key.spec.label.is_empty() && key.spec.icon.as_deref().is_none_or(str::is_empty))
        }));
        let letter_like = cloned!(key, text_label => Memo::new(move || {
            text_label.get() && key.with(|key| key.spec.label.chars().count() == 1)
        }));
        let key_height = cloned!(key => Memo::new(move || key.with(|key| key.visual_height)));

        cloned!(key => item.x.bind(move || key.with(|key| key.visual_x) as f32));
        cloned!(key => item.y.bind(move || key.with(|key| key.visual_y) as f32));
        cloned!(key => item.width.bind(move || key.with(|key| key.visual_width) as f32));
        cloned!(key => item.height.bind(move || key.with(|key| key.visual_height) as f32));

        let background = Rectangle::new();
        item.add_child(&background);
        background.anchors().fill(Some(&item));
        cloned!(profile => background.radius.bind(move || profile.surface_radius(6.0) as f32));
        cloned!(theme, style => background.color.bind(move || background_color(&theme, style.get())));

        // The pressed state: LatinIME's pressed key drawable, here a 12 % wash of the label's colour.
        let pressed_layer = Rectangle::new();
        item.add_child(&pressed_layer);
        pressed_layer.anchors().fill(Some(&item));
        cloned!(profile => pressed_layer.radius.bind(move || profile.surface_radius(6.0) as f32));
        cloned!(pressed => pressed_layer.visible.bind(move || pressed.get()));
        cloned!(theme, action => pressed_layer.color.bind(move || {
            Theme::with_alpha(if action.get() { theme.primary_text.get() } else { theme.primary.get() }, 0.12)
        }));

        let label = FittedText::new(shell, &item);
        label.text.anchors().center_in(Some(&item));
        cloned!(text_label => label.text.visible.bind(move || text_label.get()));
        cloned!(key => label.text.text.bind(move || key.with(|key| key.spec.label.clone())));
        cloned!(theme, action, sticky, functional => label.text.color.bind(move || {
            if action.get() {
                theme.primary_text.get()
            } else if sticky.get() {
                theme.primary_container_text.get()
            } else if functional.get() {
                theme.surface_variant_text.get()
            } else {
                theme.surface_text.get()
            }
        }));
        cloned!(key, key_height, letter_like => label.size.bind(move || {
            label_size(key_height.get(), key.with(|key| key.spec.large), letter_like.get())
        }));
        cloned!(key_height => label.minimum.bind(move || (key_height.get() * MINIMUM_RATIO).max(1.0)));
        cloned!(letter_like => label.text.font_weight.bind(move || {
            if letter_like.get() { Weight::NORMAL } else { icon::MEDIUM }
        }));
        cloned!(profile => {
            let width = item.width.clone();
            label.text.width.bind(move || (f64::from(width.get()) - profile.dp(4.0)).max(0.0) as f32);
        });
        label.text.horizontal_alignment.set(HAlign::Center);
        label.text.vertical_alignment.set(VAlign::Center);

        let glyph = Icon::new(shell);
        item.add_child(&glyph.item);
        glyph.item.anchors().center_in(Some(&item));
        cloned!(key => glyph.item.visible.bind(move || {
            key.with(|key| key.spec.icon.as_deref().is_some_and(|icon| !icon.is_empty()))
        }));
        cloned!(key => glyph.name.bind(move || key.with(|key| key.spec.icon.clone().unwrap_or_default())));
        cloned!(key, sticky => glyph.filled.bind(move || key.with(|key| key.spec.icon_filled) || sticky.get()));
        {
            let (key_height, width) = (key_height.clone(), item.width.clone());
            glyph.size.bind(move || {
                (key_height.get() * 0.5)
                    .min(f64::from(width.get()) * 0.6)
                    .max(1.0)
            });
        }
        cloned!(theme, action, sticky, functional => glyph.color.bind(move || {
            if action.get() {
                theme.primary_text.get()
            } else if sticky.get() {
                theme.primary.get()
            } else if functional.get() {
                theme.surface_variant_text.get()
            } else {
                theme.surface_text.get()
            }
        }));

        // The hint label: a digit on the first letter row, the letters on a phone key (keyHintLabel).
        let hint = icon::text(shell);
        item.add_child(&hint);
        cloned!(key => hint.visible.bind(move || key.with(|key| !key.spec.hint.is_empty())));
        cloned!(key => hint.text.bind(move || key.with(|key| key.spec.hint.clone())));
        hint.anchors().right(Some(item.right()));
        hint.anchors().top(Some(item.top()));
        cloned!(profile, key => hint.anchors().right_margin.bind(move || {
            profile.dp(if key.with(|key| key.spec.large) { 8.0 } else { 3.0 }) as f32
        }));
        cloned!(profile, key => hint.anchors().top_margin.bind(move || {
            profile.dp(if key.with(|key| key.spec.large) { 0.0 } else { 1.0 }) as f32
        }));
        {
            let (key, height, implicit) = (
                key.clone(),
                item.height.clone(),
                hint.implicit_height.clone(),
            );
            hint.height.bind(move || {
                if key.with(|key| key.spec.large) {
                    height.get()
                } else {
                    implicit.get()
                }
            });
        }
        cloned!(key => hint.vertical_alignment.bind(move || {
            if key.with(|key| key.spec.large) { VAlign::Center } else { VAlign::Top }
        }));
        cloned!(theme => hint.color.bind(move || theme.surface_variant_text.get()));
        cloned!(key_height => hint.font_size.bind(move || icon::pixel_size((key_height.get() * HINT_RATIO).max(1.0))));

        // The popup hint (hasPopupHint): a key with more keys that shows no hint label.
        let popup_hint = icon::text(shell);
        item.add_child(&popup_hint);
        cloned!(key => popup_hint.visible.bind(move || key.with(|key| key.spec.popup_hint == Some(true))));
        popup_hint.text.set("…".to_owned());
        popup_hint.anchors().right(Some(item.right()));
        popup_hint.anchors().bottom(Some(item.bottom()));
        cloned!(profile => popup_hint.anchors().right_margin.bind(move || profile.dp(4.0) as f32));
        cloned!(theme => popup_hint.color.bind(move || theme.surface_variant_text.get()));
        cloned!(key_height => popup_hint.font_size.bind(move || {
            icon::pixel_size((key_height.get() * HINT_RATIO).max(1.0))
        }));

        Rc::new(KeyItem {
            item,
            profile,
            key,
            pressed,
            functional,
            action,
            sticky,
            text_label,
            letter_like,
            background,
            pressed_layer,
            label,
            glyph,
            hint,
            popup_hint,
        })
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::keyboard::content_type::Mode;
    use hyper_shell_logic::keyboard::key_geometry::{self, Paddings};
    use hyper_shell_logic::keyboard::layouts::{self, ElementOptions};
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn key_of(element: &str, id: &str) -> Key {
        let data = layouts::element(element, Mode::Text, &ElementOptions::default());
        let keyboard = key_geometry::layout(&data, 720.0, 300.0, &Paddings::default());
        key_geometry::key_by_id(&keyboard, id)
            .unwrap_or_else(|| panic!("{element} has {id}"))
            .clone()
    }

    struct Fixture {
        shell: Shell,
        _window: HeadlessWindow,
        key: Rc<KeyItem>,
    }

    fn fixture(key: Key) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 720.0, 1280.0, 1.0));
        let window = HeadlessWindow::new(Size::new(720.0, 1280.0));
        let key = KeyItem::new(&shell, profile, key, &window.content_item());
        Fixture {
            shell,
            _window: window,
            key,
        }
    }

    fn with_style(mut key: Key, style: Style) -> Key {
        key.spec.style = style;
        key
    }

    #[test]
    fn colours_follow_the_style() {
        let base = key_of("alphabet", "q");
        let f = fixture(base.clone());
        let theme = f.shell.theme.clone();
        let label = |f: &Fixture| f.key.label.text.color.get();
        // normal and spacebar: surfaceContainerHighest, the label in surfaceText.
        for style in [Style::Normal, Style::Spacebar] {
            f.key.key.set(with_style(base.clone(), style));
            assert_eq!(
                f.key.background.color.get(),
                theme.surface_container_highest.get(),
                "{style:?}"
            );
            assert_eq!(label(&f), theme.surface_text.get(), "{style:?}");
            assert!(!f.key.functional.get() && !f.key.action.get() && !f.key.sticky.get());
        }
        // functional and stickyOff: surfaceContainerHigh, surfaceVariantText.
        for style in [Style::Functional, Style::StickyOff] {
            f.key.key.set(with_style(base.clone(), style));
            assert_eq!(
                f.key.background.color.get(),
                theme.surface_container_high.get(),
                "{style:?}"
            );
            assert_eq!(label(&f), theme.surface_variant_text.get(), "{style:?}");
            assert!(f.key.functional.get() && !f.key.action.get());
        }
        // stickyOn: primaryContainer, primaryContainerText.
        f.key.key.set(with_style(base.clone(), Style::StickyOn));
        assert_eq!(f.key.background.color.get(), theme.primary_container.get());
        assert_eq!(label(&f), theme.primary_container_text.get());
        assert!(f.key.sticky.get() && f.key.functional.get() && !f.key.action.get());
        // action and stickyLocked: primary, primaryText.
        for style in [Style::Action, Style::StickyLocked] {
            f.key.key.set(with_style(base.clone(), style));
            assert_eq!(
                f.key.background.color.get(),
                theme.primary.get(),
                "{style:?}"
            );
            assert_eq!(label(&f), theme.primary_text.get(), "{style:?}");
            assert!(f.key.action.get() && !f.key.sticky.get());
        }
        assert!(f.key.functional.get(), "stickyLocked is functional too");
    }

    #[test]
    fn the_pressed_wash_is_twelve_percent_of_the_labels_colour() {
        let base = key_of("alphabet", "q");
        let f = fixture(base.clone());
        let theme = f.shell.theme.clone();
        assert!(!f.key.pressed_layer.visible.get());
        f.key.pressed.set(true);
        assert!(f.key.pressed_layer.visible.get());
        assert_eq!(
            f.key.pressed_layer.color.get(),
            Theme::with_alpha(theme.primary.get(), 0.12)
        );
        f.key.key.set(with_style(base, Style::Action));
        assert_eq!(
            f.key.pressed_layer.color.get(),
            Theme::with_alpha(theme.primary_text.get(), 0.12)
        );
    }

    #[test]
    fn label_sizes_follow_the_keys_height() {
        assert_eq!(label_size(100.0, false, true), 100.0 * 0.55);
        assert_eq!(label_size(100.0, false, false), 100.0 * 0.34);
        assert_eq!(label_size(100.0, true, true), 100.0 * 0.65);
        assert_eq!(label_size(1.0, false, false), 1.0, "at least 1 px");

        let q = key_of("alphabet", "q");
        let height = q.visual_height;
        let f = fixture(q);
        assert!(f.key.letter_like.get() && f.key.text_label.get());
        assert_eq!(f.key.label.size.get(), height * 0.55);
        assert_eq!(f.key.label.minimum.get(), height * 0.2);
        assert_eq!(f.key.hint.font_size.get(), icon::pixel_size(height * 0.25));
        assert_eq!(f.key.hint.text.get(), "1", "q's hint is the first digit");
        assert!(f.key.hint.visible.get());
        // The symbols key's label "?123" is a label: 34 %.
        let symbols = key_of("alphabet", "symbols");
        let f = fixture(symbols.clone());
        assert!(!f.key.letter_like.get() && f.key.text_label.get());
        assert_eq!(f.key.label.size.get(), symbols.visual_height * 0.34);
        // A number key is large: 65 %.
        let one = key_of("number", "1");
        assert!(one.spec.large);
        let f = fixture(one.clone());
        assert_eq!(f.key.label.size.get(), one.visual_height * 0.65);
    }

    #[test]
    fn icons_replace_labels() {
        let shift = key_of("alphabet", "shift");
        assert!(shift.spec.icon.is_some());
        let f = fixture(shift.clone());
        assert!(!f.key.text_label.get());
        assert!(!f.key.label.text.visible.get());
        assert!(f.key.glyph.item.visible.get());
        assert_eq!(
            f.key.glyph.size.get(),
            (shift.visual_height * 0.5).min(shift.visual_width * 0.6)
        );
        assert_eq!(f.key.item.x.get(), shift.visual_x as f32);
        assert_eq!(f.key.item.width.get(), shift.visual_width as f32);
        // stickyOn fills the icon in the primary colour.
        f.key.key.set(with_style(shift, Style::StickyOn));
        assert!(f.key.glyph.filled.get());
        assert_eq!(f.key.glyph.color.get(), f.shell.theme.primary.get());
    }

    #[test]
    fn horizontal_fit_shrinks_to_whole_pixels() {
        assert_eq!(fitted_size(20.0, 4.0, 50.0, 60.0), 20.0, "fits");
        assert_eq!(fitted_size(20.0, 4.0, 100.0, 50.0), 10.0);
        assert_eq!(fitted_size(20.0, 4.0, 100.0, 59.0), 11.0, "floored");
        assert_eq!(
            fitted_size(20.0, 4.0, 100.0, 5.0),
            4.0,
            "not below the minimum"
        );
        assert_eq!(fitted_size(20.0, 4.0, 0.0, 5.0), 20.0, "unmeasured");
    }
}
