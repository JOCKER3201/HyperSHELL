// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsColorPicker.qml (and DCommon/Widgets/DColorSwatch.qml, DSaturationValuePicker.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a colour swatch whose dialog edits hue, saturation, value, alpha and the hex text. Kept from the build of 26 December (its color.rs).
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::{NumericValue, Role};
use hypertk::core::geom::Color;
use hypertk::dconf::Variant;
use hypertk::input::CursorShape;
use hypertk::{
    ClippingRectangle, HAlign, HoverHandler, Item, Memo, PointHandler, Prop, Rectangle, VAlign,
};

use super::parts::{Parts, clickable};
use super::{Control, ControlContext, Placement, number_of_type};
use crate::data::BoundValue;
use crate::data::schema::{ColorEncoding, integer_of};
use crate::frame::overlay::{DialogButton, DialogSpec, Overlay};
use crate::style;
use crate::theme::{Theme, argb_of_color, color_of_argb_alpha, roles};

/// A colour as hue (degrees), saturation, value and alpha (0..1).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Hsva {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub a: f32,
}

impl Hsva {
    /// The HSV form of a colour (the hexcone model).
    pub fn of(color: Color) -> Hsva {
        let (r, g, b) = (color.r, color.g, color.b);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let h = if delta <= 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        let s = if max <= 0.0 { 0.0 } else { delta / max };
        Hsva {
            h,
            s,
            v: max,
            a: color.a,
        }
    }

    /// The colour.
    pub fn color(self) -> Color {
        let c = self.v * self.s;
        let h = (self.h.rem_euclid(360.0)) / 60.0;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = self.v - c;
        Color::new(r + m, g + m, b + m, self.a)
    }
}

/// A colour's hex text: `#AARRGGBB` for integer colours, `#RRGGBB` for string ones.
pub(crate) fn hex_text(color: Color, encoding: ColorEncoding) -> String {
    let argb = argb_of_color(color);
    match encoding {
        ColorEncoding::Argb => format!("#{argb:08X}"),
        ColorEncoding::Hex => format!("#{:06X}", argb & 0x00ff_ffff),
    }
}

/// A typed hex text: `#RRGGBB` or `#AARRGGBB` (the `#` optional; alpha only for integer colours).
pub(crate) fn parse_hex(text: &str, encoding: ColorEncoding) -> Option<Color> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    match (hex.len(), encoding) {
        (6, _) => Some(color_of_argb_alpha(0xff00_0000 | value)),
        (8, ColorEncoding::Argb) => Some(color_of_argb_alpha(value)),
        _ => None,
    }
}

/// A key value as a colour: `None` for an unset integer colour (`-1`) or a value that is no colour.
pub(crate) fn color_of_value(value: &Variant, encoding: ColorEncoding) -> Option<Color> {
    match encoding {
        ColorEncoding::Argb => {
            let number = integer_of(value)?;
            if number < 0 {
                return None;
            }
            Some(color_of_argb_alpha((number & 0xffff_ffff) as u32))
        }
        ColorEncoding::Hex => parse_hex(value.as_str()?, ColorEncoding::Hex),
    }
}

/// A colour as a value of the key's type.
pub(crate) fn value_of_color(color: Color, encoding: ColorEncoding, value_type: &str) -> Variant {
    match encoding {
        ColorEncoding::Argb => number_of_type(value_type, f64::from(argb_of_color(color)))
            .unwrap_or(Variant::Int64(i64::from(argb_of_color(color)))),
        ColorEncoding::Hex => Variant::String(hex_text(color, ColorEncoding::Hex)),
    }
}

