// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/LockNotifications.qml
// See LICENSES/Apache-2.0.txt.
//
// Notifications on the lock screen, after Android's lock screen minimalism (on by default, SeenNotificationsInteractor
// .kt): only notifications nobody has seen yet are shown as cards, at most two and as many as fit above the lock icon
// (NotificationStackSizeCalculator.kt); the others are up to three app icons on a shelf (res/values/integers.xml,
// max_notif_icons_on_lockscreen).
//
// PORT: a notification is the `LockNotification` struct; `iconSource(icon)` is done by the store already (an entry's
// `icon_source` is an image source or none), so `app_icon` is an `Option<ImageSource>`. The `Column` with a `Repeater`
// of cards is laid out here: `MAX_CARDS` card items and `MAX_SHELF_ICONS` shelf icons, each showing its slot of `cards`
// and `rest` (the Repeaters never make more), stacked as a `Column` stacks its visible children; the `RowLayout`s and
// `ColumnLayout`s of a card and of the shelf are positioned items. `cards.includes` compares the JS objects themselves:
// `rest` skips the places of the cards (the first unseen notifications), so that two notifications alike stay two.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::rc::Rc;

use hypertk::image::ImageSource;
use hypertk::text::Elide;
use hypertk::{Item, Memo, Prop, Rectangle, Text, TextFormat};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::lock::notification_icon::NotificationIcon;
use crate::widgets::icon::{self, MEDIUM, pixel_size};

/// A notification as the lock screen shows it (`{ appName, appIcon, summary, body, seen }`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LockNotification {
    pub app_name: String,
    pub app_icon: Option<ImageSource>,
    pub summary: String,
    pub body: String,
    pub seen: bool,
}

/// `cardHeight` in dp.
pub const CARD_HEIGHT_DP: f64 = 72.0;
/// `shelfHeight` in dp.
pub const SHELF_HEIGHT_DP: f64 = 40.0;
/// `maxCards`.
pub const MAX_CARDS: usize = 2;
/// `maxShelfIcons`.
pub const MAX_SHELF_ICONS: usize = 3;
/// The column's `spacing` in dp.
pub const SPACING_DP: f64 = 8.0;

/// `fitting`: `max(0, floor((room - shelfHeight) / (cardHeight + spacing)))` (logical px).
pub fn fitting(room: f64, card_height: f64, shelf_height: f64, spacing: f64) -> usize {
    let count = ((room - shelf_height) / (card_height + spacing)).floor();
    if count.is_finite() && count > 0.0 {
        count as usize
    } else {
        0
    }
}

/// A card's text: `summary || appName || ""`.
pub(crate) fn card_title(notification: &LockNotification) -> String {
    if !notification.summary.is_empty() {
        notification.summary.clone()
    } else {
        notification.app_name.clone()
    }
}

/// One card of the `Repeater`.
#[allow(
    dead_code,
    reason = "the card's children live as long as the stack; the tests read them"
)]
struct Card {
    rect: Rectangle,
    icon: Rc<NotificationIcon>,
    title: Text,
    body: Text,
}

/// The notifications of the lock screen (`LockNotifications.qml`): the unseen ones as cards, the rest as a shelf.
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct LockNotifications {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `notifications`.
    pub notifications: Prop<Vec<LockNotification>>,
    /// `room`: the height there is for the stack.
    pub room: Prop<f64>,
    /// `unseen`.
    pub unseen: Memo<Vec<LockNotification>>,
    /// `fitting`.
    pub fitting: Memo<usize>,
    /// `cards`: `unseen.slice(0, min(maxCards, fitting))`.
    pub cards: Memo<Vec<LockNotification>>,
    /// `rest`: the notifications that are not cards.
    pub rest: Memo<Vec<LockNotification>>,
    card_items: Vec<Card>,
    shelf: Rectangle,
    shelf_icons: Vec<Rc<NotificationIcon>>,
    more: Text,
}

