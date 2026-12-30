// hyper-shell, no QML counterpart: what the pages reach the system through (docs/SETTINGS.md section 9): the buses,
// the compositor connection, the local executor, stand-in-able programs, and files under a root that tests replace.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::EventLoop;
use hypertk::dconf::Client;

/// How long a program run through [`Services::run_program`] may take before it is killed (by its PID).
pub const PROGRAM_TIMEOUT: Duration = Duration::from_secs(10);

/// Which bus a connection goes to.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum BusAddress {
    /// The thread's shared connection (`hypertk_dbus::Bus::system()` / `session()`): the shell's own, in production.
    #[default]
    Default,
    /// A private bus at this D-Bus address (tests: `hypertk_dbus::testing::PrivateBus::address`).
    Address(String),
    /// None: every service on it is unavailable (headless hosts).
    None,
}

/// The programs the pages run, each a name looked up in `PATH` or an absolute path of a stand-in (tests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Programs {
    /// `lpstat` (CUPS).
    pub lpstat: String,
    /// `lpoptions` (CUPS).
    pub lpoptions: String,
    /// `cancel` (CUPS).
    pub cancel: String,
    /// `fc-list` (fontconfig): the font families.
    pub fc_list: String,
    /// The shell's rfkill stand-in (`HYPER_SHELL_RFKILL`); `None`: hypertk-svc-hardware's rfkill on `/dev/rfkill`.
    pub rfkill: Option<String>,
}

impl Default for Programs {
    fn default() -> Self {
        Programs {
            lpstat: "lpstat".to_owned(),
            lpoptions: "lpoptions".to_owned(),
            cancel: "cancel".to_owned(),
            fc_list: "fc-list".to_owned(),
            rfkill: None,
        }
    }
}

/// Where the services are (docs/SETTINGS.md section 9.1).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ServiceConfig {
    /// The system bus (NetworkManager, BlueZ, UPower, power profiles, AccountsService).
    pub system_bus: BusAddress,
    /// The session bus.
    pub session_bus: BusAddress,
    /// PipeWire.
    pub pipewire: hypertk_pipewire::ConnectOptions,
    /// HyperWM's sockets; `None`: no compositor (the helper is idle).
    pub hyperwm: Option<hypertk_svc_hyperwm::SocketPaths>,
    /// The programs.
    pub programs: Programs,
    /// The root under which system files are read (`/etc/os-release` is `<root>/etc/os-release`): `/` in
    /// production; a fixture tree in tests.
    pub root: PathBuf,
    /// `$HOME`.
    pub home: Option<PathBuf>,
    /// `$XDG_CONFIG_HOME`, else `$HOME/.config`.
    pub config_home: Option<PathBuf>,
    /// `$XDG_DATA_HOME`, else `$HOME/.local/share`.
    pub data_home: Option<PathBuf>,
    /// `$XDG_DATA_DIRS`, else `/usr/local/share:/usr/share` (under `root`).
    pub data_dirs: Vec<PathBuf>,
    /// `$XDG_RUNTIME_DIR`.
    pub runtime_dir: Option<PathBuf>,
    /// The temporary directory: `$TMPDIR` when set and absolute, else `<root>/tmp`.
    pub tmp_dir: PathBuf,
    /// `$XDG_PICTURES_DIR`, else `user-dirs.dirs`' entry, else `$HOME/Pictures`.
    pub pictures_dir: Option<PathBuf>,
    /// The user's name (`$USER`, else `$LOGNAME`).
    pub user: Option<String>,
    /// The locale variables of the session (`LANG`, `LANGUAGE`, `LC_*`), as set.
    pub locale: BTreeMap<String, String>,
    /// `$TZ` when set.
    pub tz: Option<String>,
}

impl ServiceConfig {
    /// From the process environment (the shell's).
    pub fn from_env() -> ServiceConfig {
        ServiceConfig::from_lookup(|name| std::env::var_os(name))
    }

