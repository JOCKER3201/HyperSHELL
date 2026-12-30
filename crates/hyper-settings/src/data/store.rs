// hyper-shell, no QML counterpart: the values of every key (docs/SETTINGS.md section 7; the settings specification's
// section 6): `hyper-shell.lua`, `hyperde.lua` and the shell's state file evaluated in the application through
// hypertk-luaconf (one `LuaSettings` per data program, watched on the App's loop), HyperWM's options and lists from
// its reports over IPC (`j/configsources`, `j/configfiles`, `j/configerrors`; the application never evaluates
// `hyperwm.lua`), and the one remaining direct dconf write, the HTTP proxy password (section 9.3). Every key is a
// reactive value with its lock reason (with the file and line that set it), its badge and its persistent banners.
// HyperDE's keys and its services list come from `hyperde.lua` through the HyperDE catalogue (a `CatalogueSource`):
// its values are checked as the session manager checks them before they are written, its badges say when a change
// applies (section 3.7), and its services are written by the list writer from the report of the app's own evaluation.
// `Store::in_memory` keeps values in memory for the item tests.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::core::EventLoop;
use hypertk::dconf::{Client, Variant};
use hypertk::luaconf::catalogue::{Apply, Storage};
use hypertk::luaconf::paths::{Locations, Program};
use hypertk::luaconf::plan::LayerKind;
use hypertk::luaconf::report::{ConfigError, FileReport, FileStatusReport, FilesReport};
use hypertk::luaconf::value::{KeyPath, Value};
use hypertk::luaconf::watch::Debounce;
use hypertk::luaconf::write::{SettingsLock, WriteError, read_for_edit, write_atomic};
use hypertk::settings::writer::{SAFE_MODE_REASON, key_rules_for};
use hypertk::settings::{
    LuaSettings, LuaSettingsOptions, Provenance, SettingError, coerce_variant,
    main_override_from_env,
};
use hypertk::{App, Memo, Prop, Signal, Subscription};

use crate::data::catalogue::{CatalogueSource, ShellCatalogue};
use crate::data::hyperwm::{self, HyperwmList, HyperwmOption, entry_variant, option_variant};
use crate::data::hyperwm_writer::{EditableList, HyperwmWriter, Written};
use crate::data::ipc::{HyperwmReports, ReportClient};
use crate::data::schema::{KeyInfo, KeyRef, SchemaModel};

/// The lock reason of HyperWM's rows while HyperWM does not answer (the settings app never evaluates `hyperwm.lua`).
pub const HYPERWM_NOT_RUNNING: &str = "HyperWM is not running";
/// The badge of a HyperWM row whose value was changed at run time.
pub const RUNTIME_BADGE: &str =
    "changed at run time (hyperctl keyword); the file's value applies after a reload";
/// The notice and badge of a HyperWM row saved while HyperWM does not reload by itself (`misc:disable_autoreload`).
pub const NEXT_RELOAD: &str = "saved; applies at the next reload";
/// The badge of a HyperDE key that applies at the next login.
pub const NEXT_LOGIN_BADGE: &str = "applies at the next login";
/// The badge of a HyperDE key that applies at once.
pub const LIVE_BADGE: &str = "applies at once";
/// The note before the fields of a list entry that apply at once while the others apply at the next login.
pub const PARTLY_LIVE: &str = "applies at the next login; at once:";
/// The lock reason of the proxy password without a dconf client.
pub const NO_SECRET_STORE: &str = "dconf is not available, so the password cannot be saved (passwords are never written to settings files)";
/// The safe-mode banner.
pub const SAFE_MODE_BANNER: &str =
    "Safe mode: your settings files are not loaded, and nothing can be changed here.";
/// Why a list written since HyperWM's last report cannot change again until HyperWM has reloaded it.
pub const LIST_PENDING: &str = "HyperWM has not applied the last change of this list yet; change it again once it has reloaded";
/// The same while HyperWM does not reload by itself (`misc:disable_autoreload`): the list is locked until a reload.
pub const LIST_NEXT_RELOAD: &str = "saved; the last change of this list applies at the next reload, and the list can change again after it";
/// How long a request to HyperWM may take.
pub const IPC_TIMEOUT: Duration = Duration::from_millis(800);

/// A write or reset that did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// No such key in the model.
    NoKey(String),
    /// The value does not fit the key (type, range, choices); the sentence of `KeyInfo::validate`.
    Invalid(String),
    /// The key cannot be written now (the store is read-only).
    NotWritable(String),
    /// The key is locked; the reason names what locks it ("Set by code in hyperwm.lua.d/20-gaps.lua:12").
    Locked { key: String, reason: String },
    /// The file changed on disk while it was written; the file as people read it.
    Conflict(String),
    /// The write failed; the error's text.
    Io(String),
}

impl fmt::Display for StoreError {
    /// The snackbar's sentence (docs/SETTINGS.md section 6.3).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NoKey(path) => write!(f, "no key {path}"),
            StoreError::Invalid(sentence) => f.write_str(sentence),
            StoreError::NotWritable(path) => write!(f, "{path} is locked"),
            StoreError::Locked { reason, .. } => f.write_str(reason),
            StoreError::Conflict(file) => {
                write!(f, "{file} changed on disk; your change was not saved")
            }
            StoreError::Io(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for StoreError {}

/// What a persistent banner is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    /// Safe mode: the application is read-only.
    SafeMode,
    /// A settings file failed to load.
    FailingFile,
    /// The settings cannot be read or written at all.
    Unavailable,
}

/// A persistent banner over the pages (not a snackbar): it stays while its cause does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    /// What it is about.
    pub kind: BannerKind,
    /// The sentence.
    pub text: String,
}

/// What a Lua store is made of.
pub struct LuaStoreOptions {
    /// Where the files are (`Locations::from_env` in the application, `Locations::from_vars` in tests).
    pub locations: Locations,
    /// The shell's main file instead of `$CFG/hyper-shell.lua` (`$HYPER_SHELL_CONFIG`).
    pub shell_override: Option<PathBuf>,
    /// HyperDE's catalogue (`data::hyperde::HyperdeCatalogue` in the application; `None`: HyperDE's rows show their
    /// defaults, read-only).
    pub hyperde: Option<Rc<dyn CatalogueSource>>,
    /// HyperWM's request socket (`None`: HyperWM's rows are read-only, "HyperWM is not running").
    pub hyperwm: Option<PathBuf>,
    /// The dconf client the proxy password is written with (`None`: that row is read-only).
    pub secrets: Option<Rc<Client>>,
    /// The file watchers' debounce.
    pub debounce: Debounce,
    /// How long a request to HyperWM may take.
    pub ipc_timeout: Duration,
}

