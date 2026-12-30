// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ScreenRecordDetails.qml, ScreenshotDetails.qml (the `OptionRow` component),
//   ScreenRecordDetails.qml, ColorPickerDetails.qml (the `PillButton` and `SectionLabel` components),
//   AudioDeviceDetails.qml, PrintersDetails.qml (the `DetailsRow` component and the details' list)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML repeats the same inline components in each details file; here one implementation serves the tools'
// details (screen_record_details.rs, screenshot_details.rs, color_picker_details.rs, audio_device_details.rs,
// printers_details.rs). `default property alias trailing` is the `trailing` row the caller adds its buttons to;
// `Keys.onReturnPressed`/`onSpacePressed` are a key handler on the row; `width: parent.width` is bound by the caller.
// The details' `ListView` with `acceptedButtons: Qt.NoButton` drags with touch devices only (a mouse scrolls it with
// the wheel).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::core::geom::{Color, Insets};
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceSet, Keysym};
use hypertk::text::Elide;
use hypertk::{
    BoundsBehavior, Column, Delegate, HoverHandler, Item, ListView, Memo, Prop, Rectangle, Row,
    Signal, TapHandler, Text, VAlign,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::widgets::icon::{self, Icon};

/// `dp` of the profile as a closure.
pub(crate) fn dp_of(profile: &Rc<ScreenProfile>) -> impl Fn(f64) -> f64 + Clone + 'static {
    let profile = profile.clone();
    move |value: f64| profile.dp(value)
}

/// `rowHeight`: `dp(profile.touchFirst ? 56 : 48)`.
pub(crate) fn row_height(profile: &Rc<ScreenProfile>) -> Memo<f64> {
    let profile = profile.clone();
    Memo::new(move || {
        profile.dp(if profile.touch_first.get() {
            56.0
        } else {
            48.0
        })
    })
}

/// The state layer's opacity: 0.12 pressed, 0.08 hovered, else 0 (`enabled` false: 0).
fn state_layer_opacity(
    enabled: Prop<bool>,
    tap: &TapHandler,
    hover: &HoverHandler,
) -> impl Fn() -> f32 + 'static {
    let (pressed, hovered) = (tap.pressed.clone(), hover.hovered.clone());
    move || {
        if !enabled.get() {
            0.0
        } else if pressed.get() {
            0.12
        } else if hovered.get() {
            0.08
        } else {
            0.0
        }
    }
}

/// Binds a rectangle's four radii: `dp(first ? 20 : 4)` at the top, `dp(last ? 20 : 4)` at the bottom.
fn round_group(rectangle: &Rectangle, top: &Memo<f32>, bottom: &Memo<f32>) {
    let value = top.clone();
    rectangle.top_left_radius.bind(move || value.get());
    let value = top.clone();
    rectangle.top_right_radius.bind(move || value.get());
    let value = bottom.clone();
    rectangle.bottom_left_radius.bind(move || value.get());
    let value = bottom.clone();
    rectangle.bottom_right_radius.bind(move || value.get());
}

/// The focus ring: a transparent rectangle over `item` with a 2 dp `secondary` border, shown with the active focus.
fn focus_ring(
    shell: &Shell,
    item: &Item,
    profile: &Rc<ScreenProfile>,
    radius: impl Fn() -> f32 + 'static,
) -> Rectangle {
    let dp = dp_of(profile);
    let ring = Rectangle::new();
    item.add_child(&ring);
    ring.anchors().fill(Some(item));
    ring.radius.bind(radius);
    ring.color.set(Color::TRANSPARENT);
    ring.border_width.bind(move || dp(2.0) as f32);
    {
        let theme = shell.theme.clone();
        ring.border_color.bind(move || theme.secondary.get());
    }
    {
        let focus = item.active_focus();
        ring.visible.bind(move || focus.get());
    }
    ring
}

