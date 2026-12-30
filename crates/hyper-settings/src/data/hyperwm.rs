// hyper-shell, no QML counterpart: HyperWM's embedded catalogue (the settings specification's section 6.5): every
// option of HyperWM's option table (`hyperwm_config::values::all_config_values`, read through its concrete value
// types) and every list (`hyperwm_config::schema::lists::LIST_KEYS`) as keys of the schema model, with option-name ids
// (`general.border_size`, `lists.monitors`), and the conversions between the values `j/configsources` reports, the
// GVariants the controls edit and the Lua literals the settings app writes into `hyperwm.lua`. HyperWM's Lua
// catalogue (`hyperwm_config::luaconf::catalogue`) adds what the value types do not carry: the description lines
// (encoding, allowed values, refresh, origin), and the ranges and choices of its Lua types where a value type has
// none.
//
// Owner: settings-core.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::OnceLock;

use hypertk::dconf::{Variant, VariantType};
use hypertk::luaconf::catalogue::{KeyDesc, ValueType};
use hypertk::luaconf::value::{KeyPath, Value};
use hypertk::luaedit::{KeyRules, LeafOracle, Literal};
use hyperwm_config::schema::lists::{LIST_KEYS, ListKey, list_key};
use hyperwm_config::values::all_config_values;
use hyperwm_config::values::types::bool_value::BoolValue;
use hyperwm_config::values::types::color_value::ColorValue;
use hyperwm_config::values::types::css_gap_value::CssGapValue;
use hyperwm_config::values::types::float_value::FloatValue;
use hyperwm_config::values::types::font_weight_value::FontWeightValue;
use hyperwm_config::values::types::gradient_value::GradientValue;
use hyperwm_config::values::types::i_value::{IValue, ValidatorInfo};
use hyperwm_config::values::types::int_value::IntValue;
use hyperwm_config::values::types::string_value::StringValue;
use hyperwm_config::values::types::vec2_value::Vec2Value;

use crate::data::schema::{ColorEncoding, FieldInfo, KeyInfo, KeyKind, KeyRef};

/// The family (and root schema id) of HyperWM's keys.
pub const HYPERWM_FAMILY: &str = "org.hyperde.hyperwm";
/// The schema id HyperWM's lists are grouped under.
pub const LISTS_SCHEMA: &str = "org.hyperde.hyperwm.lists";
/// The prefix of a list's id (`lists.monitors`).
pub const LIST_PREFIX: &str = "lists.";
/// HyperWM's config function in `hyperwm.lua`.
pub const CONFIG_CALLEE: &str = "hyperwm.config";

/// The key rules of `hyperwm.lua` (contract C.2): `:` separates like `.`, and dotted string keys are paths.
pub fn key_rules() -> KeyRules {
    KeyRules {
        separators: vec![':'],
        dotted_string_keys: true,
    }
}

/// What an option holds.
#[derive(Clone, Debug, PartialEq)]
pub enum OptionKind {
    /// A boolean.
    Bool,
    /// An integer with its range (and the names an option map gives some values).
    Int {
        min: Option<i64>,
        max: Option<i64>,
        names: Vec<(String, i64)>,
    },
    /// An option map that names every value of its range: stored as the name.
    Enum { values: Vec<(String, i64)> },
    /// A decimal with its range.
    Float { min: Option<f64>, max: Option<f64> },
    /// A string, with its choices when it has fixed ones.
    Str { choices: Vec<String> },
    /// A colour (0xAARRGGBB).
    Color,
    /// A gradient: colours and an angle in degrees.
    Gradient,
    /// Two numbers, with their range.
    Vec2 {
        min: Option<(f64, f64)>,
        max: Option<(f64, f64)>,
    },
    /// CSS gaps (top, right, bottom, left) with the range of a side.
    Gaps { min: Option<i64>, max: Option<i64> },
    /// A font weight (100 to 1000).
    FontWeight,
}

impl OptionKind {
    /// The name the details give the type.
    pub fn type_name(&self) -> &'static str {
        match self {
            OptionKind::Bool => "bool",
            OptionKind::Int { .. } => "int",
            OptionKind::Enum { .. } => "enum",
            OptionKind::Float { .. } => "float",
            OptionKind::Str { .. } => "string",
            OptionKind::Color => "color",
            OptionKind::Gradient => "gradient",
            OptionKind::Vec2 { .. } => "vec2",
            OptionKind::Gaps { .. } => "css-gap",
            OptionKind::FontWeight => "font-weight",
        }
    }

    /// The GVariant type the controls edit it with.
    pub fn value_type(&self) -> &'static str {
        match self {
            OptionKind::Bool => "b",
            OptionKind::Int { .. } | OptionKind::Color | OptionKind::FontWeight => "x",
            OptionKind::Enum { .. } | OptionKind::Str { .. } => "s",
            OptionKind::Float { .. } => "d",
            OptionKind::Gradient => "(axd)",
            OptionKind::Vec2 { .. } => "(dd)",
            OptionKind::Gaps { .. } => "(xxxx)",
        }
    }
}

/// One option of HyperWM's option table.
#[derive(Clone, Debug, PartialEq)]
pub struct HyperwmOption {
    /// The id: the option name with `.` for `:` (`general.col.active_border`), as `j/configsources` names it.
    pub id: String,
    /// The name `hyperctl getoption` takes (`general:col.active_border`).
    pub classic: String,
    /// HyperWM's one-line description.
    pub summary: String,
    /// What it holds.
    pub kind: OptionKind,
    /// The default.
    pub default: Variant,
    /// HyperWM's deprecation notice.
    pub deprecated: Option<String>,
}

/// One of HyperWM's lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HyperwmList {
    /// The layout (fields and their types).
    pub key: &'static ListKey,
}

