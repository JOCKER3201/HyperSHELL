// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationCard.qml
// See LICENSES/Apache-2.0.txt.
//
// One notification as Android's notification row shows it; sizes are Android's (AOSP frameworks/base
// core/res/res/values/dimens.xml), as the QML file says.
//
// PORT: the QML root is a SwipeRow: `row` is it (its item is the card's item). The `Repeater` of the actions makes its
// buttons again whenever `actions` changes (a Repeater over a JS array). `Qt.openUrlExternally(link)` of a link in the
// text is the default application of `x-scheme-handler/<scheme>` (hypertk-svc-desktop's mimeapps over the shell's
// desktop entries, launched with the URL), else `xdg-open URL` (docs/SHELL.md, "Native replacements").
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 4.3).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use hyper_shell_logic::notifications::notification_model::{self as model, Age, AgeUnit};
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Point, Size};
use hypertk::focus::is_press;
use hypertk::image::ImageSource;
use hypertk::input::{DeviceSet, KeyEvent, Keysym};
use hypertk::text::{Elide, Wrap};
use hypertk::{
    Anim, Behavior, Column, Flow, GesturePolicy, HoverHandler, Image, ImageStatus, Item, Memo,
    Prop, Rectangle, Signal, TapHandler, Text, TextFormat,
};

use crate::context::{Shell, ShellContext};
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::{MenuItem, MenuSource};
use crate::core::theme::Theme;
use crate::notifications::notification_entry::NotificationEntry;
use crate::notifications::notification_menu;
use crate::notifications::notification_store::NotificationStore;
use crate::notifications::rounded_image::RoundedImage;
use crate::notifications::swipe_row::SwipeRow;
use crate::services::notifications::NotificationAction;
use crate::widgets::icon::{self, Icon};

/// One notification as a card: the app's icon, the summary, the time, the body, a picture, the actions; a tap opens
/// it, a swipe dismisses it, a long press or a right click opens its menu (through `ShellState::request_item_menu`,
/// host "shade" or "headsUp").
pub struct NotificationCard {
    pub item: Item,
    /// The SwipeRow the card is.
    pub row: Rc<SwipeRow>,
    /// `entry`.
    pub entry: Prop<Option<Rc<NotificationEntry>>>,
    /// `grouped`.
    pub grouped: Prop<bool>,
    /// `expanded`.
    pub expanded: Prop<bool>,
    /// `headsUp`: the look of a pop-up: the actions show without expanding, and there is no expand pill; a pull down on
    /// it opens the shade (`swipeDownEnabled`).
    pub heads_up: Prop<bool>,
    /// `summary`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub summary: Memo<String>,
    /// `body`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub body: Memo<String>,
    /// `label`.
    pub label: Memo<String>,
    /// `actions`.
    pub actions: Memo<Vec<NotificationAction>>,
    /// `critical`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub critical: Memo<bool>,
    /// `age`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub age: Memo<Age>,
    /// `ageText`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub age_text: Memo<String>,
    /// `expandable`.
    pub expandable: Memo<bool>,
    /// `showActions`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub show_actions: Memo<bool>,
    /// `activated`.
    pub activated: Signal<()>,
    shell: Weak<ShellContext>,
    store: Rc<NotificationStore>,
    profile: Rc<ScreenProfile>,
    /// `showPicture`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    show_picture: Memo<bool>,
    /// `showThumb`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    show_thumb: Memo<bool>,
    /// `hasImage`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    has_image: Memo<bool>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    header_text: Text,
    body_text: Text,
    /// `bodyProbe` (its line count decides `expandable`).
    _body_probe: Text,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    summary_text: Text,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    pill: Rectangle,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    thumb: Rc<RoundedImage>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the card; the tests read it")
    )]
    picture: Rc<RoundedImage>,
    action_row: Flow,
    /// The action buttons (the Repeater's delegates).
    buttons: RefCell<Vec<ActionButton>>,
    /// Elements, handlers and Behaviors kept with the card.
    _parts: Vec<Box<dyn std::any::Any>>,
}

impl PartialEq for NotificationCard {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

/// One button of the actions (a delegate of the Repeater).
struct ActionButton {
    rectangle: Rectangle,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the button; the tests read it")
    )]
    tap: TapHandler,
    _hover: HoverHandler,
    _label: Text,
}

/// A `Text` of the card: the shell's font, `font.pixelSize` of a dp size.
fn card_text(shell: &Shell, profile: &Rc<ScreenProfile>, size_dp: f64, medium: bool) -> Text {
    let text = icon::text(shell);
    let profile = profile.clone();
    text.font_size
        .bind(move || icon::pixel_size(profile.dp(size_dp)));
    if medium {
        text.font_weight.set(icon::MEDIUM);
    }
    text
}

/// `ageText`: "now", "5m", "3h", "2d".
pub(crate) fn age_text(age: Age) -> String {
    match age.unit {
        AgeUnit::Now => "now".to_owned(),
        AgeUnit::Minutes => format!("{}m", age.value),
        AgeUnit::Hours => format!("{}h", age.value),
        AgeUnit::Days => format!("{}d", age.value),
    }
}

impl NotificationCard {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<NotificationCard> {
        let theme = shell.theme.clone();
        let store = shell.notification_store();
        let row = SwipeRow::new(shell, profile.clone());
        let item = row.item.clone();
        item.set_debug_name("NotificationCard");
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let mut parts: Vec<Box<dyn std::any::Any>> = Vec::new();

        let entry: Prop<Option<Rc<NotificationEntry>>> = Prop::new(None);
        let grouped = Prop::new(false);
        let expanded = Prop::new(false);
        let heads_up = Prop::new(false);