impl LuaStoreOptions {
    /// The options with the defaults: no override, no HyperDE catalogue (see [`LuaStoreOptions::with_hyperde`]), no
    /// HyperWM, no dconf.
    pub fn new(locations: Locations) -> LuaStoreOptions {
        LuaStoreOptions {
            locations,
            shell_override: None,
            hyperde: None,
            hyperwm: None,
            secrets: None,
            debounce: Debounce::default(),
            ipc_timeout: IPC_TIMEOUT,
        }
    }

    /// The same options with HyperDE's catalogue (`hyperde.lua`, the application's).
    pub fn with_hyperde(mut self) -> LuaStoreOptions {
        self.hyperde = Some(Rc::new(crate::data::hyperde::HyperdeCatalogue));
        self
    }
}

/// Where a key's value lives.
#[derive(Clone, Debug)]
enum Route {
    /// A key of a data program's files or of its state file.
    Data(DataProgram, KeyPath),
    /// The proxy password, in its dconf key.
    Secret(String),
    /// One of HyperWM's options.
    Option(&'static HyperwmOption),
    /// One of HyperWM's lists.
    List(HyperwmList),
    /// An entry list of a data program (HyperDE's services).
    DataList(DataProgram, Rc<dyn EditableList>),
    /// Nothing the store can read (a key of a catalogue that is not linked).
    Unknown,
}

/// A data program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DataProgram {
    Shell,
    HyperDe,
}

/// A key's state now.
struct Read {
    value: Variant,
    set: bool,
    lock: Option<String>,
    badge: Option<String>,
}

/// HyperWM's side of a Lua store.
struct HyperwmSide {
    client: Option<ReportClient>,
    /// The last reports (`None`: HyperWM does not answer).
    reports: RefCell<Option<HyperwmReports>>,
    /// Why there are no reports.
    missing: RefCell<String>,
    writer: HyperwmWriter,
    /// Values written and not reported back yet, by id (shown until HyperWM's next reports).
    pending: RefCell<HashMap<String, Variant>>,
    /// The statements written since HyperWM's last reload (whose errors are reported after it).
    written: RefCell<Vec<Written>>,
}

/// The Lua backend.
struct LuaBackend {
    locations: Locations,
    shell: LuaSettings,
    hyperde: Option<(Rc<dyn CatalogueSource>, LuaSettings)>,
    secrets: Option<Rc<Client>>,
    hyperwm: HyperwmSide,
}

/// Where the values live.
enum Backend {
    /// Memory: the written values by key path (validated as the files would be); every key writable, or every key
    /// locked with `locked` (a store whose settings cannot be read).
    Memory {
        values: RefCell<HashMap<String, Variant>>,
        locked: Option<String>,
    },
    /// The settings files, HyperWM's reports and the proxy password's dconf key.
    Lua(Box<LuaBackend>),
}

/// What the store and its values share.
struct Shared {
    backend: Backend,
    /// Cached values by key path (created on first use).
    values: RefCell<HashMap<String, KeyValue>>,
    errors: Signal<StoreError>,
    notices: Signal<String>,
    banners: Prop<Vec<Banner>>,
    /// What keeps the watches.
    subscriptions: RefCell<Vec<Subscription>>,
}

/// The display form of a path below a directory (relative when inside it).
fn display_under(dir: &Path, path: &Path) -> String {
    let relative = path
        .strip_prefix(dir)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let real = std::fs::canonicalize(dir).ok()?;
            path.strip_prefix(real).ok().map(Path::to_path_buf)
        });
    match relative {
        Some(relative) if !relative.as_os_str().is_empty() => relative.display().to_string(),
        _ => path.display().to_string(),
    }
}

/// A store error from a settings error.
fn store_error(error: SettingError) -> StoreError {
    match error {
        SettingError::UnknownKey(key) => StoreError::NoKey(key),
        SettingError::Type(message) => StoreError::Invalid(message),
        SettingError::Locked { key, reason } => StoreError::Locked { key, reason },
        SettingError::Conflict { file } => StoreError::Conflict(file),
        SettingError::Write(message) | SettingError::Unavailable(message) => {
            StoreError::Io(message)
        }
        other => StoreError::Io(other.to_string()),
    }
}

impl LuaBackend {
    /// The settings source of a data program.
    fn data(&self, program: DataProgram) -> Option<&LuaSettings> {
        match program {
            DataProgram::Shell => Some(&self.shell),
            DataProgram::HyperDe => self.hyperde.as_ref().map(|(_, settings)| settings),
        }
    }

    /// Where a key's value lives.
    fn route(&self, key: &KeyRef) -> Route {
        let id = key.path();
        if id.starts_with('/') {
            let Some(legacy) = hyper_shell_logic::catalogue::resolve_legacy_id(id) else {
                return Route::Unknown;
            };
            if legacy.desc.secret {
                return Route::Secret(id.to_owned());
            }
            return Route::Data(DataProgram::Shell, legacy.path);
        }
        if let Some((source, _)) = &self.hyperde {
            if let Some(list) = source.list(id) {
                return Route::DataList(DataProgram::HyperDe, list);
            }
            if let Some(path) = source.resolve(id) {
                return Route::Data(DataProgram::HyperDe, path);
            }
        }
        if id.starts_with(hyperwm::LIST_PREFIX)
            && let Some(list) = hyperwm::list(id)
        {
            return Route::List(list);
        }
        match hyperwm::option(id) {
            Some(option) => Route::Option(option),
            None => Route::Unknown,
        }
    }

    /// The display form of a path below the configuration directory.
    fn display(&self, path: &Path) -> String {
        display_under(&self.locations.config_dir, path)
    }