/// Return and Space emit `clicked`.
fn click_keys(item: &Item, clicked: &Signal<()>) {
    let clicked = clicked.clone();
    item.on_key(move |event| {
        if is_press(event) && (event.keysym == Keysym::RETURN || event.keysym == Keysym::SPACE) {
            clicked.emit(());
            return true;
        }
        false
    })
    .detach();
}

/// The title and subtitle lines of a row (15 dp and 13 dp at 0.75 opacity, elided; the subtitle hidden while empty).
fn text_lines(
    shell: &Shell,
    column: &Column,
    profile: &Rc<ScreenProfile>,
    title: &Prop<String>,
    subtitle: &Prop<String>,
    color: &Memo<Color>,
) -> (Text, Text) {
    let dp = dp_of(profile);
    let line = |size: f64, text: &Prop<String>| {
        let label = icon::text(shell);
        column.add_child(&label);
        {
            let width = column.width.clone();
            label.width.bind(move || width.get());
        }
        {
            let text = text.clone();
            label.text.bind(move || text.get());
        }
        {
            let color = color.clone();
            label.color.bind(move || color.get());
        }
        label.elide.set(Elide::End);
        {
            let dp = dp.clone();
            label.font_size.bind(move || icon::pixel_size(dp(size)));
        }
        label
    };
    let title_text = line(15.0, title);
    let subtitle_text = line(13.0, subtitle);
    {
        let subtitle = subtitle.clone();
        subtitle_text
            .visible
            .bind(move || !subtitle.get().is_empty());
    }
    subtitle_text.opacity.set(0.75);
    (title_text, subtitle_text)
}

/// The hover (mouse and touchpad, the pointing hand) and tap handlers of a row.
fn row_handlers(
    item: &Item,
    enabled: &Prop<bool>,
    clicked: &Signal<()>,
) -> (HoverHandler, TapHandler) {
    let hover = HoverHandler::new(item);
    {
        let enabled = enabled.clone();
        hover.enabled.bind(move || enabled.get());
    }
    hover.accepted_devices.set(DeviceSet::POINTER);
    hover.cursor_shape.set(Some(CursorShape::Pointer));
    let tap = TapHandler::new(item);
    {
        let enabled = enabled.clone();
        tap.enabled.bind(move || enabled.get());
    }
    {
        let clicked = clicked.clone();
        tap.tapped.connect(move |_| clicked.emit(())).detach();
    }
    (hover, tap)
}

/// A row of a rounded group, as the details lists of Android's quick settings (TileDetails.qml): the first and last
/// rows rounder, the chosen one in the primary container with a check (the `OptionRow` component).
#[allow(
    dead_code,
    reason = "the fields keep the elements and handlers alive with the item; the callers and the tests read some of them"
)]
pub(crate) struct OptionRow {
    /// The row (the QML's root `Rectangle`).
    pub item: Item,
    pub icon: Prop<String>,
    pub title: Prop<String>,
    pub subtitle: Prop<String>,
    pub selected: Prop<bool>,
    pub checkable: Prop<bool>,
    pub first: Prop<bool>,
    pub last: Prop<bool>,
    /// `textColor`.
    pub text_color: Memo<Color>,
    pub clicked: Signal<()>,
    pub background: Rectangle,
    pub state_layer: Rectangle,
    pub glyph: Rc<Icon>,
    pub check: Rc<Icon>,
    pub title_text: Text,
    pub subtitle_text: Text,
    pub tap: TapHandler,
    _hover: HoverHandler,
    _ring: Rectangle,
}

