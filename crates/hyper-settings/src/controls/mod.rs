// hyper-shell, no QML counterpart: the controls (docs/SETTINGS.md section 6.4): which DMS widget a value gets, the
// parameters of each kind, value formatting (kept from the build of 26 December), the widget kit page builders build
// their own rows from, and the widgets (one private submodule each, settings-core's).
//
// Owner: settings-core.

mod action;
mod checklist;
mod choice;
mod color;
mod dict_list;
pub mod extra;
mod gradient;
mod log_scale;
pub(crate) mod parts;
mod slider;
mod spin_box;
mod string_list;
mod switch;
mod text_field;
pub mod time;
mod tuple;
mod variant_text;

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::dconf::{Variant, VariantType};
use hypertk::text::{Elide, Wrap};
use hypertk::{
    Anim, Animation, ClippingRectangle, HAlign, Item, Memo, Prop, PropertyAnimation, Rectangle,
    VAlign,
};

use crate::data::schema::{KeyRef, integer_bounds};
use crate::data::{
    BoundValue, ColorEncoding, FieldInfo, KeyInfo, KeyKind, StoreError, ValueSource,
};
use crate::page::{ControlSpec, PageContext, RowSpec};
use crate::style;
use crate::theme::{Surface, roles};

pub use action::ActionControl;
pub use checklist::ChecklistControl;
pub use choice::{ChoiceControl, ChoiceStyle};
pub use color::ColorControl;
pub use dict_list::DictListControl;
pub use extra::{FileControl, FontControl, OutputPickerControl, PasswordControl, SwatchesControl};
pub use gradient::GradientControl;
pub use slider::SliderControl;
pub use spin_box::SpinBoxControl;
pub use string_list::StringListControl;
pub use switch::SwitchControl;
pub use text_field::TextControl;
pub use time::TimeControl;
pub use tuple::TupleControl;
pub use variant_text::VariantTextControl;

/// An integer key with a range at most this wide gets a slider (step 1); wider or unranged: a stepper.
pub const SLIDER_MAX_INT_SPAN: i128 = 100;
/// A double key with a range at most this wide gets a slider; wider or unranged: a stepper.
pub const SLIDER_MAX_DOUBLE_SPAN: f64 = 100.0;
/// The step of an unranged double key's stepper.
pub const UNRANGED_DOUBLE_STEP: f64 = 0.1;
/// The decimals of an unranged double key's stepper.
pub const UNRANGED_DOUBLE_DECIMALS: u8 = 3;

/// The unit a number is shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Unit {
    /// The bare number.
    #[default]
    None,
    /// `12 px`.
    Px,
    /// `250 ms`.
    Ms,
    /// `30 s`.
    Seconds,
    /// `5 min`.
    Minutes,
    /// A fraction 0..1 shown as `45 %` (the value × 100).
    Fraction,
    /// A value already in per cent: `45 %`.
    Percent,
    /// `90°`.
    Degrees,
    /// `4000 K`.
    Kelvin,
    /// `60 Hz`.
    Hertz,
    /// `1.5×`.
    Factor,
    /// `13.3″`.
    Inches,
    /// A suffix of the page's own, after a space.
    Suffix(&'static str),
    /// A suffix of the page's own after a space, and at the minimum a label instead of the number (Qt's special
    /// value text): `Automatic` for 0, `1000 nits` above it.
    SuffixOrAtMin(&'static str, &'static str),
}

/// A number control's parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberParams {
    /// Bounds (inclusive).
    pub min: f64,
    pub max: f64,
    /// Step (slider ticks, stepper buttons).
    pub step: f64,
    /// Decimals shown (0 for integers).
    pub decimals: u8,
    /// Whether the value is an integer type (written as the key's type).
    pub integer: bool,
    /// The unit.
    pub unit: Unit,
}

/// A choice: the value written and its label.
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceOption {
    /// The value (an enum nick as `Variant::String`, or any value of the key's type).
    pub value: Variant,
    /// The label shown.
    pub label: String,
}

/// One swatch of a swatch grid (DMS `SettingsSwatchGrid`).
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    /// The value written.
    pub value: Variant,
    /// Its name (tooltip, accessible name).
    pub label: String,
    /// The colour drawn.
    pub color: Color,
}

/// A value a logarithmic slider offers below its range, with the label its field shows instead of the number
/// (HyperWM's -1 of a luminance override, "From EDID"; the shell's 0 of a peak brightness, "Automatic").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpecialValue {
    /// The value written.
    pub value: f64,
    /// What the field shows for it, and what may be typed to choose it.
    pub label: &'static str,
}

/// One number of a tuple control (gaps, vec2).
#[derive(Clone, Debug, PartialEq)]
pub struct TupleField {
    /// Its label (`Top`, `Right`, `Bottom`, `Left`; `X`, `Y`).
    pub label: String,
    /// Its parameters.
    pub params: NumberParams,
}

/// What a file field chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// Images (png, jpg, jpeg, webp, svg, …): with a preview.
    Image,
    /// Videos (mp4, mkv, webm, mov, …).
    Video,
    /// Any file.
    Any,
    /// A directory.
    Directory,
}

/// The control of a row (docs/SETTINGS.md section 6.4), each a DMS widget.
#[derive(Clone, Debug, PartialEq)]
pub enum ControlKind {
    /// `DToggle` (`b`); `inverted`: on writes false ("Reduce animation" over `enable-animations`).
    Toggle { inverted: bool },
    /// `DSlider` with the value label.
    Slider(NumberParams),
    /// `DSlider` on a logarithmic track, with a number field at its end instead of the value label: for numbers that
    /// span decades (luminances in nits, brightness factors); `special`: a value below the range that the track's
    /// start offers and the field shows by its label.
    LogSlider {
        params: NumberParams,
        special: Option<SpecialValue>,
    },
    /// `DNumberStepper`: a number field between − and +.
    Stepper(NumberParams),
    /// `DDropdown`: the current label and a menu.
    Dropdown { options: Vec<ChoiceOption> },
    /// `DButtonGroup`: separate pill buttons, the selected one filled with the primary colour (at most 5 options).
    ButtonGroup { options: Vec<ChoiceOption> },
    /// Checkboxes, one per flag.
    Checklist { options: Vec<ChoiceOption> },
    /// `DTextField`, written on Return or focus loss.
    Text { placeholder: String },
    /// `DTextField` with echo off; the value is a secret.
    Password { placeholder: String },
    /// `SettingsTimeRow`'s chip opening `DTimePicker`, over an `HH:MM` string.
    Time,
    /// `SettingsColorPicker`: a swatch opening the colour dialog.
    Color {
        encoding: ColorEncoding,
        allow_unset: bool,
    },
    /// `SettingsSwatchGrid`; `custom`: a last swatch opening the colour dialog (writes `#rrggbb`).
    Swatches { swatches: Vec<Swatch>, custom: bool },
    /// `SettingsFontDropdownRow`: a family dropdown and a size stepper over a Pango font text (`Family Size`).
    Font,
    /// A path field with a chooser dialog (images with `SettingsWallpaperThumb`'s preview); `''` means none.
    File { kind: FileKind },
    /// `SettingsDisplayPicker`: a checklist of the compositor's outputs over an `as` value.
    OutputPicker,
    /// A list of strings (`as`): add, edit, remove, move.
    StringList,
    /// `SettingsReorderList`: an ordered list of strings (`as`) with a drag handle in front of each entry (drag, or
    /// Ctrl+Up and Ctrl+Down on the focused handle); edit, add and remove as `StringList`.
    Reorder,
    /// HyperWM's lists (`aa{sv}`).
    DictList {
        fields: Vec<FieldInfo>,
        summary_field: Option<String>,
    },
    /// HyperWM's gradient: colour swatches and the angle.
    Gradient,
    /// Several numbers of a tuple, with a link toggle for gaps.
    Tuple {
        fields: Vec<TupleField>,
        linked: bool,
    },
    /// Any value as GVariant text.
    VariantText,
    /// A button that resets the value after an optional confirmation.
    ResetAction {
        label: String,
        confirm: Option<String>,
    },
}

