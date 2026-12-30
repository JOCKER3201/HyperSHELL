// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationGroupHeader.qml
// See LICENSES/Apache-2.0.txt.
//
// The first row of a group as Android's group summary shows it (AOSP SystemUI, as the QML file says).
//
// PORT: the QML root is a SwipeRow: `row` is it. `iconSource !== ""` is `icon_source.is_some()` (an icon text no image
// can load shows the symbol, as the QML's failed image does).
//
// Owner: p2-notifications.

use std::rc::Rc;

use hypertk::focus::is_press;
use hypertk::image::ImageSource;
use hypertk::input::{KeyEvent, Keysym};
use hypertk::text::Elide;
use hypertk::{Column, Item, Memo, Prop, Rectangle, Signal, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::notifications::notification_card::app_icon;
use crate::notifications::notification_group::NotificationGroup;
use crate::notifications::notification_store::NotificationStore;
use crate::notifications::swipe_row::SwipeRow;
use crate::widgets::icon::{self, Icon};

/// A group's header row: the app, how many, the pill that expands the group; swiping it dismisses the group.
pub struct NotificationGroupHeader {
    pub item: Item,
    pub row: Rc<SwipeRow>,
    /// `group`.
    pub group: Prop<Option<Rc<NotificationGroup>>>,
    /// `expanded`.
    pub expanded: Prop<bool>,
    /// `critical`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub critical: Memo<bool>,
    /// `label`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub label: Memo<String>,
    /// `count`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub count: Memo<usize>,
    /// `toggled`.
    pub toggled: Signal<()>,
    store: Rc<NotificationStore>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the item; the tests read it")
    )]
    name_text: Text,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the item; the tests read it")
    )]
    count_text: Text,
    /// Elements kept with the row.
    _parts: Vec<Box<dyn std::any::Any>>,
}

impl NotificationGroupHeader {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<NotificationGroupHeader> {
        let theme = shell.theme.clone();
        let store = shell.notification_store();
        let row = SwipeRow::new(shell, profile.clone());
        let item = row.item.clone();
        item.set_debug_name("NotificationGroupHeader");
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let group: Prop<Option<Rc<NotificationGroup>>> = Prop::new(None);
        let expanded = Prop::new(false);
        let margin = {
            let dp = dp.clone();
            Memo::new(move || dp(16.0))
        };
        let critical = {
            let group = group.clone();
            Memo::new(move || group.get().is_some_and(|group| group.critical.get()))
        };
        let label = {
            let group = group.clone();
            Memo::new(move || {
                group
                    .get()
                    .map(|group| group.label.get())
                    .unwrap_or_default()
            })
        };
        let icon_source: Memo<Option<ImageSource>> = {
            let group = group.clone();
            Memo::new(move || group.get().and_then(|group| group.icon_source.get()))
        };
        let count = {
            let group = group.clone();
            Memo::new(move || group.get().map_or(0, |group| group.count.get()))
        };
        {
            let dp = dp.clone();
            row.content_height.bind(move || dp(72.0));
        }
        {
            let (focus, pointer_focus) = (item.active_focus(), row.pointer_focus.clone());
            row.focus_ring
                .bind(move || focus.get() && !pointer_focus.get());
        }
        item.active_focus_on_tab().set(true);
        let mut parts: Vec<Box<dyn std::any::Any>> = Vec::new();

        let circle = Rectangle::new();
        row.content.add_child(&circle);
        {
            let margin = margin.clone();
            circle.x.bind(move || margin.get() as f32);
        }
        circle
            .anchors()
            .vertical_center(Some(row.content.vertical_center()));
        {
            let dp = dp.clone();
            circle.width.bind(move || dp(40.0) as f32);
        }
        {
            let width = circle.width.clone();
            circle.height.bind(move || width.get());
        }
        {
            let width = circle.width.clone();
            circle.radius.bind(move || width.get() / 2.0);
        }
        {
            let (theme, critical) = (theme.clone(), critical.clone());
            circle.color.bind(move || {
                if critical.get() {
                    Theme::with_alpha(theme.error.get(), 0.25)
                } else {
                    theme.surface_container_highest.get()
                }
            });
        }
        let (image, fallback) = app_icon(shell, &profile, &circle, icon_source, critical.clone());
        parts.push(Box::new(image));
        parts.push(Box::new(fallback));

