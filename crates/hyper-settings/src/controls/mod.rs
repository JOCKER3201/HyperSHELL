// hyper-shell, no QML counterpart: the controls (docs/SETTINGS.md section 9): which control a key gets, the
// parameters of each kind, value formatting, and the widgets (one submodule each).
//
// Owner: settings-core.

mod action;
mod checklist;
mod choice;
mod color;
mod dict_list;
mod gradient;
pub(crate) mod kit;
mod slider;
mod spin_box;
mod string_list;
mod switch;
mod text_field;
mod tuple;
mod variant_text;

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo};

use crate::page::{PageContext, RowSpec};
use crate::schema::{ColorEncoding, FieldInfo, KeyInfo, KeyKind, integer_bounds};
use crate::store::KeyValue;

pub use action::ActionControl;
pub use checklist::ChecklistControl;
pub use choice::ChoiceControl;
pub use color::ColorControl;
pub use dict_list::DictListControl;
pub use gradient::GradientControl;
pub use slider::SliderControl;
pub use spin_box::SpinBoxControl;
pub use string_list::StringListControl;
pub use switch::SwitchControl;
pub use text_field::TextControl;
pub use tuple::TupleControl;
pub use variant_text::VariantTextControl;

/// An integer key with a range at most this wide gets a slider (step 1); wider or unranged: a spin box.
pub const SLIDER_MAX_INT_SPAN: i128 = 100;
/// A double key with a range at most this wide gets a slider; wider or unranged: a spin box.
pub const SLIDER_MAX_DOUBLE_SPAN: f64 = 100.0;
/// The step and decimals of an unranged double key's spin box.
pub const UNRANGED_DOUBLE_STEP: f64 = 0.1;
pub const UNRANGED_DOUBLE_DECIMALS: u8 = 3;

/// The unit a number is shown in (section 9.3).
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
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
}

/// A number control's parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberParams {
    /// Bounds (inclusive).
    pub min: f64,
    pub max: f64,
    /// Step (slider ticks, spin box arrows).
    pub step: f64,
    /// Decimals shown (0 for integers).
    pub decimals: u8,
    /// Whether the key is an integer type (written as the key's type).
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

/// How a choice shows.
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ChoiceStyle {
    /// The current label and a dropdown arrow at the row's end; a tap opens a menu (M3 exposed dropdown).
    #[default]
    Menu,
    /// Connected segmented buttons below the texts (at most 5 options).
    Segmented,
}

/// One number of a tuple control (gaps, vec2).
#[derive(Clone, Debug, PartialEq)]
pub struct TupleField {
    /// Its label (`Top`, `Right`, `Bottom`, `Left`; `X`, `Y`).
    pub label: String,
    /// Its parameters.
    pub params: NumberParams,
}

/// The control of a row (section 9.1).
#[derive(Clone, Debug, PartialEq)]
pub enum ControlKind {
    /// A switch (`b`).
    Switch,
    /// A slider with the value label.
    Slider(NumberParams),
    /// A spin box: a numeric text field with − and + buttons.
    SpinBox(NumberParams),
    /// One of several values.
    Choice {
        options: Vec<ChoiceOption>,
        style: ChoiceStyle,
    },
    /// Any of several flags (a flags key).
    Checklist { options: Vec<ChoiceOption> },
    /// A text field (`s`), written on Return or when it loses focus.
    Text { placeholder: String },
    /// A colour swatch; a tap opens the colour dialog. `allow_unset`: an integer colour whose `-1` means unset.
    Color {
        encoding: ColorEncoding,
        allow_unset: bool,
    },
    /// HyperWM's gradient: colour swatches (add, remove) and the angle.
    Gradient,
    /// Several numbers of a tuple (gaps: four, vec2: two), with a link toggle for gaps (all four equal).
    Tuple {
        fields: Vec<TupleField>,
        linked: bool,
    },
    /// A list of strings (`as`): add, edit, remove, move.
    StringList,
    /// HyperWM's lists (`aa{sv}`): entries with their fields; `summary_field` names the field shown as an entry's
    /// title (else `Entry N`).
    DictList {
        fields: Vec<FieldInfo>,
        summary_field: Option<String>,
    },
    /// Any value as GVariant text, parsed with the key's type.
    VariantText,
    /// A button that resets the key after a confirmation (`confirm`: the dialog's text; `None`: no dialog).
    ResetAction {
        label: String,
        confirm: Option<String>,
    },
}

impl ControlKind {
    /// A slider of an integer or double key.
    pub fn slider(min: f64, max: f64, step: f64, unit: Unit) -> ControlKind {
        ControlKind::Slider(explicit_params(min, max, step, unit))
    }

    /// A spin box of an integer or double key.
    pub fn spin_box(min: f64, max: f64, step: f64, unit: Unit) -> ControlKind {
        ControlKind::SpinBox(explicit_params(min, max, step, unit))
    }