    /// From a lookup of environment variables: the buses `Default`, PipeWire's and HyperWM's from their variables,
    /// the CUPS programs from `HYPER_SHELL_CUPS_BIN` (a directory, as the shell's printers use it) and
    /// `HYPER_SHELL_LPSTAT`, the rfkill stand-in from `HYPER_SHELL_RFKILL`, `root` from `HYPER_SETTINGS_ROOT` (tests)
    /// else `/`, the user's directories from the XDG variables.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<OsString>) -> ServiceConfig {
        let set = |name: &str| lookup(name).filter(|value| !value.is_empty());
        let text = |name: &str| set(name).map(|value| value.to_string_lossy().into_owned());
        let absolute = |name: &str| {
            set(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let root = absolute("HYPER_SETTINGS_ROOT").unwrap_or_else(|| PathBuf::from("/"));
        let home = absolute("HOME");
        let config_home =
            absolute("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|home| home.join(".config")));
        let data_home = absolute("XDG_DATA_HOME")
            .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        let mut data_dirs: Vec<PathBuf> = set("XDG_DATA_DIRS")
            .map(|value| {
                std::env::split_paths(&value)
                    .filter(|path| path.is_absolute())
                    .collect()
            })
            .unwrap_or_default();
        if data_dirs.is_empty() {
            data_dirs = vec![root.join("usr/local/share"), root.join("usr/share")];
        }
        let cups_bin = absolute("HYPER_SHELL_CUPS_BIN");
        let in_cups_bin = |name: &str| {
            cups_bin.as_ref().map_or_else(
                || name.to_owned(),
                |dir| dir.join(name).display().to_string(),
            )
        };
        let programs = Programs {
            lpstat: text("HYPER_SHELL_LPSTAT").unwrap_or_else(|| "lpstat".to_owned()),
            lpoptions: in_cups_bin("lpoptions"),
            cancel: in_cups_bin("cancel"),
            fc_list: "fc-list".to_owned(),
            rfkill: text("HYPER_SHELL_RFKILL"),
        };
        let pictures_dir = absolute("XDG_PICTURES_DIR")
            .or_else(|| {
                let home = home.as_ref()?;
                let dirs =
                    std::fs::read_to_string(config_home.as_ref()?.join("user-dirs.dirs")).ok()?;
                user_dirs_entry(&dirs, "XDG_PICTURES_DIR", home)
            })
            .or_else(|| home.as_ref().map(|home| home.join("Pictures")));
        let locale = LOCALE_VARIABLES
            .iter()
            .filter_map(|name| text(name).map(|value| ((*name).to_owned(), value)))
            .collect();
        ServiceConfig {
            system_bus: BusAddress::Default,
            session_bus: BusAddress::Default,
            pipewire: hypertk_pipewire::ConnectOptions::from_lookup(&lookup),
            hyperwm: hypertk_svc_hyperwm::SocketPaths::from_lookup(&lookup),
            programs,
            tmp_dir: absolute("TMPDIR").unwrap_or_else(|| root.join("tmp")),
            root,
            home,
            config_home,
            data_home,
            data_dirs,
            runtime_dir: absolute("XDG_RUNTIME_DIR"),
            pictures_dir,
            user: text("USER").or_else(|| text("LOGNAME")),
            locale,
            tz: text("TZ"),
        }
    }

    /// Nothing at all: no buses, no compositor, no directories (a headless shell context's inert service).
    pub fn none() -> ServiceConfig {
        ServiceConfig {
            system_bus: BusAddress::None,
            session_bus: BusAddress::None,
            ..ServiceConfig::default()
        }
    }

    /// Nothing connects: no buses, no compositor, no PipeWire remote; `root` and the user's directories under `dir`
    /// (`dir/root`, `dir/home`, `dir/home/.config`, …, created on first write by the code that writes).
    pub fn headless(dir: &Path) -> ServiceConfig {
        let home = dir.join("home");
        ServiceConfig {
            system_bus: BusAddress::None,
            session_bus: BusAddress::None,
            pipewire: hypertk_pipewire::ConnectOptions {
                remote: Some(dir.join("no-pipewire").display().to_string()),
                ..hypertk_pipewire::ConnectOptions::default()
            },
            hyperwm: None,
            programs: Programs::default(),
            root: dir.join("root"),
            config_home: Some(home.join(".config")),
            data_home: Some(home.join(".local/share")),
            data_dirs: vec![dir.join("root/usr/share")],
            runtime_dir: Some(dir.join("run")),
            tmp_dir: dir.join("root/tmp"),
            pictures_dir: Some(home.join("Pictures")),
            home: Some(home),
            user: Some("user".to_owned()),
            locale: BTreeMap::new(),
            tz: None,
        }
    }
}

/// The locale variables the Region page shows (POSIX's and glibc's names; musl reads the same).
pub const LOCALE_VARIABLES: [&str; 15] = [
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_NUMERIC",
    "LC_TIME",
    "LC_COLLATE",
    "LC_MONETARY",
    "LC_MESSAGES",
    "LC_PAPER",
    "LC_NAME",
    "LC_ADDRESS",
    "LC_TELEPHONE",
    "LC_MEASUREMENT",
    "LC_IDENTIFICATION",
];

/// An entry of `user-dirs.dirs` (`XDG_PICTURES_DIR="$HOME/Pictures"`): `$HOME` expanded; only absolute results.
pub fn user_dirs_entry(text: &str, name: &str, home: &Path) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let value = line
            .trim()
            .strip_prefix(name)?
            .trim_start()
            .strip_prefix('=')?;
        let value = value.trim().trim_matches('"');
        let path = match value.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(value),
        };
        path.is_absolute().then_some(path)
    })
}

