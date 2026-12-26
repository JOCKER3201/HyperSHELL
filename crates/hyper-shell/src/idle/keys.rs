// hyper-shell, no QML counterpart: the props of one child schema of org.hyperde.shell (org.hyperde.shell.idle,
// org.hyperde.shell.screensaver, org.hyperde.shell.wallpaper-video; docs/SHELL-P5.md, "Settings"), bound to dconf the
// way core/settings.rs binds org.hyperde.shell: every prop reads its key, follows external changes and writes when set;
// a write that failed is kept in memory (core/settings.rs, `is_failed_write`).
//
// Complete in the contract; owner: idle-policy (it keeps and tests it; p5-screensaver and p5-wallpaper-video use it).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use hypertk::dconf::schema::{CompiledSchemas, compile, parse_schema_xml};
use hypertk::dconf::{Change, Schema};
use hypertk::gvariant::{FromVariant, ToVariant};
use hypertk::reactive::Subscription;
use hypertk::{App, Prop, Setting};

use crate::core::settings::{SCHEMA_XML, Watcher};

/// Where a [`KeySet`]'s props come from.
enum Source {
    /// The schema's defaults (or the caller's fallbacks), in memory only.
    Defaults(Option<Schema>),
    /// dconf keys at the schema's path.
    Bound {
        dconf: Rc<hypertk::dconf::Settings>,
        watcher: Watcher,
    },
}

/// The props of one child schema. Keep it for as long as the props are used: it holds the bindings.
pub struct KeySet {
    schema_id: &'static str,
    source: Source,
    bindings: RefCell<Vec<Box<dyn Any>>>,
}

/// A child schema of the embedded XML (`core::settings::SCHEMA_XML`), compiled in memory; `None` (logged) when the
/// XML has no such schema or does not compile.
pub fn schema(schema_id: &str) -> Option<Schema> {
    let file_name = "org.hyperde.shell.gschema.xml";
    let compiled = parse_schema_xml(SCHEMA_XML, file_name)
        .and_then(|file| compile(&[file]))
        .map_err(|error| error.to_string())
        .and_then(|bytes| CompiledSchemas::from_bytes(bytes).map_err(|error| error.to_string()));
    match compiled {
        Ok(schemas) => {
            let schema = schemas.schema(schema_id);
            if schema.is_none() {
                log::warn!(
                    "settings: the schema {schema_id} is missing; its defaults are the built-in ones"
                );
            }
            schema
        }
        Err(error) => {
            log::warn!("settings: {file_name} does not compile: {error}");
            None
        }
    }
}

impl KeySet {
    /// Every prop at its key's default, kept in memory (tests, headless contexts, no dconf).
    pub fn in_memory(schema_id: &'static str) -> KeySet {
        KeySet {
            schema_id,
            source: Source::Defaults(schema(schema_id)),
            bindings: RefCell::new(Vec::new()),
        }
    }

