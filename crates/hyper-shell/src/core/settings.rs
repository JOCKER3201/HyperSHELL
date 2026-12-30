// Ported from hyper-shell (Apache-2.0):
//   Core/Settings.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the settings are keys of hyper-shell.lua (the user's layered Lua file in the configuration directory, its
// modules in hyper-shell.lua.d/ and the packaged defaults; docs/CONFIG.md) and of the shell's machine-written state
// file ($XDG_STATE_HOME/HyperDE/hyper-shell-state.lua) instead of settings.json. hyper-shell-logic's `catalogue` names
// every key with its type and built-in default and says which keys are runtime state (the state file) rather than
// settings. `homeItems` and `quickSettings` are JSON text props; the nested objects nightLight, screenEffects,
// keepAwake, screenRecord and diskUsage are typed keys (docs/SHELL.md, "Settings"). `ready` is false only when the
// files cannot be located (the QML's settings with a file that cannot be read).
//
// The shell evaluates hyper-shell.lua once per generation in one settings source (hypertk's `LuaSettings`), which every
// prop of the shell shares (these, the idle policy's, the screensaver's, the video wallpaper's, GNOME's settings the
// shell honours, the cursor). A prop set by the shell writes its key: a setting through HyperTK's writer into the file
// that sets it (else into the main file), a state key into the state file. A write the files refuse (a value set by
// code, safe mode, an invalid value) puts the prop back; a write that fails on disk is kept in memory, as Settings.qml
// keeps what it cannot save. In safe mode the runtime state stays writable, but the state the shell derives from the
// settings (`theme_wallpaper`) is kept in memory: the settings are the defaults then, not the user's.
//
// Owner: next-core in fleet 3 (docs/NEXT-PORT.md); `keyboard_modes` was added by the P4 contract (docs/SHELL-P4.md),
// which applied NEXT-PORT.md's R3 with it. The Lua backend replaced dconf in fleet 5 (unit shell-on-lua).

mod cursor;
pub mod notices;
pub mod skeleton;
#[cfg(test)]
pub(crate) mod testing;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use hyper_shell_logic::catalogue;
use hypertk::gvariant::{FromVariant, ToVariant, Variant, VariantType};
use hypertk::reactive::Subscription;
use hypertk::settings::{
    LuaKey, LuaSettings, LuaSettingsOptions, SettingBackend, SettingError, Writability,
    coerce_variant, main_override_from_env,
};
use hypertk::{App, Prop, Setting};
use hypertk_luaconf::data::DataApi;
use hypertk_luaconf::paths::Locations;
use hypertk_luaconf::value::{KeyPath, Value};
use serde_json::Value as Json;

pub use cursor::CursorTheme;
pub use skeleton::write_skeleton_if_due;

/// The shell's `DataApi`: its program (`hypershell` is the files' API global), its catalogue and its lists (none).
pub fn data_api() -> DataApi {
    DataApi {
        program: catalogue::PROGRAM,
        catalogue: catalogue::catalogue(),
        lists: catalogue::list_specs(),
    }
}

/// The options of the shell's settings source: the files at `locations` (`Locations::from_env` in the shell,
/// `Locations::from_vars` in tests), with `main_override` in place of `$CFG/hyper-shell.lua` (`$HYPER_SHELL_CONFIG`).
pub fn source_options(locations: Locations, main_override: Option<PathBuf>) -> LuaSettingsOptions {
    let mut options = LuaSettingsOptions::new(data_api(), locations);
    options.main_override = main_override;
    options
}

/// The shell's settings source in a session: the files the environment names (`HYPERDE_CONFIG_DIR`,
/// `XDG_CONFIG_HOME`, `HYPERDE_STATE_DIR`, `HYPERDE_SAFE_MODE`, ...; safe mode also when `safe_mode`, the hyper-shell
/// binary's `--safe-mode`), with `$HYPER_SHELL_CONFIG` as the main file, attached to the app's loop so that changes on
/// disk apply at once. The comments-only main file is written first when the skeleton rule says so
/// ([`write_skeleton_if_due`]). `None` (logged) when the files cannot be located: the props then hold their built-in
/// defaults.
pub fn open_source(app: &App, safe_mode: bool) -> Option<LuaSettings> {
    let locations = match Locations::from_env() {
        Ok(locations) => locations.with_safe_mode(safe_mode),
        Err(error) => {
            log::warn!(
                "settings: {} cannot be located ({error}); the built-in defaults apply",
                catalogue::PROGRAM.file_name()
            );
            return None;
        }
    };
    if locations.safe_mode {
        log::info!("settings: safe mode: the user's settings files are not loaded or changed");
    }
    let main_override = main_override_from_env(catalogue::PROGRAM);
    write_skeleton_if_due(&locations, main_override.as_deref());
    match app.lua_settings_with(source_options(locations, main_override)) {
        Ok(source) => Some(source),
        Err(error) => {
            log::warn!("settings: the settings files cannot be read: {error}");
            None
        }
    }
}

/// Converts `variant` to `T`, also between GVariant's number types (a catalogue `Int` key backs a `u32` prop).
fn convert<T: FromVariant + ToVariant>(variant: &Variant) -> Option<T> {
    T::from_variant(variant)
        .or_else(|| coerce_variant(variant, &T::static_type()).and_then(|v| T::from_variant(&v)))
}

