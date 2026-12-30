// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsTimeRow.qml (and DCommon/Widgets/DTimePicker.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: one time of day over an `HH:MM` text instead of SettingsTimeRow's start/end pair: a clickable chip with the
// clock glyph and the formatted time (12 or 24 hours as `org.gnome.desktop.interface clock-format` says, 24 without
// the key) that opens DTimePicker's clock-dial dialog in the overlay (its digits, the AM/PM column in 12-hour mode,
// the dial with its hand, Cancel and OK). The dial's sizes are DMS's (`clockFaceSize` 256 dp, rings at 101 and 69 dp,
// handle 48 dp, hand 2 dp, centre 8 dp); the hour→minute switch waits `clockSwitchDelay` (100 ms).
//
// Owner: settings-core.

use std::f32::consts::PI;
use std::rc::Rc;
use std::time::Duration;

use hypertk::a11y::Role;
use hypertk::dconf::Variant;
use hypertk::focus::is_press;
use hypertk::input::{DeviceSet, Keysym};
use hypertk::text::Elide;
use hypertk::{
    Animation, HAlign, Item, Memo, PauseAnimation, PointHandler, Prop, Rectangle, ScriptAction,
    SequentialAnimation, TransformOrigin, VAlign,
};

use super::extra::parse_time;
use super::parts::{Parts, clickable};
use super::{Control, ControlContext, Placement};
use crate::data::KeyRef;
use crate::frame::overlay::DialogButton;
use crate::style;
use crate::theme::roles;

/// `clockFaceSize`.
pub const FACE_SIZE: f32 = 256.0;
/// `clockOuterRingRatio × clockFaceSize`.
pub const OUTER_RING: f32 = 101.0;
/// `clockInnerRingRatio × clockFaceSize`.
pub const INNER_RING: f32 = 69.0;
/// `clockHandleSize`.
pub const HANDLE: f32 = 48.0;
/// `clockHandWidth`.
pub const HAND_WIDTH: f32 = 2.0;
/// `clockCenterSize`.
pub const CENTER: f32 = 8.0;
/// `clockSwitchDelay`.
pub const SWITCH_DELAY_MS: u64 = 100;

/// SettingsTimeRow's `formatTime`: `07:05` in 24-hour mode, `07:05 AM` in 12-hour mode.
pub fn format_time(hour: u32, minute: u32, is_24_hour: bool) -> String {
    if is_24_hour {
        return format!("{hour:02}:{minute:02}");
    }
    let shown = if hour.is_multiple_of(12) {
        12
    } else {
        hour % 12
    };
    let period = if hour >= 12 { "PM" } else { "AM" };
    format!("{shown:02}:{minute:02} {period}")
}

/// DTimePicker's `angleFromPoint`: the clockwise angle from twelve o'clock of a point relative to the dial's centre.
pub fn dial_angle(dx: f32, dy: f32) -> f32 {
    (dy.atan2(dx) * 180.0 / PI + 90.0 + 360.0) % 360.0
}

/// DTimePicker's `applyPoint`: the (hour, minute) a point of the dial picks (relative to the centre), given the
/// current time, the mode and the hour format.
pub fn dial_pick(
    (hour, minute): (u32, u32),
    minute_mode: bool,
    is_24_hour: bool,
    dx: f32,
    dy: f32,
) -> (u32, u32) {
    let angle = dial_angle(dx, dy);
    if minute_mode {
        return (hour, ((angle / 30.0).round() as u32 * 5) % 60);
    }
    let step = (angle / 30.0).round() as u32 % 12;
    if !is_24_hour {
        let pm = hour >= 12;
        let hour = match (pm, step) {
            (true, 0) => 12,
            (true, step) => step + 12,
            (false, step) => step,
        };
        return (hour, minute);
    }
    let inner = (dx * dx + dy * dy).sqrt() < (OUTER_RING + INNER_RING) / 2.0;
    let hour = match (inner, step) {
        (true, 0) => 0,
        (true, step) => step + 12,
        (false, 0) => 12,
        (false, step) => step,
    };
    (hour, minute)
}

