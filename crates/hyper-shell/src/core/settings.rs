// Ported from hyper-shell (Apache-2.0):
//   Core/Settings.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the settings are the keys of the GSettings schema org.hyperde.shell (data/org.hyperde.shell.gschema.xml) in
// dconf instead of settings.json; settings.json is migrated once (`migrate_settings_json`). `homeItems` and
// `quickSettings` are JSON text props; the nested objects nightLight, screenEffects, keepAwake, screenRecord and
// diskUsage are typed keys (docs/SHELL.md, "Settings"). `ready` is false only when dconf cannot be opened (the QML's
// settings with a file that cannot be read).
//
// Owner: next-core in fleet 3 (docs/NEXT-PORT.md); `keyboard_modes` (key `keyboard-modes`) was added by the P4 contract
// (docs/SHELL-P4.md), which applied NEXT-PORT.md's R3 with it.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use hyper_shell_logic::core::{night_light, recording, screen_shader};
use hyper_shell_logic::js;
use hypertk::dconf::migrate::{MigrationReport, MigrationSources, OldSetting};
use hypertk::dconf::schema::{CompiledSchemas, compile, parse_schema_xml};
use hypertk::dconf::{Change, Client, Schema, SchemaError, SettingsError};
use hypertk::gvariant::{FromVariant, ToVariant, Variant, VariantType};
use hypertk::reactive::Subscription;
use hypertk::{App, Prop, Setting};
use serde_json::Value;

use crate::context::DevHooks;
use crate::ipc::js_json;

#[cfg(test)]
pub(crate) mod testing;

/// The schema's id.
pub const SCHEMA_ID: &str = "org.hyperde.shell";
/// The schema's dconf path.
pub const SCHEMA_PATH: &str = "/org/hyperde/shell/";
/// The schema, embedded in the binary; the shell compiles it in memory at startup (`Settings::schema`).
pub const SCHEMA_XML: &str = include_str!("../../../../data/org.hyperde.shell.gschema.xml");
/// The key that marks the one-time migration of settings.json (a full dconf path).
pub const MIGRATION_MARKER: &str = "/org/hyperde/shell/settings-json-migrated";

/// What `Setting::with_watcher` takes as the change source: the schema's dconf directory and a handler, returning
/// what keeps the watch (`App::watch_dconf`, or a test's own client).
pub type Watcher = Rc<dyn Fn(&str, Rc<dyn Fn(&Change)>) -> Subscription>;

/// `displays`: per output, its properties (`"diagonal"`: a double), `a{sa{sv}}`.
pub type Displays = BTreeMap<String, BTreeMap<String, Variant>>;

/// Where the floating keyboard stands on an output: `(x, y)` in dp from the work area's top-left corner, `(dd)`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KeyboardPosition {
    pub x: f64,
    pub y: f64,
}

impl ToVariant for KeyboardPosition {
    fn static_type() -> VariantType {
        VariantType::new("(dd)").expect("(dd) is a valid type")
    }

    fn to_variant(&self) -> Variant {
        Variant::Tuple(vec![Variant::Double(self.x), Variant::Double(self.y)])
    }
}

impl FromVariant for KeyboardPosition {
    fn from_variant(variant: &Variant) -> Option<Self> {
        match variant {
            Variant::Tuple(items) => match items.as_slice() {
                [Variant::Double(x), Variant::Double(y)] => Some(KeyboardPosition { x: *x, y: *y }),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The user's settings (`Settings`): one prop per key of org.hyperde.shell, read from dconf and written back when set
/// (hypertk's `Setting`). The comments name the settings.json member each key comes from.
#[allow(
    dead_code,
    reason = "every key of the schema is a prop; later phases read the ones P1 does not"
)]
pub struct Settings {
    /// `ready`: the settings are known (dconf was read). False only when dconf could not be opened; until then every
    /// prop holds its default, and nothing should be decided on their account.
    pub ready: Prop<bool>,
    /// `wallpaper`.
    pub wallpaper: Prop<String>,
    /// `drawWallpaper`.
    pub draw_wallpaper: Prop<bool>,
    /// `seedColor` ("#rrggbb").
    pub seed_color: Prop<String>,
    /// `darkMode`.
    pub dark_mode: Prop<bool>,
    /// `colorScheme`: "scheme-tonal-spot", "scheme-expressive", ...
    pub color_scheme: Prop<String>,
    /// `pinnedApps`: the dock's legacy pins (DockDefaults writes them, HomeItems takes them into the dock).
    pub pinned_apps: Prop<Vec<String>>,
    /// `homeItems`: the JSON text of the model (only HomeItems writes it).
    pub home_items: Prop<String>,
    /// `dockDefaultsApplied`.
    pub dock_defaults_applied: Prop<bool>,
    /// `displaySize`.
    pub display_size: Prop<f64>,
    /// `frameScale`.
    pub frame_scale: Prop<f64>,
    /// `displays`.
    pub displays: Prop<Displays>,
    /// `appsLaunched`: ms since the epoch per app id and "folder:<id>".
    pub apps_launched: Prop<BTreeMap<String, i64>>,
    /// `doNotDisturb`.
    pub do_not_disturb: Prop<bool>,
    /// `keyboardPositions`.
    pub keyboard_positions: Prop<BTreeMap<String, KeyboardPosition>>,
    /// `keyboardModes`: per output, "docked" or "floating" (the desktop keyboard; docked when absent).
    pub keyboard_modes: Prop<BTreeMap<String, String>>,
    /// `quickSettings`: the JSON text of the layout.
    pub quick_settings: Prop<String>,
    /// `nightLight.on`.
    pub night_light: Prop<bool>,
    /// `nightLight.temperature`.
    pub night_light_temperature: Prop<u32>,
    /// `nightLight.schedule`: "manual" or "custom".
    pub night_light_schedule: Prop<String>,
    /// `nightLight.start` ("HH:MM").
    pub night_light_start: Prop<String>,
    /// `nightLight.end` ("HH:MM").
    pub night_light_end: Prop<String>,
    /// `screenEffects.invert`.
    pub invert_colors: Prop<bool>,
    /// `screenEffects.correction`: "none", "deuteranomaly", "protanomaly", "tritanomaly" or "grayscale".
    pub color_correction: Prop<String>,
    /// `screenEffects.lastCorrection`.
    pub last_color_correction: Prop<String>,
    /// `screenEffects.extraDim`.
    pub extra_dim: Prop<bool>,
    /// `screenEffects.extraDimIntensity`.
    pub extra_dim_intensity: Prop<f64>,
    /// `keepAwake.on`.
    pub keep_awake: Prop<bool>,
    /// `keepAwake.until` (ms since the epoch, 0: until turned off).
    pub keep_awake_until: Prop<i64>,
    /// `recentColors`.
    pub recent_colors: Prop<Vec<String>>,
    /// `screenRecord.audio`: "none", "device" or "microphone".
    pub screen_record_audio: Prop<String>,
    /// `diskUsage.mount`.
    pub disk_usage_mount: Prop<String>,
    /// The `Setting`s that bind the props to their keys (empty in memory).
    bindings: Vec<Box<dyn Any>>,
}

/// Where the props of [`Settings`] come from: the schema's defaults kept in memory, or dconf keys.
trait PropSource {
    fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &mut self,
        key: &str,
    ) -> Result<Prop<T>, SettingsError>;
}

/// Every prop at its key's default.
struct Defaults {
    schema: Schema,
}

impl PropSource for Defaults {
    fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &mut self,
        key: &str,
    ) -> Result<Prop<T>, SettingsError> {
        let default = self
            .schema
            .key(key)
            .map(|key| key.default.clone())
            .ok_or_else(|| SettingsError::Invalid(format!("no key {key} in {SCHEMA_ID}")))?;
        T::from_variant(&default)
            .map(Prop::new)
            .ok_or_else(|| SettingsError::Invalid(format!("{key}'s default does not convert")))
    }
}