    /// A key's state now.
    fn read(&self, info: &KeyInfo) -> Read {
        let safe = self
            .locations
            .safe_mode
            .then(|| SAFE_MODE_REASON.to_owned());
        match self.route(&info.key) {
            Route::Data(program, key) => {
                let Some(settings) = self.data(program) else {
                    return unknown(info);
                };
                let provenance = settings.provenance(&key);
                let value = match (program, &self.hyperde, settings.catalogue().get(&key)) {
                    (DataProgram::HyperDe, Some((source, _)), Some(desc)) => {
                        let unset = matches!(provenance, Provenance::Builtin)
                            .then(|| source.unset_value(desc, self.locations.mode))
                            .flatten();
                        unset
                            .or_else(|| settings.get(&key).ok())
                            .and_then(|value| source.value_variant(desc, &value, &info.value_type))
                    }
                    _ => settings
                        .get_variant(&key)
                        .ok()
                        .and_then(|value| coerce_variant(&value, &info.value_type)),
                }
                .unwrap_or_else(|| info.default.clone());
                let set = match provenance {
                    Provenance::File { layer, .. } => {
                        matches!(layer, LayerKind::Main | LayerKind::Module)
                    }
                    Provenance::StateFile { .. } => true,
                    _ => false,
                };
                let lock = safe.or_else(|| settings.writability(&key).reason().map(str::to_owned));
                let badge = match program {
                    DataProgram::Shell => None,
                    DataProgram::HyperDe => {
                        settings.catalogue().get(&key).map(|desc| match desc.apply {
                            Apply::Live => LIVE_BADGE.to_owned(),
                            Apply::NextLogin => NEXT_LOGIN_BADGE.to_owned(),
                        })
                    }
                };
                Read {
                    value,
                    set,
                    lock,
                    badge,
                }
            }
            Route::Secret(path) => {
                let stored = self
                    .secrets
                    .as_ref()
                    .and_then(|client| client.read(&path))
                    .filter(|value| value.variant_type() == info.value_type);
                Read {
                    set: stored.is_some(),
                    value: stored.unwrap_or_else(|| info.default.clone()),
                    lock: safe
                        .or_else(|| self.secrets.is_none().then(|| NO_SECRET_STORE.to_owned())),
                    badge: None,
                }
            }
            Route::Option(option) => self.read_option(info, option),
            Route::List(list) => self.read_list(info, list),
            Route::DataList(program, list) => self.read_data_list(info, program, list.as_ref()),
            Route::Unknown => unknown(info),
        }
    }

    /// The report of a data program's current generation, in the form the list writer reads (HyperWM's).
    fn data_reports(&self, program: DataProgram) -> Option<HyperwmReports> {
        let snapshot = self.data(program)?.snapshot();
        Some(HyperwmReports {
            sources: snapshot.sources_report(),
            files: snapshot.files_report(),
            errors: Vec::new(),
        })
    }

    /// A data program's entry list from its current generation.
    fn read_data_list(
        &self,
        info: &KeyInfo,
        program: DataProgram,
        list: &dyn EditableList,
    ) -> Read {
        let Some(reports) = self.data_reports(program) else {
            return unknown(info);
        };
        let entries = HyperwmWriter::entries(&reports, list);
        let value = Variant::Array(
            hypertk::dconf::VariantType::new("a{sv}").expect("a{sv} is a type"),
            entries
                .iter()
                .map(|entry| list.entry_variant(&entry.fields))
                .collect(),
        );
        let set = entries
            .iter()
            .any(|entry| matches!(entry.origin.layer, LayerKind::Main | LayerKind::Module));
        let lock = (reports.files.safe_mode || self.locations.safe_mode)
            .then(|| SAFE_MODE_REASON.to_owned());
        let badge = match (&self.hyperde, &info.kind) {
            (Some((source, _)), crate::data::schema::KeyKind::DictList { fields })
                if program == DataProgram::HyperDe =>
            {
                list_badge(source.as_ref(), &list.lua_name(), fields)
            }
            _ => None,
        };
        Read {
            value,
            set,
            lock,
            badge,
        }
    }

    /// An option's state from HyperWM's reports.
    fn read_option(&self, info: &KeyInfo, option: &'static HyperwmOption) -> Read {
        let side = &self.hyperwm;
        let reports = side.reports.borrow();
        let Some(reports) = reports.as_ref() else {
            return Read {
                value: info.default.clone(),
                set: false,
                lock: Some(side.missing.borrow().clone()),
                badge: None,
            };
        };
        let source = reports
            .sources
            .options
            .iter()
            .find(|source| source.key == option.id);
        let runtime = reports
            .sources
            .runtime
            .iter()
            .rev()
            .find(|runtime| runtime.key.as_deref() == Some(option.id.as_str()));
        let pending = side.pending.borrow().get(&option.id).cloned();
        let value = pending
            .clone()
            .or_else(|| runtime.and_then(|runtime| option_variant(option, &runtime.value)))
            .or_else(|| source.and_then(|source| option_variant(option, &source.value)))
            .unwrap_or_else(|| info.default.clone());
        // A value written and not reported back yet is set in a file now.
        let set = pending.is_some()
            || source.is_some_and(|source| {
                matches!(source.origin.layer, LayerKind::Main | LayerKind::Module)
            });
        let badge = if pending.is_some() && !reports.files.autoreload {
            Some(NEXT_RELOAD.to_owned())
        } else if runtime.is_some() && pending.is_none() {
            Some(RUNTIME_BADGE.to_owned())
        } else {
            None
        };
        Read {
            value,
            set,
            lock: side.writer.lock_reason(reports, option),
            badge,
        }
    }

    /// A list's state from HyperWM's reports.
    fn read_list(&self, info: &KeyInfo, list: HyperwmList) -> Read {
        let side = &self.hyperwm;
        let reports = side.reports.borrow();
        let Some(reports) = reports.as_ref() else {
            return Read {
                value: info.default.clone(),
                set: false,
                lock: Some(side.missing.borrow().clone()),
                badge: None,
            };
        };
        let entries = HyperwmWriter::entries(reports, &list);
        let pending = side.pending.borrow().get(&list.id()).cloned();
        let value = pending.clone().unwrap_or_else(|| {
            Variant::Array(
                hypertk::dconf::VariantType::new("a{sv}").expect("a{sv} is a type"),
                entries
                    .iter()
                    .map(|entry| entry_variant(list, &entry.fields))
                    .collect(),
            )
        });
        let set = entries
            .iter()
            .any(|entry| matches!(entry.origin.layer, LayerKind::Main | LayerKind::Module));
        let runtime = reports
            .sources
            .runtime
            .iter()
            .any(|runtime| runtime.list.as_deref() == Some(list.lua_name().as_str()));
        let lock = if reports.files.safe_mode || self.locations.safe_mode {
            Some(SAFE_MODE_REASON.to_owned())
        } else if pending.is_some() && !reports.files.autoreload {
            // Without autoreload the reports stay older than the files until a reload by hand.
            Some(LIST_NEXT_RELOAD.to_owned())
        } else {
            None
        };
        let badge = if pending.is_some() && !reports.files.autoreload {
            Some(NEXT_RELOAD.to_owned())
        } else if runtime {
            Some(RUNTIME_BADGE.to_owned())
        } else {
            None
        };
        Read {
            value,
            set,
            lock,
            badge,
        }
    }

    /// Asks HyperWM for its reports again; `true` when it answered.
    fn fetch(&self) -> bool {
        let side = &self.hyperwm;
        let Some(client) = &side.client else {
            *side.reports.borrow_mut() = None;
            return false;
        };
        match client.fetch() {
            Ok(reports) => {
                *side.reports.borrow_mut() = Some(reports);
                true
            }
            Err(error) => {
                log::debug!("settings: HyperWM's settings reports: {error}");
                *side.reports.borrow_mut() = None;
                *side.missing.borrow_mut() = HYPERWM_NOT_RUNNING.to_owned();
                false
            }
        }
    }

