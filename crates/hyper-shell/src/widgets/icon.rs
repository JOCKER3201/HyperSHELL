// Ported from hyper-shell (Apache-2.0):
//   Widgets/Icon.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: a HyperTK `Icon` with `IconSource::Symbol` (the Material Symbols glyph by name, its `FILL`, `opsz`
// clamp(size, 20, 48) and `wght` 400 axes) in `Fonts.icons`, instead of a `Text`; an empty name shows nothing (as an
// empty `Text`). The glyph's size is `font.pixelSize: size`, an `int` in QML: `pixel_size(size)`, while the item and
// `opsz` keep the fractional size.
//
// The file also holds the conversion of QML's `font.pixelSize` (`pixel_size`).
//
// The file also holds three small helpers the widgets, the frame and the panel share (no QML counterpart): a font
// name as a family list (`families`), `Qt.callLater` (`CallLater`) and a `Text` set up the way the QML's texts are
// (`text`).
//
// Owner: shell-surfaces.

use std::cell::Cell;
use std::rc::Rc;

use hypertk::core::geom::Color;
use hypertk::text::{Family, Weight};
use hypertk::{IconSource, Item, Prop, Text};

use crate::context::Shell;

/// A Material Symbols icon by name (for example "battery_full"), `size` px square, centred.
#[allow(dead_code)] // Contract members that later phases read.
pub struct Icon {
    /// The item (`width` and `height` bound to `size`).
    pub item: Item,
    /// `name`.
    pub name: Prop<String>,
    /// `size` (default 24).
    pub size: Prop<f64>,
    /// `filled` (default false).
    pub filled: Prop<bool>,
    /// `color` (default `Theme.surfaceText`, bound until set).
    pub color: Prop<Color>,
    /// The element that draws the glyph (`item` is its item).
    element: hypertk::Icon,
}

impl Icon {
    pub fn new(shell: &Shell) -> Rc<Icon> {
        let element = hypertk::Icon::new();
        let name = Prop::new(String::new());
        let size = Prop::new(24.0);
        let filled = Prop::new(false);
        let color = {
            let theme = shell.theme.clone();
            Prop::bound(move || theme.surface_text.get())
        };
        {
            let name = name.clone();
            element.source.bind(move || {
                let name = name.get();
                if name.is_empty() {
                    IconSource::None
                } else {
                    IconSource::Symbol(name)
                }
            });
        }
        {
            let size = size.clone();
            element.size.bind(move || pixel_size(size.get()));
        }
        {
            // `opsz` from the size as given: `Math.max(20, Math.min(48, size))`.
            let size = size.clone();
            element
                .optical_size
                .bind(move || Some(size.get().clamp(20.0, 48.0) as f32));
        }
        {
            let filled = filled.clone();
            element.filled.bind(move || filled.get());
        }
        {
            let color = color.clone();
            element.color.bind(move || color.get());
        }
        {
            let fonts = shell.fonts.clone();
            element.symbol_family.bind(move || fonts.icons.get());
        }
        element.weight.set(400.0);
        let item = element.item.clone();
        {
            let size = size.clone();
            item.width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            item.height.bind(move || size.get() as f32);
        }
        Rc::new(Icon {
            item,
            name,
            size,
            filled,
            color,
            element,
        })
    }
}

/// A font family name as `Text::font_families` takes it (`sans-serif` and the other generic names as the generic
/// families, Fonts' fallback).
pub(crate) fn families(name: &str) -> Vec<Family> {
    match name.to_ascii_lowercase().as_str() {
        "sans-serif" | "sans" => vec![Family::SansSerif],
        "serif" => vec![Family::Serif],
        "monospace" | "mono" => vec![Family::Monospace],
        "system-ui" => vec![Family::SystemUi],
        "emoji" => vec![Family::Emoji],
        _ => vec![Family::Name(name.to_owned())],
    }
}

/// A `Text` in `Fonts.text` (bound), as every text of the shell is.
pub(crate) fn text(shell: &Shell) -> Text {
    let text = Text::new();
    let fonts = shell.fonts.clone();
    text.font_families.bind(move || families(&fonts.text.get()));
    text
}

/// QML's `font.pixelSize` of a size: the property is an `int`, so Qt rounds the size it is given to whole pixels
/// (`qRound`: halves up). Observed in the rig at 0.667 px/dp: a dock letter of `29.33 * 0.5` px renders at 15 px, the
/// panel clock's `dp(14)` at 9 px, as fonts of those whole sizes do.
pub(crate) fn pixel_size(size: f64) -> f32 {
    (size + 0.5).floor() as f32
}

