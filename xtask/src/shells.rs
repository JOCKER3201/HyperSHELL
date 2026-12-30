// hyper-shell, no upstream counterpart: the shell in HyperTK's test rig.
//
//! `cargo xtask shell`: the shell (`hyper-shell`, HyperWM with the shell inside) in HyperTK's rig, never in the
//! user's session. The rig nests the shell binary as the compositor in a headless labwc, with a private bus, runtime
//! directory and settings directories, as HyperTK's rig does for plain HyperWM:
//!
//! - the rig's private `HOME` and XDG directories and its private settings directories (`HYPERDE_CONFIG_DIR`, where
//!   the rig writes HyperWM's `hyperwm.lua`, and `HYPERDE_STATE_DIR`, fresh at every start), with the source tree's
//!   packaged defaults (`data/defaults`, the shell's `hyper-shell.lua`, and an empty `hyperwm.lua`) as
//!   `HYPERDE_DEFAULTS_DIR`, so the shell reads no settings file of the machine; no dconf writer unless `--dconf`
//!   asks for HyperTK's `hypertk-dconf-service` on the rig's bus (for the shell's GTK bridge);
//! - `XDG_DATA_DIRS` holding only the fixture applications (`Rig Browser`, `Rig Files`, `Rig Terminal`, one of each
//!   kind the dock's first places want, each starting `hypertk-toplevel` with its own app id) and an empty
//!   `XDG_CONFIG_DIRS` (no system mimeapps.list), so the dock's first apps are these three on any machine;
//! - the rig's bus as the system bus too (`DBUS_SYSTEM_BUS_ADDRESS`), so the shell sees neither the machine's battery
//!   nor its network;
//! - `XDG_CURRENT_DESKTOP=HyperDE` (the rig sets `XDG_SESSION_TYPE=wayland` itself), `HYPER_SHELL_DISPLAYS` with
//!   the outputs' diagonals (virtual outputs report no physical size), `HYPER_SHELL_INPUT` (default a pointer and a
//!   keyboard, so the layout does not depend on the rig's devices), `HYPER_SHELL_MODULES` only when the options give
//!   it (the shell loads all its modules otherwise) and `HYPER_SHELL_SETTINGS_PROGRAM`, the `hyper-settings` this
//!   task built, which the shell starts as the settings application;
//! - HyperDE's keys for the shell, binds in the rig's `hyperwm.lua` before the compositor starts ([`key_binds`]), run
//!   through the shell's `hyper-shell` dispatcher (`hyperctl dispatch hyper-shell <call>`);
//! - optionally a running application (`hypertk-toplevel --app-id org.example.RigRunning`, no desktop entry);
//! - the safety defaults, unless the options give their own: a stand-in rfkill (`HYPER_SHELL_RFKILL`, never the
//!   machine's `/dev/rfkill`), empty LED and backlight trees (`HYPER_SHELL_LEDS_DIR`, `HYPER_SHELL_BACKLIGHT_DIR`)
//!   and CUPS's user programs as stand-ins that know no printer, so the shell can neither switch the machine's
//!   radios, torch or backlight nor reach its printers.
//!
//! The shell is up once `hyper-shell ipc shell version` answers in the rig. That is all `shell start` checks by
//! default; `--settle` also waits until every output's screen is complete (the dock shows the fixture applications)
//! and unchanged for 3 s. The shell's layers are not part of either check: they are no layer-shell surfaces any more
//! (`hyperctl layers` cannot list them).
//!
//! The binaries are built first (`cargo build --offline`): `hyper-shell` and `hyper-settings` here,
//! `hypertk-toplevel`, `hypertk-pointer` and `hypertk-keyboard` (and, with `--dconf`, `hypertk-dconf-service`) in
//! HyperTK (`../hypertk`, `--hypertk-dir`), into `$CARGO_TARGET_DIR` (else this workspace's `target/`); with
//! `--dconf` the rig is pointed at that `hypertk-dconf-service` through `HYPERTK_RIG_DCONF_SERVICE` unless the caller
//! sets it. `hyperctl` (HyperWM's control tool) comes from `HYPERTK_RIG_HYPERCTL` or `PATH`.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use hypertk_xtask::rig::{Rig, RigOptions, RigOutput, find_program};

/// The usage of `cargo xtask shell`.
pub const USAGE: &str = "\
cargo xtask shell start [options]
                          build the shell, start a rig (instance `shell`) with
                          the shell as its compositor and the fixtures in it,
                          and leave them running
cargo xtask shell stop|screenshot|exec [--instance NAME] ...
                          the rig's tasks of the same names (cargo xtask rig
                          help), for the rig `shell start` started

options (start):
  --output WxH@SCALE      an output (repeatable; default 1280x720@1 and
                          1920x1080@1.5)
  --display NAME=INCHES   an output's diagonal for HYPER_SHELL_DISPLAYS (repeatable)
  --modules LIST          HYPER_SHELL_MODULES (default: the shell's own, all)
  --input JSON            HYPER_SHELL_INPUT (default a pointer and a keyboard)
  --env NAME=VALUE        another variable for the shell (repeatable), for
                          example HYPER_SHELL_DEBUG=1
  --no-toplevel           no running application
  --dconf                 start a dconf writer on the rig's bus (for the
                          shell's GTK bridge)
  --settle                wait until every output's screen is complete (the
                          dock shows the fixture applications) and unchanged
                          for 3 s
  --renderer NAME         labwc's renderer (default gles2)
  --instance NAME         the rig instance (default `shell`)
  --hypertk-dir DIR       HyperTK's workspace (default ../hypertk)
  --no-build              use the binaries as they are
  --timeout SECONDS       how long to wait for the shell and for the screen to
                          settle (default 60)
";

/// The rig instance of `shell start`, and of `shell stop|screenshot|exec` unless they name another.
pub const DEFAULT_INSTANCE: &str = "shell";
/// The input devices the shell is told it has.
pub const DEFAULT_INPUT: &str =
    r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The running application's app id (no desktop entry has it).
pub const RUNNING_APP_ID: &str = "org.example.RigRunning";
/// The fixture applications: id, name, categories (`defaultApps.js` `only`: the one shown app of a category fills its
/// place, so the dock's first apps are these three in this order).
pub const FIXTURE_APPS: [(&str, &str, &str); 3] = [
    (
        "org.example.RigBrowser",
        "Rig Browser",
        "Network;WebBrowser;",
    ),
    ("org.example.RigFiles", "Rig Files", "System;FileManager;"),
    (
        "org.example.RigTerminal",
        "Rig Terminal",
        "System;TerminalEmulator;",
    ),
];
/// rfkill's JSON listing of the stand-in (Bluetooth and Wi-Fi, not blocked).
pub const RFKILL_JSON: &str = r#"{"rfkilldevices": [{"id": 0, "type": "bluetooth", "device": "hci0", "soft": "unblocked", "hard": "unblocked"}, {"id": 1, "type": "wlan", "device": "phy0", "soft": "unblocked", "hard": "unblocked"}]}"#;

/// The parsed options of `shell start`.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub outputs: Vec<RigOutput>,
    pub displays: Vec<(String, f64)>,
    /// `HYPER_SHELL_MODULES`; `None`: not set, the shell loads all its modules.
    pub modules: Option<String>,
    pub input: String,
    pub env: Vec<(String, String)>,
    pub toplevel: bool,
    /// Start HyperTK's dconf writer on the rig's bus (`--dconf`).
    pub dconf: bool,
    pub settle: bool,
    pub renderer: Option<String>,
    pub instance: Option<String>,
    pub hypertk_dir: Option<PathBuf>,
    pub build: bool,
    pub timeout: Duration,
    pub rest: Vec<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            outputs: Vec::new(),
            displays: Vec::new(),
            modules: None,
            input: DEFAULT_INPUT.to_owned(),
            env: Vec::new(),
            toplevel: true,
            dconf: false,
            settle: false,
            renderer: None,
            instance: None,
            hypertk_dir: None,
            build: true,
            timeout: Duration::from_secs(60),
            rest: Vec::new(),
        }
    }
}

