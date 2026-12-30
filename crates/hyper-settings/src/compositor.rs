// hyper-shell, no QML counterpart: the compositor helper (docs/SETTINGS.md section 8): HyperWM's options and lists are
// settings of `hyperwm.lua`, written through the store (the settings specification's sections 6.2 to 6.5); HyperWM
// reloads by itself when the file changes, and after its `configreloaded` the helper has the store read HyperWM's
// reports again and sends the errors of what was written to the snackbar ("Not applied: <file:line: message>"). Live
// values (`j/getoption`), live effects, monitor rules and device entries in HyperWM's lists.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use hypertk::dconf::{Variant, VariantType};
use hypertk::{App, Memo, Prop, Signal};
use hypertk_svc_hyperwm::{
    Change, ConnectionState, Devices, Hyperwm, Monitor, OptionData, OptionValue,
};

use crate::data::schema::{integer_bounds, integer_of};
use crate::data::{BoundValue, KeyInfo, KeyKind, KeyRef, KeyValue, Store, StoreError, ValueSource};
use crate::services::Services;

/// HyperWM's list of monitor rules (`aa{sv}`, docs/SETTINGS.md section 8.5): `hyperwm.monitor{...}` entries.
pub const MONITORS_KEY: &str = "lists.monitors";

/// HyperWM's per-device input settings (`aa{sv}`, one dictionary per device; section 8.6): the touchpad switch of
/// Input › Mouse and touchpad writes its `enabled` field.
pub const DEVICES_KEY: &str = "lists.devices";

/// HyperWM's marker of an empty string value.
pub const EMPTY_MARKER: &str = "[[EMPTY]]";

/// Why the helper cannot store a compositor setting: it has no store.
pub const NO_STORE: &str = "the settings store is not available";

/// One HyperWM option a GNOME-like page edits (docs/SETTINGS.md section 8.1), as HyperWM's schema describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompositorOption {
    /// The name `hyperctl getoption` takes: `input:touchpad:tap-to-click`.
    pub option: &'static str,
    /// Its id in the model, the option name as `hyperwm.lua` and `j/configsources` name it:
    /// `input.touchpad.tap-to-click`.
    pub key: &'static str,
    /// The key's GVariant type (enum keys: `s`).
    pub value_type: &'static str,
    /// HyperWM's default as GVariant text (`true`, `'us'`, `25`).
    pub default: &'static str,
    /// The range's minimum as GVariant text, when the schema has a range.
    pub min: Option<&'static str>,
    /// The range's maximum.
    pub max: Option<&'static str>,
    /// The enum's nicks or the string's choices (empty: none).
    pub choices: &'static [&'static str],
}

impl CompositorOption {
    /// An option without range or choices.
    pub const fn new(
        option: &'static str,
        key: &'static str,
        value_type: &'static str,
        default: &'static str,
    ) -> CompositorOption {
        CompositorOption {
            option,
            key,
            value_type,
            default,
            min: None,
            max: None,
            choices: &[],
        }
    }

    /// With a range.
    pub const fn range(self, min: &'static str, max: &'static str) -> CompositorOption {
        CompositorOption {
            min: Some(min),
            max: Some(max),
            ..self
        }
    }

    /// With choices.
    pub const fn choices(self, choices: &'static [&'static str]) -> CompositorOption {
        CompositorOption { choices, ..self }
    }

    /// The key in the model.
    pub fn key_ref(&self) -> KeyRef {
        KeyRef::new(self.key)
    }

    /// The built-in key information (type, default, range, choices, kind) of the descriptor; its summary is the
    /// option name, its description `Option: <option>` (the first line of the model's descriptions of HyperWM's
    /// options). The model's key (HyperWM's catalogue) must agree with it (a unit test compares them).
    pub fn key_info(&self) -> KeyInfo {
        let value_type = VariantType::new(self.value_type).unwrap_or_else(|_| {
            panic!(
                "{}: the descriptor's type {} is a GVariant type",
                self.key, self.value_type
            )
        });
        let parse = |text: &str| {
            Variant::parse(text, Some(&value_type)).unwrap_or_else(|error| {
                panic!(
                    "{}: the descriptor's value {text} parses: {}",
                    self.key, error.message
                )
            })
        };
        let default = parse(self.default);
        let range = match (self.min, self.max) {
            (Some(min), Some(max)) => Some((parse(min), parse(max))),
            _ => None,
        };
        let choices: Vec<String> = self.choices.iter().map(|c| (*c).to_owned()).collect();
        let kind = if !choices.is_empty() {
            KeyKind::Enum {
                nicks: choices.clone(),
            }
        } else {
            match self.value_type {
                "b" => KeyKind::Bool,
                "d" => match range
                    .as_ref()
                    .and_then(|(lo, hi)| Some((lo.as_f64()?, hi.as_f64()?)))
                {
                    Some((min, max)) => KeyKind::Double {
                        min,
                        max,
                        ranged: true,
                    },
                    None => KeyKind::Double {
                        min: f64::MIN,
                        max: f64::MAX,
                        ranged: false,
                    },
                },
                "s" => KeyKind::String,
                "as" => KeyKind::StringList,
                t if matches!(t, "y" | "n" | "q" | "i" | "u" | "x" | "t") => {
                    match range
                        .as_ref()
                        .and_then(|(lo, hi)| Some((integer_of(lo)?, integer_of(hi)?)))
                    {
                        Some((min, max)) => KeyKind::Integer {
                            min,
                            max,
                            ranged: true,
                        },
                        None => {
                            let (min, max) = integer_bounds(t);
                            KeyKind::Integer {
                                min,
                                max,
                                ranged: false,
                            }
                        }
                    }
                }
                _ => KeyKind::Other,
            }
        };
        let key = self.key_ref();
        let schema_id = crate::data::hyperwm::option(self.key)
            .map(crate::data::hyperwm::schema_of)
            .unwrap_or_default();
        KeyInfo {
            name: self
                .option
                .rsplit(':')
                .next()
                .unwrap_or(self.option)
                .to_owned(),
            key,
            schema_id,
            value_type,
            default,
            summary: self.option.to_owned(),
            description: format!("Option: {}", self.option),
            range,
            choices,
            kind,
            order: 0,
        }
    }
}

/// An in-process effect of a live effect (on the host's App).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEffect {
    /// `App::set_icon_theme(name)`.
    IconTheme(String),
}

/// A request to the compositor (or the host).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompositorRequest {
    /// A request as written (`setcursor Adwaita 24`).
    Raw(String),
    /// An effect on the host's App.
    Host(HostEffect),
}

/// What a live effect reads: the effective values of keys (user value, else default; `None` when the key is unknown).
pub struct EffectInput<'a> {
    /// The effective value of a key.
    pub get: &'a dyn Fn(&KeyRef) -> Option<Variant>,
}

thread_local! {
    /// The keys with a user value while the helper computes an effect (`EffectInput::is_set`); `None` outside.
    static USER_SET: std::cell::RefCell<Option<HashSet<String>>> = const { std::cell::RefCell::new(None) };
}

impl EffectInput<'_> {
    /// Whether a key has a user value (set while the helper computes the effect; an input made elsewhere, as in
    /// tests, counts every key it answers as set).
    pub fn is_set(&self, key: &KeyRef) -> bool {
        USER_SET.with(|set| match set.borrow().as_ref() {
            Some(set) => set.contains(key.path()),
            None => (self.get)(key).is_some(),
        })
    }
}

/// Runs an effect with the keys it reads that have a user value known to [`EffectInput::is_set`].
fn with_user_set<T>(set: HashSet<String>, f: impl FnOnce() -> T) -> T {
    let previous = USER_SET.with(|cell| cell.replace(Some(set)));
    let result = f();
    USER_SET.with(|cell| *cell.borrow_mut() = previous);
    result
}

/// Requests computed from keys (docs/SETTINGS.md section 8.4), applied at connect, after reloads and whenever one of
/// `keys` changes, when at least one of them is user-set.
#[derive(Clone, Debug)]
pub struct LiveEffect {
    /// A stable name (logs, tests).
    pub id: &'static str,
    /// The keys it reads.
    pub keys: Vec<KeyRef>,
    /// The requests.
    pub apply: fn(&EffectInput<'_>) -> Vec<CompositorRequest>,
}

/// The core's own effects: `cursor` (`org.gnome.desktop.interface cursor-theme`, `cursor-size` → `setcursor THEME
/// SIZE`) and `icon-theme` (`org.gnome.desktop.interface icon-theme` → the App's icon theme).
///
/// HyperWM's `setcursor` (`dispatch_set_cursor` in crates/compositor/src/ipc/s1/commands.rs) takes the last word as
/// the size and joins the words between with single spaces as the theme, so a theme name with spaces goes unquoted
/// (quotes would become part of the name); an empty theme makes `change_theme` (pointer/cursor/cursor_manager.rs)
/// load the session's (`XCURSOR_THEME`, else `default`). When only the size has a user value the theme is left empty, so the session's theme stays.
pub fn builtin_effects() -> Vec<LiveEffect> {
    vec![
        LiveEffect {
            id: "cursor",
            keys: vec![
                KeyRef::new("/org/gnome/desktop/interface/cursor-theme"),
                KeyRef::new("/org/gnome/desktop/interface/cursor-size"),
            ],
            apply: |input| {
                let theme = (input.get)(&KeyRef::new("/org/gnome/desktop/interface/cursor-theme"));
                let size = (input.get)(&KeyRef::new("/org/gnome/desktop/interface/cursor-size"));
                let theme_key = KeyRef::new("/org/gnome/desktop/interface/cursor-theme");
                let theme = theme
                    .as_ref()
                    .and_then(Variant::as_str)
                    .filter(|_| input.is_set(&theme_key))
                    .map(|theme| theme.split_whitespace().collect::<Vec<_>>().join(" "))
                    .unwrap_or_default();
                match size.as_ref().and_then(Variant::as_i64) {
                    Some(size) if size > 0 && !theme.is_empty() => {
                        vec![CompositorRequest::Raw(format!("setcursor {theme} {size}"))]
                    }
                    Some(size) if size > 0 => {
                        vec![CompositorRequest::Raw(format!("setcursor {size}"))]
                    }
                    _ => Vec::new(),
                }
            },
        },
        LiveEffect {
            id: "icon-theme",
            keys: vec![KeyRef::new("/org/gnome/desktop/interface/icon-theme")],
            apply: |input| {
                (input.get)(&KeyRef::new("/org/gnome/desktop/interface/icon-theme"))
                    .as_ref()
                    .and_then(Variant::as_str)
                    .filter(|name| !name.is_empty())
                    .map(|name| {
                        vec![CompositorRequest::Host(HostEffect::IconTheme(
                            name.to_owned(),
                        ))]
                    })
                    .unwrap_or_default()
            },
        },
    ]
}

/// Whether `cm` is one of HyperWM's HDR colour presets (`hdr`, and `hdredid` with the EDID's primaries).
pub fn is_hdr_preset(cm: &str) -> bool {
    matches!(cm, "hdr" | "hdredid")
}

/// One output's rule in HyperWM's `lists/monitors` (docs/SETTINGS.md section 8.5); `None` fields are left out of the
/// entry (HyperWM's defaults apply). A rule read from a stored entry carries every field of it: the modelled ones
/// as typed fields and the rest in [`MonitorRule::other`], so that a save never drops what the page does not show
/// (the HDR overrides set by hand, the kiosk fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorRule {
    /// The output's name (required).
    pub output: String,
    /// `WxH@RATE`, `preferred`, ….
    pub mode: Option<String>,
    /// `XxY` or `auto`.
    pub position: Option<String>,
    /// `auto` or a number as text.
    pub scale: Option<String>,
    /// 0 to 7.
    pub transform: Option<i64>,
    pub disabled: Option<bool>,
    /// The mirrored output's name.
    pub mirror: Option<String>,
    /// 8 or 10.
    pub bitdepth: Option<i64>,
    /// `srgb`, `hdr`, ….
    pub cm: Option<String>,
    /// SDR content's brightness in an HDR preset (a factor; HyperWM does not clamp it).
    pub sdrbrightness: Option<f64>,
    /// SDR content's saturation in an HDR preset (a factor; HyperWM does not clamp it).
    pub sdrsaturation: Option<f64>,
    /// -1 to 3.
    pub vrr: Option<i64>,
    /// The transfer function of the output's SDR presets: `default` (sRGB), `srgb`, `gamma22`, `gamma22force`, or
    /// `auto` (the one of `render:cm_sdr_eotf`).
    pub sdr_eotf: Option<String>,
    /// The output's ICC profile (a path).
    pub icc: Option<String>,
    /// Wide colour support: 1 forces it on, -1 off, 0 follows the EDID.
    pub supports_wide_color: Option<i64>,
    /// HDR support (which also needs wide colour support): 1 forces it on, -1 off, 0 follows the EDID.
    pub supports_hdr: Option<i64>,
    /// SDR content's black on an HDR output, in nits (kept at full precision).
    pub sdr_min_luminance: Option<f64>,
    /// SDR content's white on an HDR output, in nits.
    pub sdr_max_luminance: Option<i64>,
    /// Overrides of the EDID's luminances in nits: a value of 0 or more replaces the EDID's, a negative one (-1)
    /// takes the EDID's. The minimum is kept at full precision.
    pub min_luminance: Option<f64>,
    /// The peak luminance (see [`MonitorRule::min_luminance`]).
    pub max_luminance: Option<i64>,
    /// The maximum frame-average luminance (see [`MonitorRule::min_luminance`]).
    pub max_avg_luminance: Option<i64>,
    /// The stored entry's other fields, written back as they are: the fields this page does not model, and a
    /// modelled field whose stored value has another type than the page reads.
    pub other: Vec<(String, Variant)>,
}