        // What the notification says, empty while the entry is going away.
        let summary = {
            let entry = entry.clone();
            Memo::new(move || {
                entry
                    .get()
                    .map(|entry| entry.summary.get())
                    .unwrap_or_default()
            })
        };
        let body = {
            let entry = entry.clone();
            Memo::new(move || {
                entry
                    .get()
                    .map(|entry| entry.body.get())
                    .unwrap_or_default()
            })
        };
        let label = {
            let entry = entry.clone();
            Memo::new(move || {
                entry
                    .get()
                    .map(|entry| entry.label.get())
                    .unwrap_or_default()
            })
        };
        let icon_source: Memo<Option<ImageSource>> = {
            let entry = entry.clone();
            Memo::new(move || entry.get().and_then(|entry| entry.icon_source.get()))
        };
        let image_source: Memo<Option<ImageSource>> = {
            let entry = entry.clone();
            Memo::new(move || entry.get().and_then(|entry| entry.image_source.get()))
        };
        let actions = {
            let entry = entry.clone();
            Memo::new(move || {
                entry
                    .get()
                    .map(|entry| entry.actions.get())
                    .unwrap_or_default()
            })
        };
        let margin = {
            let dp = dp.clone();
            Memo::new(move || dp(16.0))
        };
        let text_start = {
            let dp = dp.clone();
            Memo::new(move || dp(72.0))
        };
        let padding = {
            let dp = dp.clone();
            Memo::new(move || dp(12.0))
        };
        let critical = {
            let entry = entry.clone();
            Memo::new(move || entry.get().is_some_and(|entry| entry.urgency.get() == 2))
        };
        let age = {
            let (entry, now) = (entry.clone(), store.now.clone());
            Memo::new(move || {
                let time = entry.get().map_or(0.0, |entry| entry.time.get());
                model::age(now.get() - time)
            })
        };
        let age_text_memo = {
            let age = age.clone();
            Memo::new(move || age_text(age.get()))
        };

        let thumb = RoundedImage::new();
        let has_image = {
            let (image_source, status) = (image_source.clone(), thumb.status.clone());
            Memo::new(move || image_source.get().is_some() && status.get() == ImageStatus::Ready)
        };
        let big_picture = {
            let (has_image, aspect) = (has_image.clone(), thumb.aspect.clone());
            Memo::new(move || has_image.get() && model::is_big_picture(aspect.get()))
        };

        let row_width = {
            let width = item.width.clone();
            Memo::new(move || f64::from(width.get()))
        };

        // The texts, with the probe that tells whether expanding shows more of the text.
        let summary_text = card_text(shell, &profile, 14.0, true);
        let body_text = card_text(shell, &profile, 14.0, false);
        let body_probe = card_text(shell, &profile, 14.0, false);
        let expandable = {
            let (heads_up, actions, line_count, big_picture) = (
                heads_up.clone(),
                actions.clone(),
                body_probe.line_count.clone(),
                big_picture.clone(),
            );
            Memo::new(move || {
                !heads_up.get()
                    && (!actions.with(Vec::is_empty) || line_count.get() > 1 || big_picture.get())
            })
        };
        let show_actions = {
            let (actions, expanded, heads_up) =
                (actions.clone(), expanded.clone(), heads_up.clone());
            Memo::new(move || !actions.with(Vec::is_empty) && (expanded.get() || heads_up.get()))
        };
        let show_picture = {
            let (big_picture, expanded) = (big_picture.clone(), expanded.clone());
            Memo::new(move || big_picture.get() && expanded.get())
        };
        let show_thumb = {
            let (has_image, show_picture) = (has_image.clone(), show_picture.clone());
            Memo::new(move || has_image.get() && !show_picture.get())
        };

        // The app's icon, in a circle that is tinted red for a critical notification.
        let circle = Rectangle::new();
        {
            let grouped = grouped.clone();
            circle.visible.bind(move || !grouped.get());
        }
        {
            let margin = margin.clone();
            circle.x.bind(move || margin.get() as f32);
        }
        {
            let (padding, dp) = (padding.clone(), dp.clone());
            circle.y.bind(move || (padding.get() + dp(2.0)) as f32);
        }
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
        let (app_icon, fallback) = app_icon(
            shell,
            &profile,
            &circle,
            icon_source.clone(),
            critical.clone(),
        );
        parts.push(Box::new(app_icon));
        parts.push(Box::new(fallback));
        row.content.add_child(&circle);

        let stack = Column::new();
        {
            let padding = padding.clone();
            stack.y.bind(move || padding.get() as f32);
        }
        {
            let width = item.width.clone();
            stack.width.bind(move || width.get());
        }

        // The header: app name and time, and the expand pill.
        let header = Item::new();
        {
            let width = stack.width.clone();
            header.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            header.height.bind(move || dp(20.0) as f32);
        }
        let header_text = card_text(shell, &profile, 12.0, true);
        let pill = Rectangle::new();
        {
            let text_start = text_start.clone();
            header_text.x.bind(move || text_start.get() as f32);
        }
        {
            let (row_width, x, margin, button_space, pill_visible, pill_width, dp) = (
                row_width.clone(),
                header_text.x.clone(),
                margin.clone(),
                row.button_space.clone(),
                pill.visible.clone(),
                pill.width.clone(),
                dp.clone(),
            );
            header_text.width.bind(move || {
                let pill = if pill_visible.get() {
                    f64::from(pill_width.get()) + dp(8.0)
                } else {
                    0.0
                };
                (row_width.get() - f64::from(x.get()) - margin.get() - button_space.get() - pill)
                    as f32
            });
        }
        header.add_child(&header_text);
        header_text
            .anchors()
            .vertical_center(Some(header.vertical_center()));
        header_text.elide.set(Elide::End);
        header_text.maximum_line_count.set(Some(1));
        {
            let (grouped, label, age_text) =
                (grouped.clone(), label.clone(), age_text_memo.clone());
            header_text.text.bind(move || {
                if grouped.get() {
                    age_text.get()
                } else {
                    format!("{} · {}", label.get(), age_text.get())
                }
            });
        }
        {
            let theme = theme.clone();
            header_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }

