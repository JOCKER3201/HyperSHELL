// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationIcons.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the icons are drawn through `shaders::SILHOUETTE_FRAG` (silhouette.frag unchanged) with `tint` the colour;
// the panel makes it unconditionally (the QML's OptionalLoader always finds this file in the Rust shell).
// PORT: the `Repeater` over a `ScriptModel` with `objectProp: "key"` keeps one slot per key (a slot whose key stays
// keeps its items and gets the new app); the `Row` is laid out here (the slots, then the dot), with the dot centred
// vertically as its `anchors.verticalCenter` asks (HyperTK's `Row` sets its children's `y`).
//
// Owner: p2-notifications.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use hypertk::core::geom::{Color, Size};
use hypertk::{Image, ImageStatus, Item, Memo, Prop, Rectangle, ShaderEffect, UniformValue};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::shaders;

/// One app of the row.
#[derive(Clone, Debug, PartialEq)]
pub struct IconApp {
    /// `key`: `iconSource || "name:" + label`.
    pub key: String,
    /// `icon`.
    pub icon: Option<hypertk::image::ImageSource>,
    pub label: String,
    /// `critical`: urgency 2.
    pub critical: bool,
}

/// A row of small monochrome icons, one for each app that has notifications, newest first, next to the panel's clock.
pub struct NotificationIcons {
    pub item: Item,
    /// `profile`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub profile: Rc<ScreenProfile>,
    /// `iconSize`: `dp(16)` unless set (the panel sets its icon size).
    pub icon_size: Prop<f64>,
    /// `color`: `Theme.surfaceText` unless set (the panel binds its clock's colour).
    pub color: Prop<Color>,
    /// `maxWidth`: room for the row (`f64::INFINITY` unless set).
    pub max_width: Prop<f64>,
    /// `spacing`.
    pub spacing: Memo<f64>,
    /// `apps`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub apps: Memo<Vec<IconApp>>,
    /// `fit`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub fit: Memo<usize>,
    /// `overflow`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub overflow: Memo<bool>,
    /// `shown`.
    pub shown: Memo<Vec<IconApp>>,
    /// The Row.
    row: Item,
    /// The dot after the icons when more apps than fit.
    dot: Rectangle,
    /// The Repeater's delegates, in `shown`'s order.
    slots: RefCell<Vec<IconSlot>>,
}

/// One delegate (`slot`): the icon as a silhouette, or a dot for an app without an icon.
struct IconSlot {
    key: String,
    item: Item,
    /// `modelData`.
    app: Prop<IconApp>,
    _image: Image,
    _shader: ShaderEffect,
    _dot: Rectangle,
}

/// `apps`: one entry per key, newest first.
pub(crate) fn apps_of(
    notifications: &[Rc<crate::notifications::notification_entry::NotificationEntry>],
) -> Vec<IconApp> {
    let mut seen = std::collections::HashSet::new();
    let mut list = Vec::new();
    for entry in notifications {
        let icon_key = entry.icon_key.get();
        let label = entry.label.get();
        let key = if icon_key.is_empty() {
            format!("name:{label}")
        } else {
            icon_key
        };
        if !seen.insert(key.clone()) {
            continue;
        }
        list.push(IconApp {
            key,
            icon: entry.icon_source.get(),
            label,
            critical: entry.urgency.get() == 2,
        });
    }
    list
}

/// `fit`: how many icons the room takes, at least one.
pub(crate) fn fit_of(max_width: f64, icon_size: f64, spacing: f64) -> usize {
    let fit = ((max_width.min(100000.0) + spacing) / (icon_size + spacing)).floor();
    if fit.is_nan() {
        return 1;
    }
    fit.max(1.0).min(usize::MAX as f64) as usize
}