/// The default outputs: one at scale 1 and one at 1.5, as the rig's command line and the rig tests have them.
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

fn parse_output(spec: &str) -> Option<RigOutput> {
    let (size, scale) = spec.split_once('@').unwrap_or((spec, "1"));
    let (w, h) = size.split_once('x')?;
    let output = RigOutput {
        width: w.parse().ok()?,
        height: h.parse().ok()?,
        scale: scale.parse().ok()?,
    };
    (output.width > 0 && output.height > 0 && output.scale.is_finite() && output.scale > 0.0)
        .then_some(output)
}

fn parse_display(spec: &str) -> Option<(String, f64)> {
    let (name, inches) = spec.split_once('=')?;
    let inches: f64 = inches.parse().ok()?;
    (!name.is_empty() && inches.is_finite() && inches > 0.0).then(|| (name.to_owned(), inches))
}

/// Parses the options after `shell start`.
pub fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--output" => {
                let spec = value("--output")?;
                options.outputs.push(
                    parse_output(&spec)
                        .ok_or_else(|| format!("bad output `{spec}` (WxH@SCALE)"))?,
                );
            }
            "--display" => {
                let spec = value("--display")?;
                options.displays.push(
                    parse_display(&spec)
                        .ok_or_else(|| format!("bad display `{spec}` (NAME=INCHES)"))?,
                );
            }
            "--modules" => options.modules = Some(value("--modules")?),
            "--input" => options.input = value("--input")?,
            "--env" => {
                let spec = value("--env")?;
                match spec.split_once('=') {
                    Some((name, value)) if !name.is_empty() => {
                        options.env.push((name.to_owned(), value.to_owned()))
                    }
                    _ => return Err(format!("bad variable `{spec}` (NAME=VALUE)")),
                }
            }
            "--no-toplevel" => options.toplevel = false,
            "--dconf" => options.dconf = true,
            "--settle" => options.settle = true,
            "--renderer" => options.renderer = Some(value("--renderer")?),
            "--instance" => options.instance = Some(value("--instance")?),
            "--hypertk-dir" => options.hypertk_dir = Some(PathBuf::from(value("--hypertk-dir")?)),
            "--no-build" => options.build = false,
            "--timeout" => {
                let text = value("--timeout")?;
                let seconds: f64 = text
                    .parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.0)
                    .ok_or_else(|| format!("--timeout: not a number of seconds: {text}"))?;
                options.timeout = Duration::from_secs_f64(seconds);
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => options.rest.push(other.to_owned()),
        }
    }
    Ok(options)
}

/// `HYPER_SHELL_DISPLAYS`: `{"<output>": {"diagonal": <inches>}}`, the JSON shape the shell's reader expects
/// (`crates/hyper-shell/src/context.rs`).
pub fn displays_json(displays: &[(String, f64)]) -> String {
    let mut json = String::from("{");
    for (index, (name, inches)) in displays.iter().enumerate() {
        if index > 0 {
            json.push_str(", ");
        }
        let name = json_string(name);
        let _ = write!(json, "{name}: {{\"diagonal\": {inches}}}");
    }
    json.push('}');
    json
}

/// A JSON string literal.
fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Where things are.
#[derive(Clone, Debug)]
pub struct Paths {
    /// This workspace.
    pub root: PathBuf,
    /// HyperTK's workspace.
    pub hypertk: PathBuf,
    /// The cargo target directory the binaries are built into.
    pub target: PathBuf,
}

impl Paths {
    fn new(root: &Path, options: &Options) -> Paths {
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("target"));
        Paths {
            root: root.to_owned(),
            hypertk: options
                .hypertk_dir
                .clone()
                .unwrap_or_else(|| root.join("../hypertk")),
            target,
        }
    }

    pub(crate) fn binary(&self, name: &str) -> PathBuf {
        self.target.join("debug").join(name)
    }
}

fn cargo() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// The variable HyperTK's rig finds its dconf writer (`hypertk-dconf-service`) by.
pub const DCONF_SERVICE_VARIABLE: &str = "HYPERTK_RIG_DCONF_SERVICE";

/// Builds the binaries the shell's run needs (`hypertk-dconf-service` only with `dconf`).
fn build(paths: &Paths, dconf: bool) -> io::Result<()> {
    let run = |command: &mut Command, what: &str| -> io::Result<()> {
        eprintln!("xtask: building {what}");
        let status = command.status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "building {what} failed ({status})"
            )))
        }
    };
    run(
        Command::new(cargo())
            .current_dir(&paths.root)
            .args([
                "build",
                "--offline",
                "-p",
                "hyper-shell",
                "-p",
                "hyper-settings",
                "--target-dir",
            ])
            .arg(&paths.target),
        "hyper-shell and hyper-settings",
    )?;
    let mut command = Command::new(cargo());
    command
        .current_dir(&paths.hypertk)
        .args(["build", "--offline"]);
    if dconf {
        command.args(["-p", "hypertk-dconf", "--bin", "hypertk-dconf-service"]);
    }
    command
        .args([
            "-p",
            "hypertk-demo",
            "--bin",
            "hypertk-toplevel",
            "--bin",
            "hypertk-pointer",
            "--bin",
            "hypertk-keyboard",
            "--target-dir",
        ])
        .arg(&paths.target);
    run(
        &mut command,
        if dconf {
            "hypertk-dconf-service, hypertk-toplevel, hypertk-pointer and hypertk-keyboard"
        } else {
            "hypertk-toplevel, hypertk-pointer and hypertk-keyboard"
        },
    )
}

/// The fixture directories in the rig's state directory: `(data dir, config dir)`.
pub fn write_fixtures(state_dir: &Path, toplevel: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let fixture = state_dir.join("fixture");
    if fixture.exists() {
        fs::remove_dir_all(&fixture)?;
    }
    let data = fixture.join("share");
    let config = fixture.join("etc");
    let applications = data.join("applications");
    fs::create_dir_all(&applications)?;
    fs::create_dir_all(&config)?;
    for (id, name, categories) in FIXTURE_APPS {
        fs::write(
            applications.join(format!("{id}.desktop")),
            desktop_entry(id, name, categories, toplevel),
        )?;
    }
    Ok((data, config))
}

/// The comments-only `hyperwm.lua` of the rig's packaged defaults: HyperWM's built-in values apply below the rig's
/// `hyperwm.lua` (HyperWM reports missing packaged defaults as an error).
pub const EMPTY_HYPERWM_DEFAULTS: &str =
    "-- The rig's packaged defaults for HyperWM: none, so the built-in values apply.\n";

/// The packaged defaults directory of the rig (`HYPERDE_DEFAULTS_DIR`), renewed in `<state>/fixture/defaults`: the
/// files of `packaged` (the source tree's `data/defaults`) and [`EMPTY_HYPERWM_DEFAULTS`] as `hyperwm.lua`.
pub fn write_defaults(state_dir: &Path, packaged: &Path) -> io::Result<PathBuf> {
    let defaults = state_dir.join("fixture").join("defaults");
    if defaults.exists() {
        fs::remove_dir_all(&defaults)?;
    }
    fs::create_dir_all(&defaults)?;
    for entry in fs::read_dir(packaged)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            fs::copy(entry.path(), defaults.join(entry.file_name()))?;
        }
    }
    fs::write(defaults.join("hyperwm.lua"), EMPTY_HYPERWM_DEFAULTS)?;
    Ok(defaults)
}