impl ControlKind {
    /// A plain toggle.
    pub const TOGGLE: ControlKind = ControlKind::Toggle { inverted: false };

    /// A slider of an integer or double value.
    pub fn slider(min: f64, max: f64, step: f64, unit: Unit) -> ControlKind {
        ControlKind::Slider(explicit_params(min, max, step, unit))
    }

    /// A logarithmic slider with a number field, of an integer or double value from `min` to `max` (the step is the
    /// precision of what it writes), with the special value below the range when there is one.
    pub fn log_slider(
        min: f64,
        max: f64,
        step: f64,
        unit: Unit,
        special: Option<SpecialValue>,
    ) -> ControlKind {
        ControlKind::LogSlider {
            params: explicit_params(min, max, step, unit),
            special,
        }
    }

    /// A stepper of an integer or double value.
    pub fn stepper(min: f64, max: f64, step: f64, unit: Unit) -> ControlKind {
        ControlKind::Stepper(explicit_params(min, max, step, unit))
    }

    /// A dropdown of string values with labels: `(value, label)`.
    pub fn dropdown(options: &[(&str, &str)]) -> ControlKind {
        ControlKind::Dropdown {
            options: string_options(options),
        }
    }

    /// A button group of string values with labels.
    pub fn button_group(options: &[(&str, &str)]) -> ControlKind {
        ControlKind::ButtonGroup {
            options: string_options(options),
        }
    }

    /// A reset button.
    pub fn reset_action(label: &str, confirm: Option<&str>) -> ControlKind {
        ControlKind::ResetAction {
            label: label.to_owned(),
            confirm: confirm.map(str::to_owned),
        }
    }
}

/// String choice options.
fn string_options(options: &[(&str, &str)]) -> Vec<ChoiceOption> {
    options
        .iter()
        .map(|(value, label)| ChoiceOption {
            value: Variant::String((*value).to_owned()),
            label: (*label).to_owned(),
        })
        .collect()
}

/// The parameters of an explicit number control: the decimals of its step; whole steps and bounds are integers (the
/// widget writes the value's own type either way).
fn explicit_params(min: f64, max: f64, step: f64, unit: Unit) -> NumberParams {
    let decimals = decimals_for(step);
    NumberParams {
        min,
        max,
        step,
        decimals,
        integer: decimals == 0 && min.fract() == 0.0 && max.fract() == 0.0,
        unit,
    }
}

/// Where the row puts a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// At the row's end, vertically centred (toggle, dropdown, stepper, colour, buttons).
    Trailing,
    /// Under the row's texts at the row's inner width (slider, text, lists, pickers).
    Below,
    /// DMS `SettingsButtonGroupRow`: at the row's end at the control's natural width while the row leaves at least
    /// `style::BUTTON_GROUP_COMPACT_THRESHOLD` beside it, else under the texts at the row's inner width (compact: the
    /// control centres its content there). The row tells the control which through [`Control::set_compact`].
    Adaptive,
}

/// What a control is built with.
#[derive(Clone)]
pub struct ControlContext {
    /// The value it edits.
    pub value: BoundValue,
    /// The row's title (dialogs' headings, accessible names).
    pub label: String,
    /// Whether the row is enabled (writable, its condition true, available, not read-only).
    pub enabled: Memo<bool>,
    /// The page's context.
    pub page: Rc<PageContext>,
}

impl ControlContext {
    /// The pieces the widgets are built from, on the page's theme and style.
    pub(crate) fn parts(&self) -> parts::Parts {
        parts::Parts::new(self.page.theme.clone(), self.page.style.clone())
    }
}

/// A built control.
pub trait Control {
    /// Its root item (the row parents it).
    fn item(&self) -> &Item;
    /// Where the row puts it.
    fn placement(&self) -> Placement;
    /// The value as text (`On`, `12 px`, the choice's label, `#FF33AA80`, `3 entries`; `••••` for secrets): the row's
    /// accessible value and the layout report's `text`.
    fn value_text(&self) -> Memo<String>;
    /// A tap on the row outside the control (a toggle toggles, a dropdown opens, a colour opens its dialog).
    fn activate(&self) {}
    /// For [`Placement::Adaptive`]: whether the row puts the control under its texts (`true`) or at its end.
    fn set_compact(&self, compact: Memo<bool>) {
        let _ = compact;
    }
    /// Named parts for the layout report's `parts` (`decrement`, `increment`, `track`, `field`, `add`, …).
    fn parts(&self) -> Vec<(&'static str, Item)> {
        Vec::new()
    }
}

