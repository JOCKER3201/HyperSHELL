// hyper-shell, no QML counterpart: what the rig tests share. Every shell start is a fresh rig of its own: the shell
// binary is HyperWM with the shell inside, so the test process starts HyperTK's rig (a private bus, a headless labwc)
// with `hyper-shell` nested in labwc in place of plain HyperWM, with the outputs HTK-1 (1280x720, scale 1) and HTK-2
// (1920x1080, scale 1.5). The settings files are the test's own: `HYPERDE_CONFIG_DIR` is `<test dir>/config` (where
// the rig writes HyperWM's `hyperwm.lua` at every start, and where `hyper-shell.lua` lives), `HYPERDE_STATE_DIR` is
// `<test dir>/state` (the shell's state file) and `HYPERDE_DEFAULTS_DIR` is `<test dir>/defaults` (the source tree's
// packaged `hyper-shell.lua` and an empty `hyperwm.lua`), so no rig reads or writes a settings file of the machine. No
// dconf writer runs unless a test asks for one ([`ShellStart::dconf`], for the rigs that check what the shell's GTK
// bridge writes, read back with [`dconf_client`]).
//
// The helpers here talk to the rig of the running shell ([`CURRENT`]): the shell's IPC (`ipc`), the settings
// application's IPC (`settings_ipc`), hyperctl, HyperWM's `hyperwm.lua` (`set_hyperwm_option`, `reset_hyperwm_option`,
// `append_hyperwm_lua`, `MonitorRule`; each waits for HyperWM's reload and checks `hyperctl configerrors`), the shell's
// settings and state keys (`shell_setting`, `set_shell_setting`, `reset_shell_setting`, by the key's Lua path or its
// former dconf id), dispatchers (`dispatch`), screenshots, the monitors and the shell's elements (`layers`, read from
// the shell's `debug layers` listing, since the embedded shell's windows are scene elements, not layer surfaces). The
// safety defaults every shell under test gets (a stand-in rfkill, never the machine's /dev/rfkill, empty LED and
// backlight trees, CUPS stand-ins, unless a test gives its own) and HyperTK's helper programs (`hypertk_program`) are
// here too.
//
// Owner: shell-core. The other builders' rig tests use these functions; their signatures are part of the contract
// (docs/SHELL.md, "Tests").

#![allow(dead_code)]

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use hyper_shell_logic::catalogue;
use hypertk::dconf::{Bus, Client, ClientOptions, DconfPaths, Profile};
use hypertk::gvariant::{Variant, VariantType};
use hypertk::settings::{LuaSettings, LuaSettingsOptions, Provenance, coerce_variant};
use hypertk_dbus::testing::PrivateBus;
use hypertk_luaconf::data::DataApi;
use hypertk_luaconf::paths::Locations;
use hypertk_luaconf::value::{KeyPath, Value as LuaValue};
use hypertk_xtask::rig::{Rig, RigOptions};
pub use hypertk_xtask::rig::{RigOutput, lua_string};
use serde_json::Value;

/// The ignore reason every rig test carries.
pub const RIG: &str = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set";

/// The source tree's data directory (`HYPER_SHELL_DATA_DIR` for the shell under test).
pub fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// The environments of the running shell's rig: the client environment ([`Rig::client_env`]) every helper runs its
/// programs with, and the parent environment ([`Rig::parent_env`]) a second nested compositor needs. Set by a shell
/// start, cleared when that shell is dropped; the rig tests run one at a time (`--test-threads=1`).
struct Current {
    /// Which start this is (so that dropping an older shell does not clear a newer one's).
    id: usize,
    client_env: Vec<(OsString, OsString)>,
    parent_env: Vec<(OsString, OsString)>,
    /// The shell's system bus ([`system_bus_address`]).
    system_bus: String,
    /// The test's directory (its settings directories are [`config_dir`] and [`settings_state_dir`] of it).
    dir: PathBuf,
}

/// The test's private system bus while anything holds it ([`system_bus`]): the running shell, and a test's fake system
/// services (polkit, logind, NetworkManager, BlueZ), which own their names before a shell starts and keep the bus
/// across every shell the test starts after them.
static SYSTEM_BUS: Mutex<Weak<PrivateBus>> = Mutex::new(Weak::new());

/// The running shell's rig ([`Current`]).
static CURRENT: Mutex<Option<Current>> = Mutex::new(None);

/// The shell under test: the compositor nested in a rig of its own, stopped (and the rig torn down) on drop.
pub struct RunningShell {
    /// The rig the shell runs in as its compositor ([`Rig::compositor_pid`], [`Rig::signal_compositor`],
    /// [`Rig::wait_compositor`], [`Rig::compositor_log`], [`Rig::hyperwm_log`], [`Rig::client_env`]).
    pub rig: Rig,
    /// The test's directory (the rig's state under `rig/`, the safety defaults under `safety/`, the test's files).
    pub dir: PathBuf,
    /// The compositor's stdout and stderr (the shell's and HyperTK's log, HyperWM's stderr).
    pub log: PathBuf,
    /// The start's id in [`CURRENT`].
    id: usize,
    /// The shell's system bus ([`system_bus`]), held until the rig has stopped (declared after `rig`, so it drops after
    /// it); the bus itself goes when nothing else of the test holds it either.
    _system_bus: Arc<PrivateBus>,
}

impl RunningShell {
    /// What the compositor logged so far: its stdout and stderr (the shell's and HyperTK's log lines), then HyperWM's
    /// own log file.
    pub fn log_text(&self) -> String {
        let mut text = std::fs::read_to_string(&self.log).unwrap_or_default();
        if let Some(hyperwm) = self.rig.hyperwm_log() {
            text.push_str(&std::fs::read_to_string(hyperwm).unwrap_or_default());
        }
        text
    }

    /// The compositor's process id (for `/proc` readings).
    pub fn pid(&self) -> u32 {
        self.rig
            .compositor_pid()
            .expect("the rig runs the shell as its compositor")
    }

    /// The rig's client environment (what [`passed_env`] gives while this shell runs).
    pub fn client_env(&self) -> Vec<(OsString, OsString)> {
        self.rig.client_env()
    }
}

impl Drop for RunningShell {
    fn drop(&mut self) {
        let mut current = CURRENT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if current
            .as_ref()
            .is_some_and(|current| current.id == self.id)
        {
            *current = None;
        }
        // The rig itself stops when the field drops.
    }
}

/// A fresh directory of a test under `CARGO_TARGET_TMPDIR`.
pub fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// The client environment of the running shell's rig (`XDG_RUNTIME_DIR`, `WAYLAND_DISPLAY`,
/// `HYPERWM_INSTANCE_SIGNATURE`, `DBUS_SESSION_BUS_ADDRESS`, the rig's `HOME` and XDG directories, `PATH` with
/// hyperctl's directory first, and the variables the rig passes through); panics when no shell runs.
pub fn passed_env() -> Vec<(OsString, OsString)> {
    CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(|current| current.client_env.clone())
        .expect("no shell runs: start one first (common::start_shell)")
}