/// The variables of the safety defaults (see the module documentation).
pub const SAFETY_VARIABLES: [&str; 5] = [
    "HYPER_SHELL_RFKILL",
    "HYPER_SHELL_LEDS_DIR",
    "HYPER_SHELL_BACKLIGHT_DIR",
    "HYPER_SHELL_CUPS_BIN",
    "HYPER_SHELL_LPSTAT",
];

/// Writes the safety defaults into `<state>/fixture/safety` (after [`write_fixtures`], which renews `fixture/`) and
/// returns their variables: a stand-in rfkill whose `-J` prints a Bluetooth and a Wi-Fi radio ([`RFKILL_JSON`]) and
/// whose `block all` / `unblock all` change that listing, two empty trees, and CUPS's user programs as stand-ins that
/// know no printer (the shell's printers and the settings' Printers page never reach the machine's CUPS).
pub fn write_safety_fixtures(state_dir: &Path) -> io::Result<Vec<(String, String)>> {
    use std::os::unix::fs::PermissionsExt;
    let safety = state_dir.join("fixture").join("safety");
    let leds = safety.join("leds");
    let backlight = safety.join("backlight");
    fs::create_dir_all(&leds)?;
    fs::create_dir_all(&backlight)?;
    let unblocked = RFKILL_JSON.to_owned();
    fs::write(safety.join("rfkill.json"), &unblocked)?;
    fs::write(safety.join("rfkill-unblocked.json"), &unblocked)?;
    fs::write(
        safety.join("rfkill-blocked.json"),
        unblocked.replace("\"soft\": \"unblocked\"", "\"soft\": \"blocked\""),
    )?;
    let rfkill = safety.join("rfkill");
    let dir = format!("'{}'", safety.display().to_string().replace('\'', r"'\''"));
    fs::write(
        &rfkill,
        format!(
            "#!/bin/sh\nDIR={dir}\ncase \"$1\" in\n  -J) cat \"$DIR/rfkill.json\" ;;\n  \
             block) cp \"$DIR/rfkill-blocked.json\" \"$DIR/rfkill.json\" ;;\n  \
             unblock) cp \"$DIR/rfkill-unblocked.json\" \"$DIR/rfkill.json\" ;;\nesac\nexit 0\n"
        ),
    )?;
    fs::set_permissions(&rfkill, fs::Permissions::from_mode(0o755))?;
    let cups = safety.join("cups");
    fs::create_dir_all(&cups)?;
    for name in ["lpstat", "lpoptions", "cancel", "lp", "lpr"] {
        let program = cups.join(name);
        fs::write(&program, "#!/bin/sh\nexit 0\n")?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    }
    let text = |path: &Path| path.display().to_string();
    Ok(vec![
        (SAFETY_VARIABLES[0].to_owned(), text(&rfkill)),
        (SAFETY_VARIABLES[1].to_owned(), text(&leds)),
        (SAFETY_VARIABLES[2].to_owned(), text(&backlight)),
        (SAFETY_VARIABLES[3].to_owned(), text(&cups)),
        (SAFETY_VARIABLES[4].to_owned(), text(&cups.join("lpstat"))),
    ])
}

/// Adds each of `defaults` that `env` does not set already.
pub fn add_defaults(env: &mut Vec<(String, String)>, defaults: Vec<(String, String)>) {
    for (name, value) in defaults {
        if !env.iter().any(|(given, _)| *given == name) {
            env.push((name, value));
        }
    }
}

/// A fixture application's desktop entry: it starts `hypertk-toplevel` with its own app id.
pub fn desktop_entry(id: &str, name: &str, categories: &str, toplevel: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nCategories={categories}\n\
         Exec=\"{}\" --app-id {id} --title \"{name}\"\n",
        toplevel.display()
    )
}

/// The Vulkan drivers' manifests of the system's data directories (the specification's default, as the caller's
/// `XDG_DATA_DIRS` is not the rig's), `:`-separated: the Vulkan loader looks for them under `XDG_DATA_DIRS`, which
/// the fixture replaces.
fn vulkan_drivers() -> String {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let mut files = Vec::new();
    for dir in dirs.split(':').filter(|dir| !dir.is_empty()) {
        let Ok(entries) = fs::read_dir(Path::new(dir).join("vulkan/icd.d")) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .collect();
        found.sort();
        files.extend(
            found
                .into_iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
    }
    files.join(":")
}

/// The variables the shell gets on top of the rig's client environment.
pub fn shell_env(
    options: &Options,
    data: &Path,
    config: &Path,
    bus: Option<&str>,
    data_dir: &Path,
) -> Vec<(String, String)> {
    let mut env = vec![
        ("XDG_DATA_DIRS".to_owned(), data.display().to_string()),
        ("XDG_CONFIG_DIRS".to_owned(), config.display().to_string()),
        ("XDG_CURRENT_DESKTOP".to_owned(), "HyperDE".to_owned()),
        ("HYPER_SHELL_INPUT".to_owned(), options.input.clone()),
        (
            "HYPER_SHELL_DISPLAYS".to_owned(),
            displays_json(&options.displays),
        ),
        (
            "HYPER_SHELL_DATA_DIR".to_owned(),
            data_dir.display().to_string(),
        ),
        ("HYPERTK_LOG".to_owned(), "info".to_owned()),
        ("VK_DRIVER_FILES".to_owned(), vulkan_drivers()),
    ];
    if let Some(modules) = &options.modules {
        env.push(("HYPER_SHELL_MODULES".to_owned(), modules.clone()));
    }
    if let Some(bus) = bus {
        env.push(("DBUS_SYSTEM_BUS_ADDRESS".to_owned(), bus.to_owned()));
    }
    env.extend(options.env.iter().cloned());
    env
}

/// The whole environment of the shell [`start_detached`] starts: [`shell_env`], then `extra_env` (which wins over
/// the options' own), then the safety defaults for every variable of [`SAFETY_VARIABLES`] that neither gives
/// ([`write_safety_fixtures`], written under `state_dir`).
fn start_env(
    options: &Options,
    (data, config, data_dir): (&Path, &Path, &Path),
    bus: Option<&str>,
    extra_env: &[(String, String)],
    state_dir: &Path,
) -> io::Result<Vec<(String, String)>> {
    let mut env = shell_env(options, data, config, bus, data_dir);
    env.extend(extra_env.iter().cloned());
    add_defaults(&mut env, write_safety_fixtures(state_dir)?);
    Ok(env)
}

/// Helper programs started next to the shell (the running application): dropping them ends them (SIGTERM, SIGKILL
/// after 5 s), [`Helpers::detach`] leaves them to the rig's teardown.
#[derive(Default)]
pub struct Helpers {
    children: Vec<(&'static str, Child)>,
}

impl Helpers {
    /// Leaves everything running (the rig's teardown ends it).
    pub fn detach(mut self) {
        self.children.clear();
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        stop_children(&mut self.children);
    }
}

fn stop_children(children: &mut Vec<(&'static str, Child)>) {
    for (_, child) in children.iter() {
        let _ = Command::new(
            find_program("kill", "HYPERTK_RIG_KILL").unwrap_or_else(|| "/bin/kill".into()),
        )
        .env_clear()
        .arg("-TERM")
        .arg(child.id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    for (_, child) in children.iter_mut() {
        loop {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
    children.clear();
}

fn spawn_logged(mut command: Command, log: &Path) -> io::Result<Child> {
    let file = fs::File::create(log)?;
    command
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(file)
        .spawn()
}

/// A Lua string literal (HyperTK's rig's).
fn lua_string(text: &str) -> String {
    hypertk_xtask::rig::lua_string(text)
}

/// Waits until `applied` holds for HyperWM's answers (a load of the rig's `hyperwm.lua`), then fails if `hyperctl
/// configerrors` names a line of that file (see [`refused_entries`]): HyperWM refuses a bad entry only there, after the
/// load.
fn wait_for_config(
    rig: &Rig,
    timeout: Duration,
    what: &str,
    applied: impl Fn(&Rig) -> io::Result<bool>,
) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    while !applied(rig)? {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("HyperWM did not apply {what} within {timeout:?}"),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let errors = rig.hyperctl(&["configerrors"])?;
    let errors = String::from_utf8_lossy(&errors.stdout);
    let refused = refused_entries(&errors, &rig.hyperwm_config_path());
    if refused.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "HyperWM refused {what}: {}",
            refused.join("; ")
        )))
    }
}

/// The lines of `hyperctl configerrors` output that refuse something of the settings file `file`: HyperWM starts each
/// such line with the file and the line of the call, `<file>:<line>: bind: unknown field 'x'`.
fn refused_entries<'a>(errors: &'a str, file: &Path) -> Vec<&'a str> {
    let prefix = format!("{}:", file.display());
    errors
        .lines()
        .filter(|line| {
            line.trim_start()
                .strip_prefix(&prefix)
                .and_then(|rest| rest.split_once(':'))
                .is_some_and(|(number, _)| {
                    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
                })
        })
        .collect()
}

/// The shell's dispatcher in HyperWM (`hyperctl dispatch hyper-shell <call>`): it runs an IPC call of the shell.
pub const SHELL_DISPATCHER: &str = "hyper-shell";

/// HyperDE's keys for the shell (with the owner's notes on the changes after P3, entry 5: a lone Super, on its
/// release, shows the desktop over the windows and brings them back; Super+Space opens all apps), as `hyperwm.bind`
/// calls of the rig's `hyperwm.lua`: HyperWM's `hyper-shell` dispatcher, whose argument is the shell's IPC call
/// (`TARGET FUNCTION`). HyperWM accepts the dispatcher's name before the shell registers it, because it embeds a
/// shell. The rig's packaged defaults hold no binds, so these two are all.
pub fn key_binds() -> [String; 2] {
    let bind = |keys: &str, call: &str, extra: &str, description: &str| {
        format!(
            "hyperwm.bind{{ keys = {}, dispatcher = {}, arg = {}{extra}, description = {} }}",
            lua_string(keys),
            lua_string(SHELL_DISPATCHER),
            lua_string(call),
            lua_string(description)
        )
    };
    [
        bind("Super_L", "shell toggleHome", ", release = true", "Desktop"),
        bind("SUPER + space", "shell drawer", "", "All apps"),
    ]
}

/// Waits until HyperWM lists both of [`key_binds`] (`hyperctl binds -j`, by their descriptions), and fails if
/// `hyperctl configerrors` refuses a line of the rig's `hyperwm.lua`.
fn verify_key_binds(rig: &Rig, timeout: Duration) -> io::Result<()> {
    wait_for_config(rig, timeout, "the key binds", |rig| {
        let output = rig.hyperctl(&["binds", "-j"])?;
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(["Desktop", "All apps"]
            .iter()
            .all(|description| text.contains(&format!("\"description\": \"{description}\""))))
    })
}

/// The address of the rig's private bus: the rig's socket `bus` in its runtime directory. The shell is the rig's
/// compositor, so the bus is the shell's system bus before the rig has started (`DBUS_SYSTEM_BUS_ADDRESS`).
fn rig_bus_address(options: &RigOptions) -> String {
    format!("unix:path={}", options.runtime_dir().join("bus").display())
}

/// Whether `hyper-shell ipc shell version` answers in the rig.
fn shell_answers(rig: &Rig, program: &Path) -> bool {
    let Ok(mut child) = rig
        .command(program)
        .args(["ipc", "shell", "version"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut answer = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = stdout.read_to_string(&mut answer);
                }
                return status.success() && !answer.trim().is_empty();
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return false,
        }
    }
}