/// The automatic control of a key (a value row's without an explicit kind): the earlier
/// build's mapping with DMS's widgets (Switch → Toggle, SpinBox → Stepper, Choice → Dropdown).
pub fn control_for(key: &KeyInfo) -> ControlKind {
    match &key.kind {
        KeyKind::Bool => ControlKind::TOGGLE,
        KeyKind::Integer { min, max, ranged } => {
            let params = NumberParams {
                min: *min as f64,
                max: *max as f64,
                step: 1.0,
                decimals: 0,
                integer: true,
                unit: Unit::None,
            };
            if *ranged && max - min <= SLIDER_MAX_INT_SPAN {
                ControlKind::Slider(params)
            } else {
                ControlKind::Stepper(params)
            }
        }
        KeyKind::Double { min, max, ranged } => {
            if *ranged {
                let step = nice_step(max - min);
                let params = NumberParams {
                    min: *min,
                    max: *max,
                    step,
                    decimals: decimals_for(step),
                    integer: false,
                    unit: Unit::None,
                };
                if max - min <= SLIDER_MAX_DOUBLE_SPAN {
                    ControlKind::Slider(params)
                } else {
                    ControlKind::Stepper(params)
                }
            } else {
                ControlKind::Stepper(NumberParams {
                    min: *min,
                    max: *max,
                    step: UNRANGED_DOUBLE_STEP,
                    decimals: UNRANGED_DOUBLE_DECIMALS,
                    integer: false,
                    unit: Unit::None,
                })
            }
        }
        KeyKind::Enum { nicks } => ControlKind::Dropdown {
            options: options_of(nicks),
        },
        KeyKind::Flags { nicks } => ControlKind::Checklist {
            options: options_of(nicks),
        },
        KeyKind::String => ControlKind::Text {
            placeholder: String::new(),
        },
        KeyKind::StringList => ControlKind::StringList,
        KeyKind::Color(encoding) => ControlKind::Color {
            encoding: *encoding,
            allow_unset: *encoding == ColorEncoding::Argb && key.description.contains("-1"),
        },
        KeyKind::Gradient => ControlKind::Gradient,
        KeyKind::Gaps => {
            let (_, max) = integer_bounds("x");
            let params = NumberParams {
                min: 0.0,
                max: max as f64,
                step: 1.0,
                decimals: 0,
                integer: true,
                unit: Unit::None,
            };
            ControlKind::Tuple {
                fields: ["Top", "Right", "Bottom", "Left"]
                    .iter()
                    .map(|label| TupleField {
                        label: (*label).to_owned(),
                        params: params.clone(),
                    })
                    .collect(),
                linked: true,
            }
        }
        KeyKind::Vec2 { min, max } => {
            let (min_x, min_y) = min.unwrap_or((f64::MIN, f64::MIN));
            let (max_x, max_y) = max.unwrap_or((f64::MAX, f64::MAX));
            let field = |label: &str, min: f64, max: f64| {
                let ranged = min > f64::MIN && max < f64::MAX;
                let step = if ranged {
                    nice_step(max - min)
                } else {
                    UNRANGED_DOUBLE_STEP
                };
                TupleField {
                    label: label.to_owned(),
                    params: NumberParams {
                        min,
                        max,
                        step,
                        decimals: if ranged {
                            decimals_for(step)
                        } else {
                            UNRANGED_DOUBLE_DECIMALS
                        },
                        integer: false,
                        unit: Unit::None,
                    },
                }
            };
            ControlKind::Tuple {
                fields: vec![field("X", min_x, max_x), field("Y", min_y, max_y)],
                linked: false,
            }
        }
        KeyKind::DictList { fields } => ControlKind::DictList {
            summary_field: fields
                .iter()
                .find(|field| field.default.is_none())
                .map(|field| field.name.clone()),
            fields: fields.clone(),
        },
        KeyKind::Other => ControlKind::VariantText,
    }
}

/// Choice options of nicks, labelled with the nicks.
fn options_of(nicks: &[String]) -> Vec<ChoiceOption> {
    nicks
        .iter()
        .map(|nick| ChoiceOption {
            value: Variant::String(nick.clone()),
            label: nick.clone(),
        })
        .collect()
}

/// A value row's control: its explicit kind, else [`control_for`] with the row's unit and labels applied.
pub fn resolve(row: &RowSpec, key: &KeyInfo) -> ControlKind {
    if let ControlSpec::Kind(kind) = &row.control {
        return kind.clone();
    }
    let mut kind = control_for(key);
    let relabel = |options: &mut Vec<ChoiceOption>| {
        for option in options.iter_mut() {
            if let Some(text) = option.value.as_str()
                && let Some((_, label)) = row.labels.iter().find(|(nick, _)| *nick == text)
            {
                option.label = (*label).to_owned();
            }
        }
    };
    match &mut kind {
        ControlKind::Slider(params) | ControlKind::Stepper(params) => {
            params.unit = row.unit;
        }
        ControlKind::Tuple { fields, .. } => {
            for field in fields.iter_mut() {
                field.params.unit = row.unit;
            }
        }
        ControlKind::Dropdown { options }
        | ControlKind::ButtonGroup { options }
        | ControlKind::Checklist { options } => {
            relabel(options);
        }
        _ => {}
    }
    kind
}

/// Builds a kind's widget (DMS's look, docs/SETTINGS.md section 6.4).
pub fn build(kind: &ControlKind, context: &ControlContext) -> Rc<dyn Control> {
    match kind {
        ControlKind::Toggle { inverted } => SwitchControl::new(context, *inverted),
        ControlKind::Slider(params) => SliderControl::new(context, params.clone()),
        ControlKind::LogSlider { params, special } => {
            SliderControl::logarithmic(context, params.clone(), *special)
        }
        ControlKind::Stepper(params) => SpinBoxControl::new(context, params.clone()),
        ControlKind::Dropdown { options } => {
            ChoiceControl::new(context, options.clone(), ChoiceStyle::Menu)
        }
        ControlKind::ButtonGroup { options } => {
            ChoiceControl::new(context, options.clone(), ChoiceStyle::Segmented)
        }
        ControlKind::Checklist { options } => ChecklistControl::new(context, options.clone()),
        ControlKind::Text { placeholder } => TextControl::new(context, placeholder),
        ControlKind::Password { placeholder } => PasswordControl::new(context, placeholder),
        ControlKind::Time => TimeControl::new(context),
        ControlKind::Color {
            encoding,
            allow_unset,
        } => ColorControl::new(context, *encoding, *allow_unset),
        ControlKind::Swatches { swatches, custom } => {
            SwatchesControl::new(context, swatches.clone(), *custom)
        }
        ControlKind::Font => FontControl::new(context),
        ControlKind::File { kind } => FileControl::new(context, *kind),
        ControlKind::OutputPicker => OutputPickerControl::new(context),
        ControlKind::StringList => StringListControl::new(context),
        ControlKind::Reorder => StringListControl::reorder(context),
        ControlKind::DictList {
            fields,
            summary_field,
        } => DictListControl::new(context, fields.clone(), summary_field.clone()),
        ControlKind::Gradient => GradientControl::new(context),
        ControlKind::Tuple { fields, linked } => {
            TupleControl::new(context, fields.clone(), *linked)
        }
        ControlKind::VariantText => VariantTextControl::new(context),
        ControlKind::ResetAction { label, confirm } => {
            ActionControl::new(context, label, confirm.as_deref())
        }
    }
}

