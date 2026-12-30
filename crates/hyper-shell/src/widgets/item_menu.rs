// Ported from hyper-shell (Apache-2.0):
//   Widgets/ItemMenu.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: an action's JS object is `MenuAction`; the MouseAreas are exclusive `PointHandler`s (the card's swallows its
// presses, the outside one closes the menu after the press was delivered). The Column and its Repeater are laid out
// here: the rows are made again whenever `actions` changes (as a Repeater over a JS array does), stacked under the
// title. The card's width `min(width - 2 margin, max(dp(220), column.implicitWidth))` settles at `min(width - 2
// margin, dp(220))`: the column's children are as wide as the column, so its implicit width is the card's own.
// `iconSource` is an image's path (`file://` URLs are read as paths); a theme icon that is not found shows the
// symbol, as `Quickshell.iconPath(name, true)` giving "".
//
// Owner: shell-surfaces.

// Hosted by no P1 window (docs/SHELL.md, "Phase seams"): the home overlay (P3), the shade and heads-up (P2) host it.
#![allow(dead_code)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use hyper_shell_logic::geometry::Rect;
use hypertk::core::geom::{Color, Size};
use hypertk::input::{Buttons, DeviceSet, KeyEvent, Keysym};
use hypertk::text::Elide;
use hypertk::{
    Anim, GesturePolicy, HoverHandler, Image, ImageStatus, Item, Memo, PointHandler, Prop,
    Rectangle, Signal, TapHandler, Text, VAlign,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::widgets::icon::{self, CallLater, Icon};

/// An action of an item's menu: `{ label, icon, iconName, iconSource, launches, run, contextRun, enabled, separator,
/// submenu }`.
#[derive(Clone)]
pub struct MenuAction {
    pub label: String,
    /// A Material Symbols name.
    pub icon: String,
    /// A theme icon, preferred over `icon` when given.
    pub icon_name: String,
    /// An image's path or URL, preferred over both.
    pub icon_source: String,
    /// It starts something: `launched` follows.
    pub launches: bool,
    pub run: Option<Rc<dyn Fn()>>,
    /// A right click on the row (or a finger resting on it, which HyperWM turns into a right click) runs it
    /// instead of `run`.
    pub context_run: Option<Rc<dyn Fn()>>,
    /// False: shown dimmed, does nothing.
    pub enabled: bool,
    /// A divider line instead of a row.
    pub separator: bool,
    /// A chevron at the end.
    pub submenu: bool,
}

impl Default for MenuAction {
    fn default() -> Self {
        MenuAction {
            label: String::new(),
            icon: String::new(),
            icon_name: String::new(),
            icon_source: String::new(),
            launches: false,
            run: None,
            context_run: None,
            enabled: true,
            separator: false,
            submenu: false,
        }
    }
}

impl PartialEq for MenuAction {
    fn eq(&self, other: &Self) -> bool {
        let same = |a: &Option<Rc<dyn Fn()>>, b: &Option<Rc<dyn Fn()>>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        self.label == other.label
            && self.icon == other.icon
            && self.icon_name == other.icon_name
            && self.icon_source == other.icon_source
            && self.launches == other.launches
            && same(&self.run, &other.run)
            && same(&self.context_run, &other.context_run)
            && self.enabled == other.enabled
            && self.separator == other.separator
            && self.submenu == other.submenu
    }
}

/// `side`: where the card stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuSide {
    /// Below the item or above it, where there is more room.
    #[default]
    Auto,
    /// Before it, centred on it.
    Start,
}

/// One row of the Repeater (a delegate).
struct MenuRow {
    item: Rectangle,
    index: i32,
    separator: bool,
    tap: TapHandler,
    _hover: HoverHandler,
    /// The row's symbol icons (the icon and the chevron).
    _icons: Vec<Rc<Icon>>,
}