/// A variable of the running shell's rig ([`passed_env`]).
pub fn rig_var(name: &str) -> Option<OsString> {
    passed_env()
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

/// A variable of the running shell's rig as text; panics when the rig does not set it.
pub fn rig_text(name: &str) -> String {
    rig_var(name)
        .unwrap_or_else(|| panic!("the rig sets no {name}"))
        .to_string_lossy()
        .into_owned()
}

/// The rig's private bus (`DBUS_SESSION_BUS_ADDRESS`: the shell's session bus and the dconf writer's); exists only
/// while a shell runs. The shell's system bus is [`system_bus_address`].
pub fn rig_bus() -> String {
    rig_text("DBUS_SESSION_BUS_ADDRESS")
}

/// A private `dbus-daemon` for the shell's system bus; panics when none can be started.
fn new_system_bus() -> PrivateBus {
    PrivateBus::start("hssys").expect("dbus-daemon in PATH for the shell's private system bus")
}

/// The test's private system bus (`DBUS_SYSTEM_BUS_ADDRESS` of every shell it starts): the one the running shell or a
/// fake of the test holds, else a new one. It lives while anything holds it, so a fake system service holds it (a field
/// of the fake) from before the first start until the fake is dropped, and every shell started meanwhile finds the
/// fake there, as it finds the real services.
pub fn system_bus() -> Arc<PrivateBus> {
    let mut slot = SYSTEM_BUS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(bus) = slot.upgrade() {
        return bus;
    }
    let bus = Arc::new(new_system_bus());
    *slot = Arc::downgrade(&bus);
    bus
}

/// The address of the shell's system bus ([`system_bus`]) while a shell runs or a fake holds the bus; panics otherwise
/// (an address nothing holds would name a bus that is gone).
pub fn system_bus_address() -> String {
    if let Some(current) = CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
    {
        return current.system_bus.clone();
    }
    SYSTEM_BUS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .upgrade()
        .map(|bus| bus.address().to_owned())
        .expect("no system bus: hold common::system_bus() (as the fakes do) or start a shell first")
}

/// Whether a shell runs (its rig is [`CURRENT`]).
pub fn shell_runs() -> bool {
    CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some()
}

/// The rig's runtime directory (`XDG_RUNTIME_DIR`).
pub fn rig_runtime_dir() -> PathBuf {
    PathBuf::from(rig_text("XDG_RUNTIME_DIR"))
}

/// The dconf paths of a bridge rig ([`ShellStart::dconf`]): the rig's `XDG_CONFIG_HOME` (whose `dconf/user` is the
/// database the rig's dconf writer keeps) and runtime directory.
fn dconf_paths(dir: &Path) -> DconfPaths {
    DconfPaths {
        config_home: PathBuf::from(rig_text("XDG_CONFIG_HOME")),
        runtime_dir: rig_runtime_dir(),
        sysconf_dir: dir.join("etc"),
        data_dirs: vec![dir.join("share")],
    }
}

/// A dconf client of the running shell's rig database on the rig's bus, for the GTK bridge's rigs only: the shell must
/// have been started with [`ShellStart::dconf`] (the rig's dconf writer); `dir` is the test's directory. Every other
/// setting lives in the test's Lua files ([`shell_setting`], [`set_hyperwm_option`]).
pub fn dconf_client(dir: &Path) -> Client {
    Client::new(ClientOptions {
        profile: Some(Profile::default_profile()),
        paths: Some(dconf_paths(dir)),
        bus: Bus::Address(rig_bus()),
    })
    .expect("a dconf client")
}

/// The test's settings directory (`HYPERDE_CONFIG_DIR` of the shell under test): `<dir>/config`.
pub fn config_dir(dir: &Path) -> PathBuf {
    dir.join("config")
}

/// The test's settings state directory (`HYPERDE_STATE_DIR`: the shell's state file): `<dir>/state`.
pub fn settings_state_dir(dir: &Path) -> PathBuf {
    dir.join("state")
}

/// The test's packaged defaults directory (`HYPERDE_DEFAULTS_DIR`): `<dir>/defaults`, made by [`prepare_defaults`].
pub fn defaults_dir(dir: &Path) -> PathBuf {
    dir.join("defaults")
}

/// Makes [`defaults_dir`] of the test's directory afresh: the source tree's packaged defaults (`data/defaults`, the
/// shell's `hyper-shell.lua`), never those installed on the machine, and a comments-only `hyperwm.lua` (HyperWM reports
/// missing defaults as an error, and its built-in values apply below the rig's `hyperwm.lua` as they did before).
pub fn prepare_defaults(dir: &Path) -> PathBuf {
    let defaults = defaults_dir(dir);
    let _ = std::fs::remove_dir_all(&defaults);
    copy_tree(&data_dir().join("defaults"), &defaults);
    std::fs::write(
        defaults.join("hyperwm.lua"),
        "-- The rig's packaged defaults for HyperWM: none, so the built-in values apply.\n",
    )
    .expect("the defaults' hyperwm.lua");
    defaults
}

/// Copies the files of `from` into `to` (made when missing), sub-directories included.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a directory");
    for entry in
        std::fs::read_dir(from).unwrap_or_else(|error| panic!("{}: {error}", from.display()))
    {
        let entry = entry.expect("a directory entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a file type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("a copy");
        }
    }
}

/// The outputs every shell starts on unless a test names its own: HTK-1 1280x720 at scale 1 and HTK-2 1920x1080 at
/// scale 1.5, left to right.
pub fn default_outputs() -> Vec<RigOutput> {
    vec![
        RigOutput {
            width: 1280,
            height: 720,
            scale: 1.0,
        },
        RigOutput {
            width: 1920,
            height: 1080,
            scale: 1.5,
        },
    ]
}

/// How [`start_shell_with`] starts a shell.
pub struct ShellStart {
    /// The test's directory (default: a fresh [`test_dir`] named `shell`).
    pub dir: Option<PathBuf>,
    /// The shell's extra variables (`HYPER_SHELL_MODULES`, `HYPER_SHELL_DEBUG`, a stand-in, ...), given last.
    pub env: Vec<(String, String)>,
    /// Lua appended to the rig's `hyperwm.lua` before the compositor starts (HyperWM's API:
    /// `hyperwm.config{ misc = { allow_session_lock_restore = true } }`).
    pub hyperwm: String,
    /// Settings files written into the test's [`config_dir`] before the start: the path below it and the text
    /// (`("hyper-shell.lua", "hypershell.config{ dark_mode = false }\n")`). Files already there stay.
    pub files: Vec<(String, String)>,
    /// Start the rig's dconf writer (`hypertk-dconf-service`) on its bus, for the GTK bridge's rigs.
    pub dconf: bool,
    /// The rig's outputs (default: [`default_outputs`]).
    pub outputs: Vec<RigOutput>,
    /// How long to wait for the shell's IPC (default: 30 s).
    pub timeout: Duration,
}

impl Default for ShellStart {
    fn default() -> ShellStart {
        ShellStart {
            dir: None,
            env: Vec::new(),
            hyperwm: String::new(),
            files: Vec::new(),
            dconf: false,
            outputs: default_outputs(),
            timeout: Duration::from_secs(30),
        }
    }
}

