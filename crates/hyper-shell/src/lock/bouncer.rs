// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/Bouncer.qml
// See LICENSES/Apache-2.0.txt.
//
// Android's bouncer for a password (SystemUI compose BouncerContent.kt), laid out by the window size class table of
// BouncerOverlayLayout.kt: STANDARD (a column: message, field, and the action at the bottom), SPLIT on screens less
// than 480 dp tall (the action on the start half, the message and the field on the end half) or BELOW on tall medium
// and expanded screens (a centred column with weighted spacers). BESIDE needs Android's one-handed bouncer, which a
// password never gets, so it falls back to STANDARD as on Android.
//
// PORT: `placement` is `placement(...)` of the three heights it reads (the message's, the field's implicit and the
// action's) and the bouncer's size and insets, a memo over them; `Qt.rect` columns are `Rect`s with height 0. The
// column's x and width depend on no height (`column`), so the message's width is bound to them without a binding loop
// through its wrapped height. `profile.dp` snaps to device pixels, so `PlacementInput` carries the screen's `scale`
// too. The `MouseArea` over the whole bouncer is an exclusive `PointHandler` under the message, the field and the
// action; the action's `MouseArea` a `TapHandler`.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::profile::snap;
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::lock::lock_layout::{self, BouncerLayout};
use hypertk::input::CursorShape;
use hypertk::text::{Elide, Wrap};
use hypertk::{
    HAlign, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, Subscription, TapHandler, Text,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::lock::auth_controller::AuthController;
use crate::lock::lock::Lock;
use crate::lock::password_field::PasswordField;
use crate::widgets::icon::{self, Icon, MEDIUM, pixel_size};

/// Where the message, the field and the action stand (`placement`), in the bouncer's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    /// The column's x and width (its y and height unused).
    pub column: Rect,
    pub message_y: f64,
    pub field_y: f64,
    pub action_x: f64,
    pub action_y: f64,
}

/// What `placement` reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlacementInput {
    pub layout: Option<BouncerLayout>,
    /// The bouncer's width and height.
    pub width: f64,
    pub height: f64,
    pub top_inset: f64,
    pub bottom_inset: f64,
    /// `profile.metrics.heightDp` (the STANDARD spacers).
    pub height_dp: f64,
    /// `profile.pxPerDp`.
    pub px_per_dp: f64,
    /// `profile.metrics.scale`: `profile.dp` snaps to device pixels (added beside the stub's fields).
    pub scale: f64,
    pub message_height: f64,
    pub field_height: f64,
    pub action_width: f64,
    pub action_height: f64,
}

impl PlacementInput {
    /// `profile.dp(value)`.
    fn dp(&self, value: f64) -> f64 {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        snap(value * self.px_per_dp, scale)
    }

    /// `side`: 24 dp.
    fn side(&self) -> f64 {
        self.dp(24.0)
    }
}

/// The column of a layout (`placement.column`): the end half for SPLIT, else the width less 24 dp on both sides.
pub fn column(input: &PlacementInput) -> Rect {
    let side = input.side();
    if input.layout == Some(BouncerLayout::Split) {
        let half = (input.width - 2.0 * side) / 2.0;
        return Rect::new(side + half, 0.0, half, 0.0);
    }
    Rect::new(side, 0.0, input.width - 2.0 * side, 0.0)
}

