// Ported from hyper-shell (Apache-2.0):
//   Modules/Panel/PanelTray.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: SystemTray is the `SystemTray` adapter; an item's icon is an `Image` with its `ImageSource` (`sourceSize` twice
// the size, PreserveAspectFit). The Repeater over `items.slice(0, fit.shown)` is a list of images made again whenever
// that slice changes (the `Row` lays them out, the "+N" text last); images load as HyperTK's image loader loads them
// (off the main thread), which is the QML's `asynchronous: true`.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::core::tray_items::{self, Split};
use hyper_shell_logic::js;
use hypertk::core::geom::{Color, Size};
use hypertk::scene::FillMode;
use hypertk::{Image, Item, Memo, Prop, Row, Subscription, Text};

use crate::context::Shell;
use crate::services::tray::TrayItem;
use crate::widgets::icon;

/// The system tray's icons in the panel while the shade is closed on this screen: plain icons that take no input, as
/// many as `max_width` holds, then "+N".
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct PanelTray {
    pub item: Item,
    /// `iconSize`.
    pub icon_size: Prop<f64>,
    /// `maxWidth`.
    pub max_width: Prop<f64>,
    /// `color`: `Theme.surfaceText` unless set.
    pub color: Prop<Color>,
    /// `items`: `trayItems.shownItems(SystemTray.items)`.
    pub items: Memo<Vec<TrayItem>>,
    /// `fit`: `trayItems.split(items.length, maxWidth, iconSize, spacing)`.
    pub fit: Memo<Split>,
    /// `spacing`: `round(iconSize / 4)`.
    pub spacing: Memo<f64>,
    parts: TrayParts,
}

/// The row, its images and the overflow text.
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
struct TrayParts {
    row: Row,
    shown: Memo<Vec<TrayItem>>,
    images: RefCell<Vec<Image>>,
    overflow: Text,
    _rebuild: RefCell<Option<Subscription>>,
}

impl PanelTray {
    /// The panel binds `icon_size`, `max_width` (`width * 0.2`), `color`, and the item's visibility (`!shadeOpen`).
    pub fn new(shell: &Shell, icon_size: f64) -> Rc<PanelTray> {
        let row = Row::new();
        let item = row.item.clone();
        let icon_size = Prop::new(icon_size);
        let max_width = Prop::new(0.0);
        let color = {
            let theme = shell.theme.clone();
            Prop::bound(move || theme.surface_text.get())
        };
        let items = {
            let tray = shell.services.tray.clone();
            Memo::new(move || {
                tray.items.with(|items| {
                    items
                        .iter()
                        .filter(|item| item.status != tray_items::PASSIVE)
                        .cloned()
                        .collect::<Vec<_>>()
                })
            })
        };
        let spacing = {
            let icon_size = icon_size.clone();
            Memo::new(move || js::round(icon_size.get() / 4.0))
        };
        {
            let spacing = spacing.clone();
            row.spacing.bind(move || spacing.get() as f32);
        }
        let fit = {
            let (items, max_width, icon_size, spacing) = (
                items.clone(),
                max_width.clone(),
                icon_size.clone(),
                spacing.clone(),
            );
            Memo::new(move || {
                tray_items::split(
                    items.with(Vec::len),
                    max_width.get(),
                    icon_size.get(),
                    spacing.get(),
                )
            })
        };
        let shown = {
            let (items, fit) = (items.clone(), fit.clone());
            Memo::new(move || {
                let shown = fit.get().shown;
                items.with(|items| items.iter().take(shown).cloned().collect::<Vec<_>>())
            })
        };
        let overflow = icon::text(shell);
        row.add_child(&overflow);
        {
            let fit = fit.clone();
            overflow.visible.bind(move || fit.get().overflow > 0);
        }
        {
            let fit = fit.clone();
            overflow
                .text
                .bind(move || format!("+{}", fit.get().overflow));
        }
        {
            let color = color.clone();
            overflow.color.bind(move || color.get());
        }
        {
            let icon_size = icon_size.clone();
            overflow
                .font_size
                .bind(move || icon::pixel_size(js::round(icon_size.get() * 0.75)));
        }
        overflow.font_weight.set(icon::MEDIUM);
        overflow
            .anchors()
            .vertical_center(Some(row.vertical_center()));
        let tray = Rc::new(PanelTray {
            item,
            icon_size,
            max_width,
            color,
            items,
            fit,
            spacing,
            parts: TrayParts {
                row,
                shown,
                images: RefCell::new(Vec::new()),
                overflow,
                _rebuild: RefCell::new(None),
            },
        });
        {
            let weak = Rc::downgrade(&tray);
            let subscription = tray.parts.shown.on_change(move |shown| {
                if let Some(tray) = weak.upgrade() {
                    tray.rebuild(shown);
                }
            });
            *tray.parts._rebuild.borrow_mut() = Some(subscription);
        }
        tray.rebuild(&tray.parts.shown.get_untracked());
        tray
    }

