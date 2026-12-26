// hyper-shell, no QML counterpart: the dconf binding (docs/SETTINGS.md section 6): one `hypertk::dconf::Settings`
// per schema on the App's dconf client, every shown key as a reactive value, writes and resets through dconf.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};

use hypertk::dconf::{Change, Changeset, Client, Settings, Variant};
use hypertk::{App, Memo, Prop, Signal, Subscription};

use crate::schema::{KeyInfo, KeyRef, SchemaModel};

/// The change source: gets a schema's path (a dconf directory) and a handler to call with every change under it, and
/// returns what keeps the watch (as `hypertk::Setting::with_watcher` takes it).
pub type Watch = Rc<dyn Fn(&str, Rc<dyn Fn(&Change)>) -> Subscription>;

/// The error text of a failed background write whose text the App's dispatch already took (it only logs it).
const WRITE_FAILED: &str = "the write failed";

/// A write or reset that did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// No such key in the model.
    NoKey(String),
    /// The value does not fit the key (type, range, choices); the sentence of `KeyInfo::validate`.
    Invalid(String),
    /// The key is locked (`Settings::is_writable` false).
    NotWritable(String),
    /// dconf failed (no writer, the call failed); the error's text.
    Io(String),
}

impl fmt::Display for StoreError {
    /// The snackbar's sentence (section 6.3).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NoKey(path) => write!(f, "no key {path}"),
            StoreError::Invalid(sentence) => f.write_str(sentence),
            StoreError::NotWritable(path) => write!(f, "{path} is locked"),
            StoreError::Io(error) => write!(f, "dconf: {error}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// Where the values live.
enum Backend {
    /// dconf: the client and one `Settings` per schema path.
    Dconf {
        client: Rc<Client>,
        settings: HashMap<String, Rc<Settings>>,
    },
    /// Memory: the written values by key path (validated as dconf would).
    Memory {
        values: RefCell<HashMap<String, Variant>>,
    },
}

/// What the store and its values share.
struct Shared {
    backend: Backend,
    /// Cached values by key path (created on first use).
    values: RefCell<HashMap<String, KeyValue>>,
    errors: Signal<StoreError>,
}

impl Shared {
    /// The effective and the user value of a key now.
    fn read(&self, info: &KeyInfo) -> (Variant, bool) {
        match &self.backend {
            Backend::Dconf { settings, .. } => {
                let Some(settings) = settings.get(info.key.dir()) else {
                    return (info.default.clone(), false);
                };
                let value = settings
                    .get(&info.name)
                    .unwrap_or_else(|_| info.default.clone());
                let set = settings.user_value(&info.name).ok().flatten().is_some();
                (value, set)
            }
            Backend::Memory { values } => match values.borrow().get(info.key.path()) {
                Some(value) => (value.clone(), true),
                None => (info.default.clone(), false),
            },
        }
    }

    /// Re-reads the cached values whose paths `covered` accepts.
    fn refresh(&self, covered: impl Fn(&str) -> bool) {
        let values: Vec<KeyValue> = self
            .values
            .borrow()
            .iter()
            .filter(|(path, _)| covered(path))
            .map(|(_, value)| value.clone())
            .collect();
        hypertk::batch(|| {
            for value in values {
                value.refresh(self);
            }
        });
    }

    /// Emits an error and returns it.
    fn fail(&self, error: StoreError) -> StoreError {
        self.errors.emit(error.clone());
        error
    }
}

/// Whether `change` concerns `path` (a key path; a changed directory covers everything under it).
fn change_covers(change: &Change, path: &str) -> bool {
    change.full_paths().iter().any(|changed| {
        if changed.ends_with('/') {
            path.starts_with(changed.as_str())
        } else {
            changed == path
        }
    })
}

/// The directory whose watch reports a failed write of `change`: the first of `dirs` (the model's schemas in order)
/// that holds one of its keys, else the first below a changed directory. Nested schemas' watches all see the same
/// change; exactly one of them reports it.
fn failure_owner<'a>(dirs: &'a [String], change: &Change) -> Option<&'a str> {
    let paths = change.full_paths();
    dirs.iter()
        .find(|dir| {
            paths.iter().any(|path| {
                path.strip_prefix(dir.as_str())
                    .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
                    || path == dir.as_str()
            })
        })
        .or_else(|| {
            dirs.iter().find(|dir| {
                paths
                    .iter()
                    .any(|path| path.ends_with('/') && dir.starts_with(path.as_str()))
            })
        })
        .map(String::as_str)
}