/// Starts the shell ([`start_shell_in`]) in a fresh test directory.
pub fn start_shell(extra_env: &[(&str, &str)], timeout: Duration) -> RunningShell {
    start_shell_in(&test_dir("shell"), extra_env, timeout)
}

/// Starts the shell in a rig of its own with the test's directory `dir` (the rig's state in `dir/rig`, the settings
/// files in `dir/config`, `dir/state` and `dir/defaults`), the compositor environment of [`compositor_env`] and the
/// extra variables given, on the default outputs; waits until `hyper-shell ipc shell version` answers "0.0.1" (bounded
/// by `timeout`). Settings files of an earlier start in the same directory stay (HyperWM's `hyperwm.lua` is written
/// anew).
pub fn start_shell_in(dir: &Path, extra_env: &[(&str, &str)], timeout: Duration) -> RunningShell {
    start_shell_with(ShellStart {
        dir: Some(dir.to_owned()),
        env: extra_env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        timeout,
        ..ShellStart::default()
    })
}

/// Starts the shell as [`start_shell_in`] does, with HyperWM's Lua, settings files and outputs of the test's choice
/// ([`ShellStart`]).
pub fn start_shell_with(start: ShellStart) -> RunningShell {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let dir = start.dir.clone().unwrap_or_else(|| test_dir("shell"));
    std::fs::create_dir_all(&dir).expect("the test's directory");
    for (relative, text) in &start.files {
        let path = config_dir(&dir).join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
        std::fs::write(&path, text).expect("a settings file");
    }
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut options = RigOptions::new(&workspace);
    options.outputs = start.outputs.clone();
    options.hyperwm = true;
    options.dbus = true;
    options.dconf = start.dconf;
    options.instance = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "shell".to_owned());
    options.state_dir = Some(dir.join("rig"));
    options.config_dir = Some(config_dir(&dir));
    options.settings_state_dir = Some(settings_state_dir(&dir));
    options.defaults_dir = Some(prepare_defaults(&dir));
    options.compositor = Some(PathBuf::from(env!("CARGO_BIN_EXE_hyper-shell")));
    options.hyperwm_lua = start.hyperwm.clone();
    // The shell's system bus is a private bus of the test (the one a fake system service already holds, or a new
    // one): its system-bus services (UPower, logind, polkit, NetworkManager, BlueZ) look there, never at the machine's.
    let system_bus = system_bus();
    let system_address = system_bus.address().to_owned();
    let extra: Vec<(&str, &str)> = start
        .env
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    options.compositor_env = compositor_env(&dir, &extra, Some(OsStr::new(&system_address)));
    let rig = Rig::start(&options).unwrap_or_else(|error| {
        panic!("the rig with hyper-shell as its compositor did not start: {error}")
    });
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    *CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Current {
        id,
        client_env: rig.client_env(),
        parent_env: rig.parent_env(),
        system_bus: system_address,
        dir: dir.clone(),
    });
    let log = rig.compositor_log();
    let mut shell = RunningShell {
        rig,
        dir,
        log,
        id,
        _system_bus: system_bus,
    };
    let deadline = Instant::now() + start.timeout;
    loop {
        if ipc(&["shell", "version"]) == (0, "0.0.1\n".to_owned()) {
            return shell;
        }
        if let Ok(Some(status)) = shell.rig.wait_compositor(Duration::ZERO) {
            panic!(
                "hyper-shell exited ({status}) before it answered:\n{}",
                shell.log_text()
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "hyper-shell did not answer within {:?}:\n{}",
                start.timeout,
                shell.log_text()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The variables of the caller passed on to the shell: Vulkan and Mesa selection, the GL vendor switches, the library
/// path, backtraces, the data directories and HyperTK's own switches (not the rig's program overrides).
fn caller_env() -> Vec<(OsString, OsString)> {
    const NAMES: &[&str] = &["LD_LIBRARY_PATH", "RUST_BACKTRACE", "XDG_DATA_DIRS"];
    std::env::vars_os()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            NAMES.contains(&name.as_ref())
                || name.starts_with("VK_")
                || name.starts_with("MESA_")
                || name.starts_with("__GLX_")
                || name.starts_with("__EGL_")
                || (name.starts_with("HYPERTK_") && !name.starts_with("HYPERTK_RIG_"))
        })
        .collect()
}

/// The compositor environment of a shell under test in the test directory `dir` (the rig adds its own base
/// environment and protection variables): `HYPER_SHELL_DATA_DIR` = [`data_dir`], the safety defaults
/// ([`safety_defaults`]) for every one of [`SAFETY_VARIABLES`] that `extra_env` does not give,
/// `HYPER_SHELL_SETTINGS_PROGRAM` = [`settings_program_path`], `DBUS_SYSTEM_BUS_ADDRESS` = `system_bus` (the test's
/// private system bus, [`system_bus_address`]), `HYPERTK_LOG=info`, the caller's Vulkan, Mesa and HyperTK variables,
/// then `extra_env`.
pub fn compositor_env(
    dir: &Path,
    extra_env: &[(&str, &str)],
    system_bus: Option<&OsStr>,
) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = caller_env();
    for (name, value) in safety_defaults(dir) {
        if !extra_env.iter().any(|(given, _)| *given == name) {
            env.push((name.into(), value.into()));
        }
    }
    if let Some(bus) = system_bus {
        env.push(("DBUS_SYSTEM_BUS_ADDRESS".into(), bus.to_owned()));
    }
    env.push(("HYPER_SHELL_DATA_DIR".into(), data_dir().into()));
    env.push((
        "HYPER_SHELL_SETTINGS_PROGRAM".into(),
        settings_program_path().into(),
    ));
    env.push(("HYPERTK_LOG".into(), "info".into()));
    for (name, value) in extra_env {
        env.retain(|(given, _)| given != name);
        env.push(((*name).into(), (*value).into()));
    }
    env
}

/// Where the settings application lies: `hyper-settings` next to the shell under test
/// (`env!("CARGO_BIN_EXE_hyper-shell")`; the rig command builds `-p hyper-settings` into the same target directory).
pub fn settings_program_path() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_hyper-shell"))
        .parent()
        .expect("the shell's directory")
        .join("hyper-settings")
}

/// [`settings_program_path`]; panics when it was not built.
pub fn settings_program() -> PathBuf {
    let path = settings_program_path();
    assert!(
        path.is_file(),
        "{} is missing: build -p hyper-settings first (cargo build --offline -p hyper-settings)",
        path.display()
    );
    path
}