    /// The banners now.
    fn banners(&self) -> Vec<Banner> {
        let mut banners = Vec::new();
        if self.locations.safe_mode {
            banners.push(Banner {
                kind: BannerKind::SafeMode,
                text: SAFE_MODE_BANNER.to_owned(),
            });
        }
        let mut sources: Vec<&LuaSettings> = vec![&self.shell];
        sources.extend(self.hyperde.as_ref().map(|(_, settings)| settings));
        for settings in sources {
            let report = settings.snapshot().files_report();
            banners.extend(file_banners(&report, |path| self.display(path)));
            if let Some(error) = settings.state_error() {
                banners.push(Banner {
                    kind: BannerKind::FailingFile,
                    text: error_text(&error, |path| self.display(path)),
                });
            }
        }
        if let Some(reports) = self.hyperwm.reports.borrow().as_ref() {
            let dir = reports.files.config_dir.clone();
            banners.extend(file_banners(&reports.files, |path| {
                display_under(&dir, path)
            }));
        }
        banners
    }
}

/// The badge of a data program's list: when a change of its entries applies, from its fields' apply times (all at
/// once, all at the next login, or the fields that apply at once named).
fn list_badge(
    source: &dyn CatalogueSource,
    list: &str,
    fields: &[crate::data::schema::FieldInfo],
) -> Option<String> {
    let applies: Vec<(&str, Apply)> = fields
        .iter()
        .filter_map(|field| Some((field.name.as_str(), source.list_apply(list, &field.name)?)))
        .collect();
    if applies.is_empty() {
        return None;
    }
    let live: Vec<&str> = applies
        .iter()
        .filter(|(_, apply)| *apply == Apply::Live)
        .map(|(name, _)| *name)
        .collect();
    Some(if live.len() == applies.len() {
        LIVE_BADGE.to_owned()
    } else if live.is_empty() {
        NEXT_LOGIN_BADGE.to_owned()
    } else {
        format!("{PARTLY_LIVE} {}", live.join(", "))
    })
}

/// An unknown key: its default, read-only.
fn unknown(info: &KeyInfo) -> Read {
    Read {
        value: info.default.clone(),
        set: false,
        lock: Some(format!("{} is not available", info.key.path())),
        badge: None,
    }
}

/// A configuration error as a sentence: `file:line: message` with the file as people read it.
fn error_text(error: &ConfigError, display: impl Fn(&Path) -> String) -> String {
    match (&error.file, error.line) {
        (Some(file), Some(line)) => format!("{}:{line}: {}", display(file), error.message),
        (Some(file), None) => format!("{}: {}", display(file), error.message),
        _ => error.message.clone(),
    }
}

/// The banners of a files report: one per file that did not load.
fn file_banners(report: &FilesReport, display: impl Fn(&Path) -> String) -> Vec<Banner> {
    report
        .files
        .iter()
        .filter(|file| file.status != FileStatusReport::Ok)
        .map(|file: &FileReport| {
            let error = file
                .error
                .as_ref()
                .map_or_else(|| display(&file.path), |error| error_text(error, &display));
            let text = match file.status {
                FileStatusReport::ReusedLastGood => {
                    format!(
                        "{error} ({} keeps its last good settings)",
                        display(&file.path)
                    )
                }
                FileStatusReport::Skipped | FileStatusReport::Refused => {
                    format!("{error} ({} is not loaded)", display(&file.path))
                }
                FileStatusReport::Ok => error,
            };
            Banner {
                kind: BannerKind::FailingFile,
                text,
            }
        })
        .collect()
}

impl Shared {
    /// A key's state now.
    fn read(&self, info: &KeyInfo) -> Read {
        match &self.backend {
            Backend::Memory { values, locked } => match values.borrow().get(info.key.path()) {
                Some(value) => Read {
                    value: value.clone(),
                    set: true,
                    lock: locked.clone(),
                    badge: None,
                },
                None => Read {
                    value: info.default.clone(),
                    set: false,
                    lock: locked.clone(),
                    badge: None,
                },
            },
            Backend::Lua(lua) => lua.read(info),
        }
    }

    /// Re-reads every cached value and the banners (after a generation, a write or HyperWM's reports).
    fn refresh_all(&self) {
        let values: Vec<KeyValue> = self.values.borrow().values().cloned().collect();
        hypertk::batch(|| {
            for value in values {
                value.refresh(self);
            }
            if let Backend::Lua(lua) = &self.backend {
                let banners = lua.banners();
                if self.banners.get_untracked() != banners {
                    self.banners.set(banners);
                }
            }
        });
    }

    /// Emits an error and returns it.
    fn fail(&self, error: StoreError) -> StoreError {
        self.errors.emit(error.clone());
        error
    }
}

/// The keys' values (docs/SETTINGS.md section 7).
pub struct Store {
    model: Rc<SchemaModel>,
    shared: Rc<Shared>,
}

