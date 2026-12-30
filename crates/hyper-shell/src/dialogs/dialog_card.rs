// hyper-shell, no QML counterpart: the shell dialogs' card, in the look of Modules/Home/UninstallDialog.qml (the
// Material 3 dialog the shell and hyper-dialog share: docs/DIALOG.md section 5): width `min(560 dp, max(280 dp,
// min(area width − 48 dp, 400 dp)))`, radius 28 dp, `surfaceContainerHigh`, padding 24 dp, a column with spacing 16 dp:
// an optional icon (24 dp, `secondary`), the heading (24 dp, `surfaceText`, wrapped), the message (14 dp,
// `surfaceVariantText`, line height 20 dp), the dialog's own content, the buttons (text buttons 40 dp high, label
// `primary` 14 dp Medium, state layer `primary` 12 % pressed / 8 % hovered or focused, right-aligned, spacing 8 dp,
// stacked when too wide).
//
// With an icon, the icon and the heading are centred (Material 3's dialog with a hero icon); without, both start-aligned
// as UninstallDialog's. A disabled button's label is `surfaceText` at 38 % (Material 3's disabled content) and takes no
// press. The keyboard moves among the enabled buttons: Tab and Right to the next (from none: the first, after the last:
// the first), Shift+Tab and Left to the previous (from none: the last), as hyper-dialog's ButtonFocus; Space presses
// the focused button, Return and Enter the focused one or, with none focused, the default one.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::geometry::Rect;
use hypertk::core::geom::{Color, Point};
use hypertk::input::{DeviceSet, KeyEvent, Keysym};
use hypertk::text::{LineHeight, Wrap};
use hypertk::{
    Column, HAlign, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, Signal, Subscription,
    TapHandler, Text,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::dialogs::dialog_window::{ALL_BUTTONS, DialogWindow};
use crate::widgets::icon::{self, Icon};

/// A button of the card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogButton {
    pub label: String,
    pub enabled: bool,
    /// The button Enter presses when no other has the keyboard focus (the confirming one).
    pub default: bool,
}

impl DialogButton {
    /// An enabled button.
    pub fn new(label: &str, enabled: bool, default: bool) -> DialogButton {
        DialogButton {
            label: label.to_owned(),
            enabled,
            default,
        }
    }
}

/// The card.
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct DialogCard {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// A Material Symbols name over the heading, "" for none.
    pub icon: Prop<String>,
    /// The heading, "" for none.
    pub title: Prop<String>,
    /// The message, "" for none.
    pub message: Prop<String>,
    /// The message's colour: `surfaceVariantText` unless set (a secrets dialog's "did not work" is `error`).
    pub message_color: Prop<Color>,
    /// The dialog's own items go here (between the message and the buttons); its height follows its implicit height.
    pub content: Item,
    /// The buttons, in order.
    pub buttons: Prop<Vec<DialogButton>>,
    /// The button the keyboard is on, -1 for none (Tab, Shift+Tab, Left, Right move it; as hyper-dialog's ButtonFocus).
    pub current_button: Prop<i32>,
    /// The card's width.
    pub width: Memo<f64>,
    /// A button was pressed (by pointer, Space or Enter), by index.
    pub button_clicked: Signal<usize>,
    parts: CardParts,
}