/// `hyper-settings ipc settings ARGS...` against the settings application of the running shell's rig: (exit code,
/// stdout).
pub fn settings_ipc(args: &[&str]) -> (i32, String) {
    let output = Command::new(settings_program())
        .args(["ipc", "settings"])
        .args(args)
        .env_clear()
        .envs(
            passed_env()
                .into_iter()
                .filter(|(name, _)| name == "XDG_RUNTIME_DIR" || name == "PATH"),
        )
        .stdin(Stdio::null())
        .output()
        .expect("hyper-settings ipc runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// [`settings_ipc`] once the settings application answers: retried every 100 ms for up to 20 s while it exits non-zero
/// (the shell's `settings open` answers '' once the request is sent, and the application starts after that); the last
/// answer then.
pub fn settings_app_ipc(args: &[&str]) -> (i32, String) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let answer = settings_ipc(args);
        if answer.0 == 0 || Instant::now() >= deadline {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// rfkill's JSON listing of the default stand-in (Bluetooth and Wi-Fi, blocked or not).
pub fn rfkill_listing(blocked: bool) -> String {
    let word = if blocked { "blocked" } else { "unblocked" };
    format!(
        r#"{{"rfkilldevices": [{{"id": 0, "type": "bluetooth", "device": "hci0", "soft": "{word}", "hard": "unblocked"}}, {{"id": 1, "type": "wlan", "device": "phy0", "soft": "{word}", "hard": "unblocked"}}]}}"#
    )
}

/// A shell-quoted path for the stand-ins' scripts.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// The variables of the safety defaults: the shell's radios, torch, backlight and printers act on stand-ins, never on
/// the machine (`HYPER_SHELL_RFKILL`: a stand-in rfkill whose `-J` prints a Bluetooth and a Wi-Fi radio and whose
/// `block all` / `unblock all` change that listing; `HYPER_SHELL_LEDS_DIR` and `HYPER_SHELL_BACKLIGHT_DIR`: empty
/// trees; `HYPER_SHELL_CUPS_BIN` and `HYPER_SHELL_LPSTAT`: CUPS's user programs as stand-ins that know no printer, so
/// neither the shell's printers nor the settings' Printers page reach the machine's CUPS).
pub const SAFETY_VARIABLES: [&str; 5] = [
    "HYPER_SHELL_RFKILL",
    "HYPER_SHELL_LEDS_DIR",
    "HYPER_SHELL_BACKLIGHT_DIR",
    "HYPER_SHELL_CUPS_BIN",
    "HYPER_SHELL_LPSTAT",
];

/// Writes the safety defaults under `<dir>/safety` and returns their variables ([`SAFETY_VARIABLES`]).
pub fn safety_defaults(dir: &Path) -> Vec<(&'static str, String)> {
    use std::os::unix::fs::PermissionsExt;
    let safety = dir.join("safety");
    let leds = safety.join("leds");
    let backlight = safety.join("backlight");
    for tree in [&leds, &backlight] {
        std::fs::create_dir_all(tree).expect("an empty fixture tree");
    }
    std::fs::write(safety.join("rfkill.json"), rfkill_listing(false)).expect("the listing");
    std::fs::write(safety.join("rfkill-blocked.json"), rfkill_listing(true)).expect("a listing");
    std::fs::write(safety.join("rfkill-unblocked.json"), rfkill_listing(false)).expect("a listing");
    let rfkill = safety.join("rfkill");
    let script = format!(
        r#"#!/bin/sh
DIR={dir}
printf '%s\n' "$*" >> "$DIR/rfkill.log"
case "$1" in
  -J) cat "$DIR/rfkill.json" ;;
  block) cp "$DIR/rfkill-blocked.json" "$DIR/rfkill.json" ;;
  unblock) cp "$DIR/rfkill-unblocked.json" "$DIR/rfkill.json" ;;
esac
exit 0
"#,
        dir = quoted(&safety)
    );
    std::fs::write(&rfkill, script).expect("the stand-in rfkill");
    std::fs::set_permissions(&rfkill, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    // CUPS's user programs that know no printer (`lpstat` prints nothing, the others do nothing).
    let cups = safety.join("cups");
    std::fs::create_dir_all(&cups).expect("the CUPS stand-ins' directory");
    for name in ["lpstat", "lpoptions", "cancel", "lp", "lpr"] {
        let program = cups.join(name);
        std::fs::write(&program, "#!/bin/sh\nexit 0\n").expect("a CUPS stand-in");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("its mode");
    }
    let text = |path: &Path| path.display().to_string();
    vec![
        (SAFETY_VARIABLES[0], text(&rfkill)),
        (SAFETY_VARIABLES[1], text(&leds)),
        (SAFETY_VARIABLES[2], text(&backlight)),
        (SAFETY_VARIABLES[3], text(&cups)),
        (SAFETY_VARIABLES[4], text(&cups.join("lpstat"))),
    ]
}

/// The test directory of the running shell; panics when no shell runs.
fn current_dir() -> PathBuf {
    CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(|current| current.dir.clone())
        .expect("no shell runs: start one first (common::start_shell)")
}

/// HyperWM's main settings file in the running shell's rig: `hyperwm.lua` in the test's [`config_dir`], which the rig
/// writes at every start (its options and monitor rules, then [`ShellStart::hyperwm`]).
pub fn hyperwm_config_path() -> PathBuf {
    config_dir(&current_dir()).join("hyperwm.lua")
}

/// The text of [`hyperwm_config_path`] ('' when missing).
pub fn hyperwm_config_text() -> String {
    std::fs::read_to_string(hyperwm_config_path()).unwrap_or_default()
}

/// Writes `text` to `path` through a temporary file next to it and a rename (HyperWM's and the shell's watchers follow
/// only their own file names, so the temporary file is never read).
pub fn write_atomic(path: &Path, text: &str) {
    let name = path.file_name().expect("a file name").to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.test-tmp"));
    std::fs::write(&temporary, text).expect("the temporary settings file");
    std::fs::rename(&temporary, path).expect("the settings file");
}

/// The lines of `hyperctl configerrors` that name `path` (`<path>:<line>: <message>`, the path as HyperWM planned it,
/// or its real path) at one of `lines` (1-based; every line when `None`).
fn errors_at(path: &Path, lines: Option<std::ops::RangeInclusive<usize>>) -> Vec<String> {
    let mut prefixes = vec![format!("{}:", path.display())];
    if let Ok(real) = path.canonicalize()
        && real != path
    {
        prefixes.push(format!("{}:", real.display()));
    }
    hyperctl(&["configerrors"])
        .lines()
        .filter(|line| {
            prefixes.iter().any(|prefix| {
                let Some(rest) = line.trim_start().strip_prefix(prefix.as_str()) else {
                    return false;
                };
                match &lines {
                    None => true,
                    Some(range) => rest
                        .split_once(':')
                        .and_then(|(number, _)| number.parse::<usize>().ok())
                        .is_some_and(|number| range.contains(&number)),
                }
            })
        })
        .map(str::to_owned)
        .collect()
}

/// Replaces the running shell's `hyperwm.lua` with `text` and waits until HyperWM has reloaded it (its watcher posts
/// `configreloaded` on the event socket; nothing to wait for when the text is unchanged), then returns the lines of
/// `hyperctl configerrors` that name the file at one of `lines` (every line of it when `None`): HyperWM refuses a bad
/// value or list entry only there, after the reload.
pub fn rewrite_hyperwm_lua(
    text: &str,
    lines: Option<std::ops::RangeInclusive<usize>>,
) -> Vec<String> {
    let path = hyperwm_config_path();
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
        let events = hyperwm_events();
        write_atomic(&path, text);
        wait_for_reload(events, &path.display().to_string());
    }
    errors_at(&path, lines)
}