/// An item's popup menu, like Launcher3's long press popup: a list of actions next to the item. A press anywhere else
/// closes it (and goes no further), so do Escape and the menu key; the arrow keys and Enter work in it. Fill the window
/// or the layer it is drawn over with it; `card_rect` is where the menu stands, for the host's input region.
pub struct ItemMenu {
    /// The item (fill the host with it; visible while `opened`).
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub actions: Prop<Vec<MenuAction>>,
    /// `title`: a heading above the actions, "" for none.
    pub title: Prop<String>,
    /// `anchorRect`: the item, in this item's coordinates.
    pub anchor_rect: Prop<Rect>,
    pub opened: Prop<bool>,
    /// `currentRow`: the row the keyboard is on, -1 for none.
    pub current_row: Prop<i32>,
    /// `closesOnOutsidePress` (default true).
    pub closes_on_outside_press: Prop<bool>,
    pub side: Prop<MenuSide>,
    /// `reservedBottom`: the room at the bottom the card keeps out of.
    pub reserved_bottom: Prop<f64>,
    /// `limit`: `height - reservedBottom`.
    pub limit: Memo<f64>,
    /// `rowHeight`: `dp(touchFirst ? 52 : 40)`.
    pub row_height: Memo<f64>,
    /// `margin`: `dp(8)`.
    pub margin: Memo<f64>,
    /// `cardRect`: an empty rect while closed.
    pub card_rect: Memo<Rect>,
    /// `closed`.
    pub closed: Signal<()>,
    /// `launched`: an action that starts something ran.
    pub launched: Signal<()>,
    card: Rectangle,
    column: Item,
    title_text: Text,
    rows: RefCell<Vec<MenuRow>>,
    outside: PointHandler,
    _card_area: PointHandler,
    close_later: CallLater,
    shell: Shell,
}

/// `Qt.AllButtons`.
const ALL_BUTTONS: Buttons = Buttons(0x7f);

/// An `iconSource` as an image source: a `file://` URL or a path is a file, anything else an icon name.
fn image_source(source: &str) -> hypertk::image::ImageSource {
    if let Some(path) = source.strip_prefix("file://") {
        hypertk::image::ImageSource::Path(PathBuf::from(path))
    } else if source.starts_with('/') {
        hypertk::image::ImageSource::Path(PathBuf::from(source))
    } else {
        hypertk::image::ImageSource::Icon(source.to_owned())
    }
}

impl ItemMenu {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<ItemMenu> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let actions: Prop<Vec<MenuAction>> = Prop::new(Vec::new());
        let title = Prop::new(String::new());
        let anchor_rect = Prop::new(Rect::default());
        let opened = Prop::new(false);
        let current_row = Prop::new(-1);
        let closes_on_outside_press = Prop::new(true);
        let side = Prop::new(MenuSide::Auto);
        let reserved_bottom = Prop::new(0.0);

        // anchors.fill: parent.
        {
            let this = item.downgrade();
            item.width.bind(move || {
                this.upgrade()
                    .and_then(|item| item.parent())
                    .map_or(0.0, |parent| parent.width.get())
            });
        }
        {
            let this = item.downgrade();
            item.height.bind(move || {
                this.upgrade()
                    .and_then(|item| item.parent())
                    .map_or(0.0, |parent| parent.height.get())
            });
        }
        {
            let opened = opened.clone();
            item.visible.bind(move || opened.get());
        }