/// A round swatch of `color` with a checkerboard under transparent colours; "unset" shows the checkerboard alone.
pub(crate) fn swatch(kit: &Parts, color: Memo<Option<Color>>, size: f32) -> Item {
    let clip = ClippingRectangle::new();
    kit.bind_px(&clip.implicit_width, size);
    kit.bind_px(&clip.implicit_height, size);
    {
        let height = clip.height.clone();
        kit.shape().bind_pill(&clip.radius, move || height.get());
    }
    clip.color.set(Color::new(0.8, 0.8, 0.8, 1.0));
    for (column, row) in [(0, 0), (1, 1)] {
        let square = Rectangle::new();
        clip.add_child(&square);
        square.color.set(Color::new(1.0, 1.0, 1.0, 1.0));
        {
            let width = clip.width.clone();
            square.x.bind(move || width.get() / 2.0 * column as f32);
            let width = clip.width.clone();
            square.width.bind(move || width.get() / 2.0);
        }
        {
            let height = clip.height.clone();
            square.y.bind(move || height.get() / 2.0 * row as f32);
            let height = clip.height.clone();
            square.height.bind(move || height.get() / 2.0);
        }
    }
    let fill = Rectangle::new();
    clip.add_child(&fill);
    fill.anchors().fill(Some(&clip));
    fill.color
        .bind(move || color.get().unwrap_or(Color::TRANSPARENT));
    kit.bind_px(&clip.border_width, 1.0);
    kit.bind_color(&clip.border_color, roles::OUTLINE, None);
    clip.item.clone()
}

/// The colour editor of the dialog: HSV and alpha sliders, the hex field, the preset swatches.
pub(crate) struct ColorEditor {
    pub item: Item,
    pub hsva: Prop<Hsva>,
    pub hex: hypertk::TextInput,
}

/// A slider of the editor: `label`, a track for `0..=max` of one channel.
fn channel_slider(
    kit: &Parts,
    label: &str,
    hsva: &Prop<Hsva>,
    max: f32,
    get: fn(&Hsva) -> f32,
    set: fn(&mut Hsva, f32),
) -> Item {
    let row = Item::new();
    kit.bind_px(&row.implicit_height, 40.0);
    let name = kit.text(style::LABEL_LARGE, roles::ON_SURFACE_VARIANT, label);
    row.add_child(&name);
    name.vertical_alignment.set(VAlign::Center);
    kit.bind_px(&name.width, 88.0);
    {
        let height = row.height.clone();
        name.height.bind(move || height.get());
    }
    let track = Rectangle::new();
    row.add_child(&track);
    kit.bind_px(&track.height, 8.0);
    kit.bind_pill(&track);
    kit.bind_color(&track.color, roles::SURFACE_CONTAINER_HIGHEST, None);
    track.anchors().vertical_center(Some(row.vertical_center()));
    {
        let width = name.width.clone();
        track.x.bind(move || width.get());
    }
    {
        let (width, x, value_width) = (row.width.clone(), track.x.clone(), kit.px(56.0));
        track
            .width
            .bind(move || (width.get() - x.get() - value_width.get()).max(0.0));
    }
    let fraction = {
        let hsva = hsva.clone();
        Memo::new(move || (get(&hsva.get()) / max).clamp(0.0, 1.0))
    };
    let handle = Rectangle::new();
    track.add_child(&handle);
    kit.bind_px(&handle.width, 20.0);
    kit.bind_px(&handle.height, 20.0);
    kit.bind_pill(&handle);
    kit.bind_color(&handle.color, roles::PRIMARY, None);
    handle
        .anchors()
        .vertical_center(Some(track.vertical_center()));
    {
        let (width, own, fraction) = (track.width.clone(), handle.width.clone(), fraction.clone());
        handle
            .x
            .bind(move || fraction.get() * (width.get() - own.get()).max(0.0));
    }
    let value = kit.text(style::LABEL_LARGE, roles::ON_SURFACE, "");
    row.add_child(&value);
    value.horizontal_alignment.set(HAlign::Right);
    value.vertical_alignment.set(VAlign::Center);
    {
        let hsva = hsva.clone();
        value.text.bind(move || {
            format!(
                "{:.0}",
                get(&hsva.get()) * if max <= 1.0 { 100.0 } else { 1.0 }
            )
        });
    }
    kit.bind_px(&value.width, 48.0);
    {
        let (width, own) = (row.width.clone(), value.width.clone());
        value.x.bind(move || width.get() - own.get());
    }
    {
        let height = row.height.clone();
        value.height.bind(move || height.get());
    }
    let target = Item::new();
    row.add_child(&target);
    {
        let x = track.x.clone();
        target.x.bind(move || x.get());
        let width = track.width.clone();
        target.width.bind(move || width.get());
        let height = row.height.clone();
        target.height.bind(move || height.get());
    }
    let pointer = PointHandler::new(&target);
    pointer.exclusive.set(true);
    let hover = HoverHandler::new(&target);
    hover.cursor_shape.set(Some(CursorShape::Pointer));
    let apply = {
        let (hsva, width) = (hsva.clone(), target.width.clone());
        move |x: f32| {
            let fraction = (x / width.get_untracked().max(1.0)).clamp(0.0, 1.0);
            hsva.update(|value| set(value, fraction * max));
        }
    };
    {
        let apply = apply.clone();
        pointer
            .pressed
            .connect(move |point| apply(point.position.x))
            .detach();
    }
    pointer
        .moved
        .connect(move |point| apply(point.position.x))
        .detach();
    let accessible = row.accessible();
    accessible.role.set(Role::Slider);
    accessible.name.set(label.to_owned());
    {
        let hsva = hsva.clone();
        accessible.numeric.bind(move || {
            Some(NumericValue {
                value: f64::from(get(&hsva.get())),
                min: Some(0.0),
                max: Some(f64::from(max)),
                step: None,
            })
        });
    }
    row
}