        // Android's expand button: a pill 26 x 18 dp with a chevron; on touch its tap target is 48 dp.
        {
            let expandable = expandable.clone();
            pill.visible.bind(move || expandable.get());
        }
        {
            let (row_width, margin, button_space, width) = (
                row_width.clone(),
                margin.clone(),
                row.button_space.clone(),
                pill.width.clone(),
            );
            pill.x.bind(move || {
                (row_width.get() - margin.get() - button_space.get()) as f32 - width.get()
            });
        }
        header.add_child(&pill);
        pill.anchors()
            .vertical_center(Some(header.vertical_center()));
        {
            let dp = dp.clone();
            pill.width.bind(move || dp(26.0) as f32);
        }
        {
            let dp = dp.clone();
            pill.height.bind(move || dp(18.0) as f32);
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
        pill.add_child(&chevron.item);
        chevron.item.anchors().center_in(Some(&pill.item));
        let pill_area = Item::new();
        pill.add_child(&pill_area);
        pill_area.anchors().center_in(Some(&pill.item));
        {
            let (width, touch_first, dp) =
                (pill.width.clone(), row.touch_first.clone(), dp.clone());
            pill_area.width.bind(move || {
                width
                    .get()
                    .max(dp(if touch_first.get() { 48.0 } else { 32.0 }) as f32)
            });
        }
        {
            let (height, touch_first, dp) =
                (pill.height.clone(), row.touch_first.clone(), dp.clone());
            pill_area.height.bind(move || {
                height
                    .get()
                    .max(dp(if touch_first.get() { 48.0 } else { 20.0 }) as f32)
            });
        }
        let pill_tap = TapHandler::new(&pill_area);
        pill_tap.gesture_policy.set(GesturePolicy::WithinBounds);
        {
            let expanded = expanded.clone();
            pill_tap
                .tapped
                .connect(move |_| expanded.set(!expanded.get_untracked()))
                .detach();
        }
        parts.push(Box::new(chevron));
        parts.push(Box::new(pill_tap));
        stack.add_child(&header);

        // The title and text, and the small picture.
        let texts_row = Item::new();
        {
            let width = stack.width.clone();
            texts_row.width.bind(move || width.get());
        }
        let texts = Column::new();
        {
            let text_start = text_start.clone();
            texts.x.bind(move || text_start.get() as f32);
        }
        {
            let (row_width, x, margin, show_thumb, thumb_width, dp) = (
                row_width.clone(),
                texts.x.clone(),
                margin.clone(),
                show_thumb.clone(),
                thumb.item.width.clone(),
                dp.clone(),
            );
            texts.width.bind(move || {
                let thumb = if show_thumb.get() {
                    f64::from(thumb_width.get()) + dp(12.0)
                } else {
                    0.0
                };
                (row_width.get() - f64::from(x.get()) - margin.get() - thumb) as f32
            });
        }
        {
            let width = texts.width.clone();
            summary_text.width.bind(move || width.get());
        }
        {
            let text = summary_text.text.clone();
            summary_text
                .visible
                .bind(move || !text.with(String::is_empty));
        }
        {
            let summary = summary.clone();
            summary_text.text.bind(move || summary.get());
        }
        summary_text.text_format.set(TextFormat::PlainText);
        summary_text.elide.set(Elide::End);
        summary_text.wrap_mode.set(Wrap::Word);
        {
            let expanded = expanded.clone();
            summary_text
                .maximum_line_count
                .bind(move || Some(if expanded.get() { 2 } else { 1 }));
        }
        {
            let theme = theme.clone();
            summary_text.color.bind(move || theme.surface_text.get());
        }
        texts.add_child(&summary_text);

        {
            let width = texts.width.clone();
            body_text.width.bind(move || width.get());
        }
        {
            let text = body_text.text.clone();
            body_text.visible.bind(move || !text.with(String::is_empty));
        }
        {
            let body = body.clone();
            body_text.text.bind(move || body.get());
        }
        body_text.text_format.set(TextFormat::StyledText);
        body_text.elide.set(Elide::End);
        body_text.wrap_mode.set(Wrap::Word);
        {
            // A pop-up with actions keeps to one line of text, so that it stays within Android's 136 dp.
            let (expanded, heads_up, actions) =
                (expanded.clone(), heads_up.clone(), actions.clone());
            body_text.maximum_line_count.bind(move || {
                Some(if expanded.get() {
                    8
                } else if heads_up.get() && actions.with(Vec::is_empty) {
                    2
                } else {
                    1
                })
            });
        }
        {
            let theme = theme.clone();
            body_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let theme = theme.clone();
            body_text.link_color.bind(move || theme.primary.get());
        }
        texts.add_child(&body_text);

        // The text without a limit of lines, to know whether expanding shows more of it.
        body_probe.visible.set(false);
        {
            let width = body_text.width.clone();
            body_probe.width.bind(move || width.get());
        }
        {
            let text = body_text.text.clone();
            body_probe.text.bind(move || text.get());
        }
        body_probe.text_format.set(TextFormat::StyledText);
        body_probe.wrap_mode.set(Wrap::Word);
        texts.add_child(&body_probe);
        texts_row.add_child(&texts);

        {
            let (row_width, margin, width) =
                (row_width.clone(), margin.clone(), thumb.item.width.clone());
            thumb
                .item
                .x
                .bind(move || (row_width.get() - margin.get()) as f32 - width.get());
        }
        {
            let dp = dp.clone();
            thumb.item.width.bind(move || dp(48.0) as f32);
        }
        {
            let width = thumb.item.width.clone();
            thumb.item.height.bind(move || width.get());
        }
        {
            let profile = profile.clone();
            thumb.radius.bind(move || profile.surface_radius(12.0));
        }
        {
            let image_source = image_source.clone();
            thumb.source.bind(move || image_source.get());
        }
        {
            let show_thumb = show_thumb.clone();
            thumb
                .item
                .opacity
                .bind(move || if show_thumb.get() { 1.0 } else { 0.0 });
        }
        texts_row.add_child(&thumb.item);
        {
            let (texts_height, show_thumb, thumb_height) = (
                texts.height.clone(),
                show_thumb.clone(),
                thumb.item.height.clone(),
            );
            texts_row.height.bind(move || {
                texts_height.get().max(if show_thumb.get() {
                    thumb_height.get()
                } else {
                    0.0
                })
            });
        }
        stack.add_child(&texts_row);

        // A wide picture, when expanded.
        let picture_row = Item::new();
        {
            let width = stack.width.clone();
            picture_row.width.bind(move || width.get());
        }
        {
            let (show_picture, dp) = (show_picture.clone(), dp.clone());
            picture_row.height.bind(move || {
                if show_picture.get() {
                    dp(172.0) as f32
                } else {
                    0.0
                }
            });
        }
        {
            let show_picture = show_picture.clone();
            picture_row.visible.bind(move || show_picture.get());
        }
        let picture = RoundedImage::new();
        {
            let margin = margin.clone();
            picture.item.x.bind(move || margin.get() as f32);
        }
        {
            let dp = dp.clone();
            picture.item.y.bind(move || dp(12.0) as f32);
        }
        {
            let (row_width, margin) = (row_width.clone(), margin.clone());
            picture
                .item
                .width
                .bind(move || (row_width.get() - 2.0 * margin.get()) as f32);
        }
        {
            let dp = dp.clone();
            picture.item.height.bind(move || dp(160.0) as f32);
        }
        {
            let profile = profile.clone();
            picture.radius.bind(move || profile.surface_radius(16.0));
        }
        picture.decode_width.set(1024);
        {
            let (show_picture, image_source) = (show_picture.clone(), image_source.clone());
            picture.source.bind(move || {
                if show_picture.get() {
                    image_source.get()
                } else {
                    None
                }
            });
        }
        picture_row.add_child(&picture.item);
        stack.add_child(&picture_row);

        // The actions.
        let actions_row = Item::new();
        {
            let width = stack.width.clone();
            actions_row.width.bind(move || width.get());
        }
        let action_row = Flow::new();
        {
            let (show_actions, height, dp) =
                (show_actions.clone(), action_row.height.clone(), dp.clone());
            actions_row.height.bind(move || {
                if show_actions.get() {
                    height.get() + dp(12.0) as f32
                } else {
                    0.0
                }
            });
        }
        {
            let show_actions = show_actions.clone();
            actions_row.visible.bind(move || show_actions.get());
        }
        {
            let margin = margin.clone();
            action_row.x.bind(move || margin.get() as f32);
        }
        {
            let dp = dp.clone();
            action_row.y.bind(move || dp(12.0) as f32);
        }
        {
            let (row_width, margin) = (row_width.clone(), margin.clone());
            action_row
                .width
                .bind(move || (row_width.get() - 2.0 * margin.get()) as f32);
        }
        {
            let dp = dp.clone();
            action_row.spacing.bind(move || dp(8.0) as f32);
        }
        actions_row.add_child(&action_row);
        stack.add_child(&actions_row);
        row.content.add_child(&stack);

        // contentHeight: Math.max(dp(72), stack.y + stack.height + padding), with its Behavior.
        {
            let (stack_y, stack_height, padding, dp) = (
                stack.y.clone(),
                stack.height.clone(),
                padding.clone(),
                dp.clone(),
            );
            row.content_height.bind(move || {
                dp(72.0)
                    .max(f64::from(stack_y.get()) + f64::from(stack_height.get()) + padding.get())
            });
        }
        let height_behavior: Behavior = row
            .content_height
            .behavior(Anim::duration_ms(200).easing(Easing::OutCubic));
        parts.push(Box::new(height_behavior));
        {
            let (focus, pointer_focus) = (item.active_focus(), row.pointer_focus.clone());
            row.focus_ring
                .bind(move || focus.get() && !pointer_focus.get());
        }
        item.active_focus_on_tab().set(true);
        {
            let heads_up = heads_up.clone();
            row.swipe_up_enabled.bind(move || heads_up.get());
        }
        {
            let heads_up = heads_up.clone();
            row.swipe_down_enabled.bind(move || heads_up.get());
        }
        {
            let heads_up = heads_up.clone();
            row.collapse_when_dismissed.bind(move || !heads_up.get());
        }
        parts.push(Box::new(circle));
        parts.push(Box::new(stack));
        parts.push(Box::new(header));
        parts.push(Box::new(texts_row));
        parts.push(Box::new(texts));
        parts.push(Box::new(picture_row));
        parts.push(Box::new(actions_row));
        parts.push(Box::new(pill_area));

        let card = Rc::new(NotificationCard {
            item,
            row,
            entry,
            grouped,
            expanded,
            heads_up,
            summary,
            body,
            label,
            actions,
            critical,
            age,
            age_text: age_text_memo,
            expandable,
            show_actions,
            activated: Signal::new(),
            shell: Rc::downgrade(shell),
            store,
            profile,
            show_picture,
            show_thumb,
            has_image,
            header_text,
            body_text,
            _body_probe: body_probe,
            summary_text,
            pill,
            thumb,
            picture,
            action_row,
            buttons: RefCell::new(Vec::new()),
            _parts: parts,
        });
        card.connect();
        card
    }

    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak = Rc::downgrade(self);
        scope.add(self.row.tapped.connect({
            let weak = weak.clone();
            move |&(x, y)| {
                if let Some(card) = weak.upgrade() {
                    card.on_tapped(x, y);
                }
            }
        }));
        scope.add(self.row.middle_clicked.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(card) = weak.upgrade()
                    && let Some(entry) = card.entry.get_untracked()
                {
                    card.store.dismiss(&entry);
                }
            }
        }));
        scope.add(self.row.menu_requested.connect({
            let weak = weak.clone();
            move |&(x, y)| {
                if let Some(card) = weak.upgrade() {
                    card.open_menu(x, y, false);
                }
            }
        }));
        scope.add(self.row.dismissed.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(card) = weak.upgrade()
                    && let Some(entry) = card.entry.get_untracked()
                {
                    card.store.dismiss(&entry);
                }
            }
        }));
        scope.add(self.item.on_key({
            let weak = weak.clone();
            move |event: &KeyEvent| weak.upgrade().is_some_and(|card| card.on_key(event))
        }));
        scope.add(self.body_text.link_activated.connect({
            let weak = weak.clone();
            move |link: &String| {
                if let Some(card) = weak.upgrade()
                    && let Some(shell) = card.shell.upgrade()
                {
                    open_url_externally(&shell, link);
                }
            }
        }));
        // The Repeater over `actions`.
        scope.add(self.actions.on_change({
            let weak = weak.clone();
            move |actions| {
                if let Some(card) = weak.upgrade() {
                    card.make_buttons(actions);
                }
            }
        }));
        self.make_buttons(&self.actions.get_untracked());
    }

    /// `onTapped`: a tap on a link of the text is the link's; anywhere else it opens the notification.
    fn on_tapped(&self, x: f64, y: f64) {
        self.item.force_active_focus();
        let local = self
            .body_text
            .map_from_item(Point::new(x as f32, y as f32), Some(&self.item));
        if self.body_text.effective_visible() && self.body_text.link_at(local).is_some() {
            return;
        }
        self.activate();
    }

    /// `Keys.onPressed`.
    fn on_key(&self, event: &KeyEvent) -> bool {
        if !is_press(event) {
            return false;
        }
        let key = event.keysym;
        if key == Keysym::RETURN || key == Keysym::KP_ENTER {
            self.activate();
        } else if key == Keysym::DELETE || key == Keysym::BACKSPACE {
            self.row.dismiss(1);
        } else if key == Keysym::RIGHT || key == Keysym::SPACE {
            if self.expandable.get_untracked() {
                let expanded = if key == Keysym::SPACE {
                    !self.expanded.get_untracked()
                } else {
                    true
                };
                self.expanded.set(expanded);
            }
        } else if key == Keysym::LEFT || (key == Keysym::ESCAPE && self.expanded.get_untracked()) {
            self.expanded.set(false);
        } else if key == Keysym::MENU {
            let (width, height) = (
                f64::from(self.item.width.get_untracked()),
                f64::from(self.item.height.get_untracked()),
            );
            self.open_menu(width / 2.0, height / 2.0, true);
        } else {
            return false;
        }
        true
    }

    /// The Repeater's delegates: one outlined button per action.
    fn make_buttons(self: &Rc<Self>, actions: &[NotificationAction]) {
        for button in self.buttons.borrow_mut().drain(..) {
            button.rectangle.destroy();
        }
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let theme = shell.theme.clone();
        let mut buttons = Vec::new();
        for action in actions {
            let rectangle = Rectangle::new();
            let label = card_text(&shell, &self.profile, 14.0, true);
            let dp = {
                let profile = self.profile.clone();
                move |value: f64| profile.dp(value)
            };
            {
                let (row_width, implicit, dp) = (
                    self.action_row.width.clone(),
                    label.implicit_width.clone(),
                    dp.clone(),
                );
                rectangle
                    .width
                    .bind(move || row_width.get().min(implicit.get() + dp(32.0) as f32));
            }
            {
                let (touch_first, dp) = (self.row.touch_first.clone(), dp.clone());
                rectangle
                    .height
                    .bind(move || dp(if touch_first.get() { 44.0 } else { 36.0 }) as f32);
            }
            {
                let (height, profile) = (rectangle.height.clone(), self.profile.clone());
                rectangle
                    .radius
                    .bind(move || profile.pill(f64::from(height.get())) as f32);
            }
            let hover = HoverHandler::new(&rectangle);
            hover.accepted_devices.set(DeviceSet::POINTER);
            let tap = TapHandler::new(&rectangle);
            tap.gesture_policy.set(GesturePolicy::WithinBounds);
            {
                let (theme, pressed, hovered) =
                    (theme.clone(), tap.pressed.clone(), hover.hovered.clone());
                rectangle.color.bind(move || {
                    if pressed.get() {
                        Theme::with_alpha(theme.primary.get(), 0.16)
                    } else if hovered.get() {
                        Theme::with_alpha(theme.primary.get(), 0.08)
                    } else {
                        Color::TRANSPARENT
                    }
                });
            }
            {
                let dp = dp.clone();
                rectangle.border_width.bind(move || dp(1.0).max(1.0) as f32);
            }
            {
                let theme = theme.clone();
                rectangle
                    .border_color
                    .bind(move || theme.outline_variant.get());
            }
            rectangle.add_child(&label);
            label.anchors().center_in(Some(&rectangle.item));
            {
                let (implicit, width, dp) = (
                    label.implicit_width.clone(),
                    rectangle.width.clone(),
                    dp.clone(),
                );
                label
                    .width
                    .bind(move || implicit.get().min(width.get() - dp(32.0) as f32));
            }
            label.elide.set(Elide::End);
            label.text.set(action.text.clone());
            {
                let theme = theme.clone();
                label.color.bind(move || theme.primary.get());
            }
            {
                let (weak, identifier) = (Rc::downgrade(self), action.identifier.clone());
                tap.tapped
                    .connect(move |_| {
                        if let Some(card) = weak.upgrade() {
                            if let Some(entry) = card.entry.get_untracked() {
                                card.store.invoke_action(&entry, &identifier);
                            }
                            card.activated.emit(());
                        }
                    })
                    .detach();
            }
            self.action_row.add_child(&rectangle);
            buttons.push(ActionButton {
                rectangle,
                tap,
                _hover: hover,
                _label: label,
            });
        }
        *self.buttons.borrow_mut() = buttons;
    }

    /// `activate()`.
    pub fn activate(&self) {
        if let Some(entry) = self.entry.get_untracked() {
            self.store.invoke_default(&entry);
        }
        self.activated.emit(());
    }

    /// `openMenu(x, y, fromKeyboard)`: in the card's coordinates.
    pub fn open_menu(&self, x: f64, y: f64, from_keyboard: bool) {
        let Some(entry) = self.entry.get_untracked() else {
            return;
        };
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let at = self.item.map_to_item(Point::new(x as f32, y as f32), None);
        let screen = self.profile.screen.name.clone();
        shell.shell_state.request_item_menu(
            &screen,
            MenuItem {
                kind: "notification".to_owned(),
                name: self.label.get_untracked(),
                ..MenuItem::default()
            },
            MenuSource {
                container: "notification".to_owned(),
                host: if self.heads_up.get_untracked() {
                    "headsUp"
                } else {
                    "shade"
                }
                .to_owned(),
                output: screen.clone(),
                index: -1,
                rect: hyper_shell_logic::geometry::Rect::new(
                    f64::from(at.x),
                    f64::from(at.y),
                    0.0,
                    0.0,
                ),
                title: String::new(),
                actions: notification_menu::actions_for(&self.store, &entry),
                from_keyboard,
                ..MenuSource::default()
            },
        );
    }

    /// The action buttons' labels and taps (tests).
    #[cfg(test)]
    pub(crate) fn action_buttons(&self) -> Vec<(Rectangle, TapHandler)> {
        self.buttons
            .borrow()
            .iter()
            .map(|button| (button.rectangle.clone(), button.tap.clone()))
            .collect()
    }

    /// The header line's text (tests).
    #[cfg(test)]
    pub(crate) fn header_line(&self) -> String {
        self.header_text.text.get()
    }

    /// Whether the expand pill shows (tests).
    #[cfg(test)]
    pub(crate) fn pill_shown(&self) -> bool {
        self.pill.visible.get()
    }

    /// The body's line limit and the summary's (tests).
    #[cfg(test)]
    pub(crate) fn line_limits(&self) -> (Option<u32>, Option<u32>) {
        (
            self.summary_text.maximum_line_count.get(),
            self.body_text.maximum_line_count.get(),
        )
    }

    /// `showThumb`, `showPicture`, `hasImage` (tests).
    #[cfg(test)]
    pub(crate) fn picture_state(&self) -> (bool, bool, bool) {
        (
            self.show_thumb.get(),
            self.show_picture.get(),
            self.has_image.get(),
        )
    }

    /// The thumbnail and the wide picture (tests).
    #[cfg(test)]
    pub(crate) fn images(&self) -> (Rc<RoundedImage>, Rc<RoundedImage>) {
        (self.thumb.clone(), self.picture.clone())
    }
}