/// Whether `change` is the report of one of this client's own writes that failed: the dconf client gives such a change
/// `own` and an empty tag, while the tag of a write that succeeded is the writer's (never empty).
fn is_failed_write(change: &Change) -> bool {
    change.own && change.tag.is_empty()
}

/// Every prop bound to its key.
struct Bound {
    dconf: Rc<hypertk::dconf::Settings>,
    watcher: Watcher,
    bindings: Vec<Box<dyn Any>>,
}

impl PropSource for Bound {
    fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &mut self,
        key: &str,
    ) -> Result<Prop<T>, SettingsError> {
        let watcher = self.watcher.clone();
        let setting: Setting<T> =
            Setting::with_watcher(self.dconf.clone(), key, move |dir, handler| {
                // The dconf client reports a write that failed (no writer service on the bus) as a change of the keys,
                // `own` and without a tag, after it dropped its overlay: the value would be put back. Settings.qml
                // keeps a value it cannot write in memory (its JsonAdapter); so do the props here. Putting it back
                // would also loop: DockDefaults' `dockDefaultsApplied` reverts, it decides again, writes the pins,
                // HomeItems migrates them again, and so on without end.
                let handler: Rc<dyn Fn(&Change)> = Rc::new(move |change: &Change| {
                    if !is_failed_write(change) {
                        handler(change);
                    }
                });
                watcher(dir, handler)
            })?;
        let prop = setting.prop().clone();
        self.bindings.push(Box::new(setting));
        Ok(prop)
    }
}

thread_local! {
    /// The compiled schema (compiled once per thread).
    static SCHEMA: Result<Schema, SchemaError> = compile_schema();
}

fn compile_schema() -> Result<Schema, SchemaError> {
    let file_name = "org.hyperde.shell.gschema.xml";
    let file = parse_schema_xml(SCHEMA_XML, file_name)?;
    let compiled = compile(&[file])?;
    let schemas = CompiledSchemas::from_bytes(compiled).map_err(|error| SchemaError {
        file: file_name.to_owned(),
        message: error.to_string(),
    })?;
    schemas.schema(SCHEMA_ID).ok_or_else(|| SchemaError {
        file: file_name.to_owned(),
        message: format!("no schema {SCHEMA_ID}"),
    })
}

#[allow(
    dead_code,
    reason = "every key of the schema is a prop; later phases read the ones P1 does not"
)]
impl Settings {
    /// The props from `source`, in the order of the keys.
    fn build(source: &mut impl PropSource, ready: bool) -> Result<Settings, SettingsError> {
        let settings = Settings {
            ready: Prop::new(ready),
            wallpaper: source.prop("wallpaper")?,
            draw_wallpaper: source.prop("draw-wallpaper")?,
            seed_color: source.prop("seed-color")?,
            dark_mode: source.prop("dark-mode")?,
            color_scheme: source.prop("color-scheme")?,
            pinned_apps: source.prop("pinned-apps")?,
            home_items: source.prop("home-items")?,
            dock_defaults_applied: source.prop("dock-defaults-applied")?,
            display_size: source.prop("display-size")?,
            frame_scale: source.prop("frame-scale")?,
            displays: source.prop("displays")?,
            apps_launched: source.prop("apps-launched")?,
            do_not_disturb: source.prop("do-not-disturb")?,
            keyboard_positions: source.prop("keyboard-positions")?,
            keyboard_modes: source.prop("keyboard-modes")?,
            quick_settings: source.prop("quick-settings")?,
            night_light: source.prop("night-light")?,
            night_light_temperature: source.prop("night-light-temperature")?,
            night_light_schedule: source.prop("night-light-schedule")?,
            night_light_start: source.prop("night-light-start")?,
            night_light_end: source.prop("night-light-end")?,
            invert_colors: source.prop("invert-colors")?,
            color_correction: source.prop("color-correction")?,
            last_color_correction: source.prop("last-color-correction")?,
            extra_dim: source.prop("extra-dim")?,
            extra_dim_intensity: source.prop("extra-dim-intensity")?,
            keep_awake: source.prop("keep-awake")?,
            keep_awake_until: source.prop("keep-awake-until")?,
            recent_colors: source.prop("recent-colors")?,
            screen_record_audio: source.prop("screen-record-audio")?,
            disk_usage_mount: source.prop("disk-usage-mount")?,
            bindings: Vec::new(),
        };
        Ok(settings)
    }

    /// The embedded schema, compiled in memory (hypertk-dconf's `parse_schema_xml`, `compile`,
    /// `CompiledSchemas::from_bytes`).
    pub fn schema() -> Result<Schema, SchemaError> {
        SCHEMA.with(Clone::clone)
    }

    /// The settings of the session: migrates settings.json once (`migrate_settings_json` with the QML shell's
    /// locations), then binds every prop to its key on the app's dconf client (`App::dconf`, `App::watch_dconf`). When
    /// dconf cannot be opened: a warning and `in_memory(false)`.
    pub fn open(app: &App, hooks: &DevHooks) -> Rc<Settings> {
        let client = match app.dconf() {
            Ok(client) => client,
            Err(error) => {
                log::warn!("settings: dconf is not available: {error}");
                return Settings::in_memory(false);
            }
        };
        if let Some(config_home) = config_home(|name| std::env::var_os(name)) {
            run_migration(&client, &config_home, hooks.config_dir.as_deref());
        }
        let schema = match Settings::schema() {
            Ok(schema) => schema,
            Err(error) => {
                log::warn!("settings: dconf is not available: {error}");
                return Settings::in_memory(false);
            }
        };
        let dconf = match hypertk::dconf::Settings::new(client, schema, Some(SCHEMA_PATH)) {
            Ok(dconf) => Rc::new(dconf),
            Err(error) => {
                log::warn!("settings: dconf is not available: {error}");
                return Settings::in_memory(false);
            }
        };
        let watcher: Watcher = {
            let app = app.clone();
            Rc::new(move |dir: &str, handler: Rc<dyn Fn(&Change)>| {
                match app.watch_dconf(dir, move |change| handler(change)) {
                    Ok(subscription) => subscription,
                    Err(error) => {
                        log::warn!("settings: cannot watch {dir}: {error}");
                        Subscription::empty()
                    }
                }
            })
        };
        match Settings::bind(dconf, watcher) {
            Ok(settings) => settings,
            Err(error) => {
                log::warn!("settings: dconf is not available: {error}");
                Settings::in_memory(false)
            }
        }
    }