    /// The images of the shown items, before the "+N" text.
    fn rebuild(&self, shown: &[TrayItem]) {
        let mut images = self.parts.images.borrow_mut();
        for image in images.drain(..) {
            image.item.destroy();
        }
        for (index, tray_item) in shown.iter().enumerate() {
            let image = Image::new();
            // Before the "+N" text, which stays last.
            self.parts.row.insert_child(index, &image);
            image
                .anchors()
                .vertical_center(Some(self.parts.row.vertical_center()));
            {
                let icon_size = self.icon_size.clone();
                image.width.bind(move || icon_size.get() as f32);
            }
            {
                let icon_size = self.icon_size.clone();
                image.height.bind(move || icon_size.get() as f32);
            }
            image.source.set(tray_item.icon.clone());
            {
                let (width, height) = (image.width.clone(), image.height.clone());
                image
                    .source_size
                    .bind(move || Some(Size::new(width.get() * 2.0, height.get() * 2.0)));
            }
            image.fill_mode.set(FillMode::PreserveAspectFit);
            image.smooth.set(true);
            images.push(image);
        }
    }

    /// The images shown, in order (tests).
    #[cfg(test)]
    fn images(&self) -> Vec<Image> {
        self.parts.images.borrow().clone()
    }

    /// The "+N" text (tests).
    #[cfg(test)]
    fn overflow_text(&self) -> &Text {
        &self.parts.overflow
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::image::ImageSource;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    fn tray_item(id: &str, status: i32) -> TrayItem {
        TrayItem {
            key: format!(":1.{id}/StatusNotifierItem"),
            id: id.to_owned(),
            title: id.to_owned(),
            status,
            icon: Some(ImageSource::Icon(format!("{id}-icon"))),
            ..TrayItem::default()
        }
    }

    #[test]
    fn passive_items_hidden_split_and_overflow() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let window = HeadlessWindow::new(hypertk::core::geom::Size::new(400.0, 40.0));
        let tray = PanelTray::new(&shell, 16.0);
        window.content_item().add_child(&tray.item);
        // spacing round(16 / 4) = 4.
        assert_eq!(tray.spacing.get(), 4.0);
        assert!(tray.items.get().is_empty());
        assert!(!tray.overflow_text().visible.get());
        shell.services.tray.items.set(vec![
            tray_item("a", 1),
            tray_item("passive", 0),
            tray_item("b", 2),
            tray_item("c", 1),
        ]);
        let ids: Vec<String> = tray
            .items
            .get()
            .iter()
            .map(|item| item.id.clone())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
        // maxWidth 0: nothing fits, "+3".
        assert_eq!(
            tray.fit.get(),
            Split {
                shown: 0,
                overflow: 3
            }
        );
        assert!(tray.overflow_text().visible.get());
        assert_eq!(tray.overflow_text().text.get(), "+3");
        // All three: 3 × 16 + 2 × 4 = 56.
        tray.max_width.set(56.0);
        assert_eq!(
            tray.fit.get(),
            Split {
                shown: 3,
                overflow: 0
            }
        );
        assert!(!tray.overflow_text().visible.get());
        let images = tray.images();
        assert_eq!(images.len(), 3);
        assert_eq!(
            images[1].source.get(),
            Some(ImageSource::Icon("b-icon".into()))
        );
        assert_eq!(images[0].width.get(), 16.0);
        assert_eq!(images[0].source_size.get(), Some(Size::new(32.0, 32.0)));
        assert_eq!(images[0].fill_mode.get(), FillMode::PreserveAspectFit);
        // 55: one place goes to "+N": floor((55 + 4) / 20) = 2 places, one icon.
        tray.max_width.set(55.0);
        assert_eq!(
            tray.fit.get(),
            Split {
                shown: 1,
                overflow: 2
            }
        );
        assert_eq!(tray.images().len(), 1);
        assert_eq!(tray.overflow_text().text.get(), "+2");
        // The text: round(16 × 0.75) = 12 px, the colour given.
        assert_eq!(tray.overflow_text().font_size.get(), 12.0);
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        assert_eq!(
            tray.overflow_text().color.get(),
            shell.theme.surface_text.get()
        );
        tray.color.set(red);
        assert_eq!(tray.overflow_text().color.get(), red);
        // The row: the image, then the text.
        window.frame(Duration::from_millis(1000));
        let image = &tray.images()[0];
        assert_eq!(image.x.get(), 0.0);
        // The Row skips a zero-width text (no font in the test's database): the place is checked when it has one.
        if tray.overflow_text().width.get() > 0.0 {
            assert_eq!(tray.overflow_text().x.get(), 16.0 + 4.0);
        } else {
            println!("skipped: no font for the \"+N\" text");
        }
    }
}
