// Ported from hyper-shell (Apache-2.0):
//   Widgets/FolderIcon.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the preview's items are `PreviewItem`s; the theme icons are HyperTK `Icon`s with `IconSource::Theme` (an
// icon not found shows the letter tile, as `Quickshell.iconPath(name, true)` giving ""). The Repeater over the first
// four items is four fixed places, each shown while the list reaches it (a place keeps its item, so its Behaviors
// animate when the count changes: the "icons move to their new places" of the QML's comment).
//
// Owner: shell-surfaces.

use std::rc::Rc;

use hyper_shell_logic::core::folder_preview::{self, Position};
use hypertk::anim::Easing;
use hypertk::core::geom::Color;
use hypertk::{
    Anim, ClippingRectangle, IconSource, ImageStatus, Item, Memo, Prop, Rectangle, Text,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::widgets::icon;

/// A resolved app of a folder's preview: `{ id, kind: "app", app, iconName, name }` (an id alone where the source
/// gives only ids).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewItem {
    pub id: String,
    pub kind: String,
    pub app: String,
    pub icon_name: String,
    pub name: String,
}

/// A folder's icon, as Launcher3's FolderIcon draws it: PreviewBackground's circle (`ICON_VISIBLE_AREA_FACTOR` 0.92 of
/// the icon's square) with the first four apps placed by ClippedFolderIconLayoutRule, clipped to the circle; the
/// accept ring and the hover growth.
#[allow(dead_code)] // Contract members that later phases read.
pub struct FolderIcon {
    /// The item, `size` square.
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `size`: the icon size of the cell, px (default 48).
    pub size: Prop<f64>,
    /// `items`: the first four are drawn.
    pub items: Prop<Vec<PreviewItem>>,
    pub accepting: Prop<bool>,
    pub hovered: Prop<bool>,
    /// `circle`: `size * ICON_VISIBLE_AREA_FACTOR`.
    pub circle: Memo<f64>,
    /// `positions`: `FolderPreview.layout(items.length, circle)`.
    pub positions: Memo<Vec<Position>>,
    /// The accept ring's scale (100 ms) around the hover's.
    ring: Item,
    background: Rectangle,
    places: Vec<PreviewPlace>,
}

/// One of the preview's four places (the Repeater's delegate).
#[allow(dead_code)] // The elements are kept with their place.
struct PreviewPlace {
    item: Item,
    tile: Rectangle,
    letter: Text,
    image: hypertk::Icon,
}