    /// Binds every prop to its key of `dconf` (a `hypertk::dconf::Settings` of [`Settings::schema`] at
    /// [`SCHEMA_PATH`]) with changes from `watcher`; `ready` is true.
    pub fn bind(
        dconf: Rc<hypertk::dconf::Settings>,
        watcher: Watcher,
    ) -> Result<Rc<Settings>, SettingsError> {
        let mut source = Bound {
            dconf,
            watcher,
            bindings: Vec::new(),
        };
        let mut settings = Settings::build(&mut source, true)?;
        settings.bindings = source.bindings;
        Ok(Rc::new(settings))
    }

    /// Every prop at its key's default, kept in memory only.
    pub fn in_memory(ready: bool) -> Rc<Settings> {
        let schema = Settings::schema().expect("the embedded schema compiles");
        let settings = Settings::build(&mut Defaults { schema }, ready)
            .expect("every key of the embedded schema converts to its prop");
        Rc::new(settings)
    }

    /// `Settings.displays?.[output]?.diagonal` (tracked); `None` when the output or the member is missing or not a
    /// number.
    pub fn display_diagonal(&self, output: &str) -> Option<f64> {
        self.displays.with(|displays| {
            displays
                .get(output)?
                .get("diagonal")
                .and_then(variant_number)
        })
    }

    /// `Settings.displays?.[output] ?? null` as the JSON value the QML reads (tracked): the output's properties as an
    /// object (numbers, booleans and strings; other values as their GVariant text).
    pub fn display(&self, output: &str) -> Option<Value> {
        self.displays.with(|displays| {
            let properties = displays.get(output)?;
            Some(Value::Object(
                properties
                    .iter()
                    .map(|(name, value)| (name.clone(), variant_to_json(value)))
                    .collect(),
            ))
        })
    }
}

/// A numeric variant's value (`d`, the integer types).
fn variant_number(variant: &Variant) -> Option<f64> {
    Some(match variant {
        Variant::Double(value) => *value,
        Variant::Byte(value) => f64::from(*value),
        Variant::Int16(value) => f64::from(*value),
        Variant::Uint16(value) => f64::from(*value),
        Variant::Int32(value) => f64::from(*value),
        Variant::Uint32(value) => f64::from(*value),
        Variant::Int64(value) => *value as f64,
        Variant::Uint64(value) => *value as f64,
        Variant::Variant(inner) => return variant_number(inner),
        _ => return None,
    })
}

/// A variant as the JSON value settings.json held.
fn variant_to_json(variant: &Variant) -> Value {
    match variant {
        Variant::Boolean(flag) => Value::Bool(*flag),
        Variant::String(text) => Value::String(text.clone()),
        Variant::Variant(inner) => variant_to_json(inner),
        other => match variant_number(other) {
            Some(number) => serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number),
            None => Value::String(other.print(false)),
        },
    }
}

/// `$XDG_CONFIG_HOME`, else `$HOME/.config` (the QML's `Quickshell.env("XDG_CONFIG_HOME") || HOME + "/.config"`);
/// `None` without either.
pub fn config_home(lookup: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    if let Some(dir) = lookup("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    lookup("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".config"))
}

/// The migration with its log lines.
fn run_migration(client: &Client, config_home: &Path, config_dir: Option<&Path>) {
    match migrate_settings_json(client, config_home, config_dir) {
        Ok(report) if report.already_done => {}
        Ok(report) => {
            let sources = MigrationSources::locate(config_home, config_dir);
            match sources.settings_json {
                Some(path) => log::info!(
                    "settings: migrated {} keys from {}",
                    report.written.len(),
                    path.display()
                ),
                None => log::debug!("settings: no settings.json to migrate"),
            }
        }
        Err(error) => log::warn!("settings: settings.json was not migrated: {error}"),
    }
}

/// The schema's default of a key (`None` for an unknown key).
fn default_of(schema: &Schema, key: &str) -> Option<Variant> {
    schema.key(key).map(|key| key.default.clone())
}