/// The keys' values (section 6).
pub struct Store {
    model: Rc<SchemaModel>,
    shared: Rc<Shared>,
    /// Failed writes, for the window's snackbar.
    errors: Signal<StoreError>,
    /// The dconf watches (one per schema path).
    _watches: Vec<Subscription>,
}

impl Store {
    /// On a dconf client: a `hypertk::dconf::Settings` per schema of the model (`Settings::new(client, schema,
    /// Some(path))`), changes from `watch`.
    pub fn new(model: Rc<SchemaModel>, client: Rc<Client>, watch: Watch) -> Store {
        let mut settings = HashMap::new();
        for schema in model.schemas() {
            match Settings::new(client.clone(), schema.schema.clone(), Some(&schema.path)) {
                Ok(value) => {
                    settings.insert(schema.path.clone(), Rc::new(value));
                }
                Err(error) => log::warn!("settings: {}: {error}", schema.id),
            }
        }
        let errors = Signal::new();
        let shared = Rc::new(Shared {
            backend: Backend::Dconf {
                client: client.clone(),
                settings,
            },
            values: RefCell::new(HashMap::new()),
            errors: errors.clone(),
        });
        let mut watches = Vec::new();
        let dirs: Rc<Vec<String>> = Rc::new(
            model
                .schemas()
                .iter()
                .map(|schema| schema.path.clone())
                .collect(),
        );
        for schema in model.schemas() {
            let dirs = dirs.clone();
            let weak: Weak<Shared> = Rc::downgrade(&shared);
            let dir = schema.path.clone();
            let client = client.clone();
            let handler: Rc<dyn Fn(&Change)> = Rc::new(move |change: &Change| {
                let Some(shared) = weak.upgrade() else {
                    return;
                };
                shared.refresh(|path| {
                    path.starts_with(dir.as_str())
                        && !path[dir.len()..].contains('/')
                        && change_covers(change, path)
                });
                // A failed background write: its values were put back by the refresh above. The client reports it
                // as a change of its own writes with an empty tag (a write the service confirmed carries the
                // service's tag). The App's dispatch takes the error text and only logs it before the watchers
                // run, so the text is only there for a client that is not the App's.
                if change.own
                    && change.tag.is_empty()
                    && failure_owner(&dirs, change) == Some(dir.as_str())
                {
                    let error = client
                        .take_error()
                        .unwrap_or_else(|| WRITE_FAILED.to_owned());
                    shared.fail(StoreError::Io(error));
                }
            });
            watches.push(watch(&schema.path, handler));
        }
        Store {
            model,
            shared,
            errors,
            _watches: watches,
        }
    }

    /// On the App's dconf client (`App::dconf`), changes from `App::watch_dconf`.
    pub fn for_app(model: Rc<SchemaModel>, app: &App) -> Result<Store, hypertk::Error> {
        let client = app.dconf()?;
        let app = app.clone();
        let watch: Watch = Rc::new(move |dir: &str, handler: Rc<dyn Fn(&Change)>| {
            match app.watch_dconf(dir, move |change| handler(change)) {
                Ok(subscription) => subscription,
                Err(error) => {
                    log::warn!("settings: changes under {dir} are not followed: {error}");
                    Subscription::empty()
                }
            }
        });
        Ok(Store::new(model, client, watch))
    }

    /// Without dconf: values in memory, validated as dconf would (the item tests; the window when dconf cannot be
    /// opened, section 6.4).
    pub fn in_memory(model: Rc<SchemaModel>) -> Store {
        let errors = Signal::new();
        let shared = Rc::new(Shared {
            backend: Backend::Memory {
                values: RefCell::new(HashMap::new()),
            },
            values: RefCell::new(HashMap::new()),
            errors: errors.clone(),
        });
        Store {
            model,
            shared,
            errors,
            _watches: Vec::new(),
        }
    }

    /// The model.
    pub fn model(&self) -> &Rc<SchemaModel> {
        &self.model
    }