/// The built-in default of the catalogue key `key` (dotted: `idle.dim_ac`) as `T`.
pub(crate) fn default_of<T: FromVariant + ToVariant>(key: &str) -> Result<T, SettingError> {
    let path = KeyPath::parse_dotted(key);
    let desc = catalogue::catalogue()
        .get(&path)
        .cloned()
        .ok_or_else(|| SettingError::UnknownKey(key.to_owned()))?;
    let variant = desc
        .default
        .to_variant(&desc.ty)
        .map_err(|error| SettingError::Type(format!("{key}: {error}")))?;
    convert(&variant).ok_or_else(|| {
        SettingError::Type(format!(
            "{key}'s default does not convert to {}",
            VariantType::as_str(&T::static_type())
        ))
    })
}

/// Binds the key `key` (dotted) of the shell's settings source to a `Setting<T>` that keeps a value it cannot save in
/// memory ([`ShellKey`]).
pub(crate) fn bind_key<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
    source: &LuaSettings,
    key: &str,
) -> Result<Setting<T>, SettingError> {
    let key = LuaKey::new(source, &KeyPath::parse_dotted(key))?;
    Setting::with_backend(Rc::new(ShellKey {
        key,
        kept: Rc::new(RefCell::new(None)),
    }))
}

/// One key of the shell's settings source as the shell's `Setting`s use it: a `LuaKey` that keeps a value it could
/// not save in memory (a state file that cannot be written, a file system error), as Settings.qml's JsonAdapter keeps
/// what it cannot save, until the key changes on disk. Putting such a value back would loop: DockDefaults'
/// `dock_defaults_applied` reverts, it decides again, writes the pins, HomeItems takes them into the dock again, and
/// so on without end. A write the files refuse on purpose (a locked key, an invalid value) still puts the prop back.
struct ShellKey {
    key: LuaKey,
    kept: Rc<RefCell<Option<Variant>>>,
}

impl SettingBackend for ShellKey {
    fn key_name(&self) -> String {
        self.key.key_name()
    }

    fn get(&self) -> Result<Variant, SettingError> {
        if let Some(kept) = self.kept.borrow().clone() {
            return Ok(kept);
        }
        self.key.get()
    }

    fn set(&self, value: &Variant) -> Result<(), SettingError> {
        match self.key.set(value) {
            Ok(()) => {
                self.kept.replace(None);
                Ok(())
            }
            Err(SettingError::Write(message)) => {
                log::warn!(
                    "settings: {} was not saved ({message}); the value is kept in memory",
                    self.key.key_name()
                );
                self.kept.replace(Some(value.clone()));
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn reset(&self) -> Result<(), SettingError> {
        self.kept.replace(None);
        self.key.reset()
    }

    fn writability(&self) -> Writability {
        self.key.writability()
    }

    fn provenance(&self) -> hypertk::settings::Provenance {
        self.key.provenance()
    }

    fn watch(&self, on_change: Rc<dyn Fn()>) -> Subscription {
        let kept = self.kept.clone();
        self.key.watch(Rc::new(move || {
            kept.replace(None);
            on_change();
        }))
    }
}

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

/// The user's settings (`Settings`): one prop per shell key of the catalogue, read from hyper-shell.lua or the state
/// file and written back when set (hypertk's `Setting` on the shell's [`LuaSettings`]). The comments name the
/// settings.json member each key comes from.
#[allow(
    dead_code,
    reason = "every key of the schema is a prop; later phases read the ones P1 does not"
)]
pub struct Settings {
    /// `ready`: the settings are known (the files were read). False only when they cannot be located (no home
    /// directory, an invalid `HYPERDE_*_DIR`); then every prop holds its built-in default, and nothing should be
    /// decided on their account.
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
    /// `theme_source` (no settings.json member): where the colours come from, "wallpaper" or "accent".
    pub theme_source: Prop<String>,
    /// `theme_wallpaper` (no settings.json member; a state key): the image the colours were last taken from ('' for
    /// none); the shell keeps it (`core::theme::ThemeWallpaper`).
    pub theme_wallpaper: Prop<String>,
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
    /// The settings source the props are bound to (`None` in memory): where `theme_wallpaper_adopted` is read and set.
    source: Option<LuaSettings>,
    /// In memory: whether `adopt_theme_wallpaper` has run (`theme_wallpaper_adopted` plays this part when bound).
    theme_wallpaper_adopted: Cell<bool>,
}

/// Where the props of [`Settings`] come from: the built-in defaults kept in memory, or the shell's settings source.
trait PropSource {
    fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &mut self,
        key: &str,
    ) -> Result<Prop<T>, SettingError>;
}

/// Every prop at its key's built-in default.
struct Defaults;

impl PropSource for Defaults {
    fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &mut self,
        key: &str,
    ) -> Result<Prop<T>, SettingError> {
        default_of(key).map(Prop::new)
    }
}

/// The state keys the shell derives from settings rather than from what people do: `theme_wallpaper` follows the
/// `wallpaper` setting while the video wallpaper is off (`core::theme::ThemeWallpaper`). In safe mode the settings are
/// the defaults, not the user's, so these keys are kept in memory there (starting at the state file's value): what
/// the shell derives from the defaults must not replace what it derived from the user's settings.
const DERIVED_STATE_KEYS: [&str; 1] = [catalogue::names::THEME_WALLPAPER];

/// Every prop bound to its key of the settings source.
struct Bound {
    source: LuaSettings,
    bindings: Vec<Box<dyn Any>>,
}

impl PropSource for Bound {
    fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &mut self,
        key: &str,
    ) -> Result<Prop<T>, SettingError> {
        if self.source.locations().safe_mode && DERIVED_STATE_KEYS.contains(&key) {
            let variant = self.source.get_variant(&KeyPath::parse_dotted(key))?;
            let value = convert(&variant).ok_or_else(|| {
                SettingError::Type(format!(
                    "{key} does not convert to {}",
                    VariantType::as_str(&T::static_type())
                ))
            })?;
            return Ok(Prop::new(value));
        }
        let setting: Setting<T> = bind_key(&self.source, key)?;
        let prop = setting.prop().clone();
        self.bindings.push(Box::new(setting));
        Ok(prop)
    }
}