impl MonitorRule {
    /// The rule of an `a{sv}` entry of the list; `None` without `output`.
    pub fn from_entry(entry: &Variant) -> Option<MonitorRule> {
        let field = |name: &str| {
            entry
                .lookup(name)
                .map(|value| value.as_variant().unwrap_or(value))
        };
        let text = |name: &str| field(name).and_then(Variant::as_str).map(str::to_owned);
        let int = |name: &str| field(name).and_then(Variant::as_i64);
        let float = |name: &str| field(name).and_then(Variant::as_f64);
        let mut rule = MonitorRule {
            output: text("output")?,
            mode: text("mode"),
            position: text("position"),
            scale: text("scale"),
            transform: int("transform"),
            disabled: field("disabled").and_then(Variant::as_bool),
            mirror: text("mirror"),
            bitdepth: int("bitdepth"),
            cm: text("cm"),
            sdrbrightness: float("sdrbrightness"),
            sdrsaturation: float("sdrsaturation"),
            vrr: int("vrr"),
            sdr_eotf: text("sdr_eotf"),
            icc: text("icc"),
            supports_wide_color: int("supports_wide_color"),
            supports_hdr: int("supports_hdr"),
            sdr_min_luminance: float("sdr_min_luminance"),
            sdr_max_luminance: int("sdr_max_luminance"),
            min_luminance: float("min_luminance"),
            max_luminance: int("max_luminance"),
            max_avg_luminance: int("max_avg_luminance"),
            other: Vec::new(),
        };
        // Whatever the typed fields did not take is kept: an unmodelled field, or a modelled one with a value of
        // another type (an integer where a double is read), so that the next save writes it back unchanged.
        let written: Vec<String> = rule
            .modelled_fields()
            .into_iter()
            .map(|(name, _)| name.to_owned())
            .collect();
        if let Variant::Array(_, items) = entry {
            for item in items {
                if let Variant::DictEntry(key, value) = item
                    && let Some(name) = key.as_str()
                    && !written.iter().any(|known| known == name)
                    && rule.other.iter().all(|(known, _)| known != name)
                {
                    let value = value.as_variant().unwrap_or(value).clone();
                    rule.other.push((name.to_owned(), value));
                }
            }
        }
        Some(rule)
    }

    /// The modelled fields that are set, under the list's field names (`output` first).
    fn modelled_fields(&self) -> Vec<(&'static str, Variant)> {
        let mut fields: Vec<(&'static str, Variant)> =
            vec![("output", Variant::String(self.output.clone()))];
        let mut text = |name: &'static str, value: &Option<String>| {
            if let Some(value) = value {
                fields.push((name, Variant::String(value.clone())));
            }
        };
        text("mode", &self.mode);
        text("position", &self.position);
        text("scale", &self.scale);
        text("mirror", &self.mirror);
        text("cm", &self.cm);
        text("sdr_eotf", &self.sdr_eotf);
        text("icc", &self.icc);
        let ints = [
            ("transform", self.transform),
            ("bitdepth", self.bitdepth),
            ("vrr", self.vrr),
            ("supports_wide_color", self.supports_wide_color),
            ("supports_hdr", self.supports_hdr),
            ("sdr_max_luminance", self.sdr_max_luminance),
            ("max_luminance", self.max_luminance),
            ("max_avg_luminance", self.max_avg_luminance),
        ];
        for (name, value) in ints {
            if let Some(value) = value {
                fields.push((name, Variant::Int64(value)));
            }
        }
        let floats = [
            ("sdrbrightness", self.sdrbrightness),
            ("sdrsaturation", self.sdrsaturation),
            ("sdr_min_luminance", self.sdr_min_luminance),
            ("min_luminance", self.min_luminance),
        ];
        for (name, value) in floats {
            if let Some(value) = value {
                fields.push((name, Variant::Double(value)));
            }
        }
        if let Some(value) = self.disabled {
            fields.push(("disabled", Variant::Boolean(value)));
        }
        fields
    }

    /// The `a{sv}` entry: the set modelled fields, then the kept ones ([`MonitorRule::other`]) that a modelled field
    /// does not replace.
    pub fn to_entry(&self) -> Variant {
        let mut fields: Vec<(&str, Variant)> = self.modelled_fields();
        for (name, value) in &self.other {
            if fields.iter().all(|(known, _)| known != name) {
                fields.push((name.as_str(), value.clone()));
            }
        }
        dict_entry(fields)
    }

    /// `entry` merged over `stored`, the entry this output has in the list now: the fields of `entry` win, and every
    /// field of `stored` that `entry` lacks is kept, so that a rule built without the stored one still drops nothing
    /// of it. No edit of the Displays page removes a field (stopping a mirror stores an empty name), and a whole
    /// entry goes with [`CompositorSync::remove_monitor_rule`].
    fn merged_over(entry: Variant, stored: Option<&Variant>) -> Variant {
        let Some(Variant::Array(_, kept)) = stored else {
            return entry;
        };
        let (kind, mut items) = match entry {
            Variant::Array(kind, items) => (kind, items),
            other => return other,
        };
        let name_of = |item: &Variant| match item {
            Variant::DictEntry(key, _) => key.as_str().map(str::to_owned),
            _ => None,
        };
        let present: Vec<String> = items.iter().filter_map(name_of).collect();
        for item in kept {
            if let Some(name) = name_of(item)
                && !present.contains(&name)
            {
                items.push(item.clone());
            }
        }
        Variant::Array(kind, items)
    }

    /// The rule in the classic form HyperWM's `keyword monitor` takes (HyperWM's docs/KEYWORD.md, section 9; parsed by
    /// `hyperwm_config::schema::classic::monitor_fields`): `output, mode, position, scale`, then a `key, value` pair
    /// per other field set, under the list's field names; `output, disable` for a turned-off output. A field left
    /// out takes HyperWM's default, as in the stored entry ([`MonitorRule::to_entry`]): `preferred`, `auto`, `auto`
    /// for the first three, no mirroring for an empty mirror.
    pub fn keyword_text(&self) -> String {
        if self.disabled == Some(true) {
            return format!("{}, disable", self.output);
        }
        let mut parts: Vec<String> = vec![
            self.output.clone(),
            self.mode.clone().unwrap_or_else(|| "preferred".to_owned()),
            self.position.clone().unwrap_or_else(|| "auto".to_owned()),
            self.scale.clone().unwrap_or_else(|| "auto".to_owned()),
        ];
        let mut pair = |name: &str, value: Option<String>| {
            if let Some(value) = value {
                parts.push(name.to_owned());
                parts.push(value);
            }
        };
        pair("transform", self.transform.map(|value| value.to_string()));
        pair(
            "mirror",
            self.mirror.clone().filter(|mirror| !mirror.is_empty()),
        );
        pair("bitdepth", self.bitdepth.map(|value| value.to_string()));
        pair("cm", self.cm.clone().filter(|cm| !cm.is_empty()));
        pair(
            "sdrbrightness",
            self.sdrbrightness.map(|value| trim_number(value, 4)),
        );
        pair(
            "sdrsaturation",
            self.sdrsaturation.map(|value| trim_number(value, 4)),
        );
        pair("vrr", self.vrr.map(|value| value.to_string()));
        // The HDR fields, so that a preview keeps the overrides the stored rule has. An ICC path with a comma cannot
        // be written in the classic form; the preview leaves it to the stored rule then. The other kept fields
        // ([`MonitorRule::other`]: the reserved area, the kiosk fields) are not previewed.
        pair(
            "sdr_eotf",
            self.sdr_eotf.clone().filter(|eotf| !eotf.is_empty()),
        );
        pair(
            "icc",
            self.icc
                .clone()
                .filter(|icc| !icc.is_empty() && !icc.contains(',')),
        );
        pair(
            "supports_wide_color",
            self.supports_wide_color.map(|value| value.to_string()),
        );
        pair(
            "supports_hdr",
            self.supports_hdr.map(|value| value.to_string()),
        );
        // The two fractional luminances at full precision (Rust's shortest text that reads back as the same value).
        pair(
            "sdr_min_luminance",
            self.sdr_min_luminance.map(|value| value.to_string()),
        );
        pair(
            "sdr_max_luminance",
            self.sdr_max_luminance.map(|value| value.to_string()),
        );
        pair(
            "min_luminance",
            self.min_luminance.map(|value| value.to_string()),
        );
        pair(
            "max_luminance",
            self.max_luminance.map(|value| value.to_string()),
        );
        pair(
            "max_avg_luminance",
            self.max_avg_luminance.map(|value| value.to_string()),
        );
        parts.join(", ")
    }