    /// A key's value; `None` when the key is not in the model.
    pub fn value(&self, key: &KeyRef) -> Option<KeyValue> {
        if let Some(value) = self.shared.values.borrow().get(key.path()) {
            return Some(value.clone());
        }
        let info = Rc::new(self.model.key(key)?.clone());
        let (current, set) = self.shared.read(&info);
        let value = KeyValue {
            inner: Rc::new(KeyValueInner {
                info,
                value: Prop::new(current),
                set: Prop::new(set),
                shared: Rc::downgrade(&self.shared),
            }),
        };
        self.shared
            .values
            .borrow_mut()
            .insert(key.path().to_owned(), value.clone());
        Some(value)
    }

    /// Resets the keys in one dconf change set (a page's "Reset to defaults"); keys not in the model are skipped.
    pub fn reset_all(&self, keys: &[KeyRef]) -> Result<(), StoreError> {
        let shared = &self.shared;
        let keys: Vec<&KeyRef> = keys
            .iter()
            .filter(|key| self.model.key(key).is_some())
            .collect();
        match &shared.backend {
            Backend::Dconf { client, settings } => {
                let mut changeset = Changeset::new();
                for key in &keys {
                    let writable = settings
                        .get(key.dir())
                        .is_some_and(|settings| settings.is_writable(key.name()));
                    if writable {
                        changeset.reset(key.path());
                    }
                }
                let result = client.change(changeset);
                shared.refresh(|path| keys.iter().any(|key| key.path() == path));
                result.map_err(|error| shared.fail(StoreError::Io(error.to_string())))
            }
            Backend::Memory { values } => {
                {
                    let mut values = values.borrow_mut();
                    for key in &keys {
                        values.remove(key.path());
                    }
                }
                shared.refresh(|path| keys.iter().any(|key| key.path() == path));
                Ok(())
            }
        }
    }

    /// Every failed write or reset, also when the caller handles the result (the window shows them).
    pub fn errors(&self) -> Signal<StoreError> {
        self.errors.clone()
    }

    /// Whether the store is the in-memory fallback.
    pub fn is_in_memory(&self) -> bool {
        matches!(self.shared.backend, Backend::Memory { .. })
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
    /// Whether a user value is set.
    set: Prop<bool>,
    /// The store (weak: the store owns the cache of values).
    shared: Weak<Shared>,
}

impl KeyValue {
    /// The key's schema information.
    pub fn info(&self) -> &KeyInfo {
        &self.inner.info
    }

    /// The effective value (the user value valid for the key, else the default), following dconf's changes.
    pub fn value(&self) -> Memo<Variant> {
        self.inner.value.read_only()
    }

    /// The effective value now (tracked like `Memo::get`).
    pub fn get(&self) -> Variant {
        self.inner.value.get()
    }

    /// Whether the user value is set (the Advanced page's reset button shows then).
    pub fn is_set(&self) -> Memo<bool> {
        self.inner.set.read_only()
    }

    /// Whether the key may be written.
    pub fn writable(&self) -> bool {
        let Some(shared) = self.inner.shared.upgrade() else {
            return false;
        };
        match &shared.backend {
            Backend::Dconf { settings, .. } => settings
                .get(self.inner.info.key.dir())
                .is_some_and(|settings| settings.is_writable(&self.inner.info.name)),
            Backend::Memory { .. } => true,
        }
    }

    /// Re-reads the value from the backend.
    fn refresh(&self, shared: &Shared) {
        let (value, set) = shared.read(&self.inner.info);
        self.inner.value.set(value);
        self.inner.set.set(set);
    }

    /// The store, or the error of a value that outlived it.
    fn shared(&self) -> Result<Rc<Shared>, StoreError> {
        self.inner
            .shared
            .upgrade()
            .ok_or_else(|| StoreError::Io("the store is gone".to_owned()))
    }