impl OptionRow {
    pub(crate) fn new(shell: &Shell, profile: &Rc<ScreenProfile>) -> Rc<OptionRow> {
        let theme = shell.theme.clone();
        let dp = dp_of(profile);
        let icon_name = Prop::new(String::new());
        let title = Prop::new(String::new());
        let subtitle = Prop::new(String::new());
        let selected = Prop::new(false);
        let checkable = Prop::new(true);
        let first = Prop::new(false);
        let last = Prop::new(false);
        let clicked: Signal<()> = Signal::new();
        let text_color = {
            let (theme, selected) = (theme.clone(), selected.clone());
            Memo::new(move || {
                if selected.get() {
                    theme.primary_container_text.get()
                } else {
                    theme.surface_text.get()
                }
            })
        };

        let background = Rectangle::new();
        let item = background.item.clone();
        {
            let (dp, subtitle, profile) = (dp.clone(), subtitle.clone(), profile.clone());
            item.height.bind(move || {
                dp(if !subtitle.get().is_empty() {
                    64.0
                } else if profile.touch_first.get() {
                    56.0
                } else {
                    48.0
                }) as f32
            });
        }
        let top = {
            let (first, profile) = (first.clone(), profile.clone());
            Memo::new(move || profile.group_radius(first.get()) as f32)
        };
        let bottom = {
            let (last, profile) = (last.clone(), profile.clone());
            Memo::new(move || profile.group_radius(last.get()) as f32)
        };
        round_group(&background, &top, &bottom);
        {
            let (theme, selected) = (theme.clone(), selected.clone());
            background.color.bind(move || {
                if selected.get() {
                    theme.primary_container.get()
                } else {
                    theme.surface_container_highest.get()
                }
            });
        }
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        {
            let checkable = checkable.clone();
            accessible.role.bind(move || {
                if checkable.get() {
                    Role::RadioButton
                } else {
                    Role::Button
                }
            });
        }
        {
            let (title, subtitle) = (title.clone(), subtitle.clone());
            accessible.name.bind(move || {
                let (title, subtitle) = (title.get(), subtitle.get());
                if subtitle.is_empty() {
                    title
                } else {
                    format!("{title}, {subtitle}")
                }
            });
        }
        {
            // `Accessible.checked: selected` (a radio button is checkable).
            let (selected, checkable) = (selected.clone(), checkable.clone());
            accessible
                .states
                .bind(move || match (checkable.get(), selected.get()) {
                    (true, true) => States(States::CHECKABLE.0 | States::CHECKED.0),
                    (true, false) => States::CHECKABLE,
                    (false, true) => States::CHECKED,
                    (false, false) => States::NONE,
                });
        }
        click_keys(&item, &clicked);

        let state_layer = Rectangle::new();
        item.add_child(&state_layer);
        state_layer.anchors().fill(Some(&item));
        round_group(&state_layer, &top, &bottom);
        {
            let text_color = text_color.clone();
            state_layer.color.bind(move || text_color.get());
        }
        let ring = {
            let dp = dp.clone();
            focus_ring(shell, &item, profile, move || dp(8.0) as f32)
        };

        let glyph = Icon::new(shell);
        item.add_child(&glyph.item);
        {
            let dp = dp.clone();
            glyph.item.x.bind(move || dp(16.0) as f32);
        }
        glyph
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let name = icon_name.clone();
            glyph.item.visible.bind(move || !name.get().is_empty());
            let name = icon_name.clone();
            glyph.name.bind(move || name.get());
        }
        {
            let dp = dp.clone();
            glyph.size.bind(move || dp(24.0));
        }
        {
            let text_color = text_color.clone();
            glyph.color.bind(move || text_color.get());
        }
        {
            let selected = selected.clone();
            glyph.filled.bind(move || selected.get());
        }

        let check = Icon::new(shell);
        item.add_child(&check.item);
        check.item.anchors().right(Some(item.right()));
        {
            let dp = dp.clone();
            check
                .item
                .anchors()
                .right_margin
                .bind(move || dp(16.0) as f32);
        }
        check
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        check.name.set("check".to_owned());
        {
            let dp = dp.clone();
            check.size.bind(move || dp(20.0));
        }
        {
            let text_color = text_color.clone();
            check.color.bind(move || text_color.get());
        }
        {
            let (selected, checkable) = (selected.clone(), checkable.clone());
            check
                .item
                .visible
                .bind(move || selected.get() && checkable.get());
        }

