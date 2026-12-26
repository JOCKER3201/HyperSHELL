// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/NotificationsArea.qml
// See LICENSES/Apache-2.0.txt.
//
// The notifications in the shade: the Notifications module's list (Modules/Notifications/NotificationList.qml, as tall
// as its rows, with its own "no notifications" and "Clear all"), scrolling here when it is taller than
// `available_height`.
//
// PORT: the Notifications module's list is always in this build: the OptionalLoader always loads it and the "No
// notifications" placeholder of this file never shows (it is kept, unused, as the QML's fallback). The Flickable's
// `acceptedButtons: Qt.NoButton` (a finger flicks it, a mouse scrolls it with the wheel) is `drag_devices` = touch.
//
// Owner: p2-shade.

use std::rc::Rc;

use hypertk::core::geom::Insets;
use hypertk::input::DeviceSet;
use hypertk::{BoundsBehavior, Column, Flickable, Item, Memo, Prop, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::notifications::notification_list::NotificationList;
use crate::shade::optional_loader::OptionalLoader;
use crate::widgets::icon::{self, Icon};

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The notifications in the shade: the list, scrolling when taller than `available_height`.
#[allow(
    dead_code,
    reason = "members of NotificationsArea.qml's interface, read by the shade and the tests"
)]
pub struct NotificationsArea {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `availableHeight`.
    pub available_height: Prop<f64>,
    /// `list`.
    pub list: Option<Rc<NotificationList>>,
    /// `listHeight`.
    pub list_height: Memo<f64>,
    scroll: Flickable,
    placeholder: Placeholder,
}

/// The quiet "No notifications" shown without the Notifications module (never in this build).
#[allow(dead_code, reason = "the QML's fallback, kept unused")]
struct Placeholder {
    column: Column,
    icon: Rc<Icon>,
    text: Text,
}

impl NotificationsArea {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<NotificationsArea> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let available_height = {
            let profile = profile.clone();
            Prop::bound(move || profile.dp(400.0))
        };
        let loader = OptionalLoader::new(|| NotificationList::new(shell, profile.clone()));
        let list = loader.item;
        let list_height = {
            let height = list.as_ref().map(|list| list.item.implicit_height.clone());
            Memo::new(move || {
                height
                    .as_ref()
                    .map_or(0.0, |height| f64::from(height.get()))
            })
        };

        let scroll = Flickable::new();
        item.add_child(&scroll.item);
        // A finger flicks it; a mouse scrolls it with the wheel (a drag is a touch's).
        scroll.drag_devices.set(DeviceSet::TOUCH);
        scroll.item.visible.set(list.is_some());
        {
            let width = item.width.clone();
            scroll.item.width.bind(move || width.get());
        }
        {
            let height = item.height.clone();
            scroll.item.height.bind(move || height.get());
        }
        {
            let width = scroll.item.width.clone();
            scroll.content_width.bind(move || width.get());
        }
        {
            let (content, height) = (scroll.content_height.clone(), scroll.item.height.clone());
            scroll
                .interactive
                .bind(move || content.get() > height.get());
        }
        scroll.bounds_behavior.set(BoundsBehavior::StopAtBounds);
        scroll.item.clip.set(true);
        if let Some(list) = &list {
            scroll.add_content(&list.item);
            let width = scroll.item.width.clone();
            list.item.width.bind(move || width.get());
            let height = list.item.implicit_height.clone();
            list.item.height.bind(move || height.get());
            let list_height = list.item.height.clone();
            scroll.content_height.bind(move || list_height.get());
        }

        let column = Column::new();
        item.add_child(&column);
        column.visible.set(list.is_none());
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        cloned!(profile => column.padding.bind(move || {
            let pad = profile.dp(24.0) as f32;
            Insets {
                left: 0.0,
                top: pad,
                right: 0.0,
                bottom: pad,
            }
        }));
        cloned!(profile => column.spacing.bind(move || profile.dp(8.0) as f32));
        let placeholder_icon = Icon::new(shell);
        column.add_child(&placeholder_icon.item);
        placeholder_icon
            .item
            .anchors()
            .horizontal_center(Some(column.horizontal_center()));
        placeholder_icon.name.set("notifications_off".to_owned());
        cloned!(profile => placeholder_icon.size.bind(move || profile.dp(32.0)));
        cloned!(theme => placeholder_icon.color.bind(move || theme.surface_variant_text.get()));
        let placeholder_text = icon::text(shell);
        column.add_child(&placeholder_text);
        placeholder_text
            .anchors()
            .horizontal_center(Some(column.horizontal_center()));
        placeholder_text.text.set("No notifications".to_owned());
        cloned!(theme => placeholder_text.color.bind(move || theme.surface_variant_text.get()));
        cloned!(profile => placeholder_text.font_size.bind(move || icon::pixel_size(profile.dp(14.0))));

        {
            let (present, list_height, available, placeholder) = (
                list.is_some(),
                list_height.clone(),
                available_height.clone(),
                column.implicit_height.clone(),
            );
            item.implicit_height.bind(move || {
                if present {
                    list_height.get().min(available.get()).max(0.0) as f32
                } else {
                    placeholder.get()
                }
            });
        }

        Rc::new(NotificationsArea {
            item,
            profile,
            available_height,
            list,
            list_height,
            scroll,
            placeholder: Placeholder {
                column,
                icon: placeholder_icon,
                text: placeholder_text,
            },
        })
    }

    /// The flickable holding the list.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn scroll(&self) -> &Flickable {
        &self.scroll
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

    #[test]
    fn the_area_is_as_tall_as_the_list_up_to_the_room_and_scrolls_past_it() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("DP-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let area = NotificationsArea::new(&shell, profile.clone());
        window.content_item().add_child(&area.item);
        area.item.width.set(500.0);
        window.frame(Duration::from_millis(16));
        let list = area.list.as_ref().expect("the list is always loaded");
        assert!(
            !area.placeholder.column.visible.get(),
            "the placeholder never shows"
        );
        assert_eq!(
            area.available_height.get(),
            profile.dp(400.0),
            "dp(400) by default"
        );
        let list_height = area.list_height.get();
        assert_eq!(list_height, f64::from(list.item.implicit_height.get()));
        assert!(list_height > 0.0, "the list's own \"No notifications\" row");
        assert_eq!(
            f64::from(area.item.implicit_height.get()),
            list_height.min(area.available_height.get())
        );
        assert_eq!(list.item.width.get(), 500.0, "as wide as the area");
        assert!(!area.scroll().interactive.get(), "it fits");
        // Less room than the list needs: the area takes the room, and the list scrolls in it.
        area.available_height.set(list_height / 2.0);
        window.frame(Duration::from_millis(32));
        assert_eq!(
            f64::from(area.item.implicit_height.get()),
            list_height / 2.0
        );
        assert!(area.scroll().interactive.get());
        assert!(area.scroll().item.clip.get());
        area.available_height.set(-10.0);
        assert_eq!(area.item.implicit_height.get(), 0.0, "never below 0");
    }
}