/// The editor for `initial`.
pub(crate) fn color_editor(kit: &Parts, initial: Color, encoding: ColorEncoding) -> ColorEditor {
    let item = Item::new();
    let hsva = Prop::new(Hsva::of(initial));
    let preview = {
        let hsva = hsva.clone();
        Memo::new(move || Some(hsva.get().color()))
    };
    let mut rows: Vec<Item> = Vec::new();
    // The preview and the hex field.
    let top = Item::new();
    kit.bind_px(&top.implicit_height, style::FIELD_HEIGHT);
    let shown = swatch(kit, preview, style::SWATCH);
    top.add_child(&shown);
    shown.anchors().vertical_center(Some(top.vertical_center()));
    let field = kit.field(false, None);
    top.add_child(&field.item);
    {
        let (x, sixteen) = (shown.width.clone(), kit.px(16.0));
        field.item.x.bind(move || x.get() + sixteen.get());
    }
    {
        let (width, x) = (top.width.clone(), field.item.x.clone());
        field
            .item
            .width
            .bind(move || (width.get() - x.get()).max(0.0));
    }
    let hex = field.input.clone();
    {
        let (hsva, text, focus) = (hsva.clone(), hex.text.clone(), hex.active_focus());
        item.scope().effect(move || {
            let shown = hex_text(hsva.get().color(), encoding);
            if !focus.get() {
                text.set(shown);
            }
        });
    }
    {
        let (hsva, text) = (hsva.clone(), hex.text.clone());
        hex.editing_finished
            .connect(move |()| {
                if let Some(color) = parse_hex(&text.get_untracked(), encoding) {
                    hsva.set(Hsva::of(color));
                }
                text.set(hex_text(hsva.get_untracked().color(), encoding));
            })
            .detach();
    }
    hex.accessible().name.set("Hex".to_owned());
    rows.push(top);
    rows.push(channel_slider(
        kit,
        "Hue",
        &hsva,
        360.0,
        |c| c.h,
        |c, v| c.h = v,
    ));
    rows.push(channel_slider(
        kit,
        "Saturation",
        &hsva,
        1.0,
        |c| c.s,
        |c, v| c.s = v,
    ));
    rows.push(channel_slider(
        kit,
        "Value",
        &hsva,
        1.0,
        |c| c.v,
        |c, v| c.v = v,
    ));
    if encoding == ColorEncoding::Argb {
        rows.push(channel_slider(
            kit,
            "Alpha",
            &hsva,
            1.0,
            |c| c.a,
            |c, v| c.a = v,
        ));
    } else {
        hsva.update(|c| c.a = 1.0);
    }
    // Presets: the theme's primary, then the baseline palette.
    let presets = Item::new();
    kit.bind_px(&presets.implicit_height, 48.0);
    let mut colors: Vec<Memo<Color>> = vec![kit.theme.color(roles::PRIMARY)];
    for role in [
        "primary",
        "secondary",
        "tertiary",
        "error",
        "primaryContainer",
        "secondaryContainer",
        "tertiaryContainer",
        "errorContainer",
    ] {
        let color = Theme::baseline(true).pick(role);
        colors.push(Memo::new(move || color));
    }
    for (index, color) in colors.into_iter().enumerate() {
        let shown = {
            let color = color.clone();
            Memo::new(move || Some(color.get()))
        };
        let preset = swatch(kit, shown, 32.0);
        presets.add_child(&preset);
        {
            let px = kit.px(40.0);
            preset.x.bind(move || index as f32 * px.get());
        }
        preset
            .anchors()
            .vertical_center(Some(presets.vertical_center()));
        let interaction = clickable(&preset, None);
        {
            let hsva = hsva.clone();
            interaction
                .clicked
                .connect(move |()| {
                    let picked = color.get_untracked();
                    let alpha = hsva.get_untracked().a;
                    hsva.set(Hsva {
                        a: alpha,
                        ..Hsva::of(picked)
                    });
                })
                .detach();
        }
        let accessible = preset.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set(format!("Preset {}", index + 1));
    }
    rows.push(presets);
    // Stack the rows.
    let gap = kit.px(8.0);
    let mut previous: Option<Item> = None;
    for row in &rows {
        item.add_child(row);
        {
            let width = item.width.clone();
            row.width.bind(move || width.get());
        }
        if let Some(previous) = previous {
            let (y, height, gap) = (previous.y.clone(), previous.height.clone(), gap.clone());
            row.y.bind(move || y.get() + height.get() + gap.get());
        }
        previous = Some(row.clone());
    }
    if let Some(last) = previous {
        let (y, height) = (last.y.clone(), last.height.clone());
        item.implicit_height.bind(move || y.get() + height.get());
    }
    ColorEditor { item, hsva, hex }
}