/// The hub (docs/SETTINGS.md section 9.1): made once by the service; shared by the compositor helper and the pages.
pub struct Services {
    config: ServiceConfig,
    event_loop: Option<EventLoop>,
    hyperwm: RefCell<Option<hypertk_svc_hyperwm::Hyperwm>>,
    /// The private buses' connections (made on first use).
    system: RefCell<Option<hypertk_dbus::Bus>>,
    session: RefCell<Option<hypertk_dbus::Bus>>,
}

impl Services {
    /// The hub on a configuration and the shell's loop (`None`: headless: nothing connects, futures are not run).
    pub fn new(config: ServiceConfig, event_loop: Option<EventLoop>) -> Rc<Services> {
        Rc::new(Services {
            config,
            event_loop,
            hyperwm: RefCell::new(None),
            system: RefCell::new(None),
            session: RefCell::new(None),
        })
    }

    /// The configuration.
    pub fn config(&self) -> &ServiceConfig {
        &self.config
    }

    /// The loop (`None` headless).
    pub fn event_loop(&self) -> Option<EventLoop> {
        self.event_loop.clone()
    }

    /// Runs a future on hypertk-core's local executor of the loop (detached); headless: dropped.
    pub fn spawn(&self, future: impl Future<Output = ()> + 'static) {
        if let Some(event_loop) = &self.event_loop {
            event_loop.spawn_local(future).detach();
        }
    }

    /// The system bus per [`ServiceConfig::system_bus`]; `BusAddress::None` is an error.
    pub async fn system_bus(&self) -> Result<hypertk_dbus::Bus, hypertk_dbus::Error> {
        Services::bus(&self.config.system_bus, &self.system, true).await
    }

    /// The session bus per [`ServiceConfig::session_bus`].
    pub async fn session_bus(&self) -> Result<hypertk_dbus::Bus, hypertk_dbus::Error> {
        Services::bus(&self.config.session_bus, &self.session, false).await
    }