#[allow(
    dead_code,
    reason = "every key of the schema is a prop; later phases read the ones P1 does not"
)]
impl Settings {
    /// The props from `source`, in the order of the keys.
    fn build(source: &mut impl PropSource, ready: bool) -> Result<Settings, SettingError> {
        let settings = Settings {
            ready: Prop::new(ready),
            wallpaper: source.prop(catalogue::names::WALLPAPER)?,
            draw_wallpaper: source.prop(catalogue::names::DRAW_WALLPAPER)?,
            seed_color: source.prop(catalogue::names::SEED_COLOR)?,
            dark_mode: source.prop(catalogue::names::DARK_MODE)?,
            color_scheme: source.prop(catalogue::names::COLOR_SCHEME)?,
            theme_source: source.prop(catalogue::names::THEME_SOURCE)?,
            theme_wallpaper: source.prop(catalogue::names::THEME_WALLPAPER)?,
            pinned_apps: source.prop("pinned_apps")?,
            home_items: source.prop("home_items")?,
            dock_defaults_applied: source.prop("dock_defaults_applied")?,
            display_size: source.prop("display_size")?,
            frame_scale: source.prop("frame_scale")?,
            displays: source.prop("displays")?,
            apps_launched: source.prop("apps_launched")?,
            do_not_disturb: source.prop("do_not_disturb")?,
            keyboard_positions: source.prop("keyboard_positions")?,
            keyboard_modes: source.prop("keyboard_modes")?,
            quick_settings: source.prop("quick_settings")?,
            night_light: source.prop("night_light")?,
            night_light_temperature: source.prop("night_light_temperature")?,
            night_light_schedule: source.prop("night_light_schedule")?,
            night_light_start: source.prop("night_light_start")?,
            night_light_end: source.prop("night_light_end")?,
            invert_colors: source.prop("invert_colors")?,
            color_correction: source.prop("color_correction")?,
            last_color_correction: source.prop("last_color_correction")?,
            extra_dim: source.prop("extra_dim")?,
            extra_dim_intensity: source.prop("extra_dim_intensity")?,
            keep_awake: source.prop("keep_awake")?,
            keep_awake_until: source.prop("keep_awake_until")?,
            recent_colors: source.prop("recent_colors")?,
            screen_record_audio: source.prop("screen_record_audio")?,
            disk_usage_mount: source.prop("disk_usage_mount")?,
            bindings: Vec::new(),
            source: None,
            theme_wallpaper_adopted: Cell::new(false),
        };
        Ok(settings)
    }

    /// The settings of the session: every prop bound to its key of `source` (the shell's settings source,
    /// [`open_source`]); without a source (the files cannot be located) or when binding fails, a warning and
    /// `in_memory(false)`.
    pub fn open(source: Option<&LuaSettings>) -> Rc<Settings> {
        let Some(source) = source else {
            return Settings::in_memory(false);
        };
        match Settings::bind(source) {
            Ok(settings) => settings,
            Err(error) => {
                log::warn!("settings: the shell's settings cannot be bound: {error}");
                Settings::in_memory(false)
            }
        }
    }

    /// Binds every prop to its key of `source` (a setting of hyper-shell.lua or a key of the state file), following
    /// its changes; `ready` is true. In safe mode the state the shell derives from settings (`DERIVED_STATE_KEYS`) is
    /// kept in memory instead.
    pub fn bind(source: &LuaSettings) -> Result<Rc<Settings>, SettingError> {
        let mut bound = Bound {
            source: source.clone(),
            bindings: Vec::new(),
        };
        let mut settings = Settings::build(&mut bound, true)?;
        settings.bindings = bound.bindings;
        settings.source = Some(source.clone());
        Ok(Rc::new(settings))
    }

    /// Every prop at its key's built-in default, kept in memory only.
    pub fn in_memory(ready: bool) -> Rc<Settings> {
        let settings = Settings::build(&mut Defaults, ready)
            .expect("every key of the catalogue converts to its prop");
        Rc::new(settings)
    }

    /// The settings source the props are bound to (`None` in memory): the one every other prop of the shell binds to
    /// as well (the idle policy's, the screensaver's, the video wallpaper's, GNOME's settings, the cursor).
    pub fn source(&self) -> Option<&LuaSettings> {
        self.source.as_ref()
    }