/// The nicks of an enum key of the schema.
fn nicks_of(schema: &Schema, key: &str) -> Vec<String> {
    schema
        .key(key)
        .map(|key| {
            key.enum_values
                .iter()
                .map(|(nick, _)| nick.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// The keys one member of settings.json maps to, before defaults are left out: (key name, value).
fn map_member(schema: &Schema, name: &str, value: &Value) -> Vec<(&'static str, Variant)> {
    let flat_string = |key: &'static str| match value {
        Value::String(text) => vec![(key, Variant::String(text.clone()))],
        _ => Vec::new(),
    };
    let flat_bool = |key: &'static str| match value {
        Value::Bool(flag) => vec![(key, Variant::Boolean(*flag))],
        _ => Vec::new(),
    };
    let flat_double = |key: &'static str| match value.as_f64() {
        Some(number) if value.is_number() => vec![(key, Variant::Double(number))],
        _ => Vec::new(),
    };
    let strings = |key: &'static str| match value {
        Value::Array(items) => vec![(
            key,
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect::<Vec<String>>()
                .to_variant(),
        )],
        _ => Vec::new(),
    };
    match name {
        "wallpaper" => flat_string("wallpaper"),
        "drawWallpaper" => flat_bool("draw-wallpaper"),
        "seedColor" => flat_string("seed-color"),
        "darkMode" => flat_bool("dark-mode"),
        "colorScheme" => match value.as_str() {
            Some(scheme)
                if nicks_of(schema, "color-scheme")
                    .iter()
                    .any(|nick| nick == scheme) =>
            {
                vec![("color-scheme", Variant::String(scheme.to_owned()))]
            }
            _ => Vec::new(),
        },
        "pinnedApps" => strings("pinned-apps"),
        "homeItems" => vec![("home-items", Variant::String(js_json(value)))],
        "dockDefaultsApplied" => flat_bool("dock-defaults-applied"),
        "displaySize" => flat_double("display-size"),
        "frameScale" => flat_double("frame-scale"),
        "displays" => match value {
            Value::Object(outputs) => {
                let displays: Displays = outputs
                    .iter()
                    .filter_map(|(output, properties)| {
                        let properties = properties.as_object()?;
                        let properties: BTreeMap<String, Variant> = properties
                            .iter()
                            .filter_map(|(property, value)| {
                                let variant = match value {
                                    Value::Number(number) => Variant::Double(number.as_f64()?),
                                    Value::Bool(flag) => Variant::Boolean(*flag),
                                    Value::String(text) => Variant::String(text.clone()),
                                    _ => return None,
                                };
                                Some((property.clone(), variant))
                            })
                            .collect();
                        Some((output.clone(), properties))
                    })
                    .collect();
                vec![("displays", displays.to_variant())]
            }
            _ => Vec::new(),
        },
        "appsLaunched" => match value {
            Value::Object(apps) => {
                let launched: BTreeMap<String, i64> = apps
                    .iter()
                    .filter_map(|(app, time)| {
                        let time = time.as_f64().filter(|time| time.is_finite())?;
                        Some((app.clone(), time.trunc() as i64))
                    })
                    .collect();
                vec![("apps-launched", launched.to_variant())]
            }
            _ => Vec::new(),
        },
        "doNotDisturb" => flat_bool("do-not-disturb"),
        "keyboardPositions" => match value {
            Value::Object(outputs) => {
                let positions: BTreeMap<String, KeyboardPosition> = outputs
                    .iter()
                    .filter_map(|(output, position)| {
                        let x = position.get("x").filter(|x| x.is_number())?.as_f64()?;
                        let y = position.get("y").filter(|y| y.is_number())?.as_f64()?;
                        Some((output.clone(), KeyboardPosition { x, y }))
                    })
                    .collect();
                vec![("keyboard-positions", positions.to_variant())]
            }
            _ => Vec::new(),
        },
        "keyboardModes" => match value {
            Value::Object(outputs) => {
                let modes: BTreeMap<String, String> = outputs
                    .iter()
                    .filter_map(|(output, mode)| Some((output.clone(), mode.as_str()?.to_owned())))
                    .collect();
                vec![("keyboard-modes", modes.to_variant())]
            }
            _ => Vec::new(),
        },
        "quickSettings" => vec![("quick-settings", Variant::String(js_json(value)))],
        "nightLight" => {
            let normalized = night_light::normalize_settings(Some(value));
            vec![
                ("night-light", Variant::Boolean(normalized.on)),
                (
                    "night-light-temperature",
                    Variant::Uint32(
                        js::round(normalized.temperature).clamp(0.0, f64::from(u32::MAX)) as u32,
                    ),
                ),
                (
                    "night-light-schedule",
                    Variant::String(normalized.schedule.name().to_owned()),
                ),
                ("night-light-start", Variant::String(normalized.start)),
                ("night-light-end", Variant::String(normalized.end)),
            ]
        }
        "screenEffects" => {
            let effects = screen_shader::normalize(Some(value));
            vec![
                ("invert-colors", Variant::Boolean(effects.invert)),
                (
                    "color-correction",
                    Variant::String(effects.correction.name().to_owned()),
                ),
                (
                    "last-color-correction",
                    Variant::String(effects.last_correction.name().to_owned()),
                ),
                ("extra-dim", Variant::Boolean(effects.extra_dim)),
                (
                    "extra-dim-intensity",
                    Variant::Double(effects.extra_dim_intensity),
                ),
            ]
        }
        "keepAwake" => {
            // KeepAwake.qml: `on === true`, `until ?? 0` (a real property).
            let on = value.get("on") == Some(&Value::Bool(true));
            let until = match value.get("until") {
                None | Some(Value::Null) => 0.0,
                Some(until) => js::to_number(until),
            };
            let until = if until.is_finite() {
                until.trunc() as i64
            } else {
                0
            };
            vec![
                ("keep-awake", Variant::Boolean(on)),
                ("keep-awake-until", Variant::Int64(until)),
            ]
        }
        "recentColors" => strings("recent-colors"),
        "screenRecord" => {
            let options = recording::normalize_options(Some(value));
            vec![(
                "screen-record-audio",
                Variant::String(options.audio.name().to_owned()),
            )]
        }
        "diskUsage" => {
            // DiskUsage.qml: `Settings.diskUsage?.mount ?? "/"`.
            let mount = match value.get("mount") {
                None | Some(Value::Null) => "/".to_owned(),
                Some(mount) => js::string_of(mount),
            };
            vec![("disk-usage-mount", Variant::String(mount))]
        }
        _ => Vec::new(),
    }
}

/// One member's keys as full paths, without the values equal to their key's default.
fn mapped_member(schema: &Schema, name: &str, value: &Value) -> Vec<(String, Variant)> {
    map_member(schema, name, value)
        .into_iter()
        .filter(|(key, variant)| default_of(schema, key).as_ref() != Some(variant))
        .map(|(key, variant)| (format!("{SCHEMA_PATH}{key}"), variant))
        .collect()
}

/// The keys settings.json gives (docs/SHELL.md, "Migration"): every member mapped to its key or keys with the value
/// the QML shell reads from it (the nested objects normalised with hyper-shell-logic's `night_light::
/// normalize_settings`, `screen_shader::normalize`, `recording::normalize_options`), as full dconf paths; values equal
/// to the key's default and members that do not map (wrong types, an unknown colour scheme) are left out.
#[allow(
    dead_code,
    reason = "every key of the schema is a prop; later phases read the ones P1 does not"
)]
pub fn map_settings_json(json: &Value) -> Vec<(String, Variant)> {
    let Ok(schema) = Settings::schema() else {
        return Vec::new();
    };
    let Some(members) = json.as_object() else {
        return Vec::new();
    };
    members
        .iter()
        .flat_map(|(name, value)| mapped_member(&schema, name, value))
        .collect()
}

/// Migrates settings.json once: the file `MigrationSources::locate(config_home, config_dir)` finds
/// (`$HYPER_SHELL_CONFIG_DIR/settings.json`, else `$XDG_CONFIG_HOME/hyperde/hyper-shell/settings.json`, else
/// `$XDG_CONFIG_HOME/hyper-shell/settings.json`), mapped with [`map_settings_json`] and written in one change set with
/// [`MIGRATION_MARKER`] (hypertk-dconf's `migrate`; HyperDE's other files are not read). Without a file only the marker
/// is written. The file is left as it is.
pub fn migrate_settings_json(
    client: &Client,
    config_home: &Path,
    config_dir: Option<&Path>,
) -> io::Result<MigrationReport> {
    let sources = MigrationSources {
        settings_json: MigrationSources::locate(config_home, config_dir).settings_json,
        hyperde_dir: None,
    };
    if client.read(MIGRATION_MARKER).is_some() {
        return Ok(MigrationReport {
            already_done: true,
            ..MigrationReport::default()
        });
    }
    let schema = Settings::schema().map_err(|error| io::Error::other(error.to_string()))?;
    // The keys of each top-level member, computed once; `migrate` offers the file leaf by leaf, and every leaf gets
    // the keys of its member (written once: a change set keeps one value per key).
    let mut by_member: HashMap<String, Vec<(String, Variant)>> = HashMap::new();
    if let Some(path) = &sources.settings_json {
        let text = std::fs::read(path)?;
        let json: Value = serde_json::from_slice(&text).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", path.display()),
            )
        })?;
        if let Some(members) = json.as_object() {
            for (name, value) in members {
                by_member.insert(name.clone(), mapped_member(&schema, name, value));
            }
        }
    }
    let map = |setting: &OldSetting<'_>| -> Vec<(String, Variant)> {
        match setting {
            OldSetting::Json { path, .. } => {
                let member = path.split('.').next().unwrap_or("");
                by_member.get(member).cloned().unwrap_or_default()
            }
            OldSetting::File { .. } => Vec::new(),
        }
    };
    hypertk::dconf::migrate::migrate(client, &sources, MIGRATION_MARKER, &map)
}