    /// A bus per its address; private connections are kept in `cache`.
    async fn bus(
        address: &BusAddress,
        cache: &RefCell<Option<hypertk_dbus::Bus>>,
        system: bool,
    ) -> Result<hypertk_dbus::Bus, hypertk_dbus::Error> {
        match address {
            BusAddress::Default if system => hypertk_dbus::Bus::system().await,
            BusAddress::Default => hypertk_dbus::Bus::session().await,
            BusAddress::Address(address) => {
                let cached = cache.borrow().clone();
                if let Some(bus) = cached {
                    return Ok(bus);
                }
                let bus = hypertk_dbus::Bus::connect_address(address).await?;
                *cache.borrow_mut() = Some(bus.clone());
                Ok(bus)
            }
            BusAddress::None => Err(hypertk_dbus::Error::Gone(
                if system {
                    "no system bus here"
                } else {
                    "no session bus here"
                }
                .to_owned(),
            )),
        }
    }

    /// The compositor connection (made on first call from [`ServiceConfig::hyperwm`], kept for the hub's life);
    /// `None` without a compositor or headless.
    pub fn hyperwm(&self) -> Option<hypertk_svc_hyperwm::Hyperwm> {
        if self.event_loop.is_none() || self.config.hyperwm.is_none() {
            return None;
        }
        if let Some(hyperwm) = self.hyperwm.borrow().as_ref() {
            return Some(hyperwm.clone());
        }
        let (event_loop, paths) = (self.event_loop.as_ref()?, self.config.hyperwm.clone()?);
        match hypertk_svc_hyperwm::Hyperwm::connect_to(event_loop, paths) {
            Ok(hyperwm) => {
                *self.hyperwm.borrow_mut() = Some(hyperwm.clone());
                Some(hyperwm)
            }
            Err(error) => {
                log::warn!("settings: no compositor connection: {error}");
                None
            }
        }
    }

    /// A system file under the root: `path("/etc/os-release")` → `<root>/etc/os-release`.
    pub fn path(&self, absolute: &str) -> PathBuf {
        self.config.root.join(absolute.trim_start_matches('/'))
    }

    /// Runs a program off the main thread (cleared environment: `PATH`, `LANG=C`, `HOME`, and `env`), bounded by
    /// [`PROGRAM_TIMEOUT`]; `done` is called on the main thread with its output.
    pub fn run_program(
        &self,
        program: &str,
        args: &[&str],
        env: &[(&str, &str)],
        done: impl FnOnce(io::Result<Output>) + 'static,
    ) {
        self.run_program_within(program, args, env, PROGRAM_TIMEOUT, done);
    }

    /// [`Services::run_program`] with another bound.
    pub fn run_program_within(
        &self,
        program: &str,
        args: &[&str],
        env: &[(&str, &str)],
        timeout: Duration,
        done: impl FnOnce(io::Result<Output>) + 'static,
    ) {
        let Some(event_loop) = &self.event_loop else {
            done(Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "no event loop to run programs on",
            )));
            return;
        };
        let done = RefCell::new(Some(done));
        let registration: Rc<RefCell<Option<hypertk::core::Registration>>> = Rc::default();
        let channel = {
            let registration = registration.clone();
            event_loop.channel(move |output: io::Result<Output>| {
                if let Some(done) = done.borrow_mut().take() {
                    done(output);
                }
                // One value per run: the channel goes with it.
                registration.borrow_mut().take();
            })
        };
        let (sender, keep) = match channel {
            Ok(pair) => pair,
            Err(error) => {
                log::warn!("settings: cannot run {program}: {error}");
                return;
            }
        };
        *registration.borrow_mut() = Some(keep);
        let mut command = std::process::Command::new(program);
        command
            .args(args)
            .env_clear()
            .env("LANG", "C")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        if let Some(home) = &self.config.home {
            command.env("HOME", home);
        }
        for (name, value) in env {
            command.env(name, value);
        }
        let program = program.to_owned();
        let spawned = std::thread::Builder::new()
            .name("settings-program".to_owned())
            .spawn(move || {
                let _ = sender.send(run_bounded(command, timeout));
            });
        if let Err(error) = spawned {
            log::warn!("settings: cannot run {program}: {error}");
        }
    }
}