/// [`append_hyperwm_lua`] of code that HyperWM may refuse: appended and waited for in the same way, then the lines of
/// `hyperctl configerrors` that name one of the appended lines are returned instead of checked.
pub fn hyperwm_lua_refusals(lua: &str) -> Vec<String> {
    let mut text = hyperwm_config_text();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let first = text.lines().count() + 1;
    text.push_str(lua);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let last = text.lines().count();
    rewrite_hyperwm_lua(&text, Some(first..=last))
}

/// Appends `lua` (whole statements in HyperWM's API: `hyperwm.config{...}`, `hyperwm.bind{...}`,
/// `hyperwm.add("workspace_rules", {...})`) to the running shell's `hyperwm.lua`, waits until HyperWM has reloaded it
/// and checks that `hyperctl configerrors` names none of the appended lines. A later write of an option in the file
/// wins; a list entry is added after the file's others (a monitor rule for an output updates the fields it names).
pub fn append_hyperwm_lua(lua: &str) {
    let refused = hyperwm_lua_refusals(lua);
    assert!(
        refused.is_empty(),
        "HyperWM refused {lua}:\n{}",
        refused.join("\n")
    );
}

/// The statement [`set_hyperwm_option`] appends: `hyperwm.config{ ["<key>"] = <value> }` (`key` dotted or in the
/// classic form, `general.gaps_out` or `general:gaps_out`; `lua_value` Lua code, such as `true`, `4`, `"text"` or
/// `{ 8, 8, 8, 8 }`).
pub fn hyperwm_option_lua(key: &str, lua_value: &str) -> String {
    format!("hyperwm.config{{ [{}] = {lua_value} }}", lua_string(key))
}

/// Sets HyperWM's option `key` to `lua_value` in the running shell's `hyperwm.lua` ([`hyperwm_option_lua`] appended),
/// waits for the reload and checks that HyperWM did not refuse it.
pub fn set_hyperwm_option(key: &str, lua_value: &str) {
    append_hyperwm_lua(&hyperwm_option_lua(key, lua_value));
}

/// [`set_hyperwm_option`] of a value HyperWM may refuse: the lines of `hyperctl configerrors` that name the written
/// line (`<file>:<line>: error setting '<key>': ...`) are returned instead of checked.
pub fn set_hyperwm_option_refusals(key: &str, lua_value: &str) -> Vec<String> {
    hyperwm_lua_refusals(&hyperwm_option_lua(key, lua_value))
}

/// The leaves of one option's path for hypertk-luaedit: every proper prefix of `key` is a section, everything else a
/// value.
struct OptionLeaves(Vec<String>);

impl hypertk_luaedit::LeafOracle for OptionLeaves {
    fn is_leaf(&self, path: &[String]) -> bool {
        !(path.len() < self.0.len() && self.0.starts_with(path))
    }
}

/// Takes back HyperWM's option `key` (dotted, `general.resize_on_border`) from the running shell's `hyperwm.lua`, as
/// a reset in the settings application does: the literal field that wins (`hyperctl configsources` names its line)
/// is removed with hypertk-luaedit, as often as the file sets the option, so that the next layer or the built-in value
/// applies (whoever wrote it: this test, the settings application or the rig). Each removal is waited for, and
/// `hyperctl configerrors` must name the file nowhere afterwards.
pub fn reset_hyperwm_option(key: &str) {
    use hypertk_luaedit::{Document, KeyRules, Lookup, SettingQuery};
    let path: Vec<String> = key.split(['.', ':']).map(str::to_owned).collect();
    let rules = KeyRules {
        separators: vec![':'],
        dotted_string_keys: true,
    };
    let leaves = OptionLeaves(path.clone());
    for _ in 0..32 {
        if hyperwm_stored_option(key).is_none() {
            return;
        }
        let source = hyperwm_option_source(key).expect("the option's source");
        let line = source["origin"]["line"]
            .as_u64()
            .unwrap_or_else(|| panic!("{key} has no line in hyperwm.lua: {source}"));
        let document = Document::parse(hyperwm_config_text()).expect("hyperwm.lua parses");
        let query = SettingQuery {
            line: u32::try_from(line).expect("a line number"),
            callee: "hyperwm.config",
            path: &path,
            rules: &rules,
            leaves: &leaves,
        };
        let site = match document.find_setting(&query) {
            Lookup::Literal(site) => site,
            other => panic!("{key} at hyperwm.lua:{line} is no literal to remove: {other:?}"),
        };
        let edit = document.remove_field(&site).expect("the field's removal");
        let text = document.apply(&[edit]).expect("the edit");
        let refused = rewrite_hyperwm_lua(&text, None);
        assert!(
            refused.is_empty(),
            "HyperWM refused hyperwm.lua after the reset of {key}:\n{}",
            refused.join("\n")
        );
    }
    panic!("hyperwm.lua still sets {key} after 32 removals");
}

/// An option's key in one spelling: segments joined with dots (`input.touchpad["tap-to-click"]`, as
/// `hyperctl configsources` prints a segment that is no identifier, is `input.touchpad.tap-to-click`).
fn plain_key(key: &str) -> String {
    key.replace("[\"", ".").replace("\"]", "").replace(':', ".")
}

/// Where HyperWM's option `key` (dotted, as hyperwm.lua names it: `general.gaps_in`) comes from in the committed
/// generation: its entry of `hyperctl -j configsources` (`value` as written, `effective`, `origin` with `file`, `line`
/// and `layer`, `chain`), `None` while no file sets it (the built-in value applies).
pub fn hyperwm_option_source(key: &str) -> Option<Value> {
    let key = plain_key(key);
    hyperctl_json(&["-j", "configsources"])["options"]
        .as_array()?
        .iter()
        .find(|option| {
            option["key"]
                .as_str()
                .is_some_and(|name| plain_key(name) == key)
        })
        .cloned()
}