/// `placement` for each layout (SPLIT, BELOW, STANDARD and the fallback of BESIDE), as the QML computes it.
pub fn placement(input: &PlacementInput) -> Placement {
    let side = input.side();
    let area_height = input.height - input.bottom_inset;
    let usable_height = area_height - input.top_inset;
    let message_h = input.message_height;
    let field_h = input.field_height;
    let action_h = input.action_height;
    let column = column(input);
    match input.layout {
        Some(BouncerLayout::Split) => {
            // BouncerContent.kt SplitLayout: 24 dp around a row of two halves; for a password the message and the
            // field (24 dp below it) are centred on the end half, the action at the bottom of the start half.
            let half = (input.width - 2.0 * side) / 2.0;
            let column_h = message_h + input.dp(24.0) + field_h;
            let top = input.top_inset + side.max((usable_height - column_h) / 2.0);
            Placement {
                column,
                message_y: top,
                field_y: top + message_h + input.dp(24.0),
                action_x: side + (half - input.action_width) / 2.0,
                action_y: area_height - side - action_h,
            }
        }
        Some(BouncerLayout::Below) => {
            // BelowUserSwitcherLayout: 64 dp above and below; spacers weighted 1, 3, 1, 1, 1, 1 between the (hidden)
            // user switcher, the message (48 dp above it), the field (24 dp), the input area (24 dp) and the action
            // (48 dp).
            let pad = input.dp(64.0);
            let fixed = input.dp(48.0)
                + message_h
                + input.dp(24.0)
                + field_h
                + input.dp(24.0)
                + input.dp(48.0)
                + action_h;
            let unit = (usable_height - 2.0 * pad - fixed).max(0.0) / 8.0;
            let message_y = input.top_inset + pad + 4.0 * unit + input.dp(48.0);
            let field_y = message_y + message_h + unit + input.dp(24.0);
            let action_y = field_y + field_h + unit + input.dp(24.0) + unit + input.dp(48.0);
            Placement {
                column,
                message_y,
                field_y,
                action_x: (input.width - input.action_width) / 2.0,
                action_y,
            }
        }
        _ => {
            // StandardLayout: spacers of 92 dp, 64 or 96 dp, 32 dp and 48 dp that shrink together when space runs
            // short; the field follows the message and the action keeps to the bottom.
            let spacers = lock_layout::standard_spacers_dp(input.height_dp);
            let want = input
                .dp(spacers.top + spacers.message + spacers.above_actions + spacers.below_actions);
            let free = usable_height - message_h - field_h - action_h;
            let scale = if want > 0.0 {
                (free / want).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let message_y = input.top_inset + input.dp(spacers.top) * scale;
            Placement {
                column,
                message_y,
                field_y: message_y + message_h + input.dp(spacers.message) * scale,
                action_x: (input.width - input.action_width) / 2.0,
                action_y: area_height - action_h - input.dp(spacers.below_actions) * scale,
            }
        }
    }
}

/// The bouncer (`Bouncer.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct Bouncer {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `auth`.
    pub auth: Rc<AuthController>,
    /// `topInset`: room taken by the status bar.
    pub top_inset: Prop<f64>,
    /// `bottomInset`: room taken by the on-screen keyboard in the frame's place.
    pub bottom_inset: Prop<f64>,
    /// `layout`: `bouncer_layout(widthDp, heightDp, one_handed_supported(false))`.
    pub layout: Memo<BouncerLayout>,
    /// `placement`.
    pub placement: Memo<Placement>,
    /// The field.
    pub field: Rc<PasswordField>,
    parts: Parts,
}

