// hyper-shell, no QML counterpart: the GTK/GNOME bridge (settings specification, section 7). GTK applications and the
// settings portal read their settings from dconf (`org.gnome.desktop.interface`, `org.gnome.desktop.background`, ...),
// so the shell, which owns every one of these settings in hyper-shell.lua (decision D3), writes them there. The bridge
// is a module of the shell: in a HyperDE session it runs in the compositor's process, on the shell's one settings
// source (the same snapshot every other reader of hyper-shell.lua uses, no second evaluator), and writes through the
// system's dconf writer (hypertk-dconf's `Client`, which the app opens on first use).
//
// Direction: one way, hyper-shell.lua to dconf. What it writes (`hyper_shell_logic::catalogue::bridge_targets`): every
// GNOME key the settings window shows, with the keys derived from a shell key (`mapping`). It never writes
// - any key of `org.gnome.desktop.notifications` (desktop-only settings; applications and GNOME's tools own that
//   schema),
// - `cursor-theme` and `cursor-size` (the compositor's own cursor sync is their only writer), and
// - a secret (the HTTP proxy's password stays in its dconf key, written by the settings window alone),
// and no key the catalogue does not map: unmapped keys are never touched. The three rules are the catalogue's (a key
// has no bridge target); `is_never_touched` checks them again at the point of writing.
//
// What it writes: dconf mirrors hyper-shell.lua. Each target gets the value the shell itself uses, made from the
// effective value of its source key, wherever that comes from (a user file, the packaged defaults or the built-in), and
// it is written when dconf's effective value differs from it (no value at all differs too, since the bridge cannot know
// the schema's default). So a value the settings app sets back to its default, which removes the field from the file
// instead of pinning it, still reaches dconf as the built-in; a direct `gsettings set` of a mapped key is overwritten at
// the next shell start or settings change (documented); and a value of the system databases that differs from
// hyper-shell.lua is overridden in the user's database (the packaged defaults are HyperDE's administrator layer, not
// dconf's). The first push therefore writes every target that dconf does not already hold; later runs write only what
// changed. A key locked in dconf is left alone and logged.
// All the changes of one run are one `Changeset`, written atomically; nothing is written when nothing differs.
//
// When it runs: at the shell's start and after each generation of hyper-shell.lua (`Bridge::start`), and only
// - not in safe mode (the user's files are not read, so the snapshot says nothing about them),
// - not while a settings file failed without a previous version (the snapshot lacks its values, and the bridge would
//   overwrite them in dconf with the values of the lower layers).
// A dconf that cannot be reached (no session bus, a read-only database) is logged once per cause and retried at the
// next run: dconf is a soft dependency.
//
// Owner: gtk-bridge (fleet 5, unit S3).

mod mapping;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::io;
use std::rc::{Rc, Weak};

use hyper_shell_logic::catalogue::{BridgeTarget, bridge_targets, catalogue, dconf_keys};
use hypertk::App;
use hypertk::dconf::{Changeset, Client};
use hypertk::gvariant::Variant;
use hypertk::reactive::Subscription;
use hypertk::settings::LuaSettings;
use hypertk_luaconf::data::Snapshot;
use hypertk_luaconf::stage::FileStatus;
use hypertk_luaconf::value::Value;

pub use mapping::{MappingError, target_value};

/// The directory of GNOME's notification settings, which the bridge never writes.
const NOTIFICATIONS_DIR: &str = "/org/gnome/desktop/notifications/";
/// The keys the compositor's cursor sync owns.
const CURSOR_KEYS: [&str; 2] = [
    "/org/gnome/desktop/interface/cursor-theme",
    "/org/gnome/desktop/interface/cursor-size",
];

/// What the bridge needs of dconf: reads, the writability of a key and one atomic write. `Client` is the production
/// implementation.
pub trait Dconf {
    /// The effective value of a key (every database of the profile, pending own writes first); `None` while unset.
    fn read(&self, key: &str) -> Option<Variant>;
    /// Whether the key can be written (not locked, a user database exists).
    fn is_writable(&self, key: &str) -> bool;
    /// Queues a change set; it is written atomically.
    fn change(&self, changeset: Changeset) -> io::Result<()>;
}