/// DTimePicker's `nudge`: an hour or five minutes up or down, wrapping.
pub fn nudge((hour, minute): (u32, u32), minute_mode: bool, up: bool) -> (u32, u32) {
    if minute_mode {
        let step = if up { 5 } else { 55 };
        (hour, (minute + step) % 60)
    } else {
        let step = if up { 1 } else { 23 };
        ((hour + step) % 24, minute)
    }
}

/// A time of day (DMS `SettingsTimeRow`'s half): the clock glyph and the formatted time; a click opens DTimePicker.
pub struct TimeControl {
    root: Item,
    text: Memo<String>,
    context: ControlContext,
    is_24_hour: Memo<bool>,
}

impl TimeControl {
    /// Builds the control on the context's value.
    pub fn new(context: &ControlContext) -> Rc<TimeControl> {
        let kit = context.parts();
        let time = {
            let value = context.value.value();
            Memo::new(move || value.get().as_str().and_then(parse_time).unwrap_or((0, 0)))
        };
        let is_24_hour: Memo<bool> = match context
            .page
            .store
            .value(&KeyRef::new("/org/gnome/desktop/interface/clock-format"))
        {
            Some(format) => {
                let format = format.value();
                Memo::new(move || format.get().as_str() != Some("12h"))
            }
            None => Prop::new(true).read_only(),
        };
        let text = {
            let (time, is_24_hour) = (time.clone(), is_24_hour.clone());
            Memo::new(move || {
                let (hour, minute) = time.get();
                format_time(hour, minute, is_24_hour.get())
            })
        };
        let root = Rectangle::new();
        kit.bind_color(&root.color, crate::theme::Surface::Control.role(), None);
        kit.bind_shape(&root, style::FIELD_RADIUS);
        kit.bind_px(&root.implicit_height, style::FIELD_HEIGHT);
        let glyph = kit.style.icon("schedule", style::ICON_SIZE);
        root.add_child(&glyph);
        kit.bind_color(
            &glyph.color,
            roles::ON_SURFACE_VARIANT,
            Some(context.enabled.clone()),
        );
        glyph
            .anchors()
            .vertical_center(Some(root.vertical_center()));
        {
            let pad = kit.px(style::SPACING_M);
            glyph.x.bind(move || pad.get());
        }
        let label = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE, "");
        root.add_child(&label);
        kit.bind_color(
            &label.color,
            roles::ON_SURFACE,
            Some(context.enabled.clone()),
        );
        {
            let text = text.clone();
            label.text.bind(move || text.get());
        }
        label.elide.set(Elide::End);
        label
            .anchors()
            .vertical_center(Some(root.vertical_center()));
        {
            let x = kit.px(style::SPACING_M + style::ICON_SIZE + style::SPACING_S);
            label.x.bind(move || x.get());
        }
        {
            let (natural, x, pad) = (
                label.implicit_width.clone(),
                kit.px(style::SPACING_M + style::ICON_SIZE + style::SPACING_S),
                kit.px(style::SPACING_M),
            );
            root.implicit_width
                .bind(move || x.get() + natural.get() + pad.get());
        }
        let interaction = clickable(&root, Some(context.enabled.clone()));
        kit.state_layer(&root, roles::ON_SURFACE, &interaction);
        let accessible = root.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set(context.label.clone());
        {
            let text = text.clone();
            accessible.value.bind(move || Some(text.get()));
        }
        let control = Rc::new(TimeControl {
            root: root.item.clone(),
            text,
            context: context.clone(),
            is_24_hour,
        });
        {
            let weak = Rc::downgrade(&control);
            interaction
                .clicked
                .connect(move |()| {
                    if let Some(control) = weak.upgrade() {
                        control.open_picker();
                    }
                })
                .detach();
        }
        control
    }

    /// Opens DTimePicker on the value; OK writes `HH:MM`.
    fn open_picker(&self) {
        if !self.context.enabled.get_untracked() {
            return;
        }
        let (hour, minute) = self
            .context
            .value
            .value()
            .get_untracked()
            .as_str()
            .and_then(parse_time)
            .unwrap_or((0, 0));
        let picker = TimePicker::new(
            &self.context.parts(),
            (hour, minute),
            self.is_24_hour.get_untracked(),
        );
        let accept = {
            let (value, time) = (self.context.value.clone(), picker.time.clone());
            Rc::new(move || {
                let (hour, minute) = time.get_untracked();
                if let Err(error) = value.set(Variant::String(format!("{hour:02}:{minute:02}"))) {
                    log::debug!("settings: {}: {error}", value.info().key.path());
                }
            })
        };
        let overlay = self.context.page.overlay.clone();
        {
            let (accept, weak) = (accept.clone(), Rc::downgrade(&overlay));
            *picker.accepted.borrow_mut() = Some(Rc::new(move || {
                accept();
                if let Some(overlay) = weak.upgrade() {
                    overlay.close();
                }
            }));
        }
        overlay.dialog(
            &self.context.label,
            picker.root.clone(),
            vec![
                DialogButton::text("Cancel", Rc::new(|| {})),
                DialogButton::text("OK", accept),
            ],
        );
        picker.hour_digit.force_active_focus();
        PICKER.with(|cell| *cell.borrow_mut() = Rc::downgrade(&picker));
        // The picker lives with its content (the dialog destroys it when it closes).
        let keep = picker.clone();
        picker.root.scope().on_drop(move || drop(keep));
    }
}