        let column = Column::new();
        item.add_child(&column);
        {
            // `anchors.left: rowIcon.visible ? rowIcon.right : parent.left`, `anchors.leftMargin: dp(16)`.
            let (glyph_visible, glyph_x, glyph_width, dp) = (
                glyph.item.visible.clone(),
                glyph.item.x.clone(),
                glyph.item.width.clone(),
                dp.clone(),
            );
            column.x.bind(move || {
                let start = if glyph_visible.get() {
                    glyph_x.get() + glyph_width.get()
                } else {
                    0.0
                };
                start + dp(16.0) as f32
            });
        }
        {
            // `anchors.right: check.visible ? check.left : parent.right`, `rightMargin: dp(check.visible ? 8 : 16)`.
            let (check_visible, check_x, row_width, column_x, dp) = (
                check.item.visible.clone(),
                check.item.x.clone(),
                item.width.clone(),
                column.x.clone(),
                dp.clone(),
            );
            column.width.bind(move || {
                let end = if check_visible.get() {
                    check_x.get() - dp(8.0) as f32
                } else {
                    row_width.get() - dp(16.0) as f32
                };
                (end - column_x.get()).max(0.0)
            });
        }
        column
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        let (title_text, subtitle_text) =
            text_lines(shell, &column, profile, &title, &subtitle, &text_color);

        let always = Prop::new(true);
        let (hover, tap) = row_handlers(&item, &always, &clicked);
        state_layer
            .opacity
            .bind(state_layer_opacity(always, &tap, &hover));

        Rc::new(OptionRow {
            item,
            icon: icon_name,
            title,
            subtitle,
            selected,
            checkable,
            first,
            last,
            text_color,
            clicked,
            background,
            state_layer,
            glyph,
            check,
            title_text,
            subtitle_text,
            tap,
            _hover: hover,
            _ring: ring,
        })
    }
}

/// A row of the details list (TileDetails.qml's look: rounded groups, the first and last rows rounder, lit with the
/// primary container), with trailing items in `trailing` (the `DetailsRow` component).
#[allow(
    dead_code,
    reason = "the fields keep the elements and handlers alive with the item; the callers and the tests read some of them"
)]
pub(crate) struct DetailsRow {
    /// The row (the QML's root `Rectangle`).
    pub item: Item,
    pub icon: Prop<String>,
    pub title: Prop<String>,
    pub subtitle: Prop<String>,
    pub highlighted: Prop<bool>,
    pub first: Prop<bool>,
    pub last: Prop<bool>,
    /// Rows with buttons of their own do not take taps themselves.
    pub clickable: Prop<bool>,
    /// `trailing`: the row the caller puts its buttons in.
    pub trailing: Row,
    /// `textColor`.
    pub text_color: Memo<Color>,
    pub clicked: Signal<()>,
    pub background: Rectangle,
    pub state_layer: Rectangle,
    pub glyph: Rc<Icon>,
    pub title_text: Text,
    pub subtitle_text: Text,
    pub tap: TapHandler,
    _hover: HoverHandler,
    _ring: Rectangle,
}