impl HyperwmList {
    /// The Lua name (`window_rules`), as `j/configsources` names the list.
    pub fn lua_name(&self) -> String {
        self.key.key.replace('-', "_")
    }

    /// The id (`lists.window_rules`).
    pub fn id(&self) -> String {
        format!("{LIST_PREFIX}{}", self.lua_name())
    }

    /// The function that adds an entry in `hyperwm.lua` (`hyperwm.window_rule`).
    pub fn function(&self) -> String {
        let name = self.lua_name();
        let singular = match name.as_str() {
            "env" | "exec" => name.clone(),
            other => other.strip_suffix('s').unwrap_or(other).to_owned(),
        };
        format!("hyperwm.{singular}")
    }

    /// A field's GVariant type (`None` for an open field).
    pub fn field_type(&self, name: &str) -> Option<&'static str> {
        self.key.field(name).map(|field| field.gvariant_type)
    }
}

/// Every option, in the option table's order (built once).
pub fn options() -> &'static [HyperwmOption] {
    static OPTIONS: OnceLock<Vec<HyperwmOption>> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        all_config_values()
            .iter()
            .filter_map(|value| option_of(&**value))
            .collect()
    })
}

/// An option by id (`general.border_size`) or classic name (`general:border_size`).
pub fn option(id: &str) -> Option<&'static HyperwmOption> {
    let id = id.replace(':', ".");
    options().iter().find(|option| option.id == id)
}

/// A list by id (`lists.monitors`) or Lua name (`monitors`, `window_rules`).
pub fn list(id: &str) -> Option<HyperwmList> {
    let name = id.strip_prefix(LIST_PREFIX).unwrap_or(id);
    list_key(&name.replace('_', "-")).map(|key| HyperwmList { key })
}

/// Every list, in HyperWM's order.
pub fn lists() -> Vec<HyperwmList> {
    LIST_KEYS.iter().map(|key| HyperwmList { key }).collect()
}

/// Whether a `KeyRef` id is one of HyperWM's (an option or a list).
pub fn is_hyperwm_id(id: &str) -> bool {
    !id.starts_with('/')
        && (option(id).is_some() || list(id).is_some_and(|_| id.starts_with(LIST_PREFIX)))
}

/// The option of one value of the option table.
fn option_of(value: &dyn IValue) -> Option<HyperwmOption> {
    let any: &dyn Any = value;
    let classic = value.name().to_owned();
    let (kind, default) = if let Some(x) = any.downcast_ref::<BoolValue>() {
        (OptionKind::Bool, Variant::Boolean(x.default_val()))
    } else if let Some(x) = any.downcast_ref::<IntValue>() {
        let names = x.map.clone().unwrap_or_default();
        if map_is_enum(&names, x.min, x.max, x.default_val()) {
            let nick = names
                .iter()
                .find(|(_, v)| *v == x.default_val())
                .map(|(name, _)| name.clone())
                .unwrap_or_default();
            (OptionKind::Enum { values: names }, Variant::String(nick))
        } else {
            (
                OptionKind::Int {
                    min: x.min,
                    max: x.max,
                    names,
                },
                Variant::Int64(x.default_val()),
            )
        }
    } else if let Some(x) = any.downcast_ref::<FloatValue>() {
        (
            OptionKind::Float {
                min: x.min.map(f32_to_f64),
                max: x.max.map(f32_to_f64),
            },
            Variant::Double(f32_to_f64(x.default_val())),
        )
    } else if let Some(x) = any.downcast_ref::<StringValue>() {
        let default = x.default_val();
        let mut choices = Vec::new();
        if let Some(validator) = x.validator()
            && let ValidatorInfo::StrChoice(list) = validator.info()
            && list
                .iter()
                .all(|entry| !entry.is_empty() && !entry.ends_with('*'))
        {
            if !list.contains(&default) {
                choices.push(default.clone());
            }
            choices.extend(list.iter().cloned());
        }
        (OptionKind::Str { choices }, Variant::String(default))
    } else if let Some(x) = any.downcast_ref::<ColorValue>() {
        (OptionKind::Color, Variant::Int64(x.default_val()))
    } else if let Some(x) = any.downcast_ref::<GradientValue>() {
        let data = x.default_val();
        let colors: Vec<i64> = data
            .colors
            .iter()
            .map(|color| i64::from(color.get_as_hex()))
            .collect();
        let degrees = f32_to_f64(data.angle) * 180.0 / std::f64::consts::PI;
        (OptionKind::Gradient, gradient_variant(&colors, degrees))
    } else if let Some(x) = any.downcast_ref::<Vec2Value>() {
        let (mut min, mut max) = (None, None);
        if let Some(validator) = x.validator()
            && let ValidatorInfo::Vec2Range {
                min_x,
                min_y,
                max_x,
                max_y,
            } = *validator.info()
        {
            min = Some((f32_to_f64(min_x), f32_to_f64(min_y)));
            max = Some((f32_to_f64(max_x), f32_to_f64(max_y)));
        }
        let v = x.default_val();
        (
            OptionKind::Vec2 { min, max },
            Variant::Tuple(vec![
                Variant::Double(f32_to_f64(v.x)),
                Variant::Double(f32_to_f64(v.y)),
            ]),
        )
    } else if let Some(x) = any.downcast_ref::<CssGapValue>() {
        let v = x.default_val();
        (
            OptionKind::Gaps {
                min: x.min,
                max: x.max,
            },
            gaps_variant([v.top, v.right, v.bottom, v.left]),
        )
    } else if let Some(x) = any.downcast_ref::<FontWeightValue>() {
        (
            OptionKind::FontWeight,
            Variant::Int64(x.default_val().value),
        )
    } else {
        log::warn!("settings: HyperWM's option {classic} has a type the settings do not know");
        return None;
    };
    Some(HyperwmOption {
        id: classic.replace(':', "."),
        classic,
        summary: value.description().to_owned(),
        kind,
        default,
        deprecated: value.deprecation_notice().map(str::to_owned),
    })
}