/// The first character of a text in upper case (`String(x).charAt(0).toUpperCase()`).
pub(crate) fn initial(text: &str) -> String {
    text.chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

impl FolderIcon {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<FolderIcon> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let size = Prop::new(48.0);
        let items: Prop<Vec<PreviewItem>> = Prop::new(Vec::new());
        let accepting = Prop::new(false);
        let hovered = Prop::new(false);
        let circle = {
            let size = size.clone();
            Memo::new(move || size.get() * folder_preview::ICON_VISIBLE_AREA_FACTOR)
        };
        let positions = {
            let (items, circle) = (items.clone(), circle.clone());
            Memo::new(move || folder_preview::layout(items.with(Vec::len), circle.get()))
        };
        {
            let size = size.clone();
            item.width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            item.height.bind(move || size.get() as f32);
        }

        let ring = Item::new();
        item.add_child(&ring);
        ring.anchors().center_in(Some(&item));
        {
            let circle = circle.clone();
            ring.width.bind(move || circle.get() as f32);
        }
        {
            let circle = circle.clone();
            ring.height.bind(move || circle.get() as f32);
        }
        {
            let accepting = accepting.clone();
            ring.scale
                .bind(move || if accepting.get() { 1.2 } else { 1.0 });
        }
        ring.scale
            .behavior(Anim::duration_ms(100).easing(Easing::InOutQuad));

        let background = Rectangle::new();
        ring.add_child(&background);
        background.anchors().fill(Some(&ring));
        {
            let width = background.width.clone();
            background.radius.bind(move || width.get() / 2.0);
        }
        {
            let theme = theme.clone();
            background
                .color
                .bind(move || theme.surface_container_highest.get());
        }
        {
            let profile = profile.clone();
            background.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let (theme, accepting) = (theme.clone(), accepting.clone());
            background.border_color.bind(move || {
                Theme::with_alpha(theme.primary.get(), if accepting.get() { 1.0 } else { 0.0 })
            });
        }
        background.border_color.behavior(Anim::duration_ms(100));
        {
            let (hovered, accepting) = (hovered.clone(), accepting.clone());
            background.scale.bind(move || {
                if hovered.get() && !accepting.get() {
                    1.1
                } else {
                    1.0
                }
            });
        }
        background
            .scale
            .behavior(Anim::duration_ms(300).easing(Easing::InOutQuad));

        let clip = ClippingRectangle::new();
        item.add_child(&clip);
        clip.anchors().center_in(Some(&item));
        {
            let circle = circle.clone();
            clip.width.bind(move || circle.get() as f32);
        }
        {
            let circle = circle.clone();
            clip.height.bind(move || circle.get() as f32);
        }
        {
            let width = clip.width.clone();
            clip.radius.bind(move || width.get() / 2.0);
        }
        clip.color.set(Color::TRANSPARENT);

        let places = (0..folder_preview::MAX_NUM_ITEMS_IN_PREVIEW)
            .map(|index| Self::place(shell, &clip, index, &items, &positions))
            .collect();

        Rc::new(FolderIcon {
            item,
            profile,
            size,
            items,
            accepting,
            hovered,
            circle,
            positions,
            ring,
            background,
            places,
        })
    }

    /// The delegate of the `index`-th item.
    fn place(
        shell: &Shell,
        clip: &ClippingRectangle,
        index: usize,
        items: &Prop<Vec<PreviewItem>>,
        positions: &Memo<Vec<Position>>,
    ) -> PreviewPlace {
        let theme = shell.theme.clone();
        let item = Item::new();
        clip.add_child(&item);
        let data = {
            let items = items.clone();
            Memo::new(move || items.with(|items| items.get(index).cloned()))
        };
        {
            let data = data.clone();
            item.visible.bind(move || data.with(Option::is_some));
        }
        let place = {
            let positions = positions.clone();
            Memo::new(move || {
                positions.with(|positions| {
                    positions.get(index).copied().unwrap_or(Position {
                        x: 0.0,
                        y: 0.0,
                        scale: 0.0,
                        size: 0.0,
                    })
                })
            })
        };
        {
            let place = place.clone();
            item.x.bind(move || place.get().x as f32);
        }
        {
            let place = place.clone();
            item.y.bind(move || place.get().y as f32);
        }
        {
            let place = place.clone();
            item.width.bind(move || place.get().size as f32);
        }
        {
            let place = place.clone();
            item.height.bind(move || place.get().size as f32);
        }
        for prop in [&item.x, &item.y, &item.width, &item.height] {
            prop.behavior(Anim::duration_ms(400).easing(Easing::OutCubic));
        }

        let image = hypertk::Icon::new();
        let icon_name = {
            let data = data.clone();
            Memo::new(move || {
                data.with(|data| data.as_ref().map(|d| d.icon_name.clone()))
                    .unwrap_or_default()
            })
        };
        {
            let icon_name = icon_name.clone();
            image.source.bind(move || {
                let name = icon_name.get();
                if name.is_empty() {
                    IconSource::None
                } else {
                    IconSource::Theme(name)
                }
            });
        }
        // `iconSource === ""`: no name, or the theme has no such icon.
        let no_icon = {
            let (icon_name, status) = (icon_name.clone(), image.status.clone());
            Memo::new(move || {
                icon_name.with(String::is_empty) || status.get() == ImageStatus::Error
            })
        };

        let tile = Rectangle::new();
        item.add_child(&tile);
        tile.anchors().fill(Some(&item));
        {
            let no_icon = no_icon.clone();
            tile.visible.bind(move || no_icon.get());
        }
        {
            let width = tile.width.clone();
            tile.radius.bind(move || width.get() * 0.28);
        }
        {
            let theme = theme.clone();
            tile.color.bind(move || theme.tertiary_container.get());
        }
        let letter = icon::text(shell);
        tile.add_child(&letter);
        letter.anchors().center_in(Some(&tile));
        {
            let data = data.clone();
            letter.text.bind(move || {
                data.with(|data| data.as_ref().map(|d| initial(&d.name)))
                    .unwrap_or_default()
            });
        }
        {
            let theme = theme.clone();
            letter
                .color
                .bind(move || theme.tertiary_container_text.get());
        }
        {
            let height = tile.height.clone();
            letter
                .font_size
                .bind(move || icon::pixel_size(f64::from(height.get() * 0.5).max(1.0)));
        }
        letter.font_weight.set(icon::MEDIUM);

        item.add_child(&image);
        image.anchors().fill(Some(&item));
        {
            let no_icon = no_icon.clone();
            image.visible.bind(move || !no_icon.get());
        }
        {
            let width = item.width.clone();
            image.size.bind(move || width.get().max(1.0));
        }
        PreviewPlace {
            item,
            tile,
            letter,
            image,
        }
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

    fn app(id: &str, name: &str) -> PreviewItem {
        PreviewItem {
            id: id.into(),
            kind: "app".into(),
            app: format!("{id}.desktop"),
            icon_name: String::new(),
            name: name.into(),
        }
    }

    #[test]
    fn positions_follow_folder_preview() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(200.0, 200.0));
        let folder = FolderIcon::new(&shell, profile);
        window.content_item().add_child(&folder.item);
        folder.size.set(56.0);
        folder.items.set(vec![
            app("a", "alpha"),
            app("b", "beta"),
            app("c", "gamma"),
            app("d", "delta"),
            app("e", "epsilon"),
        ]);
        window.frame(Duration::from_millis(1000));
        let circle = 56.0 * 0.92;
        assert_eq!(folder.circle.get(), circle);
        let expected = folder_preview::layout(5, circle);
        assert_eq!(folder.positions.get(), expected);
        // Four places drawn, at the layout's places (no animation on the first frame of a new window).
        window.frames(
            Duration::from_millis(1016),
            Duration::from_millis(1500),
            Duration::from_millis(16),
        );
        for (index, place) in folder.places.iter().enumerate() {
            assert!(place.item.visible.get());
            assert!((place.item.x.get() as f64 - expected[index].x).abs() < 1e-3);
            assert!((place.item.y.get() as f64 - expected[index].y).abs() < 1e-3);
            assert!((place.item.width.get() as f64 - expected[index].size).abs() < 1e-3);
            assert!(place.tile.visible.get(), "no icon name: the letter tile");
        }
        assert_eq!(folder.places[2].letter.text.get(), "G");
        // Two items: two places.
        folder.items.set(vec![app("a", "alpha"), app("b", "beta")]);
        assert!(folder.places[1].item.visible.get());
        assert!(!folder.places[2].item.visible.get());
        // Accepting: the ring grows to 1.2, the border shows.
        folder.accepting.set(true);
        window.frames(
            Duration::from_millis(1600),
            Duration::from_millis(1800),
            Duration::from_millis(16),
        );
        assert_eq!(folder.ring.scale.get(), 1.2);
        assert_eq!(folder.background.border_color.get().a, 1.0);
    }
}