    /// The props bound to the schema's keys on the app's dconf client (`App::dconf`, `App::watch_dconf`), at the
    /// schema's own path. Without dconf or without the schema: a warning and [`KeySet::in_memory`].
    pub fn open(app: &App, schema_id: &'static str) -> KeySet {
        let client = match app.dconf() {
            Ok(client) => client,
            Err(error) => {
                log::warn!("settings: dconf is not available for {schema_id}: {error}");
                return KeySet::in_memory(schema_id);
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
        KeySet::bind(client, schema_id, watcher)
    }

    /// The props bound to the schema's keys on `client` with changes from `watcher` (tests pass a private client and
    /// its own watcher). Without the schema: a warning and [`KeySet::in_memory`].
    pub fn bind(
        client: Rc<hypertk::dconf::Client>,
        schema_id: &'static str,
        watcher: Watcher,
    ) -> KeySet {
        let Some(found) = schema(schema_id) else {
            return KeySet::in_memory(schema_id);
        };
        match hypertk::dconf::Settings::new(client, found, None) {
            Ok(dconf) => KeySet {
                schema_id,
                source: Source::Bound {
                    dconf: Rc::new(dconf),
                    watcher,
                },
                bindings: RefCell::new(Vec::new()),
            },
            Err(error) => {
                log::warn!("settings: dconf is not available for {schema_id}: {error}");
                KeySet::in_memory(schema_id)
            }
        }
    }

    /// The schema's id.
    pub fn schema_id(&self) -> &'static str {
        self.schema_id
    }

    /// Whether the props are bound to dconf (false: in memory).
    pub fn is_bound(&self) -> bool {
        matches!(self.source, Source::Bound { .. })
    }

    /// The prop of `key`: bound to dconf, or in memory at the schema's default. `fallback` is used (logged) only when
    /// the schema lacks the key or its value does not convert; the settings' tests check that every fallback equals
    /// the schema's default.
    pub fn prop<T: ToVariant + FromVariant + Clone + PartialEq + 'static>(
        &self,
        key: &str,
        fallback: T,
    ) -> Prop<T> {
        match &self.source {
            Source::Defaults(schema) => {
                let default = schema
                    .as_ref()
                    .and_then(|schema| schema.key(key))
                    .and_then(|key| T::from_variant(&key.default));
                match default {
                    Some(value) => Prop::new(value),
                    None => {
                        if schema.is_some() {
                            log::warn!(
                                "settings: {}: no usable default for {key}",
                                self.schema_id()
                            );
                        }
                        Prop::new(fallback)
                    }
                }
            }
            Source::Bound { dconf, watcher } => {
                let watcher = watcher.clone();
                let bound: Result<Setting<T>, _> =
                    Setting::with_watcher(dconf.clone(), key, move |dir, handler| {
                        // A write that failed comes back as a change of the key, `own` and without a tag (core/settings.rs):
                        // keep the value in memory instead of putting the old one back.
                        let handler: Rc<dyn Fn(&Change)> = Rc::new(move |change: &Change| {
                            if !(change.own && change.tag.is_empty()) {
                                handler(change);
                            }
                        });
                        watcher(dir, handler)
                    });
                match bound {
                    Ok(setting) => {
                        let prop = setting.prop().clone();
                        self.bindings.borrow_mut().push(Box::new(setting));
                        prop
                    }
                    Err(error) => {
                        log::warn!("settings: {}: {key}: {error}", self.schema_id);
                        Prop::new(fallback)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use hypertk::core::{EventLoop, Interest, Registration};
    use hypertk::dconf::{Change, Client, ClientOptions, DconfPaths, Profile};
    use hypertk::gvariant::Variant;
    use hypertk::reactive::Subscription;
    use hypertk::{Prop, batch};

    use super::*;
    use crate::core::settings::testing::{PrivateDconf, TestDir};

    #[test]
    fn in_memory_props_are_the_schema_defaults() {
        let keys = KeySet::in_memory("org.hyperde.shell.idle");
        assert!(!keys.is_bound());
        assert_eq!(keys.schema_id(), "org.hyperde.shell.idle");
        // The schema's defaults win over the fallbacks given here.
        assert_eq!(keys.prop::<u32>("dim-battery", 7).get(), 120);
        assert_eq!(keys.prop::<f64>("dim-level", 0.0).get(), 0.6);
        assert_eq!(
            keys.prop::<String>("suspend-action-ac", String::new())
                .get(),
            "suspend"
        );
        // A key the schema lacks takes the fallback (logged).
        assert_eq!(keys.prop::<u32>("no-such-key", 7).get(), 7);
        // A value that does not convert takes the fallback too.
        assert_eq!(keys.prop::<String>("dim-battery", "x".into()).get(), "x");
    }

    #[test]
    fn a_missing_schema_falls_back() {
        assert!(schema("org.hyperde.shell.no-such-schema").is_none());
        let keys = KeySet::in_memory("org.hyperde.shell.no-such-schema");
        assert!(keys.prop::<bool>("enabled", true).get());
        assert_eq!(keys.prop::<u32>("dim-ac", 42).get(), 42);
        // The other child schemas of the XML exist.
        assert!(schema("org.hyperde.shell.screensaver").is_some());
        assert!(schema("org.hyperde.shell.wallpaper-video").is_some());
    }

    /// The client's changes on the loop, handed to the watcher's handlers; `seen` counts every change the client
    /// reported (failed writes included).
    /// The handlers the watcher was given.
    type Handlers = Rc<RefCell<Vec<Rc<dyn Fn(&Change)>>>>;

    struct Dispatch {
        handlers: Handlers,
        failed: Rc<Cell<usize>>,
        _registration: Registration,
    }

    fn dispatch(event_loop: &EventLoop, client: &Rc<Client>) -> Dispatch {
        let handlers: Handlers = Rc::default();
        let failed = Rc::new(Cell::new(0));
        let registration = {
            let (reader, handlers, failed) = (client.clone(), handlers.clone(), failed.clone());
            event_loop
                .add_fd(client.fd(), Interest::READABLE, move |_| {
                    let client = &reader;
                    let changes = client.dispatch();
                    let handlers = handlers.borrow().clone();
                    batch(|| {
                        for change in &changes {
                            if change.own && change.tag.is_empty() {
                                failed.set(failed.get() + 1);
                            }
                            for handler in &handlers {
                                handler(change);
                            }
                        }
                    });
                })
                .unwrap()
        };
        Dispatch {
            handlers,
            failed,
            _registration: registration,
        }
    }

    fn watcher(client: &Rc<Client>, dispatch: &Dispatch) -> Watcher {
        let (client, handlers) = (client.clone(), dispatch.handlers.clone());
        Rc::new(move |dir: &str, handler: Rc<dyn Fn(&Change)>| {
            client.watch(dir);
            handlers.borrow_mut().push(handler);
            let client = client.clone();
            let dir = dir.to_owned();
            Subscription::new(move || client.unwatch(&dir))
        })
    }

    fn run_until(event_loop: &EventLoop, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .unwrap();
        }
    }

    #[test]
    fn bound_props_follow_dconf_and_write_their_keys() {
        let dir = TestDir::new("idle-keys-bind");
        let Some(dconf) = PrivateDconf::start(dir.path()) else {
            println!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = EventLoop::new().unwrap();
        let ours = dconf.client();
        ours.write("/org/hyperde/shell/idle/dim-ac", Some(Variant::Uint32(45)))
            .unwrap();
        ours.sync().unwrap();
        let dispatch = dispatch(&event_loop, &ours);
        let keys = KeySet::bind(
            ours.clone(),
            "org.hyperde.shell.idle",
            watcher(&ours, &dispatch),
        );
        assert!(keys.is_bound());
        let dim: Prop<u32> = keys.prop("dim-ac", 0);
        let fade: Prop<u32> = keys.prop("fade-seconds", 5);
        assert_eq!(dim.get(), 45, "a value written before binding is read");
        assert_eq!(fade.get(), 5, "an unset key is its default");
        // An external change reaches the prop.
        let other = dconf.client();
        other
            .write(
                "/org/hyperde/shell/idle/fade-seconds",
                Some(Variant::Uint32(9)),
            )
            .unwrap();
        other.sync().unwrap();
        run_until(&event_loop, "the external change", || fade.get() == 9);
        // A write through the prop reaches the key at the schema's path.
        dim.set(70);
        ours.sync().unwrap();
        assert_eq!(
            dconf.client().read("/org/hyperde/shell/idle/dim-ac"),
            Some(Variant::Uint32(70))
        );
    }

    #[test]
    fn a_failed_write_is_kept_in_memory() {
        // A bus without the dconf writer: every write fails.
        let Some(bus) = crate::services::fakes::private_bus("idlekeys") else {
            println!("skipped: dbus-daemon not found");
            return;
        };
        let dir = TestDir::new("idle-keys-failed");
        let runtime = hypertk::core::testing::ShortTempDir::new("hsidlek").unwrap();
        let client = Rc::new(
            Client::new(ClientOptions {
                profile: Some(Profile::default_profile()),
                paths: Some(DconfPaths {
                    config_home: dir.path().join("config"),
                    runtime_dir: runtime.path().to_owned(),
                    sysconf_dir: dir.path().join("etc"),
                    data_dirs: vec![dir.path().join("share")],
                }),
                bus: hypertk::dconf::Bus::Address(bus.address().to_owned()),
            })
            .unwrap(),
        );
        let event_loop = EventLoop::new().unwrap();
        let dispatch = dispatch(&event_loop, &client);
        let keys = KeySet::bind(
            client.clone(),
            "org.hyperde.shell.idle",
            watcher(&client, &dispatch),
        );
        let dim: Prop<u32> = keys.prop("dim-ac", 0);
        assert_eq!(dim.get(), 0);
        dim.set(30);
        run_until(&event_loop, "the failed write's report", || {
            dispatch.failed.get() > 0
        });
        assert_eq!(dim.get(), 30, "the value stays in memory");
    }
}