impl DetailsRow {
    pub(crate) fn new(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        row_height: &Memo<f64>,
    ) -> Rc<DetailsRow> {
        let theme = shell.theme.clone();
        let dp = dp_of(profile);
        let icon_name = Prop::new(String::new());
        let title = Prop::new(String::new());
        let subtitle = Prop::new(String::new());
        let highlighted = Prop::new(false);
        let first = Prop::new(true);
        let last = Prop::new(true);
        let clickable = Prop::new(true);
        let clicked: Signal<()> = Signal::new();
        let text_color = {
            let (theme, highlighted) = (theme.clone(), highlighted.clone());
            Memo::new(move || {
                if highlighted.get() {
                    theme.primary_container_text.get()
                } else {
                    theme.surface_text.get()
                }
            })
        };

        let background = Rectangle::new();
        let item = background.item.clone();
        {
            let row_height = row_height.clone();
            item.height.bind(move || row_height.get() as f32);
        }
        let top = {
            let (first, profile) = (first.clone(), profile.clone());
            Memo::new(move || profile.group_radius(first.get()) as f32)
        };
        let bottom = {
            let (last, profile) = (last.clone(), profile.clone());
            Memo::new(move || profile.group_radius(last.get()) as f32)
        };
        round_group(&background, &top, &bottom);
        {
            let (theme, highlighted) = (theme.clone(), highlighted.clone());
            background.color.bind(move || {
                if highlighted.get() {
                    theme.primary_container.get()
                } else {
                    theme.surface_container_highest.get()
                }
            });
        }
        {
            let clickable = clickable.clone();
            item.active_focus_on_tab().bind(move || clickable.get());
        }
        let accessible = item.accessible();
        {
            let clickable = clickable.clone();
            accessible.role.bind(move || {
                if clickable.get() {
                    Role::Button
                } else {
                    Role::ListItem
                }
            });
        }
        {
            let (title, subtitle) = (title.clone(), subtitle.clone());
            accessible
                .name
                .bind(move || format!("{}, {}", title.get(), subtitle.get()));
        }
        click_keys(&item, &clicked);

        let state_layer = Rectangle::new();
        item.add_child(&state_layer);
        state_layer.anchors().fill(Some(&item));
        round_group(&state_layer, &top, &bottom);
        {
            let text_color = text_color.clone();
            state_layer.color.bind(move || text_color.get());
        }
        let ring = {
            let dp = dp.clone();
            focus_ring(shell, &item, profile, move || dp(8.0) as f32)
        };

        let glyph = Icon::new(shell);
        item.add_child(&glyph.item);
        {
            let dp = dp.clone();
            glyph.item.x.bind(move || dp(16.0) as f32);
        }
        glyph
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let icon_name = icon_name.clone();
            glyph.name.bind(move || icon_name.get());
        }
        {
            let dp = dp.clone();
            glyph.size.bind(move || dp(24.0));
        }
        {
            let text_color = text_color.clone();
            glyph.color.bind(move || text_color.get());
        }
        glyph.filled.set(true);

        let trailing = Row::new();
        item.add_child(&trailing);
        trailing.anchors().right(Some(item.right()));
        {
            let dp = dp.clone();
            trailing
                .anchors()
                .right_margin
                .bind(move || dp(12.0) as f32);
        }
        trailing
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let height = item.height.clone();
            trailing.height.bind(move || height.get());
        }
        {
            let dp = dp.clone();
            trailing.spacing.bind(move || dp(4.0) as f32);
        }

        let column = Column::new();
        item.add_child(&column);
        column.anchors().left(Some(glyph.item.right()));
        {
            let dp = dp.clone();
            column.anchors().left_margin.bind(move || dp(16.0) as f32);
        }
        column.anchors().right(Some(trailing.left()));
        {
            let dp = dp.clone();
            column.anchors().right_margin.bind(move || dp(8.0) as f32);
        }
        column
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        let (title_text, subtitle_text) =
            text_lines(shell, &column, profile, &title, &subtitle, &text_color);

        let (hover, tap) = row_handlers(&item, &clickable, &clicked);
        state_layer
            .opacity
            .bind(state_layer_opacity(clickable.clone(), &tap, &hover));

        Rc::new(DetailsRow {
            item,
            icon: icon_name,
            title,
            subtitle,
            highlighted,
            first,
            last,
            clickable,
            trailing,
            text_color,
            clicked,
            background,
            state_layer,
            glyph,
            title_text,
            subtitle_text,
            tap,
            _hover: hover,
            _ring: ring,
        })
    }
}