/// Opens the colour dialog: Cancel, "Unset" (when allowed) and OK; OK calls `done(Some(colour))`, Unset
/// `done(None)`.
pub(crate) fn open_color_dialog(
    kit: &Parts,
    overlay: &Overlay,
    title: &str,
    initial: Color,
    encoding: ColorEncoding,
    allow_unset: bool,
    done: Rc<dyn Fn(Option<Color>)>,
) -> ColorEditor {
    let editor = color_editor(kit, initial, encoding);
    let mut buttons = vec![DialogButton {
        label: "Cancel".to_owned(),
        style: crate::controls::ButtonStyle::Text,
        on_click: Rc::new(|| {}),
    }];
    if allow_unset {
        let done = done.clone();
        buttons.push(DialogButton {
            label: "Unset".to_owned(),
            style: crate::controls::ButtonStyle::Text,
            on_click: Rc::new(move || done(None)),
        });
    }
    {
        let (hsva, hex, done) = (editor.hsva.clone(), editor.hex.text.clone(), done.clone());
        buttons.push(DialogButton {
            label: "OK".to_owned(),
            style: crate::controls::ButtonStyle::Text,
            on_click: Rc::new(move || {
                // A hex text typed but not yet confirmed counts.
                if let Some(color) = parse_hex(&hex.get_untracked(), encoding)
                    && hex_text(hsva.get_untracked().color(), encoding) != hex_text(color, encoding)
                {
                    hsva.set(Hsva::of(color));
                }
                done(Some(hsva.get_untracked().color()));
            }),
        });
    }
    overlay.show_dialog(DialogSpec {
        title: title.to_owned(),
        text: String::new(),
        content: Some(editor.item.clone()),
        buttons,
    });
    editor
}