/// A key description for a page's own value (the kit's widgets): no schema, a plain type.
pub(crate) fn synthetic_info(name: &str, value_type: &str, default: Variant) -> KeyInfo {
    let value_type = VariantType::new(value_type).expect("a GVariant type");
    let kind = match value_type.as_str() {
        "b" => KeyKind::Bool,
        "d" => KeyKind::Double {
            min: f64::MIN,
            max: f64::MAX,
            ranged: false,
        },
        "as" => KeyKind::StringList,
        _ => KeyKind::String,
    };
    KeyInfo {
        key: KeyRef::owned(format!("/kit/{name}")),
        schema_id: String::new(),
        name: name.to_owned(),
        value_type,
        default,
        summary: String::new(),
        description: String::new(),
        range: None,
        choices: Vec::new(),
        kind,
        order: 0,
    }
}

/// A value the kit's widgets show and write through a function (a page's own value).
struct FnSource {
    info: KeyInfo,
    value: Memo<Variant>,
    writable: Memo<bool>,
    write: Rc<dyn Fn(&Variant)>,
}

impl ValueSource for FnSource {
    fn info(&self) -> &KeyInfo {
        &self.info
    }

    fn value(&self) -> Memo<Variant> {
        self.value.clone()
    }

    fn is_set(&self) -> Memo<bool> {
        Prop::new(false).read_only()
    }

    fn writable(&self) -> Memo<bool> {
        self.writable.clone()
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        (self.write)(&value);
        Ok(())
    }

    fn reset(&self) -> Result<(), StoreError> {
        Ok(())
    }
}

/// A number with its decimals and unit (`12 px`, `45 %`, `0.25`, `1.5×`); trailing zeros are kept to the decimals.
pub fn format_number(value: f64, params: &NumberParams) -> String {
    if let Unit::SuffixOrAtMin(_, label) = params.unit
        && value <= params.min
    {
        return label.to_owned();
    }
    let (value, decimals) = match params.unit {
        Unit::Fraction => (value * 100.0, params.decimals.saturating_sub(2)),
        _ => (value, params.decimals),
    };
    let mut number = format!("{value:.*}", usize::from(decimals));
    // `-0` reads as `0`.
    if number.starts_with('-') && number[1..].chars().all(|c| c == '0' || c == '.') {
        number.remove(0);
    }
    let suffix = match params.unit {
        Unit::None => String::new(),
        Unit::Px => " px".to_owned(),
        Unit::Ms => " ms".to_owned(),
        Unit::Seconds => " s".to_owned(),
        Unit::Minutes => " min".to_owned(),
        Unit::Fraction | Unit::Percent => " %".to_owned(),
        Unit::Degrees => "°".to_owned(),
        Unit::Kelvin => " K".to_owned(),
        Unit::Hertz => " Hz".to_owned(),
        Unit::Factor => "×".to_owned(),
        Unit::Inches => "″".to_owned(),
        Unit::Suffix(suffix) | Unit::SuffixOrAtMin(suffix, _) => format!(" {suffix}"),
    };
    format!("{number}{suffix}")
}

/// The slider step of a span: `10^floor(log10(span / 100))` (span 1 → 0.01, 10 → 0.1, 100 → 1).
pub fn nice_step(span: f64) -> f64 {
    if !(span.is_finite() && span > 0.0) {
        return 1.0;
    }
    let exponent = (span / 100.0).log10().floor() as i32;
    // Exact decimal steps: 10^-2 as 0.01, not 0.010000000000000002.
    if exponent < 0 {
        1.0 / 10f64.powi(-exponent)
    } else {
        10f64.powi(exponent)
    }
}

/// The decimals that show a step exactly (0.01 → 2, 0.5 → 1, 1 → 0), at most 6.
pub fn decimals_for(step: f64) -> u8 {
    for decimals in 0..=6u8 {
        let scaled = step * 10f64.powi(i32::from(decimals));
        if (scaled - scaled.round()).abs() < 1e-9 * scaled.abs().max(1.0) {
            return decimals;
        }
    }
    6
}

/// A number of the key's type: integers rounded and clamped to the type's bounds, `d` as is; `None` for other types.
pub fn number_variant(info: &KeyInfo, value: f64) -> Option<Variant> {
    number_of_type(info.value_type.as_str(), value)
}

/// A number of a GVariant type (see [`number_variant`]).
pub fn number_of_type(value_type: &str, value: f64) -> Option<Variant> {
    if value_type == "d" {
        return Some(Variant::Double(value));
    }
    let (min, max) = integer_bounds(value_type);
    if min == 0 && max == 0 {
        return None;
    }
    let rounded = (value.round() as i128).clamp(min, max);
    Some(match value_type {
        "y" => Variant::Byte(rounded as u8),
        "n" => Variant::Int16(rounded as i16),
        "q" => Variant::Uint16(rounded as u16),
        "i" => Variant::Int32(rounded as i32),
        "h" => Variant::Handle(rounded as i32),
        "u" => Variant::Uint32(rounded as u32),
        "x" => Variant::Int64(rounded as i64),
        "t" => Variant::Uint64(rounded as u64),
        _ => return None,
    })
}

/// A number value (any integer type or `d`) as `f64`.
pub fn number_of(value: &Variant) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| crate::data::schema::integer_of(value).map(|v| v as f64))
}

/// A number snapped to its control's step from the minimum and clamped to the bounds.
pub fn snap(value: f64, params: &NumberParams) -> f64 {
    let clamped = value.clamp(params.min, params.max);
    let bounded = params.step > 0.0 && params.min > f64::MIN && params.max < f64::MAX;
    if bounded && params.integer && params.step.fract() == 0.0 {
        // Whole steps of an integer key, counted in exact integer arithmetic: an unranged `x` key's minimum (-2^63)
        // is far beyond f64's integer precision, so `clamped - min` would lose the value itself.
        let (min, step) = (params.min as i128, params.step as i128);
        let offset = clamped.round() as i128 - min;
        let steps = (offset + step / 2).div_euclid(step);
        return ((min + steps * step) as f64).clamp(params.min, params.max);
    }
    if bounded {
        let steps = ((clamped - params.min) / params.step).round();
        let snapped = params.min + steps * params.step;
        let factor = 10f64.powi(i32::from(params.decimals));
        ((snapped * factor).round() / factor).clamp(params.min, params.max)
    } else {
        let factor = 10f64.powi(i32::from(params.decimals));
        (clamped * factor).round() / factor
    }
}