/// A Material 3 button: filled with the primary colour, or tonal (the secondary container) (the `PillButton`
/// component). The caller places it (`anchors.right`, `verticalCenter`) and gives it its parent's width as `room`.
#[allow(
    dead_code,
    reason = "the fields keep the elements and handlers alive with the item; the callers and the tests read some of them"
)]
pub(crate) struct PillButton {
    pub item: Item,
    pub text: Prop<String>,
    pub icon: Prop<String>,
    pub filled: Prop<bool>,
    /// `parent.width`: the button is at most this wide.
    pub room: Prop<f32>,
    pub text_color: Memo<Color>,
    pub clicked: Signal<()>,
    pub background: Rectangle,
    pub state_layer: Rectangle,
    pub label: Text,
    pub glyph: Rc<Icon>,
    pub tap: TapHandler,
    _hover: HoverHandler,
    _ring: Rectangle,
    _row: Row,
}

impl PillButton {
    pub(crate) fn new(shell: &Shell, profile: &Rc<ScreenProfile>) -> Rc<PillButton> {
        let theme = shell.theme.clone();
        let dp = dp_of(profile);
        let text = Prop::new(String::new());
        let icon_name = Prop::new(String::new());
        let filled = Prop::new(true);
        let room = Prop::new(f32::MAX);
        let clicked: Signal<()> = Signal::new();
        let text_color = {
            let (theme, filled) = (theme.clone(), filled.clone());
            Memo::new(move || {
                if filled.get() {
                    theme.primary_text.get()
                } else {
                    theme.secondary_container_text.get()
                }
            })
        };

        let background = Rectangle::new();
        let item = background.item.clone();
        {
            let (dp, profile) = (dp.clone(), profile.clone());
            item.height.bind(move || {
                dp(if profile.touch_first.get() {
                    48.0
                } else {
                    40.0
                }) as f32
            });
        }
        {
            let (height, profile) = (item.height.clone(), profile.clone());
            background
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let (theme, filled) = (theme.clone(), filled.clone());
            background.color.bind(move || {
                if filled.get() {
                    theme.primary.get()
                } else {
                    theme.secondary_container.get()
                }
            });
        }
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        {
            let text = text.clone();
            accessible.name.bind(move || text.get());
        }
        click_keys(&item, &clicked);

        let state_layer = Rectangle::new();
        item.add_child(&state_layer);
        state_layer.anchors().fill(Some(&item));
        {
            let radius = background.radius.clone();
            state_layer.radius.bind(move || radius.get());
        }
        {
            let text_color = text_color.clone();
            state_layer.color.bind(move || text_color.get());
        }
        // The focus ring 3 dp outside the button.
        let ring = {
            let height = item.height.clone();
            let dp2 = dp.clone();
            let ring = focus_ring(shell, &item, profile, move || {
                (height.get() + dp2(6.0) as f32) / 2.0
            });
            let dp = dp.clone();
            ring.anchors().margins.bind(move || -(dp(3.0) as f32));
            ring
        };

        let row = Row::new();
        item.add_child(&row);
        row.anchors().center_in(Some(&item));
        {
            let dp = dp.clone();
            row.spacing.bind(move || dp(8.0) as f32);
        }
        let glyph = Icon::new(shell);
        row.add_child(&glyph.item);
        {
            let name = icon_name.clone();
            glyph.item.visible.bind(move || !name.get().is_empty());
            let name = icon_name.clone();
            glyph.name.bind(move || name.get());
        }
        {
            let dp = dp.clone();
            glyph.size.bind(move || dp(20.0));
        }
        {
            let text_color = text_color.clone();
            glyph.color.bind(move || text_color.get());
        }
        let label = icon::text(shell);
        row.add_child(&label);
        {
            let text = text.clone();
            label.text.bind(move || text.get());
        }
        {
            let text_color = text_color.clone();
            label.color.bind(move || text_color.get());
        }
        {
            let dp = dp.clone();
            label.font_size.bind(move || icon::pixel_size(dp(14.0)));
        }
        label.font_weight.set(icon::MEDIUM);
        // `anchors.verticalCenter: parent.verticalCenter` of both children of the row.
        {
            let (row_height, glyph_height) = (row.height.clone(), glyph.item.height.clone());
            glyph
                .item
                .y
                .bind(move || ((row_height.get() - glyph_height.get()) / 2.0).round());
            let (row_height, label_height) = (row.height.clone(), label.height.clone());
            label
                .y
                .bind(move || ((row_height.get() - label_height.get()) / 2.0).round());
        }
        {
            // `width: Math.min(parent.width, buttonRow.implicitWidth + dp(48))`.
            let (room, row_width, dp) = (room.clone(), row.implicit_width.clone(), dp.clone());
            item.width
                .bind(move || room.get().min(row_width.get() + dp(48.0) as f32));
        }

        let always = Prop::new(true);
        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        {
            let clicked = clicked.clone();
            tap.tapped.connect(move |_| clicked.emit(())).detach();
        }
        state_layer
            .opacity
            .bind(state_layer_opacity(always, &tap, &hover));

        Rc::new(PillButton {
            item,
            text,
            icon: icon_name,
            filled,
            room,
            text_color,
            clicked,
            background,
            state_layer,
            label,
            glyph,
            tap,
            _hover: hover,
            _ring: ring,
            _row: row,
        })
    }
}

