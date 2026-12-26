// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/NotificationIcon.qml
// See LICENSES/Apache-2.0.txt.
//
// A notification's app icon on the lock screen, or a bell when there is none or it does not load.
//
// PORT: `IconImage` is HyperTK's `Image` of the source at `size` (`sourceSize` the size, fitted as Quickshell's
// IconImage is; its `status` tells whether it loaded); the bell is the shell's `Icon` "notifications", filled,
// `size * 0.85`, `surfaceVariantText`.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::rc::Rc;

use hypertk::core::geom::Size;
use hypertk::image::ImageSource;
use hypertk::scene::FillMode;
use hypertk::{Image, ImageStatus, Item, Memo, Prop};

use crate::context::Shell;
use crate::widgets::icon::Icon;

/// A notification's icon (`NotificationIcon.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct NotificationIcon {
    pub item: Item,
    /// `source`: none for no icon.
    pub source: Prop<Option<ImageSource>>,
    /// `size` (logical px; the item's implicit width and height).
    pub size: Prop<f64>,
    /// The image is shown (`source !== "" && status === Image.Ready`); else the bell.
    pub image_shown: Memo<bool>,
    image: Image,
    bell: Rc<Icon>,
}

impl NotificationIcon {
    pub fn new(shell: &Shell, parent: &Item) -> Rc<NotificationIcon> {
        let item = Item::new();
        parent.add_child(&item);
        let source: Prop<Option<ImageSource>> = Prop::new(None);
        let size = Prop::new(24.0);
        {
            let size = size.clone();
            item.implicit_width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            item.implicit_height.bind(move || size.get() as f32);
        }
        // An item without a size set by its parent takes its implicit size, as QML items do.
        {
            let implicit = item.implicit_width.clone();
            item.width.bind(move || implicit.get());
        }
        {
            let implicit = item.implicit_height.clone();
            item.height.bind(move || implicit.get());
        }

        let image = Image::new();
        item.add_child(&image.item);
        image.item.anchors().fill(Some(&item));
        image.fill_mode.set(FillMode::PreserveAspectFit);
        {
            let source = source.clone();
            image.source.bind(move || source.get());
        }
        {
            let size = size.clone();
            image.source_size.bind(move || {
                let size = size.get() as f32;
                Some(Size::new(size, size))
            });
        }
        let image_shown = {
            let (source, status) = (source.clone(), image.status.clone());
            Memo::new(move || source.with(Option::is_some) && status.get() == ImageStatus::Ready)
        };
        {
            let shown = image_shown.clone();
            image.item.visible.bind(move || shown.get());
        }

        let bell = Icon::new(shell);
        item.add_child(&bell.item);
        bell.item.anchors().center_in(Some(&item));
        bell.name.set("notifications".to_owned());
        {
            let size = size.clone();
            bell.size.bind(move || size.get() * 0.85);
        }
        bell.filled.set(true);
        {
            let theme = shell.theme.clone();
            bell.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let shown = image_shown.clone();
            bell.item.visible.bind(move || !shown.get());
        }

        Rc::new(NotificationIcon {
            item,
            source,
            size,
            image_shown,
            image,
            bell,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn a_bell_without_an_icon() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let parent = Item::new();
        let icon = NotificationIcon::new(&shell, &parent);
        icon.size.set(32.0);
        assert_eq!(icon.item.implicit_width.get(), 32.0);
        assert_eq!(icon.item.implicit_height.get(), 32.0);
        assert!(!icon.image_shown.get());
        assert!(icon.bell.item.visible.get());
        assert!(!icon.image.item.visible.get());
        assert_eq!(icon.bell.name.get(), "notifications");
        assert!((icon.bell.size.get() - 32.0 * 0.85).abs() < 1e-9);
        assert!(icon.bell.filled.get());
        assert_eq!(
            icon.bell.color.get(),
            shell.theme.surface_variant_text.get()
        );
        // A source that does not load (yet) keeps the bell.
        icon.source.set(Some(ImageSource::Path(
            crate::lock::lock::testing::test_dir("icon").join("no-such-icon.png"),
        )));
        assert!(!icon.image_shown.get());
        assert!(icon.bell.item.visible.get());
        assert_eq!(icon.image.source_size.get(), Some(Size::new(32.0, 32.0)));
    }
}