impl Dconf for Client {
    fn read(&self, key: &str) -> Option<Variant> {
        Client::read(self, key)
    }

    fn is_writable(&self, key: &str) -> bool {
        Client::is_writable(self, key)
    }

    fn change(&self, changeset: Changeset) -> io::Result<()> {
        Client::change(self, changeset)
    }
}

/// Whether the bridge must never write the dconf key `path`, whatever the catalogue says: a key of GNOME's
/// notification settings, a cursor key or a secret.
pub fn is_never_touched(path: &str) -> bool {
    path.starts_with(NOTIFICATIONS_DIR)
        || CURSOR_KEYS.contains(&path)
        || dconf_keys().any(|(desc, location)| desc.secret && location.path() == path)
}

/// What one run of the bridge did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Safe mode: the user's files are not read, nothing is written.
    SafeMode,
    /// A settings file failed without a previous version (its name): the snapshot is incomplete, nothing is written.
    Incomplete(String),
    /// dconf could not be reached or refused the write (the reason): nothing was written.
    Unavailable(String),
    /// Every mapped key already has its value.
    Unchanged,
    /// One change set was written: the dconf keys it set, in the order of the targets.
    Written(Vec<String>),
}

/// What a run would write.
pub struct Plan {
    /// The changes of the run.
    pub changeset: Changeset,
    /// The keys to set, in the order of the targets.
    pub set: Vec<String>,
    /// The keys that differ but cannot be written (locked, no user database).
    pub unwritable: Vec<String>,
    /// The targets that have no value (the dconf path and the reason); a catalogue error.
    pub failed: Vec<(String, MappingError)>,
}

impl Plan {
    /// Whether nothing is to be written.
    pub fn is_empty(&self) -> bool {
        self.changeset.is_empty()
    }
}

/// The value the shell uses for `target`: made from the effective values of its sources in `snapshot` (a file's value
/// or the built-in).
fn wanted_value(target: &BridgeTarget, snapshot: &Snapshot) -> Result<Variant, MappingError> {
    let catalogue = catalogue();
    let unknown = || MappingError("the source key is not in the catalogue".into());
    let desc = target
        .sources
        .first()
        .and_then(|source| catalogue.get(source))
        .ok_or_else(unknown)?;
    let values = target
        .sources
        .iter()
        .map(|source| snapshot.get(source).cloned().ok_or_else(unknown))
        .collect::<Result<Vec<Value>, MappingError>>()?;
    target_value(target, desc, &values)
}

/// What a run would write for `snapshot` into `dconf`: every target whose dconf value differs from the value the shell
/// uses (see the file's header).
pub fn plan(snapshot: &Snapshot, dconf: &dyn Dconf) -> Plan {
    let mut plan = Plan {
        changeset: Changeset::new(),
        set: Vec::new(),
        unwritable: Vec::new(),
        failed: Vec::new(),
    };
    for target in bridge_targets() {
        let path = target.dconf.path();
        if is_never_touched(&path) {
            continue;
        }
        let wanted = match wanted_value(target, snapshot) {
            Ok(wanted) => wanted,
            Err(error) => {
                plan.failed.push((path, error));
                continue;
            }
        };
        if dconf.read(&path).as_ref() == Some(&wanted) {
            continue;
        }
        if dconf.is_writable(&path) {
            plan.changeset.set(&path, wanted);
            plan.set.push(path);
        } else {
            plan.unwritable.push(path);
        }
    }
    plan
}

/// Opens dconf on first use (and again after a failure).
type Opener = Box<dyn Fn() -> io::Result<Rc<dyn Dconf>>>;

struct Inner {
    source: LuaSettings,
    open: Opener,
    dconf: RefCell<Option<Rc<dyn Dconf>>>,
    /// The last warning, so that the same cause is logged once.
    warned: RefCell<Option<String>>,
    /// The keys that differed but could not be written at the last run, so that they are logged once.
    unwritable: RefCell<Vec<String>>,
}

impl Inner {
    fn dconf(&self) -> io::Result<Rc<dyn Dconf>> {
        if let Some(dconf) = self.dconf.borrow().clone() {
            return Ok(dconf);
        }
        let dconf = (self.open)()?;
        self.dconf.replace(Some(dconf.clone()));
        Ok(dconf)
    }