    /// Writes `value` (validated first); the value shows at once; on failure it goes back and the error is also
    /// emitted on [`Store::errors`].
    pub fn set(&self, value: Variant) -> Result<(), StoreError> {
        let shared = self.shared()?;
        let info = &self.inner.info;
        if let Err(sentence) = info.validate(&value) {
            self.refresh(&shared);
            return Err(shared.fail(StoreError::Invalid(sentence)));
        }
        if !self.writable() {
            self.refresh(&shared);
            return Err(shared.fail(StoreError::NotWritable(info.key.path().to_owned())));
        }
        match &shared.backend {
            Backend::Dconf { settings, .. } => {
                let Some(settings) = settings.get(info.key.dir()) else {
                    return Err(shared.fail(StoreError::NoKey(info.key.path().to_owned())));
                };
                let result = settings.set(&info.name, value);
                // The client's overlay shows the written value at once; a refused write reads the old one.
                self.refresh(&shared);
                result.map_err(|error| {
                    shared.fail(match error {
                        hypertk::dconf::SettingsError::NoKey(_) => {
                            StoreError::NoKey(info.key.path().to_owned())
                        }
                        hypertk::dconf::SettingsError::NotWritable(_) => {
                            StoreError::NotWritable(info.key.path().to_owned())
                        }
                        other => StoreError::Io(other.to_string()),
                    })
                })
            }
            Backend::Memory { values } => {
                values
                    .borrow_mut()
                    .insert(info.key.path().to_owned(), value);
                self.refresh(&shared);
                Ok(())
            }
        }
    }