/// The bouncer's items and handlers (they live as long as it).
#[allow(
    dead_code,
    reason = "the children and handlers live as long as the bouncer; the tests read them"
)]
struct Parts {
    background: Rectangle,
    swipe_area: Item,
    swipe: PointHandler,
    message: Text,
    action: Rectangle,
    action_icon: Rc<Icon>,
    action_text: Text,
    action_hover: HoverHandler,
    action_tap: TapHandler,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl Bouncer {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        lock: &Rc<Lock>,
        parent: &Item,
    ) -> Rc<Bouncer> {
        let theme = shell.theme.clone();
        let auth = lock.auth.clone();
        let item = Item::new();
        parent.add_child(&item);
        let top_inset = Prop::new(0.0);
        let bottom_inset = Prop::new(0.0);
        let layout = {
            let profile = profile.clone();
            Memo::new(move || {
                let metrics = profile.metrics.get();
                lock_layout::bouncer_layout(
                    metrics.width_dp,
                    metrics.height_dp,
                    lock_layout::one_handed_supported(false),
                )
            })
        };

        // The bouncer's background over the lock screen, standing in for Android's blurred shade behind it.
        let background = Rectangle::new();
        item.add_child(&background);
        background.anchors().fill(Some(&item));
        {
            let theme = theme.clone();
            background
                .color
                .bind(move || Theme::with_alpha(theme.surface_container_lowest.get(), 0.82));
        }

        // A swipe down closes the bouncer; a click outside the field keeps the focus in it.
        let swipe_area = Item::new();
        item.add_child(&swipe_area);
        swipe_area.anchors().fill(Some(&item));
        let swipe = PointHandler::new(&swipe_area);
        swipe.exclusive.set(true);

        let message = icon::text(shell);
        item.add_child(&message);
        {
            let (theme, auth) = (theme.clone(), auth.clone());
            message.color.bind(move || {
                if auth.message_is_error.get() {
                    theme.error.get()
                } else {
                    theme.surface_text.get()
                }
            });
        }
        {
            let auth = auth.clone();
            message.text.bind(move || auth.message.get());
        }
        message.horizontal_alignment.set(HAlign::Center);
        message.wrap_mode.set(Wrap::WordOrAnywhere);
        message.maximum_line_count.set(Some(2));
        message.elide.set(Elide::End);
        {
            let profile = profile.clone();
            message.font_size.bind(move || pixel_size(profile.dp(22.0)));
        }
        message.font_weight.set(MEDIUM);

        let field = PasswordField::new(shell, profile.clone(), lock, &item);

        // The action area (BouncerContent.kt ActionArea, a tonal button with 24 dp by 16 dp of padding): back to the
        // lock screen.
        let action = Rectangle::new();
        item.add_child(&action);
        // The Row of the icon and the text, centred in the action (`anchors.centerIn`), each centred in the row
        // (`anchors.verticalCenter`): HyperTK's centring anchors round to whole pixels as Qt's do.
        let action_row = Item::new();
        action.add_child(&action_row);
        action_row.anchors().center_in(Some(&action));
        let action_icon = Icon::new(shell);
        action_row.add_child(&action_icon.item);
        action_icon.name.set("arrow_back".to_owned());
        {
            let profile = profile.clone();
            action_icon.size.bind(move || profile.dp(20.0));
        }
        {
            let theme = theme.clone();
            action_icon
                .color
                .bind(move || theme.secondary_container_text.get());
        }
        let action_text = icon::text(shell);
        action_row.add_child(&action_text);
        action_text.text.set("Back".to_owned());
        {
            let theme = theme.clone();
            action_text
                .color
                .bind(move || theme.secondary_container_text.get());
        }
        {
            let profile = profile.clone();
            action_text
                .font_size
                .bind(move || pixel_size(profile.dp(14.0)));
        }
        action_text.font_weight.set(MEDIUM);
        // The row of the icon and the text, centred.
        let row_width = {
            let (icon_width, text_width, profile) = (
                action_icon.item.width.clone(),
                action_text.implicit_width.clone(),
                profile.clone(),
            );
            Memo::new(move || {
                f64::from(icon_width.get()) + profile.dp(8.0) + f64::from(text_width.get())
            })
        };
        let row_height = {
            let (icon_height, text_height) = (
                action_icon.item.height.clone(),
                action_text.implicit_height.clone(),
            );
            Memo::new(move || f64::from(icon_height.get().max(text_height.get())))
        };
        {
            let (row_width, profile) = (row_width.clone(), profile.clone());
            action
                .width
                .bind(move || (row_width.get() + profile.dp(48.0)) as f32);
        }
        {
            let (row_height, profile) = (row_height.clone(), profile.clone());
            action
                .height
                .bind(move || profile.dp(48.0).max(row_height.get() + profile.dp(32.0)) as f32);
        }
        {
            let (height, profile) = (action.height.clone(), profile.clone());
            action
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let row_width = row_width.clone();
            action_row.width.bind(move || row_width.get() as f32);
        }
        {
            let row_height = row_height.clone();
            action_row.height.bind(move || row_height.get() as f32);
        }
        {
            let (icon_width, profile) = (action_icon.item.width.clone(), profile.clone());
            action_text
                .x
                .bind(move || icon_width.get() + profile.dp(8.0) as f32);
        }
        action_icon
            .item
            .anchors()
            .vertical_center(Some(action_row.vertical_center()));
        action_text
            .anchors()
            .vertical_center(Some(action_row.vertical_center()));
        let action_hover = HoverHandler::new(&action);
        action_hover.cursor_shape.set(Some(CursorShape::Pointer));
        {
            let (theme, hovered) = (theme.clone(), action_hover.hovered.clone());
            action.color.bind(move || {
                if hovered.get() {
                    crate::shade::qs_page_dots::tint(
                        theme.secondary_container.get(),
                        Theme::with_alpha(theme.secondary_container_text.get(), 0.08),
                    )
                } else {
                    theme.secondary_container.get()
                }
            });
        }
        let action_tap = TapHandler::new(&action);
        {
            let lock = Rc::downgrade(lock);
            action_tap
                .tapped
                .connect(move |_| {
                    if let Some(lock) = lock.upgrade() {
                        lock.hide_bouncer();
                    }
                })
                .detach();
        }

        // The placement.
        let input = {
            let (layout, profile, width, height, top_inset, bottom_inset) = (
                layout.clone(),
                profile.clone(),
                item.width.clone(),
                item.height.clone(),
                top_inset.clone(),
                bottom_inset.clone(),
            );
            let (message_height, field_height, action_width, action_height) = (
                message.height.clone(),
                field.item.implicit_height.clone(),
                action.width.clone(),
                action.height.clone(),
            );
            move || {
                let metrics = profile.metrics.get();
                PlacementInput {
                    layout: Some(layout.get()),
                    width: f64::from(width.get()),
                    height: f64::from(height.get()),
                    top_inset: top_inset.get(),
                    bottom_inset: bottom_inset.get(),
                    height_dp: metrics.height_dp,
                    px_per_dp: profile.px_per_dp.get(),
                    scale: metrics.scale,
                    message_height: f64::from(message_height.get()),
                    field_height: f64::from(field_height.get()),
                    action_width: f64::from(action_width.get()),
                    action_height: f64::from(action_height.get()),
                }
            }
        };
        let column_rect = {
            let (layout, profile, width) = (layout.clone(), profile.clone(), item.width.clone());
            Memo::new(move || {
                column(&PlacementInput {
                    layout: Some(layout.get()),
                    width: f64::from(width.get()),
                    px_per_dp: profile.px_per_dp.get(),
                    scale: profile.metrics.get().scale,
                    ..PlacementInput::default()
                })
            })
        };
        let placement_memo = Memo::new(move || placement(&input()));
        {
            let column_rect = column_rect.clone();
            message.x.bind(move || column_rect.get().x as f32);
        }
        {
            let column_rect = column_rect.clone();
            message.width.bind(move || column_rect.get().width as f32);
        }
        {
            let placement_memo = placement_memo.clone();
            message
                .y
                .bind(move || placement_memo.get().message_y as f32);
        }
        {
            let (column_rect, implicit) = (column_rect.clone(), field.item.implicit_width.clone());
            field
                .item
                .width
                .bind(move || implicit.get().min(column_rect.get().width as f32));
        }
        {
            let (column_rect, width) = (column_rect.clone(), field.item.width.clone());
            field.item.x.bind(move || {
                let column = column_rect.get();
                (column.x + (column.width - f64::from(width.get())) / 2.0) as f32
            });
        }
        {
            let placement_memo = placement_memo.clone();
            field
                .item
                .y
                .bind(move || placement_memo.get().field_y as f32);
        }
        {
            let placement_memo = placement_memo.clone();
            action.x.bind(move || placement_memo.get().action_x as f32);
        }
        {
            let placement_memo = placement_memo.clone();
            action.y.bind(move || placement_memo.get().action_y as f32);
        }

        let bouncer = Rc::new(Bouncer {
            item,
            profile: profile.clone(),
            auth,
            top_inset,
            bottom_inset,
            layout,
            placement: placement_memo,
            field,
            parts: Parts {
                background,
                swipe_area,
                swipe,
                message,
                action,
                action_icon,
                action_text,
                action_hover,
                action_tap,
                subscriptions: RefCell::new(Vec::new()),
            },
        });
        let start_y = Rc::new(std::cell::Cell::new(0.0f64));
        let mut subscriptions = Vec::new();
        {
            let start_y = start_y.clone();
            subscriptions.push(
                bouncer
                    .parts
                    .swipe
                    .pressed
                    .connect(move |point| start_y.set(f64::from(point.position.y))),
            );
        }
        {
            let (weak, lock, profile): (Weak<Bouncer>, Weak<Lock>, _) = (
                Rc::downgrade(&bouncer),
                Rc::downgrade(lock),
                profile.clone(),
            );
            subscriptions.push(bouncer.parts.swipe.released.connect(move |point| {
                let distance = f64::from(point.position.y) - start_y.get();
                if distance >= profile.dp(lock_layout::SWIPE_THRESHOLD_DP) {
                    if let Some(lock) = lock.upgrade() {
                        lock.hide_bouncer();
                    }
                } else if let Some(bouncer) = weak.upgrade() {
                    bouncer.focus_input();
                }
            }));
        }
        *bouncer.parts.subscriptions.borrow_mut() = subscriptions;
        bouncer
    }