/// The entries of HyperWM's list `list` (its Lua name: `monitors`, `binds`, `window_rules`) in the committed generation,
/// as `hyperctl -j configsources` reports them (`identity`, `fields`, `origin`, `merged_from`), in their order; the
/// run-time layer's changes (`hyperctl keyword`) are not among them.
pub fn hyperwm_list_entries(list: &str) -> Vec<Value> {
    hyperctl_json(&["-j", "configsources"])["lists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["list"] == list)
        .cloned()
        .collect()
}

/// The value of HyperWM's option `key` as the running shell's `hyperwm.lua` writes it (the JSON form of the Lua
/// value), `None` while the effective value comes from elsewhere (the built-in value, another file, the runtime).
pub fn hyperwm_stored_option(key: &str) -> Option<Value> {
    let source = hyperwm_option_source(key)?;
    let file = source["origin"]["file"].as_str()?;
    let path = hyperwm_config_path();
    let ours = Path::new(file) == path
        || path
            .canonicalize()
            .is_ok_and(|real| Path::new(file) == real);
    ours.then(|| source["value"].clone())
}

/// The running compositor's event socket (`$XDG_RUNTIME_DIR/hyperwm/$HYPERWM_INSTANCE_SIGNATURE/.socket2.sock` of the
/// rig), connected before a change so that its `configreloaded` is not missed.
fn hyperwm_events() -> std::os::unix::net::UnixStream {
    let path = rig_runtime_dir()
        .join("hyperwm")
        .join(rig_text("HYPERWM_INSTANCE_SIGNATURE"))
        .join(".socket2.sock");
    let stream = std::os::unix::net::UnixStream::connect(&path)
        .unwrap_or_else(|error| panic!("HyperWM's event socket {}: {error}", path.display()));
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .expect("a read timeout");
    stream
}

/// Waits (10 s at most) until `events` carries `configreloaded` (after the change of `what`).
fn wait_for_reload(mut events: std::os::unix::net::UnixStream, what: &str) {
    use std::io::Read;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut text = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        if text
            .split(|byte| *byte == b'\n')
            .any(|line: &[u8]| line.starts_with(b"configreloaded>>"))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "HyperWM did not reload its configuration within 10 s after the change of {what}"
        );
        match events.read(&mut buffer) {
            Ok(0) => panic!("HyperWM closed its event socket"),
            Ok(read) => text.extend_from_slice(&buffer[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(error) => panic!("HyperWM's event socket: {error}"),
        }
    }
}

/// A monitor rule for the length of a test: an entry appended to the running shell's `hyperwm.lua`
/// (`hyperwm.add("monitors", { output = <OUTPUT>, FIELDS })`; a later entry for an output updates the fields it names
/// of that output's rule), and the file as it was before written back when dropped while that shell still runs (a
/// failure then is reported on stderr instead of panicking in a drop).
pub struct MonitorRule {
    before: String,
}

impl MonitorRule {
    /// Appends `{ output = <OUTPUT>, FIELDS }` (`fields`: the entry's other fields in Lua, such as
    /// `mode = "1280x720@60", cm = "hdr", bitdepth = 10`) and waits until HyperWM has reloaded it.
    pub fn set(output: &str, fields: &str) -> MonitorRule {
        let before = hyperwm_config_text();
        append_hyperwm_lua(&format!(
            "hyperwm.add(\"monitors\", {{ output = {}, {fields} }})",
            lua_string(output)
        ));
        MonitorRule { before }
    }
}

impl Drop for MonitorRule {
    fn drop(&mut self) {
        // Once the shell (and with it its rig) is gone there is nothing to put back: the next shell's rig writes its
        // hyperwm.lua anew.
        if CURRENT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_none()
        {
            return;
        }
        let before = self.before.clone();
        let restored = std::panic::catch_unwind(move || rewrite_hyperwm_lua(&before, None));
        if !matches!(restored, Ok(ref refused) if refused.is_empty()) {
            eprintln!("putting HyperWM's monitor rules back failed");
        }
    }
}

/// The fields of a monitor rule that keep a monitor where and as it is (`mode = "WxH@60", position = "XxY", scale =
/// "S"`), from its `hyperctl monitors -j` entry.
pub fn monitor_place(monitor: &Value) -> String {
    let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
    format!(
        "mode = \"{}x{}@60\", position = \"{}x{}\", scale = \"{}\"",
        number("width"),
        number("height"),
        number("x"),
        number("y"),
        number("scale")
    )
}

/// The variables that locate the settings files of the test's directory: `HYPERDE_CONFIG_DIR`, `HYPERDE_STATE_DIR`,
/// `HYPERDE_DEFAULTS_DIR` and, while a shell runs, the rig's `XDG_RUNTIME_DIR` (where the shell takes the settings
/// lock).
fn settings_vars(dir: &Path) -> Vec<(&'static str, OsString)> {
    let mut vars = vec![
        ("HYPERDE_CONFIG_DIR", config_dir(dir).into_os_string()),
        (
            "HYPERDE_STATE_DIR",
            settings_state_dir(dir).into_os_string(),
        ),
        ("HYPERDE_DEFAULTS_DIR", defaults_dir(dir).into_os_string()),
    ];
    if shell_runs() {
        vars.push(("XDG_RUNTIME_DIR", rig_runtime_dir().into_os_string()));
    }
    vars
}

/// The shell's settings over the test's files, evaluated now: `hyper-shell.lua` (its modules, the test's packaged
/// defaults) and the state file, as the shell and the settings application read them. Writes through it
/// ([`LuaSettings::set`]) go where the settings application's go: a setting into the file that sets it (else into
/// `hyper-shell.lua`), a state key into the state file; the shell under test follows them through its watcher.
pub fn shell_settings(dir: &Path) -> LuaSettings {
    let vars = settings_vars(dir);
    let locations = Locations::from_vars(&|name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    })
    .expect("the test's settings locations");
    LuaSettings::new(LuaSettingsOptions::new(
        DataApi {
            program: catalogue::PROGRAM,
            catalogue: catalogue::catalogue(),
            lists: catalogue::list_specs(),
        },
        locations,
    ))
}

/// A key of the shell's settings: its Lua path and the GVariant type of the dconf key it replaced. `id` is the Lua path
/// (`dark_mode`, `idle.dim_ac`) or the former dconf id (`/org/hyperde/shell/dark-mode`,
/// `/org/gnome/desktop/interface/gtk-theme`); panics for a key the catalogue does not have.
pub fn shell_key(id: &str) -> (KeyPath, VariantType) {
    let path = if id.starts_with('/') {
        catalogue::resolve_legacy_id(id)
            .unwrap_or_else(|| panic!("{id} is no key of the shell's settings"))
            .path
    } else {
        KeyPath::parse_dotted(id)
    };
    let desc = catalogue::catalogue()
        .get(&path)
        .cloned()
        .unwrap_or_else(|| panic!("{id} is no key of the shell's settings"));
    let ty = catalogue::dconf_location(&path)
        .and_then(|location| VariantType::new(location.gvariant_type).ok())
        .or_else(|| {
            desc.default
                .to_variant(&desc.ty)
                .ok()
                .map(|v| v.variant_type())
        })
        .unwrap_or_else(|| panic!("{id} has no GVariant type"));
    (path, ty)
}

/// The value of the shell's key `id` ([`shell_key`]) in the test's files, in the GVariant type of its former dconf
/// key. A setting (a key of hyper-shell.lua) always has one: its effective value, the built-in default included (a
/// writer that sets a setting back to the value below it removes the field instead of pinning it, so "no file sets it"
/// does not tell a reset from a write). A state key has one while the state file holds it, and is `None` otherwise (as
/// `dconf read` answered for a key that was not set): the state file stores every value written and loses a key only
/// on a reset.
pub fn shell_setting(dir: &Path, id: &str) -> Option<Variant> {
    let (path, ty) = shell_key(id);
    let source = shell_settings(dir);
    if catalogue::is_state_key(&path) && source.provenance(&path) == Provenance::Builtin {
        return None;
    }
    let variant = source
        .get_variant(&path)
        .unwrap_or_else(|error| panic!("{id}: {error}"));
    Some(coerce_variant(&variant, &ty).unwrap_or(variant))
}