    /// Removes the user value (the default shows).
    pub fn reset(&self) -> Result<(), StoreError> {
        let shared = self.shared()?;
        let info = &self.inner.info;
        if !self.writable() {
            return Err(shared.fail(StoreError::NotWritable(info.key.path().to_owned())));
        }
        match &shared.backend {
            Backend::Dconf { settings, .. } => {
                let Some(settings) = settings.get(info.key.dir()) else {
                    return Err(shared.fail(StoreError::NoKey(info.key.path().to_owned())));
                };
                let result = settings.reset(&info.name);
                self.refresh(&shared);
                result.map_err(|error| shared.fail(StoreError::Io(error.to_string())))
            }
            Backend::Memory { values } => {
                values.borrow_mut().remove(info.key.path());
                self.refresh(&shared);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::{BufRead, BufReader};
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use hypertk::dconf::{Bus, ClientOptions, DconfPaths, Profile};

    use super::*;
    use crate::testing;

    const BORDER: KeyRef = KeyRef::new("/org/hyperde/hyperwm/general/border-size");

    #[test]
    fn in_memory_values_default_set_and_reset() {
        let store = testing::store();
        assert!(store.is_in_memory());
        let border = store.value(&BORDER).expect("border-size");
        assert_eq!(border.get(), Variant::Int64(1));
        assert!(!border.is_set().get());
        assert!(border.writable());
        border.set(Variant::Int64(4)).unwrap();
        assert_eq!(border.get(), Variant::Int64(4));
        assert!(border.is_set().get());
        // Every clone shares the value.
        assert_eq!(store.value(&BORDER).unwrap().get(), Variant::Int64(4));
        border.reset().unwrap();
        assert_eq!(border.get(), Variant::Int64(1));
        assert!(!border.is_set().get());
        assert!(
            store
                .value(&KeyRef::new("/org/hyperde/hyperwm/general/nope"))
                .is_none()
        );
    }

    #[test]
    fn an_invalid_value_is_refused_and_reported() {
        let store = testing::store();
        let seen: Rc<RefCell<Vec<StoreError>>> = Rc::default();
        {
            let seen = seen.clone();
            store
                .errors()
                .connect(move |error| seen.borrow_mut().push(error.clone()))
                .detach();
        }
        let border = store.value(&BORDER).unwrap();
        let error = border.set(Variant::Int64(50)).unwrap_err();
        assert_eq!(
            error,
            StoreError::Invalid("50 is above the maximum 20".into())
        );
        assert_eq!(error.to_string(), "50 is above the maximum 20");
        assert_eq!(border.get(), Variant::Int64(1));
        assert_eq!(*seen.borrow(), vec![error]);
        assert_eq!(
            StoreError::NotWritable("/a/b".into()).to_string(),
            "/a/b is locked"
        );
        assert_eq!(StoreError::Io("x".into()).to_string(), "dconf: x");
        assert_eq!(StoreError::NoKey("/a/b".into()).to_string(), "no key /a/b");
    }

    #[test]
    fn reset_all_resets_every_key() {
        let store = testing::store();
        let gaps = KeyRef::new("/org/hyperde/hyperwm/general/gaps-workspaces");
        store
            .value(&BORDER)
            .unwrap()
            .set(Variant::Int64(3))
            .unwrap();
        store.value(&gaps).unwrap().set(Variant::Int64(9)).unwrap();
        store
            .reset_all(&[BORDER, gaps.clone(), KeyRef::new("/not/in/model")])
            .unwrap();
        assert_eq!(store.value(&BORDER).unwrap().get(), Variant::Int64(1));
        assert!(!store.value(&gaps).unwrap().is_set().get());
    }

    #[test]
    fn one_watch_owns_a_failed_change() {
        let dirs: Vec<String> = ["/a/", "/a/b/", "/c/"].map(String::from).into();
        let change = |prefix: &str, paths: &[&str]| Change {
            prefix: prefix.into(),
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            tag: String::new(),
            own: true,
        };
        // A key of a nested schema: that schema, not its parent.
        assert_eq!(
            failure_owner(&dirs, &change("/a/b/k", &[""])),
            Some("/a/b/")
        );
        assert_eq!(failure_owner(&dirs, &change("/a/k", &[""])), Some("/a/"));
        // Keys of two schemas: the first in model order.
        assert_eq!(
            failure_owner(&dirs, &change("/", &["c/k", "a/b/k"])),
            Some("/a/b/")
        );
        // A changed directory: the first schema below it.
        assert_eq!(failure_owner(&dirs, &change("/a/b/", &[""])), Some("/a/b/"));
        assert_eq!(failure_owner(&dirs, &change("/c/d/", &[""])), None);
    }

    /// A change handler the store registered.
    type Handler = Rc<dyn Fn(&Change)>;

    /// A private dbus-daemon for the dconf tests, killed on drop.
    struct Daemon {
        child: Child,
        address: String,
        _sockets: hypertk::core::testing::ShortTempDir,
    }

    impl Daemon {
        fn start(dir: &Path) -> Option<Daemon> {
            let config = dir.join("bus.conf");
            let socket_dir = hypertk::core::testing::ShortTempDir::new("hsdb").ok()?;
            let socket_path = socket_dir.path().join("bus");
            std::fs::write(
                &config,
                format!(
                    "<busconfig><type>session</type><listen>unix:path={}</listen>\
                     <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
                     <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
                    socket_path.display()
                ),
            )
            .ok()?;
            let mut child = match Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .arg("--print-address")
                .arg("--nofork")
                .env_clear()
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => child,
                Err(error) => {
                    println!("skipped: dbus-daemon: {error}");
                    return None;
                }
            };
            let mut line = String::new();
            let read = child
                .stdout
                .take()
                .map(|stdout| BufReader::new(stdout).read_line(&mut line));
            let daemon = Daemon {
                child,
                address: line.trim().to_owned(),
                _sockets: socket_dir,
            };
            (matches!(read, Some(Ok(n)) if n > 0)).then_some(daemon)
        }
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn paths(dir: &Path) -> DconfPaths {
        DconfPaths {
            config_home: dir.join("config"),
            runtime_dir: dir.join("runtime"),
            sysconf_dir: dir.join("etc"),
            data_dirs: vec![dir.join("share")],
        }
    }

    fn client(dir: &Path, address: &str) -> Client {
        Client::new(ClientOptions {
            profile: Some(Profile::default_profile()),
            paths: Some(paths(dir)),
            bus: Bus::Address(address.to_owned()),
        })
        .expect("a dconf client")
    }

    /// A write the service cannot take (no writer on the bus) reverts the value and the store reports it, also when
    /// the App's dispatch took the client's error text first (`DconfState::dispatch` calls `take_error`).
    #[test]
    fn a_failed_background_write_is_reported_after_the_apps_dispatch() {
        let dir = testing::tmp_dir("settings-store-failed-write");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).unwrap();
        std::fs::create_dir_all(dir.join("runtime")).unwrap();
        let Some(daemon) = Daemon::start(&dir) else {
            println!("skipped: no private dbus-daemon");
            return;
        };
        let ours = Rc::new(client(&dir, &daemon.address));
        let handlers: Rc<RefCell<Vec<(String, Handler)>>> = Rc::default();
        let watch: Watch = {
            let (handlers, ours) = (handlers.clone(), ours.clone());
            Rc::new(move |dir: &str, handler: Rc<dyn Fn(&Change)>| {
                ours.watch(dir);
                handlers.borrow_mut().push((dir.to_owned(), handler));
                Subscription::empty()
            })
        };
        let store = Store::new(testing::model(), ours.clone(), watch);
        let seen: Rc<RefCell<Vec<StoreError>>> = Rc::default();
        {
            let seen = seen.clone();
            store
                .errors()
                .connect(move |error| seen.borrow_mut().push(error.clone()))
                .detach();
        }
        let border = store.value(&BORDER).unwrap();
        border.set(Variant::Int64(6)).unwrap();
        assert_eq!(border.get(), Variant::Int64(6), "shown at once");
        let deadline = Instant::now() + Duration::from_secs(10);
        while seen.borrow().is_empty() {
            assert!(Instant::now() < deadline, "the failure was not reported");
            // The App's order: dispatch, take (and log) the error, then the watchers.
            let changes = ours.dispatch();
            if let Some(error) = ours.take_error() {
                println!("dconf: {error}");
            }
            for change in changes {
                for (dir, handler) in handlers.borrow().iter() {
                    if change
                        .full_paths()
                        .iter()
                        .any(|p| p.starts_with(dir.as_str()) || dir.starts_with(p.as_str()))
                    {
                        handler(&change);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(border.get(), Variant::Int64(1), "the value went back");
        assert!(!border.is_set().get());
        let seen = seen.borrow();
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert!(matches!(seen[0], StoreError::Io(_)), "{:?}", seen[0]);
        assert!(seen[0].to_string().starts_with("dconf: "), "{}", seen[0]);
        drop(store);
        drop(daemon);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_reaches_dconf_and_an_external_write_shows() {
        let dir = testing::tmp_dir("settings-store-dconf");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("config")).unwrap();
        std::fs::create_dir_all(dir.join("runtime")).unwrap();
        let Some(daemon) = Daemon::start(&dir) else {
            println!("skipped: no private dbus-daemon");
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let service = {
            let (paths, address, stop) = (paths(&dir), daemon.address.clone(), stop.clone());
            std::thread::spawn(move || {
                hypertk::dconf::service::run(
                    hypertk::dconf::service::ServiceOptions {
                        paths,
                        bus: Bus::Address(address),
                    },
                    Some(stop),
                )
            })
        };
        let finish = || {
            stop.store(true, Ordering::SeqCst);
        };
        let ours = Rc::new(client(&dir, &daemon.address));
        // The store's watch: handlers called from this test's dispatch loop.
        let handlers: Rc<RefCell<Vec<(String, Handler)>>> = Rc::default();
        let watch: Watch = {
            let (handlers, ours) = (handlers.clone(), ours.clone());
            Rc::new(move |dir: &str, handler: Rc<dyn Fn(&Change)>| {
                ours.watch(dir);
                handlers.borrow_mut().push((dir.to_owned(), handler));
                Subscription::empty()
            })
        };
        let store = Store::new(testing::model(), ours.clone(), watch);
        let border = store.value(&BORDER).unwrap();
        border.set(Variant::Int64(6)).unwrap();
        assert_eq!(
            border.get(),
            Variant::Int64(6),
            "the overlay shows it at once"
        );
        ours.sync().unwrap();
        let other = client(&dir, &daemon.address);
        assert_eq!(other.read(BORDER.path()), Some(Variant::Int64(6)));
        // An external write reaches the store's value after dispatch.
        other.write(BORDER.path(), Some(Variant::Int64(9))).unwrap();
        other.sync().unwrap();
        let seen: RefCell<Vec<Change>> = RefCell::default();
        let deliver = || {
            for change in ours.dispatch() {
                for (dir, handler) in handlers.borrow().iter() {
                    if change
                        .full_paths()
                        .iter()
                        .any(|p| p.starts_with(dir.as_str()) || dir.starts_with(p.as_str()))
                    {
                        handler(&change);
                    }
                }
                seen.borrow_mut().push(change);
            }
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while border.get() != Variant::Int64(9) {
            assert!(Instant::now() < deadline, "the external write did not show");
            deliver();
            std::thread::sleep(Duration::from_millis(20));
        }
        finish();
        drop(store);
        let _ = service.join();
        drop(daemon);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