/// The shortest decimal of a 32-bit float, as a 64-bit one (`0.1f32` is `0.1`).
fn f32_to_f64(value: f32) -> f64 {
    format!("{value:?}").parse().unwrap_or(f64::from(value))
}

/// Whether an option map names every value of `[min, max]` once, the default among them, with distinct names of at
/// least two characters (HyperWM's rule for enumerations).
fn map_is_enum(map: &[(String, i64)], min: Option<i64>, max: Option<i64>, default: i64) -> bool {
    let (Some(min), Some(max)) = (min, max) else {
        return false;
    };
    if map.is_empty() || min > max {
        return false;
    }
    let mut values: Vec<i64> = map.iter().map(|(_, v)| *v).collect();
    values.sort_unstable();
    values.dedup();
    let mut names: Vec<&str> = map.iter().map(|(k, _)| k.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    values.len() == map.len()
        && names.len() == map.len()
        && map.iter().all(|(k, _)| k.len() >= 2)
        && i128::from(max) - i128::from(min) + 1 == values.len() as i128
        && values.first() == Some(&min)
        && values.last() == Some(&max)
        && values.contains(&default)
}

/// A gradient as `(axd)`.
pub fn gradient_variant(colors: &[i64], degrees: f64) -> Variant {
    Variant::Tuple(vec![
        Variant::Array(
            VariantType::new("x").expect("x is a type"),
            colors.iter().map(|c| Variant::Int64(*c)).collect(),
        ),
        Variant::Double(degrees),
    ])
}

/// Gaps as `(xxxx)`.
pub fn gaps_variant(sides: [i64; 4]) -> Variant {
    Variant::Tuple(sides.iter().map(|side| Variant::Int64(*side)).collect())
}

/// The schema id of an option (`decoration:blur:passes` is `org.hyperde.hyperwm.decoration.blur`).
pub fn schema_of(option: &HyperwmOption) -> String {
    let mut segments: Vec<&str> = option.classic.split(':').collect();
    segments.pop();
    let mut schema = HYPERWM_FAMILY.to_owned();
    for segment in segments {
        schema.push('.');
        schema.push_str(&segment_name(segment));
    }
    schema
}

/// A name segment as the old schema named it: lowercase, `_` and `.` as `-`, no repeated or trailing `-`.
fn segment_name(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for c in segment.chars() {
        let c = match c {
            '_' | '.' => '-',
            c => c.to_ascii_lowercase(),
        };
        if c == '-' && (out.is_empty() || out.ends_with('-')) {
            continue;
        }
        out.push(c);
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// An option's entry in HyperWM's Lua catalogue (its description lines and Lua type).
pub fn catalogue_desc(option: &HyperwmOption) -> Option<KeyDesc> {
    hyperwm_config::luaconf::catalogue()
        .get(&KeyPath::parse_dotted(&option.id))
        .cloned()
}

/// The range of an integer or decimal Lua type, when it is narrower than the number type's own.
fn catalogue_range(ty: &ValueType) -> Option<(Variant, Variant)> {
    match ty {
        ValueType::Int { min, max } if *min > i64::MIN || *max < i64::MAX => {
            Some((Variant::Int64(*min), Variant::Int64(*max)))
        }
        ValueType::Double { min, max } if *min > f64::MIN || *max < f64::MAX => {
            Some((Variant::Double(*min), Variant::Double(*max)))
        }
        _ => None,
    }
}

/// The model's key of an option.
pub fn option_info(option: &HyperwmOption, order: usize) -> KeyInfo {
    let mut info = value_info(option, order);
    let Some(desc) = catalogue_desc(option) else {
        return info;
    };
    if !desc.summary.is_empty() {
        info.summary = desc.summary.clone();
    }
    if !desc.description.is_empty() {
        info.description = format!("Option: {}\n{}", option.classic, desc.description);
        if let Some(notice) = &option.deprecated
            && !desc.description.contains(notice.as_str())
        {
            info.description
                .push_str(&format!("\nDeprecated: {notice}"));
        }
    }
    if info.range.is_none()
        && let Some(range) = catalogue_range(&desc.ty)
    {
        match (&info.kind, &range) {
            (KeyKind::Integer { .. }, (Variant::Int64(min), Variant::Int64(max))) => {
                info.kind = KeyKind::Integer {
                    min: i128::from(*min),
                    max: i128::from(*max),
                    ranged: true,
                };
                info.range = Some(range);
            }
            (KeyKind::Double { .. }, (Variant::Double(min), Variant::Double(max))) => {
                info.kind = KeyKind::Double {
                    min: *min,
                    max: *max,
                    ranged: true,
                };
                info.range = Some(range);
            }
            _ => {}
        }
    }
    if info.choices.is_empty()
        && info.kind == KeyKind::String
        && let ValueType::Enum(choices) = &desc.ty
    {
        info.choices = choices.clone();
        info.kind = KeyKind::Enum {
            nicks: choices.clone(),
        };
    }
    info
}

/// The model's key of an option from its value type alone.
fn value_info(option: &HyperwmOption, order: usize) -> KeyInfo {
    let value_type = VariantType::new(option.kind.value_type()).expect("a GVariant type");
    let mut description = vec![
        format!("Option: {}", option.classic),
        format!("Type: {}", option.kind.type_name()),
    ];
    let (range, choices, kind) = match &option.kind {
        OptionKind::Bool => (None, Vec::new(), KeyKind::Bool),
        OptionKind::Int { min, max, names } => {
            if !names.is_empty() {
                let names: Vec<String> = names.iter().map(|(k, v)| format!("{k} = {v}")).collect();
                description.push(format!("Names: {}", names.join(", ")));
            }
            let range = (min.is_some() || max.is_some()).then(|| {
                (
                    Variant::Int64(min.unwrap_or(i64::MIN)),
                    Variant::Int64(max.unwrap_or(i64::MAX)),
                )
            });
            let kind = match range {
                Some(_) => KeyKind::Integer {
                    min: i128::from(min.unwrap_or(i64::MIN)),
                    max: i128::from(max.unwrap_or(i64::MAX)),
                    ranged: true,
                },
                None => KeyKind::Integer {
                    min: i128::from(i64::MIN),
                    max: i128::from(i64::MAX),
                    ranged: false,
                },
            };
            (range, Vec::new(), kind)
        }
        OptionKind::Enum { values } => {
            let nicks: Vec<String> = values.iter().map(|(name, _)| name.clone()).collect();
            (None, nicks.clone(), KeyKind::Enum { nicks })
        }
        OptionKind::Float { min, max } => {
            let range = (min.is_some() || max.is_some()).then(|| {
                (
                    Variant::Double(min.unwrap_or(f64::MIN)),
                    Variant::Double(max.unwrap_or(f64::MAX)),
                )
            });
            let kind = KeyKind::Double {
                min: min.unwrap_or(f64::MIN),
                max: max.unwrap_or(f64::MAX),
                ranged: range.is_some(),
            };
            (range, Vec::new(), kind)
        }
        OptionKind::Str { choices } => {
            let kind = if choices.is_empty() {
                KeyKind::String
            } else {
                KeyKind::Enum {
                    nicks: choices.clone(),
                }
            };
            (None, choices.clone(), kind)
        }
        OptionKind::Color => (None, Vec::new(), KeyKind::Color(ColorEncoding::Argb)),
        OptionKind::Gradient => (None, Vec::new(), KeyKind::Gradient),
        OptionKind::Vec2 { min, max } => {
            if let (Some(min), Some(max)) = (min, max) {
                description.push(format!(
                    "Vector range: [{}, {}] to [{}, {}]",
                    min.0, min.1, max.0, max.1
                ));
            }
            (
                None,
                Vec::new(),
                KeyKind::Vec2 {
                    min: *min,
                    max: *max,
                },
            )
        }
        OptionKind::Gaps { min, max } => {
            if min.is_some() || max.is_some() {
                description.push(format!(
                    "Side range: {} to {}",
                    min.map_or("-".to_owned(), |v| v.to_string()),
                    max.map_or("-".to_owned(), |v| v.to_string())
                ));
            }
            (None, Vec::new(), KeyKind::Gaps)
        }
        OptionKind::FontWeight => (
            Some((Variant::Int64(100), Variant::Int64(1000))),
            Vec::new(),
            KeyKind::Integer {
                min: 100,
                max: 1000,
                ranged: true,
            },
        ),
    };
    if let Some(notice) = &option.deprecated {
        description.push(format!("Deprecated: {notice}"));
    }
    let name = option
        .classic
        .rsplit(':')
        .next()
        .unwrap_or(&option.classic)
        .to_owned();
    KeyInfo {
        key: KeyRef::owned(option.id.clone()),
        schema_id: schema_of(option),
        name,
        value_type,
        default: option.default.clone(),
        summary: option.summary.clone(),
        description: description.join("\n"),
        range,
        choices,
        kind,
        order,
    }
}

/// The model's key of a list: `aa{sv}`, one dictionary per entry with HyperWM's field names.
pub fn list_info(list: HyperwmList, order: usize) -> KeyInfo {
    let fields: Vec<FieldInfo> = list
        .key
        .fields
        .iter()
        .filter_map(|field| {
            let value_type = VariantType::new(field.gvariant_type).ok()?;
            let default = match field.default {
                Some(text) => Some(Variant::parse(text, Some(&value_type)).ok()?),
                None => None,
            };
            Some(FieldInfo {
                name: field.name.to_owned(),
                value_type,
                default,
                description: field.description.to_owned(),
            })
        })
        .collect();
    let mut description = vec![
        format!("HyperWM list: {}", list.lua_name()),
        format!("Entries: {}", list.key.semantics),
    ];
    for field in list.key.fields {
        let default = match field.default {
            Some(text) => format!("default {text}"),
            None => "required".to_owned(),
        };
        description.push(format!(
            "Field {} ({}, {default}): {}",
            field.name, field.gvariant_type, field.description
        ));
    }
    let entry_type = VariantType::new("a{sv}").expect("a{sv} is a type");
    KeyInfo {
        key: KeyRef::owned(list.id()),
        schema_id: LISTS_SCHEMA.to_owned(),
        name: list.lua_name(),
        value_type: VariantType::new("aa{sv}").expect("aa{sv} is a type"),
        default: Variant::Array(entry_type, Vec::new()),
        summary: list.key.summary.to_owned(),
        description: description.join("\n"),
        range: None,
        choices: Vec::new(),
        kind: KeyKind::DictList { fields },
        order,
    }
}

/// Every key of HyperWM as (schema id, key): the options in the option table's order, then the lists.
pub fn key_infos() -> Vec<(String, KeyInfo)> {
    let mut keys: Vec<(String, KeyInfo)> = options()
        .iter()
        .enumerate()
        .map(|(order, option)| (schema_of(option), option_info(option, order)))
        .collect();
    let base = keys.len();
    for (index, list) in lists().into_iter().enumerate() {
        keys.push((LISTS_SCHEMA.to_owned(), list_info(list, base + index)));
    }
    keys
}

/// HyperWM's leaves for the editor: a path is a value when it names an option.
pub struct Leaves;

impl LeafOracle for Leaves {
    fn is_leaf(&self, path: &[String]) -> bool {
        let joined = path.join(".");
        if options().iter().any(|option| option.id == joined) {
            return true;
        }
        let prefix = format!("{joined}.");
        !options()
            .iter()
            .any(|option| option.id.starts_with(&prefix))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------------------------------------------

/// A classic boolean.
fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// A classic integer (decimal, `0x` hexadecimal, or a decimal without a fraction).
fn parse_int(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok();
    }
    text.parse::<i64>().ok().or_else(|| {
        text.parse::<f64>()
            .ok()
            .filter(|f| f.fract() == 0.0 && f.abs() < 9.2e18)
            .map(|f| f as i64)
    })
}

/// A colour in the classic forms (`rgba(RRGGBBAA)`, `rgb(RRGGBB)`, `rgba(r, g, b, a)`, `rgb(r, g, b)`,
/// `0xAARRGGBB`, a decimal) as 0xAARRGGBB.
fn parse_color(text: &str) -> Option<i64> {
    let text = text.trim();
    let inner = |prefix: &str| {
        text.strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(')'))
            .map(str::trim)
    };
    let byte = |part: &str| part.trim().parse::<u8>().ok().map(i64::from);
    if let Some(body) = inner("rgba(") {
        if body.contains(',') {
            let parts: Vec<&str> = body.split(',').collect();
            let [r, g, b, a] = parts.as_slice() else {
                return None;
            };
            let a = (a.trim().parse::<f64>().ok()?.clamp(0.0, 1.0) * 255.0).round() as i64;
            return Some((a << 24) | (byte(r)? << 16) | (byte(g)? << 8) | byte(b)?);
        }
        if body.len() != 8 {
            return None;
        }
        let x = u32::from_str_radix(body, 16).ok()?;
        return Some(i64::from(((x & 0xff) << 24) | (x >> 8)));
    }
    if let Some(body) = inner("rgb(") {
        if body.contains(',') {
            let parts: Vec<&str> = body.split(',').collect();
            let [r, g, b] = parts.as_slice() else {
                return None;
            };
            return Some((0xff << 24) | (byte(r)? << 16) | (byte(g)? << 8) | byte(b)?);
        }
        if body.len() != 6 {
            return None;
        }
        return Some(i64::from(0xff00_0000 | u32::from_str_radix(body, 16).ok()?));
    }
    parse_int(text)
}

/// Numbers separated by spaces or commas.
fn numbers(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .collect()
}

/// The text of a scalar value (as HyperWM's Lua host turns scalars into option text).
fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::Bool(b) => Some(b.to_string()),
        Value::Int(i) => Some(i.to_string()),
        Value::Float(f) => Some(f.to_string()),
        Value::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// A gradient from its classic text (`rgba(..) rgba(..) 45deg`).
fn gradient_of_text(text: &str) -> Option<Variant> {
    let mut colors = Vec::new();
    let mut angle = 0.0;
    for token in text.split_whitespace() {
        if let Some(degrees) = token.strip_suffix("deg") {
            angle = degrees.parse().ok()?;
        } else {
            colors.push(parse_color(token)?);
        }
    }
    (!colors.is_empty()).then(|| gradient_variant(&colors, angle))
}

/// Gaps from 1 to 4 numbers (CSS's shorthand).
fn gaps_of(numbers: &[i64]) -> Option<Variant> {
    let sides = match *numbers {
        [a] => [a, a, a, a],
        [v, h] => [v, h, v, h],
        [t, h, b] => [t, h, b, h],
        [t, r, b, l] => [t, r, b, l],
        _ => return None,
    };
    Some(gaps_variant(sides))
}

/// The value of an option as `j/configsources` reports it (the Lua value as written) as a GVariant of the option's
/// type; `None` when it does not fit.
pub fn option_variant(option: &HyperwmOption, value: &Value) -> Option<Variant> {
    match &option.kind {
        OptionKind::Bool => match value {
            Value::Bool(b) => Some(Variant::Boolean(*b)),
            Value::Int(i) => Some(Variant::Boolean(*i != 0)),
            Value::Str(s) => parse_bool(s).map(Variant::Boolean),
            _ => None,
        },
        OptionKind::Int { names, .. } => match value {
            Value::Int(i) => Some(Variant::Int64(*i)),
            Value::Float(f) if f.fract() == 0.0 => Some(Variant::Int64(*f as i64)),
            Value::Str(s) => parse_int(s)
                .or_else(|| {
                    names
                        .iter()
                        .find(|(name, _)| name == s.trim())
                        .map(|(_, v)| *v)
                })
                .map(Variant::Int64),
            _ => None,
        },
        OptionKind::FontWeight => match value {
            Value::Int(i) => Some(Variant::Int64(*i)),
            Value::Str(s) => parse_int(s).map(Variant::Int64),
            _ => None,
        },
        OptionKind::Enum { values } => {
            let by_number = |n: i64| {
                values
                    .iter()
                    .find(|(_, v)| *v == n)
                    .map(|(name, _)| Variant::String(name.clone()))
            };
            match value {
                Value::Int(i) => by_number(*i),
                Value::Str(s) => match parse_int(s) {
                    Some(n) => by_number(n),
                    None => values
                        .iter()
                        .find(|(name, _)| name == s.trim())
                        .map(|(name, _)| Variant::String(name.clone())),
                },
                _ => None,
            }
        }
        OptionKind::Float { .. } => match value {
            Value::Int(i) => Some(Variant::Double(*i as f64)),
            Value::Float(f) => Some(Variant::Double(*f)),
            Value::Str(s) => s.trim().parse().ok().map(Variant::Double),
            _ => None,
        },
        OptionKind::Str { .. } => scalar_text(value).map(Variant::String),
        OptionKind::Color => match value {
            Value::Int(i) => Some(Variant::Int64(*i)),
            Value::Str(s) => parse_color(s).map(Variant::Int64),
            _ => None,
        },
        OptionKind::Gradient => match value {
            Value::Str(s) => gradient_of_text(s),
            Value::Int(i) => Some(gradient_variant(&[*i], 0.0)),
            Value::List(items) => {
                let text: Vec<String> = items.iter().filter_map(scalar_text).collect();
                gradient_of_text(&text.join(" "))
            }
            Value::Map(fields) => {
                let Some(Value::List(colors)) = fields.get("colors") else {
                    return None;
                };
                let mut text: Vec<String> = colors.iter().filter_map(scalar_text).collect();
                if let Some(angle) = fields.get("angle").and_then(scalar_text) {
                    text.push(format!("{angle}deg"));
                }
                gradient_of_text(&text.join(" "))
            }
            _ => None,
        },
        OptionKind::Vec2 { .. } => {
            let pair = |x: &Value, y: &Value| -> Option<Variant> {
                let number = |v: &Value| match v {
                    Value::Int(i) => Some(*i as f64),
                    Value::Float(f) => Some(*f),
                    Value::Str(s) => s.trim().parse().ok(),
                    _ => None,
                };
                Some(Variant::Tuple(vec![
                    Variant::Double(number(x)?),
                    Variant::Double(number(y)?),
                ]))
            };
            match value {
                Value::Str(s) => {
                    let parts = numbers(s);
                    let [x, y] = parts.as_slice() else {
                        return None;
                    };
                    Some(Variant::Tuple(vec![
                        Variant::Double(x.parse().ok()?),
                        Variant::Double(y.parse().ok()?),
                    ]))
                }
                Value::List(items) if items.len() == 2 => pair(&items[0], &items[1]),
                Value::Map(fields) => pair(fields.get("x")?, fields.get("y")?),
                _ => None,
            }
        }
        OptionKind::Gaps { .. } => match value {
            Value::Int(i) => gaps_of(&[*i]),
            Value::Str(s) => {
                let parsed: Option<Vec<i64>> = numbers(s).into_iter().map(parse_int).collect();
                gaps_of(&parsed?)
            }
            Value::List(items) => {
                let parsed: Option<Vec<i64>> = items
                    .iter()
                    .map(|item| scalar_text(item).and_then(|text| parse_int(&text)))
                    .collect();
                gaps_of(&parsed?)
            }
            Value::Map(fields) => {
                let side = |name: &str| {
                    fields
                        .get(name)
                        .and_then(scalar_text)
                        .and_then(|t| parse_int(&t))
                };
                Some(gaps_variant([
                    side("top")?,
                    side("right")?,
                    side("bottom")?,
                    side("left")?,
                ]))
            }
            _ => None,
        },
    }
}

/// The Lua literal the settings app writes for an option's value: booleans, numbers and strings as they are; colours
/// as `"0xAARRGGBB"`; gradients, vectors and gaps in their classic text (`"0xff33ccff 0xff00ff99 45deg"`,
/// `"1.5 2"`, `"5 10 5 10"`), which HyperWM's option parser reads.
pub fn option_literal(option: &HyperwmOption, value: &Variant) -> Option<Literal> {
    let int = |v: &Variant| crate::data::schema::integer_of(v).and_then(|i| i64::try_from(i).ok());
    let float = |v: &Variant| v.as_f64();
    match (&option.kind, value) {
        (OptionKind::Bool, Variant::Boolean(b)) => Some(Literal::Bool(*b)),
        (OptionKind::Int { .. } | OptionKind::FontWeight, v) => int(v).map(Literal::Int),
        (OptionKind::Enum { .. } | OptionKind::Str { .. }, Variant::String(s)) => {
            Some(Literal::Str(s.clone()))
        }
        (OptionKind::Float { .. }, v) => float(v).map(Literal::Float),
        (OptionKind::Color, v) => int(v).map(color_literal),
        (OptionKind::Gradient, Variant::Tuple(parts)) => {
            let [Variant::Array(_, colors), angle] = parts.as_slice() else {
                return None;
            };
            let mut text: Vec<String> = colors
                .iter()
                .filter_map(int)
                .map(|c| format!("0x{:08x}", c as u32))
                .collect();
            let angle = angle.as_f64()?;
            if angle != 0.0 {
                text.push(format!("{}deg", trim_float(angle)));
            }
            Some(Literal::Str(text.join(" ")))
        }
        (OptionKind::Vec2 { .. }, Variant::Tuple(parts)) => {
            let [x, y] = parts.as_slice() else {
                return None;
            };
            Some(Literal::Str(format!(
                "{} {}",
                trim_float(x.as_f64()?),
                trim_float(y.as_f64()?)
            )))
        }
        (OptionKind::Gaps { .. }, Variant::Tuple(parts)) => {
            let sides: Option<Vec<String>> = parts
                .iter()
                .map(|p| int(p).map(|v| v.to_string()))
                .collect();
            Some(Literal::Str(sides?.join(" ")))
        }
        _ => None,
    }
}

/// A colour literal: `"0xAARRGGBB"`, or the number for a negative value (`-1`: unset where an option allows it).
fn color_literal(value: i64) -> Literal {
    if (0..=i64::from(u32::MAX)).contains(&value) {
        Literal::Str(format!("0x{value:08x}"))
    } else {
        Literal::Int(value)
    }
}

/// A number without a needless fraction (`2`, `1.5`).
fn trim_float(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// A list entry as `j/configsources` reports it (its fields as written) as an `a{sv}` dictionary with HyperWM's field
/// types (open fields keep their natural type).
pub fn entry_variant(list: HyperwmList, fields: &BTreeMap<String, Value>) -> Variant {
    let entries: Vec<Variant> = fields
        .iter()
        .filter_map(|(name, value)| {
            let field = field_variant(list.field_type(name), value)?;
            Some(Variant::DictEntry(
                Box::new(Variant::String(name.clone())),
                Box::new(Variant::Variant(Box::new(field))),
            ))
        })
        .collect();
    Variant::Array(VariantType::new("{sv}").expect("{sv} is a type"), entries)
}

/// One field's value as a GVariant of `ty` (`None`: its natural type).
pub(crate) fn field_variant(ty: Option<&str>, value: &Value) -> Option<Variant> {
    let natural = |value: &Value| -> Option<Variant> {
        match value {
            Value::Bool(b) => Some(Variant::Boolean(*b)),
            Value::Int(i) => Some(Variant::Int64(*i)),
            Value::Float(f) => Some(Variant::Double(*f)),
            Value::Str(s) => Some(Variant::String(s.clone())),
            Value::List(items) => {
                let strings: Option<Vec<String>> = items.iter().map(scalar_text).collect();
                Some(Variant::Array(
                    VariantType::new("s").expect("s is a type"),
                    strings?.into_iter().map(Variant::String).collect(),
                ))
            }
            Value::Map(fields) => {
                let entries: Option<Vec<Variant>> = fields
                    .iter()
                    .map(|(k, v)| {
                        Some(Variant::DictEntry(
                            Box::new(Variant::String(k.clone())),
                            Box::new(Variant::Variant(Box::new(field_variant(None, v)?))),
                        ))
                    })
                    .collect();
                Some(Variant::Array(
                    VariantType::new("{sv}").expect("{sv} is a type"),
                    entries?,
                ))
            }
            Value::Nil | Value::Function(_) => None,
        }
    };
    let Some(ty) = ty else {
        return natural(value);
    };
    match (ty, value) {
        ("b", Value::Bool(b)) => Some(Variant::Boolean(*b)),
        ("b", Value::Int(i)) => Some(Variant::Boolean(*i != 0)),
        ("b", Value::Str(s)) => parse_bool(s).map(Variant::Boolean),
        ("s", value) => scalar_text(value).map(Variant::String),
        ("d", Value::Int(i)) => Some(Variant::Double(*i as f64)),
        ("d", Value::Float(f)) => Some(Variant::Double(*f)),
        ("d", Value::Str(s)) => s.trim().parse().ok().map(Variant::Double),
        ("x" | "i" | "u" | "t" | "n" | "q" | "y", value) => {
            let number = match value {
                Value::Int(i) => Some(*i),
                Value::Float(f) if f.fract() == 0.0 => Some(*f as i64),
                Value::Str(s) => parse_color(s),
                Value::Bool(b) => Some(i64::from(*b)),
                _ => None,
            }?;
            let ty = VariantType::new(ty).ok()?;
            hypertk::settings::coerce_variant(&Variant::Int64(number), &ty)
        }
        _ => {
            let natural = natural(value)?;
            let ty = VariantType::new(ty).ok()?;
            if natural.variant_type() == ty {
                Some(natural)
            } else {
                hypertk::settings::coerce_variant(&natural, &ty).or(Some(natural))
            }
        }
    }
}

/// The fields of an `a{sv}` entry (boxes opened), in their order.
pub fn entry_fields(entry: &Variant) -> Vec<(String, Variant)> {
    let Variant::Array(_, items) = entry else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Variant::DictEntry(key, value) => {
                let value = match value.as_ref() {
                    Variant::Variant(inner) => inner.as_ref().clone(),
                    other => other.clone(),
                };
                Some((key.as_str()?.to_owned(), value))
            }
            _ => None,
        })
        .collect()
}

/// One field's GVariant as a Lua literal.
pub fn field_literal(value: &Variant) -> Option<Literal> {
    Some(match value {
        Variant::Boolean(b) => Literal::Bool(*b),
        Variant::Double(d) => Literal::Float(*d),
        Variant::String(s) | Variant::ObjectPath(s) | Variant::Signature(s) => {
            Literal::Str(s.clone())
        }
        Variant::Variant(inner) => return field_literal(inner),
        Variant::Array(_, items)
            if items.iter().all(|i| matches!(i, Variant::DictEntry(..))) && !items.is_empty() =>
        {
            let fields: Option<Vec<(String, Literal)>> = entry_fields(value)
                .iter()
                .map(|(name, value)| Some((name.clone(), field_literal(value)?)))
                .collect();
            Literal::Table(fields?)
        }
        Variant::Array(_, items) => {
            let items: Option<Vec<Literal>> = items.iter().map(field_literal).collect();
            Literal::Array(items?)
        }
        Variant::Tuple(items) => {
            let items: Option<Vec<Literal>> = items.iter().map(field_literal).collect();
            Literal::Array(items?)
        }
        other => Literal::Int(
            crate::data::schema::integer_of(other).and_then(|i| i64::try_from(i).ok())?,
        ),
    })
}

/// An `a{sv}` entry as the table literal of a list function's argument (fields in their order).
pub fn entry_literal(entry: &Variant) -> Option<Literal> {
    let fields: Option<Vec<(String, Literal)>> = entry_fields(entry)
        .iter()
        .map(|(name, value)| Some((name.clone(), field_literal(value)?)))
        .collect();
    Some(Literal::Table(fields?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_carry_option_name_ids_and_the_old_schema_ids() {
        let border = option("general.border_size").expect("general:border_size");
        assert_eq!(border.classic, "general:border_size");
        assert_eq!(border.default, Variant::Int64(1));
        let info = option_info(border, 0);
        assert_eq!(info.key.path(), "general.border_size");
        assert_eq!(info.schema_id, "org.hyperde.hyperwm.general");
        assert_eq!(info.value_type.as_str(), "x");
        assert_eq!(info.range, Some((Variant::Int64(0), Variant::Int64(20))));
        let active = option("general:col.active_border").expect("the active border");
        assert_eq!(active.id, "general.col.active_border");
        assert_eq!(active.kind, OptionKind::Gradient);
        let passes = option("decoration.blur.passes").expect("blur passes");
        assert_eq!(schema_of(passes), "org.hyperde.hyperwm.decoration.blur");
        assert!(options().len() > 400, "{}", options().len());
    }

    /// HyperWM's Lua catalogue gives every option its summary and description lines; the rows keep the option line
    /// first (the compositor helper reads it) and the value types' ranges and choices.
    #[test]
    fn option_rows_take_their_texts_from_hyperwms_lua_catalogue() {
        let catalogue = hyperwm_config::luaconf::catalogue();
        let mut described = 0;
        for option in options() {
            let desc = catalogue_desc(option)
                .unwrap_or_else(|| panic!("{} is in HyperWM's Lua catalogue", option.id));
            let info = option_info(option, 0);
            assert!(
                info.description
                    .starts_with(&format!("Option: {}\n", option.classic)),
                "{}",
                option.id
            );
            assert!(
                info.description.contains(&desc.description),
                "{}",
                option.id
            );
            if !desc.summary.is_empty() {
                assert_eq!(info.summary, desc.summary, "{}", option.id);
            }
            described += 1;
        }
        assert_eq!(described, catalogue.keys().count());
        // A colour's encoding comes only from the Lua catalogue.
        let colour = options()
            .iter()
            .find(|option| option.kind == OptionKind::Color)
            .expect("a colour option");
        let colour = option_info(colour, 0);
        assert!(
            colour
                .description
                .contains("Encoding: 0xAARRGGBB as an integer"),
            "{}",
            colour.description
        );
        let border = option_info(option("general.border_size").expect("the border size"), 0);
        assert_eq!(border.range, Some((Variant::Int64(0), Variant::Int64(20))));
    }

    #[test]
    fn lists_have_lua_names_functions_and_ids() {
        let rules = list("lists.window_rules").expect("window rules");
        assert_eq!(rules.lua_name(), "window_rules");
        assert_eq!(rules.function(), "hyperwm.window_rule");
        assert_eq!(
            list("monitors").expect("monitors").function(),
            "hyperwm.monitor"
        );
        assert_eq!(list("env").expect("env").function(), "hyperwm.env");
        assert_eq!(lists().len(), LIST_KEYS.len());
        assert!(is_hyperwm_id("lists.binds"));
        assert!(is_hyperwm_id("general.gaps_in"));
        assert!(!is_hyperwm_id("/org/hyperde/shell/dark-mode"));
        assert!(!is_hyperwm_id("binds"));
    }

    #[test]
    fn values_convert_both_ways() {
        let gaps = option("general.gaps_in").expect("gaps in");
        let five = option_variant(gaps, &Value::Int(5)).expect("gaps from a number");
        assert_eq!(five, gaps_variant([5, 5, 5, 5]));
        assert_eq!(
            option_variant(gaps, &Value::Str("5 10".into())),
            Some(gaps_variant([5, 10, 5, 10]))
        );
        assert_eq!(
            option_literal(gaps, &gaps_variant([1, 2, 3, 4])),
            Some(Literal::Str("1 2 3 4".into()))
        );
        let border = option("general.col.inactive_border").expect("inactive border");
        let parsed =
            option_variant(border, &Value::Str("rgba(33ccffee)".into())).expect("a colour");
        assert_eq!(parsed, gradient_variant(&[0xee33_ccff], 0.0));
        assert_eq!(
            option_literal(border, &gradient_variant(&[0xee33_ccff, 0xff00_ff99], 45.0)),
            Some(Literal::Str("0xee33ccff 0xff00ff99 45deg".into()))
        );
        let size = option("general.border_size").expect("border size");
        assert_eq!(
            option_variant(size, &Value::Str("3".into())),
            Some(Variant::Int64(3))
        );
        assert_eq!(
            option_literal(size, &Variant::Int64(3)),
            Some(Literal::Int(3))
        );
    }

    #[test]
    fn entries_convert_both_ways() {
        let devices = list("devices").expect("devices");
        let mut fields = BTreeMap::new();
        fields.insert("name".to_owned(), Value::Str("touchpad".into()));
        fields.insert("enabled".to_owned(), Value::Bool(false));
        let entry = entry_variant(devices, &fields);
        assert_eq!(
            entry_fields(&entry),
            vec![
                ("enabled".to_owned(), Variant::Boolean(false)),
                ("name".to_owned(), Variant::String("touchpad".into())),
            ]
        );
        assert_eq!(
            entry_literal(&entry),
            Some(Literal::Table(vec![
                ("enabled".to_owned(), Literal::Bool(false)),
                ("name".to_owned(), Literal::Str("touchpad".into())),
            ]))
        );
    }

    #[test]
    fn leaves_stop_at_options() {
        let path = |p: &str| p.split('.').map(str::to_owned).collect::<Vec<_>>();
        assert!(!Leaves.is_leaf(&path("general")));
        assert!(Leaves.is_leaf(&path("general.gaps_in")));
        assert!(!Leaves.is_leaf(&path("general.col")));
        assert!(Leaves.is_leaf(&path("general.col.active_border")));
    }
}