/// The effective value of the shell's key `id` in the test's files, its built-in default included.
pub fn shell_setting_or_default(dir: &Path, id: &str) -> Variant {
    let (path, ty) = shell_key(id);
    let variant = shell_settings(dir)
        .get_variant(&path)
        .unwrap_or_else(|error| panic!("{id}: {error}"));
    coerce_variant(&variant, &ty).unwrap_or(variant)
}

/// The effective value of the shell's key `id` as a Lua value (its built-in default included).
pub fn shell_value(dir: &Path, id: &str) -> LuaValue {
    let (path, _) = shell_key(id);
    shell_settings(dir)
        .get(&path)
        .unwrap_or_else(|error| panic!("{id}: {error}"))
}

/// Writes the shell's key `id` in the test's files, as the settings application does ([`shell_settings`]); `value` is
/// converted with the key's type (any integer type that fits, a dictionary for a struct). Panics when the files refuse
/// it.
pub fn set_shell_setting(dir: &Path, id: &str, value: Variant) {
    let (path, _) = shell_key(id);
    shell_settings(dir)
        .set_variant(&path, &value)
        .unwrap_or_else(|error| panic!("writing {id}: {error}"));
}

/// Writes several of the shell's keys ([`set_shell_setting`]) through one evaluation of the test's files, in order.
pub fn set_shell_settings(dir: &Path, keys: &[(&str, Variant)]) {
    let source = shell_settings(dir);
    for (id, value) in keys {
        let (path, _) = shell_key(id);
        source
            .set_variant(&path, value)
            .unwrap_or_else(|error| panic!("writing {id}: {error}"));
    }
}

/// Writes the shell's key `id` as a Lua value ([`set_shell_setting`]).
pub fn set_shell_value(dir: &Path, id: &str, value: LuaValue) {
    let (path, _) = shell_key(id);
    shell_settings(dir)
        .set(&path, value)
        .unwrap_or_else(|error| panic!("writing {id}: {error}"));
}

/// Resets the shell's key `id` in the test's files: the user's literal goes (a state key leaves the state file), so the
/// next layer or the built-in default applies.
pub fn reset_shell_setting(dir: &Path, id: &str) {
    let (path, _) = shell_key(id);
    shell_settings(dir)
        .reset(&path)
        .unwrap_or_else(|error| panic!("resetting {id}: {error}"));
}

/// `hyperctl dispatch NAME ARGUMENT` in the rig: a dispatcher in HyperWM's classic syntax (`focuswindow
/// address:0x...`, `fullscreen fullscreen set,class:^name$`, `movewindow mon:HTK-2,address:0x...`), which answers
/// "ok"; panics with HyperWM's answer otherwise.
pub fn dispatch(name: &str, argument: &str) {
    let answer = hyperctl(&["dispatch", name, argument]);
    assert_eq!(answer.trim(), "ok", "dispatch {name} {argument}: {answer}");
}

/// A program HyperTK builds (`hypertk-pointer`, `hypertk-keyboard`, `hypertk-toplevel`): `$<variable>`, else the
/// first that exists of: this test's own target directory (`debug`, `release`), HyperTK's target directory of the same
/// name when this one is a named directory under the workspace's `target/` (`../hypertk/target/<name>`), and HyperTK's
/// default target directory, all beside this workspace.
pub fn hypertk_program(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let candidates = hypertk_program_candidates(name);
    candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "{name} missing in {candidates:?}: build it in HyperTK (cargo build --offline -p hypertk-demo --bins) \
                 or set {variable}"
            )
        })
}

/// Where [`hypertk_program`] looks, in order.
pub fn hypertk_program_candidates(name: &str) -> Vec<PathBuf> {
    // `CARGO_TARGET_TMPDIR` is `<target directory>/tmp`.
    let own = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let hypertk_target = workspace.join("../hypertk/target");
    let mut dirs = vec![own.clone()];
    if let (Some(slug), Some(parent)) = (own.file_name(), own.parent())
        && parent.file_name().is_some_and(|name| name == "target")
    {
        dirs.push(hypertk_target.join(slug));
    }
    dirs.push(hypertk_target);
    dirs.iter()
        .flat_map(|dir| [dir.join("debug").join(name), dir.join("release").join(name)])
        .collect()
}

/// `hyperctl ARGS` in the running shell's rig (`$HYPERTK_RIG_HYPERCTL`, else `hyperctl` in the rig's `PATH`, which
/// leads with hyperctl's directory): its stdout.
pub fn hyperctl(args: &[&str]) -> String {
    let output = Command::new(program("hyperctl", "HYPERTK_RIG_HYPERCTL"))
        .args(args)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("hyperctl runs");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `hyperctl ARGS` in the running shell's rig, parsed as JSON.
pub fn hyperctl_json(args: &[&str]) -> Value {
    let text = hyperctl(args);
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("hyperctl {args:?} gave no JSON ({error}): {text}"))
}

/// The command that runs a second `hyper-shell` nested in the running shell's labwc (the rig's parent environment,
/// [`Rig::parent_env`]: labwc's display and the protection variables, so that it never reaches a DRM device, a VT or
/// logind, and the running shell's settings directories, so that it reads the same private files), with the
/// compositor environment of [`compositor_env`] (the safety defaults in `dir`, the test's private system bus) and
/// `extra_env`. Stdin and stdout are closed; the caller sets stderr and stops the process by its id.
pub fn spawn_command(dir: &Path, extra_env: &[(&str, &str)]) -> Command {
    let parent_env = CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(|current| current.parent_env.clone())
        .expect("no shell runs: a second compositor nests in a running shell's rig");
    // The test's private system bus, as every shell start gets ([`system_bus_address`]).
    let system_bus = OsString::from(system_bus_address());
    let mut command = Command::new(env!("CARGO_BIN_EXE_hyper-shell"));
    command
        .env_clear()
        .envs(compositor_env(dir, extra_env, Some(&system_bus)))
        // The protection variables last, as the rig applies them.
        .envs(parent_env)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

/// `hyper-shell ipc ARGS...` against the shell under test (the shell binary answers `ipc` without starting the
/// compositor): (exit code, stdout).
pub fn ipc(args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_hyper-shell"))
        .arg("ipc")
        .args(args)
        .env_clear()
        .envs(
            passed_env()
                .into_iter()
                .filter(|(name, _)| name == "XDG_RUNTIME_DIR" || name == "PATH"),
        )
        .stdin(Stdio::null())
        .output()
        .expect("hyper-shell ipc runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// A program of the rig: `$<variable>`, else in the running shell's rig's `PATH` (else the caller's).
fn program(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let rig_path = CURRENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|current| {
            current
                .client_env
                .iter()
                .find(|(key, _)| key == "PATH")
                .map(|(_, value)| value.clone())
        });
    let path = rig_path
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// A screenshot of an output (grim of the rig, as `cargo xtask rig screenshot --output NAME` takes it) under
/// `CARGO_TARGET_TMPDIR`, read as straight RGBA8 with its size.
pub fn screenshot(output: &str) -> (u32, u32, Vec<u8>) {
    let file = test_dir("screenshot").join(format!("{output}.png"));
    let result = Command::new(program("grim", "HYPERTK_RIG_GRIM"))
        .arg("-o")
        .arg(output)
        .arg(&file)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("grim runs");
    assert!(
        result.status.success(),
        "grim failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(&file).expect("the screenshot"),
    ));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buffer = vec![0; reader.output_buffer_size().expect("a buffer size")];
    let info = reader.next_frame(&mut buffer).expect("the frame");
    let bytes = &buffer[..info.buffer_size()];
    let rgba = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => bytes.to_vec(),
        (png::ColorType::Rgb, png::BitDepth::Eight) => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),
        other => panic!("an unexpected screenshot format {other:?}"),
    };
    (info.width, info.height, rgba)
}