#[cfg(test)]
mod schema_tests {
    // The contract's own checks of data/org.hyperde.shell.gschema.xml: every key of Core/Settings.qml with its type
    // and the default the QML shell reads (Core/Settings.qml's adapter defaults; for the split objects
    // Core/js/nightLight.js DEFAULT_TEMPERATURE 4000, DEFAULT_START "22:00", DEFAULT_END "06:00", schedule "manual";
    // Core/js/screenShader.js DEFAULT_CORRECTION "deuteranomaly", DEFAULT_DIM_INTENSITY 0.5; Core/js/recording.js
    // audio "none"; Core/DiskUsage.qml mount "/"; Core/KeepAwake.qml until 0).

    use hypertk::dconf::schema::{CompiledSchemas, compile, parse_schema_xml};
    use hypertk::gvariant::{Variant, VariantType};

    use super::{SCHEMA_ID, SCHEMA_PATH, SCHEMA_XML};

    /// (key, GVariant type, default in GVariant text form, enum id).
    const KEYS: &[(&str, &str, &str, Option<&str>)] = &[
        ("wallpaper", "s", "''", None),
        ("draw-wallpaper", "b", "true", None),
        ("seed-color", "s", "'#6750A4'", None),
        ("dark-mode", "b", "true", None),
        (
            "color-scheme",
            "s",
            "'scheme-tonal-spot'",
            Some("org.hyperde.shell.ColorScheme"),
        ),
        ("pinned-apps", "as", "@as []", None),
        ("home-items", "s", "'{}'", None),
        ("dock-defaults-applied", "b", "false", None),
        ("display-size", "d", "1.0", None),
        ("frame-scale", "d", "1.0", None),
        ("displays", "a{sa{sv}}", "@a{sa{sv}} {}", None),
        ("apps-launched", "a{sx}", "@a{sx} {}", None),
        ("do-not-disturb", "b", "false", None),
        ("keyboard-positions", "a{s(dd)}", "@a{s(dd)} {}", None),
        ("keyboard-modes", "a{ss}", "@a{ss} {}", None),
        ("quick-settings", "s", "'{}'", None),
        ("night-light", "b", "false", None),
        ("night-light-temperature", "u", "uint32 4000", None),
        (
            "night-light-schedule",
            "s",
            "'manual'",
            Some("org.hyperde.shell.NightLightSchedule"),
        ),
        ("night-light-start", "s", "'22:00'", None),
        ("night-light-end", "s", "'06:00'", None),
        ("invert-colors", "b", "false", None),
        (
            "color-correction",
            "s",
            "'none'",
            Some("org.hyperde.shell.ColorCorrection"),
        ),
        (
            "last-color-correction",
            "s",
            "'deuteranomaly'",
            Some("org.hyperde.shell.ColorCorrectionMode"),
        ),
        ("extra-dim", "b", "false", None),
        ("extra-dim-intensity", "d", "0.5", None),
        ("keep-awake", "b", "false", None),
        ("keep-awake-until", "x", "int64 0", None),
        ("recent-colors", "as", "@as []", None),
        (
            "screen-record-audio",
            "s",
            "'none'",
            Some("org.hyperde.shell.ScreenRecordAudio"),
        ),
        ("disk-usage-mount", "s", "'/'", None),
        ("settings-json-migrated", "b", "false", None),
    ];

    #[test]
    fn the_schema_has_every_key_with_the_qml_defaults() {
        let file = parse_schema_xml(SCHEMA_XML, "org.hyperde.shell.gschema.xml")
            .expect("the schema parses");
        let compiled = compile(&[file]).expect("the schema compiles");
        let schemas = CompiledSchemas::from_bytes(compiled).expect("the compiled schema reads");
        let schema = schemas
            .schema(SCHEMA_ID)
            .expect("org.hyperde.shell is there");
        assert_eq!(schema.path.as_deref(), Some(SCHEMA_PATH));
        assert_eq!(schema.keys.len(), KEYS.len(), "no key more, no key less");
        let parsed = parse_schema_xml(SCHEMA_XML, "org.hyperde.shell.gschema.xml").unwrap();
        for &(name, ty, default, enum_id) in KEYS {
            let key = schema
                .key(name)
                .unwrap_or_else(|| panic!("key {name} missing"));
            assert_eq!(key.value_type.as_str(), ty, "{name}'s type");
            let ty = VariantType::new(ty).unwrap();
            let expected = Variant::parse(default, Some(&ty)).unwrap();
            assert_eq!(key.default, expected, "{name}'s default");
            // A compiled schema keeps an enum key's values, not its enum's id.
            let expected_values = enum_id.map(|id| {
                parsed
                    .enums
                    .iter()
                    .find(|e| e.id == id)
                    .unwrap_or_else(|| panic!("enum {id}"))
                    .values
                    .clone()
            });
            let values = key.enum_id.is_some().then(|| key.enum_values.clone());
            assert_eq!(values, expected_values, "{name}'s enum values");
        }
        // The ranges of the values the QML clamps (nightLight.js clampTemperature, screenShader.js normalize).
        let range = |name: &str| schema.key(name).unwrap().range.clone();
        assert_eq!(
            range("night-light-temperature"),
            Some((Variant::Uint32(1000), Variant::Uint32(6000)))
        );
        assert_eq!(
            range("extra-dim-intensity"),
            Some((Variant::Double(0.0), Variant::Double(1.0)))
        );
    }