/// A text the user typed into a number field: the number with or without its unit; `None` when it is none.
pub fn parse_number(text: &str, params: &NumberParams) -> Option<f64> {
    let trimmed = text.trim();
    // The minimum's label typed back is the minimum.
    if let Unit::SuffixOrAtMin(_, label) = params.unit
        && trimmed.eq_ignore_ascii_case(label)
    {
        return Some(params.min);
    }
    let end = trimmed
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .map_or(trimmed.len(), |(at, _)| at);
    let number: f64 = trimmed[..end].trim().parse().ok()?;
    if !number.is_finite() {
        return None;
    }
    Some(match params.unit {
        Unit::Fraction => number / 100.0,
        _ => number,
    })
}

/// A text's DMS size and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    /// 28, `onSurface` (page titles).
    Headline,
    /// 16, `onSurface` (card titles, dialog headings).
    Title,
    /// 14, `onSurface` (row titles).
    Body,
    /// 12, `onSurfaceVariant` (hints).
    Hint,
    /// 14 medium drawn at 400, `primary` (section labels, buttons).
    Label,
}

/// A button's DMS style (`DButton`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    /// `primary` filled.
    Filled,
    /// `secondaryContainer` filled.
    Tonal,
    /// Text only.
    Text,
    /// Outlined.
    Outlined,
    /// `error`, for destructive actions (Forget, Remove).
    Danger,
}

/// A list row of a page's own list (Wi-Fi networks, devices, printers), drawn as DMS's grouped rows.
#[derive(Clone)]
pub struct ListRowSpec {
    /// A leading icon (Material Symbols name), followed.
    pub icon: Option<Memo<String>>,
    /// The title, followed.
    pub title: Memo<String>,
    /// The hint, followed (`""`: none).
    pub hint: Memo<String>,
    /// Items at the row's end (buttons, toggles, badges).
    pub trailing: Vec<Item>,
    /// A tap on the row (outside the trailing items); `None`: not clickable.
    pub on_click: Option<Rc<dyn Fn()>>,
    /// Drawn selected (`secondaryContainer`).
    pub selected: Memo<bool>,
    /// Enabled.
    pub enabled: Memo<bool>,
}

/// DMS's widgets for page builders' own rows (docs/SETTINGS.md section 6.1): the same look as the core's controls.
pub struct Kit {
    page: Rc<PageContext>,
}

impl Kit {
    /// The kit of a page.
    pub fn new(page: &Rc<PageContext>) -> Kit {
        Kit { page: page.clone() }
    }

    /// The page's context.
    pub fn page(&self) -> &Rc<PageContext> {
        &self.page
    }

    /// The pieces the kit's widgets are built from.
    pub(crate) fn parts(&self) -> parts::Parts {
        parts::Parts::new(self.page.theme.clone(), self.page.style.clone())
    }

    /// A control context for a page's own value.
    fn context(
        &self,
        label: &str,
        info: KeyInfo,
        value: Memo<Variant>,
        enabled: Memo<bool>,
        write: Rc<dyn Fn(&Variant)>,
    ) -> ControlContext {
        ControlContext {
            value: BoundValue::new(Rc::new(FnSource {
                info,
                value,
                writable: enabled.clone(),
                write,
            })),
            label: label.to_owned(),
            enabled,
            page: self.page.clone(),
        }
    }

    /// A text (`StyledText`) at a role's size and colour, followed; `wrap`: wraps at its width.
    pub fn text(&self, text: Memo<String>, role: TextRole, wrap: bool) -> Item {
        let parts = self.parts();
        let (scale, color) = match role {
            TextRole::Headline => (style::HEADLINE_MEDIUM, roles::ON_SURFACE),
            TextRole::Title => (style::TITLE_MEDIUM, roles::ON_SURFACE),
            TextRole::Body => (style::BODY_MEDIUM, roles::ON_SURFACE),
            TextRole::Hint => (style::BODY_SMALL, roles::ON_SURFACE_VARIANT),
            TextRole::Label => (style::LABEL_LARGE, roles::PRIMARY),
        };
        let label = parts.text(scale, color, "");
        label.text.bind(move || text.get());
        if wrap {
            label.wrap_mode.set(Wrap::Word);
            label.horizontal_alignment.set(HAlign::Left);
        } else {
            label.elide.set(Elide::End);
        }
        label.item.clone()
    }

    /// An icon (`DIcon`) of `size` dp in a colour role, followed.
    pub fn icon(&self, name: Memo<String>, size: f32, role: &'static str) -> Item {
        let parts = self.parts();
        let icon = parts.style.icon(&name.get_untracked(), size);
        icon.source
            .bind(move || hypertk::IconSource::Symbol(name.get()));
        parts.bind_color(&icon.color, role, None);
        icon.item.clone()
    }

    /// A button (`DButton`) with an optional leading icon.
    pub fn button(
        &self,
        label: Memo<String>,
        icon: Option<&'static str>,
        style: ButtonStyle,
        enabled: Memo<bool>,
        on_click: Rc<dyn Fn()>,
    ) -> Item {
        let parts = self.parts();
        let button = parts.button(
            &label.get_untracked(),
            parts::ButtonKind::of(style),
            Some(enabled.clone()),
        );
        {
            let text = label.clone();
            button.label.text.bind(move || text.get());
            let accessible = button.item.accessible();
            let text = label.clone();
            accessible.name.bind(move || text.get());
        }
        if let Some(icon) = icon {
            let glyph = parts.style.icon(icon, style::ICON_SIZE_SMALL + 2.0);
            button.item.add_child(&glyph);
            glyph
                .anchors()
                .vertical_center(Some(button.item.vertical_center()));
            let role = match style {
                ButtonStyle::Filled => roles::ON_PRIMARY,
                ButtonStyle::Tonal => roles::ON_SECONDARY_CONTAINER,
                ButtonStyle::Danger => roles::ERROR,
                _ => roles::PRIMARY,
            };
            parts.bind_color(&glyph.color, role, Some(enabled.clone()));
            let pad = parts.px(
                if matches!(style, ButtonStyle::Text | ButtonStyle::Danger) {
                    12.0
                } else {
                    16.0
                },
            );
            {
                let pad = pad.clone();
                glyph.x.bind(move || pad.get());
            }
            // The label moves right of the icon; the button grows by the icon and a gap.
            let (natural, glyph_width, gap) = (
                button.label.implicit_width.clone(),
                glyph.width.clone(),
                parts.px(style::SPACING_S),
            );
            button.label.anchors().clear();
            {
                let (pad, glyph_width, gap) = (pad.clone(), glyph_width.clone(), gap.clone());
                button
                    .label
                    .x
                    .bind(move || pad.get() + glyph_width.get() + gap.get());
            }
            {
                let height = button.item.height.clone();
                button.label.height.bind(move || height.get());
            }
            {
                let natural = natural.clone();
                button.label.width.bind(move || natural.get());
            }
            let side = parts.px(
                if matches!(style, ButtonStyle::Text | ButtonStyle::Danger) {
                    12.0
                } else {
                    24.0
                },
            );
            button.item.implicit_width.bind(move || {
                pad.get() + glyph_width.get() + gap.get() + natural.get() + side.get()
            });
        }
        button
            .interaction
            .clicked
            .connect(move |()| on_click())
            .detach();
        button.item.clone()
    }