impl Store {
    fn with_backend(model: Rc<SchemaModel>, backend: Backend) -> Store {
        Store {
            model,
            shared: Rc::new(Shared {
                backend,
                values: RefCell::new(HashMap::new()),
                errors: Signal::new(),
                notices: Signal::new(),
                banners: Prop::new(Vec::new()),
                subscriptions: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Values in memory, validated as the files would be, every key writable (the item tests).
    pub fn in_memory(model: Rc<SchemaModel>) -> Store {
        Store::with_backend(
            model,
            Backend::Memory {
                values: RefCell::new(HashMap::new()),
                locked: None,
            },
        )
    }

    /// The application's store when its settings cannot be read at all (the directories do not resolve): the
    /// defaults, every key read-only with `reason`, and a banner.
    pub fn unavailable(model: Rc<SchemaModel>, reason: impl fmt::Display) -> Store {
        let reason = reason.to_string();
        log::warn!("settings: the settings files are not available: {reason}");
        let store = Store::with_backend(
            model,
            Backend::Memory {
                values: RefCell::new(HashMap::new()),
                locked: Some(format!("the settings are not available: {reason}")),
            },
        );
        store.shared.banners.set(vec![Banner {
            kind: BannerKind::Unavailable,
            text: format!("Changes are not saved: the settings files are not available ({reason})"),
        }]);
        store
    }

    /// The settings files under `options.locations`: the shell's files and state file (and HyperDE's with its
    /// catalogue) evaluated now, HyperWM's reports asked for now; with `event_loop`, the files are watched and every
    /// generation shows at once.
    pub fn lua(
        model: Rc<SchemaModel>,
        options: LuaStoreOptions,
        event_loop: Option<&EventLoop>,
    ) -> Store {
        let LuaStoreOptions {
            locations,
            shell_override,
            hyperde,
            hyperwm,
            secrets,
            debounce,
            ipc_timeout,
        } = options;
        let data_options = |api| {
            let mut options = LuaSettingsOptions::new(api, locations.clone());
            options.debounce = debounce;
            options
        };
        let shell = {
            let mut options = data_options(ShellCatalogue::api());
            options.main_override = shell_override;
            LuaSettings::new(options)
        };
        let hyperde = hyperde.map(|source| {
            let settings = LuaSettings::new(data_options(source.data_api()));
            (source, settings)
        });
        let backend = LuaBackend {
            hyperwm: HyperwmSide {
                client: hyperwm.map(|socket| ReportClient::new(socket, ipc_timeout)),
                reports: RefCell::new(None),
                missing: RefCell::new(HYPERWM_NOT_RUNNING.to_owned()),
                writer: HyperwmWriter::new(locations.clone()),
                pending: RefCell::new(HashMap::new()),
                written: RefCell::new(Vec::new()),
            },
            locations,
            shell,
            hyperde,
            secrets,
        };
        backend.fetch();
        let store = Store::with_backend(model, Backend::Lua(Box::new(backend)));
        store.watch(event_loop);
        store.shared.refresh_all();
        store
    }

    /// Follows the data programs' generations and the shell's state keys.
    fn watch(&self, event_loop: Option<&EventLoop>) {
        let Backend::Lua(lua) = &self.shared.backend else {
            return;
        };
        let mut sources: Vec<&LuaSettings> = vec![&lua.shell];
        sources.extend(lua.hyperde.as_ref().map(|(_, settings)| settings));
        let mut subscriptions = Vec::new();
        for settings in sources {
            if let Some(event_loop) = event_loop
                && let Err(error) = settings.attach(event_loop)
            {
                log::warn!(
                    "settings: changes of {} are not followed: {error}",
                    settings.program().file_name()
                );
            }
            let weak: Weak<Shared> = Rc::downgrade(&self.shared);
            subscriptions.push(settings.watch_generation(move |_| {
                if let Some(shared) = weak.upgrade() {
                    shared.refresh_all();
                }
            }));
            let state_keys: Vec<KeyPath> = settings
                .catalogue()
                .keys()
                .filter(|desc| desc.storage == Storage::State)
                .map(|desc| desc.path.clone())
                .collect();
            for key in state_keys {
                let weak: Weak<Shared> = Rc::downgrade(&self.shared);
                subscriptions.push(settings.watch(&key, move || {
                    if let Some(shared) = weak.upgrade() {
                        shared.refresh_all();
                    }
                }));
            }
        }
        self.shared.subscriptions.borrow_mut().extend(subscriptions);
    }

    /// The application's store: the shell's and HyperDE's files of the environment's locations (`HYPERDE_CONFIG_DIR`,
    /// `XDG_*`, `HYPERDE_MODE`, `HYPERDE_SAFE_MODE`, `$HYPER_SHELL_CONFIG`) watched on `app`'s loop, HyperWM's request
    /// socket of the environment, and `app`'s dconf client for the proxy password. When the directories do not
    /// resolve, [`Store::unavailable`].
    pub fn for_app(model: Rc<SchemaModel>, app: &App) -> Store {
        let locations = match Locations::from_env() {
            Ok(locations) => locations,
            Err(error) => return Store::unavailable(model, error),
        };
        let mut options = LuaStoreOptions::new(locations).with_hyperde();
        options.shell_override = main_override_from_env(Program::HyperShell);
        options.hyperwm = hypertk_svc_hyperwm::SocketPaths::from_env().map(|paths| paths.request);
        options.secrets = app.dconf().ok();
        Store::lua(model, options, Some(&app.event_loop()))
    }

    /// The model.
    pub fn model(&self) -> &Rc<SchemaModel> {
        &self.model
    }

    /// A cached value, or a new one of `info` cached under its path.
    fn cached(&self, info: KeyInfo) -> KeyValue {
        if let Some(value) = self.shared.values.borrow().get(info.key.path()) {
            return value.clone();
        }
        let info = Rc::new(info);
        let read = self.shared.read(&info);
        let value = KeyValue {
            inner: Rc::new(KeyValueInner {
                info,
                value: Prop::new(read.value),
                set: Prop::new(read.set),
                lock: Prop::new(read.lock),
                badge: Prop::new(read.badge),
                shared: Rc::downgrade(&self.shared),
            }),
        };
        self.shared
            .values
            .borrow_mut()
            .insert(value.info().key.path().to_owned(), value.clone());
        value
    }

    /// A key's value; `None` when the key is not in the model.
    pub fn value(&self, key: &KeyRef) -> Option<KeyValue> {
        if let Some(value) = self.shared.values.borrow().get(key.path()) {
            return Some(value.clone());
        }
        Some(self.cached(self.model.key(key)?.clone()))
    }

    /// A key of a relocatable schema (`SchemaModel::relocatable`) bound at `dir` (ending in `/`, for example
    /// `/org/gnome/desktop/notifications/application/org-gnome-nautilus/`): the id `<dir><key>` maps to the
    /// catalogue's key of that application (`notifications.apps.org-gnome-nautilus.show_banners`). `None` when the
    /// schema or the key is unknown.
    pub fn value_at(&self, schema_id: &str, dir: &str, key: &str) -> Option<KeyValue> {
        if !dir.starts_with('/') || !dir.ends_with('/') {
            return None;
        }
        let schema = self.model.relocatable(schema_id)?;
        let relative = schema.keys.iter().find(|info| info.name == key)?;
        let mut info = relative.clone();
        info.key = KeyRef::owned(format!("{dir}{key}"));
        Some(self.cached(info))
    }

    /// Resets the keys (a page's "Reset to defaults"); keys not in the model are skipped. The first refusal is
    /// returned after every key was tried.
    pub fn reset_all(&self, keys: &[KeyRef]) -> Result<(), StoreError> {
        let mut first = None;
        for key in keys {
            let Some(value) = self.value(key) else {
                continue;
            };
            if !value.writable() {
                continue;
            }
            if let Err(error) = value.reset() {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Writes values one after another (a row's value first): when the first write is refused nothing else is
    /// written and its error is returned; a later refusal is logged. A key that already has the value is not written.
    pub fn set_together(&self, writes: &[(KeyValue, Variant)]) -> Result<(), StoreError> {
        for (index, (value, wanted)) in writes.iter().enumerate() {
            if value.is_set().get_untracked() && value.inner.value.get_untracked() == *wanted {
                continue;
            }
            if let Err(error) = value.set(wanted.clone()) {
                if index == 0 {
                    return Err(error);
                }
                log::debug!(
                    "settings: {} is not written with the others: {error}",
                    value.info().key.path()
                );
            }
        }
        Ok(())
    }

    /// Every failed write or reset, also when the caller handles the result (the window shows them).
    pub fn errors(&self) -> Signal<StoreError> {
        self.shared.errors.clone()
    }

    /// Messages about writes that are not errors ("saved; applies at the next reload"): the window's snackbar.
    pub fn notices(&self) -> Signal<String> {
        self.shared.notices.clone()
    }

    /// The persistent banners: files that fail to load, safe mode.
    pub fn banners(&self) -> Memo<Vec<Banner>> {
        self.shared.banners.read_only()
    }

    /// Whether the store keeps its values in memory (the item tests, or settings that cannot be read).
    pub fn is_in_memory(&self) -> bool {
        matches!(self.shared.backend, Backend::Memory { .. })
    }

    /// Whether nothing can be changed: safe mode, or settings that cannot be read.
    pub fn is_read_only(&self) -> bool {
        match &self.shared.backend {
            Backend::Memory { locked, .. } => locked.is_some(),
            Backend::Lua(lua) => lua.locations.safe_mode,
        }
    }

    /// Why HyperWM's settings cannot be changed now (`None`: they can, or the store is the tests' in-memory one):
    /// "HyperWM is not running", or safe mode.
    pub fn hyperwm_unavailable(&self) -> Option<String> {
        match &self.shared.backend {
            Backend::Memory { locked, .. } => locked.clone(),
            Backend::Lua(lua) => {
                if lua.locations.safe_mode {
                    return Some(SAFE_MODE_REASON.to_owned());
                }
                match lua.hyperwm.reports.borrow().as_ref() {
                    None => Some(lua.hyperwm.missing.borrow().clone()),
                    Some(reports) if reports.files.safe_mode => Some(SAFE_MODE_REASON.to_owned()),
                    Some(_) => None,
                }
            }
        }
    }

    /// HyperWM reloaded its configuration (`configreloaded`) or connected: its reports are read again, the rows
    /// refresh, and the errors HyperWM reports for the statements written since its last reload come back as
    /// `Not applied: <file:line: message>` (docs/SETTINGS.md section 8.1).
    pub fn hyperwm_reloaded(&self) -> Vec<String> {
        let Backend::Lua(lua) = &self.shared.backend else {
            return Vec::new();
        };
        let answered = lua.fetch();
        let mut lines = Vec::new();
        if answered {
            lua.hyperwm.pending.borrow_mut().clear();
            let written = std::mem::take(&mut *lua.hyperwm.written.borrow_mut());
            if let Some(reports) = lua.hyperwm.reports.borrow().as_ref() {
                for line in &reports.errors {
                    if written.iter().any(|written| written.names(line)) {
                        lines.push(format!("Not applied: {line}"));
                    }
                }
            }
        }
        self.shared.refresh_all();
        lines
    }

    /// HyperWM went away: its rows become read-only ("HyperWM is not running").
    pub fn hyperwm_gone(&self) {
        let Backend::Lua(lua) = &self.shared.backend else {
            return;
        };
        *lua.hyperwm.reports.borrow_mut() = None;
        *lua.hyperwm.missing.borrow_mut() = HYPERWM_NOT_RUNNING.to_owned();
        lua.hyperwm.pending.borrow_mut().clear();
        self.shared.refresh_all();
    }

    /// Evaluates the data programs' files and reads the state file again now (without waiting for the watcher).
    pub fn reload(&self) {
        if let Backend::Lua(lua) = &self.shared.backend {
            lua.shell.reload_state();
            lua.shell.reload();
            if let Some((_, settings)) = &lua.hyperde {
                settings.reload();
            }
        }
        self.shared.refresh_all();
    }

    /// The settings ids of the applications that have notification settings (`notifications.apps.<id>` in
    /// `hyper-shell.lua`; in memory, the ids of the per-application keys written), sorted.
    pub fn notification_app_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = match &self.shared.backend {
            Backend::Memory { values, .. } => {
                let prefix = hyper_shell_logic::catalogue::APPLICATION_DIR_PATTERN
                    .split('*')
                    .next()
                    .unwrap_or_default();
                values
                    .borrow()
                    .keys()
                    .filter_map(|key| {
                        key.strip_prefix(prefix)?
                            .split('/')
                            .next()
                            .map(str::to_owned)
                    })
                    .collect()
            }
            Backend::Lua(lua) => lua
                .shell
                .snapshot()
                .generation()
                .scalars()
                .into_keys()
                .filter(|path| {
                    path.0.len() == 4 && path.0[0] == "notifications" && path.0[1] == "apps"
                })
                .map(|path| path.0[2].clone())
                .collect(),
        };
        ids.sort();
        ids.dedup();
        ids
    }

    /// The locations of a Lua store.
    pub fn locations(&self) -> Option<&Locations> {
        match &self.shared.backend {
            Backend::Lua(lua) => Some(&lua.locations),
            Backend::Memory { .. } => None,
        }
    }

    /// The shell's settings source of a Lua store (its snapshot and state file).
    pub fn shell_settings(&self) -> Option<&LuaSettings> {
        match &self.shared.backend {
            Backend::Lua(lua) => Some(&lua.shell),
            Backend::Memory { .. } => None,
        }
    }
}

/// One key's value: cheap to clone; all clones share the value.
#[derive(Clone)]
pub struct KeyValue {
    inner: Rc<KeyValueInner>,
}

/// The shared state of a [`KeyValue`] (settings-core's).
struct KeyValueInner {
    info: Rc<KeyInfo>,
    /// The effective value.
    value: Prop<Variant>,
    /// Whether a user value is set (in a user file, the state file or dconf).
    set: Prop<bool>,
    /// Why the key cannot be written (`None`: it can).
    lock: Prop<Option<String>>,
    /// A note about when the value applies.
    badge: Prop<Option<String>>,
    /// The store (weak: the store owns the cache of values).
    shared: Weak<Shared>,
}

impl KeyValue {
    /// The key's information.
    pub fn info(&self) -> &KeyInfo {
        &self.inner.info
    }

    /// The effective value, followed.
    pub fn value(&self) -> Memo<Variant> {
        self.inner.value.read_only()
    }

    /// The effective value now (tracked like `Memo::get`).
    pub fn get(&self) -> Variant {
        self.inner.value.get()
    }

    /// Whether a user value is set (the reset button shows then).
    pub fn is_set(&self) -> Memo<bool> {
        self.inner.set.read_only()
    }

    /// Whether the key may be written now (untracked).
    pub fn writable(&self) -> bool {
        self.inner.shared.upgrade().is_some() && self.inner.lock.get_untracked().is_none()
    }

    /// Why the key cannot be written, followed (`None`: it can): "Set by code in hyperwm.lua.d/20-gaps.lua:12",
    /// "HyperWM is not running", safe mode, ...
    pub fn lock_reason(&self) -> Memo<Option<String>> {
        self.inner.lock.read_only()
    }

    /// A note about when the value applies, followed: "changed at run time (hyperctl keyword); ...", "saved; applies
    /// at the next reload", "applies at the next login".
    pub fn badge(&self) -> Memo<Option<String>> {
        self.inner.badge.read_only()
    }

    /// Re-reads the value from the backend.
    fn refresh(&self, shared: &Shared) {
        let read = shared.read(&self.inner.info);
        self.inner.value.set(read.value);
        self.inner.set.set(read.set);
        if self.inner.lock.get_untracked() != read.lock {
            self.inner.lock.set(read.lock);
        }
        if self.inner.badge.get_untracked() != read.badge {
            self.inner.badge.set(read.badge);
        }
    }

    /// The store, or the error of a value that outlived it.
    fn shared(&self) -> Result<Rc<Shared>, StoreError> {
        self.inner
            .shared
            .upgrade()
            .ok_or_else(|| StoreError::Io("the store is gone".to_owned()))
    }

    /// Writes (`Some`, validated first) or resets (`None`); the value shows at once; on failure it goes back and the
    /// error is also emitted on [`Store::errors`].
    fn change(&self, value: Option<Variant>) -> Result<(), StoreError> {
        let shared = self.shared()?;
        let info = &self.inner.info;
        if let Some(value) = &value
            && let Err(sentence) = info.validate(value)
        {
            self.refresh(&shared);
            return Err(shared.fail(StoreError::Invalid(sentence)));
        }
        if let Some(reason) = self.inner.lock.get_untracked() {
            self.refresh(&shared);
            return Err(shared.fail(StoreError::Locked {
                key: info.key.path().to_owned(),
                reason,
            }));
        }
        let result = match &shared.backend {
            Backend::Memory { values, .. } => {
                match value {
                    Some(value) => values
                        .borrow_mut()
                        .insert(info.key.path().to_owned(), value),
                    None => values.borrow_mut().remove(info.key.path()),
                };
                self.refresh(&shared);
                return Ok(());
            }
            Backend::Lua(lua) => write_lua(lua, &shared, info, value),
        };
        shared.refresh_all();
        result.map_err(|error| shared.fail(error))
    }

    /// Writes `value` (validated first): where the value is set, else into the main file (docs/SETTINGS.md section
    /// 7; the settings specification's section 6.2); the value shows at once; on failure it goes back and the error
    /// is also emitted on [`Store::errors`].
    pub fn set(&self, value: Variant) -> Result<(), StoreError> {
        self.change(Some(value))
    }

    /// Removes the user value (the next value of the chain shows).
    pub fn reset(&self) -> Result<(), StoreError> {
        self.change(None)
    }
}

/// A write through the Lua backend.
fn write_lua(
    lua: &LuaBackend,
    shared: &Shared,
    info: &KeyInfo,
    value: Option<Variant>,
) -> Result<(), StoreError> {
    match lua.route(&info.key) {
        Route::Data(program, key) => {
            let settings = lua
                .data(program)
                .ok_or_else(|| StoreError::NoKey(info.key.path().to_owned()))?;
            // A key whose catalogue default is only shown (unset, the session mode decides) and the value it must
            // keep when the writer leaves it unset.
            let mut pinned: Option<(&hypertk::luaconf::catalogue::KeyDesc, Value)> = None;
            let mut value = value;
            if let (Some(variant), DataProgram::HyperDe, Some((source, _)), Some(desc)) = (
                &value,
                program,
                &lua.hyperde,
                settings.catalogue().get(&key),
            ) {
                let checked = Value::from_variant(variant, &desc.ty)
                    .map_err(|error| StoreError::Invalid(error.to_string()))?;
                source.check(desc, &checked).map_err(StoreError::Invalid)?;
                match source.unset_value(desc, lua.locations.mode) {
                    Some(unset) if unset != checked => pinned = Some((desc, checked)),
                    // The session mode's own value: no pinning (spec 6.2). Unset, the key already means it; set by a
                    // user file over nothing but the built-in, its literal goes, so that the mode decides again.
                    Some(_) => match settings.snapshot().resolved(&key) {
                        None => return Ok(()),
                        Some(resolved)
                            if matches!(
                                resolved.origin.kind,
                                LayerKind::Main | LayerKind::Module
                            ) && resolved.chain.is_empty() =>
                        {
                            value = None;
                        }
                        Some(_) => {}
                    },
                    None => {}
                }
            }
            match value {
                Some(value) => settings.set_variant(&key, &value),
                None => settings.reset(&key),
            }
            .map_err(store_error)?;
            // The writer leaves out a value equal to the built-in (no pinning); unset, such a key means something
            // else, so its value is written as it is.
            match pinned {
                Some((desc, value)) if matches!(settings.provenance(&key), Provenance::Builtin) => {
                    insert_explicitly(settings, desc, &value)
                }
                _ => Ok(()),
            }
        }
        Route::DataList(program, list) => {
            write_data_list(lua, shared, program, list.as_ref(), value.as_ref())
        }
        Route::Secret(path) => {
            let client = lua
                .secrets
                .as_ref()
                .ok_or_else(|| StoreError::NotWritable(info.key.path().to_owned()))?;
            client
                .write(&path, value)
                .map_err(|error| StoreError::Io(format!("dconf: {error}")))
        }
        Route::Option(option) => {
            let reports = lua.hyperwm.reports.borrow().clone();
            let reports = reports.ok_or_else(|| StoreError::Locked {
                key: option.id.clone(),
                reason: lua.hyperwm.missing.borrow().clone(),
            })?;
            if let Some((written, shown)) =
                lua.hyperwm
                    .writer
                    .write_option(&reports, option, value.as_ref())?
            {
                after_hyperwm_write(lua, shared, &reports, &option.id, shown, vec![written]);
            }
            Ok(())
        }
        Route::List(list) => {
            let reports = lua.hyperwm.reports.borrow().clone();
            let reports = reports.ok_or_else(|| StoreError::Locked {
                key: list.id(),
                reason: lua.hyperwm.missing.borrow().clone(),
            })?;
            // The reports name the entries' statements as HyperWM read them: after a write of the list they are older
            // than the files until HyperWM reports again, and a second write from them could re-add, re-remove or
            // edit the wrong statement.
            if lua.hyperwm.pending.borrow().contains_key(&list.id()) {
                return Err(StoreError::Locked {
                    key: list.id(),
                    reason: list_pending_reason(&reports).to_owned(),
                });
            }
            let wanted: Vec<Variant> = match &value {
                Some(Variant::Array(_, entries)) => entries.clone(),
                Some(other) => {
                    return Err(StoreError::Invalid(format!(
                        "expected a list of entries, got {}",
                        other.print(true)
                    )));
                }
                // A reset gives the defaults' entries back (it never removes them).
                None => {
                    let (written, kept) = lua.hyperwm.writer.reset_list(&reports, &list)?;
                    if !written.is_empty() {
                        let shown = Variant::Array(
                            hypertk::dconf::VariantType::new("a{sv}").expect("a{sv} is a type"),
                            kept,
                        );
                        after_hyperwm_write(lua, shared, &reports, &list.id(), shown, written);
                    }
                    return Ok(());
                }
            };
            let written = lua.hyperwm.writer.write_list(&reports, &list, &wanted)?;
            let shown = Variant::Array(
                hypertk::dconf::VariantType::new("a{sv}").expect("a{sv} is a type"),
                wanted,
            );
            after_hyperwm_write(lua, shared, &reports, &list.id(), shown, written);
            Ok(())
        }
        Route::Unknown => Err(StoreError::NoKey(info.key.path().to_owned())),
    }
}

/// HyperDE's catalogue as the editor's leaf oracle.
struct CatalogueLeaves<'a>(&'a hypertk::luaconf::catalogue::Catalogue);

impl hypertk::luaedit::LeafOracle for CatalogueLeaves<'_> {
    fn is_leaf(&self, path: &[String]) -> bool {
        self.0.is_leaf(&KeyPath(path.to_vec()))
    }
}

/// Inserts `value` of a key that no file sets into the main file (into its last literal config call, else a new one),
/// under the settings lock and checked like every edit, then evaluates the files again. The data-file writer leaves a
/// value equal to the built-in out (no pinning); this is for a key whose built-in is only shown.
fn insert_explicitly(
    settings: &LuaSettings,
    desc: &hypertk::luaconf::catalogue::KeyDesc,
    value: &Value,
) -> Result<(), StoreError> {
    let key = &desc.path;
    if let Some(reason) = settings.writability(key).reason() {
        return Err(StoreError::Locked {
            key: key.to_string(),
            reason: reason.to_owned(),
        });
    }
    let writer = settings.writer();
    let main = writer.main_file();
    let display = writer.display_path(&main);
    let failed = |error: String| StoreError::Io(format!("{display}: {error}; nothing was saved"));
    let lock = SettingsLock::acquire(writer.locations(), Duration::from_secs(2))
        .map_err(|error| StoreError::Io(format!("{error}; nothing was saved")))?;
    let base = read_for_edit(&main).map_err(|error| failed(error.to_string()))?;
    let doc = hypertk::luaedit::Document::parse_bytes(base.bytes.clone())
        .map_err(|error| failed(error.to_string()))?;
    let literal = value
        .to_literal(&desc.ty)
        .map_err(|error| StoreError::Invalid(error.to_string()))?;
    let edit = doc
        .insert_setting(
            &writer.callee(),
            &key.0,
            &literal,
            &key_rules_for(key),
            &CatalogueLeaves(settings.catalogue()),
        )
        .map_err(|error| failed(error.to_string()))?;
    let new = doc
        .apply(std::slice::from_ref(&edit))
        .map_err(|error| failed(error.to_string()))?;
    hypertk::luaedit::verify(doc.text(), &new, std::slice::from_ref(&edit))
        .map_err(|error| failed(error.to_string()))?;
    write_atomic(&lock, &base, new.as_bytes()).map_err(|error| match error {
        WriteError::Conflict { .. } => StoreError::Conflict(display.clone()),
        error => failed(error.to_string()),
    })?;
    drop(lock);
    settings.reload();
    Ok(())
}

/// A write of a data program's entry list (HyperDE's services): the wanted entries are checked as the program checks
/// them, written by the list writer from the current generation's report, and the files are evaluated again at once;
/// errors of the new generation on the written statements are reported as "Not applied: ...". A reset (`None`) gives
/// the defaults' entries back.
fn write_data_list(
    lua: &LuaBackend,
    shared: &Shared,
    program: DataProgram,
    list: &dyn EditableList,
    value: Option<&Variant>,
) -> Result<(), StoreError> {
    let (Some(settings), Some(reports)) = (lua.data(program), lua.data_reports(program)) else {
        return Err(StoreError::NoKey(list.id()));
    };
    let writer = HyperwmWriter::new(lua.locations.clone());
    let written = match value {
        Some(Variant::Array(_, wanted)) => {
            if let Some((source, _)) = &lua.hyperde
                && program == DataProgram::HyperDe
            {
                source
                    .check_entries(&list.lua_name(), wanted)
                    .map_err(StoreError::Invalid)?;
            }
            writer.write_list(&reports, list, wanted)?
        }
        Some(other) => {
            return Err(StoreError::Invalid(format!(
                "expected a list of entries, got {}",
                other.print(true)
            )));
        }
        None => writer.reset_list(&reports, list)?.0,
    };
    if written.is_empty() {
        return Ok(());
    }
    settings.reload();
    for error in settings.snapshot().errors() {
        let (Some(file), Some(line)) = (&error.file, error.line) else {
            continue;
        };
        if written
            .iter()
            .any(|written| written.file == *file && written.lines.contains(&line))
        {
            shared.notices.emit(format!(
                "Not applied: {}",
                error_text(error, |path| lua.display(path))
            ));
        }
    }
    Ok(())
}

/// Why a list written since HyperWM's last report cannot change again yet.
fn list_pending_reason(reports: &HyperwmReports) -> &'static str {
    if reports.files.autoreload {
        LIST_PENDING
    } else {
        LIST_NEXT_RELOAD
    }
}

/// After a write of `hyperwm.lua`: the value shows until HyperWM reports again, the written statements are
/// remembered (their errors after the reload), and without autoreload the notice says when it applies.
fn after_hyperwm_write(
    lua: &LuaBackend,
    shared: &Shared,
    reports: &HyperwmReports,
    id: &str,
    shown: Variant,
    written: Vec<Written>,
) {
    if written.is_empty() {
        return;
    }
    lua.hyperwm
        .pending
        .borrow_mut()
        .insert(id.to_owned(), shown);
    lua.hyperwm.written.borrow_mut().extend(written);
    if !reports.files.autoreload {
        shared.notices.emit(NEXT_RELOAD.to_owned());
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_hyperde;
