// hyper-shell, no QML counterpart: what the unit tests share (docs/SETTINGS.md section 13): the model of the embedded
// catalogues, an in-memory store, temporary desktops for Lua stores, test directories under the target directory, a
// page context on a headless window, and a fake HyperWM.
//
// Owner: settings-core. The page builders' unit tests use these helpers; their signatures are the contract's.

#![allow(
    dead_code,
    reason = "helpers shared by every builder's tests; each test binary uses part of them"
)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hypertk::core::geom::Size;
use hypertk::testing::HeadlessWindow;
use hypertk::text::FontDb;
use hypertk::{Item, Prop};

use crate::compositor::CompositorSync;
use crate::data::{SchemaModel, Store};
use crate::frame::overlay::Overlay;
use crate::host::{FontFamilies, LocalDateTime};
use crate::page::{Navigator, PageContext};
use crate::services::{ServiceConfig, Services};
use crate::style::Style;
use crate::theme::Theme;

/// The shell's data directory (the fonts).
pub fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// The application's model from the embedded catalogues (`SchemaModel::application`): the shell's keys with GNOME's,
/// HyperWM's options and lists, HyperDE's keys and services; built once per thread.
pub fn model() -> Rc<SchemaModel> {
    thread_local! {
        static MODEL: RefCell<Option<Rc<SchemaModel>>> = const { RefCell::new(None) };
    }
    MODEL.with(|cell| {
        if let Some(model) = cell.borrow().as_ref() {
            return model.clone();
        }
        let model = Rc::new(SchemaModel::application());
        *cell.borrow_mut() = Some(model.clone());
        model
    })
}

/// The same model: GNOME's keys are keys of the shell's catalogue now (the name is kept for the builders' tests).
pub fn model_with_gnome() -> Rc<SchemaModel> {
    model()
}

/// A temporary desktop for a Lua store: the configuration, state, defaults and runtime directories under a fresh
/// [`tmp_dir`], and the locations of them (built with `Locations::from_vars`, so no test changes the environment).
pub struct LuaDesk {
    /// The test's directory.
    pub dir: PathBuf,
    /// The locations (`$CFG` = `<dir>/config`, `$STATE` = `<dir>/state`, `$DEFAULTS` = `<dir>/defaults`, the lock
    /// under `<dir>/runtime`).
    pub locations: hypertk::luaconf::paths::Locations,
}

impl LuaDesk {
    /// A fresh desktop (`safe`: in safe mode).
    pub fn new(name: &str, safe: bool) -> LuaDesk {
        let dir = tmp_dir(name);
        for sub in ["config", "state", "defaults", "runtime"] {
            std::fs::create_dir_all(dir.join(sub)).expect("the desktop's directories");
        }
        let vars: Vec<(&str, PathBuf)> = vec![
            ("HYPERDE_CONFIG_DIR", dir.join("config")),
            ("HYPERDE_STATE_DIR", dir.join("state")),
            ("HYPERDE_DEFAULTS_DIR", dir.join("defaults")),
            ("XDG_RUNTIME_DIR", dir.join("runtime")),
        ];
        let lookup = |name: &str| -> Option<std::ffi::OsString> {
            if name == "HYPERDE_SAFE_MODE" {
                return safe.then(|| "1".into());
            }
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone().into_os_string())
        };
        let locations =
            hypertk::luaconf::paths::Locations::from_vars(&lookup).expect("the test's locations");
        LuaDesk { dir, locations }
    }

    /// The configuration directory.
    pub fn config(&self) -> PathBuf {
        self.locations.config_dir.clone()
    }

    /// Writes a file under the configuration directory.
    pub fn write(&self, relative: &str, text: &str) -> PathBuf {
        write_file(&self.config(), relative, text)
    }

    /// Writes a packaged default under the defaults directory.
    pub fn write_default(&self, relative: &str, text: &str) -> PathBuf {
        write_file(&self.locations.defaults_dir, relative, text)
    }

    /// A file's text under the configuration directory (empty when missing).
    pub fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.config().join(relative)).unwrap_or_default()
    }

    /// The options of a Lua store on this desktop (HyperDE's catalogue as in the application; no HyperWM, no dconf).
    pub fn options(&self) -> crate::data::LuaStoreOptions {
        crate::data::LuaStoreOptions::new(self.locations.clone()).with_hyperde()
    }

    /// A Lua store on this desktop with `options` (not watched).
    pub fn store_with(&self, options: crate::data::LuaStoreOptions) -> Rc<Store> {
        Rc::new(Store::lua(model(), options, None))
    }

    /// A Lua store on this desktop (no HyperWM, no dconf, not watched).
    pub fn store(&self) -> Rc<Store> {
        self.store_with(self.options())
    }

    /// A Lua store on this desktop with HyperWM's reports from `fake` (not watched).
    pub fn store_with_hyperwm(&self, fake: &FakeHyperwm) -> Rc<Store> {
        let mut options = self.options();
        options.hyperwm = Some(fake.paths.request.clone());
        self.store_with(options)
    }
}

