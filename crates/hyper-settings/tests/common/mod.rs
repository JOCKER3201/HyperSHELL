// hyper-shell, no QML counterpart: what the integration and rig tests of hyper-settings share (docs/SETTINGS.md
// section 12.3): both schemas compiled into a test directory, the application started in the rig with a private dconf
// writer, its IPC and layout report, input through the rig's helpers, values read back with gsettings.
//
// Owner: settings-core. Each test binary uses part of it.

#![allow(dead_code, reason = "each test binary uses part of the helpers")]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hypertk::dconf::{Bus, Client, ClientOptions, DconfPaths, Profile, Variant};
use hypertk::gvariant::ToVariant;
use serde_json::Value;

/// How long the window may take to show (Vulkan, the compositor's round trips).
pub const SHOWS: Duration = Duration::from_secs(60);
/// How long a change may take to reach dconf and the layout report.
pub const SETTLES: Duration = Duration::from_secs(10);

/// The shell's schema XML in this repository.
pub fn shell_schema_xml() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/org.hyperde.shell.gschema.xml")
}

/// The compositor's schema XML in the sibling HyperWM repository.
pub fn compositor_schema_xml() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../hyperwm/crates/config/data/org.hyperde.hyperwm.gschema.xml")
}

/// The shell's data directory (fonts).
pub fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// A fresh directory of a test under `CARGO_TARGET_TMPDIR` (`settings-<name>-<pid>`).
pub fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "settings-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// A schema directory under `dir` (`dir/schemas`): both XMLs copied there and compiled with hypertk-dconf
/// (`parse_schema_xml` of each, `compile`) into `gschemas.compiled`; returns the directory.
pub fn schema_dir(dir: &Path) -> PathBuf {
    let schemas = dir.join("schemas");
    std::fs::create_dir_all(&schemas).expect("the schema directory");
    let mut files = Vec::new();
    for source in [shell_schema_xml(), compositor_schema_xml()] {
        let name = source
            .file_name()
            .expect("a file name")
            .to_string_lossy()
            .into_owned();
        let text = std::fs::read_to_string(&source)
            .unwrap_or_else(|error| panic!("{}: {error}", source.display()));
        std::fs::write(schemas.join(&name), &text).expect("the copied XML");
        files.push(
            hypertk::dconf::schema::parse_schema_xml(&text, &name)
                .unwrap_or_else(|error| panic!("{error}")),
        );
    }
    let compiled =
        hypertk::dconf::schema::compile(&files).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(schemas.join("gschemas.compiled"), compiled).expect("gschemas.compiled");
    schemas
}

/// The variables of the test's environment (the rig's) the application needs.
fn passed_env() -> Vec<(OsString, OsString)> {
    const NAMES: &[&str] = &[
        "PATH",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_DATA_DIRS",
        "LD_LIBRARY_PATH",
        "RUST_BACKTRACE",
    ];
    std::env::vars_os()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            NAMES.contains(&name.as_ref())
                || name.starts_with("VK_")
                || name.starts_with("MESA_")
                || (name.starts_with("HYPERTK_") && !name.starts_with("HYPERTK_RIG_"))
        })
        .collect()
}

/// The rig's variable `name` (the rig sets it for the tests it runs).
fn rig(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("the rig's {name}"))
}

/// The dconf paths of a test directory (its `config/`, the rig's runtime directory).
fn dconf_paths(dir: &Path) -> DconfPaths {
    DconfPaths {
        config_home: dir.join("config"),
        runtime_dir: PathBuf::from(rig("XDG_RUNTIME_DIR")),
        sysconf_dir: dir.join("etc"),
        data_dirs: vec![dir.join("share")],
    }
}

/// A dconf client of the test's database on the rig's bus.
pub fn dconf_client(dir: &Path) -> Client {
    Client::new(ClientOptions {
        profile: Some(Profile::default_profile()),
        paths: Some(dconf_paths(dir)),
        bus: Bus::Address(rig("DBUS_SESSION_BUS_ADDRESS")),
    })
    .expect("a dconf client")
}