/// A quick screenshot of `output` into `file`, kept undecoded (`grim -t ppm`, no compression), for sampling a picture
/// while it moves; [`read_ppm`] reads it afterwards.
pub fn quick_screenshot(output: &str, file: &Path) {
    let result = Command::new(program("grim", "HYPERTK_RIG_GRIM"))
        .args(["-t", "ppm", "-o", output])
        .arg(file)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("grim runs");
    assert!(
        result.status.success(),
        "grim failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

/// A binary PPM (`P6`, maxval 255) as [`quick_screenshot`] writes it: width, height and RGBA bytes, as [`screenshot`]
/// gives them.
pub fn read_ppm(file: &Path) -> (u32, u32, Vec<u8>) {
    let bytes = std::fs::read(file).expect("the screenshot");
    // The header: "P6", width, height, maxval, separated by whitespace (with comments from '#' to the line's end),
    // then one whitespace byte before the pixels.
    let mut fields = Vec::new();
    let mut at = 0;
    while fields.len() < 4 {
        while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b'#') {
            if bytes[at] == b'#' {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
            } else {
                at += 1;
            }
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        assert!(at > start, "a truncated PPM header in {}", file.display());
        fields.push(String::from_utf8_lossy(&bytes[start..at]).into_owned());
    }
    at += 1;
    assert_eq!(fields[0], "P6", "a binary PPM");
    let number = |field: &str| field.parse::<u32>().expect("a PPM header number");
    let (width, height) = (number(&fields[1]), number(&fields[2]));
    assert_eq!(number(&fields[3]), 255, "8 bits per channel");
    let pixels = &bytes[at.min(bytes.len())..];
    assert_eq!(
        pixels.len(),
        width as usize * height as usize * 3,
        "the PPM's pixels"
    );
    let rgba = pixels
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
        .collect();
    (width, height, rgba)
}

/// One element of the shell (a window's scene element) as the shell's `debug layers` listing gives it, in the shape
/// of `hyperctl layers -j`.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerInfo {
    pub output: String,
    /// The scene layer as a layer-shell level: 0 Desktop, 2 Panel, 3 Raised (over fullscreen windows) and Overlay.
    pub level: u32,
    /// The window's name (`hyper-shell:frame`, `hyper-shell:wallpaper`, ...).
    pub namespace: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Whether the element is shown (a hidden window is listed at its last placement with `visible` false).
    pub visible: bool,
}

/// The shell's shown elements: [`all_layers`] without the hidden ones (what `hyperctl layers` listed of a shell made
/// of layer surfaces, which a hidden window left).
pub fn layers() -> Vec<LayerInfo> {
    all_layers()
        .into_iter()
        .filter(|layer| layer.visible)
        .collect()
}

/// Every element of the shell, hidden ones included: `hyper-shell ipc debug layers` (JSON in the shape of `hyperctl
/// layers -j`: outputs, each with `levels` of elements with `namespace`, `x`, `y`, `w`, `h` and `visible`). `hyperctl
/// layers` cannot see the embedded shell's windows (they are scene elements, not layer surfaces), so the shell lists
/// them itself. Panics when the shell has no such listing, never returns an empty list for it.
pub fn all_layers() -> Vec<LayerInfo> {
    let (code, text) = ipc(&["debug", "layers"]);
    assert_eq!(
        code, 0,
        "the shell has no debug layers listing (`hyper-shell ipc debug layers` answered {code}: {text})"
    );
    let json: Value = serde_json::from_str(&text).unwrap_or_else(|error| {
        panic!("the shell's debug layers listing is no JSON ({error}): {text}")
    });
    let outputs = json
        .as_object()
        .unwrap_or_else(|| panic!("the shell's debug layers listing is no object: {text}"));
    let int =
        |value: &Value, name: &str| value.get(name).and_then(Value::as_i64).unwrap_or(0) as i32;
    let mut layers = Vec::new();
    for (output, monitor) in outputs {
        let Some(levels) = monitor.get("levels").and_then(Value::as_object) else {
            continue;
        };
        for (level, surfaces) in levels {
            let level: u32 = level.parse().unwrap_or(0);
            for surface in surfaces.as_array().into_iter().flatten() {
                layers.push(LayerInfo {
                    output: output.clone(),
                    level,
                    namespace: surface
                        .get("namespace")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    x: int(surface, "x"),
                    y: int(surface, "y"),
                    w: int(surface, "w"),
                    h: int(surface, "h"),
                    visible: surface
                        .get("visible")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                });
            }
        }
    }
    layers
}

/// The monitors as `hyperctl monitors -j` lists them.
pub fn monitors() -> Vec<Value> {
    hyperctl_json(&["monitors", "-j"])
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The reserved area of a monitor (`hyperctl monitors -j`, `reserved`: left, top, right, bottom).
pub fn reserved(output: &str) -> [i32; 4] {
    let monitor = monitors()
        .into_iter()
        .find(|monitor| monitor.get("name").and_then(Value::as_str) == Some(output))
        .unwrap_or_else(|| panic!("no monitor {output}"));
    let mut reserved = [0; 4];
    if let Some(values) = monitor.get("reserved").and_then(Value::as_array) {
        for (slot, value) in reserved.iter_mut().zip(values) {
            *slot = value.as_i64().unwrap_or(0) as i32;
        }
    }
    reserved
}

/// A command that runs in the running shell's rig: environment cleared but for the rig's client environment
/// ([`passed_env`]), so that a helper program (`hypertk-pointer`, `hypertk-keyboard`, `hypertk-toplevel`, a client)
/// reaches the shell's compositor and bus, never the caller's session.
pub fn rig_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.env_clear().envs(passed_env());
    command
}

/// The running shell's Wayland socket as an absolute path (`$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY` of the rig), for a
/// client made in the test process (`AppOptions::wayland_display`), whose own environment is not the rig's.
pub fn rig_wayland_display() -> String {
    rig_runtime_dir()
        .join(rig_text("WAYLAND_DISPLAY"))
        .display()
        .to_string()
}