    /// `focusInput()`.
    pub fn focus_input(&self) {
        self.field.focus_input();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(layout: BouncerLayout, width: f64, height: f64, height_dp: f64) -> PlacementInput {
        PlacementInput {
            layout: Some(layout),
            width,
            height,
            top_inset: 24.0,
            bottom_inset: 0.0,
            height_dp,
            px_per_dp: 1.0,
            scale: 1.0,
            message_height: 30.0,
            field_height: 88.0,
            action_width: 100.0,
            action_height: 48.0,
        }
    }

    #[test]
    fn split_centres_the_column_on_the_end_half() {
        // 900 × 400 (SPLIT): halves of (900 - 48) / 2 = 426 from 24.
        let p = placement(&input(BouncerLayout::Split, 900.0, 400.0, 400.0));
        assert_eq!(p.column, Rect::new(450.0, 0.0, 426.0, 0.0));
        // The column 30 + 24 + 88 = 142 centred in 400 - 24 = 376: top = 24 + max(24, 117) = 141.
        assert_eq!(p.message_y, 141.0);
        assert_eq!(p.field_y, 141.0 + 30.0 + 24.0);
        // The action at the bottom of the start half.
        assert_eq!(p.action_x, 24.0 + (426.0 - 100.0) / 2.0);
        assert_eq!(p.action_y, 400.0 - 24.0 - 48.0);
        // A keyboard in the frame's place lifts the action.
        let mut lifted = input(BouncerLayout::Split, 900.0, 400.0, 400.0);
        lifted.bottom_inset = 100.0;
        let p = placement(&lifted);
        assert_eq!(p.action_y, 300.0 - 24.0 - 48.0);
        // (276 - 142) / 2 = 67 > 24.
        assert_eq!(p.message_y, 24.0 + 67.0);
    }

    #[test]
    fn below_weights_its_spacers() {
        // 700 × 1000: fixed = 48 + 30 + 24 + 88 + 24 + 48 + 48 = 310; usable 976; unit = (976 - 128 - 310) / 8.
        let p = placement(&input(BouncerLayout::Below, 700.0, 1000.0, 1000.0));
        let unit = (976.0 - 128.0 - 310.0) / 8.0;
        assert_eq!(p.column, Rect::new(24.0, 0.0, 652.0, 0.0));
        let message_y = 24.0 + 64.0 + 4.0 * unit + 48.0;
        assert_eq!(p.message_y, message_y);
        let field_y = message_y + 30.0 + unit + 24.0;
        assert_eq!(p.field_y, field_y);
        assert_eq!(p.action_y, field_y + 88.0 + unit + 24.0 + unit + 48.0);
        assert_eq!(p.action_x, 300.0);
    }

    #[test]
    fn standard_shrinks_its_spacers_together() {
        // 411 × 891: spacers 92, 64, 32, 48 = 236; free = 867 - 166 = 701: no shrinking.
        let p = placement(&input(BouncerLayout::Standard, 411.0, 891.0, 891.0));
        assert_eq!(p.message_y, 24.0 + 92.0);
        assert_eq!(p.field_y, 24.0 + 92.0 + 30.0 + 64.0);
        assert_eq!(p.action_y, 891.0 - 48.0 - 48.0);
        assert_eq!(p.action_x, (411.0 - 100.0) / 2.0);
        // 900 dp tall: the message spacer is 96 dp.
        let p = placement(&input(BouncerLayout::Standard, 411.0, 900.0, 900.0));
        assert_eq!(p.field_y - p.message_y - 30.0, 96.0);
        // Short: free = 300 - 24 - 166 = 110 of 236 wanted.
        let p = placement(&input(BouncerLayout::Standard, 411.0, 300.0, 300.0));
        let scale = 110.0 / 236.0;
        assert_eq!(p.message_y, 24.0 + 92.0 * scale);
        assert_eq!(p.field_y, 24.0 + 92.0 * scale + 30.0 + 64.0 * scale);
        assert_eq!(p.action_y, 300.0 - 48.0 - 48.0 * scale);
        // No room at all: the spacers vanish.
        let p = placement(&input(BouncerLayout::Standard, 411.0, 100.0, 100.0));
        assert_eq!(p.message_y, 24.0);
        // BESIDE (never chosen for a password) is laid out as STANDARD.
        assert_eq!(
            placement(&input(BouncerLayout::Beside, 411.0, 891.0, 891.0)),
            placement(&input(BouncerLayout::Standard, 411.0, 891.0, 891.0))
        );
    }

    #[test]
    fn dp_snaps_to_device_pixels() {
        // 1.5 px/dp at scale 1.5: 24 dp = 36 px; at 1.333 px/dp and scale 1: 24 dp = 32 px (31.99 rounded).
        let mut at = input(BouncerLayout::Standard, 600.0, 800.0, 800.0);
        at.px_per_dp = 1.5;
        at.scale = 1.5;
        assert_eq!(column(&at).x, 36.0);
        at.px_per_dp = 1.333;
        at.scale = 1.0;
        assert_eq!(column(&at).x, 32.0);
    }
}

#[cfg(test)]
mod item_tests {
    use std::time::Duration;