/// Runs a command to its end, killing it (by its PID: the child handle) after `timeout`.
fn run_bounded(mut command: std::process::Command, timeout: Duration) -> io::Result<Output> {
    use std::io::Read;
    let mut child = command.spawn()?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("the program did not finish within {} s", timeout.as_secs()),
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    Ok(Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// What a background task starts with (docs/SETTINGS.md section 3.2).
pub struct BackgroundContext {
    /// The hub.
    pub services: Rc<Services>,
    /// The App's dconf client (`None` without dconf): raw reads of keys (unset = the schema's default).
    pub dconf: Option<Rc<Client>>,
}

/// A task that runs in the shell's process for the whole session ([`crate::session::SessionTasks`]), also while no
/// settings window is open (settings-system's
/// housekeeping, docs/SETTINGS.md section 5.13). `start` returns what keeps it running (dropped at shutdown); `None`
/// when it has nothing to do.
#[derive(Clone, Copy, Debug)]
pub struct BackgroundTask {
    /// A stable name (logs, tests).
    pub id: &'static str,
    /// Starts it.
    pub start: fn(&BackgroundContext) -> Option<Box<dyn std::any::Any>>,
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn the_configuration_comes_from_the_environment_as_section_9_1_says() {
        let vars: HashMap<&str, &str> = [
            ("HOME", "/users/u"),
            ("XDG_RUNTIME_DIR", "/run/user/1"),
            ("XDG_DATA_DIRS", "/a/share:relative:/b/share"),
            ("HYPER_SHELL_CUPS_BIN", "/stand-ins"),
            ("HYPER_SHELL_LPSTAT", "/stand-ins/lpstat"),
            ("HYPER_SHELL_RFKILL", "/stand-ins/rfkill"),
            ("TMPDIR", ""),
            ("LANG", "pl_PL.UTF-8"),
            ("LC_TIME", "en_GB.UTF-8"),
            ("USER", "u"),
        ]
        .into_iter()
        .collect();
        let config = ServiceConfig::from_lookup(|name| vars.get(name).map(OsString::from));
        assert_eq!(config.root, PathBuf::from("/"));
        assert_eq!(config.config_home, Some(PathBuf::from("/users/u/.config")));
        assert_eq!(
            config.data_home,
            Some(PathBuf::from("/users/u/.local/share"))
        );
        assert_eq!(
            config.data_dirs,
            [PathBuf::from("/a/share"), PathBuf::from("/b/share")]
        );
        assert_eq!(config.tmp_dir, PathBuf::from("/tmp"));
        assert_eq!(config.programs.lpstat, "/stand-ins/lpstat");
        assert_eq!(config.programs.lpoptions, "/stand-ins/lpoptions");
        assert_eq!(config.programs.cancel, "/stand-ins/cancel");
        assert_eq!(config.programs.rfkill.as_deref(), Some("/stand-ins/rfkill"));
        assert_eq!(
            config.pictures_dir,
            Some(PathBuf::from("/users/u/Pictures"))
        );
        assert_eq!(config.user.as_deref(), Some("u"));
        assert_eq!(
            config.locale.get("LANG").map(String::as_str),
            Some("pl_PL.UTF-8")
        );
        assert_eq!(
            config.locale.get("LC_TIME").map(String::as_str),
            Some("en_GB.UTF-8")
        );
        assert_eq!(config.locale.len(), 2);
        // No compositor without HYPERWM_INSTANCE_SIGNATURE.
        assert_eq!(config.hyperwm, None);
        // Without HOME nor XDG_DATA_DIRS: the defaults under the root.
        let bare = ServiceConfig::from_lookup(|name| {
            (name == "HYPER_SETTINGS_ROOT").then(|| OsString::from("/fixture"))
        });
        assert_eq!(bare.root, PathBuf::from("/fixture"));
        assert_eq!(
            bare.data_dirs,
            [
                PathBuf::from("/fixture/usr/local/share"),
                PathBuf::from("/fixture/usr/share")
            ]
        );
        assert_eq!(bare.tmp_dir, PathBuf::from("/fixture/tmp"));
        assert_eq!(bare.home, None);
    }

    #[test]
    fn user_dirs_entries_expand_home() {
        let text =
            "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_PICTURES_DIR=\"$HOME/Images\"\n";
        assert_eq!(
            user_dirs_entry(text, "XDG_PICTURES_DIR", Path::new("/users/u")),
            Some(PathBuf::from("/users/u/Images"))
        );
        assert_eq!(
            user_dirs_entry(text, "XDG_MUSIC_DIR", Path::new("/users/u")),
            None
        );
    }

    #[test]
    fn programs_run_off_the_main_thread_with_a_cleared_environment_and_a_bound() {
        let dir = crate::testing::tmp_dir("settings-programs");
        let program = crate::testing::fixture_program(
            &dir,
            "stand-in",
            "printf 'LANG=%s EXTRA=%s HOME_SET=%s\\n' \"$LANG\" \"$EXTRA\" \"${HOME:+yes}\"",
        );
        let slow = crate::testing::fixture_program(&dir, "slow", "exec sleep 30");
        let event_loop = EventLoop::new().unwrap();
        let services = Services::new(ServiceConfig::headless(&dir), Some(event_loop.clone()));
        let output: Rc<RefCell<Option<io::Result<Output>>>> = Rc::default();
        {
            let output = output.clone();
            services.run_program(&program, &["-p", "x y"], &[("EXTRA", "1")], move |result| {
                *output.borrow_mut() = Some(result);
            });
        }
        assert!(crate::testing::dispatch_until(
            &event_loop,
            Duration::from_secs(10),
            || output.borrow().is_some()
        ));
        let result = output.borrow_mut().take().unwrap().unwrap();
        assert!(result.status.success());
        assert_eq!(
            String::from_utf8_lossy(&result.stdout),
            "LANG=C EXTRA=1 HOME_SET=yes\n"
        );
        assert_eq!(crate::testing::program_log(&dir, "stand-in"), ["-p x y"]);
        // The bound kills it.
        let started = std::time::Instant::now();
        {
            let output = output.clone();
            services.run_program_within(
                &slow,
                &[],
                &[],
                Duration::from_millis(300),
                move |result| {
                    *output.borrow_mut() = Some(result);
                },
            );
        }
        assert!(crate::testing::dispatch_until(
            &event_loop,
            Duration::from_secs(10),
            || output.borrow().is_some()
        ));
        let error = output.borrow_mut().take().unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
        // Headless (no loop): an error at once.
        let headless = Services::new(ServiceConfig::headless(&dir), None);
        let answered = Rc::new(std::cell::Cell::new(false));
        {
            let answered = answered.clone();
            headless.run_program(&program, &[], &[], move |result| {
                answered.set(result.is_err())
            });
        }
        assert!(answered.get());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn buses_follow_the_configuration() {
        let services = Services::new(ServiceConfig::none(), None);
        let result = futures_lite::future::block_on(services.system_bus());
        assert!(matches!(result, Err(hypertk_dbus::Error::Gone(_))));
        let result = futures_lite::future::block_on(services.session_bus());
        assert!(matches!(result, Err(hypertk_dbus::Error::Gone(_))));
    }

    #[test]
    fn files_are_read_under_the_root() {
        let services = Services::new(ServiceConfig::headless(Path::new("/t")), None);
        assert_eq!(
            services.path("/etc/os-release"),
            PathBuf::from("/t/root/etc/os-release")
        );
        assert!(services.hyperwm().is_none());
    }
}