/// A colour swatch; its dialog edits hue, saturation, value, alpha and the hex text.
pub struct ColorControl {
    root: Item,
    value: BoundValue,
    label: String,
    encoding: ColorEncoding,
    allow_unset: bool,
    enabled: Memo<bool>,
    kit: Parts,
    overlay: Rc<Overlay>,
    text: Memo<String>,
    /// The editor of the open dialog.
    editor: RefCell<Option<ColorEditor>>,
}

impl ColorControl {
    /// Builds the control on the context's key.
    pub fn new(
        context: &ControlContext,
        encoding: ColorEncoding,
        allow_unset: bool,
    ) -> Rc<ColorControl> {
        let kit = context.parts();
        let color = {
            let value = context.value.value();
            Memo::new(move || color_of_value(&value.get(), encoding))
        };
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let shown = swatch(&kit, color.clone(), style::SWATCH);
        root.add_child(&shown);
        let unset = kit.text(style::LABEL_LARGE, roles::ON_SURFACE_VARIANT, "Unset");
        root.add_child(&unset);
        unset.vertical_alignment.set(VAlign::Center);
        {
            let (color, allow) = (color.clone(), allow_unset);
            unset.visible.bind(move || allow && color.get().is_none());
        }
        {
            let (visible, natural, eight) = (
                unset.visible.clone(),
                unset.implicit_width.clone(),
                kit.px(8.0),
            );
            let width = shown.width.clone();
            root.implicit_width.bind(move || {
                width.get()
                    + if visible.get() {
                        eight.get() + natural.get()
                    } else {
                        0.0
                    }
            });
        }
        {
            let (width, eight) = (shown.width.clone(), kit.px(8.0));
            unset.x.bind(move || width.get() + eight.get());
        }
        {
            let height = shown.height.clone();
            root.implicit_height.bind(move || height.get());
            let height = root.height.clone();
            unset.height.bind(move || height.get());
        }
        let interaction = clickable(&root, Some(context.enabled.clone()));
        let text = {
            let color = color.clone();
            Memo::new(move || match color.get() {
                Some(color) => hex_text(color, encoding),
                None => "Unset".to_owned(),
            })
        };
        let control = Rc::new(ColorControl {
            root: root.clone(),
            value: context.value.clone(),
            label: context.label.clone(),
            encoding,
            allow_unset,
            enabled: context.enabled.clone(),
            kit,
            overlay: context.page.overlay.clone(),
            text,
            editor: RefCell::new(None),
        });
        {
            let weak = Rc::downgrade(&control);
            interaction
                .clicked
                .connect(move |()| {
                    if let Some(control) = weak.upgrade() {
                        control.open();
                    }
                })
                .detach();
        }
        let accessible = root.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set(context.label.clone());
        {
            let text = control.text.clone();
            accessible.value.bind(move || Some(text.get()));
        }
        control
    }

    /// Opens the dialog on the current colour.
    fn open(&self) {
        if !self.enabled.get_untracked() {
            return;
        }
        let initial = color_of_value(&self.value.value().get_untracked(), self.encoding)
            .unwrap_or(Color::new(1.0, 1.0, 1.0, 1.0));
        let (value, encoding) = (self.value.clone(), self.encoding);
        let done: Rc<dyn Fn(Option<Color>)> = Rc::new(move |picked| {
            let written = match picked {
                Some(color) => value_of_color(color, encoding, value.info().value_type.as_str()),
                None => match number_of_type(value.info().value_type.as_str(), -1.0) {
                    Some(unset) => unset,
                    None => return,
                },
            };
            if let Err(error) = value.set(written) {
                log::debug!("settings: {}: {error}", value.info().key.path());
            }
        });
        let editor = open_color_dialog(
            &self.kit,
            &self.overlay,
            &self.label,
            initial,
            self.encoding,
            self.allow_unset,
            done,
        );
        *self.editor.borrow_mut() = Some(editor);
    }

    /// The hex field of the dialog opened last (tests).
    #[cfg(test)]
    pub(crate) fn hex_field(&self) -> Option<hypertk::TextInput> {
        self.editor
            .borrow()
            .as_ref()
            .map(|editor| editor.hex.clone())
    }
}

impl Control for ColorControl {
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
        self.open();
    }
}