/// The app's icon in the circle and the symbol shown without one (`appIcon`, the `Icon` beside it).
pub(crate) fn app_icon(
    shell: &Shell,
    profile: &Rc<ScreenProfile>,
    circle: &Rectangle,
    icon_source: Memo<Option<ImageSource>>,
    critical: Memo<bool>,
) -> (Image, Rc<Icon>) {
    let theme = shell.theme.clone();
    let dp = {
        let profile = profile.clone();
        move |value: f64| profile.dp(value)
    };
    let image = Image::new();
    circle.add_child(&image);
    image.anchors().center_in(Some(&circle.item));
    {
        let dp = dp.clone();
        image.width.bind(move || dp(24.0) as f32);
    }
    {
        let width = image.width.clone();
        image.height.bind(move || width.get());
    }
    {
        let (icon_source, status) = (icon_source.clone(), image.status.clone());
        image
            .visible
            .bind(move || icon_source.get().is_some() && status.get() == ImageStatus::Ready);
    }
    {
        let icon_source = icon_source.clone();
        image.source.bind(move || icon_source.get());
    }
    {
        let (width, height) = (image.width.clone(), image.height.clone());
        image
            .source_size
            .bind(move || Some(Size::new(width.get() * 2.0, height.get() * 2.0)));
    }
    image.smooth.set(true);
    image.mipmap.set(true);

    let fallback = Icon::new(shell);
    circle.add_child(&fallback.item);
    fallback.item.anchors().center_in(Some(&circle.item));
    {
        let (icon_source, status) = (icon_source, image.status.clone());
        fallback
            .item
            .visible
            .bind(move || icon_source.get().is_none() || status.get() != ImageStatus::Ready);
    }
    {
        let critical = critical.clone();
        fallback.name.bind(move || {
            if critical.get() {
                "priority_high"
            } else {
                "notifications"
            }
            .to_owned()
        });
    }
    {
        let dp = dp.clone();
        fallback.size.bind(move || dp(24.0));
    }
    fallback.filled.set(true);
    {
        let (theme, critical) = (theme, critical);
        fallback.color.bind(move || {
            if critical.get() {
                theme.error.get()
            } else {
                theme.surface_variant_text.get()
            }
        });
    }
    (image, fallback)
}