/// Return's action of a picker.
type Accepted = Rc<std::cell::RefCell<Option<Rc<dyn Fn()>>>>;

thread_local! {
    /// The open picker (one dialog at a time).
    static PICKER: std::cell::RefCell<std::rc::Weak<TimePicker>> = const { std::cell::RefCell::new(std::rc::Weak::new()) };
}

/// The open time picker (tests operate it).
pub fn open_picker() -> Option<Rc<TimePicker>> {
    PICKER.with(|cell| {
        let picker = cell.borrow().upgrade()?;
        (!picker.root.is_destroyed()).then_some(picker)
    })
}

/// DMS `DTimePicker`'s content: the digits (hour and minute, the AM/PM column) and the dial.
pub struct TimePicker {
    /// The content item (the dialog lays it out).
    pub root: Item,
    /// The picked time.
    pub time: Prop<(u32, u32)>,
    /// Minutes on the dial (else hours).
    pub minute_mode: Prop<bool>,
    /// 24-hour mode.
    pub is_24_hour: bool,
    /// The dial (tests press on it).
    pub face: Item,
    /// The hour and minute digits.
    pub hour_digit: Item,
    pub minute_digit: Item,
    /// The AM and PM buttons (12-hour mode).
    pub am: Option<Item>,
    pub pm: Option<Item>,
    /// Return's action (OK).
    accepted: Accepted,
    _switch: Rc<std::cell::RefCell<Option<SequentialAnimation>>>,
}