    /// A choice of string values with labels: `(value, label)`.
    pub fn choice(options: &[(&str, &str)], style: ChoiceStyle) -> ControlKind {
        ControlKind::Choice {
            options: options
                .iter()
                .map(|(value, label)| ChoiceOption {
                    value: Variant::String((*value).to_owned()),
                    label: (*label).to_owned(),
                })
                .collect(),
            style,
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

/// The parameters of an explicit number control: the decimals of its step; whole steps and bounds are integers (the
/// widget writes the key's own type either way).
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
    /// At the row's end, vertically centred (switch, choice menu, spin box, colour swatch, reset action).
    Trailing,
    /// Under the row's texts, the row's full width less padding (slider, segmented choice, text, checklist, tuple,
    /// gradient, lists, GVariant text).
    Below,
}

/// What a control is built with.
#[derive(Clone)]
pub struct ControlContext {
    /// The key it edits.
    pub value: KeyValue,
    /// The row's title (dialogs' headings, accessible names).
    pub label: String,
    /// Whether the row is enabled (the key writable and the row's condition true).
    pub enabled: Memo<bool>,
    /// The page's services (store, theme, style, overlay).
    pub page: Rc<PageContext>,
}

impl ControlContext {
    /// The pieces the widgets are built from, on the page's theme and style.
    pub(crate) fn kit(&self) -> kit::Kit {
        kit::Kit::new(self.page.theme.clone(), self.page.style.clone())
    }
}

/// A built control.
pub trait Control {
    /// Its root item (the row parents it).
    fn item(&self) -> &Item;
    /// Where the row puts it.
    fn placement(&self) -> Placement;
    /// The value as text (`On`, `12 px`, the choice's label, `#FF33AA80`, `3 entries`): the row's accessible value
    /// and the layout report's `text`.
    fn value_text(&self) -> Memo<String>;
    /// A tap on the row outside the control: a switch toggles, a menu choice opens its menu, a colour opens its
    /// dialog, a reset action runs; the others do nothing.
    fn activate(&self) {}
    /// Named parts for the layout report's `parts` (section 10.2): a spin box's `decrement` and `increment`, a
    /// slider's `track`, a text field's `field`, a list's `add`; none by default.
    fn parts(&self) -> Vec<(&'static str, Item)> {
        Vec::new()
    }
}

/// The Advanced page's control of a key (section 9.2).
pub fn control_for(key: &KeyInfo) -> ControlKind {
    match &key.kind {
        KeyKind::Bool => ControlKind::Switch,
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
                ControlKind::SpinBox(params)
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
                    ControlKind::SpinBox(params)
                }
            } else {
                ControlKind::SpinBox(NumberParams {
                    min: *min,
                    max: *max,
                    step: UNRANGED_DOUBLE_STEP,
                    decimals: UNRANGED_DOUBLE_DECIMALS,
                    integer: false,
                    unit: Unit::None,
                })
            }
        }
        KeyKind::Enum { nicks } => ControlKind::Choice {
            options: options_of(nicks),
            style: ChoiceStyle::Menu,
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

/// A designed row's control: its explicit kind, else [`control_for`] with the row's unit and labels applied
/// (section 9.2).
pub fn resolve(row: &RowSpec, key: &KeyInfo) -> ControlKind {
    if let crate::page::ControlSpec::Kind(kind) = &row.control {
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
        ControlKind::Slider(params) | ControlKind::SpinBox(params) => {
            params.unit = row.unit;
        }
        ControlKind::Tuple { fields, .. } => {
            for field in fields.iter_mut() {
                field.params.unit = row.unit;
            }
        }
        ControlKind::Choice { options, .. } | ControlKind::Checklist { options } => {
            relabel(options);
        }
        _ => {}
    }
    kind
}

/// Builds a kind's widget.
pub fn build(kind: &ControlKind, context: &ControlContext) -> Rc<dyn Control> {
    match kind {
        ControlKind::Switch => SwitchControl::new(context),
        ControlKind::Slider(params) => SliderControl::new(context, params.clone()),
        ControlKind::SpinBox(params) => SpinBoxControl::new(context, params.clone()),
        ControlKind::Choice { options, style } => {
            ChoiceControl::new(context, options.clone(), *style)
        }
        ControlKind::Checklist { options } => ChecklistControl::new(context, options.clone()),
        ControlKind::Text { placeholder } => TextControl::new(context, placeholder),
        ControlKind::Color {
            encoding,
            allow_unset,
        } => ColorControl::new(context, *encoding, *allow_unset),
        ControlKind::Gradient => GradientControl::new(context),
        ControlKind::Tuple { fields, linked } => {
            TupleControl::new(context, fields.clone(), *linked)
        }
        ControlKind::StringList => StringListControl::new(context),
        ControlKind::DictList {
            fields,
            summary_field,
        } => DictListControl::new(context, fields.clone(), summary_field.clone()),
        ControlKind::VariantText => VariantTextControl::new(context),
        ControlKind::ResetAction { label, confirm } => {
            ActionControl::new(context, label, confirm.as_deref())
        }
    }
}

/// A number with its decimals and unit (`12 px`, `45 %`, `0.25`, `1.5×`); trailing zeros are kept to the decimals.
pub fn format_number(value: f64, params: &NumberParams) -> String {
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
        Unit::Suffix(suffix) => format!(" {suffix}"),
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
pub(crate) fn number_variant(info: &KeyInfo, value: f64) -> Option<Variant> {
    number_of_type(info.value_type.as_str(), value)
}

/// A number of a GVariant type (see [`number_variant`]).
pub(crate) fn number_of_type(value_type: &str, value: f64) -> Option<Variant> {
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
pub(crate) fn number_of(value: &Variant) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| crate::schema::integer_of(value).map(|v| v as f64))
}

/// A number snapped to its control's step from the minimum and clamped to the bounds.
pub(crate) fn snap(value: f64, params: &NumberParams) -> f64 {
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
pub(crate) fn parse_number(text: &str, params: &NumberParams) -> Option<f64> {
    let trimmed = text.trim();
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

#[cfg(test)]
mod tests;