impl LockNotifications {
    /// The stack on `parent` (its width is the parent's to set: `item.width`).
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, parent: &Item) -> Rc<LockNotifications> {
        let theme = shell.theme.clone();
        let item = Item::new();
        parent.add_child(&item);
        let notifications: Prop<Vec<LockNotification>> = Prop::new(Vec::new());
        let room = Prop::new(0.0);
        let dp = |value: f64| {
            let profile = profile.clone();
            Memo::new(move || profile.dp(value))
        };
        let card_height = dp(CARD_HEIGHT_DP);
        let shelf_height = dp(SHELF_HEIGHT_DP);
        let spacing = dp(SPACING_DP);
        let unseen = {
            let notifications = notifications.clone();
            Memo::new(move || {
                notifications
                    .with(|all| all.iter().filter(|n| !n.seen).cloned().collect::<Vec<_>>())
            })
        };
        let fitting_count = {
            let (room, card_height, shelf_height, spacing) = (
                room.clone(),
                card_height.clone(),
                shelf_height.clone(),
                spacing.clone(),
            );
            Memo::new(move || {
                fitting(
                    room.get(),
                    card_height.get(),
                    shelf_height.get(),
                    spacing.get(),
                )
            })
        };
        let cards = {
            let (unseen, fitting_count) = (unseen.clone(), fitting_count.clone());
            Memo::new(move || {
                let count = MAX_CARDS.min(fitting_count.get());
                unseen.with(|unseen| unseen.iter().take(count).cloned().collect::<Vec<_>>())
            })
        };
        let rest = {
            let (notifications, cards) = (notifications.clone(), cards.clone());
            Memo::new(move || {
                // `!cards.includes(notification)` compares the objects themselves: the cards are the first
                // `cards.length` unseen notifications, so those places are skipped (two notifications alike stay two).
                let mut card_slots = cards.with(Vec::len);
                notifications.with(|all| {
                    all.iter()
                        .filter(|notification| {
                            if !notification.seen && card_slots > 0 {
                                card_slots -= 1;
                                false
                            } else {
                                true
                            }
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
            })
        };
        {
            let notifications = notifications.clone();
            item.visible
                .bind(move || notifications.with(|all| !all.is_empty()));
        }

        let text_of = |size_dp: f64| {
            let text = icon::text(shell);
            {
                let profile = profile.clone();
                text.font_size.bind(move || pixel_size(profile.dp(size_dp)));
            }
            text
        };
        let mut card_items = Vec::new();
        for slot in 0..MAX_CARDS {
            let notification = {
                let cards = cards.clone();
                Memo::new(move || cards.with(|cards| cards.get(slot).cloned()))
            };
            let rect = Rectangle::new();
            item.add_child(&rect);
            {
                let notification = notification.clone();
                rect.visible
                    .bind(move || notification.with(Option::is_some));
            }
            {
                let width = item.width.clone();
                rect.width.bind(move || width.get());
            }
            {
                let card_height = card_height.clone();
                rect.height.bind(move || card_height.get() as f32);
            }
            {
                let profile = profile.clone();
                rect.radius
                    .bind(move || profile.surface_radius(20.0) as f32);
            }
            {
                let theme = theme.clone();
                rect.color.bind(move || theme.surface_container_high.get());
            }
            {
                let (card_height, spacing) = (card_height.clone(), spacing.clone());
                rect.y
                    .bind(move || (slot as f64 * (card_height.get() + spacing.get())) as f32);
            }
            let icon = NotificationIcon::new(shell, &rect);
            {
                let profile = profile.clone();
                icon.size.bind(move || profile.dp(32.0));
            }
            {
                let notification = notification.clone();
                icon.source.bind(move || {
                    notification.with(|n| n.as_ref().and_then(|n| n.app_icon.clone()))
                });
            }
            {
                let profile = profile.clone();
                icon.item.x.bind(move || profile.dp(16.0) as f32);
            }
            {
                let (height, size) = (rect.height.clone(), icon.item.height.clone());
                icon.item.y.bind(move || (height.get() - size.get()) / 2.0);
            }
            let title = text_of(15.0);
            rect.add_child(&title);
            title.font_weight.set(MEDIUM);
            title.elide.set(Elide::End);
            {
                let theme = theme.clone();
                title.color.bind(move || theme.surface_text.get());
            }
            {
                let notification = notification.clone();
                title.text.bind(move || {
                    notification.with(|n| n.as_ref().map(card_title).unwrap_or_default())
                });
            }
            let body = text_of(14.0);
            rect.add_child(&body);
            body.elide.set(Elide::End);
            body.text_format.set(TextFormat::PlainText);
            {
                let theme = theme.clone();
                body.color.bind(move || theme.surface_variant_text.get());
            }
            {
                let notification = notification.clone();
                body.text.bind(move || {
                    notification.with(|n| n.as_ref().map(|n| n.body.clone()).unwrap_or_default())
                });
            }
            {
                let text = body.text.clone();
                body.visible.bind(move || !text.with(String::is_empty));
            }
            // The text column after the icon: 16 dp margins, 12 dp spacing, centred vertically.
            for text in [&title, &body] {
                let (profile, width) = (profile.clone(), rect.width.clone());
                {
                    let profile = profile.clone();
                    text.x.bind(move || profile.dp(16.0 + 32.0 + 12.0) as f32);
                }
                text.width.bind(move || {
                    f32::max(
                        0.0,
                        width.get() - profile.dp(16.0 * 2.0 + 32.0 + 12.0) as f32,
                    )
                });
            }
            let column_height = {
                let (profile, title_height, body_height, body_visible) = (
                    profile.clone(),
                    title.implicit_height.clone(),
                    body.implicit_height.clone(),
                    body.visible.clone(),
                );
                Memo::new(move || {
                    let mut height = f64::from(title_height.get());
                    if body_visible.get() {
                        height += profile.dp(2.0) + f64::from(body_height.get());
                    }
                    height
                })
            };
            {
                let (height, column_height) = (rect.height.clone(), column_height.clone());
                title
                    .y
                    .bind(move || ((f64::from(height.get()) - column_height.get()) / 2.0) as f32);
            }
            {
                let (title_y, title_height, profile) = (
                    title.y.clone(),
                    title.implicit_height.clone(),
                    profile.clone(),
                );
                body.y
                    .bind(move || title_y.get() + title_height.get() + profile.dp(2.0) as f32);
            }
            card_items.push(Card {
                rect,
                icon,
                title,
                body,
            });
        }

        // The shelf: icons of the notifications that did not fit.
        let shelf = Rectangle::new();
        item.add_child(&shelf);
        {
            let rest = rest.clone();
            shelf
                .visible
                .bind(move || rest.with(|rest| !rest.is_empty()));
        }
        {
            let shelf_height = shelf_height.clone();
            shelf.height.bind(move || shelf_height.get() as f32);
        }
        {
            let (height, profile) = (shelf.height.clone(), profile.clone());
            shelf
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let theme = theme.clone();
            shelf.color.bind(move || theme.surface_container_high.get());
        }
        {
            let (cards, card_height, spacing) =
                (cards.clone(), card_height.clone(), spacing.clone());
            shelf.y.bind(move || {
                (cards.with(Vec::len) as f64 * (card_height.get() + spacing.get())) as f32
            });
        }
        // The shelf's Row (`anchors.centerIn: parent`), its icons and count `anchors.verticalCenter`: HyperTK's
        // centring anchors round to whole pixels as Qt's do.
        let shelf_row = Item::new();
        shelf.add_child(&shelf_row);
        shelf_row.anchors().center_in(Some(&shelf));
        let mut shelf_icons = Vec::new();
        for slot in 0..MAX_SHELF_ICONS {
            let icon = NotificationIcon::new(shell, &shelf_row);
            {
                let rest = rest.clone();
                icon.item
                    .visible
                    .bind(move || rest.with(|rest| slot < rest.len()));
            }
            {
                let profile = profile.clone();
                icon.size.bind(move || profile.dp(20.0));
            }
            {
                let rest = rest.clone();
                icon.source.bind(move || {
                    rest.with(|rest| rest.get(slot).and_then(|n| n.app_icon.clone()))
                });
            }
            icon.item
                .anchors()
                .vertical_center(Some(shelf_row.vertical_center()));
            shelf_icons.push(icon);
        }
        let more = text_of(14.0);
        shelf_row.add_child(&more);
        {
            let rest = rest.clone();
            more.visible
                .bind(move || rest.with(|rest| rest.len() > MAX_SHELF_ICONS));
        }
        {
            let rest = rest.clone();
            more.text.bind(move || {
                let count = rest.with(Vec::len);
                format!("+{}", count as i64 - MAX_SHELF_ICONS as i64)
            });
        }
        {
            let theme = theme.clone();
            more.color.bind(move || theme.surface_text.get());
        }
        more.anchors()
            .vertical_center(Some(shelf_row.vertical_center()));
        // The shelf's row: icons and the count 6 dp apart, centred; the shelf 24 dp wider, centred in the stack.
        let row_items: Vec<Item> = shelf_icons
            .iter()
            .map(|icon| icon.item.clone())
            .chain([more.item.clone()])
            .collect();
        let row_width = {
            let (profile, row_items) = (profile.clone(), row_items.clone());
            Memo::new(move || {
                let widths: Vec<f64> = row_items
                    .iter()
                    .filter(|item| item.visible.get())
                    .map(|item| f64::from(item.width.get()))
                    .collect();
                widths.iter().sum::<f64>() + profile.dp(6.0) * widths.len().saturating_sub(1) as f64
            })
        };
        {
            let (profile, row_width) = (profile.clone(), row_width.clone());
            shelf
                .width
                .bind(move || (row_width.get() + profile.dp(24.0)) as f32);
        }
        {
            let row_width = row_width.clone();
            shelf_row.width.bind(move || row_width.get() as f32);
        }
        {
            // A Row is as tall as its tallest visible child.
            let row_items = row_items.clone();
            shelf_row.height.bind(move || {
                row_items
                    .iter()
                    .filter(|item| item.visible.get())
                    .map(|item| item.height.get())
                    .fold(0.0, f32::max)
            });
        }
        // `anchors.horizontalCenter: parent.horizontalCenter`.
        shelf
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        for (slot, row_item) in row_items.iter().enumerate() {
            let (profile, row_items) = (profile.clone(), row_items.clone());
            row_item.x.bind(move || {
                let mut x = 0.0;
                for earlier in &row_items[..slot] {
                    if earlier.visible.get() {
                        x += f64::from(earlier.width.get()) + profile.dp(6.0);
                    }
                }
                x as f32
            });
        }
        // The column's height: its visible children and the spacing between them.
        {
            let (cards, rest, card_height, shelf_height, spacing) = (
                cards.clone(),
                rest.clone(),
                card_height.clone(),
                shelf_height.clone(),
                spacing.clone(),
            );
            item.implicit_height.bind(move || {
                let mut heights: Vec<f64> = vec![card_height.get(); cards.with(Vec::len)];
                if rest.with(|rest| !rest.is_empty()) {
                    heights.push(shelf_height.get());
                }
                (heights.iter().sum::<f64>()
                    + spacing.get() * heights.len().saturating_sub(1) as f64) as f32
            });
        }
        {
            let implicit = item.implicit_height.clone();
            item.height.bind(move || implicit.get());
        }

        Rc::new(LockNotifications {
            item,
            profile,
            notifications,
            room,
            unseen,
            fitting: fitting_count,
            cards,
            rest,
            card_items,
            shelf,
            shelf_icons,
            more,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn notification(n: usize, seen: bool) -> LockNotification {
        LockNotification {
            app_name: format!("App {n}"),
            app_icon: None,
            summary: format!("Summary {n}"),
            body: if n.is_multiple_of(2) {
                format!("Body {n}")
            } else {
                String::new()
            },
            seen,
        }
    }

    fn stack() -> (Shell, Rc<ScreenProfile>, Rc<LockNotifications>) {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 720.0, 1280.0, 1.0));
        let parent = Item::new();
        let stack = LockNotifications::new(&shell, profile.clone(), &parent);
        stack.item.width.set(600.0);
        (shell, profile, stack)
    }

    #[test]
    fn fitting_counts_whole_cards_above_the_shelf() {
        // 72 dp cards, 40 dp shelf, 8 dp spacing at 1 px/dp.
        assert_eq!(fitting(0.0, 72.0, 40.0, 8.0), 0);
        assert_eq!(fitting(119.0, 72.0, 40.0, 8.0), 0);
        assert_eq!(fitting(120.0, 72.0, 40.0, 8.0), 1);
        assert_eq!(fitting(200.0, 72.0, 40.0, 8.0), 2);
        assert_eq!(fitting(1000.0, 72.0, 40.0, 8.0), 12);
        assert_eq!(fitting(-50.0, 72.0, 40.0, 8.0), 0);
        assert_eq!(fitting(f64::NAN, 72.0, 40.0, 8.0), 0);
    }

    #[test]
    fn no_notifications_show_nothing() {
        let (_shell, _profile, stack) = stack();
        assert!(!stack.item.visible.get());
        assert!(stack.cards.get().is_empty());
        assert!(stack.rest.get().is_empty());
        assert_eq!(stack.item.implicit_height.get(), 0.0);
        assert!(!stack.shelf.visible.get());
    }

    #[test]
    fn one_unseen_notification_is_a_card() {
        let (_shell, profile, stack) = stack();
        let card = profile.dp(CARD_HEIGHT_DP);
        let shelf = profile.dp(SHELF_HEIGHT_DP);
        let spacing = profile.dp(SPACING_DP);
        stack.room.set(shelf + card + spacing);
        stack.notifications.set(vec![notification(0, false)]);
        assert!(stack.item.visible.get());
        assert_eq!(stack.fitting.get(), 1);
        assert_eq!(stack.cards.get(), [notification(0, false)]);
        assert!(stack.rest.get().is_empty());
        assert!(stack.card_items[0].rect.visible.get());
        assert!(!stack.card_items[1].rect.visible.get());
        assert_eq!(stack.card_items[0].title.text.get(), "Summary 0");
        assert_eq!(stack.card_items[0].body.text.get(), "Body 0");
        assert!(!stack.shelf.visible.get());
        assert!((f64::from(stack.item.implicit_height.get()) - card).abs() < 1e-3);
        // No room for a card: it goes to the shelf.
        stack.room.set(shelf + card + spacing - 1.0);
        assert_eq!(stack.fitting.get(), 0);
        assert!(stack.cards.get().is_empty());
        assert_eq!(stack.rest.get().len(), 1);
        assert!(stack.shelf.visible.get());
        assert!(!stack.more.visible.get());
        assert!((f64::from(stack.item.implicit_height.get()) - shelf).abs() < 1e-3);
    }

    #[test]
    fn two_notifications_alike_are_two() {
        // An app that sent the same notification twice: two entries of the store, two objects for the QML, of which
        // `cards.includes` finds only the one that is a card. With room for one card the other goes to the shelf.
        let (_shell, profile, stack) = stack();
        let card = profile.dp(CARD_HEIGHT_DP);
        let shelf = profile.dp(SHELF_HEIGHT_DP);
        let spacing = profile.dp(SPACING_DP);
        stack.room.set(shelf + card + spacing);
        stack
            .notifications
            .set(vec![notification(1, false), notification(1, false)]);
        assert_eq!(stack.cards.get(), [notification(1, false)]);
        assert_eq!(stack.rest.get(), [notification(1, false)]);
        assert!(stack.shelf.visible.get());
        // With room for two, both are cards and the shelf is empty.
        stack.room.set(shelf + 2.0 * (card + spacing));
        assert_eq!(stack.cards.get().len(), 2);
        assert!(stack.rest.get().is_empty());
        assert!(!stack.shelf.visible.get());
    }

    #[test]
    fn three_notifications_two_cards_and_a_shelf() {
        let (_shell, profile, stack) = stack();
        let card = profile.dp(CARD_HEIGHT_DP);
        let shelf = profile.dp(SHELF_HEIGHT_DP);
        let spacing = profile.dp(SPACING_DP);
        stack.room.set(1000.0);
        // The second one was seen: the first and the third are the cards.
        stack.notifications.set(vec![
            notification(0, false),
            notification(1, true),
            notification(2, false),
        ]);
        assert_eq!(stack.unseen.get().len(), 2);
        assert_eq!(
            stack.cards.get(),
            [notification(0, false), notification(2, false)]
        );
        assert_eq!(stack.rest.get(), [notification(1, true)]);
        assert!(stack.card_items[1].rect.visible.get());
        assert!((f64::from(stack.card_items[1].rect.y.get()) - (card + spacing)).abs() < 1e-3);
        // A card's title is the summary, else the app's name; an empty body is hidden.
        assert_eq!(
            card_title(&LockNotification {
                summary: String::new(),
                ..notification(5, false)
            }),
            "App 5"
        );
        assert!((f64::from(stack.shelf.y.get()) - 2.0 * (card + spacing)).abs() < 1e-3);
        assert!(stack.shelf_icons[0].item.visible.get());
        assert!(!stack.shelf_icons[1].item.visible.get());
        assert!(
            (f64::from(stack.item.implicit_height.get()) - (2.0 * card + shelf + 2.0 * spacing))
                .abs()
                < 1e-3
        );
    }

    #[test]
    fn six_notifications_overflow_the_shelf() {
        let (_shell, profile, stack) = stack();
        let card = profile.dp(CARD_HEIGHT_DP);
        let shelf = profile.dp(SHELF_HEIGHT_DP);
        let spacing = profile.dp(SPACING_DP);
        // Room for one card only.
        stack.room.set(shelf + card + spacing + 10.0);
        stack
            .notifications
            .set((0..6).map(|n| notification(n, false)).collect());
        assert_eq!(stack.fitting.get(), 1);
        assert_eq!(stack.cards.get().len(), 1);
        assert_eq!(stack.rest.get().len(), 5);
        assert!(stack.shelf_icons.iter().all(|icon| icon.item.visible.get()));
        assert!(stack.more.visible.get());
        assert_eq!(stack.more.text.get(), "+2");
        // The shelf is centred (as Qt's anchors centre it) and 24 dp wider than its row.
        let shelf_width = f64::from(stack.shelf.width.get());
        assert_eq!(
            stack.shelf.x.get(),
            qt_centred(600.0, stack.shelf.width.get())
        );
        assert!(shelf_width >= 3.0 * profile.dp(20.0) + 2.0 * profile.dp(6.0) + profile.dp(24.0));
        assert!((f64::from(stack.shelf.radius.get()) - shelf / 2.0).abs() < 1e-3);
    }

    /// Where an item of `size` stands when Qt's centring anchors centre it in its parent of `target`
    /// (`anchors.alignWhenCentered`, true by default: a size whose whole part is odd is centred at
    /// `(size + 1) / 2`, then the position is rounded; HyperTK's docs/api/hypertk.md, observed with Qt 6).
    fn qt_centred(target: f32, size: f32) -> f32 {
        let centre = |size: f32| {
            if (size.trunc() as i64) % 2 != 0 {
                (size + 1.0) / 2.0
            } else {
                size / 2.0
            }
        };
        (centre(target) - centre(size)).round()
    }

    #[test]
    fn the_shelfs_row_is_centred_on_whole_pixels_as_qts_anchors_centre_it() {
        // LockNotifications.qml: the shelf `anchors.horizontalCenter`, its Row `anchors.centerIn: parent`, the
        // icons and the count `anchors.verticalCenter: parent.verticalCenter`. Across densities and scales some of
        // these centres fall between pixels; Qt's anchors put them on whole pixels.
        let mut between_pixels = 0;
        for (diagonal, scale) in [
            (6.5, 1.0),
            (8.0, 1.0),
            (13.3, 1.0),
            (6.5, 1.5),
            (13.3, 1.5),
            (27.0, 1.5),
        ] {
            let shell = ShellContext::headless(HeadlessOptions {
                displays: Some(format!(r#"{{"HEADLESS-1": {{"diagonal": {diagonal}}}}}"#)),
                ..HeadlessOptions::default()
            });
            let profile = ScreenProfile::new(
                &shell,
                ScreenInfo::fixed("HEADLESS-1", 720.0, 1280.0, scale),
            );
            let parent = Item::new();
            let stack = LockNotifications::new(&shell, profile.clone(), &parent);
            stack.item.width.set(601.0);
            stack
                .room
                .set(profile.dp(SHELF_HEIGHT_DP) + profile.dp(CARD_HEIGHT_DP) + 20.0);
            stack
                .notifications
                .set((0..6).map(|n| notification(n, false)).collect());
            let case = format!("{diagonal} inches at scale {scale}");
            assert!(stack.more.visible.get(), "{case}");
            let shelf = &stack.shelf;
            let row = stack.shelf_icons[0].item.parent().expect("the row");
            assert!(
                row != *shelf.as_ref(),
                "the icons stand in a Row inside the shelf"
            );
            let (more, icon) = (&stack.more, &stack.shelf_icons[0].item);
            let row_height = icon.height.get().max(more.implicit_height.get());
            assert_eq!(row.height.get(), row_height, "{case}");
            let (shelf_width, shelf_height) = (shelf.width.get(), shelf.height.get());
            assert_eq!(shelf.x.get(), qt_centred(601.0, shelf_width), "{case}");
            assert_eq!(
                row.x.get(),
                qt_centred(shelf_width, row.width.get()),
                "{case}"
            );
            assert_eq!(row.y.get(), qt_centred(shelf_height, row_height), "{case}");
            assert_eq!(
                icon.y.get(),
                qt_centred(row_height, icon.height.get()),
                "{case}"
            );
            assert_eq!(
                more.y.get(),
                qt_centred(row_height, more.implicit_height.get()),
                "{case}"
            );
            for exact in [
                (601.0 - shelf_width) / 2.0,
                (shelf_width - row.width.get()) / 2.0,
                (shelf_height - row_height) / 2.0,
                (row_height - more.implicit_height.get()) / 2.0,
            ] {
                if exact.fract() != 0.0 {
                    between_pixels += 1;
                }
            }
        }
        assert!(between_pixels > 0, "some centre falls between pixels");
    }
}