    /// An icon button (`DActionButton`) with its accessible name.
    pub fn icon_button(
        &self,
        icon: Memo<String>,
        accessible_name: &str,
        enabled: Memo<bool>,
        on_click: Rc<dyn Fn()>,
    ) -> Item {
        let parts = self.parts();
        let (item, glyph, interaction) = parts.icon_button(
            &icon.get_untracked(),
            accessible_name,
            roles::ON_SURFACE_VARIANT,
            Some(enabled),
        );
        glyph
            .source
            .bind(move || hypertk::IconSource::Symbol(icon.get()));
        interaction.clicked.connect(move |()| on_click()).detach();
        item
    }

    /// A toggle (`DToggle`).
    pub fn toggle(&self, on: Memo<bool>, enabled: Memo<bool>, on_toggle: Rc<dyn Fn(bool)>) -> Item {
        let parts = self.parts();
        let item = parts.switch(on.clone(), enabled.clone());
        let interaction = parts::clickable(&item, Some(enabled));
        {
            let on = on.clone();
            interaction
                .clicked
                .connect(move |()| on_toggle(!on.get_untracked()))
                .detach();
        }
        let accessible = item.accessible();
        accessible.role.set(Role::Switch);
        accessible
            .states
            .bind(move || parts::checked_states(on.get()));
        item
    }

    /// A slider (`DSlider`) with its value label; `on_change` while dragging (at most every 100 ms) and on release.
    pub fn slider(
        &self,
        value: Memo<f64>,
        params: NumberParams,
        enabled: Memo<bool>,
        on_change: Rc<dyn Fn(f64)>,
    ) -> Item {
        self.number_slider(
            "",
            value,
            params,
            slider::Scale::Linear,
            slider::Commit::Live,
            enabled,
            on_change,
        )
    }

    /// A slider (`DSlider`) with its value label that writes when a drag ends and at each key press, never while
    /// dragging: for a value whose every write makes the compositor reload (an output's monitor rule).
    pub fn slider_on_release(
        &self,
        value: Memo<f64>,
        params: NumberParams,
        enabled: Memo<bool>,
        on_commit: Rc<dyn Fn(f64)>,
    ) -> Item {
        self.number_slider(
            "",
            value,
            params,
            slider::Scale::Linear,
            slider::Commit::OnRelease,
            enabled,
            on_commit,
        )
    }

    /// A logarithmic slider with a number field ([`ControlKind::LogSlider`]) that writes when a drag ends, at each key
    /// press and when a number is typed, never while dragging (an output's monitor rule); `name`: the accessible name
    /// of the slider and of its field.
    pub fn log_slider(
        &self,
        name: &str,
        value: Memo<f64>,
        params: NumberParams,
        special: Option<SpecialValue>,
        enabled: Memo<bool>,
        on_commit: Rc<dyn Fn(f64)>,
    ) -> Item {
        let scale = slider::Scale::Log(log_scale::LogScale::new(params.clone(), special));
        self.number_slider(
            name,
            value,
            params,
            scale,
            slider::Commit::OnRelease,
            enabled,
            on_commit,
        )
    }