    /// The upgrade to `theme_wallpaper` (docs/SETTINGS.md section 5.1): on the first start with the key (while
    /// `theme_wallpaper_adopted` is false; in memory, the first call), it takes the `wallpaper` image as it is, also
    /// while the video wallpaper plays, so that nobody's colours change with the upgrade, and then sets the flag. The
    /// flag, not the key's value, tells a first start: resetting `theme_wallpaper` later never repeats the copy. Both
    /// are state keys (the state file). Returns whether it took the image. Without a writable state file it logs and
    /// changes nothing; in safe mode (the `wallpaper` is the defaults', not the user's) it changes nothing either, so
    /// that the first normal start takes the user's image.
    pub fn adopt_theme_wallpaper(&self) -> bool {
        const FLAG: &str = "theme_wallpaper_adopted";
        let wallpaper = self.wallpaper.get_untracked();
        match &self.source {
            Some(source) if source.locations().safe_mode => {
                log::info!(
                    "settings: safe mode: {} is not taken from the defaults' wallpaper",
                    catalogue::names::THEME_WALLPAPER
                );
                return false;
            }
            Some(source) => {
                let flag = KeyPath::parse_dotted(FLAG);
                match source.get(&flag) {
                    Ok(Value::Bool(false)) => {}
                    Ok(Value::Bool(true)) => return false,
                    Ok(other) => {
                        log::warn!("settings: {FLAG} is not a boolean: {other:?}");
                        return false;
                    }
                    Err(error) => {
                        log::warn!("settings: {FLAG}: {error}");
                        return false;
                    }
                }
                if let Writability::Locked(reason) = source.writability(&flag) {
                    log::warn!(
                        "settings: {} was not taken from wallpaper: {FLAG} is locked ({reason})",
                        catalogue::names::THEME_WALLPAPER
                    );
                    return false;
                }
                // The image first: should the flag's write fail, the next start takes the image again rather than
                // never.
                let key = KeyPath::parse_dotted(catalogue::names::THEME_WALLPAPER);
                if let Err(error) = source.set(&key, Value::Str(wallpaper.clone())) {
                    log::warn!(
                        "settings: {} was not taken from wallpaper: {error}",
                        catalogue::names::THEME_WALLPAPER
                    );
                    return false;
                }
                if let Err(error) = source.set(&flag, Value::Bool(true)) {
                    log::warn!("settings: {FLAG}: {error}");
                }
            }
            None => {
                if self.theme_wallpaper_adopted.replace(true) {
                    return false;
                }
            }
        }
        // Bound, the key already holds the value (the state write notified the prop), so the prop's write-back finds
        // nothing to write.
        self.theme_wallpaper.set(wallpaper);
        true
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
    pub fn display(&self, output: &str) -> Option<Json> {
        self.displays.with(|displays| {
            let properties = displays.get(output)?;
            Some(Json::Object(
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
fn variant_to_json(variant: &Variant) -> Json {
    match variant {
        Variant::Boolean(flag) => Json::Bool(*flag),
        Variant::String(text) => Json::String(text.clone()),
        Variant::Variant(inner) => variant_to_json(inner),
        other => match variant_number(other) {
            Some(number) => serde_json::Number::from_f64(number).map_or(Json::Null, Json::Number),
            None => Json::String(other.print(false)),
        },
    }
}

#[cfg(test)]
mod catalogue_tests {
    // The contract's own checks, now of the catalogue's keys: every key of Core/Settings.qml with the default the QML
    // shell reads (Core/Settings.qml's adapter defaults; for the split objects Core/js/nightLight.js
    // DEFAULT_TEMPERATURE 4000, DEFAULT_START "22:00", DEFAULT_END "06:00", schedule "manual"; Core/js/screenShader.js
    // DEFAULT_CORRECTION "deuteranomaly", DEFAULT_DIM_INTENSITY 0.5; Core/js/recording.js audio "none";
    // Core/DiskUsage.qml mount "/"; Core/KeepAwake.qml until 0), and the state/setting classification of SPEC 4.4.

    use std::collections::BTreeMap;

    use hyper_shell_logic::catalogue;
    use hypertk_luaconf::catalogue::{Storage, ValueType};
    use hypertk_luaconf::value::{KeyPath, Value};

    fn text(value: &str) -> Value {
        Value::Str(value.to_owned())
    }

    /// (key, default, stored in the state file).
    fn keys() -> Vec<(&'static str, Value, bool)> {
        let empty = || Value::Map(BTreeMap::new());
        vec![
            ("wallpaper", text(""), false),
            ("draw_wallpaper", Value::Bool(true), false),
            ("seed_color", text("#6750A4"), false),
            ("dark_mode", Value::Bool(true), false),
            ("color_scheme", text("scheme-tonal-spot"), false),
            ("theme_source", text("wallpaper"), false),
            ("theme_wallpaper", text(""), true),
            ("theme_wallpaper_adopted", Value::Bool(false), true),
            ("pinned_apps", Value::List(Vec::new()), true),
            ("home_items", text("{}"), true),
            ("dock_defaults_applied", Value::Bool(false), true),
            ("display_size", Value::Float(1.0), false),
            ("frame_scale", Value::Float(1.0), false),
            ("displays", empty(), false),
            ("apps_launched", empty(), true),
            ("do_not_disturb", Value::Bool(false), true),
            ("keyboard_positions", empty(), true),
            ("keyboard_modes", empty(), true),
            ("quick_settings", text("{}"), true),
            ("night_light", Value::Bool(false), true),
            ("night_light_temperature", Value::Int(4000), false),
            ("night_light_schedule", text("manual"), false),
            ("night_light_start", text("22:00"), false),
            ("night_light_end", text("06:00"), false),
            ("invert_colors", Value::Bool(false), true),
            ("color_correction", text("none"), false),
            ("last_color_correction", text("deuteranomaly"), true),
            ("extra_dim", Value::Bool(false), true),
            ("extra_dim_intensity", Value::Float(0.5), false),
            ("keep_awake", Value::Bool(false), true),
            ("keep_awake_until", Value::Int(0), true),
            ("recent_colors", Value::List(Vec::new()), true),
            ("screen_record_audio", text("none"), false),
            ("disk_usage_mount", text("/"), false),
        ]
    }

    #[test]
    fn the_catalogue_has_every_key_with_the_qml_defaults_and_its_storage() {
        let catalogue = catalogue::catalogue();
        for (name, default, state) in keys() {
            let desc = catalogue
                .get(&KeyPath::parse_dotted(name))
                .unwrap_or_else(|| panic!("key {name} missing"));
            assert_eq!(desc.default, default, "{name}'s default");
            let storage = if state {
                Storage::State
            } else {
                Storage::Setting
            };
            assert_eq!(desc.storage, storage, "{name}'s storage");
        }
        // The ranges of the values the QML clamps (nightLight.js clampTemperature, screenShader.js normalize).
        let ty = |name: &str| {
            catalogue
                .get(&KeyPath::parse_dotted(name))
                .unwrap()
                .ty
                .clone()
        };
        assert_eq!(
            ty("night_light_temperature"),
            ValueType::Int {
                min: 1000,
                max: 6000
            }
        );
        assert_eq!(
            ty("extra_dim_intensity"),
            ValueType::Double { min: 0.0, max: 1.0 }
        );
    }

    #[test]
    fn the_choices_hold_the_qml_values() {
        let choices = |name: &str| -> Vec<String> {
            match &catalogue::catalogue()
                .get(&KeyPath::parse_dotted(name))
                .unwrap()
                .ty
            {
                ValueType::Enum(values) => values.clone(),
                other => panic!("{name} is {other:?}"),
            }
        };
        // matugen's scheme types, which Core/Settings.qml's colorScheme holds, in Material Color Utilities' order.
        assert_eq!(
            choices("color_scheme"),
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
        assert_eq!(choices("night_light_schedule"), ["manual", "custom"]);
        assert_eq!(
            choices("color_correction"),
            [
                "none",
                "deuteranomaly",
                "protanomaly",
                "tritanomaly",
                "grayscale"
            ]
        );
        assert_eq!(
            choices("last_color_correction"),
            ["deuteranomaly", "protanomaly", "tritanomaly", "grayscale"]
        );
        assert_eq!(
            choices("screen_record_audio"),
            ["none", "device", "microphone"]
        );
        // The theme's two colour sources (docs/SETTINGS.md section 5.1), the wallpaper's first as the default.
        assert_eq!(choices("theme_source"), ["wallpaper", "accent"]);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use hypertk::core::EventLoop;
    use hypertk::gvariant::{ToVariant, Variant};
    use hypertk::settings::Provenance;

    use super::testing::{LuaFixture, run_until, settle, source_at};
    use super::*;

    impl Settings {
        /// Every prop as its key's value, by key.
        fn variants(&self) -> BTreeMap<&'static str, Variant> {
            BTreeMap::from([
                ("wallpaper", self.wallpaper.get().to_variant()),
                ("draw_wallpaper", self.draw_wallpaper.get().to_variant()),
                ("seed_color", self.seed_color.get().to_variant()),
                ("dark_mode", self.dark_mode.get().to_variant()),
                ("color_scheme", self.color_scheme.get().to_variant()),
                ("theme_source", self.theme_source.get().to_variant()),
                ("theme_wallpaper", self.theme_wallpaper.get().to_variant()),
                ("pinned_apps", self.pinned_apps.get().to_variant()),
                ("home_items", self.home_items.get().to_variant()),
                (
                    "dock_defaults_applied",
                    self.dock_defaults_applied.get().to_variant(),
                ),
                ("display_size", self.display_size.get().to_variant()),
                ("frame_scale", self.frame_scale.get().to_variant()),
                ("displays", self.displays.get().to_variant()),
                ("apps_launched", self.apps_launched.get().to_variant()),
                ("do_not_disturb", self.do_not_disturb.get().to_variant()),
                (
                    "keyboard_positions",
                    self.keyboard_positions.get().to_variant(),
                ),
                ("keyboard_modes", self.keyboard_modes.get().to_variant()),
                ("quick_settings", self.quick_settings.get().to_variant()),
                ("night_light", self.night_light.get().to_variant()),
                (
                    "night_light_temperature",
                    self.night_light_temperature.get().to_variant(),
                ),
                (
                    "night_light_schedule",
                    self.night_light_schedule.get().to_variant(),
                ),
                (
                    "night_light_start",
                    self.night_light_start.get().to_variant(),
                ),
                ("night_light_end", self.night_light_end.get().to_variant()),
                ("invert_colors", self.invert_colors.get().to_variant()),
                ("color_correction", self.color_correction.get().to_variant()),
                (
                    "last_color_correction",
                    self.last_color_correction.get().to_variant(),
                ),
                ("extra_dim", self.extra_dim.get().to_variant()),
                (
                    "extra_dim_intensity",
                    self.extra_dim_intensity.get().to_variant(),
                ),
                ("keep_awake", self.keep_awake.get().to_variant()),
                ("keep_awake_until", self.keep_awake_until.get().to_variant()),
                ("recent_colors", self.recent_colors.get().to_variant()),
                (
                    "screen_record_audio",
                    self.screen_record_audio.get().to_variant(),
                ),
                ("disk_usage_mount", self.disk_usage_mount.get().to_variant()),
            ])
        }
    }

    /// The built-in default of `key` as the prop's variant (`T`'s GVariant type).
    fn default_variant<T: ToVariant + FromVariant>(key: &str) -> Variant {
        default_of::<T>(key).unwrap().to_variant()
    }

    #[test]
    fn in_memory_settings_hold_every_keys_default() {
        let settings = Settings::in_memory(true);
        assert!(settings.ready.get());
        assert!(!Settings::in_memory(false).ready.get());
        assert!(settings.source().is_none());
        let values = settings.variants();
        // Every shell key of the catalogue but the one-time markers and the child sections is a prop.
        let catalogue = catalogue::catalogue();
        let shell_keys: Vec<String> = catalogue
            .keys()
            .filter(|desc| {
                desc.legacy_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("/org/hyperde/shell/"))
                    && desc.path.0.len() == 1
                    && desc.path.0[0] != "theme_wallpaper_adopted"
            })
            .map(|desc| desc.path.0[0].clone())
            .collect();
        let props: Vec<String> = values.keys().map(|key| (*key).to_owned()).collect();
        let mut sorted = shell_keys.clone();
        sorted.sort();
        assert_eq!(props, sorted, "no key more, no key less");
        // Core/Settings.qml's JsonAdapter defaults, read through the props.
        assert_eq!(settings.seed_color.get(), "#6750A4");
        assert!(settings.dark_mode.get());
        assert!(settings.draw_wallpaper.get());
        assert_eq!(settings.color_scheme.get(), "scheme-tonal-spot");
        assert_eq!(settings.home_items.get(), "{}");
        assert_eq!(settings.display_size.get(), 1.0);
        assert_eq!(settings.night_light_temperature.get(), 4000);
        assert_eq!(settings.disk_usage_mount.get(), "/");
        assert_eq!(
            values["night_light_temperature"],
            default_variant::<u32>("night_light_temperature")
        );
        assert_eq!(
            values["keep_awake_until"],
            default_variant::<i64>("keep_awake_until")
        );
    }

    #[test]
    fn bound_settings_hold_the_built_in_defaults_without_files() {
        let fixture = LuaFixture::new("settings-defaults");
        let source = fixture.source();
        let settings = Settings::bind(&source).unwrap();
        assert!(settings.ready.get());
        assert_eq!(settings.variants(), Settings::in_memory(true).variants());
        assert!(!fixture.main_file().exists(), "reading writes nothing");
        assert!(!fixture.state_file().exists());
    }

    #[test]
    fn bound_settings_read_follow_and_write_their_keys() {
        let fixture = LuaFixture::new("settings-bind");
        // A value written before binding is read.
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ seed_color = \"#123456\" }\n",
        );
        let event_loop = EventLoop::new().unwrap();
        let source = fixture.attached_source(&event_loop);
        let settings = Settings::bind(&source).unwrap();
        assert!(settings.ready.get());
        assert_eq!(settings.seed_color.get(), "#123456");
        assert!(settings.dark_mode.get(), "an unset key is its default");

        // An external change (an editor's save of a module) reaches the prop.
        fixture.write(
            "hyper-shell.lua.d/50-theme.lua",
            "hypershell.config{ dark_mode = false }\n",
        );
        run_until(&event_loop, "dark_mode from the module", || {
            !settings.dark_mode.get()
        });

        // A value a module sets cannot be changed from the main file (the module ranks above it): the write is
        // refused, the prop goes back and no file changes.
        settings.dark_mode.set(true);
        assert!(!settings.dark_mode.get());
        assert_eq!(
            fixture.read("hyper-shell.lua.d/50-theme.lua"),
            "hypershell.config{ dark_mode = false }\n"
        );
        assert!(!fixture.read("hyper-shell.lua").contains("dark_mode"));
        // A value the main file sets is replaced there.
        settings.seed_color.set("#654321".to_owned());
        assert!(
            fixture
                .read("hyper-shell.lua")
                .contains("seed_color = \"#654321\""),
            "{}",
            fixture.read("hyper-shell.lua")
        );
        // A key set nowhere goes into the main file, after its literal config call.
        settings
            .wallpaper
            .set("/usr/share/backgrounds/a.png".into());
        let main = fixture.read("hyper-shell.lua");
        assert!(
            main.contains("seed_color = \"#654321\"")
                && main.contains("wallpaper = \"/usr/share/backgrounds/a.png\""),
            "{main}"
        );
        assert!(matches!(
            source.provenance(&KeyPath::parse_dotted("wallpaper")),
            Provenance::File { .. }
        ));

        // A write the catalogue rejects (beyond the range nightLight.js clamps to) puts the prop back and writes
        // nothing.
        settings.night_light_temperature.set(7000);
        assert_eq!(settings.night_light_temperature.get(), 4000);
        assert!(!fixture.read("hyper-shell.lua").contains("night_light"));

        // Runtime state goes to the state file, never into hyper-shell.lua.
        settings.do_not_disturb.set(true);
        settings.night_light.set(true);
        settings
            .apps_launched
            .set(BTreeMap::from([("org.example.App".to_owned(), 42)]));
        settings.keyboard_positions.set(BTreeMap::from([(
            "DP-1".to_owned(),
            KeyboardPosition { x: 10.0, y: 20.5 },
        )]));
        let state = fixture.read_state();
        assert!(
            state
                .starts_with("-- machine-written; do not edit; settings belong in hyper-shell.lua"),
            "{state}"
        );
        for expected in ["do_not_disturb = true", "night_light = true", "42"] {
            assert!(state.contains(expected), "{expected} in {state}");
        }
        let main = fixture.read("hyper-shell.lua");
        assert!(
            !main.contains("do_not_disturb") && !main.contains("night_light"),
            "{main}"
        );
        // Their own writes are no external change: after the debounce the props still hold the written values.
        settle(&event_loop, Duration::from_millis(300));
        assert!(settings.do_not_disturb.get() && settings.night_light.get());
        assert_eq!(
            settings.wallpaper.get(),
            "/usr/share/backgrounds/a.png",
            "the main file's echo"
        );

        // Another program (the settings app) writes the state file: the prop follows.
        let other = fixture.source();
        other
            .set(&KeyPath::parse_dotted("do_not_disturb"), Value::Bool(false))
            .unwrap();
        run_until(&event_loop, "do_not_disturb from the other writer", || {
            !settings.do_not_disturb.get()
        });
        assert_eq!(
            settings.keyboard_positions.get()["DP-1"],
            KeyboardPosition { x: 10.0, y: 20.5 },
            "the other writer's merge kept the shell's keys"
        );
    }

    #[test]
    fn a_value_set_by_code_is_locked_and_the_prop_put_back() {
        let fixture = LuaFixture::new("settings-computed");
        fixture.write(
            "hyper-shell.lua",
            "local size = 1.0\nhypershell.config{ display_size = size + 0.25 }\n",
        );
        let source = fixture.source();
        let settings = Settings::bind(&source).unwrap();
        assert_eq!(settings.display_size.get(), 1.25);
        let before = fixture.read("hyper-shell.lua");
        settings.display_size.set(1.5);
        assert_eq!(settings.display_size.get(), 1.25, "put back");
        assert_eq!(
            fixture.read("hyper-shell.lua"),
            before,
            "the file is unchanged"
        );
        let reason = source
            .writability(&KeyPath::parse_dotted("display_size"))
            .reason()
            .map(str::to_owned)
            .unwrap_or_default();
        assert!(
            reason.starts_with("Set by code in hyper-shell.lua:2"),
            "{reason}"
        );
    }

    #[test]
    fn safe_mode_reads_no_user_file_and_writes_only_state() {
        let fixture = LuaFixture::new("settings-safe-mode");
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ dark_mode = false }\n",
        );
        // HYPERDE_SAFE_MODE=1, and the hyper-shell binary's --safe-mode (`with_safe_mode`), both turn it on.
        for locations in [
            fixture.locations_with(&[("HYPERDE_SAFE_MODE", "1")]),
            fixture.locations().with_safe_mode(true),
        ] {
            assert!(locations.safe_mode);
            let source = source_at(locations, None);
            let settings = Settings::bind(&source).unwrap();
            assert!(settings.dark_mode.get(), "the user's file is not read");
            settings.seed_color.set("#ff0000".to_owned());
            assert_eq!(
                settings.seed_color.get(),
                "#6750A4",
                "settings are read-only"
            );
            assert_eq!(
                fixture.read("hyper-shell.lua"),
                "hypershell.config{ dark_mode = false }\n"
            );
            // The runtime state still works.
            settings.do_not_disturb.set(true);
            assert!(fixture.read_state().contains("do_not_disturb = true"));
            settings.do_not_disturb.set(false);
        }
        // Without the flag the user's file applies again.
        let settings =
            Settings::bind(&source_at(fixture.locations().with_safe_mode(false), None)).unwrap();
        assert!(!settings.dark_mode.get());
    }

    #[test]
    fn safe_mode_keeps_the_state_derived_from_the_defaults_in_memory() {
        use crate::core::theme::ThemeWallpaper;
        use crate::wallpaper::video::settings::WallpaperVideoSettings;

        let fixture = LuaFixture::new("settings-safe-mode-theme-wallpaper");
        // The user's still image, the video wallpaper on, the colours taken from the image before the video started;
        // the upgrade has not run yet.
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ wallpaper = \"/pictures/b.png\", wallpaper_video = { enabled = true } }\n",
        );
        let state = "return { version = 1, values = { theme_wallpaper = \"/pictures/a.png\" } }\n";
        std::fs::create_dir_all(fixture.state_dir()).unwrap();
        std::fs::write(fixture.state_file(), state).unwrap();
        let adopted = |source: &LuaSettings| {
            source
                .get(&KeyPath::parse_dotted("theme_wallpaper_adopted"))
                .unwrap()
        };

        // Safe mode: the defaults' wallpaper (none) and no video. The keeper follows that wallpaper in memory, the
        // upgrade does not run, and the state file keeps what the user's settings gave.
        let source = source_at(fixture.locations().with_safe_mode(true), None);
        let settings = Settings::bind(&source).unwrap();
        assert_eq!(settings.wallpaper.get(), "");
        assert_eq!(
            settings.theme_wallpaper.get(),
            "/pictures/a.png",
            "the state file's value"
        );
        assert!(!settings.adopt_theme_wallpaper());
        let _keeper = ThemeWallpaper::keep(&settings, WallpaperVideoSettings::open(&source));
        assert_eq!(settings.theme_wallpaper.get(), "", "in memory");
        assert_eq!(adopted(&source), Value::Bool(false));
        assert_eq!(
            std::fs::read_to_string(fixture.state_file()).unwrap(),
            state
        );
        // The runtime state is still written.
        settings.do_not_disturb.set(true);
        assert!(fixture.read_state().contains("do_not_disturb = true"));
        assert!(
            fixture
                .read_state()
                .contains("theme_wallpaper = \"/pictures/a.png\"")
        );
        drop(_keeper);
        drop(settings);

        // The next normal start runs the upgrade on the user's image (taken as it is while the video plays); had safe
        // mode run it, the defaults' empty wallpaper would have been taken for good.
        let source = fixture.source();
        let settings = Settings::bind(&source).unwrap();
        let _keeper = ThemeWallpaper::keep(&settings, WallpaperVideoSettings::open(&source));
        assert_eq!(settings.theme_wallpaper.get(), "/pictures/b.png");
        assert_eq!(adopted(&source), Value::Bool(true));
        drop(_keeper);
        drop(settings);

        // After the upgrade: safe mode, then a normal start while the video plays keeps the colours' image.
        let state = "return { version = 1, values = { theme_wallpaper = \"/pictures/a.png\", \
                     theme_wallpaper_adopted = true } }\n";
        std::fs::write(fixture.state_file(), state).unwrap();
        for safe_mode in [true, false] {
            let source = source_at(fixture.locations().with_safe_mode(safe_mode), None);
            let settings = Settings::bind(&source).unwrap();
            let _keeper = ThemeWallpaper::keep(&settings, WallpaperVideoSettings::open(&source));
            let expected = if safe_mode { "" } else { "/pictures/a.png" };
            assert_eq!(
                settings.theme_wallpaper.get(),
                expected,
                "safe mode {safe_mode}"
            );
        }
        assert_eq!(
            std::fs::read_to_string(fixture.state_file()).unwrap(),
            state
        );
    }

    #[test]
    fn the_main_file_override_replaces_only_the_users_main_file() {
        let fixture = LuaFixture::new("settings-override");
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ dark_mode = false }\n",
        );
        let other = fixture.path().join("elsewhere/shell.lua");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "hypershell.config{ seed_color = \"#00ff00\" }\n").unwrap();
        std::fs::create_dir_all(fixture.path().join("elsewhere/shell.lua.d")).unwrap();
        std::fs::write(
            fixture.path().join("elsewhere/shell.lua.d/10-x.lua"),
            "hypershell.config{ frame_scale = 1.5 }\n",
        )
        .unwrap();
        let settings =
            Settings::bind(&source_at(fixture.locations(), Some(other.clone()))).unwrap();
        assert!(settings.dark_mode.get(), "$CFG/hyper-shell.lua is not read");
        assert_eq!(settings.seed_color.get(), "#00ff00");
        assert_eq!(
            settings.frame_scale.get(),
            1.5,
            "FILE.d is the module directory"
        );
        // Writes go into the override.
        settings.draw_wallpaper.set(false);
        assert!(
            std::fs::read_to_string(&other)
                .unwrap()
                .contains("draw_wallpaper = false")
        );
        assert!(!fixture.read("hyper-shell.lua").contains("draw_wallpaper"));
    }