    /// The rule that keeps an output as it is now (mode, position, scale, transform, vrr, bit depth from its
    /// `currentFormat`, SDR brightness and saturation, disabled, mirror). It sets no colour preset: the output's
    /// `colorManagementPreset` is the resolved one (`auto` shows as `wide` or `srgb`, `hdr` on an output without HDR
    /// as `srgb`), and storing it would replace what the user configured; the stored rule's preset is the one that
    /// counts. Neither does it set the HDR fields, which the compositor does not report as configured.
    pub fn from_monitor(monitor: &Monitor) -> MonitorRule {
        let format = monitor.current_format.to_ascii_uppercase();
        let ten_bit = format.contains("2101010") || format.contains("101010");
        MonitorRule {
            output: monitor.name.clone(),
            mode: Some(format!(
                "{}x{}@{}",
                monitor.width,
                monitor.height,
                trim_number(monitor.refresh_rate, 3)
            )),
            position: Some(format!("{}x{}", monitor.x, monitor.y)),
            scale: Some(trim_number(monitor.scale, 4)),
            transform: Some(i64::from(monitor.transform)),
            disabled: Some(monitor.disabled),
            // `mirrorOf` names the mirrored output by id; the caller names it (HyperWM takes names).
            mirror: None,
            bitdepth: Some(if ten_bit { 10 } else { 8 }),
            cm: None,
            sdrbrightness: Some(monitor.sdr_brightness),
            sdrsaturation: Some(monitor.sdr_saturation),
            vrr: Some(i64::from(monitor.vrr)),
            ..MonitorRule::default()
        }
    }
}

/// The name of a `lists/devices` entry.
fn device_name(entry: &Variant) -> Option<&str> {
    entry
        .lookup("name")
        .map(|value| value.as_variant().unwrap_or(value))
        .and_then(Variant::as_str)
}

/// Whether the entries of `lists/devices` leave the device `name` on: the last of its entries that sets `enabled`
/// decides (a later entry overrides the fields it sets), and a device without one is on.
pub fn device_enabled(entries: &[Variant], name: &str) -> bool {
    entries
        .iter()
        .rev()
        .filter(|entry| device_name(entry) == Some(name))
        .find_map(|entry| {
            entry
                .lookup("enabled")
                .map(|value| value.as_variant().unwrap_or(value))
                .and_then(Variant::as_bool)
        })
        .unwrap_or(true)
}

/// An entry of `lists/devices` without the `enabled` field when it is the device `name`'s (`None` when nothing but its
/// name is left); other devices' entries unchanged.
fn without_enabled(entry: &Variant, name: &str) -> Option<Variant> {
    if device_name(entry) != Some(name) {
        return Some(entry.clone());
    }
    let Variant::Array(kind, fields) = entry else {
        return Some(entry.clone());
    };
    let kept: Vec<Variant> = fields
        .iter()
        .filter(
            |field| !matches!(field, Variant::DictEntry(key, _) if key.as_str() == Some("enabled")),
        )
        .cloned()
        .collect();
    (kept.len() > 1).then(|| Variant::Array(kind.clone(), kept))
}

/// An `a{sv}` dictionary of fields.
fn dict_entry(fields: Vec<(&str, Variant)>) -> Variant {
    Variant::Array(
        VariantType::new("{sv}").expect("{sv} is a type"),
        fields
            .into_iter()
            .map(|(name, value)| {
                Variant::DictEntry(
                    Box::new(Variant::String(name.to_owned())),
                    Box::new(Variant::Variant(Box::new(value))),
                )
            })
            .collect(),
    )
}