/// The card's children.
#[allow(dead_code, reason = "the children live as long as the card")]
struct CardParts {
    theme: Rc<Theme>,
    background: Rectangle,
    swallow: Item,
    swallow_points: PointHandler,
    column: Column,
    glyph: Rc<Icon>,
    heading: Text,
    body: Text,
    button_box: Item,
    views: RefCell<Vec<ButtonView>>,
    padding: Memo<f64>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// One text button.
#[allow(dead_code, reason = "the handlers live as long as the button")]
struct ButtonView {
    face: Rectangle,
    label: Text,
    enabled: Prop<bool>,
    hover: HoverHandler,
    tap: TapHandler,
}

/// The card's width in px for the width of the area it stands in: `min(560 dp, max(280 dp, min(area − 48 dp, 400 dp)))`.
pub fn card_width(profile: &ScreenProfile, area_width: f64) -> f64 {
    profile.dp(560.0).min(
        profile
            .dp(280.0)
            .max((area_width - 2.0 * profile.dp(24.0)).min(profile.dp(400.0))),
    )
}

/// Where the buttons go in a box `width` wide: one row right-aligned when they fit (spacing 8 dp), else stacked and
/// right-aligned (spacing 8 dp); the box's height. A top padding of 8 dp comes first.
fn button_layout(
    widths: &[f64],
    height: f64,
    width: f64,
    gap: f64,
    top: f64,
) -> (Vec<(f64, f64)>, f64) {
    if widths.is_empty() {
        return (Vec::new(), 0.0);
    }
    let row: f64 = widths.iter().sum::<f64>() + gap * (widths.len() - 1) as f64;
    if row <= width {
        let mut x = width - row;
        let places = widths
            .iter()
            .map(|w| {
                let place = (x, top);
                x += w + gap;
                place
            })
            .collect();
        (places, top + height)
    } else {
        let places = widths
            .iter()
            .enumerate()
            .map(|(index, w)| (width - w, top + index as f64 * (height + gap)))
            .collect();
        let count = widths.len() as f64;
        (places, top + count * height + (count - 1.0) * gap)
    }
}

impl DialogCard {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<DialogCard> {
        let theme = shell.theme.clone();
        let background = Rectangle::new();
        let item = background.item.clone();
        let icon = Prop::new(String::new());
        let title = Prop::new(String::new());
        let message = Prop::new(String::new());
        let message_color = {
            let theme = theme.clone();
            Prop::bound(move || theme.surface_variant_text.get())
        };
        let buttons: Prop<Vec<DialogButton>> = Prop::new(Vec::new());
        let current_button = Prop::new(-1);
        let button_clicked: Signal<usize> = Signal::new();
        let width = {
            let profile = profile.clone();
            Memo::new(move || card_width(&profile, profile.work_area.get().width))
        };
        let padding = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(24.0))
        };
        {
            let width = width.clone();
            item.width.bind(move || width.get() as f32);
        }
        {
            let profile = profile.clone();
            background
                .radius
                .bind(move || profile.surface_radius(28.0) as f32);
        }
        {
            let theme = theme.clone();
            background
                .color
                .bind(move || theme.surface_container_high.get());
        }
        // Presses of any button on the card stay on it (an exclusive handler under the card's items;
        // `Qt.AllButtons` as UninstallDialog.qml's card MouseArea).
        let swallow = Item::new();
        item.add_child(&swallow);
        swallow.anchors().fill(Some(&item));
        let swallow_points = PointHandler::new(&swallow);
        swallow_points.exclusive.set(true);
        swallow_points.accepted_buttons.set(ALL_BUTTONS);

        let column = Column::new();
        item.add_child(&column);
        {
            let padding = padding.clone();
            column.x.bind(move || padding.get() as f32);
        }
        {
            let padding = padding.clone();
            column.y.bind(move || padding.get() as f32);
        }
        {
            let (width, padding) = (width.clone(), padding.clone());
            column
                .width
                .bind(move || (width.get() - 2.0 * padding.get()) as f32);
        }
        {
            let profile = profile.clone();
            column.spacing.bind(move || profile.dp(16.0) as f32);
        }
        {
            let (height, padding) = (column.implicit_height.clone(), padding.clone());
            item.height
                .bind(move || height.get() + 2.0 * padding.get() as f32);
        }

        let has_icon = {
            let icon = icon.clone();
            Memo::new(move || icon.with(|icon| !icon.is_empty()))
        };
        let glyph = Icon::new(shell);
        column.add_child(&glyph.item);
        {
            let icon = icon.clone();
            glyph.name.bind(move || icon.get());
        }
        {
            let has_icon = has_icon.clone();
            glyph.item.visible.bind(move || has_icon.get());
        }
        {
            let profile = profile.clone();
            glyph.size.bind(move || profile.dp(24.0));
        }
        {
            let theme = theme.clone();
            glyph.color.bind(move || theme.secondary.get());
        }
        {
            let (column_width, glyph_width) = (column.width.clone(), glyph.item.width.clone());
            glyph
                .item
                .x
                .bind(move || ((column_width.get() - glyph_width.get()) / 2.0).round());
        }

