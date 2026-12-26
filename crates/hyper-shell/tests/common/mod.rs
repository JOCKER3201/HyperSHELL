// hyper-shell, no QML counterpart: what the rig tests share: the shell started in the rig with a private dconf writer,
// the data directory of the source tree, screenshots and Hyprland's layer list; the safety defaults every shell under
// test gets (a stand-in rfkill, never the machine's /dev/rfkill, and empty LED and backlight trees, unless a test
// gives its own), HyperDE's layer rules (applied before every shell starts), and HyperTK's helper programs
// (`hypertk_program`).
//
// Owner: shell-core. The other builders' rig tests use these functions; their signatures are part of the contract
// (docs/SHELL.md, "Tests").

#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hypertk::dconf::{Bus, Client, ClientOptions, DconfPaths, Profile};
use hypertk::gvariant::ToVariant;
use serde_json::Value;

/// The ignore reason every rig test carries.
pub const RIG: &str = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1";

/// The source tree's data directory (`HYPER_SHELL_DATA_DIR` for the shell under test).
pub fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// The shell under test, killed and reaped on drop; the dconf writer runs on a thread of the test until then.
pub struct RunningShell {
    pub child: Child,
    /// The test's directory (`HOME`, `XDG_CONFIG_HOME`, the dconf database, the log).
    pub dir: PathBuf,
    /// The shell's stderr (its log).
    pub log: PathBuf,
    stop: Arc<AtomicBool>,
    writer: Option<JoinHandle<std::io::Result<()>>>,
}