        // The pill: how many, and the chevron.
        let pill = Rectangle::new();
        // `Row { spacing: dp(2) }` with both children centred vertically, laid out here: HyperTK's `Row` sets its
        // children's `y`, which would replace their centring anchors.
        let pill_row = Item::new();
        let pill_count = icon::text(shell);
        {
            let dp = dp.clone();
            pill_count
                .font_size
                .bind(move || icon::pixel_size(dp(12.0)));
        }
        pill_count.font_weight.set(icon::MEDIUM);
        {
            let count = count.clone();
            pill_count.text.bind(move || count.get().to_string());
        }
        {
            let theme = theme.clone();
            pill_count
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        let chevron = Icon::new(shell);
        {
            let expanded = expanded.clone();
            chevron.name.bind(move || {
                if expanded.get() {
                    "expand_less"
                } else {
                    "expand_more"
                }
                .to_owned()
            });
        }
        {
            let dp = dp.clone();
            chevron.size.bind(move || dp(16.0));
        }
        {
            let theme = theme.clone();
            chevron.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let (count_width, dp) = (pill_count.width.clone(), dp.clone());
            chevron
                .item
                .x
                .bind(move || count_width.get() + dp(2.0) as f32);
        }
        {
            let (count_width, chevron_width, dp) = (
                pill_count.width.clone(),
                chevron.item.width.clone(),
                dp.clone(),
            );
            pill_row
                .implicit_width
                .bind(move || count_width.get() + dp(2.0) as f32 + chevron_width.get());
        }
        {
            let (count_height, chevron_height) =
                (pill_count.height.clone(), chevron.item.height.clone());
            pill_row
                .implicit_height
                .bind(move || count_height.get().max(chevron_height.get()));
        }
        pill_row.add_child(&pill_count);
        pill_row.add_child(&chevron.item);
        pill_count
            .anchors()
            .vertical_center(Some(pill_row.vertical_center()));
        chevron
            .item
            .anchors()
            .vertical_center(Some(pill_row.vertical_center()));
        pill.add_child(&pill_row);
        pill_row.anchors().center_in(Some(&pill.item));
        {
            let (width, margin, button_space, pill_width) = (
                item.width.clone(),
                margin.clone(),
                row.button_space.clone(),
                pill.width.clone(),
            );
            pill.x.bind(move || {
                width.get() - margin.get() as f32 - button_space.get() as f32 - pill_width.get()
            });
        }
        row.content.add_child(&pill);
        pill.anchors()
            .vertical_center(Some(row.content.vertical_center()));
        {
            let (width, dp) = (pill_row.width.clone(), dp.clone());
            pill.width.bind(move || width.get() + dp(16.0) as f32);
        }
        {
            let dp = dp.clone();
            pill.height.bind(move || dp(24.0) as f32);
        }
        {
            let (height, profile) = (pill.height.clone(), profile.clone());
            pill.radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let theme = theme.clone();
            pill.color
                .bind(move || theme.surface_container_highest.get());
        }

        let names = Column::new();
        {
            let dp = dp.clone();
            names.x.bind(move || dp(72.0) as f32);
        }
        row.content.add_child(&names);
        names
            .anchors()
            .vertical_center(Some(row.content.vertical_center()));
        {
            let (width, x, pill_width, margin, button_space) = (
                item.width.clone(),
                names.x.clone(),
                pill.width.clone(),
                margin.clone(),
                row.button_space.clone(),
            );
            names.width.bind(move || {
                width.get()
                    - x.get()
                    - pill_width.get()
                    - 2.0 * margin.get() as f32
                    - button_space.get() as f32
            });
        }
        let name_text = icon::text(shell);
        {
            let width = names.width.clone();
            name_text.width.bind(move || width.get());
        }
        name_text.elide.set(Elide::End);
        {
            let label = label.clone();
            name_text.text.bind(move || label.get());
        }
        {
            let theme = theme.clone();
            name_text.color.bind(move || theme.surface_text.get());
        }
        {
            let dp = dp.clone();
            name_text.font_size.bind(move || icon::pixel_size(dp(14.0)));
        }
        name_text.font_weight.set(icon::MEDIUM);
        names.add_child(&name_text);
        let count_text = icon::text(shell);
        {
            let width = names.width.clone();
            count_text.width.bind(move || width.get());
        }
        count_text.elide.set(Elide::End);
        {
            let count = count.clone();
            count_text
                .text
                .bind(move || format!("{} notifications", count.get()));
        }
        {
            let theme = theme.clone();
            count_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let dp = dp.clone();
            count_text
                .font_size
                .bind(move || icon::pixel_size(dp(12.0)));
        }
        names.add_child(&count_text);
        parts.push(Box::new(circle));
        parts.push(Box::new(pill));
        parts.push(Box::new(pill_row));
        parts.push(Box::new(pill_count));
        parts.push(Box::new(chevron));
        parts.push(Box::new(names));

        let header = Rc::new(NotificationGroupHeader {
            item,
            row,
            group,
            expanded,
            critical,
            label,
            count,
            toggled: Signal::new(),
            store,
            name_text,
            count_text,
            _parts: parts,
        });
        header.connect();
        header
    }

    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak = Rc::downgrade(self);
        scope.add(self.row.tapped.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(header) = weak.upgrade() {
                    header.item.force_active_focus();
                    header.toggled.emit(());
                }
            }
        }));
        scope.add(self.row.middle_clicked.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(header) = weak.upgrade() {
                    header.dismiss_group();
                }
            }
        }));
        scope.add(self.row.dismissed.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(header) = weak.upgrade() {
                    header.dismiss_group();
                }
            }
        }));
        scope.add(self.item.on_key(move |event: &KeyEvent| {
            weak.upgrade().is_some_and(|header| header.on_key(event))
        }));
    }

    /// `NotificationStore.dismissGroup(group)`.
    fn dismiss_group(&self) {
        let entries = self
            .group
            .get_untracked()
            .map(|group| group.entries.get_untracked())
            .unwrap_or_default();
        self.store.dismiss_group(&entries);
    }

    /// `Keys.onPressed`.
    fn on_key(&self, event: &KeyEvent) -> bool {
        if !is_press(event) {
            return false;
        }
        let key = event.keysym;
        let expanded = self.expanded.get_untracked();
        if key == Keysym::RETURN
            || key == Keysym::KP_ENTER
            || key == Keysym::SPACE
            || (key == Keysym::RIGHT && !expanded)
            || (key == Keysym::LEFT && expanded)
        {
            self.toggled.emit(());
        } else if key == Keysym::DELETE || key == Keysym::BACKSPACE {
            self.row.dismiss(1);
        } else {
            return false;
        }
        true
    }

    /// The two lines' texts (tests).
    #[cfg(test)]
    pub(crate) fn lines(&self) -> (String, String) {
        (self.name_text.text.get(), self.count_text.text.get())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::notifications::notification_store::set_clock;
    use crate::notifications::notification_store::testing::{T0, arrive, source};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn the_header_of_a_group() {
        set_clock(T0);
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let header = NotificationGroupHeader::new(&shell, profile.clone());
        header.item.width.set(412.0);
        window.content_item().add_child(&header.item);
        assert_eq!(header.count.get(), 0);
        assert_eq!(header.row.content_height.get(), profile.dp(72.0));
        let store = shell.notification_store();
        let a = source(1, "Mail", 1);
        let b = source(2, "Mail", 2);
        arrive(&shell, &a);
        arrive(&shell, &b);
        let group = store.groups.get()[0].clone();
        header.group.set(Some(group));
        assert_eq!(header.count.get(), 2);
        assert!(header.critical.get());
        assert_eq!(header.label.get(), "Mail");
        assert_eq!(
            header.lines(),
            ("Mail".to_owned(), "2 notifications".to_owned())
        );
        // Keys: Return, Space, Right (collapsed), Left (expanded) toggle; Delete dismisses the group.
        let toggles = Rc::new(Cell::new(0));
        {
            let toggles = toggles.clone();
            header
                .toggled
                .connect(move |_| toggles.set(toggles.get() + 1))
                .detach();
        }
        header.item.force_active_focus();
        window.frame(ms(10));
        window.press_key(Keysym::RETURN, 0, None, ms(100));
        window.press_key(Keysym::SPACE, 0, Some(" "), ms(200));
        window.press_key(Keysym::RIGHT, 0, None, ms(300));
        window.press_key(Keysym::LEFT, 0, None, ms(400));
        assert_eq!(toggles.get(), 3, "Left does nothing while collapsed");
        header.expanded.set(true);
        window.press_key(Keysym::RIGHT, 0, None, ms(500));
        window.press_key(Keysym::LEFT, 0, None, ms(600));
        assert_eq!(toggles.get(), 4);
        window.press_key(Keysym::DELETE, 0, None, ms(700));
        window.frames(ms(800), ms(1600), ms(16));
        assert_eq!(a.recorded(), ["dismiss"]);
        assert_eq!(b.recorded(), ["dismiss"]);
    }
}