        let heading = icon::text(shell);
        column.add_child(&heading);
        {
            let column_width = column.width.clone();
            heading.width.bind(move || column_width.get());
        }
        heading.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let title = title.clone();
            heading.text.bind(move || title.get());
        }
        {
            let title = title.clone();
            heading
                .visible
                .bind(move || title.with(|title| !title.is_empty()));
        }
        {
            let has_icon = has_icon.clone();
            heading.horizontal_alignment.bind(move || {
                if has_icon.get() {
                    HAlign::Center
                } else {
                    HAlign::Start
                }
            });
        }
        {
            let theme = theme.clone();
            heading.color.bind(move || theme.surface_text.get());
        }
        {
            let profile = profile.clone();
            heading
                .font_size
                .bind(move || icon::pixel_size(profile.dp(24.0)));
        }

        let body = icon::text(shell);
        column.add_child(&body);
        {
            let column_width = column.width.clone();
            body.width.bind(move || column_width.get());
        }
        body.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let message = message.clone();
            body.text.bind(move || message.get());
        }
        {
            let message = message.clone();
            body.visible
                .bind(move || message.with(|message| !message.is_empty()));
        }
        {
            let message_color = message_color.clone();
            body.color.bind(move || message_color.get());
        }
        {
            let profile = profile.clone();
            body.font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }
        {
            let profile = profile.clone();
            body.line_height
                .bind(move || LineHeight::Fixed(profile.dp(20.0) as f32));
        }

        let content = Item::new();
        column.add_child(&content);
        {
            let column_width = column.width.clone();
            content.width.bind(move || column_width.get());
        }

        let button_box = Item::new();
        column.add_child(&button_box);
        {
            let column_width = column.width.clone();
            button_box.width.bind(move || column_width.get());
        }

        let card = Rc::new(DialogCard {
            item,
            profile,
            icon,
            title,
            message,
            message_color,
            content,
            buttons,
            current_button,
            width,
            button_clicked,
            parts: CardParts {
                theme,
                background,
                swallow,
                swallow_points,
                column,
                glyph,
                heading,
                body,
                button_box,
                views: RefCell::new(Vec::new()),
                padding,
                subscriptions: RefCell::new(Vec::new()),
            },
        });
        {
            let weak = Rc::downgrade(&card);
            let subscription = card.buttons.on_change(move |buttons| {
                if let Some(card) = weak.upgrade() {
                    card.update_buttons(buttons);
                }
            });
            card.parts.subscriptions.borrow_mut().push(subscription);
        }
        card
    }

    /// Puts the card into a dialog window's content item, which takes the card's size.
    pub fn place_in(&self, window: &DialogWindow) {
        window.content.add_child(&self.item);
        {
            let width = self.item.width.clone();
            window.content.implicit_width.bind(move || width.get());
        }
        {
            let height = self.item.height.clone();
            window.content.implicit_height.bind(move || height.get());
        }
    }

    /// The content's height follows the given items stacked with `spacing` (the visible ones), as a `Column` would.
    pub fn set_content(&self, items: &[Item], spacing: f64) {
        let column = Column::new();
        self.content.add_child(&column);
        {
            let width = self.content.width.clone();
            column.width.bind(move || width.get());
        }
        column.spacing.set(spacing as f32);
        for item in items {
            column.add_child(item);
            let width = column.width.clone();
            item.width.bind(move || width.get());
        }
        let height = column.implicit_height.clone();
        self.content.implicit_height.bind(move || height.get());
    }

    /// Makes the buttons again when their number changes, else updates their labels and states.
    fn update_buttons(self: &Rc<Self>, buttons: &[DialogButton]) {
        let rebuild = self.parts.views.borrow().len() != buttons.len();
        if rebuild {
            self.rebuild_buttons(buttons.len());
        }
        for (view, button) in self.parts.views.borrow().iter().zip(buttons) {
            view.label.text.set(button.label.clone());
            view.enabled.set(button.enabled);
        }
        let current = self.current_button.get_untracked();
        if current >= buttons.len() as i32 || (current >= 0 && !buttons[current as usize].enabled) {
            self.current_button.set(-1);
        }
    }

    fn rebuild_buttons(self: &Rc<Self>, count: usize) {
        let mut views = self.parts.views.borrow_mut();
        for view in views.drain(..) {
            view.face.item.destroy();
        }
        let shell_theme = self.parts.theme.clone();
        for index in 0..count {
            let face = Rectangle::new();
            self.parts.button_box.add_child(&face);
            let label = Text::new();
            {
                let families = self.parts.heading.font_families.clone();
                label.font_families.bind(move || families.get());
            }
            face.add_child(&label);
            label.anchors().center_in(Some(&face));
            let enabled = Prop::new(true);
            {
                let profile = self.profile.clone();
                label
                    .font_size
                    .bind(move || icon::pixel_size(profile.dp(14.0)));
            }
            label.font_weight.set(icon::MEDIUM);
            {
                let (theme, enabled) = (shell_theme.clone(), enabled.clone());
                label.color.bind(move || {
                    if enabled.get() {
                        theme.primary.get()
                    } else {
                        Theme::with_alpha(theme.surface_text.get(), 0.38)
                    }
                });
            }
            {
                let (profile, label_width) = (self.profile.clone(), label.implicit_width.clone());
                face.implicit_width
                    .bind(move || label_width.get() + 2.0 * profile.dp(12.0) as f32);
            }
            {
                let profile = self.profile.clone();
                face.implicit_height.bind(move || profile.dp(40.0) as f32);
            }
            {
                let (height, profile) = (face.height.clone(), self.profile.clone());
                face.radius
                    .bind(move || profile.pill(f64::from(height.get())) as f32);
            }
            let hover = HoverHandler::new(&face);
            // Mouse and touchpad (PointerDevice.Mouse | PointerDevice.TouchPad).
            hover.accepted_devices.set(DeviceSet::POINTER);
            let tap = TapHandler::new(&face);
            {
                let enabled = enabled.clone();
                tap.enabled.bind(move || enabled.get());
            }
            {
                let weak: Weak<DialogCard> = Rc::downgrade(self);
                tap.tapped
                    .connect(move |_| {
                        if let Some(card) = weak.upgrade() {
                            card.press(index);
                        }
                    })
                    .detach();
            }
            {
                let (theme, pressed, hovered, current, enabled) = (
                    shell_theme.clone(),
                    tap.pressed.clone(),
                    hover.hovered.clone(),
                    self.current_button.clone(),
                    enabled.clone(),
                );
                face.color.bind(move || {
                    let alpha = if !enabled.get() {
                        0.0
                    } else if pressed.get() {
                        0.12
                    } else if hovered.get() || current.get() == index as i32 {
                        0.08
                    } else {
                        0.0
                    };
                    Theme::with_alpha(theme.primary.get(), alpha)
                });
            }
            views.push(ButtonView {
                face,
                label,
                enabled,
                hover,
                tap,
            });
        }
        drop(views);
        self.layout_buttons();
    }

    /// Binds the buttons' places and the box's height to the buttons' widths.
    fn layout_buttons(self: &Rc<Self>) {
        let views = self.parts.views.borrow();
        let widths: Vec<Prop<f32>> = views.iter().map(|view| view.face.width.clone()).collect();
        let layout = {
            let (widths, box_width, profile) = (
                widths.clone(),
                self.parts.button_box.width.clone(),
                self.profile.clone(),
            );
            Memo::new(move || {
                let widths: Vec<f64> = widths.iter().map(|width| f64::from(width.get())).collect();
                button_layout(
                    &widths,
                    profile.dp(40.0),
                    f64::from(box_width.get()),
                    profile.dp(8.0),
                    profile.dp(8.0),
                )
            })
        };
        for (index, view) in views.iter().enumerate() {
            {
                let layout = layout.clone();
                view.face
                    .x
                    .bind(move || layout.get().0.get(index).map_or(0.0, |p| p.0) as f32);
            }
            {
                let layout = layout.clone();
                view.face
                    .y
                    .bind(move || layout.get().0.get(index).map_or(0.0, |p| p.1) as f32);
            }
        }
        self.parts
            .button_box
            .implicit_height
            .bind(move || layout.get().1 as f32);
    }

    /// Presses a button (enabled ones only).
    fn press(&self, index: usize) {
        let enabled = self
            .buttons
            .with(|buttons| buttons.get(index).is_some_and(|button| button.enabled));
        if enabled {
            self.button_clicked.emit(index);
        }
    }

    /// The next enabled button from `from` in `step`'s direction, wrapping; -1 when none is enabled.
    fn next_enabled(&self, from: i32, step: i32) -> i32 {
        let buttons = self.buttons.get_untracked();
        let count = buttons.len() as i32;
        if count == 0 {
            return -1;
        }
        let mut index = if from < 0 {
            if step > 0 { -1 } else { count }
        } else {
            from
        };
        for _ in 0..count {
            index = (index + step).rem_euclid(count);
            if buttons[index as usize].enabled {
                return index;
            }
        }
        -1
    }

    /// A key on the card: the buttons' focus, Enter on the focused (or default) button; true when taken.
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        if !hypertk::focus::is_press(event) {
            return false;
        }
        let shift = event.modifiers.shift();
        match event.keysym {
            Keysym::TAB if !shift => self.move_focus(1),
            Keysym::RIGHT => self.move_focus(1),
            Keysym::TAB | Keysym::ISO_LEFT_TAB | Keysym::LEFT => self.move_focus(-1),
            Keysym::SPACE => {
                let current = self.current_button.get_untracked();
                if current < 0 {
                    return false;
                }
                self.press(current as usize);
                true
            }
            Keysym::RETURN | Keysym::KP_ENTER => {
                let current = self.current_button.get_untracked();
                if current >= 0 {
                    self.press(current as usize);
                } else if let Some(index) = self
                    .buttons
                    .get_untracked()
                    .iter()
                    .position(|button| button.default)
                {
                    self.press(index);
                }
                true
            }
            _ => false,
        }
    }

    fn move_focus(&self, step: i32) -> bool {
        let next = self.next_enabled(self.current_button.get_untracked(), step);
        self.current_button.set(next);
        true
    }

    /// The buttons' rectangles in the window's logical px (the dev IPC's `dialogs state`).
    pub fn button_rects(&self) -> Vec<Rect> {
        self.parts
            .views
            .borrow()
            .iter()
            .map(|view| {
                let item = &view.face.item;
                let top_left = item.map_to_item(Point::new(0.0, 0.0), None);
                let bottom_right = item.map_to_item(
                    Point::new(item.width.get_untracked(), item.height.get_untracked()),
                    None,
                );
                Rect::new(
                    f64::from(top_left.x),
                    f64::from(top_left.y),
                    f64::from(bottom_right.x - top_left.x),
                    f64::from(bottom_right.y - top_left.y),
                )
            })
            .collect()
    }

    /// The message's text element (tests).
    #[cfg(test)]
    pub(crate) fn message_text(&self) -> &Text {
        &self.parts.body
    }

    /// The heading's text element (tests).
    #[cfg(test)]
    pub(crate) fn heading_text(&self) -> &Text {
        &self.parts.heading
    }

    /// The buttons' label colours (tests).
    #[cfg(test)]
    pub(crate) fn button_label_colors(&self) -> Vec<Color> {
        self.parts
            .views
            .borrow()
            .iter()
            .map(|view| view.label.color.get())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use hypertk::core::geom::Point;
    use hypertk::input::{Button, DeviceClass, MotionAction};

    use super::*;
    use crate::dialogs::dialogs::test_support::{host, ms};

    #[test]
    fn widths_of_the_card() {
        let host = host();
        let dp = |value: f64| host.profile.dp(value);
        // min(560, max(280, min(area − 48, 400))) dp.
        assert_eq!(card_width(&host.profile, 2000.0), dp(400.0));
        assert_eq!(card_width(&host.profile, dp(300.0)), dp(280.0));
        assert_eq!(card_width(&host.profile, dp(380.0)), dp(332.0));
    }

    #[test]
    fn buttons_in_a_row_or_stacked() {
        // Two buttons of 80 and 100 in 300: right-aligned in a row after the 8 px top padding.
        let (places, height) = button_layout(&[80.0, 100.0], 40.0, 300.0, 8.0, 8.0);
        assert_eq!(places, [(112.0, 8.0), (200.0, 8.0)]);
        assert_eq!(height, 48.0);
        // Too wide: stacked, each right-aligned.
        let (places, height) = button_layout(&[200.0, 150.0], 40.0, 300.0, 8.0, 8.0);
        assert_eq!(places, [(100.0, 8.0), (150.0, 56.0)]);
        assert_eq!(height, 8.0 + 40.0 + 8.0 + 40.0);
        assert_eq!(button_layout(&[], 40.0, 300.0, 8.0, 8.0), (Vec::new(), 0.0));
    }

    #[test]
    fn the_card_as_uninstall_dialogs() {
        let host = host();
        let window = host.dialog_window();
        let card = DialogCard::new(&host.shell, host.profile.clone());
        card.place_in(&window);
        card.title.set("Heading".into());
        card.message.set("Message".into());
        card.buttons.set(vec![
            DialogButton::new("Cancel", true, false),
            DialogButton::new("OK", true, true),
        ]);
        // The fade and the growth are over after 150 ms.
        host.frame(1000);
        host.frame(1300);
        let dp = |value: f64| host.profile.dp(value);
        let theme = &host.shell.theme;
        assert_eq!(
            f64::from(card.item.width.get()),
            card_width(&host.profile, host.profile.work_area.get().width) as f32 as f64
        );
        assert_eq!(card.parts.background.radius.get(), dp(28.0) as f32);
        assert_eq!(
            card.parts.background.color.get(),
            theme.surface_container_high.get()
        );
        assert_eq!(card.parts.column.x.get(), dp(24.0) as f32);
        assert_eq!(card.parts.column.spacing.get(), dp(16.0) as f32);
        assert_eq!(card.heading_text().color.get(), theme.surface_text.get());
        assert_eq!(
            card.heading_text().font_size.get(),
            icon::pixel_size(dp(24.0))
        );
        assert_eq!(
            card.heading_text().horizontal_alignment.get(),
            HAlign::Start
        );
        assert_eq!(
            card.message_text().color.get(),
            theme.surface_variant_text.get()
        );
        assert_eq!(
            card.message_text().line_height.get(),
            LineHeight::Fixed(dp(20.0) as f32)
        );
        assert!(!card.parts.glyph.item.visible.get());
        card.icon.set("lock".into());
        assert!(card.parts.glyph.item.visible.get());
        assert_eq!(card.parts.glyph.color.get(), theme.secondary.get());
        assert_eq!(
            card.heading_text().horizontal_alignment.get(),
            HAlign::Center
        );
        // The card's height: the column's and the padding.
        assert_eq!(
            card.item.height.get(),
            card.parts.column.implicit_height.get() + 2.0 * dp(24.0) as f32
        );
        // Centred on the work area.
        let area = host.profile.work_area.get();
        let x = window.content.x.get();
        assert!(
            (f64::from(x) - (area.x + (area.width - f64::from(card.item.width.get())) / 2.0)).abs()
                <= 0.5
        );
        // Buttons: 40 dp high, right-aligned, the last at the column's end.
        let rects = card.button_rects();
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].height, dp(40.0));
        let column_right = f64::from(
            window.content.x.get() + card.parts.column.x.get() + card.parts.column.width.get(),
        );
        assert!(
            (rects[1].x + rects[1].width - column_right).abs() < 0.5,
            "{rects:?}"
        );
        assert!((rects[1].x - rects[0].x - rects[0].width - dp(8.0)).abs() < 0.5);
        assert_eq!(
            card.button_label_colors(),
            [theme.primary.get(), theme.primary.get()]
        );
        // A disabled button's label is dimmed and takes no press.
        card.buttons.set(vec![
            DialogButton::new("Cancel", true, false),
            DialogButton::new("OK", false, true),
        ]);
        assert_eq!(
            card.button_label_colors()[1],
            Theme::with_alpha(theme.surface_text.get(), 0.38)
        );
    }

    #[test]
    fn keys_and_taps_press_buttons() {
        let host = host();
        let window = host.dialog_window();
        let card = DialogCard::new(&host.shell, host.profile.clone());
        card.place_in(&window);
        card.buttons.set(vec![
            DialogButton::new("Cancel", true, false),
            DialogButton::new("Skip", false, false),
            DialogButton::new("OK", true, true),
        ]);
        let clicks = Rc::new(RefCell::new(Vec::new()));
        {
            let clicks = clicks.clone();
            card.button_clicked
                .connect(move |&index| clicks.borrow_mut().push(index))
                .detach();
        }
        {
            let weak = Rc::downgrade(&card);
            card.item
                .on_key(move |event| weak.upgrade().is_some_and(|card| card.handle_key(event)))
                .detach();
        }
        card.item.force_active_focus();
        host.frame(1000);
        // Enter with no button focused: the default one.
        host.window.press_key(Keysym::RETURN, 0, None, ms(1010));
        assert_eq!(*clicks.borrow(), [2]);
        // Space with none focused: nothing.
        host.window.press_key(Keysym::SPACE, 0, Some(" "), ms(1020));
        assert_eq!(*clicks.borrow(), [2]);
        // Tab: the first; again: the disabled one is skipped.
        host.window.press_key(Keysym::TAB, 0, None, ms(1030));
        assert_eq!(card.current_button.get(), 0);
        host.window.press_key(Keysym::TAB, 0, None, ms(1040));
        assert_eq!(card.current_button.get(), 2);
        host.window.press_key(Keysym::RIGHT, 0, None, ms(1050));
        assert_eq!(card.current_button.get(), 0);
        host.window.press_key(Keysym::LEFT, 0, None, ms(1060));
        assert_eq!(card.current_button.get(), 2);
        host.window
            .press_key(Keysym::ISO_LEFT_TAB, 1, None, ms(1070));
        assert_eq!(card.current_button.get(), 0);
        host.window.press_key(Keysym::RETURN, 0, None, ms(1080));
        host.window.press_key(Keysym::SPACE, 0, Some(" "), ms(1090));
        assert_eq!(*clicks.borrow(), [2, 0, 0]);
        // A tap on a button (the card grown to its size).
        host.frame(1100);
        host.frame(1150);
        let rect = card.button_rects()[2];
        let at = Point::new(
            (rect.x + rect.width / 2.0) as f32,
            (rect.y + rect.height / 2.0) as f32,
        );
        host.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, ms(1200));
        host.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, ms(1250));
        assert_eq!(*clicks.borrow(), [2, 0, 0, 2]);
        // The disabled one takes no tap.
        let rect = card.button_rects()[1];
        let at = Point::new(
            (rect.x + rect.width / 2.0) as f32,
            (rect.y + rect.height / 2.0) as f32,
        );
        host.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, ms(1400));
        host.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, ms(1450));
        assert_eq!(clicks.borrow().len(), 4);
    }

    #[test]
    fn presses_of_any_button_on_the_scrim_and_the_card() {
        // UninstallDialog.qml: the scrim's and the card's MouseAreas take `Qt.AllButtons`; a press of any button on
        // the scrim is `outside_pressed`, one on the card stays on the card.
        let host = host();
        let window = host.dialog_window();
        let card = DialogCard::new(&host.shell, host.profile.clone());
        card.place_in(&window);
        card.title.set("Heading".into());
        card.buttons
            .set(vec![DialogButton::new("Cancel", true, false)]);
        host.frame(1000);
        host.frame(1300);
        let outside = Rc::new(Cell::new(0));
        {
            let outside = outside.clone();
            window
                .outside_pressed
                .connect(move |_| outside.set(outside.get() + 1))
                .detach();
        }
        let scrim_at = Point::new(2.0, 2.0);
        let card_at = Point::new(
            window.content.x.get() + card.item.width.get() / 2.0,
            window.content.y.get() + 4.0,
        );
        let mut t = 1400;
        for button in [Button::Primary, Button::Tertiary, Button::Secondary] {
            // On the card: no cancel.
            host.window
                .mouse(MotionAction::Down, button, card_at, ms(t));
            host.window
                .mouse(MotionAction::Up, button, card_at, ms(t + 20));
            t += 100;
            assert_eq!(outside.get(), 0, "{button:?} on the card");
        }
        for (count, button) in [Button::Primary, Button::Tertiary, Button::Secondary]
            .into_iter()
            .enumerate()
        {
            host.window
                .mouse(MotionAction::Down, button, scrim_at, ms(t));
            host.window
                .mouse(MotionAction::Up, button, scrim_at, ms(t + 20));
            t += 100;
            assert_eq!(outside.get(), count + 1, "{button:?} on the scrim");
        }
    }
}