/// `Qt.openUrlExternally(url)`: the default application of the URL's scheme (`x-scheme-handler/<scheme>` in the
/// mimeapps lists, among the shell's desktop entries), started with the URL; `xdg-open URL` when there is none. A
/// shell without an app (tests) opens nothing.
fn open_url_externally(shell: &Shell, url: &str) {
    let Some(app) = shell.app.as_ref() else {
        return;
    };
    let event_loop = app.event_loop();
    let scheme = url.split_once(':').map_or("", |(scheme, _)| scheme);
    if !scheme.is_empty() {
        let entries = shell.services.desktop_entries.entries.get_untracked();
        let mut catalog = hypertk_svc_desktop::AppCatalog::default();
        catalog.entries = entries
            .iter()
            .map(|entry| (entry.entry().id.clone(), entry.entry().clone()))
            .collect::<BTreeMap<String, Arc<hypertk_svc_desktop::DesktopEntry>>>();
        catalog.ranks = catalog.entries.keys().map(|id| (id.clone(), 0)).collect();
        let xdg = hypertk::core::xdg::XdgDirs::from_env();
        let desktops = hypertk_svc_desktop::applications::current_desktops(
            std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
        );
        let mimeapps = hypertk_svc_desktop::MimeApps::load(&xdg, &desktops);
        if let Some(id) = mimeapps.default_for(&format!("x-scheme-handler/{scheme}"), &catalog)
            && let Some(entry) = catalog.get(&id)
        {
            let options = hypertk_svc_desktop::LaunchOptions {
                urls: vec![url.to_owned()],
                ..hypertk_svc_desktop::LaunchOptions::default()
            };
            match hypertk_svc_desktop::launch(&event_loop, entry, &options) {
                Ok(_) => return,
                Err(error) => log::warn!("{id}: {error}"),
            }
        }
    }
    let builder = hypertk_svc_desktop::ProcessBuilder::new(["xdg-open", url]);
    match hypertk_svc_desktop::Process::spawn(&event_loop, builder) {
        Ok(process) => process.detach(),
        Err(error) => log::warn!("xdg-open: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    use hypertk::core::EventLoop;
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::core::shell_state::ItemMenuRequest;
    use crate::notifications::notification_store::set_clock;
    use crate::notifications::notification_store::testing::{
        T0, action, arrive, fixture as fixture_path, source,
    };
    use crate::services::notifications::NotificationImage;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        card: Rc<NotificationCard>,
        menus: Rc<RefCell<Vec<ItemMenuRequest>>>,
    }

    fn fixture() -> Fixture {
        set_clock(T0);
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let card = NotificationCard::new(&shell, profile);
        card.item.width.set(412.0);
        card.item.x.set(20.0);
        card.item.y.set(40.0);
        window.content_item().add_child(&card.item);
        let menus = Rc::new(RefCell::new(Vec::new()));
        {
            let menus = menus.clone();
            shell
                .shell_state
                .item_menu_requested
                .connect(move |request| menus.borrow_mut().push(request.clone()))
                .detach();
        }
        window.frame(ms(0));
        Fixture {
            shell,
            window,
            card,
            menus,
        }
    }

    /// A notification of the store, shown by the card.
    fn show(
        f: &Fixture,
        source: &Rc<crate::services::notifications::NotificationSource>,
    ) -> Rc<NotificationEntry> {
        let store = f.shell.notification_store();
        arrive(&f.shell, source);
        let entry = store
            .notifications
            .get()
            .into_iter()
            .find(|entry| entry.id == source.id)
            .expect("the entry");
        f.card.entry.set(Some(entry.clone()));
        entry
    }

    #[test]
    fn ages_as_android_tells_them() {
        assert_eq!(age_text(model::age(0.0)), "now");
        assert_eq!(age_text(model::age(59_999.0)), "now");
        assert_eq!(age_text(model::age(5.0 * 60_000.0)), "5m");
        assert_eq!(age_text(model::age(3.0 * 3_600_000.0)), "3h");
        assert_eq!(age_text(model::age(2.0 * 86_400_000.0)), "2d");
    }

    #[test]
    fn the_cards_texts() {
        let f = fixture();
        assert_eq!(f.card.summary.get(), "");
        let mail = source(1, "Mail", 1);
        mail.summary.set("Lunch?".into());
        mail.body.set("<b>Today</b> at noon".into());
        show(&f, &mail);
        assert_eq!(f.card.summary.get(), "Lunch?");
        assert_eq!(f.card.body.get(), "<b>Today</b> at noon");
        assert_eq!(f.card.label.get(), "Mail");
        assert_eq!(f.card.header_line(), "Mail · now");
        assert!(!f.card.critical.get());
        // The age follows the store's `now`.
        f.shell.notification_store().now.set(T0 + 5.0 * 60_000.0);
        assert_eq!(f.card.age_text.get(), "5m");
        assert_eq!(f.card.header_line(), "Mail · 5m");
        // Grouped: only the age (the header row names the app).
        f.card.grouped.set(true);
        assert_eq!(f.card.header_line(), "5m");
        // Lines: collapsed one each, expanded two and eight.
        assert_eq!(f.card.line_limits(), (Some(1), Some(1)));
        f.card.expanded.set(true);
        assert_eq!(f.card.line_limits(), (Some(2), Some(8)));
        // A pop-up without actions keeps two lines of text.
        f.card.expanded.set(false);
        f.card.heads_up.set(true);
        assert_eq!(f.card.line_limits(), (Some(1), Some(2)));
        mail.urgency.set(2);
        f.window.frame(ms(100));
        assert!(f.card.critical.get());
    }

    #[test]
    fn actions_show_expanded_or_in_a_pop_up() {
        let f = fixture();
        let mail = source(1, "Mail", 1);
        mail.actions.set(vec![
            action("default", "Open"),
            action("reply", "Reply"),
            action("archive", "Archive"),
        ]);
        show(&f, &mail);
        assert_eq!(f.card.actions.get().len(), 2);
        assert!(f.card.expandable.get(), "actions make it expandable");
        assert!(f.card.pill_shown());
        assert!(!f.card.show_actions.get());
        assert_eq!(f.card.action_buttons().len(), 2);
        f.card.expanded.set(true);
        assert!(f.card.show_actions.get());
        f.card.expanded.set(false);
        f.card.heads_up.set(true);
        assert!(f.card.show_actions.get());
        assert!(f.card.row.swipe_up_enabled.get() && f.card.row.swipe_down_enabled.get());
        assert!(!f.card.expandable.get(), "a pop-up has no pill");
        assert!(!f.card.pill_shown());
        // A press on a button invokes its action and tells the owner.
        let activated = Rc::new(std::cell::Cell::new(0));
        {
            let activated = activated.clone();
            f.card
                .activated
                .connect(move |_| activated.set(activated.get() + 1))
                .detach();
        }
        f.window.frame(ms(100));
        let (button, _) = f.card.action_buttons()[0].clone();
        let bounds = button.window_bounds();
        let at = Point::new(
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height / 2.0,
        );
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(200));
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(250));
        assert_eq!(mail.recorded(), ["invoke reply"]);
        assert_eq!(activated.get(), 1);
        // The card's height holds the actions (contentHeight follows its column after the Behavior).
        f.window.frames(ms(300), ms(700), ms(16));
        assert!(f.card.row.content_height.get() > f.card.profile.dp(72.0));
    }

    #[test]
    fn a_tap_opens_and_the_menu_asks_the_shell() {
        let f = fixture();
        let mail = source(1, "Mail", 1);
        show(&f, &mail);
        let activated = Rc::new(std::cell::Cell::new(0));
        {
            let activated = activated.clone();
            f.card
                .activated
                .connect(move |_| activated.set(activated.get() + 1))
                .detach();
        }
        f.window.mouse(
            MotionAction::Down,
            Button::Primary,
            Point::new(60.0, 60.0),
            ms(100),
        );
        f.window.mouse(
            MotionAction::Up,
            Button::Primary,
            Point::new(60.0, 60.0),
            ms(150),
        );
        // No default action and no window: it goes.
        assert_eq!(mail.recorded(), ["dismiss"]);
        assert_eq!(activated.get(), 1);
        // A right click: the menu, in the window's coordinates, host "shade".
        f.window.mouse(
            MotionAction::Down,
            Button::Secondary,
            Point::new(70.0, 65.0),
            ms(1000),
        );
        f.window.mouse(
            MotionAction::Up,
            Button::Secondary,
            Point::new(70.0, 65.0),
            ms(1050),
        );
        {
            let menus = f.menus.borrow();
            assert_eq!(menus.len(), 1);
            let request = &menus[0];
            assert_eq!(request.screen, "HEADLESS-1");
            assert_eq!(request.item.kind, "notification");
            assert_eq!(request.item.name, "Mail");
            assert_eq!(request.source.host, "shade");
            assert_eq!(request.source.container, "notification");
            assert_eq!(request.source.output, "HEADLESS-1");
            assert_eq!(
                request.source.rect,
                hyper_shell_logic::geometry::Rect::new(70.0, 65.0, 0.0, 0.0)
            );
            assert!(!request.source.from_keyboard);
            let labels: Vec<&str> = request
                .source
                .actions
                .iter()
                .map(|action| action.label.as_str())
                .collect();
            assert_eq!(labels, ["Open", "Dismiss"]);
        }
        // In a pop-up the heads-up window hosts it; two of the app's notifications add "Dismiss all from".
        arrive(&f.shell, &source(2, "Mail", 1));
        f.card.heads_up.set(true);
        f.card.open_menu(10.0, 5.0, false);
        let menus = f.menus.borrow();
        let request = &menus[1];
        assert_eq!(request.source.host, "headsUp");
        assert_eq!(
            request.source.rect,
            hyper_shell_logic::geometry::Rect::new(30.0, 45.0, 0.0, 0.0)
        );
        let labels: Vec<&str> = request
            .source
            .actions
            .iter()
            .map(|action| action.label.as_str())
            .collect();
        assert_eq!(labels, ["Open", "Dismiss", "Dismiss all from Mail"]);
    }

    #[test]
    fn keys_of_a_focused_card() {
        let f = fixture();
        let mail = source(1, "Mail", 1);
        mail.actions.set(vec![action("reply", "Reply")]);
        show(&f, &mail);
        f.card.item.force_active_focus();
        f.window.frame(ms(50));
        assert!(f.card.item.active_focus().get());
        assert!(
            f.card.row.focus_ring.get(),
            "focused by keyboard: the ring shows"
        );
        f.window.press_key(Keysym::RIGHT, 0, None, ms(100));
        assert!(f.card.expanded.get());
        f.window.press_key(Keysym::SPACE, 0, Some(" "), ms(200));
        assert!(!f.card.expanded.get());
        f.window.press_key(Keysym::SPACE, 0, Some(" "), ms(300));
        f.window.press_key(Keysym::ESCAPE, 0, None, ms(400));
        assert!(!f.card.expanded.get());
        f.window.press_key(Keysym::MENU, 0, None, ms(500));
        assert_eq!(f.menus.borrow().len(), 1);
        assert!(f.menus.borrow()[0].source.from_keyboard);
        f.window.press_key(Keysym::RETURN, 0, None, ms(600));
        assert_eq!(mail.recorded(), ["dismiss"]);
        f.window.press_key(Keysym::DELETE, 0, None, ms(700));
        assert!(f.card.row.is_leaving());
        // The row slides out and closes up, then the notification is dismissed.
        f.window.frames(ms(800), ms(1600), ms(16));
        assert_eq!(mail.recorded(), ["dismiss"]);
    }

    #[test]
    fn a_wide_picture_shows_big_when_expanded() {
        let f = fixture();
        let event_loop = EventLoop::current().expect("the window's loop");
        if hypertk::elements::image_loader().is_none() {
            use hypertk::image::{IconSearchPath, IconTheme, ImageLoader};
            let theme = IconTheme::with_search_path(
                "hicolor",
                IconSearchPath {
                    base_dirs: Vec::new(),
                    fallback_dirs: Vec::new(),
                },
            );
            let loader = ImageLoader::new(&event_loop, theme).expect("an image loader");
            hypertk::elements::set_image_loader(Rc::new(loader));
        }
        let photo = source(1, "Gallery", 1);
        photo
            .image
            .set(NotificationImage::Path(fixture_path("wide.png")));
        show(&f, &photo);
        let (thumb, picture) = f.card.images();
        let deadline = Instant::now() + Duration::from_secs(5);
        while thumb.status.get() != hypertk::ImageStatus::Ready && Instant::now() < deadline {
            event_loop.dispatch(Some(ms(10))).expect("dispatch");
        }
        assert_eq!(thumb.status.get(), hypertk::ImageStatus::Ready);
        assert_eq!(thumb.aspect.get(), 2.0);
        // Collapsed: the small picture; a wide picture makes the card expandable.
        assert_eq!(f.card.picture_state(), (true, false, true));
        assert!(f.card.expandable.get());
        assert_eq!(picture.source.get(), None);
        f.card.expanded.set(true);
        assert_eq!(f.card.picture_state(), (false, true, true));
        assert_eq!(
            picture.source.get(),
            Some(ImageSource::Path(fixture_path("wide.png")))
        );
        assert_eq!(picture.decode_width.get(), 1024);
    }
}