/// hypertk-dconf's service on a thread, on the rig's bus, writing the test's database; returns once it answers.
fn start_writer(dir: &Path) -> (Arc<AtomicBool>, JoinHandle<std::io::Result<()>>) {
    let paths = dconf_paths(dir);
    std::fs::create_dir_all(&paths.config_home).expect("the config home");
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let (paths, address, stop) = (paths.clone(), rig("DBUS_SESSION_BUS_ADDRESS"), stop.clone());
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
    // Until the service writes: a fresh client reads a probe back from the database.
    let client = dconf_client(dir);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        client
            .write("/org/hyperde/test-probe", Some(true.to_variant()))
            .expect("a probe write");
        let _ = client.sync();
        if dconf_client(dir)
            .read("/org/hyperde/test-probe")
            .and_then(|value| value.as_bool())
            == Some(true)
        {
            break;
        }
        assert!(
            !writer.is_finished() && Instant::now() < deadline,
            "the dconf writer did not start"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    client
        .write("/org/hyperde/test-probe", None)
        .expect("a reset");
    let _ = client.sync();
    (stop, writer)
}

/// The environment of the application under test (and of its IPC client).
fn app_env(
    dir: &Path,
    schemas: &Path,
    extra_env: &[(String, String)],
) -> Vec<(OsString, OsString)> {
    let mut env = passed_env();
    let mut set = |name: &str, value: OsString| {
        env.retain(|(existing, _)| existing != name);
        env.push((OsString::from(name), value));
    };
    set("HOME", dir.join("home").into_os_string());
    set("XDG_CONFIG_HOME", dir.join("config").into_os_string());
    set("GSETTINGS_SCHEMA_DIR", schemas.as_os_str().to_owned());
    set("HYPER_SHELL_DATA_DIR", data_dir().into_os_string());
    set("HYPER_SETTINGS_DEV", OsString::from("1"));
    set("HYPERTK_LOG", OsString::from("info"));
    for (name, value) in extra_env {
        set(name, OsString::from(value));
    }
    env
}

/// The JSON of `hyprctl <what> -j` in the rig.
fn hyprctl_json(args: &[&str]) -> Value {
    let program = std::env::var_os("HYPERTK_RIG_HYPRCTL")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("hyprctl"));
    let output = Command::new(program)
        .args(args)
        .arg("-j")
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl runs");
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

/// The text `hyprctl ARGS` prints in the rig (without `-j`).
pub fn hyprctl(args: &[&str]) -> String {
    let program = std::env::var_os("HYPERTK_RIG_HYPRCTL")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("hyprctl"));
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl runs");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The rig's monitors (`hyprctl monitors -j`).
pub fn monitors() -> Vec<Value> {
    hyprctl_json(&["monitors"])
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The rig's clients of class `hyper-settings`.
pub fn settings_clients() -> Vec<Value> {
    hyprctl_json(&["clients"])
        .as_array()
        .map(|clients| {
            clients
                .iter()
                .filter(|client| client["class"] == "hyper-settings")
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// A program HyperTK builds (`hypertk-pointer`, `hypertk-keyboard`): `$<variable>`, else this test's target
/// directory, HyperTK's target directory of the same name, HyperTK's default target directory.
pub fn hypertk_program(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let own = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let hypertk_target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../hypertk/target");
    let mut dirs = vec![own.clone()];
    if let (Some(slug), Some(parent)) = (own.file_name(), own.parent())
        && parent.file_name().is_some_and(|name| name == "target")
    {
        dirs.push(hypertk_target.join(slug));
    }
    dirs.push(hypertk_target);
    let candidates: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|dir| [dir.join("debug").join(name), dir.join("release").join(name)])
        .collect();
    candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .cloned()
        .unwrap_or_else(|| {
            panic!("{name} missing in {candidates:?}: build it in HyperTK (cargo build --offline -p hypertk-demo --bins) or set {variable}")
        })
}

/// The application under test in the rig: its private `HOME`, `XDG_CONFIG_HOME` (the dconf database) and schema
/// directory under its test directory, a dconf writer (hypertk-dconf's service) on a thread on the rig's bus; killed
/// (by its pid) and reaped on drop, the writer stopped.
pub struct RunningSettings {
    /// The test directory.
    pub dir: PathBuf,
    /// The schema directory (`GSETTINGS_SCHEMA_DIR`).
    pub schemas: PathBuf,
    child: Child,
    log: PathBuf,
    env: Vec<(OsString, OsString)>,
    stop: Arc<AtomicBool>,
    writer: Option<JoinHandle<std::io::Result<()>>>,
}

impl RunningSettings {
    /// Starts `hyper-settings ARGS` with the rig's variables (`WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR`,
    /// `HYPRLAND_INSTANCE_SIGNATURE`, `DBUS_SESSION_BUS_ADDRESS`, `PATH`, `XDG_DATA_DIRS`, `LD_LIBRARY_PATH`,
    /// `VK_*`, `MESA_*`, `HYPERTK_*` but `HYPERTK_RIG_*`), `HOME` and `XDG_CONFIG_HOME` in the test directory,
    /// `GSETTINGS_SCHEMA_DIR`, `HYPER_SHELL_DATA_DIR` = [`data_dir`], `HYPER_SETTINGS_DEV=1`, and `extra_env`; waits
    /// (up to [`SHOWS`]) until `ipc settings current` answers and the window is in `hyprctl clients` (class
    /// `hyper-settings`).
    pub fn start(name: &str, args: &[&str], extra_env: &[(&str, &str)]) -> RunningSettings {
        let dir = test_dir(name);
        let schemas = schema_dir(&dir);
        std::fs::create_dir_all(dir.join("home")).expect("the home directory");
        let (stop, writer) = start_writer(&dir);
        let extra: Vec<(String, String)> = extra_env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let env = app_env(&dir, &schemas, &extra);
        let log = dir.join("hyper-settings.log");
        let child = Command::new(env!("CARGO_BIN_EXE_hyper-settings"))
            .args(args)
            .env_clear()
            .envs(env.iter().cloned())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(
                std::fs::File::create(&log).expect("the log file"),
            ))
            .spawn()
            .expect("hyper-settings starts");
        let mut settings = RunningSettings {
            dir,
            schemas,
            child,
            log,
            env,
            stop,
            writer: Some(writer),
        };
        let deadline = Instant::now() + SHOWS;
        loop {
            if settings.ipc("current", &[]).0 == 0 && !settings_clients().is_empty() {
                return settings;
            }
            if let Ok(Some(status)) = settings.child.try_wait() {
                panic!(
                    "hyper-settings exited ({status}) before it answered:\n{}",
                    settings.log()
                );
            }
            if Instant::now() >= deadline {
                panic!(
                    "hyper-settings did not show within {SHOWS:?}:\n{}",
                    settings.log()
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Its pid.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The environment it runs in.
    pub fn env(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    /// Runs `hyper-settings ARGS` in the same environment (a second start): (exit status, stdout).
    pub fn run(&self, args: &[&str]) -> (i32, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_hyper-settings"))
            .args(args)
            .env_clear()
            .envs(self.env.iter().cloned())
            .stdin(Stdio::null())
            .output()
            .expect("hyper-settings runs");
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    /// `hyper-settings ipc settings FUNCTION ARGS` in the same environment: (exit status, stdout).
    pub fn ipc(&self, function: &str, args: &[&str]) -> (i32, String) {
        let mut words = vec!["ipc", "settings", function];
        words.extend_from_slice(args);
        self.run(&words)
    }

    /// The layout report (`ipc settings layout`), parsed.
    pub fn layout(&self) -> serde_json::Value {
        let (status, text) = self.ipc("layout", &[]);
        assert_eq!(status, 0, "ipc settings layout:\n{}", self.log());
        serde_json::from_str(text.trim())
            .unwrap_or_else(|error| panic!("the report: {error}: {text}"))
    }

    /// Polls the layout report until `ready` holds (up to [`SETTLES`]); panics with the last report otherwise.
    pub fn wait_layout(&self, ready: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let deadline = Instant::now() + SETTLES;
        loop {
            let report = self.layout();
            if ready(&report) {
                return report;
            }
            if Instant::now() >= deadline {
                panic!("the layout did not settle:\n{report:#}\n{}", self.log());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The window's position and size in the compositor's layout (`hyprctl clients`: `at`, `size`).
    pub fn window_rect(&self) -> (f64, f64, f64, f64) {
        let clients = settings_clients();
        let client = clients
            .iter()
            .find(|client| client["pid"].as_u64() == Some(u64::from(self.pid())))
            .or_else(|| clients.first())
            .expect("the window is a client");
        let number = |value: &Value| value.as_f64().unwrap_or(0.0);
        (
            number(&client["at"][0]),
            number(&client["at"][1]),
            number(&client["size"][0]),
            number(&client["size"][1]),
        )
    }

    /// Clicks at a window-local point (the report's coordinates) with `hypertk-pointer` (focus first).
    pub fn click(&self, x: f64, y: f64) {
        let clients = settings_clients();
        let client = clients
            .iter()
            .find(|client| client["pid"].as_u64() == Some(u64::from(self.pid())))
            .or_else(|| clients.first())
            .cloned()
            .expect("the window is a client");
        let monitors = hyprctl_json(&["monitors"]);
        let monitor = monitors
            .as_array()
            .and_then(|monitors| {
                monitors
                    .iter()
                    .find(|monitor| monitor["id"] == client["monitor"])
                    .cloned()
            })
            .expect("the window's monitor");
        let number = |value: &Value| value.as_f64().unwrap_or(0.0);
        let scale = number(&monitor["scale"]).max(0.01);
        let (width, height) = (
            number(&monitor["width"]) / scale,
            number(&monitor["height"]) / scale,
        );
        let at_x = number(&client["at"][0]) - number(&monitor["x"]) + x;
        let at_y = number(&client["at"][1]) - number(&monitor["y"]) + y;
        let status = Command::new(hypertk_program("hypertk-pointer", "HYPERTK_POINTER"))
            .args([
                "--output",
                monitor["name"].as_str().unwrap_or_default(),
                "--extent",
            ])
            .args([width.round().to_string(), height.round().to_string()])
            .args([
                "wait",
                "300",
                "move",
                &at_x.round().to_string(),
                &at_y.round().to_string(),
            ])
            .args(["wait", "300", "click", "wait", "400"])
            .env_clear()
            .envs(passed_env())
            .stdin(Stdio::null())
            .status()
            .expect("hypertk-pointer runs");
        assert!(status.success(), "hypertk-pointer: {status}");
    }

    /// Clicks the centre of a rectangle object of the report (`{"x","y","width","height"}`).
    pub fn click_rect(&self, rect: &serde_json::Value) {
        let number = |name: &str| {
            rect[name]
                .as_f64()
                .unwrap_or_else(|| panic!("{name} in {rect}"))
        };
        self.click(
            number("x") + number("width") / 2.0,
            number("y") + number("height") / 2.0,
        );
    }

    /// Types with `hypertk-keyboard` (`type TEXT`, `key CHORD`, `wait MS` steps) into the focused window.
    pub fn keys(&self, steps: &[&str]) {
        let status = Command::new(hypertk_program("hypertk-keyboard", "HYPERTK_KEYBOARD"))
            .args(["wait", "300"])
            .args(steps)
            .args(["wait", "300"])
            .env_clear()
            .envs(passed_env())
            .stdin(Stdio::null())
            .status()
            .expect("hypertk-keyboard runs");
        assert!(status.success(), "hypertk-keyboard: {status}");
    }

    /// `gsettings get SCHEMA KEY` in the application's private environment (`GSETTINGS_SCHEMA_DIR`,
    /// `XDG_CONFIG_HOME`, `HOME`, `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, `GSETTINGS_BACKEND=dconf`, nothing
    /// else): its trimmed output; `None` with "skipped: <reason>" printed when gsettings or GIO's dconf module is
    /// missing.
    pub fn gsettings_get(&self, schema: &str, key: &str) -> Option<String> {
        let output = match self.gsettings(&["get", schema, key]) {
            Ok(output) => output,
            Err(reason) => {
                println!("skipped: {reason}");
                return None;
            }
        };
        Some(output)
    }

    /// `gsettings ARGS` in the private environment: stdout, or why it cannot be used.
    pub fn gsettings(&self, args: &[&str]) -> Result<String, String> {
        let output = Command::new("gsettings")
            .args(args)
            .env_clear()
            .env("GSETTINGS_SCHEMA_DIR", &self.schemas)
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env("HOME", self.dir.join("home"))
            .env("XDG_RUNTIME_DIR", rig("XDG_RUNTIME_DIR"))
            .env("DBUS_SESSION_BUS_ADDRESS", rig("DBUS_SESSION_BUS_ADDRESS"))
            .env("GSETTINGS_BACKEND", "dconf")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("gsettings: {error}"))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Without GIO's dconf module GLib falls back to the memory backend and says so.
        if stderr.contains("memory") && stderr.contains("backend") {
            return Err(format!("GIO's dconf module is missing: {}", stderr.trim()));
        }
        if !output.status.success() {
            return Err(format!("gsettings {args:?}: {}", stderr.trim()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    /// The value of a key path in the test's dconf database, read with hypertk-dconf's client (the check that does not
    /// depend on gsettings).
    pub fn dconf_read(&self, path: &str) -> Option<Variant> {
        dconf_client(&self.dir).read(path)
    }

    /// Writes a key path in the test's database (as another program would).
    pub fn dconf_write(&self, path: &str, value: Option<Variant>) {
        let client = dconf_client(&self.dir);
        client.write(path, value).expect("a dconf write");
        client.sync().expect("the write reaches the database");
    }

    /// Waits until `dconf_read(path)` is `expected` (up to [`SETTLES`]).
    pub fn wait_dconf(&self, path: &str, expected: Option<Variant>) {
        let deadline = Instant::now() + SETTLES;
        loop {
            let value = self.dconf_read(path);
            if value == expected {
                return;
            }
            if Instant::now() >= deadline {
                panic!("{path} is {value:?}, not {expected:?}:\n{}", self.log());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The application's stderr so far.
    pub fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for RunningSettings {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.stop.store(true, Ordering::SeqCst);
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}