        let limit = {
            let (height, reserved) = (item.height.clone(), reserved_bottom.clone());
            Memo::new(move || f64::from(height.get()) - reserved.get())
        };
        let row_height = {
            let profile = profile.clone();
            Memo::new(move || {
                profile.dp(if profile.touch_first.get() {
                    52.0
                } else {
                    40.0
                })
            })
        };
        let margin = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(8.0))
        };
        // The Column's implicit height: the title (while there is one) and the rows.
        let column_height = {
            let (profile, actions, title, row_height) = (
                profile.clone(),
                actions.clone(),
                title.clone(),
                row_height.clone(),
            );
            Memo::new(move || {
                let row = row_height.get();
                let separator = profile.dp(9.0);
                let title = if title.with(String::is_empty) {
                    0.0
                } else {
                    row
                };
                title
                    + actions.with(|actions| {
                        actions
                            .iter()
                            .map(|action| if action.separator { separator } else { row })
                            .sum::<f64>()
                    })
            })
        };
        let card_width = {
            let (profile, width, margin) = (profile.clone(), item.width.clone(), margin.clone());
            Memo::new(move || (f64::from(width.get()) - 2.0 * margin.get()).min(profile.dp(220.0)))
        };
        let card_height = {
            let (profile, column_height) = (profile.clone(), column_height.clone());
            Memo::new(move || column_height.get() + profile.dp(16.0))
        };
        let below = {
            let (anchor, card_height, margin, limit) = (
                anchor_rect.clone(),
                card_height.clone(),
                margin.clone(),
                limit.clone(),
            );
            Memo::new(move || {
                let anchor = anchor.get();
                let height = card_height.get();
                let margin = margin.get();
                anchor.y + anchor.height + height + margin <= limit.get()
                    || anchor.y - height - margin < 0.0
            })
        };
        let card_x = {
            let (side, anchor, width, card_width, margin) = (
                side.clone(),
                anchor_rect.clone(),
                item.width.clone(),
                card_width.clone(),
                margin.clone(),
            );
            Memo::new(move || {
                let anchor = anchor.get();
                let card = card_width.get();
                let margin = margin.get();
                if side.get() == MenuSide::Start {
                    margin.max(anchor.x - card - margin)
                } else {
                    margin.max(
                        (f64::from(width.get()) - card - margin)
                            .min(anchor.x + (anchor.width - card) / 2.0),
                    )
                }
            })
        };
        let card_y = {
            let (profile, side, anchor, card_height, margin, limit, below) = (
                profile.clone(),
                side.clone(),
                anchor_rect.clone(),
                card_height.clone(),
                margin.clone(),
                limit.clone(),
                below.clone(),
            );
            Memo::new(move || {
                let anchor = anchor.get();
                let height = card_height.get();
                let margin = margin.get();
                let wanted = if side.get() == MenuSide::Start {
                    anchor.y + (anchor.height - height) / 2.0
                } else if below.get() {
                    anchor.y + anchor.height - profile.dp(8.0)
                } else {
                    anchor.y - height + profile.dp(8.0)
                };
                margin.max((limit.get() - height - margin).min(wanted))
            })
        };
        let card_rect = {
            let (opened, x, y, w, h) = (
                opened.clone(),
                card_x.clone(),
                card_y.clone(),
                card_width.clone(),
                card_height.clone(),
            );
            Memo::new(move || {
                if opened.get() {
                    Rect::new(x.get(), y.get(), w.get(), h.get())
                } else {
                    Rect::default()
                }
            })
        };

        // The menu closes once the press has been delivered: hidden while it is, this area would not keep the press,
        // and the pointer handlers under the menu would take it (the shade's empty space would close the shade).
        let outside = PointHandler::new(&item);
        outside.exclusive.set(true);
        outside.accepted_buttons.set(ALL_BUTTONS);
        {
            let closes = closes_on_outside_press.clone();
            outside.enabled.bind(move || closes.get());
        }

        let card = Rectangle::new();
        item.add_child(&card);
        {
            let w = card_width.clone();
            card.width.bind(move || w.get() as f32);
        }
        {
            let h = card_height.clone();
            card.height.bind(move || h.get() as f32);
        }
        {
            let x = card_x.clone();
            card.x.bind(move || x.get() as f32);
        }
        {
            let y = card_y.clone();
            card.y.bind(move || y.get() as f32);
        }
        {
            let profile = profile.clone();
            card.radius
                .bind(move || profile.surface_radius(16.0) as f32);
        }
        {
            let theme = theme.clone();
            card.color
                .bind(move || theme.surface_container_highest.get());
        }
        {
            let theme = theme.clone();
            card.border_color.bind(move || theme.outline_variant.get());
        }
        card.border_width.set(1.0);
        {
            let opened = opened.clone();
            card.opacity
                .bind(move || if opened.get() { 1.0 } else { 0.0 });
        }
        card.opacity.behavior(Anim::duration_ms(120));

        // Keeps the presses on the card from reaching the one that closes the menu.
        let card_area = PointHandler::new(&card);
        card_area.exclusive.set(true);
        card_area.accepted_buttons.set(ALL_BUTTONS);

        let column = Item::new();
        card.add_child(&column);
        {
            let profile = profile.clone();
            column.y.bind(move || profile.dp(8.0) as f32);
        }
        {
            let width = card.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let h = column_height.clone();
            column.height.bind(move || h.get() as f32);
        }

        let title_text = icon::text(shell);
        column.add_child(&title_text);
        {
            let profile = profile.clone();
            title_text.x.bind(move || profile.dp(16.0) as f32);
        }
        {
            let (width, x) = (column.width.clone(), title_text.x.clone());
            title_text.width.bind(move || width.get() - 2.0 * x.get());
        }
        {
            let (title, row_height) = (title.clone(), row_height.clone());
            title_text.height.bind(move || {
                if title.with(String::is_empty) {
                    0.0
                } else {
                    row_height.get() as f32
                }
            });
        }
        {
            let title = title.clone();
            title_text
                .visible
                .bind(move || !title.with(String::is_empty));
        }
        title_text.vertical_alignment.set(VAlign::Center);
        title_text.elide.set(Elide::End);
        {
            let title = title.clone();
            title_text.text.bind(move || title.get());
        }
        {
            let theme = theme.clone();
            title_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let profile = profile.clone();
            title_text
                .font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        title_text.font_weight.set(icon::MEDIUM);

        Rc::new_cyclic(|this: &Weak<ItemMenu>| {
            let close_later = CallLater::new();
            {
                let (weak, close_later) = (this.clone(), close_later.clone());
                outside
                    .pressed
                    .connect(move |_| {
                        let weak = weak.clone();
                        close_later.call(move || {
                            if let Some(menu) = weak.upgrade() {
                                menu.close();
                            }
                        });
                    })
                    .detach();
            }
            {
                let weak = this.clone();
                actions
                    .on_change(move |_| {
                        if let Some(menu) = weak.upgrade() {
                            menu.rebuild_rows();
                        }
                    })
                    .detach();
            }
            ItemMenu {
                item,
                profile,
                actions,
                title,
                anchor_rect,
                opened,
                current_row,
                closes_on_outside_press,
                side,
                reserved_bottom,
                limit,
                row_height,
                margin,
                card_rect,
                closed: Signal::new(),
                launched: Signal::new(),
                card,
                column,
                title_text,
                rows: RefCell::new(Vec::new()),
                outside,
                _card_area: card_area,
                close_later,
                shell: shell.clone(),
            }
        })
    }

    /// The Repeater: one row per action, stacked under the title.
    fn rebuild_rows(self: &Rc<Self>) {
        for row in self.rows.borrow_mut().drain(..) {
            row.item.destroy();
        }
        let actions = self.actions.get_untracked();
        let mut rows = Vec::with_capacity(actions.len());
        let mut above: Vec<Rectangle> = Vec::new();
        for (index, action) in actions.into_iter().enumerate() {
            let row = self.make_row(index as i32, action, &above);
            above.push(row.item.clone());
            rows.push(row);
        }
        *self.rows.borrow_mut() = rows;
    }

    /// A row (the Repeater's delegate).
    fn make_row(self: &Rc<Self>, index: i32, action: MenuAction, above: &[Rectangle]) -> MenuRow {
        let shell = &self.shell;
        let theme = shell.theme.clone();
        let profile = self.profile.clone();
        let separator = action.separator;
        let active = !separator && action.enabled;
        let row = Rectangle::new();
        self.column.add_child(&row);
        {
            let width = self.column.width.clone();
            row.width.bind(move || width.get());
        }
        {
            let (profile, row_height) = (profile.clone(), self.row_height.clone());
            row.height.bind(move || {
                if separator {
                    profile.dp(9.0) as f32
                } else {
                    row_height.get() as f32
                }
            });
        }
        {
            let title = self.title_text.height.clone();
            let above: Vec<Prop<f32>> = above.iter().map(|row| row.height.clone()).collect();
            row.y
                .bind(move || title.get() + above.iter().map(Prop::get).sum::<f32>());
        }
        let hover = HoverHandler::new(&row);
        hover.enabled.set(active);
        hover.accepted_devices.set(
            DeviceSet::of(hypertk::input::DeviceClass::Mouse)
                | DeviceSet::of(hypertk::input::DeviceClass::TouchPad),
        );
        // A finger's tap still reaches a handler that accepts the left button. It takes the press for itself, so
        // that the handlers under the menu do not take it too (the shade's empty space would close the shade on the
        // same click).
        let tap = TapHandler::new(&row);
        tap.enabled.set(active);
        let primary = Buttons::default().with(hypertk::input::Button::Primary);
        tap.accepted_buttons.set(if action.context_run.is_some() {
            primary.with(hypertk::input::Button::Secondary)
        } else {
            primary
        });
        tap.gesture_policy.set(GesturePolicy::ReleaseWithinBounds);
        {
            let weak = Rc::downgrade(self);
            tap.tapped
                .connect(move |event| {
                    if let Some(menu) = weak.upgrade() {
                        menu.run(index, event.button == hypertk::input::Button::Secondary);
                    }
                })
                .detach();
        }
        {
            let (theme, pressed, hovered, current) = (
                theme.clone(),
                tap.pressed.clone(),
                hover.hovered.clone(),
                self.current_row.clone(),
            );
            row.color.bind(move || {
                if !active {
                    return Color::TRANSPARENT;
                }
                let alpha = if pressed.get() {
                    0.12
                } else if hovered.get() || current.get() == index {
                    0.08
                } else {
                    0.0
                };
                Theme::with_alpha(theme.surface_text.get(), alpha)
            });
        }
        let dim = if active { 1.0 } else { 0.38 };
        let mut icons = Vec::new();

        // A divider between groups of entries (a DBusMenu separator).
        if separator {
            let line = Rectangle::new();
            row.add_child(&line);
            {
                let profile = profile.clone();
                line.x.bind(move || profile.dp(16.0) as f32);
            }
            {
                let (width, x) = (row.width.clone(), line.x.clone());
                line.width.bind(move || width.get() - 2.0 * x.get());
            }
            line.height.set(1.0);
            line.anchors().vertical_center(Some(row.vertical_center()));
            {
                let theme = theme.clone();
                line.color.bind(move || theme.outline_variant.get());
            }
        } else {
            // The image: `iconSource`, else the theme's `iconName`; without either the symbol.
            let image_shown: Memo<bool> = if !action.icon_source.is_empty() {
                let image = Image::new();
                row.add_child(&image);
                image.source.set(Some(image_source(&action.icon_source)));
                Self::place_image(&profile, &row, &image, dim);
                {
                    let width = image.width.clone();
                    image
                        .source_size
                        .bind(move || Some(Size::new(width.get() * 2.0, width.get() * 2.0)));
                }
                image.smooth.set(true);
                Memo::new(|| true)
            } else if !action.icon_name.is_empty() {
                let image = hypertk::Icon::themed(&action.icon_name);
                row.add_child(&image);
                Self::place_image(&profile, &row, &image, dim);
                {
                    let width = image.width.clone();
                    image.size.bind(move || width.get());
                }
                let status = image.status.clone();
                let shown = Memo::new(move || status.get() != ImageStatus::Error);
                {
                    let shown = shown.clone();
                    image.visible.bind(move || shown.get());
                }
                shown
            } else {
                Memo::new(|| false)
            };
            let symbol = Icon::new(shell);
            row.add_child(&symbol.item);
            {
                let profile = profile.clone();
                symbol.item.x.bind(move || profile.dp(16.0) as f32);
            }
            symbol
                .item
                .anchors()
                .vertical_center(Some(row.vertical_center()));
            {
                let shown = image_shown.clone();
                symbol.item.visible.bind(move || !shown.get());
            }
            symbol.name.set(action.icon.clone());
            {
                let profile = profile.clone();
                symbol.size.bind(move || profile.dp(20.0));
            }
            {
                let theme = theme.clone();
                symbol.color.bind(move || theme.surface_text.get());
            }
            symbol.item.opacity.set(dim);
            icons.push(symbol);

            let label = icon::text(shell);
            row.add_child(&label);
            {
                let profile = profile.clone();
                label.x.bind(move || profile.dp(52.0) as f32);
            }
            {
                let (profile, width, x, submenu) = (
                    profile.clone(),
                    row.width.clone(),
                    label.x.clone(),
                    action.submenu,
                );
                label.width.bind(move || {
                    width.get() - x.get() - profile.dp(if submenu { 44.0 } else { 16.0 }) as f32
                });
            }
            label.anchors().vertical_center(Some(row.vertical_center()));
            label.elide.set(Elide::End);
            label.text.set(action.label.clone());
            {
                let theme = theme.clone();
                label.color.bind(move || theme.surface_text.get());
            }
            label.opacity.set(dim);
            {
                let profile = profile.clone();
                label
                    .font_size
                    .bind(move || icon::pixel_size(profile.dp(14.0)));
            }
        }
        if action.submenu {
            let chevron = Icon::new(shell);
            row.add_child(&chevron.item);
            chevron.item.anchors().right(Some(row.right()));
            {
                let (profile, margin) =
                    (profile.clone(), chevron.item.anchors().right_margin.clone());
                margin.bind(move || profile.dp(12.0) as f32);
            }
            chevron
                .item
                .anchors()
                .vertical_center(Some(row.vertical_center()));
            chevron.name.set("chevron_right".into());
            {
                let profile = profile.clone();
                chevron.size.bind(move || profile.dp(20.0));
            }
            {
                let theme = theme.clone();
                chevron.color.bind(move || theme.surface_variant_text.get());
            }
            chevron.item.opacity.set(dim);
            icons.push(chevron);
        }
        MenuRow {
            item: row,
            index,
            separator,
            tap,
            _hover: hover,
            _icons: icons,
        }
    }

    /// An image of a row: `x: dp(16)`, centred vertically, `dp(20)` square, dimmed while not active.
    fn place_image(profile: &Rc<ScreenProfile>, row: &Rectangle, image: &Item, dim: f32) {
        {
            let profile = profile.clone();
            image.x.bind(move || profile.dp(16.0) as f32);
        }
        image.anchors().vertical_center(Some(row.vertical_center()));
        {
            let profile = profile.clone();
            image.width.bind(move || profile.dp(20.0) as f32);
        }
        {
            let width = image.width.clone();
            image.height.bind(move || width.get());
        }
        image.opacity.set(dim);
    }

    /// `open(list, rect, fromKeyboard)`.
    pub fn open(&self, actions: Vec<MenuAction>, rect: Rect, from_keyboard: bool) {
        self.actions.set(actions);
        self.anchor_rect.set(rect);
        self.current_row.set(if from_keyboard {
            self.next_runnable(-1, 1)
        } else {
            -1
        });
        self.opened.set(true);
    }

    /// `close()`.
    pub fn close(&self) {
        if !self.opened.get_untracked() {
            return;
        }
        self.opened.set(false);
        self.closed.emit(());
    }

    /// `runnable(index)`: whether the row at index can run: not a divider, not disabled.
    pub fn runnable(&self, index: i32) -> bool {
        if index < 0 {
            return false;
        }
        self.actions.with(|actions| {
            actions
                .get(index as usize)
                .is_some_and(|row| !row.separator && row.enabled)
        })
    }

    /// `run(index, context)`: runs the row at index: its `contextRun` for a right click (context) where it has one,
    /// else its `run`.
    pub fn run(&self, index: i32, context: bool) {
        if !self.runnable(index) {
            return;
        }
        let Some(row) = hypertk::untracked(|| {
            self.actions
                .with(|actions| actions.get(index as usize).cloned())
        }) else {
            return;
        };
        let contextual = context && row.context_run.is_some();
        self.close();
        if contextual {
            if let Some(run) = &row.context_run {
                run();
            }
            return;
        }
        if let Some(run) = &row.run {
            run();
        }
        if row.launches {
            self.launched.emit(());
        }
    }

    /// `nextRunnable(from, step)`: the next runnable row from `from` going `step` (1 or -1), round the list; -1 when
    /// there is none.
    pub fn next_runnable(&self, from: i32, step: i32) -> i32 {
        let count = self.actions.with(Vec::len) as i32;
        for i in 1..=count {
            let index = ((from + step * i) % count + count) % count;
            if self.runnable(index) {
                return index;
            }
        }
        -1
    }

    /// `playTap(x, y)`: a tap played at (x, y) in this item's coordinates; whether the menu took it. The row there
    /// runs, outside the card the menu closes.
    pub fn play_tap(&self, x: f64, y: f64) -> bool {
        if !self.opened.get_untracked() {
            return false;
        }
        let card_x = f64::from(self.card.x.get_untracked());
        let card_y = f64::from(self.card.y.get_untracked());
        let card_w = f64::from(self.card.width.get_untracked());
        let card_h = f64::from(self.card.height.get_untracked());
        // column.mapFromItem(root, x, y)
        let px = x - card_x - f64::from(self.column.x.get_untracked());
        let py = y - card_y - f64::from(self.column.y.get_untracked());
        let column_width = f64::from(self.column.width.get_untracked());
        if px < 0.0
            || px > column_width
            || x < card_x
            || x > card_x + card_w
            || y < card_y
            || y > card_y + card_h
        {
            let closes = self.closes_on_outside_press.get_untracked();
            if closes {
                self.close();
            }
            return closes;
        }
        // column.childAt(point.x, point.y): the topmost visible child there; only rows have a rowIndex.
        let hit = self.rows.borrow().iter().rev().find_map(|row| {
            let top = f64::from(row.item.y.get_untracked());
            let height = f64::from(row.item.height.get_untracked());
            let width = f64::from(row.item.width.get_untracked());
            (px >= 0.0 && px <= width && py >= top && py <= top + height).then_some(row.index)
        });
        if let Some(index) = hit {
            self.run(index, false);
        }
        true
    }

    /// `handleKey(event)`: whether the key was the menu's.
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        if !self.opened.get_untracked() || self.actions.with(Vec::is_empty) {
            return false;
        }
        match event.keysym {
            Keysym::ESCAPE | Keysym::MENU => self.close(),
            Keysym::DOWN => self
                .current_row
                .set(self.next_runnable(self.current_row.get_untracked(), 1)),
            Keysym::UP => {
                let current = self.current_row.get_untracked();
                self.current_row
                    .set(self.next_runnable(if current < 0 { 0 } else { current }, -1));
            }
            Keysym::RETURN | Keysym::KP_ENTER => {
                let current = self.current_row.get_untracked();
                self.run(
                    if current >= 0 {
                        current
                    } else {
                        self.next_runnable(-1, 1)
                    },
                    false,
                );
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use hypertk::core::EventLoop;
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        menu: Rc<ItemMenu>,
    }

    fn fixture(input: &str) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(hypertk::core::geom::Size::new(1280.0, 720.0));
        let menu = ItemMenu::new(&shell, profile.clone());
        window.content_item().add_child(&menu.item);
        Fixture {
            shell,
            profile,
            window,
            menu,
        }
    }

    fn counter() -> (Rc<Cell<u32>>, Rc<dyn Fn()>) {
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        (count, Rc::new(move || c.set(c.get() + 1)))
    }

    fn row(label: &str, run: Option<Rc<dyn Fn()>>) -> MenuAction {
        MenuAction {
            label: label.into(),
            icon: "check".into(),
            run,
            ..MenuAction::default()
        }
    }

    #[test]
    fn card_placement() {
        let f = fixture(r#"{"pointer": true}"#);
        let dp = |v: f64| f.profile.dp(v);
        let actions = vec![row("One", None), row("Two", None)];
        // Below the item: the card's top 8 dp above the item's bottom.
        f.menu
            .open(actions.clone(), Rect::new(600.0, 100.0, 80.0, 80.0), false);
        let height = 2.0 * dp(40.0) + dp(16.0);
        let width = dp(220.0);
        assert_eq!(
            f.menu.card_rect.get(),
            Rect::new(600.0 + (80.0 - width) / 2.0, 180.0 - dp(8.0), width, height)
        );
        // Above an item near the bottom.
        f.menu.anchor_rect.set(Rect::new(600.0, 640.0, 80.0, 70.0));
        let rect = f.menu.card_rect.get();
        assert_eq!(rect.y, 640.0 - height + dp(8.0));
        // Start: before the item, centred on it.
        f.menu.side.set(MenuSide::Start);
        f.menu.anchor_rect.set(Rect::new(1200.0, 300.0, 60.0, 60.0));
        let rect = f.menu.card_rect.get();
        assert_eq!(rect.x, 1200.0 - width - dp(8.0));
        assert_eq!(rect.y, 300.0 + (60.0 - height) / 2.0);
        // The reserved bottom keeps the card above it.
        f.menu.side.set(MenuSide::Auto);
        f.menu.reserved_bottom.set(300.0);
        f.menu.anchor_rect.set(Rect::new(600.0, 500.0, 80.0, 80.0));
        assert_eq!(f.menu.limit.get(), 420.0);
        let rect = f.menu.card_rect.get();
        assert!(rect.y + rect.height <= 420.0 - dp(8.0) + 1e-9);
        // A title adds a row; closed, the rect is empty.
        f.menu.title.set("Files".into());
        assert_eq!(f.menu.card_rect.get().height, height + dp(40.0));
        f.menu.close();
        assert_eq!(f.menu.card_rect.get(), Rect::default());
        assert!(!f.menu.item.visible.get());
        let _ = &f.shell;
    }

    #[test]
    fn next_runnable_and_keys() {
        let f = fixture(r#"{"pointer": true}"#);
        let (runs, run) = counter();
        let (launches, _) = counter();
        {
            let launches = launches.clone();
            f.menu
                .launched
                .connect(move |_| launches.set(launches.get() + 1))
                .detach();
        }
        let actions = vec![
            MenuAction {
                separator: true,
                ..MenuAction::default()
            },
            MenuAction {
                launches: true,
                ..row("Open", Some(run.clone()))
            },
            MenuAction {
                enabled: false,
                ..row("Disabled", None)
            },
            MenuAction {
                separator: true,
                ..MenuAction::default()
            },
            row("Pin", Some(run.clone())),
        ];
        f.menu
            .open(actions, Rect::new(100.0, 100.0, 50.0, 50.0), true);
        // From the keyboard: the first runnable row.
        assert_eq!(f.menu.current_row.get(), 1);
        assert_eq!(f.menu.next_runnable(1, 1), 4);
        assert_eq!(f.menu.next_runnable(4, 1), 1);
        assert_eq!(f.menu.next_runnable(1, -1), 4);
        assert!(!f.menu.runnable(0) && !f.menu.runnable(2) && f.menu.runnable(4));
        let key = |keysym| {
            f.window
                .key_event(keysym, 0, hypertk::input::KeyState::Pressed, None, ms(1))
        };
        assert!(f.menu.handle_key(&key(Keysym::DOWN)));
        assert_eq!(f.menu.current_row.get(), 4);
        assert!(f.menu.handle_key(&key(Keysym::UP)));
        assert_eq!(f.menu.current_row.get(), 1);
        assert!(!f.menu.handle_key(&key(Keysym::TAB)));
        assert!(f.menu.handle_key(&key(Keysym::RETURN)));
        assert_eq!((runs.get(), launches.get()), (1, 1));
        assert!(!f.menu.opened.get());
        assert!(
            !f.menu.handle_key(&key(Keysym::ESCAPE)),
            "closed: not the menu's"
        );
        f.menu.open(
            f.menu.actions.get(),
            Rect::new(100.0, 100.0, 50.0, 50.0),
            false,
        );
        assert_eq!(f.menu.current_row.get(), -1);
        let closed = Rc::new(Cell::new(0));
        {
            let closed = closed.clone();
            f.menu
                .closed
                .connect(move |_| closed.set(closed.get() + 1))
                .detach();
        }
        assert!(f.menu.handle_key(&key(Keysym::MENU)));
        assert_eq!(closed.get(), 1);
        // No runnable row at all.
        f.menu.actions.set(vec![MenuAction {
            separator: true,
            ..MenuAction::default()
        }]);
        assert_eq!(f.menu.next_runnable(-1, 1), -1);
    }

    #[test]
    fn play_tap_and_context_run() {
        let f = fixture(r#"{"pointer": true}"#);
        let dp = |v: f64| f.profile.dp(v);
        let (runs, run) = counter();
        let (contexts, context_run) = counter();
        let actions = vec![
            row("First", Some(run.clone())),
            MenuAction {
                context_run: Some(context_run.clone()),
                ..row("Second", Some(run.clone()))
            },
        ];
        f.menu
            .open(actions.clone(), Rect::new(100.0, 100.0, 60.0, 60.0), false);
        f.window.frame(ms(1000));
        let card = f.menu.card_rect.get();
        // The second row's middle.
        let x = card.x + 20.0;
        let y = card.y + dp(8.0) + dp(40.0) * 1.5;
        assert!(f.menu.play_tap(x, y));
        assert_eq!(runs.get(), 1);
        assert!(!f.menu.opened.get());
        // Outside the card: closes and takes it.
        f.menu
            .open(actions.clone(), Rect::new(100.0, 100.0, 60.0, 60.0), false);
        assert!(f.menu.play_tap(1000.0, 600.0));
        assert!(!f.menu.opened.get());
        f.menu.closes_on_outside_press.set(false);
        f.menu
            .open(actions.clone(), Rect::new(100.0, 100.0, 60.0, 60.0), false);
        assert!(!f.menu.play_tap(1000.0, 600.0));
        assert!(f.menu.opened.get());
        // A right click on the row with a contextRun runs it instead.
        f.menu.closes_on_outside_press.set(true);
        f.window.frame(ms(1100));
        let at = hypertk::core::geom::Point::new(x as f32, y as f32);
        f.window.mouse(
            MotionAction::Down,
            hypertk::input::Button::Secondary,
            at,
            ms(1200),
        );
        f.window.mouse(
            MotionAction::Up,
            hypertk::input::Button::Secondary,
            at,
            ms(1250),
        );
        assert_eq!((runs.get(), contexts.get()), (1, 1));
        assert!(!f.menu.opened.get());
        // A press outside the card closes the menu after the press (Qt.callLater).
        f.menu
            .open(actions, Rect::new(100.0, 100.0, 60.0, 60.0), false);
        f.window.frame(ms(1300));
        let outside = hypertk::core::geom::Point::new(1000.0, 600.0);
        f.window
            .motion(MotionAction::Down, DeviceClass::Mouse, outside, ms(1400));
        assert!(
            f.menu.opened.get(),
            "still open while the press is delivered"
        );
        EventLoop::current()
            .expect("the window's loop")
            .dispatch(Some(Duration::ZERO))
            .expect("dispatch");
        assert!(!f.menu.opened.get());
        f.window
            .motion(MotionAction::Up, DeviceClass::Mouse, outside, ms(1450));
    }
}