    #[test]
    fn the_enums_hold_the_qml_values() {
        let file = parse_schema_xml(SCHEMA_XML, "org.hyperde.shell.gschema.xml").unwrap();
        let nicks = |id: &str| -> Vec<String> {
            file.enums
                .iter()
                .find(|e| e.id == id)
                .unwrap_or_else(|| panic!("enum {id}"))
                .values
                .iter()
                .map(|(nick, _)| nick.clone())
                .collect()
        };
        // matugen's scheme types, which Core/Settings.qml's colorScheme holds, in Material Color Utilities' order.
        assert_eq!(
            nicks("org.hyperde.shell.ColorScheme"),
            [
                "scheme-monochrome",
                "scheme-neutral",
                "scheme-tonal-spot",
                "scheme-vibrant",
                "scheme-expressive",
                "scheme-fidelity",
                "scheme-content",
                "scheme-rainbow",
                "scheme-fruit-salad"
            ]
        );
        assert_eq!(
            nicks("org.hyperde.shell.NightLightSchedule"),
            ["manual", "custom"]
        );
        assert_eq!(
            nicks("org.hyperde.shell.ColorCorrection"),
            [
                "none",
                "deuteranomaly",
                "protanomaly",
                "tritanomaly",
                "grayscale"
            ]
        );
        assert_eq!(
            nicks("org.hyperde.shell.ColorCorrectionMode"),
            ["deuteranomaly", "protanomaly", "tritanomaly", "grayscale"]
        );
        assert_eq!(
            nicks("org.hyperde.shell.ScreenRecordAudio"),
            ["none", "device", "microphone"]
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::{EventLoop, Interest, Timer};
    use hypertk::dconf::Change;
    use hypertk::gvariant::{ToVariant, Variant};
    use hypertk::reactive::Subscription;
    use hypertk::{Prop, batch};
    use serde_json::Value;

    use super::testing::{PrivateDconf, TestDir};
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/settings")
            .join(name)
    }

    #[test]
    fn only_an_own_change_without_a_tag_is_a_failed_write() {
        // hypertk-dconf's client: a failed write is reported with `own` and an empty tag; a write that succeeded keeps
        // the writer's tag, a foreign change is not own.
        let change = |own: bool, tag: &str| Change {
            prefix: SCHEMA_PATH.to_owned(),
            paths: vec!["dark-mode".to_owned()],
            tag: tag.to_owned(),
            own,
        };
        assert!(is_failed_write(&change(true, "")));
        assert!(!is_failed_write(&change(true, ":1.5:3")));
        assert!(!is_failed_write(&change(false, "")));
        assert!(!is_failed_write(&change(false, ":1.9:1")));
    }

    fn fixture_json(name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(fixture(name)).unwrap()).unwrap()
    }

    fn mapped(name: &str) -> BTreeMap<String, Variant> {
        map_settings_json(&fixture_json(name)).into_iter().collect()
    }

    fn key(name: &str) -> String {
        format!("{SCHEMA_PATH}{name}")
    }