impl NotificationIcons {
    /// The row for a screen's panel (`properties: {profile, iconSize}`); the panel binds `max_width` and `color`.
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, icon_size: f64) -> Rc<NotificationIcons> {
        let store = shell.notification_store();
        let item = Item::new();
        item.set_debug_name("NotificationIcons");
        let icon_size = Prop::new(icon_size);
        let color = {
            let theme = shell.theme.clone();
            Prop::bound(move || theme.surface_text.get())
        };
        let max_width = Prop::new(f64::INFINITY);
        let spacing = {
            let icon_size = icon_size.clone();
            Memo::new(move || hyper_shell_logic::js::round(icon_size.get() * 0.25))
        };
        let apps = {
            let notifications = store.notifications.clone();
            Memo::new(move || notifications.with(|notifications| apps_of(notifications)))
        };
        let fit = {
            let (max_width, icon_size, spacing) =
                (max_width.clone(), icon_size.clone(), spacing.clone());
            Memo::new(move || fit_of(max_width.get(), icon_size.get(), spacing.get()))
        };
        let overflow = {
            let (apps, fit) = (apps.clone(), fit.clone());
            Memo::new(move || apps.with(Vec::len) > fit.get())
        };
        let shown = {
            let (apps, fit, overflow) = (apps.clone(), fit.clone(), overflow.clone());
            Memo::new(move || {
                let apps = apps.get();
                if overflow.get() {
                    apps.into_iter().take(fit.get().saturating_sub(1)).collect()
                } else {
                    apps
                }
            })
        };
        {
            let apps = apps.clone();
            item.visible.bind(move || !apps.with(Vec::is_empty));
        }
        let row = Item::new();
        {
            let width = row.width.clone();
            item.implicit_width.bind(move || width.get());
        }
        {
            let icon_size = icon_size.clone();
            item.implicit_height.bind(move || icon_size.get() as f32);
        }
        {
            let icon_size = icon_size.clone();
            row.height.bind(move || icon_size.get() as f32);
        }
        item.add_child(&row);

        // More apps than fit.
        let dot = Rectangle::new();
        {
            let overflow = overflow.clone();
            dot.visible.bind(move || overflow.get());
        }
        {
            let icon_size = icon_size.clone();
            dot.width.bind(move || (icon_size.get() * 0.4) as f32);
        }
        {
            let width = dot.width.clone();
            dot.height.bind(move || width.get());
        }
        {
            let width = dot.width.clone();
            dot.radius.bind(move || width.get() / 2.0);
        }
        {
            let color = color.clone();
            dot.color.bind(move || color.get());
        }
        row.add_child(&dot);
        dot.anchors().vertical_center(Some(row.vertical_center()));

        let icons = Rc::new(NotificationIcons {
            item,
            profile,
            icon_size,
            color,
            max_width,
            spacing,
            apps,
            fit,
            overflow,
            shown,
            row,
            dot,
            slots: RefCell::new(Vec::new()),
        });
        icons.connect();
        icons
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.item.scope().add(self.shown.on_change({
            let weak = weak.clone();
            move |shown| {
                if let Some(icons) = weak.upgrade() {
                    icons.reconcile(shown);
                }
            }
        }));
        self.reconcile(&self.shown.get_untracked());
        // The Row: the slots left to right with `spacing`, then the dot; its width is the extent of what shows.
        let (shown, row, spacing, icon_size, dot_visible, dot_width) = (
            self.shown.clone(),
            self.row.downgrade(),
            self.spacing.clone(),
            self.icon_size.clone(),
            self.dot.visible.clone(),
            self.dot.width.clone(),
        );
        let dot = self.dot.item.downgrade();
        self.item.scope().effect(move || {
            // The slots follow `shown` (made again by `reconcile`, an `on_change` handler, which runs before effects).
            let _ = shown.get();
            let (Some(icons), Some(row), Some(dot)) =
                (weak.upgrade(), row.upgrade(), dot.upgrade())
            else {
                return;
            };
            let spacing = spacing.get() as f32;
            let size = icon_size.get() as f32;
            let mut x = 0.0f32;
            let mut placed = 0;
            for slot in icons.slots.borrow().iter() {
                if size <= 0.0 {
                    continue;
                }
                if placed > 0 {
                    x += spacing;
                }
                slot.item.x.set(x);
                x += size;
                placed += 1;
            }
            let dot_width = dot_width.get();
            if dot_visible.get() && dot_width > 0.0 {
                if placed > 0 {
                    x += spacing;
                }
                dot.x.set(x);
                x += dot_width;
            }
            row.width.set(x);
        });
    }

    /// The Repeater's update: slots whose key stays keep their items and get their new app.
    fn reconcile(self: &Rc<Self>, shown: &[IconApp]) {
        let mut old: HashMap<String, IconSlot> = self
            .slots
            .borrow_mut()
            .drain(..)
            .map(|slot| (slot.key.clone(), slot))
            .collect();
        let mut slots = Vec::with_capacity(shown.len());
        for app in shown {
            let slot = match old.remove(&app.key) {
                Some(slot) => {
                    slot.app.set(app.clone());
                    slot
                }
                None => self.make_slot(app.clone()),
            };
            slots.push(slot);
        }
        for (_, slot) in old {
            slot.item.destroy();
        }
        // The slots in order, before the dot.
        for slot in &slots {
            self.row.remove_child(&slot.item);
        }
        self.row.remove_child(&self.dot);
        for slot in &slots {
            self.row.add_child(&slot.item);
        }
        self.row.add_child(&self.dot);
        *self.slots.borrow_mut() = slots;
    }

    fn make_slot(&self, app: IconApp) -> IconSlot {
        let key = app.key.clone();
        let app = Prop::new(app);
        let item = Item::new();
        {
            let icon_size = self.icon_size.clone();
            item.width.bind(move || icon_size.get() as f32);
        }
        {
            let icon_size = self.icon_size.clone();
            item.height.bind(move || icon_size.get() as f32);
        }
        // The icon, drawn as one colour.
        let image = Image::new();
        item.add_child(&image);
        image.anchors().fill(Some(&item));
        image.visible.set(false);
        {
            let app = app.clone();
            image.source.bind(move || app.with(|app| app.icon.clone()));
        }
        {
            let icon_size = self.icon_size.clone();
            image.source_size.bind(move || {
                let size = (icon_size.get() * 2.0) as f32;
                Some(Size::new(size, size))
            });
        }
        image.smooth.set(true);
        image.mipmap.set(true);
        let shader = ShaderEffect::with_shader(&shaders::SILHOUETTE_FRAG);
        item.add_child(&shader);
        shader.anchors().fill(Some(&item));
        {
            let status = image.status.clone();
            shader
                .visible
                .bind(move || status.get() == ImageStatus::Ready);
        }
        shader.set_texture(
            "source",
            Some(hypertk::elements::ShaderSource::Image(image.clone())),
        );
        {
            let color = self.color.clone();
            shader.bind_uniform("tint", move || UniformValue::Color(color.get()));
        }
        // An app without an icon: a dot.
        let dot = Rectangle::new();
        item.add_child(&dot);
        dot.anchors().center_in(Some(&item));
        {
            let status = image.status.clone();
            dot.visible.bind(move || status.get() != ImageStatus::Ready);
        }
        {
            let icon_size = self.icon_size.clone();
            dot.width.bind(move || (icon_size.get() * 0.5) as f32);
        }
        {
            let width = dot.width.clone();
            dot.height.bind(move || width.get());
        }
        {
            let width = dot.width.clone();
            dot.radius.bind(move || width.get() / 2.0);
        }
        {
            let color = self.color.clone();
            dot.color.bind(move || color.get());
        }
        IconSlot {
            key,
            item,
            app,
            _image: image,
            _shader: shader,
            _dot: dot,
        }
    }

    /// The slots' keys and their x (tests).
    #[cfg(test)]
    pub(crate) fn slot_places(&self) -> Vec<(String, f32)> {
        self.slots
            .borrow()
            .iter()
            .map(|slot| (slot.key.clone(), slot.item.x.get()))
            .collect()
    }

    /// The overflow dot's x and whether it shows (tests).
    #[cfg(test)]
    pub(crate) fn dot_place(&self) -> (bool, f32) {
        (self.dot.visible.get(), self.dot.x.get())
    }

    /// Whether a slot shows its fallback dot (tests).
    #[cfg(test)]
    pub(crate) fn slot_shows_dot(&self, key: &str) -> Option<bool> {
        self.slots
            .borrow()
            .iter()
            .find(|slot| slot.key == key)
            .map(|slot| {
                slot._dot.visible.get() && !slot._shader.visible.get() && !slot._image.visible.get()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::screen_profile::ScreenInfo;
    use crate::notifications::notification_store::testing::{arrive, shell, source, source_with};

    #[test]
    fn fit_and_overflow() {
        // iconSize 16: spacing round(4) = 4, a slot 20.
        assert_eq!(fit_of(0.0, 16.0, 4.0), 1);
        assert_eq!(fit_of(50.0, 16.0, 4.0), 2);
        assert_eq!(fit_of(100.0, 16.0, 4.0), 5);
        assert_eq!(fit_of(f64::INFINITY, 16.0, 4.0), 5000);
        let shell = shell();
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let icons = NotificationIcons::new(&shell, profile, 16.0);
        assert!(!icons.item.visible.get());
        assert_eq!(icons.spacing.get(), 4.0);
        // Three apps (the same app twice, one with an icon path).
        arrive(&shell, &source(1, "Mail", 1));
        arrive(
            &shell,
            &source_with(2, "Chat", "/icons/chat.png", "", 2, false),
        );
        arrive(&shell, &source(3, "News", 1));
        arrive(&shell, &source(4, "Mail", 1));
        assert!(icons.item.visible.get());
        let apps = icons.apps.get();
        let keys: Vec<&str> = apps.iter().map(|app| app.key.as_str()).collect();
        assert_eq!(keys, ["name:Mail", "name:News", "file:///icons/chat.png"]);
        assert!(apps[2].critical);
        assert_eq!(icons.item.implicit_height.get(), 16.0);

        icons.max_width.set(0.0);
        assert_eq!(icons.fit.get(), 1);
        assert!(icons.overflow.get());
        assert!(icons.shown.get().is_empty());
        assert_eq!(icons.slot_places(), []);
        assert_eq!(icons.dot_place(), (true, 0.0));
        assert_eq!(icons.item.implicit_width.get(), 16.0 * 0.4);

        icons.max_width.set(50.0);
        assert_eq!(icons.fit.get(), 2);
        assert!(icons.overflow.get());
        assert_eq!(icons.slot_places(), [("name:Mail".to_owned(), 0.0)]);
        assert_eq!(icons.dot_place(), (true, 20.0));
        assert_eq!(icons.item.implicit_width.get(), 20.0 + 16.0 * 0.4);

        icons.max_width.set(100.0);
        assert_eq!(icons.fit.get(), 5);
        assert!(!icons.overflow.get());
        assert_eq!(
            icons.slot_places(),
            [
                ("name:Mail".to_owned(), 0.0),
                ("name:News".to_owned(), 20.0),
                ("file:///icons/chat.png".to_owned(), 40.0)
            ]
        );
        assert!(!icons.dot_place().0);
        assert_eq!(icons.item.implicit_width.get(), 56.0);
        // Without a loaded icon each slot is a dot in the colour.
        assert_eq!(icons.slot_shows_dot("name:Mail"), Some(true));
    }
}