/// A heading over the rows (the `SectionLabel` component): 40 dp high, the text at the bottom with 8 dp under it and
/// 4 dp before it, 14 dp `surfaceVariantText`, Medium, elided. The caller binds its width.
pub(crate) fn section_label(shell: &Shell, profile: &Rc<ScreenProfile>) -> Text {
    let dp = dp_of(profile);
    let label = icon::text(shell);
    {
        let dp = dp.clone();
        label.height.bind(move || dp(40.0) as f32);
    }
    {
        let dp = dp.clone();
        label.padding.bind(move || Insets {
            left: dp(4.0) as f32,
            bottom: dp(8.0) as f32,
            ..Insets::default()
        });
    }
    label.vertical_alignment.set(VAlign::Bottom);
    {
        let theme = shell.theme.clone();
        label.color.bind(move || theme.surface_variant_text.get());
    }
    label.elide.set(Elide::End);
    {
        let dp = dp.clone();
        label.font_size.bind(move || icon::pixel_size(dp(14.0)));
    }
    label.font_weight.set(icon::MEDIUM);
    label
}

/// The details' list (`ListView` with `acceptedButtons: Qt.NoButton`, `clip`, `boundsBehavior: StopAtBounds`,
/// `interactive: contentHeight > height`, `spacing: dp(2)`), at most `max_height` high (`Math.min(contentHeight,
/// max)`). The caller sets its model and binds its width.
pub(crate) fn details_list<T: Clone + PartialEq + 'static>(
    profile: &Rc<ScreenProfile>,
    max_height: impl Fn() -> f64 + 'static,
    delegate: impl Fn(&Delegate<T>) -> Item + 'static,
) -> ListView<T> {
    let dp = dp_of(profile);
    let list = ListView::new(delegate);
    // A finger flicks it; a mouse scrolls it with the wheel (a drag is a touch's).
    list.flickable.drag_devices.set(DeviceSet::TOUCH);
    list.item.clip.set(true);
    list.spacing.bind(move || dp(2.0) as f32);
    list.flickable
        .bounds_behavior
        .set(BoundsBehavior::StopAtBounds);
    {
        let content_height = list.flickable.content_height.clone();
        list.item
            .height
            .bind(move || content_height.get().min(max_height() as f32).max(0.0));
    }
    {
        let (content_height, height) = (
            list.flickable.content_height.clone(),
            list.item.height.clone(),
        );
        list.flickable
            .interactive
            .bind(move || content_height.get() > height.get());
    }
    list
}

/// `swatch.color.hslLightness > 0.6`: the colour's HSL lightness ((max + min) / 2 of its sRGB channels).
pub(crate) fn hsl_lightness(color: Color) -> f32 {
    let (r, g, b) = (color.r, color.g, color.b);
    (r.max(g).max(b) + r.min(g).min(b)) / 2.0
}

/// The theme's `withAlpha`.
pub(crate) fn with_alpha(color: Color, alpha: f32) -> Color {
    Theme::with_alpha(color, alpha)
}
