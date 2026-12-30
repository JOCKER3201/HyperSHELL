// hyper-shell, no QML counterpart: what the unit tests of the settings (and of the files that build on them) share: a
// directory of the test under the target directory (cargo gives unit tests no CARGO_TARGET_TMPDIR; docs/SHELL.md,
// "Tests"), the shell's settings files in such a directory with explicit `Locations` (`LuaFixture`; no test sets an
// environment variable), and a private D-Bus with hypertk-dconf's service on a thread with dconf clients on it (only
// for the tests of the GTK bridge, which writes GNOME's dconf keys; every other test runs on Lua files alone).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hypertk::core::EventLoop;
use hypertk::core::testing::ShortTempDir;
use hypertk::dconf::{Bus, Client, ClientOptions, DconfPaths, Profile};
use hypertk::gvariant::ToVariant;
use hypertk::settings::LuaSettings;
use hypertk_luaconf::paths::Locations;
use hypertk_luaconf::watch::Debounce;

/// A directory of a test: `<target>/tmp/hyper-shell/<name>`, made empty at the start and removed on drop.
pub(crate) struct TestDir(PathBuf);

impl TestDir {
    pub(crate) fn new(name: &str) -> TestDir {
        // A relative CARGO_TARGET_DIR is relative to the workspace root, not to the test's working directory.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = option_env!("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir));
        let dir = target
            .join("tmp")
            .join("hyper-shell")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test's directory");
        TestDir(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The shell's settings files in a test's directory: `config/` is `$CFG` (`HYPERDE_CONFIG_DIR`), `state/` is `$STATE`
/// and `defaults/` the packaged defaults (empty unless a test writes there). Nothing outside the directory is read or
/// written; the settings lock is `config/.settings.lock` (no `XDG_RUNTIME_DIR`).
pub(crate) struct LuaFixture {
    dir: TestDir,
}

impl LuaFixture {
    pub(crate) fn new(name: &str) -> LuaFixture {
        let dir = TestDir::new(name);
        std::fs::create_dir_all(dir.path().join("defaults")).expect("the defaults directory");
        LuaFixture { dir }
    }

    /// The test's directory.
    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }

    /// `$CFG`.
    pub(crate) fn config_dir(&self) -> PathBuf {
        self.dir.path().join("config")
    }

    /// `$STATE`.
    pub(crate) fn state_dir(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    /// `$CFG/hyper-shell.lua`.
    pub(crate) fn main_file(&self) -> PathBuf {
        self.config_dir().join("hyper-shell.lua")
    }

    /// `$STATE/hyper-shell-state.lua`.
    pub(crate) fn state_file(&self) -> PathBuf {
        self.state_dir().join("hyper-shell-state.lua")
    }

    /// Writes `text` as `$CFG/<relative>` (directories made as needed).
    pub(crate) fn write(&self, relative: &str, text: &str) {
        let path = self.config_dir().join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
        std::fs::write(&path, text).expect("the file");
    }

    /// The text of `$CFG/<relative>` ('' when missing).
    pub(crate) fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.config_dir().join(relative)).unwrap_or_default()
    }

    /// The text of the state file ('' when missing).
    pub(crate) fn read_state(&self) -> String {
        std::fs::read_to_string(self.state_file()).unwrap_or_default()
    }

    /// The locations of the fixture, plus the variables `extra` sets (`HYPERDE_SAFE_MODE`, ...).
    pub(crate) fn locations_with(&self, extra: &[(&str, &str)]) -> Locations {
        let vars: Vec<(String, std::ffi::OsString)> = [
            ("HYPERDE_CONFIG_DIR", self.config_dir()),
            ("HYPERDE_STATE_DIR", self.state_dir()),
            ("HYPERDE_DEFAULTS_DIR", self.dir.path().join("defaults")),
        ]
        .into_iter()
        .map(|(name, path)| (name.to_owned(), path.into_os_string()))
        .chain(
            extra
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).into())),
        )
        .collect();
        Locations::from_vars(&|name| {
            vars.iter()
                .find(|(var, _)| var == name)
                .map(|(_, value)| value.clone())
        })
        .expect("the fixture's locations")
    }

    /// The locations of the fixture.
    pub(crate) fn locations(&self) -> Locations {
        self.locations_with(&[])
    }

    /// The shell's settings source on the fixture's files (not attached to a loop).
    pub(crate) fn source(&self) -> LuaSettings {
        source_at(self.locations(), None)
    }

    /// The shell's settings source attached to `event_loop`, following changes on disk with a short debounce.
    pub(crate) fn attached_source(&self, event_loop: &EventLoop) -> LuaSettings {
        let source = self.source();
        source.attach(event_loop).expect("the watcher");
        source
    }
}