/// `Font.Medium` as the QML shell shows it: wght 400. The QML runtime draws Google Sans Flex (a variable font) at its
/// default instance, wght 400, where a text asks for `Font.Medium` (Panel.qml's clock, AppIcon.qml's and
/// FolderIcon.qml's letters, ItemMenu.qml's title): in the rig the QML's glyphs have the ink of wght 400, about 0.8
/// times that of wght 500. The owner chose the QML's look, so every `Font.Medium` text of this shell is drawn at 400.
pub(crate) const MEDIUM: Weight = Weight::NORMAL;

/// `Qt.callLater(f)`: runs `f` once at the start of the event loop's next iteration, however often it was asked for
/// before then (one `CallLater` per function, as Qt merges the calls of one function).
#[allow(dead_code)] // Used by ItemMenu and FolderPanel, which P1 hosts in no window.
#[derive(Clone, Default)]
pub(crate) struct CallLater {
    pending: Rc<Cell<bool>>,
}

#[allow(dead_code)]
impl CallLater {
    pub(crate) fn new() -> CallLater {
        CallLater::default()
    }

    /// Asks for `f` to run (a call already pending keeps its place; the newer closure is dropped, as Qt calls the
    /// function once). Without an event loop it runs at once.
    pub(crate) fn call(&self, f: impl FnOnce() + 'static) {
        if self.pending.get() {
            return;
        }
        let Some(event_loop) = hypertk::core::EventLoop::current() else {
            f();
            return;
        };
        self.pending.set(true);
        let pending = self.pending.clone();
        event_loop
            .add_idle(move || {
                pending.set(false);
                hypertk::batch(f);
            })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn families_of_names() {
        assert_eq!(families("sans-serif"), vec![Family::SansSerif]);
        assert_eq!(
            families("Google Sans Flex"),
            vec![Family::Name("Google Sans Flex".into())]
        );
    }

    #[test]
    fn icon_follows_its_props() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let icon = Icon::new(&shell);
        assert_eq!(icon.item.width.get(), 24.0);
        assert_eq!(icon.element.source.get(), IconSource::None);
        icon.name.set("battery_full".into());
        icon.size.set(17.0);
        icon.filled.set(true);
        assert_eq!(
            icon.element.source.get(),
            IconSource::Symbol("battery_full".into())
        );
        assert_eq!(
            (icon.item.width.get(), icon.item.height.get()),
            (17.0, 17.0)
        );
        assert!(icon.element.filled.get());
        assert_eq!(icon.element.weight.get(), 400.0);
        // opsz: max(20, min(48, size)) (Icon.qml).
        assert_eq!(icon.element.optical_size.get(), Some(20.0));
        assert_eq!(icon.element.size.get(), 17.0);
        assert_eq!(icon.element.symbol_family.get(), "Material Symbols Rounded");
        // Theme.surfaceText until set.
        assert_eq!(icon.color.get(), shell.theme.surface_text.get());
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        icon.color.set(red);
        assert_eq!(icon.element.color.get(), red);
    }

    #[test]
    fn font_medium_is_drawn_at_the_qml_runtimes_weight() {
        // Not Weight::MEDIUM (500): the QML runtime shows Font.Medium texts at Google Sans Flex's default instance.
        assert_eq!(MEDIUM, Weight(400));
    }

    #[test]
    fn pixel_sizes_round_as_qml_int_properties_do() {
        // qRound: halves up, whole sizes kept.
        assert_eq!(pixel_size(14.0), 14.0);
        assert_eq!(pixel_size(9.333), 9.0);
        assert_eq!(pixel_size(14.667), 15.0);
        assert_eq!(pixel_size(12.5), 13.0);
        assert_eq!(pixel_size(0.4), 0.0);
    }

    #[test]
    fn an_icon_draws_its_glyph_at_a_whole_pixel_size() {
        // The dock's all apps icon on a 0.667 px/dp screen: 29.33 px * 0.55 (DockButton.qml `size: parent.width *
        // 0.55`); `font.pixelSize: size` renders 16 px, the item stays 16.13 px square and opsz 20.
        let shell = ShellContext::headless(HeadlessOptions::default());
        let icon = Icon::new(&shell);
        icon.size.set(29.333 * 0.55);
        assert_eq!(icon.element.size.get(), 16.0);
        assert_eq!(icon.item.width.get(), (29.333f64 * 0.55) as f32);
        assert_eq!(icon.item.height.get(), (29.333f64 * 0.55) as f32);
        assert_eq!(icon.element.optical_size.get(), Some(20.0));
        // A size inside opsz's range keeps its fraction there: 29.33 px.
        icon.size.set(29.333);
        assert_eq!(icon.element.size.get(), 29.0);
        assert_eq!(icon.element.optical_size.get(), Some(29.333));
    }
}