/// An in-memory store on [`model_with_gnome`].
pub fn gnome_store() -> Rc<Store> {
    Rc::new(Store::in_memory(model_with_gnome()))
}

/// An in-memory store on [`model`].
pub fn store() -> Rc<Store> {
    Rc::new(Store::in_memory(model()))
}

/// A fresh directory of a unit test under the target directory's `tmp` (`CARGO_TARGET_TMPDIR` is given to
/// integration tests only: the test binary lives in `<target>/<profile>/deps`).
pub fn tmp_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let exe = std::env::current_exe().expect("the test binary's path");
    let target = exe
        .ancestors()
        .nth(3)
        .expect("the target directory above <profile>/deps")
        .to_path_buf();
    let dir = target.join("tmp").join(format!(
        "{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// A headless window (`width` × `height` logical pixels, dp 1) with a page context: an in-memory store on
/// [`model_with_gnome`], an idle compositor helper, headless services under a fresh [`tmp_dir`], the baseline dark
/// theme, the shell's fonts loaded into the thread's font database, the overlay over the content, an inert navigator.
pub fn context(width: f32, height: f32) -> (HeadlessWindow, Rc<PageContext>) {
    let dir = tmp_dir("settings-context");
    let services = Services::new(ServiceConfig::headless(&dir), None);
    let context = context_on(gnome_store(), services);
    let window = HeadlessWindow::new(Size::new(width, height));
    let overlay = context.overlay.item().clone();
    window.content_item().add_child(&overlay);
    overlay.anchors().fill(Some(&window.content_item()));
    (window, context)
}

/// The shell's fonts in this thread's toolkit (texts need a font to have a size): the families' names.
pub fn fonts() -> FontFamilies {
    thread_local! {
        static FONTS: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    }
    let (text, icons) = FONTS.with(|cell| {
        if let Some(names) = cell.borrow().as_ref() {
            return names.clone();
        }
        let mut db = FontDb::new();
        let mut load = |file: &str, fallback: &str| -> String {
            let path = data_dir().join(file);
            match db.add_file(&path) {
                Ok(faces) => faces
                    .first()
                    .and_then(|face| db.face(*face))
                    .and_then(|face| face.families.first().cloned())
                    .unwrap_or_else(|| fallback.to_owned()),
                Err(error) => {
                    println!("skipped font {}: {error}", path.display());
                    fallback.to_owned()
                }
            }
        };
        let text = load("fonts/google-sans-flex/GoogleSansFlex.ttf", "sans-serif");
        let icons = load(
            "fonts/material-symbols/MaterialSymbolsRounded.ttf",
            "Material Symbols Rounded",
        );
        hypertk::elements::set_font_db(Rc::new(RefCell::new(db)));
        hypertk::elements::fonts_changed();
        let names = (text, icons);
        *cell.borrow_mut() = Some(names.clone());
        names
    });
    FontFamilies {
        text: Prop::new(text).read_only(),
        icons: Prop::new(icons).read_only(),
    }
}

/// A page context on a store and services (headless: no App): an idle compositor helper on the services, the
/// baseline dark theme, dp 1, the shell's fonts, animations on, an overlay on a fresh item, an inert navigator.
pub fn context_on(store: Rc<Store>, services: Rc<Services>) -> Rc<PageContext> {
    let theme = Theme::baseline(true);
    let style = Style::new(
        Prop::new(1.0).read_only(),
        fonts(),
        Prop::new(true).read_only(),
    );
    let overlay = Overlay::styled(Item::new(), theme.clone(), style.clone());
    let compositor =
        CompositorSync::start(&services, Some(store.clone()), Vec::new(), Vec::new(), None);
    Rc::new(PageContext {
        store,
        compositor,
        services,
        theme,
        style,
        overlay,
        navigator: Navigator::inert(),
        app: None,
        clock: Prop::new(LocalDateTime::default()).read_only(),
    })
}

/// What the fake's threads share.
#[derive(Default)]
struct FakeShared {
    replies: Mutex<HashMap<String, String>>,
    requests: Mutex<Vec<String>>,
    peers: Mutex<Vec<UnixStream>>,
    stop: AtomicBool,
}

/// A fake HyperWM for unit tests (docs/SETTINGS.md section 13): two Unix sockets in a short temporary directory
/// answering canned replies (`j/getoption`, `j/monitors all`, `j/devices`, `j/binds`, `j/configerrors` → `[]`,
/// `j/version`, `dispatch`, `reload`, `setcursor` and `keyword` → `ok`, `eval` → HyperWM's refusal) and recording every request;
/// event lines can be written to its event socket.
pub struct FakeHyperwm {
    /// The socket paths to give `ServiceConfig::hyperwm`.
    pub paths: hypertk_svc_hyperwm::SocketPaths,
    shared: Arc<FakeShared>,
    threads: Vec<JoinHandle<()>>,
    _dir: hypertk::core::testing::ShortTempDir,
}

impl FakeHyperwm {
    /// Starts it (stops with its last handle).
    pub fn start() -> FakeHyperwm {
        let dir = hypertk::core::testing::ShortTempDir::new("hsfh").expect("a short directory");
        let instance = dir.path().join("hyperwm");
        std::fs::create_dir_all(&instance).expect("the instance directory");
        let paths = hypertk_svc_hyperwm::SocketPaths::in_dir(&instance);
        let shared = Arc::new(FakeShared::default());
        {
            let mut replies = shared.replies.lock().expect("the replies");
            for (command, reply) in [
                ("j/monitors", "[]"),
                ("j/monitors all", "[]"),
                ("j/workspaces", "[]"),
                ("j/activeworkspace", "{}"),
                ("j/clients", "[]"),
                ("j/activewindow", "{}"),
                ("j/layers", "{}"),
                (
                    "j/devices",
                    "{\"mice\": [], \"keyboards\": [], \"tablets\": [], \"touch\": [], \"switches\": []}",
                ),
                ("j/workspacerules", "[]"),
                ("j/locked", "{\"locked\": false}"),
                ("j/submap", "\"default\""),
                ("j/binds", "[]"),
                ("j/configerrors", "[\n]\n"),
                ("j/version", "{\"version\": \"0.0.1\", \"tag\": \"v0.0.1\"}"),
            ] {
                replies.insert(command.to_owned(), reply.to_owned());
            }
        }
        let request = UnixListener::bind(&paths.request).expect("the request socket");
        request.set_nonblocking(true).expect("non-blocking");
        let events = UnixListener::bind(&paths.events).expect("the event socket");
        events.set_nonblocking(true).expect("non-blocking");
        let mut threads = Vec::new();
        {
            let shared = shared.clone();
            threads.push(std::thread::spawn(move || {
                while !shared.stop.load(Ordering::SeqCst) {
                    match request.accept() {
                        Ok((mut stream, _)) => serve(&mut stream, &shared),
                        Err(_) => std::thread::sleep(Duration::from_millis(2)),
                    }
                }
            }));
        }
        {
            let shared = shared.clone();
            threads.push(std::thread::spawn(move || {
                while !shared.stop.load(Ordering::SeqCst) {
                    while let Ok((stream, _)) = events.accept() {
                        let _ = stream.set_nonblocking(false);
                        shared.peers.lock().expect("the peers").push(stream);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }));
        }
        FakeHyperwm {
            paths,
            shared,
            threads,
            _dir: dir,
        }
    }

    /// Sets the reply of a request (exact text, as sent: `j/getoption input:kb_layout`).
    pub fn reply(&self, request: &str, reply: &str) {
        self.shared
            .replies
            .lock()
            .expect("the replies")
            .insert(request.to_owned(), reply.to_owned());
    }

    /// The requests received so far, in order (batches split into their commands).
    pub fn requests(&self) -> Vec<String> {
        self.shared.requests.lock().expect("the requests").clone()
    }

    /// Writes an event line (`configreloaded>>`).
    pub fn event(&self, line: &str) {
        for peer in self.shared.peers.lock().expect("the peers").iter_mut() {
            let _ = peer.write_all(format!("{line}\n").as_bytes());
        }
    }

    /// Whether a client is connected to the event socket.
    pub fn has_event_peer(&self) -> bool {
        !self.shared.peers.lock().expect("the peers").is_empty()
    }
}

impl Drop for FakeHyperwm {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// HyperWM's settings reports for a fake HyperWM (`j/configsources`, `j/configfiles`, `j/configerrors`) on a
/// [`LuaDesk`]: what HyperWM would report after evaluating the desktop's `hyperwm.lua` files.
#[derive(Clone, Debug)]
pub struct FakeReports {
    /// `j/configsources`.
    pub sources: hypertk::luaconf::report::SourcesReport,
    /// `j/configfiles`.
    pub files: hypertk::luaconf::report::FilesReport,
    /// `j/configerrors`.
    pub errors: Vec<String>,
}

impl FakeReports {
    /// Nothing set, the main file planned (and loaded), autoreload on.
    pub fn new(desk: &LuaDesk) -> FakeReports {
        use hypertk::luaconf::paths::Program;
        use hypertk::luaconf::plan::LayerKind;
        use hypertk::luaconf::report::{FileReport, FileStatusReport, FilesReport, SourcesReport};
        let main = desk.config().join("hyperwm.lua");
        FakeReports {
            sources: SourcesReport {
                generation: 1,
                program: Program::HyperWm,
                options: Vec::new(),
                lists: Vec::new(),
                runtime: Vec::new(),
            },
            files: FilesReport {
                generation: 1,
                program: Program::HyperWm,
                config_dir: desk.config(),
                main_file: main.clone(),
                safe_mode: false,
                autoreload: true,
                unmigrated: None,
                files: vec![FileReport {
                    path: main,
                    layer: LayerKind::Main,
                    rank: 5,
                    status: FileStatusReport::Ok,
                    error: None,
                    warning: None,
                    dropped_callbacks: 0,
                }],
                errors: Vec::new(),
            },
            errors: Vec::new(),
        }
    }

    /// The origin of a write in `file` (`None`: the built-ins) at `line`.
    pub fn origin(
        file: Option<&Path>,
        line: Option<u32>,
        layer: hypertk::luaconf::plan::LayerKind,
    ) -> hypertk::luaconf::report::OriginReport {
        hypertk::luaconf::report::OriginReport {
            layer,
            rank: match layer {
                hypertk::luaconf::plan::LayerKind::Main => 5,
                hypertk::luaconf::plan::LayerKind::Module => 10,
                _ => 1,
            },
            file: file.map(Path::to_path_buf),
            line,
            seq: 1,
        }
    }

    /// An option set in `file` at `line` (the strongest write first in `chain`: the lower ones, strongest first).
    pub fn option(
        mut self,
        key: &str,
        value: hypertk::luaconf::value::Value,
        origin: hypertk::luaconf::report::OriginReport,
        chain: Vec<(
            hypertk::luaconf::value::Value,
            hypertk::luaconf::report::OriginReport,
        )>,
    ) -> FakeReports {
        self.sources
            .options
            .push(hypertk::luaconf::report::OptionSource {
                key: key.to_owned(),
                value,
                effective: None,
                origin,
                chain: chain
                    .into_iter()
                    .map(|(value, origin)| hypertk::luaconf::report::ChainItem { value, origin })
                    .collect(),
            });
        self
    }

    /// A list entry (appended to the list's assembled entries).
    pub fn entry(
        mut self,
        list: &str,
        fields: &[(&str, hypertk::luaconf::value::Value)],
        identity: Option<&[(&str, &str)]>,
        origin: hypertk::luaconf::report::OriginReport,
    ) -> FakeReports {
        let index = self.sources.lists.iter().filter(|e| e.list == list).count() as u32;
        self.sources
            .lists
            .push(hypertk::luaconf::report::EntrySource {
                list: list.to_owned(),
                index,
                identity: identity.map(|identity| {
                    identity
                        .iter()
                        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                        .collect()
                }),
                fields: fields
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect(),
                merged_from: vec![origin.clone()],
                origin,
                has_callback: false,
            });
        self
    }

    /// A planned file with its status.
    pub fn file(
        mut self,
        path: &Path,
        layer: hypertk::luaconf::plan::LayerKind,
        status: hypertk::luaconf::report::FileStatusReport,
        error: Option<&str>,
    ) -> FakeReports {
        self.files.files.retain(|file| file.path != path);
        self.files.files.push(hypertk::luaconf::report::FileReport {
            path: path.to_path_buf(),
            layer,
            rank: 5,
            status,
            error: error.map(|message| hypertk::luaconf::report::ConfigError {
                file: Some(path.to_path_buf()),
                line: Some(1),
                message: message.to_owned(),
            }),
            warning: None,
            dropped_callbacks: 0,
        });
        self
    }

    /// Serves the reports from `fake`.
    pub fn serve(&self, fake: &FakeHyperwm) {
        fake.reply(
            "j/configsources",
            &serde_json::to_string(&self.sources).expect("the sources report"),
        );
        fake.reply(
            "j/configfiles",
            &serde_json::to_string(&self.files).expect("the files report"),
        );
        fake.reply(
            "j/configerrors",
            &serde_json::to_string(&self.errors).expect("the errors"),
        );
    }
}

/// One request: read it, answer it (a batch command by command), close.
fn serve(stream: &mut UnixStream, shared: &FakeShared) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buffer = vec![0u8; 1024 * 1024 + 1];
    let Ok(count) = stream.read(&mut buffer) else {
        return;
    };
    if count == 0 {
        return;
    }
    let request = String::from_utf8_lossy(&buffer[..count]).into_owned();
    let commands: Vec<String> = match request.strip_prefix("[[BATCH]]") {
        Some(batch) => split_batch(batch),
        None => vec![request],
    };
    let replies: Vec<String> = commands
        .iter()
        .map(|command| {
            shared
                .requests
                .lock()
                .expect("the requests")
                .push(command.clone());
            if let Some(reply) = shared.replies.lock().expect("the replies").get(command) {
                return reply.clone();
            }
            if command.starts_with("eval ") || command == "eval" {
                // crates/compositor/src/ipc/s1/commands.rs answers `eval` and `repl` so.
                "eval is not supported yet: HyperWM keeps its settings in dconf".to_owned()
            } else if command.starts_with("dispatch ")
                || command == "reload"
                || command.starts_with("setcursor ")
                || command.starts_with("keyword ")
            {
                "ok".to_owned()
            } else if command.starts_with("j/getoption ") {
                "no such option".to_owned()
            } else {
                "unknown request".to_owned()
            }
        })
        .collect();
    let _ = stream.write_all(replies.join("\n\n\n").as_bytes());
}

/// A batch's commands: split at unescaped `;`, `\;` and `\\` unescaped (HyperWM's framing, crates/compositor/src/ipc/s1/s1.rs).
fn split_batch(batch: &str) -> Vec<String> {
    let chars: Vec<char> = batch.chars().collect();
    let mut commands = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i <= chars.len() {
        if i == chars.len() || chars[i] == ';' {
            commands.push(current.trim().to_owned());
            current.clear();
            i += 1;
            continue;
        }
        if chars[i] == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], '\\' | ';') {
            i += 1;
        }
        current.push(chars[i]);
        i += 1;
    }
    commands
}

/// Iterates a loop until `done` holds, at most `timeout` (false then).
pub fn dispatch_until(
    event_loop: &hypertk::core::EventLoop,
    timeout: Duration,
    done: impl Fn() -> bool,
) -> bool {
    let end = Instant::now() + timeout;
    while !done() {
        if Instant::now() >= end {
            return false;
        }
        let _ = event_loop.dispatch(Some(Duration::from_millis(10)));
    }
    true
}

/// A file under a test directory with its parents created.
pub fn write_file(dir: &Path, relative: &str, text: &str) -> PathBuf {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the file's directory");
    }
    std::fs::write(&path, text).expect("the file");
    path
}

/// A private dconf for unit tests: a private bus with hypertk-dconf's service on a thread and a client of it, under
/// a test directory; stopped on drop. `None` (and "skipped" printed) without `dbus-daemon`.
pub struct PrivateDconf {
    /// The client (the store's and the helper's).
    pub client: Rc<hypertk::dconf::Client>,
    stop: Arc<AtomicBool>,
    service: Option<JoinHandle<()>>,
    bus: Option<hypertk_dbus::testing::PrivateBus>,
    dir: PathBuf,
}

impl PrivateDconf {
    /// Starts it (the default profile: the user database only).
    pub fn start(name: &str) -> Option<PrivateDconf> {
        PrivateDconf::start_with(name, hypertk::dconf::Profile::default_profile(), |_| {})
    }

    /// Starts it with `profile`; `prepare` runs on the fresh directories before the client opens them (system
    /// databases with locks are written there).
    pub fn start_with(
        name: &str,
        profile: hypertk::dconf::Profile,
        prepare: impl FnOnce(&hypertk::dconf::DconfPaths),
    ) -> Option<PrivateDconf> {
        use hypertk::dconf::{Bus, Client, ClientOptions, DconfPaths};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("hsdc") else {
            println!("skipped: no private dbus-daemon");
            return None;
        };
        let dir = tmp_dir(name);
        for sub in ["config", "runtime", "etc", "share"] {
            std::fs::create_dir_all(dir.join(sub)).expect("the dconf directories");
        }
        let paths = DconfPaths {
            config_home: dir.join("config"),
            runtime_dir: dir.join("runtime"),
            sysconf_dir: dir.join("etc"),
            data_dirs: vec![dir.join("share")],
        };
        prepare(&paths);
        let stop = Arc::new(AtomicBool::new(false));
        let service = {
            let (paths, address, stop) = (paths.clone(), bus.address().to_owned(), stop.clone());
            std::thread::spawn(move || {
                let _ = hypertk::dconf::service::run(
                    hypertk::dconf::service::ServiceOptions {
                        paths,
                        bus: Bus::Address(address),
                    },
                    Some(stop),
                );
            })
        };
        let client = Client::new(ClientOptions {
            profile: Some(profile),
            paths: Some(paths),
            bus: Bus::Address(bus.address().to_owned()),
        })
        .expect("a dconf client");
        Some(PrivateDconf {
            client: Rc::new(client),
            stop,
            service: Some(service),
            bus: Some(bus),
            dir,
        })
    }

    /// Another program's client of the same database (on the same bus, with the default profile): what it sees of
    /// the writes of [`PrivateDconf::client`].
    pub fn other_client(&self) -> hypertk::dconf::Client {
        use hypertk::dconf::{Bus, Client, ClientOptions, DconfPaths, Profile};
        let bus = self.bus.as_ref().expect("the bus runs while this lives");
        Client::new(ClientOptions {
            profile: Some(Profile::default_profile()),
            paths: Some(DconfPaths {
                config_home: self.dir.join("config"),
                runtime_dir: self.dir.join("runtime"),
                sysconf_dir: self.dir.join("etc"),
                data_dirs: vec![self.dir.join("share")],
            }),
            bus: Bus::Address(bus.address().to_owned()),
        })
        .expect("a dconf client")
    }

    /// Waits until the service takes writes: its thread starts with the helper, and a write sent before it owns its bus
    /// name is refused (D-Bus activation never lets that happen in a session; the refusal only shows in the writer's
    /// `dispatch`). Writes a probe key until another client sees it, then removes it. `false` when the service does
    /// not answer within 10 s.
    pub fn wait_ready(&self) -> bool {
        const PROBE: &str = "/org/hyperde/settings-tests/probe";
        let other = self.other_client();
        let deadline = Instant::now() + Duration::from_secs(10);
        let ready = loop {
            let _ = self
                .client
                .write(PROBE, Some(hypertk::dconf::Variant::Boolean(true)));
            let _ = self.client.sync();
            let _ = self.client.dispatch();
            if other.read(PROBE).is_some() {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        if ready {
            let _ = self.client.write(PROBE, None);
            let _ = self.client.sync();
            let _ = self.client.dispatch();
        }
        ready
    }

    /// Writes a key and waits until the service has it.
    pub fn write(&self, key: &str, value: Option<hypertk::dconf::Variant>) {
        self.client.write(key, value).expect("the write");
        self.client.sync().expect("the sync");
    }
}

impl Drop for PrivateDconf {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(service) = self.service.take() {
            let _ = service.join();
        }
        drop(self.bus.take());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A stand-in program written by the test (`/bin/sh` script under the test's directory): it logs its arguments to
/// `<name>.log` beside it, then runs `body`; returns its path (as hyper-shell's `tests/tiles_tools_support` writes
/// them).
pub fn fixture_program(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let quote = |path: &Path| format!("'{}'", path.display().to_string().replace('\'', "'\\''"));
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {log}\n{body}\n",
        log = quote(&dir.join(format!("{name}.log"))),
    );
    std::fs::write(&path, script).expect("the stand-in");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    path.display().to_string()
}

/// The argument lines a stand-in logged.
pub fn program_log(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(format!("{name}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}