    /// A slider of a page's own number on its scale, writing as `commit` says.
    #[allow(
        clippy::too_many_arguments,
        reason = "the kit's sliders differ in these parts only; a struct would only rename them"
    )]
    fn number_slider(
        &self,
        label: &str,
        value: Memo<f64>,
        params: NumberParams,
        scale: slider::Scale,
        commit: slider::Commit,
        enabled: Memo<bool>,
        on_change: Rc<dyn Fn(f64)>,
    ) -> Item {
        let info = {
            let low = scale.first(&params).min(params.min);
            let mut info = synthetic_info("slider", "d", Variant::Double(low));
            info.range = Some((Variant::Double(low), Variant::Double(params.max)));
            info.kind = KeyKind::Double {
                min: low,
                max: params.max,
                ranged: true,
            };
            info
        };
        let shown = Memo::new(move || Variant::Double(value.get()));
        let context = self.context(
            label,
            info,
            shown,
            enabled,
            Rc::new(move |written: &Variant| {
                if let Some(number) = number_of(written) {
                    on_change(number);
                }
            }),
        );
        let control = SliderControl::build(&context, params, scale, commit);
        let item = control.item().clone();
        keep_with(&item, control);
        item
    }

    /// A text field (`DTextField`); `secret`: echo off. `on_commit` on Return or focus loss when the text changed.
    pub fn text_field(
        &self,
        text: Memo<String>,
        placeholder: &str,
        secret: bool,
        enabled: Memo<bool>,
        on_commit: Rc<dyn Fn(String)>,
    ) -> Item {
        let shown = Memo::new(move || Variant::String(text.get()));
        let context = self.context(
            placeholder,
            synthetic_info("text", "s", Variant::String(String::new())),
            shown,
            enabled,
            Rc::new(move |written: &Variant| {
                if let Some(text) = written.as_str() {
                    on_commit(text.to_owned());
                }
            }),
        );
        let control: Rc<dyn Control> = if secret {
            PasswordControl::new(&context, placeholder)
        } else {
            TextControl::new(&context, placeholder)
        };
        let item = control.item().clone();
        keep_with(&item, control);
        item
    }

    /// A dropdown (`DDropdown`) of labels; `on_pick` with the picked index.
    pub fn dropdown(
        &self,
        labels: Memo<Vec<String>>,
        current: Memo<Option<usize>>,
        enabled: Memo<bool>,
        on_pick: Rc<dyn Fn(usize)>,
    ) -> Item {
        let parts = self.parts();
        let root = Rectangle::new();
        parts.bind_color(&root.color, Surface::Control.role(), None);
        parts.bind_shape(&root, style::FIELD_RADIUS);
        parts.bind_px(&root.implicit_height, style::FIELD_HEIGHT);
        parts.bind_px(&root.implicit_width, 200.0);
        let text = {
            let (labels, current) = (labels.clone(), current.clone());
            Memo::new(move || {
                current
                    .get()
                    .and_then(|index| labels.get().get(index).cloned())
                    .unwrap_or_default()
            })
        };
        let label = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE, "");
        root.add_child(&label);
        {
            let text = text.clone();
            label.text.bind(move || text.get());
        }
        label.elide.set(Elide::End);
        label.vertical_alignment.set(VAlign::Center);
        {
            let pad = parts.px(style::SPACING_M);
            label.x.bind(move || pad.get());
        }
        {
            let (width, room) = (
                root.width.clone(),
                parts.px(style::SPACING_M * 2.0 + style::ICON_SIZE + style::SPACING_XS),
            );
            label
                .width
                .bind(move || (width.get() - room.get()).max(0.0));
        }
        {
            let height = root.height.clone();
            label.height.bind(move || height.get());
        }
        let arrow = parts.style.icon("arrow_drop_down", style::ICON_SIZE);
        root.add_child(&arrow);
        arrow
            .anchors()
            .vertical_center(Some(root.vertical_center()));
        {
            let (width, own, pad) = (
                root.width.clone(),
                arrow.width.clone(),
                parts.px(style::SPACING_S),
            );
            arrow.x.bind(move || width.get() - own.get() - pad.get());
        }
        parts.bind_color(
            &arrow.color,
            roles::ON_SURFACE_VARIANT,
            Some(enabled.clone()),
        );
        parts.bind_color(&label.color, roles::ON_SURFACE, Some(enabled.clone()));
        let interaction = parts::clickable(&root, Some(enabled));
        parts.state_layer(&root, roles::ON_SURFACE, &interaction);
        {
            let (overlay, anchor) = (self.page.overlay.clone(), root.item.downgrade());
            interaction
                .clicked
                .connect(move |()| {
                    let Some(anchor) = anchor.upgrade() else {
                        return;
                    };
                    let on_pick = on_pick.clone();
                    overlay.menu(
                        &anchor,
                        labels.get_untracked(),
                        current.get_untracked(),
                        Box::new(move |index| on_pick(index)),
                    );
                })
                .detach();
        }
        let accessible = root.accessible();
        accessible.role.set(Role::Button);
        accessible.value.bind(move || Some(text.get()));
        root.item.clone()
    }

    /// A list row (DMS's grouped row).
    pub fn list_row(&self, spec: ListRowSpec) -> Item {
        let parts = self.parts();
        let root = Rectangle::new();
        {
            let (selected, color) = (
                spec.selected.clone(),
                self.page.theme.surface(Surface::Selected),
            );
            root.color.bind(move || {
                if selected.get() {
                    color.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        {
            let enabled = spec.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let pad = parts.px(style::ROW_PADDING_H);
        let mut left = parts.px(style::ROW_PADDING_H);
        if let Some(icon) = &spec.icon {
            let glyph = self.icon(icon.clone(), style::ICON_SIZE, roles::ON_SURFACE_VARIANT);
            root.add_child(&glyph);
            glyph
                .anchors()
                .vertical_center(Some(root.vertical_center()));
            {
                let pad = pad.clone();
                glyph.x.bind(move || pad.get());
            }
            let (pad, width, gap) = (
                pad.clone(),
                glyph.width.clone(),
                parts.px(style::ROW_CONTENT_SPACING),
            );
            left = Memo::new(move || pad.get() + width.get() + gap.get());
        }
        // The trailing items, right to left.
        let mut right: Memo<f32> = pad.clone();
        for item in spec.trailing.iter().rev() {
            root.add_child(item);
            item.anchors().vertical_center(Some(root.vertical_center()));
            {
                let (width, own, right) = (root.width.clone(), item.width.clone(), right.clone());
                item.x.bind(move || width.get() - right.get() - own.get());
            }
            let (own, right_now, gap) = (
                item.width.clone(),
                right.clone(),
                parts.px(style::SPACING_S),
            );
            right = Memo::new(move || right_now.get() + own.get() + gap.get());
        }
        let title = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE, "");
        {
            let text = spec.title.clone();
            title.text.bind(move || text.get());
        }
        title.elide.set(Elide::End);
        let hint = parts.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, "");
        {
            let text = spec.hint.clone();
            hint.text.bind(move || text.get());
        }
        hint.elide.set(Elide::End);
        {
            let text = spec.hint.clone();
            hint.visible.bind(move || !text.get().is_empty());
        }
        for text in [&title, &hint] {
            root.add_child(text);
            let left_now = left.clone();
            text.x.bind(move || left_now.get());
            let (width, left, right) = (root.width.clone(), left.clone(), right.clone());
            text.width
                .bind(move || (width.get() - left.get() - right.get()).max(0.0));
        }
        {
            let (height, title_height, hint_height, has_hint) = (
                root.height.clone(),
                title.height.clone(),
                hint.height.clone(),
                spec.hint.clone(),
            );
            title.y.bind(move || {
                let block = title_height.get()
                    + if has_hint.get().is_empty() {
                        0.0
                    } else {
                        hint_height.get()
                    };
                ((height.get() - block) / 2.0).round()
            });
        }
        {
            let (y, title_height) = (title.y.clone(), title.height.clone());
            hint.y.bind(move || y.get() + title_height.get());
        }
        {
            let (has_hint, one, two) = (
                spec.hint.clone(),
                parts.px(style::ROW_MIN_HEIGHT),
                parts.px(style::ROW_MIN_HEIGHT_TWO_LINE),
            );
            root.implicit_height.bind(move || {
                if has_hint.get().is_empty() {
                    one.get()
                } else {
                    two.get()
                }
            });
        }
        if let Some(on_click) = spec.on_click.clone() {
            let interaction = parts::clickable(&root, Some(spec.enabled.clone()));
            parts.state_layer_rect(&root, roles::ON_SURFACE, &interaction);
            interaction.clicked.connect(move |()| on_click()).detach();
        }
        let accessible = root.accessible();
        accessible.role.set(if spec.on_click.is_some() {
            Role::Button
        } else {
            Role::ListItem
        });
        {
            let title = spec.title.clone();
            accessible.name.bind(move || title.get());
        }
        {
            let hint = spec.hint.clone();
            accessible.description.bind(move || hint.get());
        }
        root.item.clone()
    }

    /// A group of rows (DMS `SettingsGroup`: 2 dp gaps, outer radius 16, inner 4), its rows followed.
    pub fn group(&self, rows: Memo<Vec<Item>>) -> Item {
        group_of(&self.page, rows)
    }

    /// DMS's empty state: an icon and a sentence, centred.
    pub fn empty_state(&self, icon: &'static str, text: Memo<String>) -> Item {
        empty_state_of(&self.page, icon, text)
    }

    /// DMS's spinner (`DSpinner`).
    pub fn spinner(&self) -> Item {
        let parts = self.parts();
        let icon = parts.style.icon("progress_activity", style::ICON_SIZE);
        parts.bind_color(&icon.color, roles::PRIMARY, None);
        let animation = PropertyAnimation::new(&icon.rotation, Anim::duration_ms(1000));
        animation.set_from(Some(0.0));
        animation.set_to(360.0);
        animation.set_loops(hypertk::Loops::Infinite);
        if self.page.style.animations.get_untracked() {
            animation.start();
        }
        let item = icon.item.clone();
        let accessible = item.accessible();
        accessible.role.set(Role::ProgressIndicator);
        accessible.name.set("Loading".to_owned());
        item.scope().on_drop(move || animation.stop());
        item
    }
}

/// Keeps a kit's control as long as its item (the item is what page builders keep): the item's scope holds it and
/// drops it when the item is destroyed (the window destroys its pages when it closes).
fn keep_with<T: ?Sized + 'static>(item: &Item, control: Rc<T>) {
    item.scope().on_drop(move || drop(control));
}

/// A group of rows (DMS `SettingsGroup`): each row in a slot of the `chipSurface` colour, 2 dp apart, the group's
/// ends rounded at 16 dp and the inner corners at 4; the rows' widths follow the group's, the group's height the rows'.
pub(crate) fn group_of(page: &Rc<PageContext>, rows: Memo<Vec<Item>>) -> Item {
    group_with_edges(page, rows, true, true)
}

/// [`group_of`] with its top and bottom edges rounded or not (a toggle card's content continues its header).
pub(crate) fn group_with_edges(
    page: &Rc<PageContext>,
    rows: Memo<Vec<Item>>,
    round_top: bool,
    round_bottom: bool,
) -> Item {
    let parts = parts::Parts::new(page.theme.clone(), page.style.clone());
    let root = Item::new();
    let slots: Rc<RefCell<Vec<Item>>> = Rc::default();
    let weak = root.downgrade();
    let color = page.theme.surface(Surface::Row);
    root.scope().effect(move || {
        let rows = rows.get();
        let Some(root) = weak.upgrade() else {
            return;
        };
        hypertk::untracked(|| {
            for slot in slots.borrow_mut().drain(..) {
                for child in slot.children() {
                    child.set_parent(None);
                }
                slot.destroy();
            }
            let count = rows.len();
            let mut previous: Option<Item> = None;
            let gap = parts.px(style::GROUP_GAP);
            for (index, row) in rows.iter().enumerate() {
                let slot = ClippingRectangle::new();
                root.add_child(&slot);
                {
                    let color = color.clone();
                    slot.color.bind(move || color.get());
                }
                let (outer, inner) = (
                    parts.group_outer(&slot.width, &slot.height),
                    parts.group_inner(&slot.width, &slot.height),
                );
                let (first, last) = (index == 0 && round_top, index + 1 == count && round_bottom);
                for (corner, round) in [
                    (&slot.top_left_radius, first),
                    (&slot.top_right_radius, first),
                    (&slot.bottom_left_radius, last),
                    (&slot.bottom_right_radius, last),
                ] {
                    let (outer, inner) = (outer.clone(), inner.clone());
                    corner.bind(move || if round { outer.get() } else { inner.get() });
                }
                {
                    let width = root.width.clone();
                    slot.width.bind(move || width.get());
                }
                slot.add_child(row);
                {
                    let width = slot.width.clone();
                    row.width.bind(move || width.get());
                }
                row.x.set(0.0);
                row.y.set(0.0);
                {
                    let (height, visible) = (row.implicit_height.clone(), row.visible.clone());
                    slot.height
                        .bind(move || if visible.get() { height.get() } else { 0.0 });
                }
                {
                    let visible = row.visible.clone();
                    slot.visible.bind(move || visible.get());
                }
                {
                    let height = slot.height.clone();
                    row.height.bind(move || height.get());
                }
                match &previous {
                    Some(above) => {
                        let (y, height, visible, gap) = (
                            above.y.clone(),
                            above.height.clone(),
                            above.visible.clone(),
                            gap.clone(),
                        );
                        slot.y.bind(move || {
                            y.get() + height.get() + if visible.get() { gap.get() } else { 0.0 }
                        });
                    }
                    None => slot.y.set(0.0),
                }
                previous = Some(slot.item.clone());
                slots.borrow_mut().push(slot.item.clone());
            }
            match &previous {
                Some(last) => {
                    let (y, height) = (last.y.clone(), last.height.clone());
                    root.implicit_height.bind(move || y.get() + height.get());
                }
                None => root.implicit_height.set(0.0),
            }
        });
    });
    root
}

/// DMS's empty state: an icon (48 dp, `onSurfaceVariant`) over a centred sentence.
pub(crate) fn empty_state_of(
    page: &Rc<PageContext>,
    icon: &'static str,
    text: Memo<String>,
) -> Item {
    let parts = parts::Parts::new(page.theme.clone(), page.style.clone());
    let root = Item::new();
    let glyph = parts.style.icon(icon, 48.0);
    root.add_child(&glyph);
    glyph.set_debug_name(&format!("empty-state-icon:{icon}"));
    parts.bind_color(&glyph.color, roles::ON_SURFACE_VARIANT, None);
    glyph
        .anchors()
        .horizontal_center(Some(root.horizontal_center()));
    {
        let pad = parts.px(style::SPACING_XL);
        glyph.y.bind(move || pad.get());
    }
    let label = parts.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "");
    root.add_child(&label);
    {
        let text = text.clone();
        label.text.bind(move || text.get());
    }
    label.wrap_mode.set(Wrap::Word);
    label.horizontal_alignment.set(HAlign::Center);
    {
        let width = root.width.clone();
        label.width.bind(move || width.get());
    }
    {
        let (y, height, gap) = (
            glyph.y.clone(),
            glyph.height.clone(),
            parts.px(style::SPACING_M),
        );
        label.y.bind(move || y.get() + height.get() + gap.get());
    }
    {
        let (y, height, pad) = (
            label.y.clone(),
            label.height.clone(),
            parts.px(style::SPACING_XL),
        );
        root.implicit_height
            .bind(move || (y.get() + height.get() + pad.get()).max(0.0));
    }
    let accessible = root.accessible();
    accessible.role.set(Role::Label);
    accessible.name.bind(move || text.get());
    root
}

#[cfg(test)]
mod rounding_tests;
#[cfg(test)]
mod tests;