    #[test]
    fn a_state_file_that_cannot_be_written_keeps_values_in_memory() {
        let fixture = LuaFixture::new("settings-unwritable-state");
        // A regular file where $STATE should be: no state file can be made below it.
        std::fs::write(fixture.state_dir(), "not a directory").unwrap();
        let source = fixture.source();
        let settings = Settings::bind(&source).unwrap();
        settings.dock_defaults_applied.set(true);
        assert!(settings.dock_defaults_applied.get(), "kept in memory");
        settings.pinned_apps.set(vec!["org.example.App".to_owned()]);
        assert_eq!(settings.pinned_apps.get(), ["org.example.App"]);
        // A refused setting is still put back: safe mode is a decision, not a failure.
        let safe =
            Settings::bind(&source_at(fixture.locations().with_safe_mode(true), None)).unwrap();
        safe.dark_mode.set(false);
        assert!(safe.dark_mode.get());
    }

    #[test]
    fn the_upgrade_takes_the_wallpaper_into_theme_wallpaper_once_across_starts() {
        let fixture = LuaFixture::new("settings-theme-wallpaper-upgrade");
        let set_wallpaper = |path: Option<&str>| match path {
            Some(path) => fixture.write(
                "hyper-shell.lua",
                &format!("hypershell.config{{ wallpaper = \"{path}\" }}\n"),
            ),
            None => fixture.write("hyper-shell.lua", ""),
        };
        let start = || Settings::bind(&fixture.source()).unwrap();
        let adopted = || {
            fixture
                .source()
                .get(&KeyPath::parse_dotted("theme_wallpaper_adopted"))
                .unwrap()
        };
        // Before the upgrade: an image, theme_wallpaper never set, the flag unset.
        set_wallpaper(Some("/pictures/a.png"));
        let settings = start();
        assert!(settings.adopt_theme_wallpaper());
        assert_eq!(settings.theme_wallpaper.get(), "/pictures/a.png");
        assert!(
            fixture
                .read_state()
                .contains("theme_wallpaper = \"/pictures/a.png\"")
        );
        assert_eq!(adopted(), Value::Bool(true));
        assert!(!settings.adopt_theme_wallpaper(), "once per start, too");
        assert!(
            !fixture.read("hyper-shell.lua").contains("theme_wallpaper"),
            "state keys stay out of hyper-shell.lua"
        );
        drop(settings);
        // The next start, after the image changed (as while the video wallpaper played): the flag is set.
        set_wallpaper(Some("/pictures/b.png"));
        let settings = start();
        assert!(!settings.adopt_theme_wallpaper());
        assert_eq!(settings.theme_wallpaper.get(), "/pictures/a.png");
        // theme_wallpaper reset (the settings app's Reset), then a new image while the video wallpaper plays: the
        // next start does not take it, the colours stay at the seed.
        settings
            .source()
            .unwrap()
            .reset(&KeyPath::parse_dotted("theme_wallpaper"))
            .unwrap();
        drop(settings);
        set_wallpaper(Some("/pictures/c.png"));
        let settings = start();
        assert!(!settings.adopt_theme_wallpaper());
        assert_eq!(settings.theme_wallpaper.get(), "");
        drop(settings);

        // A first start without an image sets the flag too, so that an image chosen later is not taken as a first
        // run either.
        std::fs::remove_file(fixture.state_file()).unwrap();
        set_wallpaper(None);
        let settings = start();
        assert!(settings.adopt_theme_wallpaper());
        assert_eq!(settings.theme_wallpaper.get(), "");
        assert_eq!(adopted(), Value::Bool(true));
        drop(settings);
        set_wallpaper(Some("/pictures/d.png"));
        let settings = start();
        assert!(!settings.adopt_theme_wallpaper());
        assert_eq!(settings.theme_wallpaper.get(), "");
    }

    #[test]
    fn displays_read_their_diagonals() {
        let fixture = LuaFixture::new("settings-displays");
        fixture.write(
            "hyper-shell.lua",
            "hypershell.config{ displays = { [\"DP-1\"] = { diagonal = 27 } } }\n",
        );
        let settings = Settings::bind(&fixture.source()).unwrap();
        assert_eq!(settings.display_diagonal("DP-1"), Some(27.0));
        assert_eq!(settings.display_diagonal("HDMI-A-1"), None);
        assert_eq!(
            settings.display("DP-1"),
            Some(serde_json::json!({ "diagonal": 27.0 }))
        );
    }
}