    impl Settings {
        /// Every prop as its key's value.
        fn variants(&self) -> BTreeMap<&'static str, Variant> {
            BTreeMap::from([
                ("wallpaper", self.wallpaper.get().to_variant()),
                ("draw-wallpaper", self.draw_wallpaper.get().to_variant()),
                ("seed-color", self.seed_color.get().to_variant()),
                ("dark-mode", self.dark_mode.get().to_variant()),
                ("color-scheme", self.color_scheme.get().to_variant()),
                ("pinned-apps", self.pinned_apps.get().to_variant()),
                ("home-items", self.home_items.get().to_variant()),
                (
                    "dock-defaults-applied",
                    self.dock_defaults_applied.get().to_variant(),
                ),
                ("display-size", self.display_size.get().to_variant()),
                ("frame-scale", self.frame_scale.get().to_variant()),
                ("displays", self.displays.get().to_variant()),
                ("apps-launched", self.apps_launched.get().to_variant()),
                ("do-not-disturb", self.do_not_disturb.get().to_variant()),
                (
                    "keyboard-positions",
                    self.keyboard_positions.get().to_variant(),
                ),
                ("keyboard-modes", self.keyboard_modes.get().to_variant()),
                ("quick-settings", self.quick_settings.get().to_variant()),
                ("night-light", self.night_light.get().to_variant()),
                (
                    "night-light-temperature",
                    self.night_light_temperature.get().to_variant(),
                ),
                (
                    "night-light-schedule",
                    self.night_light_schedule.get().to_variant(),
                ),
                (
                    "night-light-start",
                    self.night_light_start.get().to_variant(),
                ),
                ("night-light-end", self.night_light_end.get().to_variant()),
                ("invert-colors", self.invert_colors.get().to_variant()),
                ("color-correction", self.color_correction.get().to_variant()),
                (
                    "last-color-correction",
                    self.last_color_correction.get().to_variant(),
                ),
                ("extra-dim", self.extra_dim.get().to_variant()),
                (
                    "extra-dim-intensity",
                    self.extra_dim_intensity.get().to_variant(),
                ),
                ("keep-awake", self.keep_awake.get().to_variant()),
                ("keep-awake-until", self.keep_awake_until.get().to_variant()),
                ("recent-colors", self.recent_colors.get().to_variant()),
                (
                    "screen-record-audio",
                    self.screen_record_audio.get().to_variant(),
                ),
                ("disk-usage-mount", self.disk_usage_mount.get().to_variant()),
            ])
        }
    }

    #[test]
    fn in_memory_settings_hold_every_keys_default() {
        let schema = Settings::schema().unwrap();
        let settings = Settings::in_memory(true);
        assert!(settings.ready.get());
        assert!(!Settings::in_memory(false).ready.get());
        let values = settings.variants();
        // Every key of the schema but the migration marker is a prop.
        assert_eq!(values.len(), schema.keys.len() - 1);
        for key in &schema.keys {
            if key.name == "settings-json-migrated" {
                continue;
            }
            assert_eq!(
                values.get(key.name.as_str()),
                Some(&key.default),
                "{}",
                key.name
            );
        }
        // Core/Settings.qml's JsonAdapter defaults, read through the props.
        assert_eq!(settings.seed_color.get(), "#6750A4");
        assert!(settings.dark_mode.get());
        assert!(settings.draw_wallpaper.get());
        assert_eq!(settings.color_scheme.get(), "scheme-tonal-spot");
        assert_eq!(settings.home_items.get(), "{}");
        assert_eq!(settings.display_size.get(), 1.0);
        assert_eq!(settings.night_light_temperature.get(), 4000);
        assert_eq!(settings.disk_usage_mount.get(), "/");
    }

    #[test]
    fn every_member_maps_to_its_keys() {
        // full.json: every member of settings.json with a value the QML reads differently from the default.
        let expected: BTreeMap<String, Variant> = [
            (
                key("wallpaper"),
                Variant::String("/usr/share/backgrounds/hyper-shell-test.png".into()),
            ),
            (key("draw-wallpaper"), Variant::Boolean(false)),
            (key("seed-color"), Variant::String("#4285F4".into())),
            (key("dark-mode"), Variant::Boolean(false)),
            (
                key("color-scheme"),
                Variant::String("scheme-expressive".into()),
            ),
            // The non-string element is left out.
            (
                key("pinned-apps"),
                vec!["org.gnome.Nautilus".to_owned(), "firefox".to_owned()].to_variant(),
            ),
            // JSON.stringify of the member: compact, its members in their order.
            (
                key("home-items"),
                Variant::String(
                    r#"{"version":1,"next":3,"items":{"2":{"kind":"app","app":"firefox"},"1":{"kind":"app","app":"org.gnome.Nautilus"}},"dock":["1","2"],"allApps":[],"desktop":{}}"#.into(),
                ),
            ),
            (key("dock-defaults-applied"), Variant::Boolean(true)),
            (key("display-size"), Variant::Double(1.15)),
            (key("frame-scale"), Variant::Double(0.5)),
            // Numbers as d, booleans as b, strings as s; an array member and an output that is no object are left
            // out.
            (
                key("displays"),
                BTreeMap::from([(
                    "DP-1".to_owned(),
                    BTreeMap::from([
                        ("diagonal".to_owned(), Variant::Double(27.0)),
                        ("name".to_owned(), Variant::String("Desk".into())),
                        ("touch".to_owned(), Variant::Boolean(true)),
                    ]),
                )])
                .to_variant(),
            ),
            // Numbers truncated to x, the rest left out.
            (
                key("apps-launched"),
                BTreeMap::from([
                    ("firefox".to_owned(), 1_766_620_800_123_i64),
                    ("folder:2".to_owned(), 1_766_620_700_000_i64),
                ])
                .to_variant(),
            ),
            (key("do-not-disturb"), Variant::Boolean(true)),
            // Only the entry with numeric x and y.
            (
                key("keyboard-positions"),
                BTreeMap::from([("DP-1".to_owned(), KeyboardPosition { x: 120.0, y: 300.5 })])
                    .to_variant(),
            ),
            // Only the outputs with a string (Settings.qml keeps "docked" or "floating").
            (
                key("keyboard-modes"),
                BTreeMap::from([("DP-1".to_owned(), "floating".to_owned())]).to_variant(),
            ),
            (
                key("quick-settings"),
                Variant::String(
                    r#"{"version":1,"tiles":[{"key":"internet","size":"large"},{"key":"bluetooth","size":"small"}]}"#
                        .into(),
                ),
            ),
            // nightLight.js normalizeSettings: the temperature in steps of 100 (3456 → 3500).
            (key("night-light"), Variant::Boolean(true)),
            (key("night-light-temperature"), Variant::Uint32(3500)),
            (key("night-light-schedule"), Variant::String("custom".into())),
            (key("night-light-start"), Variant::String("21:30".into())),
            (key("night-light-end"), Variant::String("07:00".into())),
            (key("invert-colors"), Variant::Boolean(true)),
            (
                key("color-correction"),
                Variant::String("tritanomaly".into()),
            ),
            (
                key("last-color-correction"),
                Variant::String("grayscale".into()),
            ),
            (key("extra-dim"), Variant::Boolean(true)),
            (key("extra-dim-intensity"), Variant::Double(0.8)),
            (key("keep-awake"), Variant::Boolean(true)),
            (key("keep-awake-until"), Variant::Int64(1_766_620_800_000)),
            (
                key("recent-colors"),
                vec!["#ff0000".to_owned(), "#00ff00".to_owned()].to_variant(),
            ),
            (
                key("screen-record-audio"),
                Variant::String("microphone".into()),
            ),
            (key("disk-usage-mount"), Variant::String("/home".into())),
        ]
        .into_iter()
        .collect();
        assert_eq!(mapped("full.json"), expected);
    }

    #[test]
    fn defaults_wrong_types_and_unknown_schemes_are_not_written() {
        assert_eq!(mapped("defaults.json"), BTreeMap::new());
        assert_eq!(mapped("wrong-types.json"), BTreeMap::new());
        assert_eq!(map_settings_json(&Value::Array(Vec::new())), Vec::new());
    }

    #[test]
    fn nested_objects_are_normalised() {
        // screenShader.js normalize: lastCorrection falls back to the correction when it is a mode.
        assert_eq!(
            mapped("nested.json"),
            BTreeMap::from([
                (
                    key("color-correction"),
                    Variant::String("protanomaly".into())
                ),
                (
                    key("last-color-correction"),
                    Variant::String("protanomaly".into())
                ),
            ])
        );
    }

    #[test]
    fn display_diagonals_are_numbers_of_their_output() {
        let settings = Settings::in_memory(true);
        assert_eq!(settings.display_diagonal("DP-1"), None);
        settings.displays.set(BTreeMap::from([
            (
                "DP-1".to_owned(),
                BTreeMap::from([("diagonal".to_owned(), Variant::Double(14.0))]),
            ),
            (
                "DP-2".to_owned(),
                BTreeMap::from([("diagonal".to_owned(), Variant::String("14".into()))]),
            ),
        ]));
        assert_eq!(settings.display_diagonal("DP-1"), Some(14.0));
        assert_eq!(settings.display_diagonal("DP-2"), None);
        assert_eq!(settings.display_diagonal("DP-3"), None);
        assert_eq!(
            settings.display("DP-1"),
            Some(serde_json::json!({"diagonal": 14.0}))
        );
        assert_eq!(settings.display("DP-3"), None);
    }

    #[test]
    fn the_config_home_is_xdg_or_home_dot_config() {
        let lookup = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| std::ffi::OsString::from(*value))
            }
        };
        assert_eq!(
            config_home(lookup(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")])),
            Some(PathBuf::from("/x"))
        );
        assert_eq!(
            config_home(lookup(&[("XDG_CONFIG_HOME", ""), ("HOME", "/h")])),
            Some(PathBuf::from("/h/.config"))
        );
        assert_eq!(config_home(lookup(&[])), None);
    }

    /// Copies a fixture to `dir/relative`.
    fn place(fixture_name: &str, dir: &Path, relative: &str) -> PathBuf {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(fixture(fixture_name), &path).unwrap();
        path
    }

    #[test]
    fn migration_writes_once_with_the_marker() {
        let dir = TestDir::new("settings-migration-once");
        let Some(dconf) = PrivateDconf::start(dir.path()) else {
            println!("skipped: dbus-daemon is not installed");
            return;
        };
        let config_home = dir.path().join("home-config");
        let file = place("full.json", &config_home, "hyper-shell/settings.json");
        let client = dconf.client();
        let report = migrate_settings_json(&client, &config_home, None).unwrap();
        assert!(!report.already_done);
        // `written` lists the mapped keys (sorted); the marker is written besides them.
        let expected: Vec<String> = mapped("full.json").into_keys().collect();
        assert_eq!(report.written, expected);
        // A fresh client reads the database the service wrote.
        let fresh = dconf.client();
        for (path, value) in mapped("full.json") {
            assert_eq!(fresh.read(&path), Some(value), "{path}");
        }
        assert_eq!(fresh.read(MIGRATION_MARKER), Some(Variant::Boolean(true)));
        // The file is left as it is, and a second run does nothing.
        assert!(file.is_file());
        std::fs::write(&file, r##"{"darkMode": true, "seedColor": "#000000"}"##).unwrap();
        let again = migrate_settings_json(&client, &config_home, None).unwrap();
        assert!(again.already_done);
        assert!(again.written.is_empty());
        assert_eq!(
            dconf.client().read(&key("seed-color")),
            Some(Variant::String("#4285F4".into()))
        );
    }

    #[test]
    fn migration_finds_the_qml_shells_locations() {
        let dir = TestDir::new("settings-migration-locations");
        let Some(dconf) = PrivateDconf::start(dir.path()) else {
            println!("skipped: dbus-daemon is not installed");
            return;
        };
        let client = dconf.client();
        let reset = || {
            client.write(MIGRATION_MARKER, None).unwrap();
            client.write(&key("dark-mode"), None).unwrap();
            client.write(&key("color-correction"), None).unwrap();
            client.write(&key("last-color-correction"), None).unwrap();
            client.sync().unwrap();
        };
        let config_home = dir.path().join("home-config");

        let marked = || dconf.client().read(MIGRATION_MARKER) == Some(Variant::Boolean(true));

        // No file: only the marker.
        let report = migrate_settings_json(&client, &config_home, None).unwrap();
        assert!(report.written.is_empty());
        assert!(marked());
        reset();

        // The plain location.
        place(
            "dark-mode-off.json",
            &config_home,
            "hyper-shell/settings.json",
        );
        let report = migrate_settings_json(&client, &config_home, None).unwrap();
        assert_eq!(report.written, [key("dark-mode")]);
        assert!(marked());
        reset();

        // HyperDE's location comes before the plain one.
        place(
            "nested.json",
            &config_home,
            "hyperde/hyper-shell/settings.json",
        );
        let report = migrate_settings_json(&client, &config_home, None).unwrap();
        assert_eq!(
            report.written,
            [key("color-correction"), key("last-color-correction")]
        );
        reset();

        // HYPER_SHELL_CONFIG_DIR wins over both.
        let config_dir = dir.path().join("elsewhere");
        place("dark-mode-off.json", &config_dir, "settings.json");
        let report = migrate_settings_json(&client, &config_home, Some(&config_dir)).unwrap();
        assert_eq!(report.written, [key("dark-mode")]);
        assert_eq!(
            dconf.client().read(&key("color-correction")),
            None,
            "HyperDE's file was not read"
        );
        reset();

        // A file that does not parse: an error and no marker (tried again next start).
        let broken_dir = dir.path().join("broken");
        place("malformed.json", &broken_dir, "settings.json");
        let error = migrate_settings_json(&client, &config_home, Some(&broken_dir)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(dconf.client().read(MIGRATION_MARKER), None);
        // Fixed, it migrates.
        place("dark-mode-off.json", &broken_dir, "settings.json");
        let report = migrate_settings_json(&client, &config_home, Some(&broken_dir)).unwrap();
        assert!(!report.already_done);
    }

    /// Runs the loop until `prop` equals `want` (or 10 s pass).
    fn run_until<T: Clone + PartialEq + std::fmt::Debug + 'static>(
        event_loop: &EventLoop,
        prop: &Prop<T>,
        want: T,
    ) {
        if prop.get() == want {
            return;
        }
        let quit = event_loop.clone();
        let wanted = want.clone();
        let _subscription = prop.on_change(move |value| {
            if *value == wanted {
                quit.quit(0);
            }
        });
        let watchdog_loop = event_loop.clone();
        let watchdog = Timer::new(event_loop, move || watchdog_loop.quit(1)).unwrap();
        watchdog.start(Duration::from_secs(10));
        assert_eq!(event_loop.run().unwrap(), 0, "the prop became {want:?}");
    }

    #[test]
    fn bound_settings_read_follow_and_write_their_keys() {
        let dir = TestDir::new("settings-bind");
        let Some(dconf) = PrivateDconf::start(dir.path()) else {
            println!("skipped: dbus-daemon is not installed");
            return;
        };
        let ours = dconf.client();
        // A value written before binding is read.
        ours.write(&key("seed-color"), Some(Variant::String("#123456".into())))
            .unwrap();
        ours.sync().unwrap();

        let event_loop = EventLoop::new().unwrap();
        type Handler = Rc<dyn Fn(&Change)>;
        let handlers: Rc<RefCell<Vec<Handler>>> = Rc::default();
        let _registration = {
            let (client, handlers) = (ours.clone(), handlers.clone());
            event_loop
                .add_fd(ours.fd(), Interest::READABLE, move |_| {
                    let changes = client.dispatch();
                    let handlers = handlers.borrow().clone();
                    batch(|| {
                        for change in &changes {
                            for handler in &handlers {
                                handler(change);
                            }
                        }
                    });
                })
                .unwrap()
        };
        let watcher: Watcher = {
            let (client, handlers) = (ours.clone(), handlers.clone());
            Rc::new(move |dir: &str, handler: Rc<dyn Fn(&Change)>| {
                client.watch(dir);
                handlers.borrow_mut().push(handler);
                let client = client.clone();
                let dir = dir.to_owned();
                Subscription::new(move || client.unwatch(&dir))
            })
        };
        let schema = Settings::schema().unwrap();
        let dconf_settings = Rc::new(
            hypertk::dconf::Settings::new(ours.clone(), schema, Some(SCHEMA_PATH)).unwrap(),
        );
        let settings = Settings::bind(dconf_settings.clone(), watcher).unwrap();
        assert!(settings.ready.get());
        assert_eq!(settings.seed_color.get(), "#123456");
        assert!(settings.dark_mode.get(), "an unset key is its default");

        // An external change reaches the prop.
        let other = dconf.client();
        other
            .write(&key("dark-mode"), Some(Variant::Boolean(false)))
            .unwrap();
        other.sync().unwrap();
        run_until(&event_loop, &settings.dark_mode, false);

        // A write through the prop reaches the key.
        settings
            .wallpaper
            .set("/usr/share/backgrounds/a.png".into());
        ours.sync().unwrap();
        assert_eq!(
            dconf.client().read(&key("wallpaper")),
            Some(Variant::String("/usr/share/backgrounds/a.png".into()))
        );

        // A write the schema rejects (beyond the range nightLight.js clamps to) puts the prop back.
        settings.night_light_temperature.set(7000);
        assert_eq!(settings.night_light_temperature.get(), 4000);
        ours.sync().unwrap();
        assert_eq!(dconf.client().read(&key("night-light-temperature")), None);
    }
}