impl TimePicker {
    fn new(kit: &Parts, initial: (u32, u32), is_24_hour: bool) -> Rc<TimePicker> {
        let time = Prop::new((initial.0.min(23), initial.1.min(59)));
        let minute_mode = Prop::new(false);
        let accepted: Accepted = Rc::default();
        // DTimePicker's keys (the digits forward theirs, `Keys.forwardTo: [root]`): arrows nudge, Return is OK, A and
        // P set the period; Escape is the dialog's (Cancel).
        let keys: Rc<dyn Fn(&hypertk::input::KeyEvent) -> bool> = {
            let (time, mode, accepted) = (time.clone(), minute_mode.clone(), accepted.clone());
            Rc::new(move |event| {
                let key = event.keysym;
                let letter = key.to_lower();
                let period_key = !is_24_hour
                    && (letter == Keysym::from_char('a') || letter == Keysym::from_char('p'));
                let used = matches!(
                    key,
                    Keysym::UP
                        | Keysym::DOWN
                        | Keysym::LEFT
                        | Keysym::RIGHT
                        | Keysym::RETURN
                        | Keysym::KP_ENTER
                ) || period_key;
                if !used || event.modifiers.ctrl() || event.modifiers.alt() {
                    return false;
                }
                if !is_press(event) {
                    return true;
                }
                match key {
                    Keysym::UP | Keysym::RIGHT => {
                        time.set(nudge(time.get_untracked(), mode.get_untracked(), true));
                    }
                    Keysym::DOWN | Keysym::LEFT => {
                        time.set(nudge(time.get_untracked(), mode.get_untracked(), false));
                    }
                    Keysym::RETURN | Keysym::KP_ENTER => {
                        let accept = accepted.borrow().clone();
                        if let Some(accept) = accept {
                            accept();
                        }
                    }
                    _ => {
                        time.set(set_period(
                            time.get_untracked(),
                            letter == Keysym::from_char('p'),
                        ));
                    }
                }
                true
            })
        };
        let root = Item::new();
        root.set_debug_name("time-picker");
        // The digits: `iconButtonSize × 2` high; the hour and minute buttons, the colon, the period column.
        let digit_height = style::ICON_BUTTON_SIZE * 2.0;
        let digit_width = if is_24_hour {
            digit_height + style::SPACING_L * 2.0 + style::SPACING_XXS
        } else {
            digit_height + style::SPACING_L
        };
        let row = Item::new();
        root.add_child(&row);
        kit.bind_px(&row.height, digit_height);
        let digit = |minutes: bool| {
            let button = Rectangle::new();
            row.add_child(&button);
            kit.bind_px(&button.width, digit_width);
            kit.bind_px(&button.height, digit_height);
            kit.bind_shape(&button, style::RADIUS_S);
            let selected = {
                let mode = minute_mode.clone();
                Memo::new(move || mode.get() == minutes)
            };
            {
                let (selected, on, off) = (
                    selected.clone(),
                    kit.theme.color(roles::PRIMARY_CONTAINER),
                    kit.theme.color(crate::theme::Surface::Row.role()),
                );
                button
                    .color
                    .bind(move || if selected.get() { on.get() } else { off.get() });
            }
            let label = kit.text((style::FONT_DISPLAY * 1.6, 64.0), roles::ON_SURFACE, "");
            button.add_child(&label);
            label.horizontal_alignment.set(HAlign::Center);
            label.vertical_alignment.set(VAlign::Center);
            label.anchors().fill(Some(&button));
            {
                let (selected, on, off) = (
                    selected.clone(),
                    kit.theme.color(roles::ON_PRIMARY_CONTAINER),
                    kit.theme.color(roles::ON_SURFACE),
                );
                label
                    .color
                    .bind(move || if selected.get() { on.get() } else { off.get() });
            }
            {
                let time = time.clone();
                label.text.bind(move || {
                    let (hour, minute) = time.get();
                    if minutes {
                        format!("{minute:02}")
                    } else if is_24_hour {
                        format!("{hour:02}")
                    } else {
                        let shown = if hour.is_multiple_of(12) {
                            12
                        } else {
                            hour % 12
                        };
                        format!("{shown:02}")
                    }
                });
            }
            // Before the button's own Return (its click): the picker's keys first.
            {
                let keys = keys.clone();
                button.on_key(move |event| keys(event)).detach();
            }
            let interaction = clickable(&button, None);
            kit.state_layer(&button, roles::PRIMARY, &interaction);
            {
                let mode = minute_mode.clone();
                interaction
                    .clicked
                    .connect(move |()| mode.set(minutes))
                    .detach();
            }
            // Focus selects the mode (DMS's `onActiveFocusChanged`).
            {
                let (mode, focus) = (minute_mode.clone(), button.active_focus());
                button.scope().effect(move || {
                    if focus.get() {
                        hypertk::untracked(|| mode.set(minutes));
                    }
                });
            }
            let accessible = button.accessible();
            accessible.role.set(Role::Button);
            accessible
                .name
                .set(if minutes { "Minute" } else { "Hour" }.to_owned());
            button.item.clone()
        };
        let hour_digit = digit(false);
        let colon = kit.text((style::FONT_DISPLAY * 1.6, 64.0), roles::ON_SURFACE, ":");
        row.add_child(&colon);
        colon.horizontal_alignment.set(HAlign::Center);
        colon.vertical_alignment.set(VAlign::Center);
        kit.bind_px(&colon.width, style::SPACING_XL);
        {
            let height = row.height.clone();
            colon.height.bind(move || height.get());
        }
        let minute_digit = digit(true);
        {
            let (x, width) = (hour_digit.x.clone(), hour_digit.width.clone());
            colon.x.bind(move || x.get() + width.get());
        }
        {
            let (x, width) = (colon.x.clone(), colon.width.clone());
            minute_digit.x.bind(move || x.get() + width.get());
        }
        let (mut am, mut pm) = (None, None);
        let mut row_width: Memo<f32> = {
            let (x, width) = (minute_digit.x.clone(), minute_digit.width.clone());
            Memo::new(move || x.get() + width.get())
        };
        if !is_24_hour {
            let column = Rectangle::new();
            row.add_child(&column);
            column.color.set(hypertk::core::geom::Color::TRANSPARENT);
            kit.bind_px(&column.border_width, 1.0);
            kit.bind_color(&column.border_color, roles::OUTLINE, None);
            kit.bind_shape(&column, style::RADIUS_S);
            kit.bind_px(&column.width, style::ICON_BUTTON_SIZE + style::SPACING_M);
            kit.bind_px(&column.height, digit_height);
            {
                let (x, width, gap) = (
                    minute_digit.x.clone(),
                    minute_digit.width.clone(),
                    kit.px(style::SPACING_M),
                );
                column.x.bind(move || x.get() + width.get() + gap.get());
            }
            for afternoon in [false, true] {
                let button = Rectangle::new();
                column.add_child(&button);
                {
                    let width = column.width.clone();
                    button.width.bind(move || width.get());
                }
                {
                    let height = column.height.clone();
                    button.height.bind(move || (height.get() / 2.0).floor());
                }
                if afternoon {
                    let height = column.height.clone();
                    button
                        .y
                        .bind(move || height.get() - (height.get() / 2.0).floor());
                }
                let chosen = {
                    let time = time.clone();
                    Memo::new(move || (time.get().0 >= 12) == afternoon)
                };
                {
                    let (chosen, on) = (chosen.clone(), kit.theme.color("tertiaryContainer"));
                    button.color.bind(move || {
                        if chosen.get() {
                            on.get()
                        } else {
                            hypertk::core::geom::Color::TRANSPARENT
                        }
                    });
                }
                let label = kit.text(
                    style::LABEL_MEDIUM,
                    roles::ON_SURFACE_VARIANT,
                    if afternoon { "PM" } else { "AM" },
                );
                button.add_child(&label);
                label.horizontal_alignment.set(HAlign::Center);
                label.vertical_alignment.set(VAlign::Center);
                label.anchors().fill(Some(&button));
                {
                    let (chosen, on, off) = (
                        chosen.clone(),
                        kit.theme.color("onTertiaryContainer"),
                        kit.theme.color(roles::ON_SURFACE_VARIANT),
                    );
                    label
                        .color
                        .bind(move || if chosen.get() { on.get() } else { off.get() });
                }
                let interaction = clickable(&button, None);
                kit.state_layer_rect(&button, roles::ON_SURFACE, &interaction);
                {
                    let time = time.clone();
                    interaction
                        .clicked
                        .connect(move |()| time.set(set_period(time.get_untracked(), afternoon)))
                        .detach();
                }
                let accessible = button.accessible();
                accessible.role.set(Role::RadioButton);
                accessible
                    .name
                    .set(if afternoon { "PM" } else { "AM" }.to_owned());
                if afternoon {
                    pm = Some(button.item.clone());
                } else {
                    am = Some(button.item.clone());
                }
            }
            let (x, width) = (column.x.clone(), column.width.clone());
            row_width = Memo::new(move || x.get() + width.get());
        }
        {
            let row_width = row_width.clone();
            row.width.bind(move || row_width.get());
        }
        {
            let (width, own) = (root.width.clone(), row.width.clone());
            row.x
                .bind(move || ((width.get() - own.get()) / 2.0).max(0.0).round());
        }
        // The dial.
        let face = Rectangle::new();
        root.add_child(&face);
        face.set_debug_name("time-dial");
        kit.bind_px(&face.width, FACE_SIZE);
        kit.bind_px(&face.height, FACE_SIZE);
        {
            let width = face.width.clone();
            face.radius.bind(move || width.get() / 2.0);
        }
        kit.bind_color(&face.color, crate::theme::Surface::Row.role(), None);
        {
            let (width, own) = (root.width.clone(), face.width.clone());
            face.x
                .bind(move || ((width.get() - own.get()) / 2.0).max(0.0).round());
        }
        {
            let (y, height, gap) = (
                row.y.clone(),
                row.height.clone(),
                kit.px(style::SPACING_XL + style::SPACING_M),
            );
            face.y.bind(move || y.get() + height.get() + gap.get());
        }
        let dp = kit.px(1.0);
        let hand_length = {
            let (time, mode, dp) = (time.clone(), minute_mode.clone(), dp.clone());
            Memo::new(move || {
                let (hour, _) = time.get();
                let inner = !mode.get() && is_24_hour && (hour == 0 || hour > 12);
                dp.get() * if inner { INNER_RING } else { OUTER_RING }
            })
        };
        let hand = Item::new();
        face.add_child(&hand);
        hand.transform_origin.set(TransformOrigin::Top);
        {
            let dp = dp.clone();
            hand.width.bind(move || dp.get() * HAND_WIDTH);
        }
        {
            let length = hand_length.clone();
            hand.height.bind(move || length.get());
        }
        {
            let (width, dp) = (face.width.clone(), dp.clone());
            hand.x.bind(move || width.get() / 2.0 - dp.get());
        }
        {
            let width = face.width.clone();
            hand.y.bind(move || width.get() / 2.0);
        }
        {
            let (time, mode) = (time.clone(), minute_mode.clone());
            hand.rotation.bind(move || {
                let (hour, minute) = time.get();
                let angle = if mode.get() {
                    minute as f32 * 6.0
                } else {
                    (hour % 12) as f32 * 30.0
                };
                angle + 180.0
            });
        }
        let line = Rectangle::new();
        hand.add_child(&line);
        line.anchors().fill(Some(&hand));
        kit.bind_color(&line.color, roles::PRIMARY, None);
        let handle = Rectangle::new();
        hand.add_child(&handle);
        kit.bind_px(&handle.width, HANDLE);
        kit.bind_px(&handle.height, HANDLE);
        {
            let width = handle.width.clone();
            handle.radius.bind(move || width.get() / 2.0);
        }
        kit.bind_color(&handle.color, roles::PRIMARY, None);
        {
            let (width, own) = (hand.width.clone(), handle.width.clone());
            handle.x.bind(move || (width.get() - own.get()) / 2.0);
        }
        {
            let (height, own) = (hand.height.clone(), handle.height.clone());
            handle.y.bind(move || height.get() - own.get() / 2.0);
        }
        let center = Rectangle::new();
        face.add_child(&center);
        kit.bind_px(&center.width, CENTER);
        kit.bind_px(&center.height, CENTER);
        {
            let width = center.width.clone();
            center.radius.bind(move || width.get() / 2.0);
        }
        kit.bind_color(&center.color, roles::PRIMARY, None);
        center.anchors().center_in(Some(&face));
        // The numbers: twelve (or 24 in two rings for hours in 24-hour mode).
        for index in 0..24usize {
            let inner_ring = index >= 12;
            let step = (index % 12) as u32;
            let cell = Item::new();
            face.add_child(&cell);
            kit.bind_px(&cell.width, HANDLE);
            kit.bind_px(&cell.height, HANDLE);
            {
                let mode = minute_mode.clone();
                cell.visible
                    .bind(move || !inner_ring || (is_24_hour && !mode.get()));
            }
            let angle = (step as f32 * 30.0 - 90.0) * PI / 180.0;
            {
                let (face_width, dp) = (face.width.clone(), dp.clone());
                let radius = if inner_ring { INNER_RING } else { OUTER_RING };
                cell.x.bind(move || {
                    face_width.get() / 2.0 + dp.get() * (radius * angle.cos() - HANDLE / 2.0)
                });
            }
            {
                let (face_width, dp) = (face.width.clone(), dp.clone());
                let radius = if inner_ring { INNER_RING } else { OUTER_RING };
                cell.y.bind(move || {
                    face_width.get() / 2.0 + dp.get() * (radius * angle.sin() - HANDLE / 2.0)
                });
            }
            let value = {
                let mode = minute_mode.clone();
                Memo::new(move || {
                    if mode.get() {
                        step * 5
                    } else if inner_ring {
                        if step == 0 { 0 } else { step + 12 }
                    } else if step == 0 {
                        12
                    } else {
                        step
                    }
                })
            };
            let selected = {
                let (value, time, mode) = (value.clone(), time.clone(), minute_mode.clone());
                Memo::new(move || {
                    let (hour, minute) = time.get();
                    if mode.get() {
                        minute == value.get()
                    } else if is_24_hour {
                        hour == value.get()
                    } else {
                        hour % 12 == value.get() % 12
                    }
                })
            };
            let label = kit.text(
                if inner_ring {
                    style::BODY_SMALL
                } else {
                    style::BODY_MEDIUM
                },
                roles::ON_SURFACE,
                "",
            );
            cell.add_child(&label);
            label.horizontal_alignment.set(HAlign::Center);
            label.vertical_alignment.set(VAlign::Center);
            label.anchors().fill(Some(&cell));
            {
                let (value, mode) = (value.clone(), minute_mode.clone());
                label.text.bind(move || {
                    let value = value.get();
                    if mode.get() || inner_ring {
                        format!("{value:02}")
                    } else {
                        value.to_string()
                    }
                });
            }
            {
                let (selected, on, off) = (
                    selected.clone(),
                    kit.theme.color(roles::ON_PRIMARY),
                    kit.theme.color(roles::ON_SURFACE),
                );
                label
                    .color
                    .bind(move || if selected.get() { on.get() } else { off.get() });
            }
        }
        // Pressing and dragging on the dial picks; releasing in hour mode moves to the minutes after 100 ms.
        let switch: Rc<std::cell::RefCell<Option<SequentialAnimation>>> = Rc::default();
        let press = PointHandler::new(&face);
        press.exclusive.set(true);
        press.accepted_devices.set(DeviceSet::ALL);
        let apply = {
            let (time, mode, face_width) = (time.clone(), minute_mode.clone(), face.width.clone());
            let dp = dp.clone();
            Rc::new(move |x: f32, y: f32| {
                let half = face_width.get_untracked() / 2.0;
                let scale = dp.get_untracked().max(0.01);
                let picked = dial_pick(
                    time.get_untracked(),
                    mode.get_untracked(),
                    is_24_hour,
                    (x - half) / scale,
                    (y - half) / scale,
                );
                time.set(picked);
            })
        };
        {
            let apply = apply.clone();
            press
                .pressed
                .connect(move |point| apply(point.position.x, point.position.y))
                .detach();
        }
        {
            let apply = apply.clone();
            press
                .moved
                .connect(move |point| apply(point.position.x, point.position.y))
                .detach();
        }
        {
            let (mode, switch, weak) = (minute_mode.clone(), switch.clone(), root.downgrade());
            press
                .released
                .connect(move |_| {
                    if mode.get_untracked() {
                        return;
                    }
                    let delay = SequentialAnimation::new();
                    delay.add(PauseAnimation::new(Duration::from_millis(SWITCH_DELAY_MS)));
                    {
                        let mode = mode.clone();
                        delay.add(ScriptAction::new(move || mode.set(true)));
                    }
                    if let Some(window) = weak.upgrade().and_then(|root| root.window()) {
                        delay.set_clock(window.clock());
                    }
                    delay.start();
                    *switch.borrow_mut() = Some(delay);
                })
                .detach();
        }
        {
            let (height, y) = (face.height.clone(), face.y.clone());
            root.implicit_height.bind(move || y.get() + height.get());
        }
        {
            let width = row.width.clone();
            let face_width = face.width.clone();
            root.implicit_width
                .bind(move || width.get().max(face_width.get()));
        }
        {
            let keys = keys.clone();
            root.on_key(move |event| keys(event)).detach();
        }
        Rc::new(TimePicker {
            root,
            time,
            minute_mode,
            is_24_hour,
            face: face.item.clone(),
            hour_digit,
            minute_digit,
            am,
            pm,
            accepted,
            _switch: switch,
        })
    }
}

/// DTimePicker's `setPeriod`: the same hour before or after noon.
fn set_period((hour, minute): (u32, u32), afternoon: bool) -> (u32, u32) {
    let base = hour % 12;
    (if afternoon { base + 12 } else { base }, minute)
}

impl Control for TimeControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn activate(&self) {
        self.open_picker();
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        vec![("button", self.root.clone())]
    }
}