    /// Logs a warning unless the same one was the last.
    fn warn(&self, message: String) {
        if self.warned.borrow().as_deref() != Some(message.as_str()) {
            log::warn!("{message}");
            self.warned.replace(Some(message));
        }
    }

    fn push(&self, snapshot: &Snapshot) -> Outcome {
        let locations = self.source.locations();
        if locations.safe_mode {
            return Outcome::SafeMode;
        }
        if let Some(file) = snapshot
            .generation()
            .files
            .iter()
            .find(|(_, status)| {
                matches!(
                    status,
                    FileStatus::Skipped { .. } | FileStatus::Refused { .. }
                )
            })
            .map(|(file, _)| file.path.display().to_string())
        {
            self.warn(format!(
                "bridge: {file} did not load, so GTK applications keep the dconf values until it does"
            ));
            return Outcome::Incomplete(file);
        }
        let dconf = match self.dconf() {
            Ok(dconf) => dconf,
            Err(error) => {
                let reason = format!("dconf is not available: {error}");
                self.warn(format!("bridge: {reason}"));
                return Outcome::Unavailable(reason);
            }
        };
        let plan = plan(snapshot, dconf.as_ref());
        for (path, error) in &plan.failed {
            log::error!("bridge: {path} has no value: {error}");
        }
        if *self.unwritable.borrow() != plan.unwritable {
            if !plan.unwritable.is_empty() {
                log::info!(
                    "bridge: dconf does not let these keys be written (locked, or no user database), so GTK \
                     applications keep their values: {}",
                    plan.unwritable.join(", ")
                );
            }
            self.unwritable.replace(plan.unwritable.clone());
        }
        if plan.is_empty() {
            self.warned.replace(None);
            return Outcome::Unchanged;
        }
        let Plan { changeset, set, .. } = plan;
        match dconf.change(changeset) {
            Ok(()) => {
                self.warned.replace(None);
                log::info!(
                    "bridge: wrote {} dconf keys for GTK applications",
                    set.len()
                );
                Outcome::Written(set)
            }
            Err(error) => {
                // A failed connection is tried again at the next run.
                self.dconf.replace(None);
                let reason = format!("dconf refused the change: {error}");
                self.warn(format!("bridge: {reason}"));
                Outcome::Unavailable(reason)
            }
        }
    }
}

/// The bridge while it lives: it follows the generations of hyper-shell.lua.
pub struct Bridge {
    /// What the generation watch reaches (it holds a weak reference): the bridge lives as long as this does.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "only the tests read it, through `push_now`")
    )]
    inner: Rc<Inner>,
    _watch: Subscription,
}

impl Bridge {
    /// Starts the bridge on `source`, with `open` making the dconf access on first use, and runs it once. It runs again
    /// after every generation of the source, until it is dropped.
    pub fn start(
        source: &LuaSettings,
        open: impl Fn() -> io::Result<Rc<dyn Dconf>> + 'static,
    ) -> Bridge {
        let inner = Rc::new(Inner {
            source: source.clone(),
            open: Box::new(open),
            dconf: RefCell::new(None),
            warned: RefCell::new(None),
            unwritable: RefCell::new(Vec::new()),
        });
        let weak: Weak<Inner> = Rc::downgrade(&inner);
        let watch = source.watch_generation(move |snapshot| {
            if let Some(inner) = weak.upgrade() {
                inner.push(snapshot);
            }
        });
        inner.push(&source.snapshot());
        Bridge {
            inner,
            _watch: watch,
        }
    }

    /// Starts the bridge on the app's own dconf client (the system's writer; opened when the first write is due).
    pub fn on_app(app: &App, source: &LuaSettings) -> Bridge {
        let app = app.clone();
        Bridge::start(source, move || {
            let client = app
                .dconf()
                .map_err(|error| io::Error::other(error.to_string()))?;
            let dconf: Rc<dyn Dconf> = client;
            Ok(dconf)
        })
    }

    /// Runs the bridge now, on the source's current snapshot.
    #[cfg(test)]
    pub fn push_now(&self) -> Outcome {
        self.inner.push(&self.inner.source.snapshot())
    }
}