/// The shell's settings source at `locations` with `main_override`, with a short debounce (not attached).
pub(crate) fn source_at(locations: Locations, main_override: Option<PathBuf>) -> LuaSettings {
    let mut options = super::source_options(locations, main_override);
    options.debounce = Debounce {
        quiet: Duration::from_millis(20),
        max: Duration::from_millis(200),
    };
    LuaSettings::new(options)
}

/// Dispatches `event_loop` until `done()` holds; panics after 10 s naming `what`.
pub(crate) fn run_until(event_loop: &EventLoop, what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}

/// Dispatches `event_loop` for `duration` (to see that nothing happens).
pub(crate) fn settle(event_loop: &EventLoop, duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}

/// `dbus-daemon` in `PATH`.
pub(crate) fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// A private session bus with hypertk-dconf's service, the user database in the test's directory. The service stops
/// and the bus is killed on drop.
pub(crate) struct PrivateDconf {
    pub(crate) paths: DconfPaths,
    pub(crate) address: String,
    stop: Arc<AtomicBool>,
    service: Option<JoinHandle<std::io::Result<()>>>,
    bus: Child,
    _runtime: ShortTempDir,
}

impl PrivateDconf {
    /// `None` (the test prints "skipped") without `dbus-daemon`.
    pub(crate) fn start(dir: &Path) -> Option<PrivateDconf> {
        let dbus_daemon = which("dbus-daemon")?;
        let runtime = ShortTempDir::new("hsdconf").expect("a runtime directory");
        let config = dir.join("session.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
                runtime.path().join("bus").display()
            ),
        )
        .expect("the bus configuration");
        let mut bus = Command::new(dbus_daemon)
            .arg(format!("--config-file={}", config.display()))
            .arg("--nofork")
            .arg("--print-address=1")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("dbus-daemon starts");
        let mut line = String::new();
        BufReader::new(bus.stdout.take().expect("the bus's stdout"))
            .read_line(&mut line)
            .expect("the bus's address");
        let address = line.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        let paths = DconfPaths {
            config_home: dir.join("config"),
            runtime_dir: runtime.path().to_owned(),
            sysconf_dir: dir.join("etc"),
            data_dirs: vec![dir.join("share")],
        };
        std::fs::create_dir_all(&paths.config_home).expect("the config home");
        let stop = Arc::new(AtomicBool::new(false));
        let service = {
            let (paths, address, stop) = (paths.clone(), address.clone(), stop.clone());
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
        let dconf = PrivateDconf {
            paths,
            address,
            stop,
            service: Some(service),
            bus,
            _runtime: runtime,
        };
        dconf.wait_for_service();
        Some(dconf)
    }

    /// A client of the private bus and database.
    pub(crate) fn client(&self) -> Rc<Client> {
        Rc::new(
            Client::new(ClientOptions {
                profile: Some(Profile::default_profile()),
                paths: Some(self.paths.clone()),
                bus: Bus::Address(self.address.clone()),
            })
            .expect("a dconf client"),
        )
    }

    /// Until the service writes the database: a fresh client reads a probe back from the file.
    fn wait_for_service(&self) {
        let ours = self.client();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            ours.write("/org/hyperde/test-probe", Some(true.to_variant()))
                .expect("a probe write");
            let _ = ours.sync();
            let written = self
                .client()
                .read("/org/hyperde/test-probe")
                .and_then(|value| value.as_bool())
                == Some(true);
            if written {
                break;
            }
            assert!(Instant::now() < deadline, "the dconf service did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The probe is not one of the schema's keys; reset it so that nothing else sees it.
        ours.write("/org/hyperde/test-probe", None)
            .expect("a reset");
        let _ = ours.sync();
    }
}

impl Drop for PrivateDconf {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.bus.kill();
        let _ = self.bus.wait();
        if let Some(service) = self.service.take() {
            let _ = service.join();
        }
    }
}