/// A number with at most `decimals` decimals, trailing zeros removed (`143.97`, `1.25`, `60`).
fn trim_number(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// HyperWM's live value of an option (`j/getoption`) as a value of the option's type; `None` when it does not fit.
pub fn live_value(option: &CompositorOption, value: &OptionValue) -> Option<Variant> {
    let info = option.key_info();
    let converted = match (option.value_type, &value.value) {
        ("b", OptionData::Bool(b)) => Variant::Boolean(*b),
        ("b", OptionData::Int(n)) => Variant::Boolean(*n != 0),
        ("d", OptionData::Float(f)) => Variant::Double(*f),
        ("d", OptionData::Int(n)) => Variant::Double(*n as f64),
        (t, OptionData::Int(n)) if !option.choices.is_empty() && t == "s" => {
            // An enum HyperWM keeps as its number: the nick at that position (HyperWM lists the values in order).
            let nicks: Vec<&str> = option
                .choices
                .iter()
                .copied()
                .filter(|nick| *nick != EMPTY_MARKER)
                .collect();
            Variant::String((*nicks.get(usize::try_from(*n).ok()?)?).to_owned())
        }
        (t, OptionData::Int(n)) => crate::controls::number_of_type(t, *n as f64)?,
        (t, OptionData::Bool(b)) if t != "s" => {
            crate::controls::number_of_type(t, f64::from(u8::from(*b)))?
        }
        ("s", OptionData::Str(text) | OptionData::Custom(text)) => {
            let empty_known =
                option.default.contains(EMPTY_MARKER) || option.choices.contains(&EMPTY_MARKER);
            if text.is_empty() && empty_known {
                Variant::String(EMPTY_MARKER.to_owned())
            } else {
                Variant::String(text.clone())
            }
        }
        _ => return None,
    };
    info.validate(&converted).ok().map(|()| converted)
}

/// The option a HyperWM key stores (the first line of its description: `Option: NAME`); `None` for HyperWM's lists
/// (`HyperWM list:`) and other keys.
pub fn option_of_description(description: &str) -> Option<&str> {
    let first = description.lines().next()?.trim();
    first
        .strip_prefix("Option: ")
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

/// The entries of a list value (empty for anything else).
fn entries_of(value: Option<Variant>) -> Vec<Variant> {
    match value {
        Some(Variant::Array(_, entries)) => entries,
        _ => Vec::new(),
    }
}

/// Appends a request and its answer to a history of at most [`HISTORY`] entries.
fn remember(
    history: &RefCell<std::collections::VecDeque<(String, String)>>,
    label: String,
    answer: String,
) {
    let mut history = history.borrow_mut();
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back((label, answer));
}

/// The helper (docs/SETTINGS.md section 8): lives in the settings application from `SettingsService::start`.
pub struct CompositorSync {
    services: Rc<Services>,
    store: Option<Rc<Store>>,
    options: Vec<&'static CompositorOption>,
    effects: Vec<LiveEffect>,
    app: Option<App>,
    connected: Prop<bool>,
    errors: Signal<String>,
    /// The compositor connection (`None`: idle).
    hyperwm: Option<Hyperwm>,
    /// Live values by option name.
    live: RefCell<HashMap<&'static str, Prop<Option<Variant>>>>,
    /// HyperWM's `decoration:rounding` in logical pixels (`hypertk::shape::UNKNOWN` without a compositor or an answer).
    rounding: Prop<f64>,
    monitors: Prop<Vec<Monitor>>,
    devices: Prop<Devices>,
    rules: Prop<Vec<MonitorRule>>,
    /// The entries of HyperWM's device list, followed.
    device_entries: Prop<Vec<Variant>>,
    /// Requests the compositor refused and refusals reported, logged once each.
    logged: Rc<RefCell<HashSet<String>>>,
    /// The effects last applied from user-set keys (a reset of all their keys applies their defaults once).
    applied: RefCell<HashSet<&'static str>>,
    /// Itself (for the bound values and the tasks).
    this: Weak<CompositorSync>,
    /// What keeps the subscriptions (the compositor's changes, the watches of the effects' keys and the lists).
    _keep: RefCell<Vec<Box<dyn std::any::Any>>>,
    /// The last requests and their answers (the layout report's `compositor`, `HYPER_SHELL_DEV=1`).
    history: Rc<RefCell<std::collections::VecDeque<(String, String)>>>,
    /// The monitor rules previewed through `keyword monitor` and neither stored nor reverted yet, by output.
    previews: RefCell<std::collections::BTreeMap<String, MonitorRule>>,
}

/// How many requests [`CompositorSync::history`] keeps.
pub const HISTORY: usize = 32;

impl CompositorSync {
    /// Starts the helper on the hub's compositor connection: reads the live values and the outputs when it connects,
    /// applies the effects then and after every configuration reload, has `store` read HyperWM's reports again and
    /// reports HyperWM's refusals of what was written (8.3); follows the effects' keys and the lists (8.4). `store`:
    /// where values are stored (`None`: nothing can be stored). Headless (no compositor in `services`): idle.
    pub fn start(
        services: &Rc<Services>,
        store: Option<Rc<Store>>,
        options: Vec<&'static CompositorOption>,
        effects: Vec<LiveEffect>,
        app: Option<App>,
    ) -> Rc<CompositorSync> {
        let hyperwm = services.hyperwm();
        let sync = Rc::new_cyclic(|this| CompositorSync {
            this: this.clone(),
            services: services.clone(),
            store,
            options,
            effects,
            app,
            connected: Prop::new(false),
            errors: Signal::new(),
            hyperwm,
            live: RefCell::new(HashMap::new()),
            rounding: Prop::new(hypertk::shape::UNKNOWN),
            monitors: Prop::new(Vec::new()),
            devices: Prop::new(Devices::default()),
            rules: Prop::new(Vec::new()),
            device_entries: Prop::new(Vec::new()),
            logged: Rc::new(RefCell::new(HashSet::new())),
            applied: RefCell::new(HashSet::new()),
            history: Rc::default(),
            previews: RefCell::default(),
            _keep: RefCell::new(Vec::new()),
        });
        sync.read_rules();
        sync.read_device_entries();
        if let Some(hyperwm) = &sync.hyperwm {
            for option in &sync.options {
                hyperwm.watch_option(option.option);
            }
            let weak = Rc::downgrade(&sync);
            let subscription = hyperwm.subscribe(move |change| {
                if let Some(sync) = weak.upgrade() {
                    sync.on_change(change);
                }
            });
            sync._keep.borrow_mut().push(Box::new(subscription));
            // The one corner radius of the window's shapes: read now, then followed through every reload.
            let rounding = sync.rounding.clone();
            let follow = hyperwm.follow_rounding(move |value| {
                rounding.set(value.unwrap_or(hypertk::shape::UNKNOWN));
            });
            sync._keep.borrow_mut().push(Box::new(follow));
            if hyperwm.state() == ConnectionState::Connected {
                sync.on_change(&Change::Connection(ConnectionState::Connected));
            }
        }
        sync.watch_keys();
        sync
    }

    /// The compositor's changes.
    fn on_change(self: &Rc<Self>, change: &Change) {
        let Some(hyperwm) = self.hyperwm.clone() else {
            return;
        };
        match change {
            Change::Connection(ConnectionState::Connected) => {
                self.connected.set(true);
                if let Some(store) = &self.store {
                    store.hyperwm_reloaded();
                    self.read_rules();
                    self.read_device_entries();
                }
                self.devices.set(hyperwm.devices());
                for option in &self.options {
                    if let Some(value) = hyperwm.option(option.option) {
                        self.live_prop(option).set(live_value(option, &value));
                    }
                }
                self.fetch_monitors();
                self.reapply();
            }
            Change::Connection(_) => {
                self.connected.set(false);
                if let Some(store) = &self.store {
                    store.hyperwm_gone();
                }
            }
            Change::Monitors => self.fetch_monitors(),
            Change::Devices => self.devices.set(hyperwm.devices()),
            Change::Option(name) => {
                if let Some(option) = self
                    .options
                    .iter()
                    .find(|option| option.option == name.as_str())
                    && let Some(value) = hyperwm.option(name)
                {
                    self.live_prop(option).set(live_value(option, &value));
                }
            }
            Change::ConfigReloaded => {
                self.report_config_errors();
                self.fetch_monitors();
                self.reapply();
            }
            _ => {}
        }
    }

    /// `j/monitors all` into [`CompositorSync::monitors`], without HyperWM's kiosk outputs (an output given to one
    /// program is not part of the desktop, so the pages neither list nor arrange it).
    fn fetch_monitors(self: &Rc<Self>) {
        let Some(hyperwm) = &self.hyperwm else {
            return;
        };
        let ipc = hyperwm.ipc();
        let weak = Rc::downgrade(self);
        self.services.spawn(async move {
            match ipc.monitors(true).await {
                Ok(mut monitors) => {
                    monitors.retain(|monitor| !monitor.kiosk);
                    if let Some(sync) = weak.upgrade() {
                        sync.monitors.set(monitors);
                    }
                }
                Err(error) => log::debug!("settings: j/monitors all: {error}"),
            }
        });
    }

    /// After a reload: the store reads HyperWM's reports again, and the errors HyperWM reports for the statements
    /// written since the previous reload go to [`CompositorSync::errors`] as `Not applied: <file:line: message>`
    /// (HyperWM gives no reply per write; a value it refuses shows up only there, 8.3).
    fn report_config_errors(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let lines = store.hyperwm_reloaded();
        remember(
            &self.history,
            "j/configerrors".to_owned(),
            format!("{} not applied", lines.len()),
        );
        for line in lines {
            if self.logged.borrow_mut().insert(line.clone()) {
                log::warn!("settings: HyperWM: {line}");
            }
            self.errors.emit(line);
        }
        self.read_rules();
        self.read_device_entries();
    }

    /// Follows the effects' keys and HyperWM's monitor and device lists in the store: the effects apply when one of
    /// their keys changes, the rules and device entries are read again.
    fn watch_keys(self: &Rc<Self>) {
        let Some(store) = &self.store else {
            return;
        };
        let mut keep: Vec<Box<dyn std::any::Any>> = Vec::new();
        for effect in &self.effects {
            for key in &effect.keys {
                let Some(value) = store.value(key) else {
                    continue;
                };
                let (weak, id) = (Rc::downgrade(self), effect.id);
                let subscription = value.value().on_change(move |_| {
                    if let Some(sync) = weak.upgrade() {
                        sync.apply_effect(id);
                    }
                });
                keep.push(Box::new(subscription));
            }
        }
        for (path, devices) in [(MONITORS_KEY, false), (DEVICES_KEY, true)] {
            let Some(value) = store.value(&KeyRef::new(path)) else {
                continue;
            };
            let weak = Rc::downgrade(self);
            let subscription = value.value().on_change(move |_| {
                if let Some(sync) = weak.upgrade() {
                    if devices {
                        sync.read_device_entries();
                    } else {
                        sync.read_rules();
                    }
                }
            });
            keep.push(Box::new(subscription));
        }
        self._keep.borrow_mut().extend(keep);
    }

    /// The entries of one of HyperWM's lists in the store (empty without a store).
    fn stored_list(&self, path: &str) -> Vec<Variant> {
        entries_of(
            self.store
                .as_ref()
                .and_then(|store| store.value(&KeyRef::owned(path.to_owned())))
                .map(|value| value.value().get_untracked()),
        )
    }

    /// The prop of an option's live value.
    fn live_prop(&self, option: &'static CompositorOption) -> Prop<Option<Variant>> {
        self.live
            .borrow_mut()
            .entry(option.option)
            .or_insert_with(|| Prop::new(None))
            .clone()
    }

    /// Whether the compositor answers.
    pub fn connected(&self) -> Memo<bool> {
        self.connected.read_only()
    }

    /// HyperWM's window corner radius (`decoration:rounding`, logical pixels), followed; `hypertk::shape::UNKNOWN`
    /// while there is no compositor or it has not answered.
    pub fn rounding(&self) -> Memo<f64> {
        self.rounding.read_only()
    }

    /// The options it applies (the descriptors of every page).
    pub fn options(&self) -> &[&'static CompositorOption] {
        &self.options
    }

    /// The effects it applies.
    pub fn effects(&self) -> &[LiveEffect] {
        &self.effects
    }

    /// HyperWM's current value of an option (`j/getoption`, watched), converted to the option's GVariant type;
    /// `None` without a compositor or before the first reply.
    pub fn live(&self, option: &'static CompositorOption) -> Memo<Option<Variant>> {
        let prop = self.live_prop(option);
        if let Some(hyperwm) = &self.hyperwm
            && !hyperwm.watched_options().contains(option.option)
        {
            hyperwm.watch_option(option.option);
            if let Some(value) = hyperwm.option(option.option) {
                prop.set(live_value(option, &value));
            }
        }
        prop.read_only()
    }

    /// The bound value of an option for a row: the value a settings file sets when one does, else the live value,
    /// else the default; writes and resets go to `hyperwm.lua` through the store, and HyperWM applies them itself
    /// (8.1). An option the model does not have is a read-only row of its default.
    pub fn bind(&self, store: &Rc<Store>, option: &'static CompositorOption) -> BoundValue {
        let Some(key) = store.value(&option.key_ref()) else {
            log::warn!("settings: {} is not in HyperWM's catalogue", option.key);
            return BoundValue::new(crate::data::PropSource::new(
                option.key_info(),
                Prop::new(option.key_info().default),
                Prop::new(false),
                Rc::new(|_| Err(StoreError::Io(NO_STORE.to_owned()))),
            ));
        };
        let live = self.live(option);
        let value = {
            let (key, live) = (key.clone(), live.clone());
            Memo::new(move || {
                if key.is_set().get() {
                    key.get()
                } else {
                    live.get().unwrap_or_else(|| key.get())
                }
            })
        };
        BoundValue::new(Rc::new(OptionValueSource { key, value }))
    }

    /// Writes an option to `hyperwm.lua` through the store (`store`, else the helper's own); HyperWM applies it
    /// itself, and a refusal comes from `j/configerrors` after its reload into [`CompositorSync::errors`]. Without a
    /// store, [`NO_STORE`].
    pub fn set_option(
        &self,
        store: Option<&Rc<Store>>,
        option: &'static CompositorOption,
        value: Variant,
    ) -> Result<(), StoreError> {
        let info = option.key_info();
        info.validate(&value).map_err(StoreError::Invalid)?;
        let store = store
            .or(self.store.as_ref())
            .ok_or_else(|| StoreError::Io(NO_STORE.to_owned()))?;
        store
            .value(&option.key_ref())
            .ok_or_else(|| StoreError::NoKey(option.key.to_owned()))?
            .set(value)
    }

    /// HyperWM's desktop outputs (`j/monitors all` without kiosk outputs), followed.
    pub fn monitors(&self) -> Memo<Vec<Monitor>> {
        self.monitors.read_only()
    }

    /// HyperWM's input devices (`j/devices`), followed.
    pub fn devices(&self) -> Memo<Devices> {
        self.devices.read_only()
    }

    /// The stored rules of HyperWM's monitor list, followed.
    pub fn monitor_rules(&self) -> Memo<Vec<MonitorRule>> {
        self.rules.read_only()
    }

    /// Reads the stored rules into [`CompositorSync::monitor_rules`] (later entries update earlier ones).
    fn read_rules(&self) {
        let mut rules: Vec<MonitorRule> = Vec::new();
        for rule in self
            .stored_list(MONITORS_KEY)
            .iter()
            .filter_map(MonitorRule::from_entry)
        {
            match rules.iter_mut().find(|known| known.output == rule.output) {
                Some(known) => merge_rule(known, rule),
                None => rules.push(rule),
            }
        }
        self.rules.set(rules);
    }

    /// Writes one of HyperWM's lists through the store (the difference becomes edits of `hyperwm.lua`).
    fn write_list(&self, path: &str, entries: Vec<Variant>) -> Result<(), StoreError> {
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| StoreError::Io(NO_STORE.to_owned()))?;
        let value = store
            .value(&KeyRef::owned(path.to_owned()))
            .ok_or_else(|| StoreError::NoKey(path.to_owned()))?;
        value.set(Variant::Array(
            VariantType::new("a{sv}").expect("a{sv} is a type"),
            entries,
        ))
    }

    /// The stored entries of HyperWM's device list, followed (empty without a store).
    pub fn device_entries(&self) -> Memo<Vec<Variant>> {
        self.device_entries.read_only()
    }

    /// Reads HyperWM's device list into [`CompositorSync::device_entries`].
    fn read_device_entries(&self) {
        self.device_entries.set(self.stored_list(DEVICES_KEY));
    }

    /// Switches the input device `name` (HyperWM's device name, `j/devices`) on or off for good, through its entry in
    /// `lists/devices` (8.6): off appends `{ name, enabled: false }`; on removes the entries that only switch it off
    /// (and the `enabled` field of its other entries). HyperWM reloads and applies the list itself. Without a store,
    /// [`NO_STORE`].
    pub fn set_device_enabled(&self, name: &str, enabled: bool) -> Result<(), StoreError> {
        if name.is_empty() {
            return Err(StoreError::Invalid("a device needs a name".to_owned()));
        }
        let previous = self.device_entries.get_untracked();
        if device_enabled(&previous, name) == enabled {
            return Ok(());
        }
        let entries: Vec<Variant> = if enabled {
            previous
                .iter()
                .filter_map(|entry| without_enabled(entry, name))
                .collect()
        } else {
            let mut entries = previous.clone();
            entries.push(dict_entry(vec![
                ("name", Variant::String(name.to_owned())),
                ("enabled", Variant::Boolean(false)),
            ]));
            entries
        };
        self.write_list(DEVICES_KEY, entries.clone())?;
        self.device_entries.set(entries);
        Ok(())
    }

    /// Stores the output's rule in `lists/monitors` (replacing its entry, keeping the others); HyperWM applies it.
    /// The new entry is merged over the output's stored one: every stored field the rule does not set is kept (the
    /// HDR overrides set by hand, an ICC profile, the kiosk fields), so that no edit of the Displays page drops them.
    pub fn set_monitor_rule(&self, rule: &MonitorRule) -> Result<(), StoreError> {
        if rule.output.is_empty() {
            return Err(StoreError::Invalid(
                "a monitor rule needs an output".to_owned(),
            ));
        }
        let (stored, mut entries): (Vec<Variant>, Vec<Variant>) = self
            .stored_list(MONITORS_KEY)
            .into_iter()
            .partition(|entry| {
                MonitorRule::from_entry(entry).is_some_and(|known| known.output == rule.output)
            });
        entries.push(MonitorRule::merged_over(rule.to_entry(), stored.last()));
        self.write_list(MONITORS_KEY, entries)?;
        // HyperWM drops every runtime entry of a list whose files change (the settings specification's section 3.3).
        self.previews.borrow_mut().clear();
        self.read_rules();
        Ok(())
    }

    /// Removes the output's rule from `lists/monitors`; HyperWM reloads and goes back to its default for the output.
    pub fn remove_monitor_rule(&self, output: &str) -> Result<(), StoreError> {
        let entries: Vec<Variant> = self
            .stored_list(MONITORS_KEY)
            .into_iter()
            .filter(|entry| {
                MonitorRule::from_entry(entry).is_none_or(|known| known.output != output)
            })
            .collect();
        self.write_list(MONITORS_KEY, entries)?;
        self.previews.borrow_mut().clear();
        self.read_rules();
        Ok(())
    }

    /// Applies `rule` at once without storing it: HyperWM's `keyword monitor <rule>` (its docs/KEYWORD.md, sections
    /// 1 and 9), a run-time value over the files that is never saved. `done` gets HyperWM's answer (`Err` with its reply,
    /// or "no compositor" when the helper has no connection). Kept until [`CompositorSync::revert_monitor_preview`],
    /// a store of the monitor list (HyperWM drops the runtime entries of a list whose files change), an explicit
    /// reload or HyperWM's restart.
    pub fn preview_monitor_rule(
        &self,
        rule: &MonitorRule,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) -> Result<(), StoreError> {
        if rule.output.is_empty() {
            return Err(StoreError::Invalid(
                "a monitor rule needs an output".to_owned(),
            ));
        }
        self.previews
            .borrow_mut()
            .insert(rule.output.clone(), rule.clone());
        // A refused preview was never applied: it is forgotten, unless a later preview of the output replaced it.
        let (this, candidate) = (self.this.clone(), rule.clone());
        let done = move |result: Result<String, String>| {
            if result.is_err()
                && let Some(this) = this.upgrade()
            {
                let mut previews = this.previews.borrow_mut();
                if previews.get(&candidate.output) == Some(&candidate) {
                    previews.remove(&candidate.output);
                }
            }
            done(result);
        };
        self.request(
            CompositorRequest::Raw(format!("keyword monitor {}", rule.keyword_text())),
            done,
        );
        Ok(())
    }

    /// Drops the previewed rule of `output`: HyperWM's `keyword reset monitor <output>` (its docs/KEYWORD.md, section
    /// 5), so the stored rule (or HyperWM's default) applies again at once. `done` gets HyperWM's answer.
    pub fn revert_monitor_preview(
        &self,
        output: &str,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) -> Result<(), StoreError> {
        if output.is_empty() || output.contains(char::is_whitespace) {
            return Err(StoreError::Invalid(format!(
                "not an output name: {output:?}"
            )));
        }
        self.previews.borrow_mut().remove(output);
        self.request(
            CompositorRequest::Raw(format!("keyword reset monitor {output}")),
            done,
        );
        Ok(())
    }

    /// The previewed rule of an output that is neither stored nor reverted.
    pub fn previewed_rule(&self, output: &str) -> Option<MonitorRule> {
        self.previews.borrow().get(output).cloned()
    }

    /// Reverts every open preview now, waiting for HyperWM's answers (at most its request timeout each): for the
    /// application's end (its window closed), when the loop no longer runs the asynchronous requests.
    pub fn end_previews(&self) {
        let outputs = std::mem::take(&mut *self.previews.borrow_mut());
        if outputs.is_empty() {
            return;
        }
        let Some(hyperwm) = &self.hyperwm else {
            return;
        };
        let ipc = hyperwm.ipc();
        for output in outputs.into_keys() {
            let request = format!("keyword reset monitor {output}");
            let answer = match futures_lite::future::block_on(ipc.request(&request)) {
                Ok(reply) => reply.trim().to_owned(),
                Err(error) => error.to_string(),
            };
            if answer != "ok" {
                log::warn!("settings: displays: {request}: {answer}");
            }
            remember(&self.history, request, answer);
        }
    }

    /// Sends a request; `done` gets the reply (`Err` with the reply or the I/O error's text).
    pub fn request(
        &self,
        request: CompositorRequest,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) {
        let label = match &request {
            CompositorRequest::Host(HostEffect::IconTheme(name)) => format!("icon theme {name}"),
            other => request_text(other).unwrap_or_default(),
        };
        let history = self.history.clone();
        let done = move |result: Result<String, String>| {
            let answer = match &result {
                Ok(reply) | Err(reply) => reply.trim().to_owned(),
            };
            remember(&history, label, answer);
            done(result);
        };
        if let CompositorRequest::Host(effect) = &request {
            match (&self.app, effect) {
                (Some(app), HostEffect::IconTheme(name)) => {
                    app.set_icon_theme(name);
                    done(Ok("ok".to_owned()));
                }
                (None, _) => done(Err("no application".to_owned())),
            }
            return;
        }
        let (Some(hyperwm), Some(_)) = (&self.hyperwm, self.services.event_loop()) else {
            done(Err("no compositor".to_owned()));
            return;
        };
        let text = request_text(&request).unwrap_or_default();
        let ipc = hyperwm.ipc();
        self.services.spawn(async move {
            match ipc.request(&text).await {
                Ok(reply) if reply.trim_start().starts_with("ok") => done(Ok(reply)),
                Ok(reply) => done(Err(reply.trim().to_owned())),
                Err(error) => done(Err(error.to_string())),
            }
        });
    }

    /// The last requests (HyperWM's command text, or `icon theme NAME` for the App's) and their answers, oldest
    /// first (at most [`HISTORY`]).
    pub fn history(&self) -> Vec<(String, String)> {
        self.history.borrow().iter().cloned().collect()
    }

    /// The effective value of a key for the effects: the store's value, else the model's default.
    fn effective(&self, key: &KeyRef) -> Option<Variant> {
        match self.store.as_ref().and_then(|store| store.value(key)) {
            Some(value) => Some(value.value().get_untracked()),
            None => self
                .options
                .iter()
                .find(|option| option.key == key.path())
                .map(|option| option.key_info().default),
        }
    }

    /// Whether a key has a user value (set in a settings file).
    fn user_set(&self, key: &str) -> bool {
        self.store
            .as_ref()
            .and_then(|store| store.value(&KeyRef::owned(key.to_owned())))
            .is_some_and(|value| value.is_set().get_untracked())
    }

    /// The requests of an effect now (empty unless one of its keys is user-set).
    fn effect_requests(&self, effect: &LiveEffect) -> Vec<CompositorRequest> {
        if !effect.keys.iter().any(|key| self.user_set(key.path())) {
            return Vec::new();
        }
        self.applied.borrow_mut().insert(effect.id);
        let get = |key: &KeyRef| self.effective(key);
        with_user_set(self.user_set_of(effect), || {
            (effect.apply)(&EffectInput { get: &get })
        })
    }

    /// The keys of an effect that have a user value now.
    fn user_set_of(&self, effect: &LiveEffect) -> HashSet<String> {
        effect
            .keys
            .iter()
            .filter(|key| self.user_set(key.path()))
            .map(|key| key.path().to_owned())
            .collect()
    }

    /// Applies one effect now (a key of it changed). When the last of its user-set keys was reset after the
    /// helper applied it, the defaults are applied once, so that a reset takes effect (the compositor and the App
    /// would keep the reset value otherwise); an effect none of whose keys was ever set stays untouched.
    pub fn apply_effect(&self, id: &str) {
        let Some(effect) = self.effects.iter().find(|effect| effect.id == id) else {
            return;
        };
        let mut requests = self.effect_requests(effect);
        if requests.is_empty() && self.applied.borrow_mut().remove(effect.id) {
            let get = |key: &KeyRef| self.effective(key);
            requests = with_user_set(HashSet::new(), || {
                (effect.apply)(&EffectInput { get: &get })
            });
        }
        for request in requests {
            let label = format!("{id}: {request:?}");
            let logged = self.logged_once(label);
            self.request(request, move |result| {
                if let (Err(reply), Some(label)) = (result, logged) {
                    log::warn!("settings: the compositor refused {label}: {reply}");
                }
            });
        }
    }

    /// `Some(label)` the first time a label is seen (what is logged once).
    fn logged_once(&self, label: String) -> Option<String> {
        self.logged
            .borrow_mut()
            .insert(label.clone())
            .then_some(label)
    }

    /// The compositor requests of the effects (8.4), applied at connect and after every configuration reload (host
    /// effects are applied at once). HyperWM's options, lists and monitor rules are not among them: HyperWM reads
    /// those from its settings files itself.
    pub fn reapply_commands(&self) -> Vec<String> {
        let mut commands: Vec<String> = Vec::new();
        for effect in &self.effects {
            for request in self.effect_requests(effect) {
                match request {
                    CompositorRequest::Host(_) => self.request(request, |_| {}),
                    other => commands.extend(request_text(&other)),
                }
            }
        }
        commands
    }

    /// Applies the effects now (8.3).
    pub fn reapply(&self) {
        let commands = self.reapply_commands();
        if commands.is_empty() {
            return;
        }
        let (Some(hyperwm), Some(_)) = (&self.hyperwm, self.services.event_loop()) else {
            return;
        };
        let ipc = hyperwm.ipc();
        let logged = self.logged.clone();
        self.services.spawn(async move {
            let parts: Vec<&str> = commands.iter().map(String::as_str).collect();
            match ipc.batch(&parts).await {
                Ok(replies) => {
                    for (command, reply) in commands.iter().zip(replies.iter()) {
                        if !reply.trim_start().starts_with("ok")
                            && logged.borrow_mut().insert(command.clone())
                        {
                            log::warn!(
                                "settings: the compositor refused {command}: {}",
                                reply.trim()
                            );
                        }
                    }
                }
                Err(error) => {
                    log::warn!("settings: applying the live effects: {error}")
                }
            }
        });
    }

    /// What HyperWM did not apply of what was written (the window's snackbar shows them: `Not applied: <line>`).
    pub fn errors(&self) -> Signal<String> {
        self.errors.clone()
    }

    /// Stops following the compositor and the effects' keys (the shell's shutdown).
    pub fn stop(&self) {
        let kept = std::mem::take(&mut *self._keep.borrow_mut());
        drop(kept);
        self.connected.set(false);
    }
}

/// Fields a later rule sets replace the earlier rule's (HyperWM merges an output's entries field by field): every
/// modelled field, and the kept ones by name.
fn merge_rule(known: &mut MonitorRule, later: MonitorRule) {
    macro_rules! take {
        ($($field:ident),*) => { $( if later.$field.is_some() { known.$field = later.$field; } )* };
    }
    take!(
        mode,
        position,
        scale,
        transform,
        disabled,
        mirror,
        bitdepth,
        cm,
        sdrbrightness,
        sdrsaturation,
        vrr,
        sdr_eotf,
        icc,
        supports_wide_color,
        supports_hdr,
        sdr_min_luminance,
        sdr_max_luminance,
        min_luminance,
        max_luminance,
        max_avg_luminance
    );
    for (name, value) in later.other {
        match known.other.iter_mut().find(|(known, _)| *known == name) {
            Some(kept) => kept.1 = value,
            None => known.other.push((name, value)),
        }
    }
}

/// HyperWM's default of a field of a monitor rule, from its list description (`hyperwm_config::schema::lists`), as
/// a value of the field's type: what an output gets while no rule sets the field. `None` for a field without one.
pub fn monitor_field_default(name: &str) -> Option<Variant> {
    let list = crate::data::hyperwm::list(MONITORS_KEY)?;
    let field = list.key.field(name)?;
    let value_type = VariantType::new(field.gvariant_type).ok()?;
    Variant::parse(field.default?, Some(&value_type)).ok()
}

/// The text a request is sent as (`None` for host effects).
pub fn request_text(request: &CompositorRequest) -> Option<String> {
    match request {
        CompositorRequest::Raw(text) => Some(text.clone()),
        CompositorRequest::Host(_) => None,
    }
}

/// A compositor option as a row's value (docs/SETTINGS.md section 8.1): the store's key, shown with the live value
/// while no settings file sets it.
struct OptionValueSource {
    key: KeyValue,
    value: Memo<Variant>,
}

impl ValueSource for OptionValueSource {
    fn info(&self) -> &KeyInfo {
        self.key.info()
    }

    fn value(&self) -> Memo<Variant> {
        self.value.clone()
    }

    fn is_set(&self) -> Memo<bool> {
        self.key.is_set()
    }

    fn writable(&self) -> Memo<bool> {
        ValueSource::writable(&self.key)
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        self.key.set(value)
    }

    fn reset(&self) -> Result<(), StoreError> {
        self.key.reset()
    }

    fn lock_reason(&self) -> Memo<Option<String>> {
        self.key.lock_reason()
    }

    fn badge(&self) -> Memo<Option<String>> {
        self.key.badge()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::pages::devices::options;
    use crate::services::ServiceConfig;
    use hypertk::luaconf::plan::LayerKind;
    use hypertk::luaconf::value::Value;

    use crate::testing::{self, FakeHyperwm, FakeReports, LuaDesk};

    #[test]
    fn the_built_in_descriptions_agree_with_hyperwms_schema() {
        let model = testing::model();
        for option in options::ALL {
            let info = option.key_info();
            let known = model
                .key(&option.key_ref())
                .unwrap_or_else(|| panic!("{} in HyperWM's schema", option.key));
            assert_eq!(info.value_type, known.value_type, "{}", option.key);
            assert_eq!(info.default, known.default, "{}", option.key);
            assert_eq!(info.range, known.range, "{}", option.key);
            assert_eq!(info.choices, known.choices, "{}", option.key);
            assert_eq!(info.description, format!("Option: {}", option.option));
            assert_eq!(
                option_of_description(&known.description),
                Some(option.option),
                "{}",
                option.key
            );
        }
        assert_eq!(
            option_of_description("HyperWM list: monitor rules\nType: aa{sv}"),
            None
        );
        assert_eq!(
            option_of_description("Option: misc:y\nType: bool"),
            Some("misc:y")
        );
        assert_eq!(option_of_description("Option: "), None);
    }

    #[test]
    fn monitor_rules_round_trip_through_their_list_entries() {
        let rule = MonitorRule {
            output: "DP-1".into(),
            mode: Some("2560x1440@144".into()),
            position: Some("0x0".into()),
            scale: Some("1.25".into()),
            transform: Some(0),
            vrr: Some(1),
            bitdepth: Some(10),
            cm: Some("hdr".into()),
            sdrbrightness: Some(1.2),
            sdrsaturation: Some(1.0),
            disabled: Some(false),
            mirror: Some(String::new()),
            sdr_eotf: Some("gamma22".into()),
            icc: Some("/usr/share/color/icc/panel.icc".into()),
            supports_wide_color: Some(1),
            supports_hdr: Some(1),
            sdr_min_luminance: Some(0.0),
            sdr_max_luminance: Some(203),
            min_luminance: Some(0.0005),
            max_luminance: Some(1040),
            max_avg_luminance: Some(250),
            other: Vec::new(),
        };
        assert_eq!(
            MonitorRule::from_entry(&rule.to_entry()),
            Some(rule.clone())
        );
        // A field the rule does not model, and a modelled one stored with another type than the page reads, are
        // kept as they are and written back.
        let entry = dict_entry(vec![
            ("output", Variant::String("DP-3".into())),
            ("kiosk", Variant::Boolean(false)),
            ("sdr_min_luminance", Variant::Int64(0)),
        ]);
        let kept = MonitorRule::from_entry(&entry).unwrap();
        assert_eq!(kept.sdr_min_luminance, None);
        assert_eq!(
            kept.other,
            vec![
                ("kiosk".to_owned(), Variant::Boolean(false)),
                ("sdr_min_luminance".to_owned(), Variant::Int64(0)),
            ]
        );
        assert_eq!(kept.to_entry(), entry);
        // A modelled field the page sets replaces the kept one of the same name.
        let replaced = MonitorRule {
            sdr_min_luminance: Some(0.1),
            ..kept.clone()
        };
        assert_eq!(
            MonitorRule::from_entry(&replaced.to_entry())
                .unwrap()
                .sdr_min_luminance,
            Some(0.1)
        );
        let bare = MonitorRule {
            output: "HDMI-A-1".into(),
            scale: Some("auto".into()),
            ..MonitorRule::default()
        };
        assert_eq!(
            bare.to_entry(),
            dict_entry(vec![
                ("output", Variant::String("HDMI-A-1".into())),
                ("scale", Variant::String("auto".into())),
            ])
        );
        assert_eq!(
            MonitorRule::from_entry(&dict_entry(vec![("mode", Variant::String("x".into()))])),
            None
        );
        // The fields of HyperWM's list entries have these types (its description): the entry validates.
        let model = testing::model();
        let list = model.key(&KeyRef::new(MONITORS_KEY)).unwrap();
        let value = Variant::Array(VariantType::new("a{sv}").unwrap(), vec![rule.to_entry()]);
        assert_eq!(list.validate(&value), Ok(()));
    }

    #[test]
    fn an_outputs_later_entry_replaces_only_the_fields_it_sets() {
        // HyperWM merges an output's entries field by field (its docs/CONFIG.md, the list `monitors`): the HDR fields
        // and the kept ones too, not only the fields of the page's first build.
        let mut known = MonitorRule {
            output: "DP-1".into(),
            cm: Some("hdr".into()),
            max_luminance: Some(900),
            sdr_min_luminance: Some(0.0003),
            other: vec![("kiosk".to_owned(), Variant::Boolean(false))],
            ..MonitorRule::default()
        };
        let later = MonitorRule {
            output: "DP-1".into(),
            sdr_eotf: Some("auto".into()),
            max_luminance: Some(-1),
            supports_wide_color: Some(1),
            other: vec![
                ("kiosk".to_owned(), Variant::Boolean(true)),
                ("kiosk_exec".to_owned(), Variant::String("clock".into())),
            ],
            ..MonitorRule::default()
        };
        merge_rule(&mut known, later);
        assert_eq!(known.cm.as_deref(), Some("hdr"));
        assert_eq!(known.sdr_eotf.as_deref(), Some("auto"));
        assert_eq!(known.max_luminance, Some(-1));
        assert_eq!(known.supports_wide_color, Some(1));
        assert_eq!(known.sdr_min_luminance, Some(0.0003));
        assert_eq!(
            known.other,
            vec![
                ("kiosk".to_owned(), Variant::Boolean(true)),
                ("kiosk_exec".to_owned(), Variant::String("clock".into())),
            ]
        );
    }

    #[test]
    fn the_defaults_of_the_monitor_fields_are_hyperwms() {
        // The luminance overrides take the EDID's values by default (-1), the support overrides follow the EDID (0),
        // and the SDR transfer function is HyperWM's `default`; each in the field's type.
        assert_eq!(
            monitor_field_default("max_luminance"),
            Some(Variant::Int64(-1))
        );
        assert_eq!(
            monitor_field_default("max_avg_luminance"),
            Some(Variant::Int64(-1))
        );
        assert_eq!(
            monitor_field_default("min_luminance"),
            Some(Variant::Double(-1.0))
        );
        assert_eq!(
            monitor_field_default("supports_hdr"),
            Some(Variant::Int64(0))
        );
        assert_eq!(
            monitor_field_default("supports_wide_color"),
            Some(Variant::Int64(0))
        );
        assert_eq!(
            monitor_field_default("sdr_eotf"),
            Some(Variant::String("default".into()))
        );
        assert!(matches!(
            monitor_field_default("sdr_min_luminance"),
            Some(Variant::Double(_))
        ));
        assert!(matches!(
            monitor_field_default("sdr_max_luminance"),
            Some(Variant::Int64(_))
        ));
        // The output is required, and an unknown field has none.
        assert_eq!(monitor_field_default("output"), None);
        assert_eq!(monitor_field_default("no_such_field"), None);
    }

    #[test]
    fn a_monitor_rule_from_hyperwms_reply() {
        let json = r#"[{"id":0,"name":"DP-1","description":"d","make":"m","model":"x","serial":"s","width":2560,
            "height":1440,"physicalWidth":600,"physicalHeight":340,"refreshRate":143.97,"x":0,"y":0,
            "activeWorkspace":{"address":"1","id":1,"type":"normal","name":"1"},
            "specialWorkspace":{"address":"","type":"","name":""},"reserved":[0,0,0,0],
            "scale":1.25,"transform":1,"focused":true,"dpmsStatus":true,"vrr":false,"solitary":"0",
            "solitaryBlockedBy":null,"activelyTearing":false,"tearingBlockedBy":null,"directScanoutTo":"0",
            "directScanoutBlockedBy":null,"disabled":false,"currentFormat":"XRGB2101010","mirrorOf":"none",
            "availableModes":["2560x1440@143.97Hz"],"colorManagementPreset":"srgb","sdrBrightness":1.0,
            "sdrSaturation":1.0,"sdrMinLuminance":0.2,"sdrMaxLuminance":80.0,"hardwareCursorsInUse":true,
            "hardwareDetails":{"backend":"drm","hdr":false,"chroma":false,"bt2020":false,"vrrCapable":true}}]"#;
        let monitors: Vec<Monitor> = serde_json::from_str(json).unwrap();
        let rule = MonitorRule::from_monitor(&monitors[0]);
        assert_eq!(rule.mode.as_deref(), Some("2560x1440@143.97"));
        assert_eq!(rule.scale.as_deref(), Some("1.25"));
        assert_eq!(rule.transform, Some(1));
        assert_eq!(rule.bitdepth, Some(10));
        // The live preset is the resolved one; the stored rule's preset is what counts.
        assert_eq!(rule.cm, None);
        assert_eq!(rule.vrr, Some(0));
    }

    #[test]
    fn live_values_convert_to_the_options_types() {
        let value = |json: &str| OptionValue::parse_reply(json).unwrap();
        assert_eq!(
            live_value(
                &options::INPUT_KB_LAYOUT,
                &value(r#"{"option":"input:kb_layout","str":"pl","set":true}"#)
            ),
            Some(Variant::String("pl".into()))
        );
        assert_eq!(
            live_value(
                &options::INPUT_KB_VARIANT,
                &value(r#"{"option":"input:kb_variant","str":"","set":false}"#)
            ),
            Some(Variant::String(EMPTY_MARKER.into()))
        );
        assert_eq!(
            live_value(
                &options::INPUT_REPEAT_DELAY,
                &value(r#"{"option":"input:repeat_delay","int":300,"set":true}"#)
            ),
            Some(Variant::Int64(300))
        );
        assert_eq!(
            live_value(
                &options::INPUT_SENSITIVITY,
                &value(r#"{"option":"input:sensitivity","float":-0.5,"set":true}"#)
            ),
            Some(Variant::Double(-0.5))
        );
        assert_eq!(
            live_value(
                &options::INPUT_TOUCHPAD_TAP_TO_CLICK,
                &value(r#"{"option":"input:touchpad:tap-to-click","int":0,"set":false}"#)
            ),
            Some(Variant::Boolean(false))
        );
        // misc:vrr is an integer in HyperWM: the nick at that position.
        assert_eq!(
            live_value(
                &options::MISC_VRR,
                &value(r#"{"option":"misc:vrr","int":2,"set":true}"#)
            ),
            Some(Variant::String("fullscreen".into()))
        );
        // Out of range: none.
        assert_eq!(
            live_value(
                &options::INPUT_REPEAT_DELAY,
                &value(r#"{"option":"input:repeat_delay","int":9000,"set":true}"#)
            ),
            None
        );
    }

    /// The helper on a fake HyperWM with an event loop.
    fn helper(
        fake: &FakeHyperwm,
        store: Option<Rc<Store>>,
        effects: Vec<LiveEffect>,
    ) -> (hypertk::core::EventLoop, Rc<CompositorSync>) {
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let dir = testing::tmp_dir("settings-helper");
        let mut config = ServiceConfig::headless(&dir);
        config.hyperwm = Some(fake.paths.clone());
        let services = crate::services::Services::new(config, Some(event_loop.clone()));
        let sync = CompositorSync::start(
            &services,
            store,
            vec![&options::INPUT_KB_LAYOUT, &options::INPUT_REPEAT_DELAY],
            effects,
            None,
        );
        (event_loop, sync)
    }

    /// The requests that are not reads (`j/…`): what a settings write must not cause.
    fn commands(fake: &FakeHyperwm) -> Vec<String> {
        fake.requests()
            .into_iter()
            .filter(|request| !request.starts_with("j/"))
            .collect()
    }

    /// Runs the loop for a while (requests a write would cause have time to arrive).
    fn settle(event_loop: &hypertk::core::EventLoop) {
        let deadline = std::time::Instant::now() + Duration::from_millis(300);
        let _ = testing::dispatch_until(event_loop, Duration::from_millis(300), || {
            std::time::Instant::now() >= deadline
        });
    }

    /// Collects what the helper reports in [`CompositorSync::errors`].
    fn collect_errors(sync: &CompositorSync) -> Rc<RefCell<Vec<String>>> {
        let seen: Rc<RefCell<Vec<String>>> = Rc::default();
        {
            let seen = seen.clone();
            sync.errors()
                .connect(move |text| seen.borrow_mut().push(text.clone()))
                .detach();
        }
        seen
    }

    #[test]
    fn a_monitor_rule_becomes_the_classic_line_keyword_monitor_takes() {
        // HyperWM's docs/KEYWORD.md section 9: `name, mode, position, scale[, key, value]...`, `name, disable`.
        let rule = MonitorRule {
            output: "DP-1".into(),
            mode: Some("2560x1440@143.972".into()),
            position: Some("0x0".into()),
            scale: Some("1.25".into()),
            transform: Some(1),
            vrr: Some(-1),
            bitdepth: Some(10),
            cm: Some("hdr".into()),
            sdrbrightness: Some(1.2),
            sdrsaturation: Some(1.0),
            disabled: Some(false),
            mirror: Some(String::new()),
            ..MonitorRule::default()
        };
        assert_eq!(
            rule.keyword_text(),
            "DP-1, 2560x1440@143.972, 0x0, 1.25, transform, 1, bitdepth, 10, cm, hdr, sdrbrightness, 1.2, \
             sdrsaturation, 1, vrr, -1"
        );
        // A preview keeps the HDR overrides of the stored rule; an ICC path with a comma cannot be written in the
        // classic form, and the fields the page does not model are not previewed.
        let hdr = MonitorRule {
            sdr_eotf: Some("gamma22".into()),
            icc: Some("/profiles/a,b.icc".into()),
            supports_hdr: Some(1),
            sdr_max_luminance: Some(203),
            sdr_min_luminance: Some(0.0),
            max_luminance: Some(1040),
            other: vec![("kiosk".to_owned(), Variant::Boolean(false))],
            ..rule.clone()
        };
        assert!(
            hdr.keyword_text().ends_with(
                "vrr, -1, sdr_eotf, gamma22, supports_hdr, 1, sdr_min_luminance, 0, sdr_max_luminance, 203, \
                 max_luminance, 1040"
            ),
            "{}",
            hdr.keyword_text()
        );
        // The fractional luminances keep their full precision, and "from the EDID" is -1.
        let precise = MonitorRule {
            output: "DP-1".into(),
            sdr_min_luminance: Some(0.00012345),
            min_luminance: Some(-1.0),
            ..MonitorRule::default()
        };
        assert_eq!(
            precise.keyword_text(),
            "DP-1, preferred, auto, auto, sdr_min_luminance, 0.00012345, min_luminance, -1"
        );
        let mirrored = MonitorRule {
            output: "HDMI-A-1".into(),
            mirror: Some("DP-1".into()),
            ..MonitorRule::default()
        };
        assert_eq!(
            mirrored.keyword_text(),
            "HDMI-A-1, preferred, auto, auto, mirror, DP-1"
        );
        let off = MonitorRule {
            output: "DP-2".into(),
            mode: Some("1920x1080@60".into()),
            disabled: Some(true),
            ..MonitorRule::default()
        };
        assert_eq!(off.keyword_text(), "DP-2, disable");
    }

    #[test]
    fn a_preview_goes_through_keyword_and_its_revert_through_keyword_reset() {
        let fake = FakeHyperwm::start();
        let (event_loop, sync) = helper(&fake, Some(testing::gnome_store()), Vec::new());
        let stored = MonitorRule {
            output: "DP-1".into(),
            mode: Some("2560x1440@60".into()),
            ..MonitorRule::default()
        };
        sync.set_monitor_rule(&stored).unwrap();
        let candidate = MonitorRule {
            output: "DP-1".into(),
            mode: Some("1920x1080@60".into()),
            position: Some("0x0".into()),
            scale: Some("1".into()),
            ..MonitorRule::default()
        };
        let answers: Rc<RefCell<Vec<Result<String, String>>>> = Rc::default();
        let record = |answers: &Rc<RefCell<Vec<Result<String, String>>>>| {
            let answers = answers.clone();
            move |result| answers.borrow_mut().push(result)
        };
        sync.preview_monitor_rule(&candidate, record(&answers))
            .unwrap();
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(10),
            || answers.borrow().len() == 1
        ));
        assert_eq!(answers.borrow()[0], Ok("ok".to_owned()));
        assert_eq!(sync.previewed_rule("DP-1"), Some(candidate.clone()));
        // Nothing is stored: the store keeps the rule it had.
        assert_eq!(sync.monitor_rules().get_untracked(), vec![stored.clone()]);
        sync.revert_monitor_preview("DP-1", record(&answers))
            .unwrap();
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(10),
            || answers.borrow().len() == 2
        ));
        assert_eq!(answers.borrow()[1], Ok("ok".to_owned()));
        assert_eq!(sync.previewed_rule("DP-1"), None);
        assert_eq!(
            commands(&fake),
            [
                "keyword monitor DP-1, 1920x1080@60, 0x0, 1",
                "keyword reset monitor DP-1"
            ]
        );
        assert_eq!(sync.monitor_rules().get_untracked(), vec![stored.clone()]);
        // A refusal reaches the caller with HyperWM's text; an output name that is no word is refused here.
        fake.reply(
            "keyword monitor DP-1, 1920x1080@60, 0x0, 1",
            "monitor: invalid mode",
        );
        sync.preview_monitor_rule(&candidate, record(&answers))
            .unwrap();
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(10),
            || answers.borrow().len() == 3
        ));
        assert_eq!(answers.borrow()[2], Err("monitor: invalid mode".to_owned()));
        // HyperWM never applied the refused candidate, so there is no preview to revert.
        assert_eq!(sync.previewed_rule("DP-1"), None);
        assert!(sync.revert_monitor_preview("", |_| {}).is_err());
        assert!(sync.revert_monitor_preview("DP-1 x", |_| {}).is_err());
        // Storing the rule (the confirmation) ends the preview: HyperWM drops the run-time entries of a list its
        // files change (KEYWORD.md section 3), so nothing is left to revert.
        sync.set_monitor_rule(&candidate).unwrap();
        assert_eq!(sync.previewed_rule("DP-1"), None);
        // The application's end reverts what is still previewed, waiting for the answer.
        sync.preview_monitor_rule(
            &MonitorRule {
                output: "DP-2".into(),
                ..MonitorRule::default()
            },
            |_| {},
        )
        .unwrap();
        sync.end_previews();
        assert!(
            fake.requests()
                .iter()
                .any(|request| request == "keyword reset monitor DP-2")
        );
        assert_eq!(sync.previewed_rule("DP-2"), None);
        assert!(
            sync.history()
                .iter()
                .any(|(request, answer)| request == "keyword reset monitor DP-2" && answer == "ok")
        );
    }

    #[test]
    fn the_cursor_and_icon_effects_compute_their_requests() {
        let effects = builtin_effects();
        fn values(
            theme: Option<&'static str>,
            size: Option<i32>,
        ) -> impl Fn(&KeyRef) -> Option<Variant> {
            move |key: &KeyRef| match key.name() {
                "cursor-theme" | "icon-theme" => theme.map(|t| Variant::String(t.to_owned())),
                "cursor-size" => size.map(Variant::Int32),
                _ => None,
            }
        }
        let get = values(Some("Adwaita"), Some(32));
        assert_eq!(
            (effects[0].apply)(&EffectInput { get: &get }),
            vec![CompositorRequest::Raw("setcursor Adwaita 32".into())]
        );
        assert_eq!(
            (effects[1].apply)(&EffectInput { get: &get }),
            vec![CompositorRequest::Host(HostEffect::IconTheme(
                "Adwaita".into()
            ))]
        );
        // An empty theme: the session's, at the size.
        let get = values(Some(""), Some(32));
        assert_eq!(
            (effects[0].apply)(&EffectInput { get: &get }),
            vec![CompositorRequest::Raw("setcursor 32".into())]
        );
        let get = values(Some("Adwaita"), Some(0));
        assert!((effects[0].apply)(&EffectInput { get: &get }).is_empty());
        assert_eq!(
            request_text(&CompositorRequest::Raw("setcursor 24".into())).as_deref(),
            Some("setcursor 24")
        );
        assert_eq!(
            request_text(&CompositorRequest::Host(HostEffect::IconTheme("x".into()))),
            None
        );
    }

    fn entry_of(fields: Vec<(&str, Variant)>) -> Variant {
        super::dict_entry(fields)
    }

    #[test]
    fn a_devices_enabled_field_is_decided_by_its_last_entry_that_sets_it() {
        let entry = |name: &str, enabled: Option<bool>| {
            let mut fields = vec![("name", Variant::String(name.into()))];
            if let Some(enabled) = enabled {
                fields.push(("enabled", Variant::Boolean(enabled)));
            }
            entry_of(fields)
        };
        let entries = vec![
            entry("pad", Some(false)),
            entry("pad", None),
            entry("other", Some(false)),
        ];
        assert!(!device_enabled(&entries, "pad"));
        assert!(!device_enabled(&entries, "other"));
        assert!(device_enabled(&entries, "unknown"));
        let entries = vec![entry("pad", Some(false)), entry("pad", Some(true))];
        assert!(device_enabled(&entries, "pad"));
        // Removing the field keeps an entry with other fields, drops one with only the name.
        let with_speed = entry_of(vec![
            ("name", Variant::String("pad".into())),
            ("enabled", Variant::Boolean(false)),
            ("sensitivity", Variant::Double(0.2)),
        ]);
        assert_eq!(
            without_enabled(&with_speed, "pad"),
            Some(entry_of(vec![
                ("name", Variant::String("pad".into())),
                ("sensitivity", Variant::Double(0.2)),
            ]))
        );
        assert_eq!(without_enabled(&entry("pad", Some(false)), "pad"), None);
        assert_eq!(
            without_enabled(&entry("other", Some(false)), "pad"),
            Some(entry("other", Some(false)))
        );
    }

    #[test]
    fn a_row_shows_the_files_value_then_the_live_value_then_the_default_and_writes_hyperwm_lua() {
        let desk = LuaDesk::new("settings-helper-row", false);
        let fake = FakeHyperwm::start();
        fake.reply(
            "j/getoption input:kb_layout",
            r#"{"option": "input:kb_layout", "str": "de", "set": true}"#,
        );
        FakeReports::new(&desk).serve(&fake);
        let store = desk.store_with_hyperwm(&fake);
        let (event_loop, sync) = helper(&fake, Some(store.clone()), Vec::new());
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { sync.connected().get_untracked() }
        ));
        let row = sync.bind(&store, &options::INPUT_KB_LAYOUT);
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { row.get() == Variant::String("de".into()) }
        ));
        assert!(!row.is_set().get_untracked());
        assert!(row.writable().get_untracked());
        // A write goes into the main file; HyperWM reloads by itself, the helper sends nothing.
        row.set(Variant::String("fr".into())).expect("written");
        let main = desk.read("hyperwm.lua");
        assert!(main.contains("kb_layout = \"fr\""), "{main}");
        assert_eq!(
            row.get(),
            Variant::String("fr".into()),
            "shown until HyperWM reports"
        );
        settle(&event_loop);
        assert!(commands(&fake).is_empty(), "{:?}", commands(&fake));
        // HyperWM's reload reports where the value is set now.
        FakeReports::new(&desk)
            .option(
                "input.kb_layout",
                Value::Str("fr".into()),
                FakeReports::origin(
                    Some(&desk.config().join("hyperwm.lua")),
                    Some(1),
                    LayerKind::Main,
                ),
                Vec::new(),
            )
            .serve(&fake);
        fake.event("configreloaded>>");
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { row.is_set().get_untracked() }
        ));
        assert_eq!(row.get(), Variant::String("fr".into()));
    }

    #[test]
    fn an_hdr_row_shows_the_packaged_default_until_a_file_sets_it_and_a_reset_returns_to_it() {
        // HyperDE's packaged defaults rank under every file of the user's: the Displays page's HDR row shows their
        // value while no file of the user's sets the option (HyperWM's built-in default is only the descriptor's), a
        // write goes into the main file, and a reset removes it, so that the packaged value shows again after
        // HyperWM's reload (docs/SETTINGS.md section 7.4). The packaged value here is a sample.
        let desk = LuaDesk::new("settings-helper-hdr-default", false);
        let fake = FakeHyperwm::start();
        let packaged = FakeReports::origin(
            Some(&desk.locations.defaults_dir.join("hyperde/hyperwm.lua")),
            Some(3),
            LayerKind::Defaults,
        );
        let sample = || Value::Str("clamp".into());
        FakeReports::new(&desk)
            .option("render.cm_tonemap", sample(), packaged.clone(), Vec::new())
            .serve(&fake);
        let store = desk.store_with_hyperwm(&fake);
        let (event_loop, sync) = helper(&fake, Some(store.clone()), Vec::new());
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { sync.connected().get_untracked() }
        ));
        let row = sync.bind(&store, &options::RENDER_CM_TONEMAP);
        assert_eq!(
            options::RENDER_CM_TONEMAP.key_info().default,
            Variant::String("bt2390".into()),
            "HyperWM's built-in default"
        );
        assert_eq!(row.get(), Variant::String("clamp".into()));
        assert!(!row.is_set().get_untracked());
        assert!(row.writable().get_untracked());
        // A write goes into the main file.
        row.set(Variant::String("off".into())).expect("written");
        let main_text = desk.read("hyperwm.lua");
        assert!(main_text.contains("cm_tonemap = \"off\""), "{main_text}");
        // HyperWM reports the main file's value over the packaged one.
        let main = desk.config().join("hyperwm.lua");
        FakeReports::new(&desk)
            .option(
                "render.cm_tonemap",
                Value::Str("off".into()),
                FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
                vec![(sample(), packaged.clone())],
            )
            .serve(&fake);
        fake.event("configreloaded>>");
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { row.is_set().get_untracked() }
        ));
        assert_eq!(row.get(), Variant::String("off".into()));
        // A reset removes the user's value; the packaged one shows again once HyperWM has reloaded.
        row.reset().expect("reset");
        let main_text = desk.read("hyperwm.lua");
        assert!(!main_text.contains("cm_tonemap"), "{main_text}");
        FakeReports::new(&desk)
            .option("render.cm_tonemap", sample(), packaged, Vec::new())
            .serve(&fake);
        fake.event("configreloaded>>");
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { !row.is_set().get_untracked() }
        ));
        assert_eq!(row.get(), Variant::String("clamp".into()));
        assert!(commands(&fake).is_empty(), "{:?}", commands(&fake));
    }

    #[test]
    fn a_refused_write_is_reported_as_not_applied_with_the_written_line() {
        let desk = LuaDesk::new("settings-helper-refused", false);
        let fake = FakeHyperwm::start();
        FakeReports::new(&desk).serve(&fake);
        let store = desk.store_with_hyperwm(&fake);
        let (event_loop, sync) = helper(&fake, Some(store.clone()), Vec::new());
        let errors = collect_errors(&sync);
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { sync.connected().get_untracked() }
        ));
        sync.set_option(
            Some(&store),
            &options::INPUT_REPEAT_DELAY,
            Variant::Int64(400),
        )
        .expect("written");
        let main = desk.config().join("hyperwm.lua");
        let mut reports = FakeReports::new(&desk);
        reports.errors = vec![
            format!(
                "{}:1: error setting 'input.repeat_delay': bad value",
                main.display()
            ),
            "/elsewhere/hyperwm.lua.d/x.lua:3: unknown config key 'x.y'".to_owned(),
        ];
        reports.serve(&fake);
        fake.event("configreloaded>>");
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || { !errors.borrow().is_empty() }
        ));
        assert_eq!(
            *errors.borrow(),
            vec![format!(
                "Not applied: {}:1: error setting 'input.repeat_delay': bad value",
                main.display()
            )]
        );
    }

    #[test]
    fn a_device_is_switched_off_by_an_entry_in_the_main_file() {
        let desk = LuaDesk::new("settings-helper-device", false);
        let fake = FakeHyperwm::start();
        FakeReports::new(&desk).serve(&fake);
        let store = desk.store_with_hyperwm(&fake);
        let (_event_loop, sync) = helper(&fake, Some(store.clone()), Vec::new());
        sync.set_device_enabled("touchpad", false).expect("written");
        let main = desk.read("hyperwm.lua");
        assert!(main.contains("hyperwm.device"), "{main}");
        assert!(main.contains("enabled = false"), "{main}");
        assert!(main.contains("name = \"touchpad\""), "{main}");
        assert!(!device_enabled(
            &sync.device_entries().get_untracked(),
            "touchpad"
        ));
    }

    #[test]
    fn a_monitor_rule_is_stored_as_a_monitor_call_keeping_other_outputs() {
        let desk = LuaDesk::new("settings-helper-monitor", false);
        let main = desk.write(
            "hyperwm.lua",
            "hyperwm.monitor{ output = \"DP-1\", scale = \"2\" }\nhyperwm.monitor{ output = \"HDMI-A-1\", mode = \"preferred\" }\n",
        );
        let fake = FakeHyperwm::start();
        FakeReports::new(&desk)
            .entry(
                "monitors",
                &[
                    ("output", Value::Str("DP-1".into())),
                    ("scale", Value::Str("2".into())),
                ],
                Some(&[("output", "DP-1")]),
                FakeReports::origin(Some(&main), Some(1), LayerKind::Main),
            )
            .entry(
                "monitors",
                &[
                    ("output", Value::Str("HDMI-A-1".into())),
                    ("mode", Value::Str("preferred".into())),
                ],
                Some(&[("output", "HDMI-A-1")]),
                FakeReports::origin(Some(&main), Some(2), LayerKind::Main),
            )
            .serve(&fake);
        let store = desk.store_with_hyperwm(&fake);
        let (_event_loop, sync) = helper(&fake, Some(store.clone()), Vec::new());
        assert_eq!(sync.monitor_rules().get_untracked().len(), 2);
        let mut rule = sync.monitor_rules().get_untracked()[0].clone();
        rule.scale = Some("1.5".into());
        sync.set_monitor_rule(&rule).expect("written");
        let text = desk.read("hyperwm.lua");
        assert!(text.contains("HDMI-A-1"), "{text}");
        assert!(text.contains("scale = \"1.5\""), "{text}");
        assert!(!text.contains("scale = \"2\""), "{text}");
        assert_eq!(text.matches("hyperwm.monitor").count(), 2, "{text}");
    }

    #[test]
    fn without_a_compositor_the_helper_is_idle() {
        let dir = testing::tmp_dir("settings-idle-helper");
        let services = crate::services::Services::new(ServiceConfig::headless(&dir), None);
        let sync = CompositorSync::start(
            &services,
            None,
            vec![&options::INPUT_KB_LAYOUT],
            Vec::new(),
            None,
        );
        assert!(!sync.connected().get_untracked());
        assert_eq!(sync.live(&options::INPUT_KB_LAYOUT).get_untracked(), None);
        let answered: Rc<RefCell<Option<Result<String, String>>>> = Rc::default();
        {
            let answered = answered.clone();
            sync.request(
                CompositorRequest::Raw("setcursor 24".into()),
                move |result| *answered.borrow_mut() = Some(result),
            );
        }
        assert_eq!(*answered.borrow(), Some(Err("no compositor".into())));
        assert!(sync.reapply_commands().is_empty());
    }

    #[test]
    fn the_windows_rounding_is_read_at_start_and_followed_through_reloads() {
        let fake = FakeHyperwm::start();
        let option = |value: i64| {
            format!(r#"{{"option": "decoration:rounding", "int": {value}, "set": true}}"#)
        };
        fake.reply("j/getoption decoration:rounding", &option(16));
        let (event_loop, sync) = helper(&fake, None, Vec::new());
        let rounding = sync.rounding();
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || rounding.get_untracked() == 16.0
        ));
        fake.reply("j/getoption decoration:rounding", &option(0));
        fake.event("configreloaded>>");
        assert!(testing::dispatch_until(
            &event_loop,
            Duration::from_secs(5),
            || rounding.get_untracked() == 0.0
        ));
    }

    #[test]
    fn without_a_compositor_the_rounding_is_unknown() {
        let sync = CompositorSync::start(
            &crate::services::Services::new(
                ServiceConfig::headless(&testing::tmp_dir("settings-no-rounding")),
                None,
            ),
            None,
            Vec::new(),
            Vec::new(),
            None,
        );
        assert_eq!(sync.rounding().get_untracked(), hypertk::shape::UNKNOWN);
    }
}