impl RunningShell {
    /// What the shell logged so far.
    pub fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for RunningShell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.stop.store(true, Ordering::SeqCst);
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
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

/// The variables of the test's environment (the rig's) the shell needs.
fn passed_env() -> Vec<(OsString, OsString)> {
    const NAMES: &[&str] = &[
        "PATH",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_DATA_DIRS",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "LD_LIBRARY_PATH",
        "RUST_BACKTRACE",
    ];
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

/// The dconf paths the shell under test uses (its `XDG_CONFIG_HOME`, the rig's runtime directory).
fn dconf_paths(dir: &Path) -> DconfPaths {
    DconfPaths {
        config_home: dir.join("config"),
        runtime_dir: PathBuf::from(
            std::env::var_os("XDG_RUNTIME_DIR").expect("the rig's XDG_RUNTIME_DIR"),
        ),
        sysconf_dir: dir.join("etc"),
        data_dirs: vec![dir.join("share")],
    }
}

/// A dconf client of the test's database on the rig's bus.
pub fn dconf_client(dir: &Path) -> Client {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").expect("the rig's bus");
    Client::new(ClientOptions {
        profile: Some(Profile::default_profile()),
        paths: Some(dconf_paths(dir)),
        bus: Bus::Address(address),
    })
    .expect("a dconf client")
}

/// hypertk-dconf's service on a thread, on the rig's bus, writing the test's database; returns once it answers.
fn start_writer(dir: &Path) -> (Arc<AtomicBool>, JoinHandle<std::io::Result<()>>) {
    let paths = dconf_paths(dir);
    std::fs::create_dir_all(&paths.config_home).expect("the config home");
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").expect("the rig's bus");
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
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

/// Starts `hyper-shell` (`env!("CARGO_BIN_EXE_hyper-shell")`) in the rig's environment (`WAYLAND_DISPLAY`,
/// `XDG_RUNTIME_DIR`, `HYPRLAND_INSTANCE_SIGNATURE`, `DBUS_SESSION_BUS_ADDRESS` from the test's environment, which
/// `cargo xtask rig run` sets), with `HOME` and `XDG_CONFIG_HOME` under `CARGO_TARGET_TMPDIR`, `HYPER_SHELL_DATA_DIR`
/// = [`data_dir`], the safety defaults ([`safety_defaults`]), HyperDE's layer rules applied first
/// ([`hyperde_layer_rules`]), the extra variables given (`HYPER_SHELL_MODULES`, `HYPER_SHELL_DEBUG`, ...), and a dconf writer
/// (hypertk-dconf's service on a thread of the test, on the rig's bus); waits until `hyper-shell ipc shell version`
/// answers "0.0.1" (bounded by `timeout`).
pub fn start_shell(extra_env: &[(&str, &str)], timeout: Duration) -> RunningShell {
    start_shell_in(&test_dir("shell"), extra_env, timeout)
}

/// [`start_shell`] in a given test directory (its `config/` is the shell's `XDG_CONFIG_HOME`, so a test can put a
/// settings.json there first).
pub fn start_shell_in(dir: &Path, extra_env: &[(&str, &str)], timeout: Duration) -> RunningShell {
    hyperde_layer_rules();
    let (stop, writer) = start_writer(dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("the home directory");
    let log = dir.join("hyper-shell.log");
    let mut command = spawn_command(dir, extra_env);
    command.stderr(Stdio::from(
        std::fs::File::create(&log).expect("the log file"),
    ));
    let child = command.spawn().expect("hyper-shell starts");
    let mut shell = RunningShell {
        child,
        dir: dir.to_owned(),
        log,
        stop,
        writer: Some(writer),
    };
    let deadline = Instant::now() + timeout;
    loop {
        if ipc(&["shell", "version"]) == (0, "0.0.1\n".to_owned()) {
            return shell;
        }
        if let Ok(Some(status)) = shell.child.try_wait() {
            panic!(
                "hyper-shell exited ({status}) before it answered:\n{}",
                shell.log_text()
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "hyper-shell did not answer within {timeout:?}:\n{}",
                shell.log_text()
            );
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

/// The variables of the safety defaults: the shell's radios, torch and backlight act on stand-ins, never on the
/// machine (`HYPER_SHELL_RFKILL`: a stand-in rfkill whose `-J` prints a Bluetooth and a Wi-Fi radio and whose `block
/// all` / `unblock all` change that listing; `HYPER_SHELL_LEDS_DIR` and `HYPER_SHELL_BACKLIGHT_DIR`: empty trees).
pub const SAFETY_VARIABLES: [&str; 3] = [
    "HYPER_SHELL_RFKILL",
    "HYPER_SHELL_LEDS_DIR",
    "HYPER_SHELL_BACKLIGHT_DIR",
];

/// The directory of the safety defaults' programs (a `brightnessctl` that finds no device), written by
/// [`safety_defaults`].
pub fn safety_bin(dir: &Path) -> PathBuf {
    dir.join("safety").join("bin")
}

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
    // A `brightnessctl` that finds no backlight: the QML shell looks for its device and sets it with the program of
    // that name in `PATH` (the Rust shell writes the tree above).
    let brightnessctl = safety_bin(dir).join("brightnessctl");
    std::fs::create_dir_all(safety_bin(dir)).expect("the stand-ins' directory");
    std::fs::write(&brightnessctl, "#!/bin/sh\nexit 1\n").expect("the stand-in brightnessctl");
    std::fs::set_permissions(&brightnessctl, std::fs::Permissions::from_mode(0o755))
        .expect("its mode");
    let text = |path: &Path| path.display().to_string();
    vec![
        (SAFETY_VARIABLES[0], text(&rfkill)),
        (SAFETY_VARIABLES[1], text(&leds)),
        (SAFETY_VARIABLES[2], text(&backlight)),
    ]
}

/// HyperDE's layer rules for hyper-shell (its Hyprland configuration's `layer_rule`s, with hyper-shell as the shell;
/// the same list as xtask's `shells::HYPERDE_LAYER_RULES`): no compositor animation of the shell's surfaces, the
/// desktop under the frame, both under the shell's other overlays, the on-screen keyboard above them; and HyperDE's
/// layer setting for hyper-shell sessions, new Top-layer surfaces kept under an existing fullscreen window
/// (`layers:allow_new_top_layers_over_existing_fullscreen`, the owner's notes on the changes, entry 3). The rig's
/// Hyprland has no configuration of its own.
pub const HYPERDE_LAYER_RULES: [&str; 5] = [
    r#"hl.layer_rule({ name = "hyper-shell-no-anim", match = { namespace = "^hyper-shell:.*$" }, no_anim = true })"#,
    r#"hl.layer_rule({ name = "hyper-shell-desktop-order", match = { namespace = "^hyper-shell:wallpaper$" }, order = 2 })"#,
    r#"hl.layer_rule({ name = "hyper-shell-frame-order", match = { namespace = "^hyper-shell:frame$" }, order = 1 })"#,
    r#"hl.layer_rule({ name = "hyper-shell-keyboard-order", match = { namespace = "^hyper-shell:keyboard$" }, order = -1 })"#,
    "hl.config({ layers = { allow_new_top_layers_over_existing_fullscreen = false } })",
];

/// Applies [`HYPERDE_LAYER_RULES`] in the rig (`hyprctl eval`); every shell start does it first.
pub fn hyperde_layer_rules() {
    for rule in HYPERDE_LAYER_RULES {
        let output = Command::new(program("hyprctl", "HYPERTK_RIG_HYPRCTL"))
            .args(["eval", rule])
            .env_clear()
            .envs(passed_env())
            .stdin(Stdio::null())
            .output()
            .expect("hyprctl runs");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "ok",
            "hyprctl eval {rule}"
        );
    }
}

/// Drops what earlier tests left in the rig's Hyprland at run time (a phone-sized output's monocle workspace rule, which
/// a shell sends and never takes back, other runtime rules and options) with `hyprctl reload`, then puts HyperDE's layer
/// rules back. The rig's Hyprland keeps only its own configuration (the rig's outputs) over a reload. For tests that
/// need Hyprland's default layout, at their start, with no shell running.
pub fn reset_hyprland() {
    let output = Command::new(program("hyprctl", "HYPERTK_RIG_HYPRCTL"))
        .arg("reload")
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl runs");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "ok",
        "hyprctl reload"
    );
    hyperde_layer_rules();
}

/// [`reset_hyprland`] when dropped, without panicking: for tests that leave runtime rules behind (a shell on a
/// phone-sized output). Made before the shell, so that it drops after it: a running shell would send its rule again on
/// the reload.
pub struct ResetHyprlandOnDrop;

impl Drop for ResetHyprlandOnDrop {
    fn drop(&mut self) {
        let hyprctl = program("hyprctl", "HYPERTK_RIG_HYPRCTL");
        let run = |args: &[&str]| {
            let _ = Command::new(&hyprctl)
                .args(args)
                .env_clear()
                .envs(passed_env())
                .stdin(Stdio::null())
                .output();
        };
        run(&["reload"]);
        for rule in HYPERDE_LAYER_RULES {
            run(&["eval", rule]);
        }
    }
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

/// The command that runs the shell under test in a test directory (environment cleared but for what it needs), with
/// the safety defaults ([`safety_defaults`]) for every one of [`SAFETY_VARIABLES`] that `extra_env` does not give.
pub fn spawn_command(dir: &Path, extra_env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hyper-shell"));
    command.env_clear().envs(passed_env());
    for (name, value) in safety_defaults(dir) {
        if !extra_env.iter().any(|(given, _)| *given == name) {
            command.env(name, value);
        }
    }
    // The shell's system-bus services (UPower) look at the rig's private bus, never at the machine's system bus.
    if let Some(address) = std::env::var_os("DBUS_SESSION_BUS_ADDRESS") {
        command.env("DBUS_SYSTEM_BUS_ADDRESS", address);
    }
    command
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("HYPER_SHELL_DATA_DIR", data_dir())
        .env("HYPERTK_LOG", "info")
        .envs(extra_env.iter().map(|(name, value)| (*name, *value)))
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

/// The QML shell's tree for the comparison tests: `$HYPERTK_QML_SHELL` (a `HYPERTK_` variable passes into the rig),
/// else `hyper-shell` beside this workspace.
pub fn qml_dir() -> PathBuf {
    std::env::var_os("HYPERTK_QML_SHELL")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../hyper-shell"))
}

/// The QML shell under test (`qs -p <qml_dir>`), killed and reaped on drop.
pub struct RunningQml {
    pub child: Child,
    /// The test's directory (`HOME`, `XDG_CONFIG_HOME`, the log).
    pub dir: PathBuf,
    /// The runtime's output.
    pub log: PathBuf,
}

impl RunningQml {
    /// What Quickshell logged so far.
    pub fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for RunningQml {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Until its layer surfaces are gone, so the next shell starts on an empty screen.
        let deadline = Instant::now() + Duration::from_secs(10);
        while layers()
            .iter()
            .any(|layer| layer.namespace.starts_with("hyper-shell:"))
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The command that runs the QML shell (`qs -p <qml>`) in a test directory: the rig's environment, the same private
/// layout as [`spawn_command`], what `tools/nested.sh` gives it, the safety defaults ([`safety_defaults`]; the QML
/// shell sets the backlight with the program `brightnessctl`, so the one that finds no device comes first in
/// `PATH` unless a test gives its own `PATH`), and the extra variables.
pub fn qml_command(dir: &Path, qml: &Path, extra_env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(program("qs", "HYPERTK_RIG_QS"));
    command.arg("-p").arg(qml).env_clear().envs(passed_env());
    if let Some(address) = std::env::var_os("DBUS_SESSION_BUS_ADDRESS") {
        command.env("DBUS_SYSTEM_BUS_ADDRESS", address);
    }
    for (name, value) in safety_defaults(dir) {
        if !extra_env.iter().any(|(given, _)| *given == name) {
            command.env(name, value);
        }
    }
    if !extra_env.iter().any(|(given, _)| *given == "PATH") {
        let mut dirs = vec![safety_bin(dir)];
        dirs.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        command.env("PATH", std::env::join_paths(dirs).expect("a PATH"));
    }
    command
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CURRENT_DESKTOP", "Hyprland")
        .env("XDG_SESSION_TYPE", "wayland")
        .env("QT_QPA_PLATFORM", "wayland")
        .envs(extra_env.iter().map(|(name, value)| (*name, *value)))
        .stdin(Stdio::null());
    command
}

/// Starts the QML shell with Quickshell (`$HYPERTK_RIG_QS`, else `qs` in `PATH`) in the rig's environment, with the
/// same private layout as [`spawn_command`] gives the Rust shell (`HOME`, `XDG_CONFIG_HOME` under the test's
/// directory, so no settings.json; the rig's bus as the system bus), plus what the QML shell's `tools/nested.sh`
/// gives it (`XDG_CURRENT_DESKTOP=Hyprland`, `XDG_SESSION_TYPE=wayland`, `QT_QPA_PLATFORM=wayland`), the safety
/// defaults and HyperDE's layer rules as the Rust shell gets them, and the extra variables given
/// (`HYPER_SHELL_MODULES`, `HYPER_SHELL_INPUT`, ...); waits until every monitor shows each of
/// `namespaces` (bounded by `timeout`).
pub fn start_qml_shell(
    dir: &Path,
    extra_env: &[(&str, &str)],
    namespaces: &[&str],
    timeout: Duration,
) -> RunningQml {
    let qml = qml_dir();
    assert!(
        qml.join("shell.qml").is_file(),
        "no QML shell in {} (set HYPERTK_QML_SHELL)",
        qml.display()
    );
    hyperde_layer_rules();
    std::fs::create_dir_all(dir.join("home")).expect("the home directory");
    std::fs::create_dir_all(dir.join("config")).expect("the config home");
    let log = dir.join("qml-shell.log");
    let log_file = std::fs::File::create(&log).expect("the log file");
    let mut command = qml_command(dir, &qml, extra_env);
    command
        .stdout(Stdio::from(log_file.try_clone().expect("the log file")))
        .stderr(Stdio::from(log_file));
    let child = command.spawn().expect("qs starts");
    let mut shell = RunningQml {
        child,
        dir: dir.to_owned(),
        log,
    };
    let outputs: Vec<String> = monitors()
        .iter()
        .filter_map(|monitor| {
            monitor
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    let deadline = Instant::now() + timeout;
    loop {
        let shown = layers();
        let up = outputs.iter().all(|output| {
            namespaces.iter().all(|namespace| {
                shown
                    .iter()
                    .any(|layer| &layer.output == output && layer.namespace == *namespace)
            })
        });
        if up {
            return shell;
        }
        if let Ok(Some(status)) = shell.child.try_wait() {
            panic!(
                "qs exited ({status}) before the shell showed:\n{}",
                shell.log_text()
            );
        }
        if Instant::now() >= deadline {
            panic!(
                "the QML shell did not show {namespaces:?} within {timeout:?}:\n{}",
                shell.log_text()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `hyper-shell ipc ARGS...` against the shell under test: (exit code, stdout).
pub fn ipc(args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_hyper-shell"))
        .arg("ipc")
        .args(args)
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "XDG_RUNTIME_DIR" || name == "PATH"))
        .stdin(Stdio::null())
        .output()
        .expect("hyper-shell ipc runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// A program of the rig: `$<variable>`, else in `PATH`.
fn program(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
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

/// One mapped layer surface as `hyprctl layers -j` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerInfo {
    pub output: String,
    /// 0 background, 1 bottom, 2 top, 3 overlay.
    pub level: u32,
    pub namespace: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// `hyprctl ARGS` in the rig, parsed as JSON.
fn hyprctl_json(args: &[&str]) -> Value {
    let output = Command::new(program("hyprctl", "HYPERTK_RIG_HYPRCTL"))
        .args(args)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("hyprctl runs");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "hyprctl {args:?} gave no JSON ({error}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

/// The mapped layer surfaces (`hyprctl layers -j` in the rig).
pub fn layers() -> Vec<LayerInfo> {
    let json = hyprctl_json(&["layers", "-j"]);
    let mut layers = Vec::new();
    let Some(outputs) = json.as_object() else {
        return layers;
    };
    let int =
        |value: &Value, name: &str| value.get(name).and_then(Value::as_i64).unwrap_or(0) as i32;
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
                });
            }
        }
    }
    layers
}

/// The monitors as `hyprctl monitors -j` lists them.
pub fn monitors() -> Vec<Value> {
    hyprctl_json(&["monitors", "-j"])
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The reserved area of a monitor (`hyprctl monitors -j`, `reserved`: left, top, right, bottom).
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