/// Waits until the shell answers `ipc shell version`, at most `timeout`; fails early when the compositor is gone.
fn wait_for_shell(rig: &Rig, program: &Path, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if shell_answers(rig, program) {
            return Ok(());
        }
        if !rig.is_alive() {
            return Err(io::Error::other(format!(
                "the shell exited before it answered; see {}",
                rig.compositor_log().display()
            )));
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "the shell did not answer `ipc shell version` within {timeout:?}; see {}",
                    rig.compositor_log().display()
                ),
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Starts the running application (`hypertk-toplevel --app-id org.example.RigRunning`) next to the shell and waits
/// until the compositor lists it.
pub fn start_toplevel(
    rig: &Rig,
    helpers: &mut Helpers,
    paths: &Paths,
    timeout: Duration,
) -> io::Result<()> {
    let mut command = rig.command(paths.binary("hypertk-toplevel"));
    command.args(["--app-id", RUNNING_APP_ID, "--title", "Rig Running"]);
    let log = rig.state_dir().join("toplevel.log");
    helpers
        .children
        .push(("toplevel", spawn_logged(command, &log)?));
    let deadline = Instant::now() + timeout;
    while !clients_json(rig).contains(RUNNING_APP_ID) {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("the running application did not map; see {}", log.display()),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn clients_json(rig: &Rig) -> String {
    rig.hyperctl(&["clients", "-j"])
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

/// How long a complete screen must stay unchanged to count as settled.
pub const SETTLE_WINDOW: Duration = Duration::from_secs(3);
/// How often the screens are sampled while they settle.
const SAMPLE_INTERVAL: Duration = Duration::from_millis(500);

/// A screenshot as grim writes it with `-t ppm`: 8-bit RGB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Frame {
    fn rgb(&self, x: u32, y: u32) -> [i32; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [
            i32::from(self.rgb[i]),
            i32::from(self.rgb[i + 1]),
            i32::from(self.rgb[i + 2]),
        ]
    }
}

/// A binary PPM (`P6`, maximum value 255), as grim writes it.
pub fn parse_ppm(bytes: &[u8]) -> Option<Frame> {
    // The header: the magic number and three numbers, separated by white space, comments from `#` to the line's end;
    // a single white space character ends it.
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 {
        match bytes.get(i)? {
            b'#' => {
                while *bytes.get(i)? != b'\n' {
                    i += 1;
                }
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => {
                let start = i;
                while bytes.get(i).is_some_and(|c| !c.is_ascii_whitespace()) {
                    i += 1;
                }
                fields.push(std::str::from_utf8(&bytes[start..i]).ok()?);
            }
        }
    }
    i += 1;
    if fields[0] != "P6" || fields[3] != "255" {
        return None;
    }
    let width: u32 = fields[1].parse().ok()?;
    let height: u32 = fields[2].parse().ok()?;
    let size = (width as usize) * (height as usize) * 3;
    let rgb = bytes.get(i..i.checked_add(size)?)?.to_vec();
    Some(Frame { width, height, rgb })
}

/// An output's reserved area (left, top, right, bottom, in logical px) and scale from `hyperctl monitors -j` (its
/// text; a plain text search keeps this crate's dependencies as they are, output names hold no white space or quotes).
pub fn monitor_geometry(monitors_json: &str, output: &str) -> Option<([i32; 4], f64)> {
    let text: String = monitors_json
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let start = text.find(&format!("\"name\":\"{output}\""))?;
    let rest = &text[start..];
    let reserved = rest.find("\"reserved\":[")? + "\"reserved\":[".len();
    let values: Vec<i32> = rest[reserved..rest[reserved..].find(']')? + reserved]
        .split(',')
        .map(|value| value.parse().ok())
        .collect::<Option<_>>()?;
    let scale = rest.find("\"scale\":")? + "\"scale\":".len();
    let scale_end = rest[scale..].find([',', '}'])? + scale;
    let scale: f64 = rest[scale..scale_end].parse().ok()?;
    Some((values.try_into().ok()?, scale))
}

/// The dock's tiles and buttons on a screenshot: runs of rows (or columns) along the dock's strip that differ from
/// the panel band's colour, each as a rectangle (x0, y0, x1, y1). The panel's band is the reserved top; the dock's
/// strip is the edge with the larger reservation after the frame's (right or bottom), its first 2 px on the frame's
/// side (the cutout's edge) left out.
pub fn dock_tiles(frame: &Frame, reserved: [i32; 4], scale: f64) -> Vec<[u32; 4]> {
    let [_, top, right, bottom] = reserved;
    let band_bottom = ((f64::from(top) * scale).ceil() as u32).min(frame.height);
    if band_bottom < 2 || frame.width == 0 {
        return Vec::new();
    }
    let vertical = right >= bottom;
    let strip = if vertical {
        let x0 = (f64::from(frame.width) - f64::from(right) * scale)
            .floor()
            .max(0.0) as u32;
        [x0, band_bottom, frame.width, frame.height]
    } else {
        let y0 = (f64::from(frame.height) - f64::from(bottom) * scale)
            .floor()
            .max(0.0) as u32;
        [0, y0, frame.width, frame.height]
    };
    let band = frame.rgb(frame.width / 2, band_bottom - 2);
    let differs = |x: u32, y: u32| {
        let pixel = frame.rgb(x, y);
        (0..3)
            .map(|k| (pixel[k] - band[k]).abs())
            .max()
            .unwrap_or(0)
            > 6
    };
    let at = |a: u32, b: u32| {
        if vertical {
            differs(b, a)
        } else {
            differs(a, b)
        }
    };
    let (along, across) = if vertical {
        (strip[1]..strip[3], (strip[0] + 2).min(strip[2])..strip[2])
    } else {
        (strip[0]..strip[2], (strip[1] + 2).min(strip[3])..strip[3])
    };
    let mut tiles = Vec::new();
    let mut start = None;
    for a in along.start..=along.end {
        let has = a < along.end && across.clone().filter(|&b| at(a, b)).count() > 3;
        match (has, start) {
            (true, None) => start = Some(a),
            (false, Some(s)) => {
                start = None;
                if a - s < 4 {
                    continue;
                }
                let hits: Vec<u32> = across
                    .clone()
                    .filter(|&b| (s..a).filter(|&c| at(c, b)).count() > 2)
                    .collect();
                let (Some(&b0), Some(&b1)) = (hits.first(), hits.last()) else {
                    continue;
                };
                tiles.push(if vertical {
                    [b0, s, b1 + 1, a]
                } else {
                    [s, b0, a, b1 + 1]
                });
            }
            _ => {}
        }
    }
    tiles
}

/// When a sequence of samples of the screens counts as settled: a sample is complete (every output's
/// dock shows its applications) and the samples stayed equal for [`SETTLE_WINDOW`]. Two equal samples alone are not
/// enough: the shell can hold a partial layout (the dock without its applications, a smaller frame) for longer than
/// one sampling interval while it starts.
#[derive(Debug, Default)]
pub struct Settle<S> {
    last: Option<S>,
    since: Option<Instant>,
}

impl<S: PartialEq> Settle<S> {
    pub fn new() -> Settle<S> {
        Settle {
            last: None,
            since: None,
        }
    }

    /// Takes a sample taken at `now`; true once the screens are settled.
    pub fn observe(&mut self, sample: S, complete: bool, now: Instant) -> bool {
        let same = self.last.as_ref() == Some(&sample);
        self.since = match (complete, same, self.since) {
            (false, _, _) => None,
            (true, true, Some(since)) => Some(since),
            (true, _, _) => Some(now),
        };
        self.last = Some(sample);
        self.since
            .is_some_and(|since| now.duration_since(since) >= SETTLE_WINDOW)
    }
}

/// One sample of the screens: every output's reserved area and its screenshot.
#[derive(PartialEq)]
struct ScreenSample {
    reserved: Vec<Option<([i32; 4], f64)>>,
    frames: Vec<Frame>,
}

/// A screenshot of `output` as a [`Frame`] (grim `-t ppm`, through `probe`).
fn ppm_screenshot(rig: &Rig, output: &str, probe: &Path) -> io::Result<Frame> {
    let grim = find_program("grim", "HYPERTK_RIG_GRIM")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "grim not found"))?;
    let result = rig
        .command(grim)
        .args(["-t", "ppm", "-o", output])
        .arg(probe)
        .stdin(Stdio::null())
        .output()?;
    if !result.status.success() {
        return Err(io::Error::other(format!(
            "grim failed ({}): {}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim()
        )));
    }
    let bytes = fs::read(probe)?;
    let _ = fs::remove_file(probe);
    parse_ppm(&bytes).ok_or_else(|| io::Error::other("grim wrote no binary PPM"))
}

fn sample_screens(rig: &Rig, probe: &Path) -> io::Result<ScreenSample> {
    let monitors = String::from_utf8_lossy(&rig.hyperctl(&["monitors", "-j"])?.stdout).into_owned();
    let mut reserved = Vec::new();
    let mut frames = Vec::new();
    for output in rig.outputs() {
        reserved.push(monitor_geometry(&monitors, output));
        frames.push(ppm_screenshot(rig, output, probe)?);
    }
    Ok(ScreenSample { reserved, frames })
}

/// Whether a sample shows the complete shell: at least `min_tiles` tiles in every output's dock.
fn sample_complete(rig: &Rig, sample: &ScreenSample, min_tiles: usize) -> bool {
    rig.outputs().iter().enumerate().all(|(i, _)| {
        sample.reserved[i].is_some_and(|(reserved, scale)| {
            dock_tiles(&sample.frames[i], reserved, scale).len() >= min_tiles
        })
    })
}

/// Waits until the shell's screens are complete and settled (see [`Settle`]), at most `timeout`. False: they were
/// not settled in time.
fn wait_for_settled_screens(rig: &Rig, min_tiles: usize, timeout: Duration) -> io::Result<bool> {
    let deadline = Instant::now() + timeout;
    let probe = rig.state_dir().join("settle-probe.ppm");
    let mut settle = Settle::new();
    loop {
        let sample = sample_screens(rig, &probe)?;
        let complete = sample_complete(rig, &sample, min_tiles);
        if settle.observe(sample, complete, Instant::now()) {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(SAMPLE_INTERVAL);
    }
}

/// An environment as the rig's options take it.
fn os_env(env: Vec<(String, String)>) -> Vec<(OsString, OsString)> {
    env.into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect()
}

/// The rig's options for `shell start`: the shell as the compositor, its environment, HyperDE's keys and, with
/// `--dconf`, the dconf writer.
fn rig_options(
    root: &Path,
    options: &Options,
    paths: &Paths,
    env: Vec<(String, String)>,
) -> RigOptions {
    let mut rig = RigOptions::new(root);
    rig.outputs = if options.outputs.is_empty() {
        default_outputs()
    } else {
        options.outputs.clone()
    };
    rig.instance = options
        .instance
        .clone()
        .unwrap_or_else(|| DEFAULT_INSTANCE.to_owned());
    if let Some(renderer) = &options.renderer {
        rig.renderer = renderer.clone();
    }
    rig.startup_timeout_secs = options.timeout.as_secs().max(1);
    rig.compositor = Some(paths.binary("hyper-shell"));
    rig.compositor_env = os_env(env);
    rig.dconf = options.dconf;
    let mut lua = key_binds().join("\n");
    lua.push('\n');
    rig.hyperwm_lua = lua;
    rig
}

/// The arguments of the rig task `shell stop|screenshot|exec` is: `rig <command> --instance NAME <rest>`, the
/// instance being the shell's unless `rest` names one before its `--`.
pub fn rig_task_args(command: &str, rest: &[String]) -> Vec<String> {
    let before_separator = rest.iter().take_while(|arg| *arg != "--");
    let named = before_separator.clone().any(|arg| arg == "--instance");
    let mut args = vec!["rig".to_owned(), command.to_owned()];
    if !named {
        args.extend(["--instance".to_owned(), DEFAULT_INSTANCE.to_owned()]);
    }
    args.extend(rest.iter().cloned());
    args
}

/// `cargo xtask shell ...`.
pub fn run_cli(args: &[String], root: &Path) -> ExitCode {
    let Some((command, rest)) = args.split_first() else {
        return usage_error("`shell start|stop|screenshot|exec`");
    };
    match command.as_str() {
        "stop" | "screenshot" | "exec" => {
            hypertk_xtask::cli::run(&rig_task_args(command, rest), root)
        }
        "start" => start(rest, root),
        other => usage_error(&format!("unknown shell task `{other}`")),
    }
}

fn start(args: &[String], root: &Path) -> ExitCode {
    let options = match parse_options(args) {
        Ok(options) if options.rest.is_empty() => options,
        Ok(options) => return usage_error(&format!("unexpected arguments {:?}", options.rest)),
        Err(error) => return usage_error(&error),
    };
    let paths = Paths::new(root, &options);
    if options.build
        && let Err(error) = build(&paths, options.dconf)
    {
        eprintln!("xtask: {error}");
        return ExitCode::FAILURE;
    }
    // With --dconf the rig starts the dconf writer: the one built above, unless the caller names another.
    if options.dconf && std::env::var_os(DCONF_SERVICE_VARIABLE).is_none_or(|path| path.is_empty())
    {
        // SAFETY: the xtask is single-threaded until the rig starts (only child processes so far), so no other thread
        // reads or writes the environment at the same time.
        unsafe {
            std::env::set_var(
                DCONF_SERVICE_VARIABLE,
                paths.binary("hypertk-dconf-service"),
            )
        };
    }
    match start_detached(root, &options, &paths) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask shell: {error}");
            ExitCode::FAILURE
        }
    }
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("xtask: {message}\n\n{USAGE}");
    ExitCode::from(2)
}

fn start_detached(root: &Path, options: &Options, paths: &Paths) -> io::Result<()> {
    // The environment names the rig's own directories, so it is made from the options' state directory and the
    // bus the rig will create there, before the rig starts (the shell is the rig's compositor).
    let mut rig_options = rig_options(root, options, paths, Vec::new());
    let state_dir = rig_options.state_dir();
    let (data, config) = write_fixtures(&state_dir, &paths.binary("hypertk-toplevel"))?;
    rig_options.defaults_dir = Some(write_defaults(
        &state_dir,
        &paths.root.join("data").join("defaults"),
    )?);
    let settings = (
        "HYPER_SHELL_SETTINGS_PROGRAM".to_owned(),
        paths.binary("hyper-settings").display().to_string(),
    );
    let env = start_env(
        options,
        (&data, &config, &paths.root.join("data")),
        Some(&rig_bus_address(&rig_options)),
        &[settings],
        &state_dir,
    )?;
    rig_options.compositor_env = os_env(env);
    let rig = Rig::start(&rig_options)?;
    wait_for_shell(&rig, &paths.binary("hyper-shell"), options.timeout)?;
    verify_key_binds(&rig, options.timeout)?;
    let mut helpers = Helpers::default();
    if options.toplevel {
        start_toplevel(&rig, &mut helpers, paths, options.timeout)?;
    }
    if options.settle {
        let min_tiles = FIXTURE_APPS.len() + usize::from(options.toplevel);
        if !wait_for_settled_screens(&rig, min_tiles, options.timeout)? {
            eprintln!("xtask shell: the screens are incomplete or still changing");
        }
    }
    println!(
        "the shell runs in the rig `{}` (log {}); outputs {}",
        rig_options.instance,
        rig.compositor_log().display(),
        rig.outputs().join(", ")
    );
    println!(
        "screenshots: cargo xtask shell screenshot --instance {0} --output NAME FILE; stop: cargo xtask shell stop --instance {0}",
        rig_options.instance
    );
    helpers.detach();
    rig.detach();
    Ok(())
}

/// A scratch directory for this crate's unit tests: `<target>/tmp/xtask/<name>` (a relative `CARGO_TARGET_DIR` is
/// relative to the workspace root; unit tests have no `CARGO_TARGET_TMPDIR`).
#[cfg(test)]
pub fn test_dir(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let target =
        option_env!("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |dir| root.join(dir));
    target.join("tmp/xtask").join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn options_are_parsed() {
        let options = parse_options(&strings(&[
            "--output",
            "800x600@2",
            "--display",
            "HTK-1=13.3",
            "--modules",
            "Wallpaper,Shade",
            "--input",
            "{}",
            "--env",
            "HYPER_SHELL_DEBUG=1",
            "--no-toplevel",
            "--dconf",
            "--settle",
            "--renderer",
            "vulkan",
            "--instance",
            "x",
            "--hypertk-dir",
            "h",
            "--no-build",
            "--timeout",
            "5",
        ]))
        .unwrap();
        assert_eq!(
            options,
            Options {
                outputs: vec![RigOutput {
                    width: 800,
                    height: 600,
                    scale: 2.0
                }],
                displays: vec![("HTK-1".to_owned(), 13.3)],
                modules: Some("Wallpaper,Shade".to_owned()),
                input: "{}".to_owned(),
                env: vec![("HYPER_SHELL_DEBUG".to_owned(), "1".to_owned())],
                toplevel: false,
                dconf: true,
                settle: true,
                renderer: Some("vulkan".to_owned()),
                instance: Some("x".to_owned()),
                hypertk_dir: Some(PathBuf::from("h")),
                build: false,
                timeout: Duration::from_secs(5),
                rest: Vec::new(),
            }
        );
        assert_eq!(parse_options(&[]).unwrap(), Options::default());
        assert_eq!(Options::default().modules, None);
        assert_eq!(parse_options(&strings(&["stray"])).unwrap().rest, ["stray"]);
        for bad in [
            &["--output", "0x5"][..],
            &["--display", "HTK-1"],
            &["--display", "=3"],
            &["--display", "HTK-1=-2"],
            &["--timeout", "0"],
            &["--modules"],
            &["--env", "=1"],
            &["--env", "NAME"],
            &["--frobnicate"],
        ] {
            assert!(parse_options(&strings(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_displays_are_written_in_the_shells_json_shape() {
        assert_eq!(displays_json(&[]), "{}");
        assert_eq!(
            displays_json(&[("HTK-1".to_owned(), 13.3), ("HTK-2".to_owned(), 6.0)]),
            r#"{"HTK-1": {"diagonal": 13.3}, "HTK-2": {"diagonal": 6}}"#
        );
        assert_eq!(json_string("a\"b\\c\n"), r#""a\"b\\c\u000a""#);
    }

    #[test]
    fn the_shell_gets_its_layout_and_runtime_variables() {
        let options = Options {
            displays: vec![("HTK-2".to_owned(), 15.6)],
            ..Options::default()
        };
        let env = shell_env(
            &options,
            Path::new("fixture/share"),
            Path::new("fixture/etc"),
            Some("unix:path=b"),
            Path::new("d"),
        );
        let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(get("XDG_DATA_DIRS"), Some("fixture/share"));
        assert_eq!(get("XDG_CONFIG_DIRS"), Some("fixture/etc"));
        assert_eq!(get("XDG_CURRENT_DESKTOP"), Some("HyperDE"));
        // The rig itself gives (and protects) the Wayland session type.
        assert_eq!(get("XDG_SESSION_TYPE"), None);
        assert_eq!(get("HYPER_SHELL_INPUT"), Some(DEFAULT_INPUT));
        assert_eq!(
            get("HYPER_SHELL_DISPLAYS"),
            Some(r#"{"HTK-2": {"diagonal": 15.6}}"#)
        );
        assert_eq!(get("DBUS_SYSTEM_BUS_ADDRESS"), Some("unix:path=b"));
        assert_eq!(get("HYPER_SHELL_DATA_DIR"), Some("d"));
        assert_eq!(get("HYPERTK_LOG"), Some("info"));
        // The shell's own module list is not overridden unless the options give one.
        assert_eq!(get("HYPER_SHELL_MODULES"), None);
        let with_modules = Options {
            modules: Some("Wallpaper,Shade".to_owned()),
            ..Options::default()
        };
        let env = shell_env(
            &with_modules,
            Path::new("a"),
            Path::new("b"),
            None,
            Path::new("d"),
        );
        let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(get("HYPER_SHELL_MODULES"), Some("Wallpaper,Shade"));
        assert_eq!(get("DBUS_SYSTEM_BUS_ADDRESS"), None);
    }

    #[test]
    fn fixtures_hold_the_three_apps_and_an_empty_config() {
        let state = test_dir("fixtures").join(std::process::id().to_string());
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        let (data, config) =
            write_fixtures(&state, Path::new("/opt/bin/hypertk-toplevel")).unwrap();
        let mut files: Vec<String> = fs::read_dir(data.join("applications"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "org.example.RigBrowser.desktop",
                "org.example.RigFiles.desktop",
                "org.example.RigTerminal.desktop",
            ]
        );
        assert_eq!(fs::read_dir(&config).unwrap().count(), 0);
        let entry =
            fs::read_to_string(data.join("applications/org.example.RigFiles.desktop")).unwrap();
        assert_eq!(
            entry,
            "[Desktop Entry]\nType=Application\nName=Rig Files\nCategories=System;FileManager;\n\
             Exec=\"/opt/bin/hypertk-toplevel\" --app-id org.example.RigFiles --title \"Rig Files\"\n"
        );
        fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn every_shell_gets_the_safety_defaults_unless_given_its_own() {
        let state = test_dir("safety").join(std::process::id().to_string());
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        let defaults = write_safety_fixtures(&state).unwrap();
        let names: Vec<&str> = defaults.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, SAFETY_VARIABLES);
        let rfkill = Path::new(&defaults[0].1);
        assert!(rfkill.starts_with(&state), "a stand-in, never /dev/rfkill");
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            fs::metadata(rfkill).unwrap().permissions().mode() & 0o111,
            0
        );
        for (_, tree) in &defaults[1..3] {
            assert!(Path::new(tree).starts_with(&state));
            assert_eq!(fs::read_dir(tree).unwrap().count(), 0, "{tree} is empty");
        }
        // CUPS's programs are stand-ins under the state directory that list no printer.
        let (cups, lpstat) = (Path::new(&defaults[3].1), Path::new(&defaults[4].1));
        assert!(cups.starts_with(&state) && lpstat.starts_with(cups));
        for name in ["lpstat", "lpoptions", "cancel"] {
            let output = Command::new(cups.join(name))
                .arg("-p")
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .output()
                .unwrap();
            assert!(
                output.status.success() && output.stdout.is_empty(),
                "{name}"
            );
        }
        // The stand-in lists two radios and switches them.
        let listing = || {
            String::from_utf8(
                Command::new(rfkill)
                    .arg("-J")
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .output()
                    .unwrap()
                    .stdout,
            )
            .unwrap()
        };
        assert_eq!(listing(), RFKILL_JSON);
        Command::new(rfkill)
            .args(["block", "all"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .status()
            .unwrap();
        assert!(listing().contains("\"soft\": \"blocked\""));
        assert!(!listing().contains("\"soft\": \"unblocked\""));
        // A shell given its own keeps it; the others are added.
        let mut env = vec![("HYPER_SHELL_LEDS_DIR".to_owned(), "mine".to_owned())];
        add_defaults(&mut env, defaults.clone());
        assert_eq!(env.len(), SAFETY_VARIABLES.len());
        assert_eq!(
            env[0],
            ("HYPER_SHELL_LEDS_DIR".to_owned(), "mine".to_owned())
        );
        assert!(env.contains(&defaults[0]) && env.contains(&defaults[2]));
        fs::remove_dir_all(&state).unwrap();
    }

    /// What `start_detached` hands to the shell: the safety defaults are in the assembled environment, and a variable
    /// the caller gives wins; the shell gets neither the machine's rfkill, LEDs or backlight nor its CUPS programs.
    #[test]
    fn a_started_shells_environment_has_the_safety_defaults() {
        let state = test_dir("safety-env").join(std::process::id().to_string());
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        let mut options = Options::default();
        options
            .env
            .push(("HYPER_SHELL_LEDS_DIR".to_owned(), "mine".to_owned()));
        let extra = [("HYPER_SHELL_BACKLIGHT_DIR".to_owned(), "theirs".to_owned())];
        let env = start_env(
            &options,
            (
                Path::new("/data"),
                Path::new("/config"),
                Path::new("/hyper-shell/data"),
            ),
            None,
            &extra,
            &state,
        )
        .unwrap();
        let value = |name: &str| {
            env.iter()
                .filter(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>()
        };
        let rfkill = value("HYPER_SHELL_RFKILL");
        assert_eq!(rfkill.len(), 1, "one stand-in rfkill");
        assert!(Path::new(rfkill[0]).starts_with(&state));
        assert_eq!(value("HYPER_SHELL_LEDS_DIR"), ["mine"]);
        assert_eq!(value("HYPER_SHELL_BACKLIGHT_DIR"), ["theirs"]);
        for name in ["HYPER_SHELL_CUPS_BIN", "HYPER_SHELL_LPSTAT"] {
            let values = value(name);
            assert_eq!(values.len(), 1, "{name}");
            assert!(Path::new(values[0]).starts_with(&state), "{name}");
        }
        // No `PATH` is given: the shell keeps the rig's.
        assert!(value("PATH").is_empty());
        fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn the_default_outputs_are_the_rig_tests_ones() {
        assert_eq!(
            default_outputs(),
            [
                RigOutput {
                    width: 1280,
                    height: 720,
                    scale: 1.0
                },
                RigOutput {
                    width: 1920,
                    height: 1080,
                    scale: 1.5
                }
            ]
        );
    }

    #[test]
    fn ppm_screenshots_are_read() {
        let mut bytes = b"P6\n# grim\n2 1\n255\n".to_vec();
        bytes.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(
            parse_ppm(&bytes),
            Some(Frame {
                width: 2,
                height: 1,
                rgb: vec![1, 2, 3, 4, 5, 6]
            })
        );
        assert_eq!(parse_ppm(&bytes[..bytes.len() - 1]), None);
        assert_eq!(parse_ppm(b"P3\n1 1\n255\n1 2 3"), None);
    }

    #[test]
    fn the_reserved_area_and_scale_are_found_per_output() {
        // The shape of HyperWM's `monitors -j` (crates/compositor/src/ipc/s1/commands.rs, get_monitor_data).
        let json = r#"[{
    "id": 1,
    "name": "HTK-1",
    "activeWorkspace": {"id": 1, "name": "1"},
    "reserved": [7, 24, 63, 7],
    "scale": 1,
    "transform": 0
},{
    "id": 2,
    "name": "HTK-2",
    "activeWorkspace": {"id": 2, "name": "2"},
    "reserved": [7, 16, 44, 7],
    "scale": 1.50,
    "transform": 0
}]"#;
        assert_eq!(monitor_geometry(json, "HTK-1"), Some(([7, 24, 63, 7], 1.0)));
        assert_eq!(monitor_geometry(json, "HTK-2"), Some(([7, 16, 44, 7], 1.5)));
        assert_eq!(monitor_geometry(json, "HTK-3"), None);
        assert_eq!(monitor_geometry("", "HTK-1"), None);
    }

    /// A screen of band colour with a dock strip on the right holding `tiles` 30 px tiles.
    fn screen_with_tiles(tiles: u32) -> Frame {
        let (width, height) = (200u32, 300u32);
        let mut rgb = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let in_strip = x >= 137;
                let tile = in_strip
                    && (145..185).contains(&x)
                    && (0..tiles).any(|t| (40 + t * 40..70 + t * 40).contains(&y));
                let frame = !in_strip && y >= 24 && x >= 7;
                rgb.extend_from_slice(if tile {
                    &[99, 59, 72]
                } else if frame {
                    &[60, 40, 90]
                } else {
                    &[33, 31, 36]
                });
            }
        }
        Frame { width, height, rgb }
    }

    #[test]
    fn the_docks_tiles_are_counted() {
        let tiles = dock_tiles(&screen_with_tiles(5), [7, 24, 63, 7], 1.0);
        assert_eq!(tiles.len(), 5);
        assert_eq!(tiles[0], [145, 40, 185, 70]);
        assert_eq!(
            dock_tiles(&screen_with_tiles(2), [7, 24, 63, 7], 1.0).len(),
            2
        );
        assert!(dock_tiles(&screen_with_tiles(0), [7, 24, 63, 7], 1.0).is_empty());
    }

    #[test]
    fn two_equal_samples_are_not_settled() {
        // The failure this guards against: the dock without its applications, shown unchanged over one sampling
        // interval while the shell starts.
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut settle = Settle::new();
        assert!(!settle.observe("partial", false, at(0)));
        assert!(!settle.observe("partial", false, at(500)));
        // Incomplete never settles, however long it stays.
        assert!(!settle.observe("partial", false, at(10_000)));
        // Complete: only after the window.
        assert!(!settle.observe("complete", true, at(10_500)));
        assert!(!settle.observe("complete", true, at(11_000)));
        assert!(!settle.observe("complete", true, at(13_000)));
        assert!(settle.observe("complete", true, at(13_500)));
        // A change starts the window again.
        assert!(!settle.observe("clock", true, at(14_000)));
        assert!(!settle.observe("clock", true, at(16_500)));
        assert!(settle.observe("clock", true, at(17_000)));
    }

    #[test]
    fn the_rig_binds_hyperdes_keys_to_the_shells_dispatcher() {
        // HyperDE's binds for the shell with the owner's entry 5: a lone Super on its release to
        // `shell toggleHome`, Super+Space to `shell drawer`; `hyperwm.bind` calls of the rig's hyperwm.lua that run
        // the shell's `hyper-shell` dispatcher (`hyperctl dispatch hyper-shell <call>`).
        assert_eq!(SHELL_DISPATCHER, "hyper-shell");
        let binds = key_binds();
        assert_eq!(
            binds[0],
            r#"hyperwm.bind{ keys = "Super_L", dispatcher = "hyper-shell", arg = "shell toggleHome", release = true, description = "Desktop" }"#
        );
        assert_eq!(
            binds[1],
            r#"hyperwm.bind{ keys = "SUPER + space", dispatcher = "hyper-shell", arg = "shell drawer", description = "All apps" }"#
        );
        assert_eq!(lua_string(r#"a"b\c"#), r#""a\"b\\c""#);
    }

    #[test]
    fn refused_entries_are_found_by_their_file_and_line() {
        let file = Path::new("/rig/hyperde/config/hyperwm.lua");
        let errors = "/rig/hyperde/config/hyperwm.lua:12: bind: unknown field 'x'\n\
                      /rig/hyperde/config/hyperwm.lua.d/10-a.lua:3: another file\n\
                      /rig/hyperde/config/hyperwm.lua: failed: a whole-file error without a line\n\
                      /rig/hyperde/defaults/hyperwm.lua:4: the defaults\n\
                      \x20 /rig/hyperde/config/hyperwm.lua:20: error setting 'general.gaps_in': out of range";
        assert_eq!(
            refused_entries(errors, file),
            [
                "/rig/hyperde/config/hyperwm.lua:12: bind: unknown field 'x'",
                "  /rig/hyperde/config/hyperwm.lua:20: error setting 'general.gaps_in': out of range"
            ]
        );
        assert!(refused_entries("", file).is_empty());
    }

    #[test]
    fn the_rigs_defaults_are_the_source_trees_and_an_empty_hyperwm_lua() {
        let state = test_dir("defaults").join(std::process::id().to_string());
        let _ = fs::remove_dir_all(&state);
        let packaged = state.join("packaged");
        fs::create_dir_all(&packaged).unwrap();
        fs::write(packaged.join("hyper-shell.lua"), "-- packaged\n").unwrap();
        let defaults = write_defaults(&state, &packaged).unwrap();
        assert_eq!(defaults, state.join("fixture/defaults"));
        assert_eq!(
            fs::read_to_string(defaults.join("hyper-shell.lua")).unwrap(),
            "-- packaged\n"
        );
        let hyperwm = fs::read_to_string(defaults.join("hyperwm.lua")).unwrap();
        assert!(
            hyperwm.lines().all(|line| line.starts_with("--")),
            "{hyperwm}"
        );
        // Renewed at every start.
        fs::write(defaults.join("stale.lua"), "").unwrap();
        write_defaults(&state, &packaged).unwrap();
        assert!(!defaults.join("stale.lua").exists());
        fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn the_rig_tasks_use_the_shells_instance_unless_given_another() {
        assert_eq!(
            rig_task_args("stop", &[]),
            ["rig", "stop", "--instance", "shell"]
        );
        assert_eq!(
            rig_task_args("screenshot", &strings(&["--output", "HTK-1", "a.png"])),
            [
                "rig",
                "screenshot",
                "--instance",
                "shell",
                "--output",
                "HTK-1",
                "a.png"
            ]
        );
        assert_eq!(
            rig_task_args("stop", &strings(&["--instance", "other"])),
            ["rig", "stop", "--instance", "other"]
        );
        // An `--instance` after the separator belongs to the command.
        assert_eq!(
            rig_task_args("exec", &strings(&["--", "cmd", "--instance", "x"])),
            [
                "rig",
                "exec",
                "--instance",
                "shell",
                "--",
                "cmd",
                "--instance",
                "x"
            ]
        );
    }

    #[test]
    fn the_rig_runs_the_shell_as_its_compositor() {
        let options = Options::default();
        let paths = Paths::new(Path::new("/w"), &options);
        let env = vec![("HYPER_SHELL_INPUT".to_owned(), "{}".to_owned())];
        let rig = rig_options(Path::new("/w"), &options, &paths, env.clone());
        assert_eq!(rig.instance, DEFAULT_INSTANCE);
        assert_eq!(rig.compositor, Some(paths.binary("hyper-shell")));
        assert_eq!(
            rig.compositor_env,
            [(OsString::from("HYPER_SHELL_INPUT"), OsString::from("{}"))]
        );
        assert!(
            rig.hyperwm_lua
                .starts_with(r#"hyperwm.bind{ keys = "Super_L""#)
                && rig.hyperwm_lua.ends_with("}\n"),
            "{}",
            rig.hyperwm_lua
        );
        assert_eq!(rig.hyperwm_lua.lines().count(), 2);
        // No dconf writer unless `--dconf` asks for one.
        assert!(!rig.dconf && rig.dconf_keys.is_empty());
        let with_dconf = Options {
            dconf: true,
            ..Options::default()
        };
        assert!(rig_options(Path::new("/w"), &with_dconf, &paths, Vec::new()).dconf);
        assert_eq!(rig.outputs, default_outputs());
        assert!(rig_bus_address(&rig).starts_with("unix:path=/tmp/htkr-"));
        assert!(rig_bus_address(&rig).ends_with("/bus"));
    }

    #[test]
    fn the_usage_names_the_shell_tasks() {
        assert!(USAGE.contains("shell start"));
        assert!(USAGE.contains("shell stop|screenshot|exec"));
    }
}