    use hypertk::core::EventLoop;
    use hypertk::core::geom::{Point, Size as WindowSize};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        lock: Rc<Lock>,
        window: HeadlessWindow,
        bouncer: Rc<Bouncer>,
        _event_loop: EventLoop,
    }

    fn fixture(width: f64, height: f64, diagonal: f64) -> Fixture {
        let event_loop = EventLoop::current().unwrap_or_else(|| EventLoop::new().unwrap());
        let shell = ShellContext::headless(HeadlessOptions {
            displays: Some(format!(r#"{{"HEADLESS-1": {{"diagonal": {diagonal}}}}}"#)),
            input: Some(r#"{"pointer": true, "keyboard": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let lock = Lock::new(&shell).unwrap();
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", width, height, 1.0));
        let window = HeadlessWindow::new(WindowSize::new(width as f32, height as f32));
        let bouncer = Bouncer::new(&shell, profile, &lock, &window.content_item());
        bouncer.item.anchors().fill(Some(&window.content_item()));
        window.frame(ms(1000));
        Fixture {
            lock,
            window,
            bouncer,
            _event_loop: event_loop,
        }
    }

    #[test]
    fn the_layout_by_size_class_and_the_placement_of_the_parts() {
        let f = fixture(720.0, 1280.0, 6.5);
        let metrics = f.bouncer.profile.metrics.get();
        assert_eq!(
            f.bouncer.layout.get(),
            lock_layout::bouncer_layout(metrics.width_dp, metrics.height_dp, false)
        );
        f.bouncer.top_inset.set(40.0);
        f.window.frame(ms(1100));
        let parts = &f.bouncer.parts;
        let expected = placement(&PlacementInput {
            layout: Some(f.bouncer.layout.get()),
            width: 720.0,
            height: 1280.0,
            top_inset: 40.0,
            bottom_inset: 0.0,
            height_dp: metrics.height_dp,
            px_per_dp: f.bouncer.profile.px_per_dp.get(),
            scale: metrics.scale,
            message_height: f64::from(parts.message.height.get()),
            field_height: f64::from(f.bouncer.field.item.implicit_height.get()),
            action_width: f64::from(parts.action.width.get()),
            action_height: f64::from(parts.action.height.get()),
        });
        assert_eq!(f.bouncer.placement.get(), expected);
        assert_eq!(parts.message.y.get(), expected.message_y as f32);
        assert_eq!(f.bouncer.field.item.y.get(), expected.field_y as f32);
        assert_eq!(parts.action.y.get(), expected.action_y as f32);
        assert_eq!(parts.message.text.get(), "Enter your password");
        assert_eq!(parts.action_text.text.get(), "Back");
        assert_eq!(parts.action_icon.name.get(), "arrow_back");
        // The field: at most 276 dp, centred in the column.
        let column = expected.column;
        let width = f64::from(f.bouncer.field.item.width.get());
        assert_eq!(width, f.bouncer.profile.dp(276.0).min(column.width));
        assert!(
            (f64::from(f.bouncer.field.item.x.get()) - (column.x + (column.width - width) / 2.0))
                .abs()
                < 1e-3
        );
        // A short wide screen is SPLIT.
        let f = fixture(1280.0, 400.0, 13.3);
        assert_eq!(f.bouncer.layout.get(), BouncerLayout::Split);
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

    /// An item's place in one of its ancestors.
    fn offset_in(item: &Item, ancestor: &Item) -> (f32, f32) {
        let (mut x, mut y) = (0.0, 0.0);
        let mut current = item.clone();
        while current != *ancestor {
            x += current.x.get();
            y += current.y.get();
            current = current.parent().expect("an ancestor");
        }
        (x, y)
    }

    #[test]
    fn the_back_buttons_row_is_centred_on_whole_pixels_as_qts_anchors_centre_it() {
        // Bouncer.qml: the Row `anchors.centerIn: parent`, the icon and the text `anchors.verticalCenter`. On a
        // 6.5-inch 720 × 1280 screen the action is 73 px tall around a 28 px row: Qt puts the icon at 23, not 22.5.
        let f = fixture(720.0, 1280.0, 6.5);
        let parts = &f.bouncer.parts;
        let (action, icon, text) = (&parts.action, &parts.action_icon.item, &parts.action_text);
        let row_width =
            icon.width.get() + f.bouncer.profile.dp(8.0) as f32 + text.implicit_width.get();
        let row_height = icon.height.get().max(text.implicit_height.get());
        let row_x = qt_centred(action.width.get(), row_width);
        let row_y = qt_centred(action.height.get(), row_height);
        assert_eq!(
            offset_in(icon, action),
            (row_x, row_y + qt_centred(row_height, icon.height.get()))
        );
        assert_eq!(
            offset_in(text, action),
            (
                row_x + icon.width.get() + f.bouncer.profile.dp(8.0) as f32,
                row_y + qt_centred(row_height, text.implicit_height.get())
            )
        );
        // The case the fixture is for: an odd action height around an even row.
        assert_eq!(action.height.get() % 2.0, 1.0);
    }

    #[test]
    fn the_back_button_is_as_wide_as_qt_makes_it() {
        // Bouncer.qml: `width: actionRow.implicitWidth + dp(48)`, the Row's implicit width the icon, 8 dp and the
        // label's implicitWidth. Qt's implicitWidth of "Back" in Google Sans Flex (weight ignored by the QML
        // runtime), observed with Qt 6.12 through Quickshell 0.3.2 in the rig: the advances plus the last glyph's
        // overhang, so 31.61 px at 14 px against advances of 30.61. Before HyperTK counted the overhang, the
        // Rust button was about 1 px narrower than the QML's (fleet-3 integration-p4).
        let qt_back_width = |pixel_size: f32| -> Option<f32> {
            [
                (12.0, 27.21875),
                (13.0, 28.421875),
                (14.0, 31.609375),
                (15.0, 32.78125),
                (16.0, 35.984375),
                (17.0, 37.171875),
                (18.0, 40.34375),
                (20.0, 44.734375),
                (21.0, 45.921875),
                (22.0, 49.109375),
            ]
            .iter()
            .find(|(size, _)| *size == pixel_size)
            .map(|&(_, width)| width)
        };
        // Texts need a font to have a size: the shell's own text font, from the crate's data directory.
        let mut db = hypertk::text::FontDb::new();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let fonts = crate::core::fonts::Fonts::load(&mut db, Some(&data));
        let family = fonts.text.get();
        assert_eq!(
            family, "Google Sans Flex",
            "the data directory's text font loads"
        );
        hypertk::elements::set_font_db(Rc::new(RefCell::new(db)));
        hypertk::elements::fonts_changed();
        let mut checked = 0;
        for (width, height, diagonal) in [
            (720.0, 1280.0, 6.5),
            (1280.0, 720.0, 13.3),
            (1920.0, 1080.0, 23.8),
        ] {
            let f = fixture(width, height, diagonal);
            let parts = &f.bouncer.parts;
            let text = &parts.action_text;
            text.font_families
                .set(vec![hypertk::text::Family::Name(family.clone())]);
            f.window.frame(ms(1100));
            let size = text.font_size.get();
            let Some(qt) = qt_back_width(size) else {
                continue;
            };
            // Qt sums advances truncated to 1/64 px; HyperTK keeps them whole (up to 0.05 px here).
            assert!(
                (text.implicit_width.get() - qt).abs() < 0.1,
                "at {size} px: {} against Qt's {qt}",
                text.implicit_width.get()
            );
            let profile = &f.bouncer.profile;
            let expected = parts.action_icon.item.width.get()
                + profile.dp(8.0) as f32
                + text.implicit_width.get()
                + profile.dp(48.0) as f32;
            assert!((parts.action.width.get() - expected).abs() < 1e-3);
            checked += 1;
        }
        assert!(
            checked >= 2,
            "the fixtures should give sizes Qt was observed at"
        );
    }

    #[test]
    fn back_and_a_swipe_down_close_it_and_a_click_keeps_the_focus() {
        let f = fixture(720.0, 1280.0, 6.5);
        f.lock.lock();
        f.lock.show_bouncer("");
        f.window.frame(ms(1100));
        // A click outside the field focuses it.
        f.window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            Point::new(30.0, 30.0),
            ms(1200),
        );
        f.window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            Point::new(30.0, 30.0),
            ms(1250),
        );
        assert!(f.bouncer.field.has_focus.get());
        assert!(f.lock.bouncer_shown.get());
        // A swipe down of 80 dp closes it.
        let down = f.bouncer.profile.dp(80.0) as f32;
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            Point::new(30.0, 300.0),
            ms(1300),
        );
        f.window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            Point::new(30.0, 300.0 + down),
            ms(1350),
        );
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            Point::new(30.0, 300.0 + down),
            ms(1400),
        );
        assert!(!f.lock.bouncer_shown.get());
        // The action ("Back").
        f.lock.show_bouncer("");
        let action = &f.bouncer.parts.action;
        let at = Point::new(
            action.x.get() + action.width.get() / 2.0,
            action.y.get() + action.height.get() / 2.0,
        );
        f.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, ms(1500));
        f.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, ms(1550));
        assert!(!f.lock.bouncer_shown.get());
    }
}
